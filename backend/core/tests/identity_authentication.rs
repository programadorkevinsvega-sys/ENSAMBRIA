use std::{
    future::Future,
    pin::Pin,
    str::FromStr,
    sync::{Arc, Mutex},
    time::Duration,
};

use ensambria_core::{
    core_migrations::run_core_migrations_from_path,
    identity_authentication::{
        crypto::{
            password::{PasswordHash, hash_password, verify_password},
            secret_encryption::Aes256GcmSecretProtector,
            totp::TotpSecret,
        },
        service::{
            AuthenticationService, EmailDelivery, EmailDeliveryError, EmailMessage, LoginOutcome,
            unix_time_now,
        },
    },
    postgres::{ActorContext, ActorId, PgPoolConfiguration, create_pool},
};
use sqlx::{
    PgPool,
    postgres::{PgConnectOptions, PgPoolOptions},
    types::Uuid,
};

async fn test_pool() -> PgPool {
    let migration_url = std::env::var("CORE_TEST_MIGRATOR_DATABASE_URL")
        .expect("isolated PostgreSQL migration URL must be configured");
    let migrations = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations");
    if let Err(error) = run_core_migrations_from_path(&migration_url, &migrations).await {
        let source = std::error::Error::source(&error).map(|source| format!("{source:?}"));
        panic!(
            "CORE migrations must apply with the restricted migration identity: {error:?}; source={source:?}"
        );
    }
    let database_url = std::env::var("CORE_TEST_DATABASE_URL")
        .expect("isolated PostgreSQL runtime URL must be configured");
    let options =
        PgConnectOptions::from_str(&database_url).expect("isolated PostgreSQL URL must be valid");
    let config = PgPoolConfiguration::new(
        1,
        Duration::from_secs(3),
        Some(Duration::from_secs(30)),
        Some(Duration::from_secs(300)),
    )
    .expect("integration pool settings must be valid");
    create_pool(options, config)
        .await
        .expect("non-privileged PostgreSQL runtime must connect")
}

async fn set_actor(transaction: &mut sqlx::Transaction<'_, sqlx::Postgres>, actor: Uuid) {
    ActorContext::new(ActorId::new(actor))
        .establish(transaction)
        .await
        .expect("authenticated actor context must be established");
}

#[tokio::test]
async fn credentials_and_sessions_are_actor_scoped_and_pre_auth_lookup_is_narrow() {
    let pool = test_pool().await;
    let actor = Uuid::now_v7();
    let other_actor = Uuid::now_v7();
    let identity_id = actor;
    let session_id = Uuid::now_v7();
    let token_hash = vec![0x77_u8; 32];
    let email = format!("{identity_id}@example.test");
    let stored_hash = hash_password("correct horse battery staple").expect("Argon2id hash");
    let mut transaction = pool.begin().await.expect("transaction must begin");
    set_actor(&mut transaction, actor).await;

    sqlx::query(
        "INSERT INTO core_identity_auth.identities (id, email_normalized, email_display, status, email_verified_at) VALUES ($1, $2, $2, 'active', clock_timestamp())",
    )
    .bind(identity_id)
    .bind(&email)
    .execute(&mut *transaction)
    .await
    .expect("identity must be inserted under its actor context");
    sqlx::query(
        "INSERT INTO core_identity_auth.identity_credentials (identity_id, password_hash) VALUES ($1, $2)",
    )
    .bind(identity_id)
    .bind(stored_hash.as_str())
    .execute(&mut *transaction)
    .await
    .expect("Argon2id credential must be inserted under its actor context");
    sqlx::query(
        "INSERT INTO core_identity_auth.auth_sessions (id, identity_id, refresh_token_hash, expires_at) VALUES ($1, $2, $3, clock_timestamp() + interval '1 day')",
    )
    .bind(session_id)
    .bind(identity_id)
    .bind(&token_hash)
    .execute(&mut *transaction)
    .await
    .expect("opaque refresh session must be inserted under its actor context");
    transaction
        .commit()
        .await
        .expect("identity transaction must commit");

    let lookup: Option<(Uuid, String)> = sqlx::query_as(
        "SELECT identity_id, password_hash FROM core_identity_auth.auth_lookup_identity($1)",
    )
    .bind(&email)
    .fetch_optional(&pool)
    .await
    .expect("narrow pre-auth lookup must be executable");
    let (found_identity, phc) = lookup.expect("active verified identity must be found");
    assert_eq!(found_identity, identity_id);
    let restored = PasswordHash::from_phc(&phc).expect("PHC hash must be valid");
    assert!(verify_password("correct horse battery staple", &restored).expect("verify password"));

    let mut transaction = pool.begin().await.expect("second transaction must begin");
    set_actor(&mut transaction, other_actor).await;
    let visible_credentials: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM core_identity_auth.identity_credentials WHERE identity_id = $1",
    )
    .bind(identity_id)
    .fetch_one(&mut *transaction)
    .await
    .expect("credential lookup must be scoped");
    let visible_sessions: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM core_identity_auth.auth_sessions WHERE identity_id = $1",
    )
    .bind(identity_id)
    .fetch_one(&mut *transaction)
    .await
    .expect("session lookup must be scoped");
    assert_eq!(visible_credentials, 0);
    assert_eq!(visible_sessions, 0);
    transaction
        .rollback()
        .await
        .expect("test transaction must roll back");

    let direct_credentials: i64 =
        sqlx::query_scalar("SELECT count(*) FROM core_identity_auth.identity_credentials")
            .fetch_one(&pool)
            .await
            .expect("pre-auth direct credential reads must remain blocked by RLS");
    assert_eq!(direct_credentials, 0);
    pool.close().await;
}

struct FailingEmailDelivery;

impl EmailDelivery for FailingEmailDelivery {
    fn send<'a>(
        &'a self,
        _message: EmailMessage,
    ) -> Pin<Box<dyn Future<Output = Result<(), EmailDeliveryError>> + Send + 'a>> {
        Box::pin(std::future::ready(Err(EmailDeliveryError::permanent())))
    }
}

fn failing_authentication_service(pool: PgPool) -> AuthenticationService<FailingEmailDelivery> {
    let protector = Aes256GcmSecretProtector::new("test-kms-v1".into(), &[0x42; 32])
        .expect("test MFA key must be valid");
    AuthenticationService::new(
        pool,
        FailingEmailDelivery,
        protector,
        &[0x43; 32],
        "https://app.example.test".into(),
    )
    .expect("test authentication service configuration must be valid")
}

#[derive(Clone, Default)]
struct CapturingEmailDelivery {
    messages: Arc<Mutex<Vec<EmailMessage>>>,
}

impl CapturingEmailDelivery {
    fn token_from_latest_message(&self, marker: &str) -> String {
        let messages = self
            .messages
            .lock()
            .expect("email capture lock must be healthy");
        let body = messages
            .iter()
            .rev()
            .find(|message| message.text_body.contains(marker))
            .expect("expected transactional email must be delivered")
            .text_body
            .clone();
        body.split(marker)
            .nth(1)
            .and_then(|value| value.split_whitespace().next())
            .map(|value| value.trim_end_matches(|character: char| !character.is_ascii_hexdigit()))
            .filter(|value| value.len() == 64)
            .expect("email must contain a 256-bit opaque token")
            .to_owned()
    }
}

impl EmailDelivery for CapturingEmailDelivery {
    fn send<'a>(
        &'a self,
        message: EmailMessage,
    ) -> Pin<Box<dyn Future<Output = Result<(), EmailDeliveryError>> + Send + 'a>> {
        self.messages
            .lock()
            .expect("email capture lock must be healthy")
            .push(message);
        Box::pin(std::future::ready(Ok(())))
    }

    fn send_in_transaction<'a>(
        &'a self,
        _connection: &'a mut sqlx::PgConnection,
        message: EmailMessage,
    ) -> Pin<Box<dyn Future<Output = Result<(), EmailDeliveryError>> + Send + 'a>> {
        self.send(message)
    }
}

fn authentication_service(
    pool: PgPool,
    delivery: CapturingEmailDelivery,
) -> AuthenticationService<CapturingEmailDelivery> {
    let protector = Aes256GcmSecretProtector::new("test-kms-v1".into(), &[0x42; 32])
        .expect("test MFA key must be valid");
    AuthenticationService::new(
        pool,
        delivery,
        protector,
        &[0x43; 32],
        "https://app.example.test".into(),
    )
    .expect("test authentication service configuration must be valid")
}

#[tokio::test]
async fn transactional_email_delivery_failures_are_reported_to_callers() {
    let pool = test_pool().await;
    let migration_url = std::env::var("CORE_TEST_MIGRATOR_DATABASE_URL")
        .expect("isolated PostgreSQL migration URL must be configured");
    let inspection_pool = PgPoolOptions::new()
        .max_connections(1)
        .connect(&migration_url)
        .await
        .expect("migration identity must connect for privileged test inspection");
    sqlx::query("SET ROLE core_identity_auth_schema_owner")
        .execute(&inspection_pool)
        .await
        .expect("migration identity must assume the CORE schema owner for test inspection");
    let failing_service = failing_authentication_service(pool.clone());
    let registration_email = format!("{}@example.test", Uuid::now_v7());

    failing_service
        .register(
            &registration_email,
            Some("Delivery Failure Test"),
            "correct horse battery staple",
        )
        .await
        .expect("registration response must not reveal email delivery or account state");
    let persisted_failed_registration: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM core_identity_auth.identities WHERE email_normalized = $1",
    )
    .bind(&registration_email)
    .fetch_one(&pool)
    .await
    .expect("inspect failed registration");
    assert_eq!(
        persisted_failed_registration, 0,
        "failed transactional enqueue must roll back the identity and verification token"
    );
    failing_service
        .resend_verification(&registration_email)
        .await
        .expect("resend response must not reveal email delivery or account state");

    let capture = CapturingEmailDelivery::default();
    let working_service = authentication_service(pool.clone(), capture.clone());

    let pending_email = format!("{}@example.test", Uuid::now_v7());
    working_service
        .register(
            &pending_email,
            Some("Pending Verification Test"),
            "correct horse battery staple",
        )
        .await
        .expect("pending identity must be created with a queued verification message");
    let original_verification_token = capture.token_from_latest_message("verify-email?token=");
    failing_service
        .resend_verification(&pending_email)
        .await
        .expect("resend response must not reveal delivery or account state");
    let pending_tokens: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM core_identity_auth.identity_verification_tokens t JOIN core_identity_auth.identities i ON i.id = t.identity_id WHERE i.email_normalized = $1 AND t.consumed_at IS NULL",
    )
    .bind(&pending_email)
    .fetch_one(&inspection_pool)
    .await
    .expect("inspect pending verification token");
    assert_eq!(
        pending_tokens, 1,
        "failed resend enqueue must preserve the previous usable verification token"
    );
    working_service
        .verify_email(&original_verification_token)
        .await
        .expect("previous verification token must remain valid after failed resend");

    let recovery_email = format!("{}@example.test", Uuid::now_v7());
    working_service
        .register(
            &recovery_email,
            Some("Recovery Delivery Test"),
            "correct horse battery staple",
        )
        .await
        .expect("registration email must be captured");
    let verification_token = capture.token_from_latest_message("verify-email?token=");
    working_service
        .verify_email(&verification_token)
        .await
        .expect("captured verification token must activate the identity");

    failing_service
        .request_recovery(&recovery_email)
        .await
        .expect("recovery response must not reveal account existence or delivery status");
    let persisted_failed_recovery: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM core_identity_auth.account_recovery_tokens t JOIN core_identity_auth.identities i ON i.id = t.identity_id WHERE i.email_normalized = $1",
    )
    .bind(&recovery_email)
    .fetch_one(&inspection_pool)
    .await
    .expect("inspect failed recovery enqueue");
    assert_eq!(
        persisted_failed_recovery, 0,
        "failed transactional enqueue must roll back the recovery token"
    );
    inspection_pool.close().await;
    pool.close().await;
}

#[tokio::test]
async fn registration_login_refresh_reuse_and_recovery_are_single_use() {
    let pool = test_pool().await;
    let delivery = CapturingEmailDelivery::default();
    let service = authentication_service(pool.clone(), delivery.clone());
    let email = format!("{}@example.test", Uuid::now_v7());
    let initial_password = "correct horse battery staple";
    let replacement_password = "battery staple correct horse";

    service
        .register(&email, Some("Integration Test"), initial_password)
        .await
        .expect("registration must complete");
    let verification_token = delivery.token_from_latest_message("verify-email?token=");
    service
        .verify_email(&verification_token)
        .await
        .expect("email verification token must be consumable once");
    assert!(
        service.verify_email(&verification_token).await.is_err(),
        "email verification token must not be reusable"
    );

    let first_session = match service.login(&email, initial_password).await {
        Ok(LoginOutcome::Authenticated(session)) => session,
        _ => panic!("verified identity must authenticate without MFA"),
    };
    assert_eq!(
        service
            .authenticate_access_token(&first_session.access_token)
            .await
            .expect("issued access token must authenticate"),
        first_session.identity_id
    );

    let rotated_session = service
        .refresh_session(&first_session.refresh_token)
        .await
        .expect("refresh token must rotate");
    assert!(
        service
            .authenticate_access_token(&first_session.access_token)
            .await
            .is_err(),
        "rotated access token must no longer authenticate"
    );
    assert_eq!(
        service
            .refresh_session(&first_session.refresh_token)
            .await
            .unwrap_err(),
        ensambria_core::identity_authentication::service::AuthenticationError::RefreshReuseDetected,
        "reusing a rotated refresh token must be detected"
    );
    assert!(
        service
            .authenticate_access_token(&rotated_session.access_token)
            .await
            .is_err(),
        "refresh reuse must revoke the affected session family"
    );

    service
        .request_recovery(&email)
        .await
        .expect("recovery request must not disclose account existence");
    let recovery_token = delivery.token_from_latest_message("reset-password?token=");
    service
        .complete_recovery(&recovery_token, replacement_password)
        .await
        .expect("recovery token must replace the credential");
    assert!(
        service
            .complete_recovery(&recovery_token, initial_password)
            .await
            .is_err(),
        "recovery token must be single use"
    );
    assert!(
        service.login(&email, initial_password).await.is_err(),
        "old password must stop working after recovery"
    );
    let recovered_session = match service.login(&email, replacement_password).await {
        Ok(LoginOutcome::Authenticated(session)) => session,
        _ => panic!("recovered identity must authenticate with the replacement password"),
    };
    service
        .logout_all(&recovered_session.access_token)
        .await
        .expect("authenticated actor must revoke all of its sessions");
    assert!(
        service
            .authenticate_access_token(&recovered_session.access_token)
            .await
            .is_err(),
        "global logout must revoke the current session"
    );
    pool.close().await;
}

#[tokio::test]
async fn totp_enrollment_mfa_challenge_recovery_code_and_disable_complete() {
    let pool = test_pool().await;
    let delivery = CapturingEmailDelivery::default();
    let service = authentication_service(pool.clone(), delivery.clone());
    let email = format!("{}@example.test", Uuid::now_v7());
    let password = "correct horse battery staple";

    service
        .register(&email, Some("MFA Integration Test"), password)
        .await
        .expect("registration must complete");
    let verification_token = delivery.token_from_latest_message("verify-email?token=");
    let identity_id = service
        .verify_email(&verification_token)
        .await
        .expect("email verification must complete");
    let initial_session = match service.login(&email, password).await {
        Ok(LoginOutcome::Authenticated(session)) => session,
        _ => panic!("identity must authenticate before MFA enrollment"),
    };

    let enrollment_uri = service
        .begin_totp_enrollment(&initial_session.access_token, password)
        .await
        .expect("authenticated identity must begin TOTP enrollment");
    let encoded_secret = enrollment_uri
        .split("secret=")
        .nth(1)
        .and_then(|value| value.split('&').next())
        .expect("enrollment URI must contain a secret");
    let secret = TotpSecret::from_base32(encoded_secret)
        .expect("enrollment URI secret must be valid base32");
    let current_step = unix_time_now().expect("server clock must be available") / 30;
    let current_code = secret.code_at_step(current_step);
    let recovery_codes = service
        .confirm_totp_enrollment(&initial_session.access_token, password, &current_code)
        .await
        .expect("valid TOTP code must confirm enrollment");
    assert_eq!(recovery_codes.len(), 10);

    let challenge_token = match service.login(&email, password).await {
        Ok(LoginOutcome::MfaRequired { challenge_token }) => challenge_token,
        _ => panic!("enabled MFA must require a second factor"),
    };
    let invalid_totp_challenge_code = secret.code_at_step(current_step + 10);
    assert_eq!(
        service
            .verify_mfa_challenge(&challenge_token, &invalid_totp_challenge_code)
            .await
            .unwrap_err(),
        ensambria_core::identity_authentication::service::AuthenticationError::InvalidMfaFactor,
        "an invalid TOTP factor must be rejected without consuming the challenge"
    );

    let invalid_totp_challenge_code = secret.code_at_step(current_step + 10);
    assert_eq!(
        service
            .verify_mfa_challenge(&challenge_token, &invalid_totp_challenge_code)
            .await
            .unwrap_err(),
        ensambria_core::identity_authentication::service::AuthenticationError::InvalidMfaFactor,
        "an invalid TOTP factor must be rejected without consuming the challenge"
    );

    let totp_challenge_code = secret.code_at_step(current_step + 1);
    let mfa_session = service
        .verify_mfa_challenge(&challenge_token, &totp_challenge_code)
        .await
        .expect("valid TOTP code must complete the MFA challenge");
    assert_eq!(mfa_session.identity_id, identity_id);
    assert_eq!(
        service
            .verify_mfa_challenge(&challenge_token, &totp_challenge_code)
            .await
            .unwrap_err(),
        ensambria_core::identity_authentication::service::AuthenticationError::InvalidChallenge,
        "a consumed MFA challenge must not create a second session"
    );
    assert_eq!(
        service
            .verify_mfa_challenge(&challenge_token, &totp_challenge_code)
            .await
            .unwrap_err(),
        ensambria_core::identity_authentication::service::AuthenticationError::InvalidChallenge,
        "a consumed MFA challenge must not create a second session"
    );

    let next_challenge = match service.login(&email, password).await {
        Ok(LoginOutcome::MfaRequired { challenge_token }) => challenge_token,
        _ => panic!("subsequent login must still require MFA"),
    };
    let recovery_session = service
        .verify_mfa_challenge(&next_challenge, &recovery_codes[0])
        .await
        .expect("an unused recovery code must complete the MFA challenge");
    assert_eq!(recovery_session.identity_id, identity_id);

    let replay_challenge = match service.login(&email, password).await {
        Ok(LoginOutcome::MfaRequired { challenge_token }) => challenge_token,
        _ => panic!("MFA must remain enabled after recovery-code authentication"),
    };
    assert_eq!(
        service
            .verify_mfa_challenge(&replay_challenge, &recovery_codes[0])
            .await
            .unwrap_err(),
        ensambria_core::identity_authentication::service::AuthenticationError::InvalidMfaFactor,
        "a consumed MFA recovery code must not be reusable"
    );

    service
        .disable_totp(&recovery_session.access_token, password)
        .await
        .expect("current password and authenticated session must disable TOTP");
    assert!(matches!(
        service.login(&email, password).await,
        Ok(LoginOutcome::Authenticated(_))
    ));
    pool.close().await;
}

#[tokio::test]
async fn logging_out_one_session_does_not_revoke_other_sessions() {
    let pool = test_pool().await;
    let delivery = CapturingEmailDelivery::default();
    let service = authentication_service(pool.clone(), delivery.clone());
    let email = format!("{}@example.test", Uuid::now_v7());
    let password = "correct horse battery staple";

    service
        .register(&email, Some("Session Isolation Test"), password)
        .await
        .expect("registration must complete");
    let verification_token = delivery.token_from_latest_message("verify-email?token=");
    let identity_id = service
        .verify_email(&verification_token)
        .await
        .expect("identity must be verified");

    let first_session = match service.login(&email, password).await {
        Ok(LoginOutcome::Authenticated(session)) => session,
        _ => panic!("verified identity must authenticate"),
    };
    let second_session = match service.login(&email, password).await {
        Ok(LoginOutcome::Authenticated(session)) => session,
        _ => panic!("a second independent session must be issued"),
    };
    assert_ne!(first_session.session_id, second_session.session_id);

    service
        .logout(&first_session.access_token)
        .await
        .expect("logout must revoke the selected session");

    assert_eq!(
        service
            .authenticate_access_token(&first_session.access_token)
            .await
            .unwrap_err(),
        ensambria_core::identity_authentication::service::AuthenticationError::InvalidAccessToken,
        "the logged-out session must no longer authenticate"
    );
    assert_eq!(
        service
            .authenticate_access_token(&second_session.access_token)
            .await
            .expect("logging out one session must preserve the other"),
        identity_id
    );

    service
        .logout_all(&second_session.access_token)
        .await
        .expect("logout-all must still revoke every session for the identity");
    assert!(
        service
            .authenticate_access_token(&second_session.access_token)
            .await
            .is_err(),
        "logout-all must revoke the remaining session"
    );
    pool.close().await;
}

#[tokio::test]
async fn logging_out_one_session_does_not_revoke_other_sessions() {
    let pool = test_pool().await;
    let delivery = CapturingEmailDelivery::default();
    let service = authentication_service(pool.clone(), delivery.clone());
    let email = format!("{}@example.test", Uuid::now_v7());
    let password = "correct horse battery staple";

    service
        .register(&email, Some("Session Isolation Test"), password)
        .await
        .expect("registration must complete");
    let verification_token = delivery.token_from_latest_message("verify-email?token=");
    let identity_id = service
        .verify_email(&verification_token)
        .await
        .expect("identity must be verified");

    let first_session = match service.login(&email, password).await {
        Ok(LoginOutcome::Authenticated(session)) => session,
        _ => panic!("verified identity must authenticate"),
    };
    let second_session = match service.login(&email, password).await {
        Ok(LoginOutcome::Authenticated(session)) => session,
        _ => panic!("a second independent session must be issued"),
    };
    assert_ne!(first_session.session_id, second_session.session_id);

    service
        .logout(&first_session.access_token)
        .await
        .expect("logout must revoke the selected session");

    assert_eq!(
        service
            .authenticate_access_token(&first_session.access_token)
            .await
            .unwrap_err(),
        ensambria_core::identity_authentication::service::AuthenticationError::InvalidAccessToken,
        "the logged-out session must no longer authenticate"
    );
    assert_eq!(
        service
            .authenticate_access_token(&second_session.access_token)
            .await
            .expect("logging out one session must preserve the other"),
        identity_id
    );

    service
        .logout_all(&second_session.access_token)
        .await
        .expect("logout-all must still revoke every session for the identity");
    assert!(
        service
            .authenticate_access_token(&second_session.access_token)
            .await
            .is_err(),
        "logout-all must revoke the remaining session"
    );
    pool.close().await;
}

#[tokio::test]
async fn repeated_password_failures_lock_the_identity_even_with_the_correct_password() {
    let pool = test_pool().await;
    let delivery = CapturingEmailDelivery::default();
    let service = authentication_service(pool.clone(), delivery.clone());
    let email = format!("{}@example.test", Uuid::now_v7());
    let password = "correct horse battery staple";

    service
        .register(&email, Some("Lockout Test"), password)
        .await
        .expect("registration must complete");
    let verification_token = delivery.token_from_latest_message("verify-email?token=");
    service
        .verify_email(&verification_token)
        .await
        .expect("identity must be verified");

    for _ in 0..5 {
        assert!(matches!(
            service.login(&email, "incorrect password").await,
            Err(ensambria_core::identity_authentication::service::AuthenticationError::InvalidCredentials)
        ));
    }
    assert!(matches!(
        service.login(&email, password).await,
        Err(ensambria_core::identity_authentication::service::AuthenticationError::TemporarilyLocked)
    ), "the correct password must not bypass an active lockout");

    pool.close().await;
}
