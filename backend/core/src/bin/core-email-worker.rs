use std::{error::Error, time::Duration};

use ensambria_aws_runtime_config::{
    resolve_core_smtp_secret, resolve_postgres_pool_limit, resolve_postgres_url_for_role,
};
use ensambria_core::{
    identity_authentication::{email_outbox::run_smtp_worker, service::SmtpEmailDelivery},
    observability::initialize_tracing,
    postgres::PgDatabaseConfiguration,
};

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SmtpSecret {
    host: String,
    port: u16,
    username: String,
    password: String,
    #[serde(rename = "from")]
    from_address: String,
}

async fn load_smtp_delivery() -> Result<SmtpEmailDelivery, Box<dyn Error>> {
    let secret_json = resolve_core_smtp_secret().await?;
    let secret: SmtpSecret = serde_json::from_str(&secret_json).map_err(|_| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "CORE SMTP secret is missing, invalid, or does not match its schema",
        )
    })?;
    SmtpEmailDelivery::new(
        &secret.host,
        secret.port,
        secret.username,
        secret.password,
        &secret.from_address,
    )
    .map_err(|_| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "CORE SMTP secret contains invalid STARTTLS configuration",
        )
        .into()
    })
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    initialize_tracing()?;

    let arguments = std::env::args().skip(1).collect::<Vec<_>>();
    let check_only = arguments.len() == 1 && arguments[0] == "--check-smtp-config";
    if !arguments.is_empty() && !check_only {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "unsupported core-email-worker argument",
        )
        .into());
    }

    // The broker validates the worker UID and returns only the fixed SMTP secret.
    // Validate it before contacting PostgreSQL or applying deployment migrations.
    let smtp = load_smtp_delivery().await?;
    if check_only {
        println!("smtp_configuration=valid");
        return Ok(());
    }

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
