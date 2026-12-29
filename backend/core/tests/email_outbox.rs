use std::{
    future::Future,
    pin::Pin,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

use ensambria_core::{
    core_migrations::run_core_migrations_from_path,
    identity_authentication::{
        email_outbox::{EmailOutboxWorker, OutboxEmailDelivery},
        service::{EmailDelivery, EmailDeliveryError, EmailMessage},
    },
};
use sqlx::PgPool;
use uuid::Uuid;

// Both tests share the durable email_outbox queue; serialize them so the worker
// cannot claim the other test's intentionally pending message.
static EMAIL_OUTBOX_TEST_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

async fn test_pools() -> (PgPool, PgPool) {
    let migration_url = std::env::var("CORE_TEST_MIGRATOR_DATABASE_URL")
        .expect("CORE_TEST_MIGRATOR_DATABASE_URL must be configured");
    let migrations = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations");
    run_core_migrations_from_path(&migration_url, &migrations)
        .await
        .expect("CORE migrations must apply");
    let runtime = PgPool::connect(
        &std::env::var("CORE_TEST_DATABASE_URL")
            .expect("CORE_TEST_DATABASE_URL must be configured"),
    )
    .await
    .expect("CORE runtime must connect");
    let worker = PgPool::connect(
        &std::env::var("CORE_EMAIL_WORKER_DATABASE_URL")
            .expect("CORE_EMAIL_WORKER_DATABASE_URL must be configured"),
    )
    .await
    .expect("restricted CORE email worker must connect");
    (runtime, worker)
}

#[derive(Clone)]
struct CountingDelivery {
    sent: Arc<AtomicUsize>,
    fail: bool,
}

impl EmailDelivery for CountingDelivery {
    fn send<'a>(
        &'a self,
        _message: EmailMessage,
    ) -> Pin<Box<dyn Future<Output = Result<(), EmailDeliveryError>> + Send + 'a>> {
        let sent = self.sent.clone();
        let fail = self.fail;
        Box::pin(async move {
            if fail {
                Err(EmailDeliveryError::retryable())
            } else {
                sent.fetch_add(1, Ordering::SeqCst);
                Ok(())
            }
        })
    }
}

#[tokio::test]
async fn email_outbox_persists_messages_and_worker_marks_success_or_schedules_retry() {
    let _guard = EMAIL_OUTBOX_TEST_LOCK.lock().await;
    let (runtime_pool, worker_pool) = test_pools().await;
    let outbox = OutboxEmailDelivery::new(runtime_pool.clone());
    let worker = EmailOutboxWorker;
    let id = Uuid::now_v7();

    outbox
        .send(EmailMessage {
            recipient: format!("{id}@example.test"),
            subject: "ENSAMBRIA test".into(),
            text_body: "one-time token [REDACTED]".into(),
        })
        .await
        .expect("message must be durably queued");

    let failed = CountingDelivery {
        sent: Arc::new(AtomicUsize::new(0)),
        fail: true,
    };
    assert_eq!(
        worker
            .deliver_batch(&worker_pool, &failed, 10)
            .await
            .expect("worker must claim message"),
        0
    );
    let state: (String, i32) = sqlx::query_as(
        "SELECT status, attempts FROM core_identity_auth.email_outbox WHERE recipient = $1",
    )
    .bind(format!("{id}@example.test"))
    .fetch_one(&worker_pool)
    .await
    .expect("retry state must persist");
    assert_eq!(state.0, "pending");
    assert_eq!(state.1, 1);

    sqlx::query(
        "UPDATE core_identity_auth.email_outbox SET available_at = clock_timestamp() WHERE recipient = $1",
    )
    .bind(format!("{id}@example.test"))
    .execute(&worker_pool)
    .await
    .expect("test retry must be made due");

    let successful = CountingDelivery {
        sent: Arc::new(AtomicUsize::new(0)),
        fail: false,
    };
    assert_eq!(
        worker
            .deliver_batch(&worker_pool, &successful, 10)
            .await
            .expect("worker must retry"),
        1
    );
    assert_eq!(successful.sent.load(Ordering::SeqCst), 1);
    let final_state: String = sqlx::query_scalar(
        "SELECT status FROM core_identity_auth.email_outbox WHERE recipient = $1",
    )
    .bind(format!("{id}@example.test"))
    .fetch_one(&worker_pool)
    .await
    .expect("sent state must persist");
    assert_eq!(final_state, "sent");
    let retained_body: String = sqlx::query_scalar(
        "SELECT text_body FROM core_identity_auth.email_outbox WHERE recipient = $1",
    )
    .bind(format!("{id}@example.test"))
    .fetch_one(&worker_pool)
    .await
    .expect("sent payload metadata must remain");
    assert_eq!(retained_body, "[REDACTED]");

    assert!(
        worker
            .deliver_batch(&worker_pool, &successful, 0)
            .await
            .is_err()
    );
    runtime_pool.close().await;
    worker_pool.close().await;
}

#[derive(Clone)]
struct ProviderDelivery {
    provider: &'static str,
    sent: Arc<AtomicUsize>,
    fail_retryably: bool,
}

impl EmailDelivery for ProviderDelivery {
    fn send<'a>(
        &'a self,
        _message: EmailMessage,
    ) -> Pin<Box<dyn Future<Output = Result<(), EmailDeliveryError>> + Send + 'a>> {
        let sent = self.sent.clone();
        let fail_retryably = self.fail_retryably;
        Box::pin(async move {
            if fail_retryably {
                Err(EmailDeliveryError::retryable())
            } else {
                sent.fetch_add(1, Ordering::SeqCst);
                Ok(())
            }
        })
    }

    fn provider_name(&self) -> Option<&'static str> {
        Some(self.provider)
    }
}

#[derive(Clone)]
struct AmbiguousDelivery {
    sent: Arc<AtomicUsize>,
}

impl EmailDelivery for AmbiguousDelivery {
    fn provider_name(&self) -> Option<&'static str> {
        Some("smtp")
    }

    fn send<'a>(
        &'a self,
        _message: EmailMessage,
    ) -> Pin<Box<dyn Future<Output = Result<(), EmailDeliveryError>> + Send + 'a>> {
        let sent = self.sent.clone();
        Box::pin(async move {
            sent.fetch_add(1, Ordering::SeqCst);
            Err(EmailDeliveryError::unknown())
        })
    }
}

#[tokio::test]
async fn ambiguous_delivery_and_expired_smtp_lease_are_never_replayed() {
    let _guard = EMAIL_OUTBOX_TEST_LOCK.lock().await;
    let (runtime_pool, worker_pool) = test_pools().await;
    let outbox = OutboxEmailDelivery::new(runtime_pool.clone());
    let worker = EmailOutboxWorker;
    let id = Uuid::now_v7();
    let recipient = format!("{id}@example.test");

    outbox
        .send(EmailMessage {
            recipient: recipient.clone(),
            subject: "Ambiguous SMTP delivery".into(),
            text_body: "one-time token [REDACTED]".into(),
        })
        .await
        .expect("message must be durably queued");

    let ambiguous = AmbiguousDelivery {
        sent: Arc::new(AtomicUsize::new(0)),
    };
    assert_eq!(
        worker
            .deliver_batch(&worker_pool, &ambiguous, 10)
            .await
            .expect("claim and send"),
        0
    );

    let state: (String, String, i32) = sqlx::query_as(
        "SELECT status, delivery_outcome, attempts FROM core_identity_auth.email_outbox WHERE recipient = $1",
    )
    .bind(&recipient)
    .fetch_one(&worker_pool)
    .await
    .expect("unknown state must persist");
    assert_eq!(state, ("dead".into(), "unknown".into(), 1));

    let would_duplicate = CountingDelivery {
        sent: Arc::new(AtomicUsize::new(0)),
        fail: false,
    };
    assert_eq!(
        worker
            .deliver_batch(&worker_pool, &would_duplicate, 10)
            .await
            .expect("terminal unknown item is not reclaimed"),
        0
    );
    assert_eq!(would_duplicate.sent.load(Ordering::SeqCst), 0);

    let crashed_recipient = format!("{}@example.test", Uuid::now_v7());
    outbox
        .send(EmailMessage {
            recipient: crashed_recipient.clone(),
            subject: "SMTP crash after send".into(),
            text_body: "sensitive body".into(),
        })
        .await
        .expect("queue the crashed worker message");
    let crashed_id: Uuid =
        sqlx::query_scalar("SELECT id FROM core_identity_auth.email_outbox WHERE recipient = $1")
            .bind(&crashed_recipient)
            .fetch_one(&worker_pool)
            .await
            .expect("find the Outbox-generated id");
    sqlx::query(
        "UPDATE core_identity_auth.email_outbox
         SET status = 'processing',
             attempts = 1,
             first_attempt_at = clock_timestamp(),
             locked_until = clock_timestamp() - interval '1 second'
         WHERE id = $1",
    )
    .bind(crashed_id)
    .execute(&worker_pool)
    .await
    .expect("simulate a crashed in-flight SMTP worker");

    assert_eq!(
        worker
            .deliver_batch(&worker_pool, &would_duplicate, 10)
            .await
            .expect("expired SMTP lease is reconciled as unknown"),
        0
    );
    let crashed_state: (String, String, String) = sqlx::query_as(
        "SELECT status, delivery_outcome, text_body FROM core_identity_auth.email_outbox WHERE id = $1",
    )
    .bind(crashed_id)
    .fetch_one(&worker_pool)
    .await
    .expect("crashed item state must persist");
    assert_eq!(crashed_state.0, "dead");
    assert_eq!(crashed_state.1, "unknown");
    assert_eq!(crashed_state.2, "[REDACTED]");

    runtime_pool.close().await;
    worker_pool.close().await;
}

#[derive(Clone)]
struct IdempotentDelivery {
    sent: Arc<AtomicUsize>,
}

impl EmailDelivery for IdempotentDelivery {
    fn provider_name(&self) -> Option<&'static str> {
        Some("resend")
    }

    fn send<'a>(
        &'a self,
        _message: EmailMessage,
    ) -> Pin<Box<dyn Future<Output = Result<(), EmailDeliveryError>> + Send + 'a>> {
        let sent = self.sent.clone();
        Box::pin(async move {
            sent.fetch_add(1, Ordering::SeqCst);
            Ok(())
        })
    }

    fn supports_idempotent_retries(&self) -> bool {
        true
    }
}

#[tokio::test]
async fn provider_idempotent_retry_reuses_same_outbox_row_but_stops_before_key_expiry() {
    let _guard = EMAIL_OUTBOX_TEST_LOCK.lock().await;
    let (runtime_pool, worker_pool) = test_pools().await;
    let worker = EmailOutboxWorker;
    let outbox = OutboxEmailDelivery::new(runtime_pool.clone());
    let within_window_recipient = format!("{}@example.test", Uuid::now_v7());
    outbox
        .send(EmailMessage {
            recipient: within_window_recipient.clone(),
            subject: "Resend retry inside window".into(),
            text_body: "same payload".into(),
        })
        .await
        .expect("queue the Resend retry message");
    let within_window_id: Uuid =
        sqlx::query_scalar("SELECT id FROM core_identity_auth.email_outbox WHERE recipient = $1")
            .bind(&within_window_recipient)
            .fetch_one(&worker_pool)
            .await
            .expect("find the Resend Outbox id");
    sqlx::query(
        "UPDATE core_identity_auth.email_outbox
         SET status = 'processing',
             attempts = 1,
             first_attempt_at = clock_timestamp() - interval '22 hours',
             locked_until = clock_timestamp() - interval '1 second'
         WHERE id = $1",
    )
    .bind(within_window_id)
    .execute(&worker_pool)
    .await
    .expect("simulate expired Resend lease inside provider idempotency window");

    let delivery = IdempotentDelivery {
        sent: Arc::new(AtomicUsize::new(0)),
    };
    assert_eq!(
        worker
            .deliver_batch(&worker_pool, &delivery, 10)
            .await
            .expect("safe replay"),
        1
    );
    assert_eq!(delivery.sent.load(Ordering::SeqCst), 1);
    let replayed_status: String =
        sqlx::query_scalar("SELECT status FROM core_identity_auth.email_outbox WHERE id = $1")
            .bind(within_window_id)
            .fetch_one(&worker_pool)
            .await
            .expect("inspect idempotent replay");
    assert_eq!(replayed_status, "sent");

    let expired_recipient = format!("{}@example.test", Uuid::now_v7());
    outbox
        .send(EmailMessage {
            recipient: expired_recipient.clone(),
            subject: "Resend retry beyond window".into(),
            text_body: "same payload".into(),
        })
        .await
        .expect("queue the expired Resend retry message");
    let expired_id: Uuid =
        sqlx::query_scalar("SELECT id FROM core_identity_auth.email_outbox WHERE recipient = $1")
            .bind(&expired_recipient)
            .fetch_one(&worker_pool)
            .await
            .expect("find the expired Resend Outbox id");
    sqlx::query(
        "UPDATE core_identity_auth.email_outbox
         SET status = 'processing',
             attempts = 1,
             first_attempt_at = clock_timestamp() - interval '24 hours',
             locked_until = clock_timestamp() - interval '1 second'
         WHERE id = $1",
    )
    .bind(expired_id)
    .execute(&worker_pool)
    .await
    .expect("simulate expired Resend lease outside provider idempotency window");

    assert_eq!(
        worker
            .deliver_batch(&worker_pool, &delivery, 10)
            .await
            .expect("expire old idempotency"),
        0
    );
    let expired_state: (String, String) = sqlx::query_as(
        "SELECT status, delivery_outcome FROM core_identity_auth.email_outbox WHERE id = $1",
    )
    .bind(expired_id)
    .fetch_one(&worker_pool)
    .await
    .expect("inspect expired idempotency result");
    assert_eq!(expired_state, ("dead".into(), "unknown".into()));
    assert_eq!(delivery.sent.load(Ordering::SeqCst), 1);

    runtime_pool.close().await;
    worker_pool.close().await;
}

#[tokio::test]
async fn outbox_pins_provider_and_blocks_switch_until_pending_messages_drain() {
    let _guard = EMAIL_OUTBOX_TEST_LOCK.lock().await;
    let (runtime_pool, worker_pool) = test_pools().await;
    let outbox = OutboxEmailDelivery::new(runtime_pool.clone());
    let worker = EmailOutboxWorker;
    let id = Uuid::now_v7();
    let recipient = format!("{id}@example.test");

    outbox
        .send(EmailMessage {
            recipient: recipient.clone(),
            subject: "Pinned provider".into(),
            text_body: "one-time token [REDACTED]".into(),
        })
        .await
        .expect("message must be durably queued");

    let smtp_rejected = ProviderDelivery {
        provider: "smtp",
        sent: Arc::new(AtomicUsize::new(0)),
        fail_retryably: true,
    };
    assert_eq!(
        worker
            .deliver_batch(&worker_pool, &smtp_rejected, 10)
            .await
            .expect("SMTP 4xx schedules retry"),
        0
    );

    let pinned: (String, String) = sqlx::query_as(
        "SELECT status, delivery_provider FROM core_identity_auth.email_outbox WHERE recipient = $1",
    )
    .bind(&recipient)
    .fetch_one(&worker_pool)
    .await
    .expect("provider pin must persist");
    assert_eq!(pinned, ("pending".into(), "smtp".into()));

    let resend = ProviderDelivery {
        provider: "resend",
        sent: Arc::new(AtomicUsize::new(0)),
        fail_retryably: false,
    };
    assert!(matches!(
        worker.deliver_batch(&worker_pool, &resend, 10).await,
        Err(
            ensambria_core::identity_authentication::email_outbox::EmailOutboxError::ProviderMismatch
        )
    ));
    assert_eq!(resend.sent.load(Ordering::SeqCst), 0);

    let smtp_recovery = ProviderDelivery {
        provider: "smtp",
        sent: Arc::new(AtomicUsize::new(0)),
        fail_retryably: false,
    };
    sqlx::query(
        "UPDATE core_identity_auth.email_outbox SET available_at = clock_timestamp() WHERE recipient = $1",
    )
    .bind(&recipient)
    .execute(&worker_pool)
    .await
    .expect("make SMTP retry due");
    assert_eq!(
        worker
            .deliver_batch(&worker_pool, &smtp_recovery, 10)
            .await
            .expect("retry same provider"),
        1
    );
    assert_eq!(smtp_recovery.sent.load(Ordering::SeqCst), 1);

    let after_drain = ProviderDelivery {
        provider: "resend",
        sent: Arc::new(AtomicUsize::new(0)),
        fail_retryably: false,
    };
    assert_eq!(
        worker
            .deliver_batch(&worker_pool, &after_drain, 10)
            .await
            .expect("provider may switch after queue drain"),
        0
    );

    runtime_pool.close().await;
    worker_pool.close().await;
}

#[tokio::test]
async fn outbox_enqueue_obeys_the_callers_transaction_boundary() {
    let _guard = EMAIL_OUTBOX_TEST_LOCK.lock().await;
    let (runtime_pool, worker_pool) = test_pools().await;
    let outbox = OutboxEmailDelivery::new(runtime_pool.clone());
    let recipient = format!("{}@example.test", Uuid::now_v7());

    let mut rolled_back = runtime_pool.begin().await.expect("transaction must begin");
    outbox
        .send_in_transaction(
            &mut rolled_back,
            EmailMessage {
                recipient: recipient.clone(),
                subject: "rollback test".into(),
                text_body: "one-time token [REDACTED]".into(),
            },
        )
        .await
        .expect("outbox insert must join the caller transaction");
    rolled_back
        .rollback()
        .await
        .expect("transaction must roll back");

    let after_rollback: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM core_identity_auth.email_outbox WHERE recipient = $1",
    )
    .bind(&recipient)
    .fetch_one(&worker_pool)
    .await
    .expect("inspect rolled-back outbox row");
    assert_eq!(after_rollback, 0);

    let mut committed = runtime_pool
        .begin()
        .await
        .expect("second transaction must begin");
    outbox
        .send_in_transaction(
            &mut committed,
            EmailMessage {
                recipient: recipient.clone(),
                subject: "commit test".into(),
                text_body: "one-time token [REDACTED]".into(),
            },
        )
        .await
        .expect("outbox insert must join the caller transaction");
    committed.commit().await.expect("transaction must commit");

    let after_commit: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM core_identity_auth.email_outbox WHERE recipient = $1",
    )
    .bind(&recipient)
    .fetch_one(&worker_pool)
    .await
    .expect("inspect committed outbox row");
    assert_eq!(after_commit, 1);

    sqlx::query(
        "UPDATE core_identity_auth.email_outbox SET status = 'dead', delivery_outcome = 'known', text_body = '[REDACTED]' WHERE recipient = $1 AND status = 'pending'",
    )
    .bind(&recipient)
    .execute(&worker_pool)
    .await
    .expect("clean up the committed test message");

    runtime_pool.close().await;
    worker_pool.close().await;
}
