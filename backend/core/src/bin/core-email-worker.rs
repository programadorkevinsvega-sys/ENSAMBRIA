use std::{error::Error, time::Duration};

use ensambria_aws_runtime_config::{
    resolve_core_smtp_secret, resolve_postgres_pool_limit, resolve_postgres_url_for_role,
};
use ensambria_core::{
    identity_authentication::{email_outbox::run_smtp_worker, service::SmtpEmailDelivery},
    observability::initialize_tracing,
    postgres::PgDatabaseConfiguration,
};

#[derive(Clone, Debug, Eq, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SmtpSecret {
    host: String,
    port: u16,
    username: String,
    password: String,
    #[serde(rename = "from")]
    from_address: String,
}
/// Development-only SMTP override, accepted exclusively while the worker runs
/// with a direct database URL — the same CI/test injection condition that
/// already gates the PostgreSQL pool override. Staging systemd units never set
/// that variable and therefore always resolve SMTP through the broker-backed
/// secret; plaintext local credentials never reach staging.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum DevSmtpEnvError {
    MissingVariable(&'static str),
    InvalidPort,
}
fn dev_direct_url_override_is_active() -> bool {
    std::env::var("CORE_EMAIL_WORKER_DATABASE_URL").is_ok_and(|value| !value.is_empty())
}
fn smtp_secret_from_dev_env() -> Result<SmtpSecret, DevSmtpEnvError> {
    smtp_secret_from_lookup(|name| std::env::var(name).ok())
}
fn smtp_secret_from_lookup(
    lookup: impl Fn(&'static str) -> Option<String>,
) -> Result<SmtpSecret, DevSmtpEnvError> {
    let required = |name: &'static str| {
        lookup(name)
            .filter(|value| !value.trim().is_empty())
            .ok_or(DevSmtpEnvError::MissingVariable(name))
    };
    let port = required("CORE_SMTP_PORT")?
        .parse::<u16>()
        .map_err(|_| DevSmtpEnvError::InvalidPort)?;
    if port == 0 {
        return Err(DevSmtpEnvError::InvalidPort);
    }
    Ok(SmtpSecret {
        host: required("CORE_SMTP_HOST")?,
        port,
        username: required("CORE_SMTP_USERNAME")?,
        password: required("CORE_SMTP_PASSWORD")?,
        from_address: required("CORE_SMTP_FROM_ADDRESS")?,
    })
}
async fn load_smtp_delivery() -> Result<SmtpEmailDelivery, Box<dyn Error>> {
    let secret = if dev_direct_url_override_is_active() {
        let dev_secret = smtp_secret_from_dev_env().map_err(|error| {
            let message = match error {
                DevSmtpEnvError::MissingVariable(name) => {
                    format!("development SMTP override requires {name}")
                }
                DevSmtpEnvError::InvalidPort => {
                    "CORE_SMTP_PORT must be a non-zero TCP port".to_owned()
                }
            };
            std::io::Error::new(std::io::ErrorKind::InvalidInput, message)
        })?;
        tracing::warn!(
            event = "core.smtp.dev_env_override_enabled",
            component = "backend-core-email-worker",
            operation = "smtp.load",
            result = "development_only_credentials_from_env"
        );
        dev_secret
    } else {
        let secret_json = resolve_core_smtp_secret().await?;
        serde_json::from_str::<SmtpSecret>(&secret_json).map_err(|_| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "CORE SMTP secret is missing, invalid, or does not match its schema",
            )
        })?
    };
    Ok(SmtpEmailDelivery::new(
        &secret.host,
        secret.port,
        secret.username,
        secret.password,
        &secret.from_address,
    )
    .map_err(|_| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "CORE SMTP configuration contains invalid STARTTLS settings",
        )
    })?)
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

#[cfg(test)]
mod tests {
    use super::{DevSmtpEnvError, smtp_secret_from_lookup};
    fn lookup_with(values: &[(&'static str, &str)]) -> impl Fn(&'static str) -> Option<String> {
        let owned: std::collections::HashMap<&'static str, String> = values
            .iter()
            .map(|pair| (pair.0, pair.1.to_owned()))
            .collect();
        move |name| owned.get(name).cloned()
    }
    #[test]
    fn dev_smtp_override_requires_every_field_and_a_valid_port() {
        let empty = lookup_with(&[]);
        assert_eq!(
            smtp_secret_from_lookup(&empty),
            Err(DevSmtpEnvError::MissingVariable("CORE_SMTP_PORT"))
        );
        let host_only = lookup_with(&[("CORE_SMTP_HOST", "127.0.0.1")]);
        assert_eq!(
            smtp_secret_from_lookup(&host_only),
            Err(DevSmtpEnvError::MissingVariable("CORE_SMTP_PORT"))
        );
        let port_only = lookup_with(&[("CORE_SMTP_PORT", "1025")]);
        assert_eq!(
            smtp_secret_from_lookup(&port_only),
            Err(DevSmtpEnvError::MissingVariable("CORE_SMTP_HOST"))
        );
        let zero_port = lookup_with(&[("CORE_SMTP_HOST", "127.0.0.1"), ("CORE_SMTP_PORT", "0")]);
        assert_eq!(
            smtp_secret_from_lookup(&zero_port),
            Err(DevSmtpEnvError::InvalidPort)
        );
        let bad_port = lookup_with(&[
            ("CORE_SMTP_HOST", "127.0.0.1"),
            ("CORE_SMTP_PORT", "not-a-port"),
        ]);
        assert_eq!(
            smtp_secret_from_lookup(&bad_port),
            Err(DevSmtpEnvError::InvalidPort)
        );
        let complete = lookup_with(&[
            ("CORE_SMTP_HOST", "127.0.0.1"),
            ("CORE_SMTP_PORT", "1025"),
            ("CORE_SMTP_USERNAME", "dev-user"),
            ("CORE_SMTP_PASSWORD", "dev-pass"),
            ("CORE_SMTP_FROM_ADDRESS", "dev@example.test"),
        ]);
        let secret = smtp_secret_from_lookup(&complete).expect("complete override parses");
        assert_eq!(
            secret,
            super::SmtpSecret {
                host: "127.0.0.1".to_owned(),
                port: 1025,
                username: "dev-user".to_owned(),
                password: "dev-pass".to_owned(),
                from_address: "dev@example.test".to_owned()
            }
        );
        let missing_username = lookup_with(&[
            ("CORE_SMTP_HOST", "127.0.0.1"),
            ("CORE_SMTP_PORT", "1025"),
            ("CORE_SMTP_PASSWORD", "dev-pass"),
            ("CORE_SMTP_FROM_ADDRESS", "dev@example.test"),
        ]);
        assert_eq!(
            smtp_secret_from_lookup(&missing_username),
            Err(DevSmtpEnvError::MissingVariable("CORE_SMTP_USERNAME"))
        );
    }
}
