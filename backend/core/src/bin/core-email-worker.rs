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
    InvalidInsecureFlag,
    InsecureSmtpRequiresDevelopment,
    InsecureSmtpRequiresLoopback,
}

fn development_insecure_smtp_allowed(
    environment: Option<&str>,
    flag: Option<&str>,
    host: &str,
) -> Result<bool, DevSmtpEnvError> {
    match flag {
        None => Ok(false),
        Some("1") => {
            if environment != Some("development") {
                return Err(DevSmtpEnvError::InsecureSmtpRequiresDevelopment);
            }
            let host = host.trim();
            let loopback = host.eq_ignore_ascii_case("localhost")
                || host
                    .parse::<std::net::IpAddr>()
                    .is_ok_and(|address| address.is_loopback());
            if !loopback {
                return Err(DevSmtpEnvError::InsecureSmtpRequiresLoopback);
            }
            Ok(true)
        }
        Some(_) => Err(DevSmtpEnvError::InvalidInsecureFlag),
    }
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
    let direct_override = dev_direct_url_override_is_active();
    let environment = std::env::var("ENSAMBRIA_ENV").ok();
    let insecure_flag = std::env::var("CORE_SMTP_ALLOW_INSECURE").ok();
    if insecure_flag.is_some() && !direct_override {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "CORE_SMTP_ALLOW_INSECURE is only accepted with the development direct SMTP/DB override",
        )
        .into());
    }

    let secret = if direct_override {
        let dev_secret = smtp_secret_from_dev_env().map_err(|error| {
            let message = match error {
                DevSmtpEnvError::MissingVariable(name) => {
                    format!("development SMTP override requires {name}")
                }
                DevSmtpEnvError::InvalidPort => {
                    "CORE_SMTP_PORT must be a non-zero TCP port".to_owned()
                }
                DevSmtpEnvError::InvalidInsecureFlag => {
                    "CORE_SMTP_ALLOW_INSECURE must be exactly 1 when set".to_owned()
                }
                DevSmtpEnvError::InsecureSmtpRequiresDevelopment => {
                    "CORE_SMTP_ALLOW_INSECURE requires ENSAMBRIA_ENV=development".to_owned()
                }
                DevSmtpEnvError::InsecureSmtpRequiresLoopback => {
                    "insecure development SMTP requires a loopback host".to_owned()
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

    let insecure = development_insecure_smtp_allowed(
        environment.as_deref(),
        insecure_flag.as_deref(),
        &secret.host,
    )
    .map_err(|error| {
        let message = match error {
            DevSmtpEnvError::MissingVariable(name) => {
                format!("development SMTP override requires {name}")
            }
            DevSmtpEnvError::InvalidPort => "CORE_SMTP_PORT must be a non-zero TCP port".to_owned(),
            DevSmtpEnvError::InvalidInsecureFlag => {
                "CORE_SMTP_ALLOW_INSECURE must be exactly 1 when set".to_owned()
            }
            DevSmtpEnvError::InsecureSmtpRequiresDevelopment => {
                "CORE_SMTP_ALLOW_INSECURE requires ENSAMBRIA_ENV=development".to_owned()
            }
            DevSmtpEnvError::InsecureSmtpRequiresLoopback => {
                "insecure development SMTP requires a loopback host".to_owned()
            }
        };
        std::io::Error::new(std::io::ErrorKind::InvalidInput, message)
    })?;

    let delivery = if insecure {
        SmtpEmailDelivery::new_development_insecure(
            &secret.host,
            secret.port,
            secret.username,
            secret.password,
            &secret.from_address,
        )
    } else {
        SmtpEmailDelivery::new(
            &secret.host,
            secret.port,
            secret.username,
            secret.password,
            &secret.from_address,
        )
    };
    delivery.map_err(|_| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "CORE SMTP configuration is invalid or violates the environment transport policy",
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

#[cfg(test)]
mod tests {
    use super::{DevSmtpEnvError, development_insecure_smtp_allowed, smtp_secret_from_lookup};
    fn lookup_with(values: &[(&'static str, &str)]) -> impl Fn(&'static str) -> Option<String> {
        let owned: std::collections::HashMap<&'static str, String> = values
            .iter()
            .map(|pair| (pair.0, pair.1.to_owned()))
            .collect();
        move |name| owned.get(name).cloned()
    }
    #[test]
    fn insecure_smtp_is_development_only_and_loopback_only() {
        assert_eq!(
            development_insecure_smtp_allowed(Some("development"), Some("1"), "127.0.0.1"),
            Ok(true)
        );
        assert_eq!(
            development_insecure_smtp_allowed(Some("development"), Some("1"), "localhost"),
            Ok(true)
        );
        assert_eq!(
            development_insecure_smtp_allowed(Some("staging"), Some("1"), "127.0.0.1"),
            Err(DevSmtpEnvError::InsecureSmtpRequiresDevelopment)
        );
        assert_eq!(
            development_insecure_smtp_allowed(Some("production"), Some("1"), "localhost"),
            Err(DevSmtpEnvError::InsecureSmtpRequiresDevelopment)
        );
        assert_eq!(
            development_insecure_smtp_allowed(Some("development"), Some("1"), "smtp.example.test"),
            Err(DevSmtpEnvError::InsecureSmtpRequiresLoopback)
        );
        assert_eq!(
            development_insecure_smtp_allowed(Some("development"), Some("true"), "127.0.0.1"),
            Err(DevSmtpEnvError::InvalidInsecureFlag)
        );
        assert_eq!(
            development_insecure_smtp_allowed(Some("development"), None, "127.0.0.1"),
            Ok(false)
        );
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
