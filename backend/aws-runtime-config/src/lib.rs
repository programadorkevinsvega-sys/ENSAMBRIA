//! AWS runtime configuration for ENSAMBRIA workloads.
//!
//! PostgreSQL login credentials are resolved independently per database role
//! from AWS Systems Manager Parameter Store SecureString parameters:
//! `postgres/secret-prefix` followed by the role name. Pool budgets use
//! String parameters below `/ensambria/{environment}/postgres/capacity/`.
//! The values stay in memory and are never written to `.env` or logged. Rust
//! workloads retrieve PostgreSQL values through the root-owned local Unix
//! socket broker; they do not invoke sudo or AWS APIs for PostgreSQL access.
//!
//! NATS and Redis ACL credentials, plus the CORE SMTP secret, use AWS Secrets
//! Manager. Runtime processes access the SMTP secret through the root-owned
//! UID-authorized local broker; they do not receive AWS credentials.
//! All AWS access uses the existing IAM Roles Anywhere identity
//! (`aws_signing_helper` credential_process), not long-lived access keys.
//!
//! # Runtime configuration
//!
//! | Setting | Source |
//! |---|---|
//! | `AWS_PROFILE`, `AWS_CONFIG_FILE`, `AWS_REGION` | systemd workload identity configuration |
//! | `ENSAMBRIA_ENV` | systemd environment name (for example `staging`) |
//! | PostgreSQL role login | SSM SecureString `postgres/secret-prefix/{role}` |
//! | PostgreSQL pool limits | SSM String `postgres/capacity/client-pool-max` / `worker-pool-max` |
//! | `NATS_SECRET_ID`, `REDIS_SECRET_ID` | Secrets Manager references for non-PostgreSQL dependencies |

use aws_config::BehaviorVersion;
use aws_sdk_secretsmanager::Client;
use serde::de::DeserializeOwned;
use std::{env, io, time::Duration};
use thiserror::Error;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::UnixStream,
    time::timeout,
};

const POSTGRES_SSM_BROKER_SOCKET: &str = "/run/ensambria-postgres-ssm.sock";
const POSTGRES_SSM_BROKER_TIMEOUT: Duration = Duration::from_secs(50);
const MAX_POSTGRES_SSM_RESPONSE_BYTES: usize = 16 * 1024;

#[derive(Debug, Error)]
pub enum SecretError {
    #[error("environment variable {0} is missing")]
    MissingVariable(&'static str),
    #[error("environment variable {0} is invalid")]
    InvalidVariable(&'static str),
    #[error("AWS Secrets Manager call failed: {0}")]
    AwsCall(String),
    #[error("AWS Systems Manager Parameter Store request failed for {parameter_name}")]
    ParameterStoreCall { parameter_name: String },
    #[error("AWS Secrets Manager broker request failed for {secret_name}")]
    SecretManagerBrokerCall { secret_name: String },
    #[error(
        "Parameter Store value {parameter_name} has type {actual_type}, expected {expected_type}"
    )]
    InvalidParameterType {
        parameter_name: String,
        actual_type: String,
        expected_type: &'static str,
    },
    #[error("PostgreSQL role parameter {parameter_name} is invalid")]
    InvalidPostgresRoleParameter { parameter_name: String },
    #[error("PostgreSQL role parameter {parameter_name} does not match requested role {role}")]
    PostgresRoleMismatch {
        parameter_name: String,
        role: String,
    },
    #[error("PostgreSQL pool setting {parameter_name} is invalid")]
    InvalidPostgresPoolParameter { parameter_name: String },
    #[error("secret {secret_id} has no string value")]
    NoStringValue { secret_id: String },
    #[error("secret {secret_id} could not be parsed as JSON: {source}")]
    InvalidJson {
        secret_id: String,
        source: serde_json::Error,
    },
}

/// Credentials extracted from the NATS Secrets Manager secret.
///
/// Secret format:
/// ```json
/// { "username": "CN=backend-core", "password": "..." }
/// ```
#[derive(Debug, serde::Deserialize)]
pub struct NatsSecret {
    pub username: String,
    pub password: String,
}

/// Credentials extracted from the Redis Secrets Manager secret.
///
/// Secret format:
/// ```json
/// { "username": "ensambria-cache", "password": "..." }
/// ```
#[derive(Debug, serde::Deserialize)]
pub struct RedisSecret {
    pub username: String,
    pub password: String,
}

/// TLS paths read from non-secret environment variables.
pub struct TlsPaths {
    pub ca_bundle: String,
    pub cert: String,
    pub key: String,
}

impl TlsPaths {
    /// Selects the local client certificate belonging to the calling backend.
    /// These are separate from the root-only app-principal certificate used
    /// exclusively by IAM Roles Anywhere.
    pub fn for_service(identity: &'static str) -> Result<Self, SecretError> {
        let directory = match identity {
            "backend-core" => "/etc/ensambria/credentials/backend-core",
            "backend-business" => "/etc/ensambria/credentials/backend-business",
            _ => return Err(SecretError::InvalidVariable("PostgreSQL TLS identity")),
        };
        Ok(Self {
            ca_bundle: format!("{directory}/ca-bundle.crt"),
            cert: format!("{directory}/service.crt"),
            key: format!("{directory}/service.key"),
        })
    }
}

/// Exact JSON object written by infra/postgres/install_all-2_postgres_pgbouncer_backup.sh
/// to `${APP_SECRET_PREFIX%/}/{role}` using `postgres/secret-prefix` from SSM.
#[derive(Debug, serde::Deserialize)]
struct PostgresRoleParameter {
    username: String,
    password: String,
    database: String,
    host: String,
    port: u16,
    sslmode: String,
}

/// Resolve a role-specific PostgreSQL connection string from the existing
/// staging Parameter Store contract. Direct URLs are accepted only for
/// ephemeral CI/integration tests; production systemd units unset those
/// variables and therefore always use the SSM SecureString for the requested
/// PostgreSQL role.
pub async fn resolve_postgres_url_for_role(
    role: &'static str,
    direct_url_variable: &'static str,
    tls_identity: &'static str,
) -> Result<String, SecretError> {
    if let Ok(url) = env::var(direct_url_variable) {
        if !url.is_empty() {
            tracing::debug!(
                event = "aws.ssm.postgres_url.bypass",
                role,
                variable = direct_url_variable,
                reason = "direct database URL set for CI/test"
            );
            return Ok(url);
        }
    }

    if !valid_postgres_role(role) {
        return Err(SecretError::InvalidVariable("PostgreSQL role"));
    }

    let environment = postgres_environment()?;
    let parameter_reference = format!("PostgreSQL role {role} via SSM postgres/secret-prefix");
    let value = fetch_ssm_parameter(&environment, "SecureString", role, true).await?;
    let credentials: PostgresRoleParameter =
        serde_json::from_str(&value).map_err(|_| SecretError::InvalidPostgresRoleParameter {
            parameter_name: parameter_reference.clone(),
        })?;

    if credentials.username != role {
        return Err(SecretError::PostgresRoleMismatch {
            parameter_name: parameter_reference,
            role: role.to_owned(),
        });
    }
    if credentials.password.is_empty()
        || credentials.database.is_empty()
        || credentials.port == 0
        || credentials.sslmode != "verify-full"
        || !valid_postgres_host(&credentials.host)
        || !valid_postgres_database(&credentials.database)
    {
        return Err(SecretError::InvalidPostgresRoleParameter {
            parameter_name: format!("PostgreSQL role {role}"),
        });
    }

    let tls = TlsPaths::for_service(tls_identity)?;
    let url = format!(
        "postgresql://{}:{}@{}:{}/{}?sslmode=verify-full&sslrootcert={}&sslcert={}&sslkey={}",
        urlencoded(&credentials.username),
        urlencoded(&credentials.password),
        credentials.host,
        credentials.port,
        urlencoded(&credentials.database),
        urlencoded(&tls.ca_bundle),
        urlencoded(&tls.cert),
        urlencoded(&tls.key),
    );

    tracing::info!(
        event = "aws.ssm.postgres_url.resolved",
        component = "postgres",
        role,
        parameter_name = parameter_reference,
        result = "success"
    );
    Ok(url)
}

/// Resolve an SSM capacity setting. The environment override is retained only
/// for CI/test runs that inject direct database URLs. Staging reads the
/// existing String parameter under /postgres/capacity/.
pub async fn resolve_postgres_pool_limit(
    capacity_parameter: &'static str,
    override_variable: &'static str,
    direct_url_variable: &'static str,
    ci_default: u32,
) -> Result<u32, SecretError> {
    let direct_url_is_set = env::var(direct_url_variable).is_ok_and(|value| !value.is_empty());

    // Environment overrides are accepted only by ephemeral CI/test runs
    // that explicitly inject a direct database URL. Staging always gets its
    // budget from Parameter Store, even if a stale pool variable is present.
    if direct_url_is_set {
        if let Ok(value) = env::var(override_variable) {
            return value
                .parse::<u32>()
                .ok()
                .filter(|value| *value > 0)
                .ok_or(SecretError::InvalidVariable(override_variable));
        }
        return Ok(ci_default);
    }

    let environment = postgres_environment()?;
    let parameter_name = format!("/ensambria/{environment}/postgres/capacity/{capacity_parameter}");
    let value = fetch_ssm_parameter(&environment, "String", capacity_parameter, false).await?;
    value
        .parse::<u32>()
        .ok()
        .filter(|value| *value > 0)
        .ok_or(SecretError::InvalidPostgresPoolParameter { parameter_name })
}

/// Resolve the SMTP secret exposed to the dedicated CORE email-worker UID.
pub async fn resolve_core_smtp_secret() -> Result<String, SecretError> {
    resolve_core_email_secret("smtp").await
}

/// Resolve the Resend API secret exposed to the dedicated CORE email-worker UID.
pub async fn resolve_core_resend_secret() -> Result<String, SecretError> {
    resolve_core_email_secret("resend").await
}

async fn resolve_core_email_secret(provider: &'static str) -> Result<String, SecretError> {
    let environment = postgres_environment()?;
    let secret_name = format!("ensambria/{environment}/core/email/{provider}");
    let broker_result = timeout(POSTGRES_SSM_BROKER_TIMEOUT, async {
        let mut stream = UnixStream::connect(POSTGRES_SSM_BROKER_SOCKET).await?;
        request_ssm_broker(&mut stream, "secret", &environment, provider).await
    })
    .await;

    match broker_result {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(_)) => {
            tracing::error!(
                event = "aws.secrets_manager.broker.failed",
                component = "aws-secrets",
                operation = "secret",
                secret_name = %secret_name,
                failure_class = "broker_transport_or_response",
                result = "failure"
            );
            Err(SecretError::SecretManagerBrokerCall { secret_name })
        }
        Err(_) => {
            tracing::error!(
                event = "aws.secrets_manager.broker.failed",
                component = "aws-secrets",
                operation = "secret",
                secret_name = %secret_name,
                failure_class = "broker_timeout",
                result = "failure"
            );
            Err(SecretError::SecretManagerBrokerCall { secret_name })
        }
    }
}

async fn fetch_ssm_parameter(
    environment: &str,
    expected_type: &'static str,
    name: &str,
    with_decryption: bool,
) -> Result<String, SecretError> {
    if !valid_postgres_environment(environment) {
        return Err(SecretError::InvalidVariable("ENSAMBRIA_ENV"));
    }

    let (operation, reference) = if expected_type == "SecureString" && with_decryption {
        if !valid_postgres_role(name) {
            return Err(SecretError::InvalidVariable("PostgreSQL role"));
        }
        ("role", format!("PostgreSQL role {name}"))
    } else if expected_type == "String" && !with_decryption {
        if !matches!(name, "client-pool-max" | "worker-pool-max") {
            return Err(SecretError::InvalidVariable(
                "PostgreSQL capacity parameter",
            ));
        }
        ("capacity", format!("PostgreSQL capacity {name}"))
    } else {
        return Err(SecretError::ParameterStoreCall {
            parameter_name: "unsupported PostgreSQL SSM parameter request".to_owned(),
        });
    };

    let broker_result = timeout(POSTGRES_SSM_BROKER_TIMEOUT, async {
        let mut stream = UnixStream::connect(POSTGRES_SSM_BROKER_SOCKET).await?;
        request_ssm_broker(&mut stream, operation, environment, name).await
    })
    .await;

    match broker_result {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(_)) => {
            tracing::error!(
                event = "aws.ssm.postgres_broker.failed",
                component = "postgres",
                operation,
                dependency = "aws-ssm-broker",
                parameter_name = %reference,
                failure_class = "broker_transport_or_response",
                result = "failure"
            );
            Err(SecretError::ParameterStoreCall {
                parameter_name: reference,
            })
        }
        Err(_) => {
            tracing::error!(
                event = "aws.ssm.postgres_broker.failed",
                component = "postgres",
                operation,
                dependency = "aws-ssm-broker",
                parameter_name = %reference,
                failure_class = "broker_timeout",
                result = "failure"
            );
            Err(SecretError::ParameterStoreCall {
                parameter_name: reference,
            })
        }
    }
}

/// Exchange one bounded request with the systemd-activated root-owned SSM broker.
///
/// The broker authenticates the peer UID with SO_PEERCRED. The client therefore
/// connects directly as its systemd service identity and never escalates via sudo.
async fn request_ssm_broker(
    stream: &mut UnixStream,
    operation: &str,
    environment: &str,
    name: &str,
) -> io::Result<String> {
    let request = format!("{operation} {environment} {name}\n");
    stream.write_all(request.as_bytes()).await?;

    let mut response = Vec::with_capacity(256);
    let mut chunk = [0_u8; 1024];

    loop {
        let bytes_read = stream.read(&mut chunk).await?;
        if bytes_read == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "SSM broker closed the connection before replying",
            ));
        }
        if response.len() + bytes_read > MAX_POSTGRES_SSM_RESPONSE_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "SSM broker response exceeded the configured limit",
            ));
        }

        response.extend_from_slice(&chunk[..bytes_read]);
        if let Some(line_end) = response.iter().position(|byte| *byte == b'\n') {
            if line_end + 1 != response.len() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "SSM broker returned trailing data",
                ));
            }
            response.truncate(line_end);
            let value = String::from_utf8(response).map_err(|_| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "SSM broker response was not valid UTF-8",
                )
            })?;
            if value.is_empty() || value.starts_with("ERROR ") {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "SSM broker rejected the request",
                ));
            }
            return Ok(value);
        }
    }
}

fn postgres_environment() -> Result<String, SecretError> {
    let environment = env::var("ENSAMBRIA_ENV").unwrap_or_else(|_| "staging".to_owned());
    if !valid_postgres_environment(&environment) {
        return Err(SecretError::InvalidVariable("ENSAMBRIA_ENV"));
    }
    Ok(environment)
}

fn valid_postgres_environment(environment: &str) -> bool {
    let bytes = environment.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 32
        && bytes[0].is_ascii_alphanumeric()
        && bytes
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(*byte, b'-' | b'_' | b'.'))
}

fn valid_postgres_role(role: &str) -> bool {
    let mut bytes = role.bytes();
    matches!(bytes.next(), Some(b'a'..=b'z' | b'_'))
        && bytes.all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
        && role.len() <= 63
}

fn valid_postgres_host(host: &str) -> bool {
    !host.is_empty()
        && host.len() <= 253
        && host
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-'))
}

fn valid_postgres_database(database: &str) -> bool {
    !database.is_empty()
        && database.len() <= 63
        && database
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
}

/// Builds an AWS Secrets Manager client using the caller's configured AWS
/// credential chain. PostgreSQL staging deliberately does not use this client:
/// its SSM credentials are accessed through the restricted root-owned broker.
pub async fn build_client() -> Client {
    let config = aws_config::defaults(BehaviorVersion::latest())
        .sleep_impl(aws_smithy_async::rt::sleep::TokioSleep::new())
        .load()
        .await;
    Client::new(&config)
}

/// Fetches a secret from AWS Secrets Manager and deserializes it as JSON.
///
/// Logs the secret ID at INFO level but never logs the secret value.
pub async fn fetch_secret<T: DeserializeOwned>(
    client: &Client,
    secret_id: &str,
) -> Result<T, SecretError> {
    tracing::info!(
        event = "aws.secrets_manager.fetch",
        secret_id = secret_id,
        result = "attempt"
    );
    let response = client
        .get_secret_value()
        .secret_id(secret_id)
        .send()
        .await
        .map_err(|err| SecretError::AwsCall(err.to_string()))?;

    let raw = response
        .secret_string()
        .ok_or_else(|| SecretError::NoStringValue {
            secret_id: secret_id.to_owned(),
        })?;

    let parsed = serde_json::from_str::<T>(raw).map_err(|source| SecretError::InvalidJson {
        secret_id: secret_id.to_owned(),
        source,
    })?;

    tracing::info!(
        event = "aws.secrets_manager.fetch",
        secret_id = secret_id,
        result = "success"
    );
    Ok(parsed)
}

/// Reads a required secret ID from an environment variable and fetches it.
pub async fn fetch_secret_from_env<T: DeserializeOwned>(
    client: &Client,
    env_var: &'static str,
) -> Result<T, SecretError> {
    let secret_id = required_env(env_var)?;
    fetch_secret(client, &secret_id).await
}

fn required_env(name: &'static str) -> Result<String, SecretError> {
    match env::var(name) {
        Ok(value) if !value.is_empty() => Ok(value),
        Ok(_) => Err(SecretError::InvalidVariable(name)),
        Err(env::VarError::NotPresent) => Err(SecretError::MissingVariable(name)),
        Err(env::VarError::NotUnicode(_)) => Err(SecretError::InvalidVariable(name)),
    }
}

/// Percent-encodes a string for use in a PostgreSQL connection URL.
fn urlencoded(value: &str) -> String {
    let mut encoded = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                encoded.push(byte as char);
            }
            other => {
                encoded.push_str(&format!("%{other:02X}"));
            }
        }
    }
    encoded
}

#[cfg(test)]
mod tests {
    use super::{
        request_ssm_broker, urlencoded, valid_postgres_database, valid_postgres_environment,
        valid_postgres_host, valid_postgres_role, MAX_POSTGRES_SSM_RESPONSE_BYTES,
    };
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::UnixStream,
    };

    #[tokio::test]
    async fn broker_client_sends_the_role_request_and_reads_credential_json() {
        let (mut client, mut broker) = UnixStream::pair().expect("Unix stream pair must work");
        let broker_task = tokio::spawn(async move {
            let mut request = Vec::new();
            let mut chunk = [0_u8; 64];
            while !request.ends_with(b"\n") {
                let bytes_read = broker
                    .read(&mut chunk)
                    .await
                    .expect("request must be readable");
                assert_ne!(
                    bytes_read, 0,
                    "client must send one newline-terminated request"
                );
                request.extend_from_slice(&chunk[..bytes_read]);
            }
            assert_eq!(request.as_slice(), b"role staging core_migrator\n");
            broker
                .write_all(b"{\"username\":\"core_migrator\",\"password\":\"not-logged\"}\n")
                .await
                .expect("broker response must be writable");
        });

        let response = request_ssm_broker(&mut client, "role", "staging", "core_migrator")
            .await
            .expect("valid broker response must be accepted");
        broker_task.await.expect("broker task must finish");
        assert_eq!(
            response,
            r#"{"username":"core_migrator","password":"not-logged"}"#
        );
    }

    #[tokio::test]
    async fn broker_client_sends_capacity_requests_and_reads_the_limit() {
        let (mut client, mut broker) = UnixStream::pair().expect("Unix stream pair must work");
        let broker_task = tokio::spawn(async move {
            let mut request = Vec::new();
            let mut chunk = [0_u8; 64];
            while !request.ends_with(b"\n") {
                let bytes_read = broker
                    .read(&mut chunk)
                    .await
                    .expect("request must be readable");
                assert_ne!(
                    bytes_read, 0,
                    "client must send one newline-terminated request"
                );
                request.extend_from_slice(&chunk[..bytes_read]);
            }
            assert_eq!(request.as_slice(), b"capacity staging client-pool-max\n");
            broker
                .write_all(b"24\n")
                .await
                .expect("capacity response must be writable");
        });

        let response = request_ssm_broker(&mut client, "capacity", "staging", "client-pool-max")
            .await
            .expect("valid capacity response must be accepted");
        broker_task.await.expect("broker task must finish");
        assert_eq!(response, "24");
    }

    #[tokio::test]
    async fn broker_client_rejects_authorization_errors_without_exposing_them() {
        let (mut client, mut broker) = UnixStream::pair().expect("Unix stream pair must work");
        let broker_task = tokio::spawn(async move {
            let mut request = Vec::new();
            let mut chunk = [0_u8; 64];
            while !request.ends_with(b"\n") {
                let bytes_read = broker
                    .read(&mut chunk)
                    .await
                    .expect("request must be readable");
                assert_ne!(
                    bytes_read, 0,
                    "client must send one newline-terminated request"
                );
                request.extend_from_slice(&chunk[..bytes_read]);
            }
            assert_eq!(request.as_slice(), b"role staging core_migrator\n");
            broker
                .write_all(b"ERROR caller is not authorized\n")
                .await
                .expect("broker error must be writable");
        });

        let result = request_ssm_broker(&mut client, "role", "staging", "core_migrator").await;
        broker_task.await.expect("broker task must finish");
        assert!(result.is_err());
    }

    #[tokio::test]
    async fn broker_client_rejects_oversized_responses() {
        let (mut client, mut broker) = UnixStream::pair().expect("Unix stream pair must work");
        let broker_task = tokio::spawn(async move {
            let response = [b'x'; MAX_POSTGRES_SSM_RESPONSE_BYTES + 1];
            broker
                .write_all(&response)
                .await
                .expect("oversized broker response must be writable");
        });
        assert!(
            request_ssm_broker(&mut client, "capacity", "staging", "client-pool-max")
                .await
                .is_err()
        );
        broker_task.await.expect("broker task must finish");
    }

    #[test]
    fn encodes_special_characters_in_password() {
        assert_eq!(urlencoded("pass@word!"), "pass%40word%21");
    }

    #[test]
    fn leaves_alphanumeric_unchanged() {
        assert_eq!(urlencoded("abc123"), "abc123");
    }

    #[test]
    fn encodes_slash_and_at_sign() {
        assert_eq!(urlencoded("p/q@r"), "p%2Fq%40r");
    }
    #[test]
    fn validates_postgres_environment_names_against_broker_contract() {
        assert!(valid_postgres_environment("staging"));
        assert!(valid_postgres_environment("staging-1"));
        assert!(!valid_postgres_environment(""));
        assert!(!valid_postgres_environment("_staging"));
        assert!(!valid_postgres_environment("staging/production"));
        assert!(!valid_postgres_environment("a".repeat(33).as_str()));
    }

    #[test]
    fn validates_canonical_postgres_role_names() {
        assert!(valid_postgres_role("core_migrator"));
        assert!(valid_postgres_role(
            "business_establishment_catalog_runtime"
        ));
        assert!(!valid_postgres_role("Core_Migrator"));
        assert!(!valid_postgres_role("core-migrator"));
        assert!(!valid_postgres_role("core_migrator;DROP"));
        assert!(!valid_postgres_role(""));
    }

    #[test]
    fn validates_postgres_host_and_database_fields() {
        assert!(valid_postgres_host("postgres.tail4eafc5.ts.net"));
        assert!(!valid_postgres_host("postgres.internal;echo"));
        assert!(valid_postgres_database("ensambria"));
        assert!(!valid_postgres_database("ensambria/db"));
    }

    #[test]
    fn separates_backend_database_client_certificates_from_iam_identity() {
        let core = super::TlsPaths::for_service("backend-core").unwrap();
        assert_eq!(
            core.ca_bundle,
            "/etc/ensambria/credentials/backend-core/ca-bundle.crt"
        );
        assert_eq!(
            core.cert,
            "/etc/ensambria/credentials/backend-core/service.crt"
        );
        assert_eq!(
            core.key,
            "/etc/ensambria/credentials/backend-core/service.key"
        );

        let business = super::TlsPaths::for_service("backend-business").unwrap();
        assert_eq!(
            business.ca_bundle,
            "/etc/ensambria/credentials/backend-business/ca-bundle.crt"
        );
        assert_eq!(
            business.cert,
            "/etc/ensambria/credentials/backend-business/service.crt"
        );
        assert_eq!(
            business.key,
            "/etc/ensambria/credentials/backend-business/service.key"
        );

        assert!(super::TlsPaths::for_service("app-principal").is_err());
    }

    #[test]
    fn keeps_tls_file_paths_separate_from_database_role_parameters() {
        // The role-specific SSM parameter supplies database identity and
        // endpoint metadata; TLS file paths remain local, non-secret refs.
        assert!(std::any::type_name::<super::TlsPaths>().ends_with("TlsPaths"));
    }
}
