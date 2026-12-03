use std::{error::Error, time::Duration};

use ensambria_aws_runtime_config::{PostgresSecret, TlsPaths, build_client, fetch_secret_from_env};
use ensambria_core::{
    identity_authentication::email_outbox::run_smtp_worker_from_env,
    observability::initialize_tracing,
    postgres::PgDatabaseConfiguration,
};

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    initialize_tracing()?;

    let aws_client = build_client().await;
    let tls = TlsPaths::from_env()?;
    let pg_secret: PostgresSecret =
        fetch_secret_from_env(&aws_client, "POSTGRES_SECRET_ID").await?;
    // Email worker uses the write endpoint (needs to update outbox state).
    let database_url = pg_secret.write_url(&tls.ca_bundle, &tls.cert, &tls.key);

    let pool = PgDatabaseConfiguration::from_env_with_url(
        &database_url,
        "CORE_EMAIL_WORKER_DATABASE_MAX_CONNECTIONS",
        "CORE_EMAIL_WORKER_DATABASE_ACQUIRE_TIMEOUT_MS",
        "CORE_EMAIL_WORKER_DATABASE_IDLE_TIMEOUT_MS",
        "CORE_EMAIL_WORKER_DATABASE_MAX_LIFETIME_MS",
    )?
    .connect()
    .await?;

    tracing::info!(
        event = "auth.email_worker.started",
        component = "backend-core",
        operation = "email_worker.start",
        result = "success"
    );
    run_smtp_worker_from_env(pool.clone(), Duration::from_secs(5), 25).await?;
    pool.close().await;
    Ok(())
}
