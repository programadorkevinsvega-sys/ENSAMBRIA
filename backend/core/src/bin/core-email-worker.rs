use std::{error::Error, future::Future, path::Path, pin::Pin, time::Duration};

use ensambria_aws_runtime_config::{
    resolve_core_resend_secret, resolve_core_smtp_secret, resolve_postgres_pool_limit,
    resolve_postgres_url_for_role,
};
use ensambria_core::{
    identity_authentication::{
        email_outbox::run_email_worker,
        resend::ResendEmailDelivery,
        service::{EmailDelivery, EmailDeliveryError, EmailMessage, SmtpEmailDelivery},
    },
    observability::initialize_tracing,
    postgres::PgDatabaseConfiguration,
};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum EmailProvider {
    Smtp,
    Resend,
}

impl EmailProvider {
    fn parse(value: Option<&str>) -> Result<Self, std::io::Error> {
        match value {
            None | Some("smtp") => Ok(Self::Smtp),
            Some("resend") => Ok(Self::Resend),
            Some(_) => Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "CORE_EMAIL_PROVIDER must be exactly smtp or resend",
            )),
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Smtp => "smtp",
            Self::Resend => "resend",
        }
    }
}

struct ConfiguredEmailDelivery {
    inner: Box<dyn EmailDelivery>,
}

impl EmailDelivery for ConfiguredEmailDelivery {
    fn send<'a>(
        &'a self,
        message: EmailMessage,
    ) -> Pin<Box<dyn Future<Output = Result<(), EmailDeliveryError>> + Send + 'a>> {
        self.inner.send(message)
    }

    fn send_with_id<'a>(
        &'a self,
        message_id: Uuid,
        message: EmailMessage,
    ) -> Pin<Box<dyn Future<Output = Result<(), EmailDeliveryError>> + Send + 'a>> {
        self.inner.send_with_id(message_id, message)
    }

    fn supports_idempotent_retries(&self) -> bool {
        self.inner.supports_idempotent_retries()
    }

    fn provider_name(&self) -> Option<&'static str> {
        self.inner.provider_name()
    }
}

#[derive(Eq, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ResendSecret {
    api_key: String,
    #[serde(rename = "from")]
    from_address: String,
}

impl std::fmt::Debug for ResendSecret {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ResendSecret")
            .field("api_key", &"[REDACTED]")
            .field("from_address", &self.from_address)
            .finish()
    }
}

fn parse_resend_secret(secret_json: &str) -> Result<ResendSecret, std::io::Error> {
    serde_json::from_str::<ResendSecret>(secret_json).map_err(|_| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "CORE Resend secret is missing, invalid, or does not match its schema",
        )
    })
}

#[derive(Eq, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SmtpSecret {
    host: String,
    port: u16,
    username: String,
    password: String,
    #[serde(rename = "from")]
    from_address: String,
}

impl std::fmt::Debug for SmtpSecret {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SmtpSecret")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("username", &self.username)
            .field("password", &"[REDACTED]")
            .field("from_address", &self.from_address)
            .finish()
    }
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
fn load_development_resend_secret() -> Result<ResendSecret, Box<dyn Error>> {
    let directory = std::env::var_os("CREDENTIALS_DIRECTORY").ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "development Resend systemd credential directory is unavailable",
        )
    })?;
    let path = Path::new(&directory).join("resend-secret.json");
    let secret_json = std::fs::read_to_string(path)?;
    Ok(parse_resend_secret(&secret_json)?)
}

async fn load_resend_delivery() -> Result<ResendEmailDelivery, Box<dyn Error>> {
    let secret = if dev_direct_url_override_is_active() {
        let secret = load_development_resend_secret()?;
        tracing::warn!(
            event = "core.email.dev_env_override_enabled",
            component = "backend-core-email-worker",
            operation = "resend.load",
            result = "development_only_credentials_loaded"
        );
        secret
    } else {
        let secret_json = resolve_core_resend_secret().await?;
        parse_resend_secret(&secret_json)?
    };

    ResendEmailDelivery::new(secret.api_key, &secret.from_address).map_err(|_| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "CORE Resend configuration is invalid",
        )
        .into()
    })
}

async fn load_email_delivery(
    provider: EmailProvider,
) -> Result<ConfiguredEmailDelivery, Box<dyn Error>> {
    let inner: Box<dyn EmailDelivery> = match provider {
        EmailProvider::Smtp => Box::new(load_smtp_delivery().await?),
        EmailProvider::Resend => Box::new(load_resend_delivery().await?),
    };
    Ok(ConfiguredEmailDelivery { inner })
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    initialize_tracing()?;

    let arguments = std::env::args().skip(1).collect::<Vec<_>>();
    let check_only = arguments.len() == 1
        && matches!(
            arguments[0].as_str(),
            "--check-email-config" | "--check-smtp-config"
        );
    if !arguments.is_empty() && !check_only {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "unsupported core-email-worker argument",
        )
        .into());
    }

    let provider_value = std::env::var("CORE_EMAIL_PROVIDER").ok();
    let provider = EmailProvider::parse(provider_value.as_deref())?;

    // Fetch and validate only the selected provider's secret through the UID
    // broker before contacting PostgreSQL or applying deployment migrations.
    let delivery = load_email_delivery(provider).await?;
    if check_only {
        println!("email_provider={}", provider.as_str());
        println!("email_configuration=valid");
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
    run_email_worker(pool.clone(), delivery, Duration::from_secs(5), 25).await?;
    pool.close().await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{
        DevSmtpEnvError, EmailProvider, development_insecure_smtp_allowed, parse_resend_secret,
        smtp_secret_from_lookup,
    };
    fn lookup_with(values: &[(&'static str, &str)]) -> impl Fn(&'static str) -> Option<String> {
        let owned: std::collections::HashMap<&'static str, String> = values
            .iter()
            .map(|pair| (pair.0, pair.1.to_owned()))
            .collect();
        move |name| owned.get(name).cloned()
    }
    #[test]
    fn email_provider_defaults_to_smtp_and_rejects_unknown_values() {
        assert_eq!(
            EmailProvider::parse(None).expect("default"),
            EmailProvider::Smtp
        );
        assert_eq!(
            EmailProvider::parse(Some("smtp")).expect("SMTP"),
            EmailProvider::Smtp
        );
        assert_eq!(
            EmailProvider::parse(Some("resend")).expect("Resend"),
            EmailProvider::Resend
        );
        assert!(EmailProvider::parse(Some("SMTP")).is_err());
        assert!(EmailProvider::parse(Some("mailgun")).is_err());
        assert!(EmailProvider::parse(Some("")).is_err());
    }

    #[test]
    fn provider_secret_debug_output_redacts_credentials() {
        let resend = parse_resend_secret(
            r#"{"api_key":"re_test_private_value","from":"no-reply@example.test"}"#,
        )
        .expect("valid Resend secret");
        let resend_debug = format!("{resend:?}");
        assert!(resend_debug.contains("[REDACTED]"));
        assert!(!resend_debug.contains("re_test_private_value"));

        let smtp = super::SmtpSecret {
            host: "smtp.example.test".to_owned(),
            port: 587,
            username: "smtp-user".to_owned(),
            password: "smtp-private-value".to_owned(),
            from_address: "no-reply@example.test".to_owned(),
        };
        let smtp_debug = format!("{smtp:?}");
        assert!(smtp_debug.contains("[REDACTED]"));
        assert!(!smtp_debug.contains("smtp-private-value"));
    }

    #[test]
    fn resend_secret_parser_requires_exact_secret_schema() {
        let valid = r#"{"api_key":"re_test_key","from":"no-reply@example.test"}"#;
        assert_eq!(
            parse_resend_secret(valid).expect("valid Resend credential"),
            super::ResendSecret {
                api_key: "re_test_key".to_owned(),
                from_address: "no-reply@example.test".to_owned(),
            }
        );
        assert!(parse_resend_secret(r#"{"api_key":"re_test_key"}"#).is_err());
        assert!(
            parse_resend_secret(
                r#"{"api_key":"re_test_key","from":"no-reply@example.test","extra":"value"}"#
            )
            .is_err()
        );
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
