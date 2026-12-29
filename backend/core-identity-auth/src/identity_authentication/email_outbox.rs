use std::{future::Future, pin::Pin, time::Duration};

use sqlx::PgPool;
use uuid::Uuid;

use super::service::{EmailDelivery, EmailDeliveryError, EmailMessage, SmtpEmailDelivery};

const MAX_ATTEMPTS: i32 = 10;
const LEASE_SECONDS: i64 = 120;

#[derive(Clone)]
pub struct OutboxEmailDelivery {
    pool: PgPool,
}

impl OutboxEmailDelivery {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

impl EmailDelivery for OutboxEmailDelivery {
    fn send<'a>(
        &'a self,
        message: EmailMessage,
    ) -> Pin<Box<dyn Future<Output = Result<(), EmailDeliveryError>> + Send + 'a>> {
        Box::pin(async move {
            sqlx::query(
                "INSERT INTO core_identity_auth.email_outbox (id, recipient, subject, text_body) VALUES ($1, $2, $3, $4)",
            )
            .bind(Uuid::now_v7())
            .bind(message.recipient)
            .bind(message.subject)
            .bind(message.text_body)
            .execute(&self.pool)
            .await
            .map_err(|_| EmailDeliveryError::permanent())?;
            Ok(())
        })
    }

    fn send_in_transaction<'a>(
        &'a self,
        connection: &'a mut sqlx::PgConnection,
        message: EmailMessage,
    ) -> Pin<Box<dyn Future<Output = Result<(), EmailDeliveryError>> + Send + 'a>> {
        Box::pin(async move {
            sqlx::query(
                "INSERT INTO core_identity_auth.email_outbox (id, recipient, subject, text_body) VALUES ($1, $2, $3, $4)",
            )
            .bind(Uuid::now_v7())
            .bind(message.recipient)
            .bind(message.subject)
            .bind(message.text_body)
            .execute(connection)
            .await
            .map_err(|_| EmailDeliveryError::permanent())?;
            Ok(())
        })
    }
}

/// Runs the worker with the configured email transport.
pub async fn run_email_worker<D: EmailDelivery>(
    pool: PgPool,
    delivery: D,
    poll_interval: Duration,
    batch_size: i64,
) -> Result<(), EmailOutboxError> {
    EmailOutboxWorker
        .run(pool, delivery, poll_interval, batch_size)
        .await
}

/// Backwards-compatible SMTP entry point for existing callers.
pub async fn run_smtp_worker(
    pool: PgPool,
    smtp: SmtpEmailDelivery,
    poll_interval: Duration,
    batch_size: i64,
) -> Result<(), EmailOutboxError> {
    run_email_worker(pool, smtp, poll_interval, batch_size).await
}

#[derive(Debug, Clone, Copy, Default)]
pub struct EmailOutboxWorker;

impl EmailOutboxWorker {
    /// Claims and delivers up to `limit` messages. Expired leases are reclaimed after crashes.
    pub async fn deliver_batch<D: EmailDelivery>(
        &self,
        pool: &PgPool,
        delivery: &D,
        limit: i64,
    ) -> Result<usize, EmailOutboxError> {
        if !(1..=500).contains(&limit) {
            return Err(EmailOutboxError::InvalidBatchSize);
        }

        let idempotent_provider = delivery.supports_idempotent_retries();
        let provider_name = delivery.provider_name();

        if let Some(provider_name) = provider_name {
            let has_other_provider_work: bool = sqlx::query_scalar(
                "SELECT EXISTS (
                    SELECT 1
                    FROM core_identity_auth.email_outbox
                    WHERE status IN ('pending', 'processing')
                      AND delivery_provider IS NOT NULL
                      AND delivery_provider <> $1
                )",
            )
            .bind(provider_name)
            .fetch_one(pool)
            .await
            .map_err(|_| EmailOutboxError::Storage)?;
            if has_other_provider_work {
                return Err(EmailOutboxError::ProviderMismatch);
            }
        }

        // For SMTP and any adapter without provider-enforced idempotency, an
        // expired in-flight lease is ambiguous: the relay may already have
        // accepted DATA. Mark it terminal instead of sending it a second time.
        // For Resend, retries are safe only while the first durable attempt is
        // within the provider's 24-hour idempotency retention (23h safety window).
        sqlx::query(
            "UPDATE core_identity_auth.email_outbox
             SET status = 'dead',
                 delivery_provider = COALESCE(delivery_provider, $3),
                 delivery_outcome = 'unknown',
                 locked_until = NULL,
                 text_body = '[REDACTED]',
                 last_error = 'delivery outcome unknown; automatic retry suppressed to prevent duplicate email'
             WHERE (
                 status = 'processing'
                 AND locked_until <= clock_timestamp()
                 AND (
                     NOT $1
                     OR first_attempt_at IS NULL
                     OR first_attempt_at <= clock_timestamp() - interval '23 hours'
                     OR attempts >= $2
                 )
             ) OR (
                 $1
                 AND status = 'pending'
                 AND first_attempt_at IS NOT NULL
                 AND first_attempt_at <= clock_timestamp() - interval '23 hours'
             )",
        )
        .bind(idempotent_provider)
        .bind(MAX_ATTEMPTS)
        .bind(provider_name)
        .execute(pool)
        .await
        .map_err(|_| EmailOutboxError::Storage)?;

        let mut delivered = 0;
        for _ in 0..limit {
            let message = sqlx::query_as::<_, (Uuid, String, String, String, i32)>(
                "WITH candidates AS (
                    SELECT id
                    FROM core_identity_auth.email_outbox
                    WHERE (
                        (status = 'pending' AND available_at <= clock_timestamp())
                        OR (
                            $3
                            AND status = 'processing'
                            AND locked_until <= clock_timestamp()
                            AND first_attempt_at > clock_timestamp() - interval '23 hours'
                        )
                    )
                    AND attempts < $1
                    AND ($4::text IS NULL OR delivery_provider IS NULL OR delivery_provider = $4)
                    ORDER BY available_at, created_at
                    LIMIT 1
                    FOR UPDATE SKIP LOCKED
                 )
                 UPDATE core_identity_auth.email_outbox AS outbox
                 SET status = 'processing',
                     delivery_provider = COALESCE(delivery_provider, $4),
                     attempts = attempts + 1,
                     first_attempt_at = COALESCE(first_attempt_at, clock_timestamp()),
                     locked_until = clock_timestamp() + ($2 * interval '1 second')
                 FROM candidates
                 WHERE outbox.id = candidates.id
                 RETURNING outbox.id, outbox.recipient, outbox.subject, outbox.text_body, outbox.attempts",
            )
            .bind(MAX_ATTEMPTS)
            .bind(LEASE_SECONDS)
            .bind(idempotent_provider)
            .bind(provider_name)
            .fetch_optional(pool)
            .await
            .map_err(|_| EmailOutboxError::Storage)?;

            let Some((id, recipient, subject, text_body, attempts)) = message else {
                break;
            };

            let message = EmailMessage {
                recipient,
                subject,
                text_body,
            };
            match delivery.send_with_id(id, message).await {
                Ok(()) => {
                    sqlx::query(
                        "UPDATE core_identity_auth.email_outbox
                         SET status = 'sent',
                             sent_at = clock_timestamp(),
                             delivery_outcome = 'known',
                             locked_until = NULL,
                             last_error = NULL,
                             text_body = '[REDACTED]'
                         WHERE id = $1 AND status = 'processing'",
                    )
                    .bind(id)
                    .execute(pool)
                    .await
                    .map_err(|_| EmailOutboxError::Storage)?;
                    delivered += 1;
                }
                Err(error) => {
                    let delay_seconds = 30_i64.saturating_mul(1_i64 << attempts.min(10));
                    let retryable = error.failure()
                        == super::service::EmailDeliveryFailure::Retryable
                        && attempts < MAX_ATTEMPTS;
                    let (status, outcome, redact, last_error) = match error.failure() {
                        super::service::EmailDeliveryFailure::Retryable if retryable => (
                            "pending",
                            if idempotent_provider {
                                "unknown"
                            } else {
                                "known"
                            },
                            false,
                            "email delivery is safe to retry with the same provider idempotency key or after an explicit SMTP 4yz rejection",
                        ),
                        super::service::EmailDeliveryFailure::Retryable => (
                            "dead",
                            if idempotent_provider {
                                "unknown"
                            } else {
                                "known"
                            },
                            true,
                            "email delivery retry limit exhausted",
                        ),
                        super::service::EmailDeliveryFailure::Permanent => (
                            "dead",
                            "known",
                            true,
                            "email provider permanently rejected the request",
                        ),
                        super::service::EmailDeliveryFailure::Unknown => (
                            "dead",
                            "unknown",
                            true,
                            "delivery outcome unknown; automatic retry suppressed to prevent duplicate email",
                        ),
                    };
                    sqlx::query(
                        "UPDATE core_identity_auth.email_outbox
                         SET status = $2,
                             delivery_outcome = $3,
                             text_body = CASE WHEN $4 THEN '[REDACTED]' ELSE text_body END,
                             available_at = clock_timestamp() + ($5 * interval '1 second'),
                             locked_until = NULL,
                             last_error = $6
                         WHERE id = $1 AND status = 'processing'",
                    )
                    .bind(id)
                    .bind(status)
                    .bind(outcome)
                    .bind(redact)
                    .bind(delay_seconds.min(86_400))
                    .bind(last_error)
                    .execute(pool)
                    .await
                    .map_err(|_| EmailOutboxError::Storage)?;
                }
            }
        }
        Ok(delivered)
    }

    pub async fn run<D: EmailDelivery>(
        &self,
        pool: PgPool,
        delivery: D,
        poll_interval: Duration,
        batch_size: i64,
    ) -> Result<(), EmailOutboxError> {
        if poll_interval.is_zero() {
            return Err(EmailOutboxError::InvalidPollInterval);
        }
        loop {
            self.deliver_batch(&pool, &delivery, batch_size).await?;
            tokio::time::sleep(poll_interval).await;
        }
    }
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum EmailOutboxError {
    InvalidBatchSize,
    InvalidPollInterval,
    ProviderMismatch,
    Storage,
}

impl std::fmt::Display for EmailOutboxError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::InvalidBatchSize => "email outbox batch size must be between 1 and 500",
            Self::InvalidPollInterval => "email outbox poll interval must be positive",
            Self::ProviderMismatch => "email outbox contains pending messages pinned to a different provider; drain the queue before switching CORE_EMAIL_PROVIDER",
            Self::Storage => "email outbox persistence operation failed",
        })
    }
}
impl std::error::Error for EmailOutboxError {}
