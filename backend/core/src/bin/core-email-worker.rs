use std::{error::Error, time::Duration};

use ensambria_aws_runtime_config::{resolve_postgres_pool_limit, resolve_postgres_url_for_role};
use ensambria_core::{
    identity_authentication::{
        email_outbox::run_smtp_worker,
        service::SmtpEmailDelivery,
    },
    observability::initialize_tracing,
    postgres::PgDatabaseConfiguration,
};

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    let arguments = std::env::args().skip(1).collect::<Vec<_>>();
    if arguments.len() == 1 && arguments[0] == "--check-smtp-config" {
        SmtpEmailDelivery::from_env().map_err(|_| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "CORE_SMTP_* configuration is missing, contains an unresolved placeholder, or is invalid",
            )
        })?;
        println!("smtp_configuration=valid");
        return Ok(());
    }
    if !arguments.is_empty() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "unsupported core-email-worker argument",
        )
        .into());
    }

    initialize_tracing()?;

    // Validate SMTP before contacting SSM/PostgreSQL. A bad mail configuration
    // must not be reported after a successful database connection or migration.
    let smtp = SmtpEmailDelivery::from_env().map_err(|_| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "CORE_SMTP_* configuration is missing, contains an unresolved placeholder, or is invalid",
        )
    })?;

    let database_url = resolve_postgres_url_for_role(
        "core_email_worker",
        "CORE_EMAIL_WORKER_DATABASE_URL",
        "backend-core",
    )
    .await?;
    let max_connections = resolve_postgres_pool_limit(
        "worker-pool-max",
        "CORE_EMAIL_WORKER_DATABASE_MAX_CONNECTIONS",
        "CORE_EMAIL_WORKER_DATABASE_URL",
        3,
    )
    .await?;
    let pool =
        PgDatabaseConfiguration::from_url_with_max_connections(&database_url, max_connections)?
            .connect()
            .await?;

    tracing::info!(
        event = "auth.email_worker.started",
        component = "backend-core",
        operation = "email_worker.start",
        result = "success"
    );
    run_smtp_worker(pool.clone(), smtp, Duration::from_secs(5), 25).await?;
    pool.close().await;
    Ok(())
}
