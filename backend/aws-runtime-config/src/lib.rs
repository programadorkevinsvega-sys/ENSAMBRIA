//! AWS Secrets Manager runtime configuration resolver for ENSAMBRIA services.
//!
//! Each ENSAMBRIA backend reads its credentials from AWS Secrets Manager at
//! startup using IAM Roles Anywhere (mTLS certificate-based identity). No
//! credential value is ever written to disk, logged, or included in the
//! environment file.
//!
//! # Environment variables
//!
//! | Variable | Description |
//! |---|---|
//! | `AWS_PROFILE` | AWS profile to use (`ensambria-staging` on all app VMs) |
//! | `AWS_REGION` | AWS region (`us-east-1`); also read from the profile |
//! | `POSTGRES_SECRET_ID` | Secrets Manager secret ID for the PostgreSQL credentials |
//! | `NATS_SECRET_ID` | Secrets Manager secret ID for the NATS credentials |
//! | `REDIS_SECRET_ID` | Secrets Manager secret ID for the Redis ACL credentials |

use aws_config::BehaviorVersion;
use aws_sdk_secretsmanager::Client;
use serde::de::DeserializeOwned;
use std::env;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum SecretError {
    #[error("environment variable {0} is missing")]
    MissingVariable(&'static str),
    #[error("environment variable {0} is invalid")]
    InvalidVariable(&'static str),
    #[error("AWS Secrets Manager call failed: {0}")]
    AwsCall(String),
    #[error("secret {secret_id} has no string value")]
    NoStringValue { secret_id: String },
    #[error("secret {secret_id} could not be parsed as JSON: {source}")]
    InvalidJson {
        secret_id: String,
        source: serde_json::Error,
    },
}

/// Credentials extracted from the PostgreSQL Secrets Manager secret.
///
/// Secret format:
/// ```json
/// {
///   "host_write": "postgres.tail4eafc5.ts.net",
///   "host_read":  "app-replica.tail4eafc5.ts.net",
///   "port": 5432,
///   "dbname": "ensambria",
///   "username": "ensambria_core",
///   "password": "..."
/// }
/// ```
#[derive(Debug, serde::Deserialize)]
pub struct PostgresSecret {
    pub host_write: String,
    pub host_read: String,
    pub port: u16,
    pub dbname: String,
    pub username: String,
    pub password: String,
}

impl PostgresSecret {
    /// Returns a `postgresql://` connection string for the **write** endpoint
    /// with TLS parameters included.
    pub fn write_url(&self, tls_ca: &str, tls_cert: &str, tls_key: &str) -> String {
        format!(
            "postgresql://{}:{}@{}:{}/{}?sslmode=verify-full&sslrootcert={}&sslcert={}&sslkey={}",
            urlencoded(&self.username),
            urlencoded(&self.password),
            self.host_write,
            self.port,
            self.dbname,
            tls_ca,
            tls_cert,
            tls_key,
        )
    }

    /// Returns a `postgresql://` connection string for the **read** endpoint.
    pub fn read_url(&self, tls_ca: &str, tls_cert: &str, tls_key: &str) -> String {
        format!(
            "postgresql://{}:{}@{}:{}/{}?sslmode=verify-full&sslrootcert={}&sslcert={}&sslkey={}",
            urlencoded(&self.username),
            urlencoded(&self.password),
            self.host_read,
            self.port,
            self.dbname,
            tls_ca,
            tls_cert,
            tls_key,
        )
    }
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
    /// Reads `TLS_CA_BUNDLE`, `TLS_CERT` and `TLS_KEY` from the environment.
    pub fn from_env() -> Result<Self, SecretError> {
        Ok(Self {
            ca_bundle: required_env("TLS_CA_BUNDLE")?,
            cert: required_env("TLS_CERT")?,
            key: required_env("TLS_KEY")?,
        })
    }
}

/// Builds an AWS Secrets Manager client from the ambient credentials.
///
/// On ENSAMBRIA VMs, the ambient credentials come from `aws_signing_helper`
/// via the `credential_process` entry in `~/.aws/config` for the profile
/// named in `AWS_PROFILE` (always `ensambria-staging`).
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

/// Resolves the PostgreSQL write URL using one of two strategies:
///
/// 1. **Direct URL** (integration tests and CI): if `DATABASE_URL` is set in
///    the environment, it is used as-is. No AWS call is made. TLS variables
///    are still read if present but are not required.
///
/// 2. **AWS Secrets Manager** (staging and production): `POSTGRES_SECRET_ID`
///    must be set. The secret is fetched from Secrets Manager and the URL is
///    constructed with full mTLS using `TLS_CA_BUNDLE`, `TLS_CERT`, `TLS_KEY`.
///
/// This dual-mode behavior lets integration tests inject a URL directly
/// without needing AWS credentials, while production always uses Secrets
/// Manager.
pub async fn resolve_postgres_write_url(client: &Client) -> Result<String, SecretError> {
    if let Ok(url) = env::var("DATABASE_URL") {
        if !url.is_empty() {
            tracing::debug!(
                event = "aws.secrets_manager.bypass",
                reason = "DATABASE_URL set directly (integration test or CI mode)"
            );
            return Ok(url);
        }
    }
    let tls = TlsPaths::from_env()?;
    let pg_secret: PostgresSecret = fetch_secret_from_env(client, "POSTGRES_SECRET_ID").await?;
    Ok(pg_secret.write_url(&tls.ca_bundle, &tls.cert, &tls.key))
}

/// Same as [`resolve_postgres_write_url`] but does not require a pre-built
/// client. The AWS client is constructed only when no direct URL variable
/// is present, so integration tests never touch AWS.
///
/// Bypass variables checked in order: `DATABASE_URL`, then
/// `MIGRATIONS_DATABASE_URL` (used by the CI migration runner).
pub async fn resolve_postgres_write_url_lazy() -> Result<String, SecretError> {
    for variable in ["DATABASE_URL", "MIGRATIONS_DATABASE_URL"] {
        if let Ok(url) = env::var(variable) {
            if !url.is_empty() {
                tracing::debug!(
                    event = "aws.secrets_manager.bypass",
                    variable,
                    reason = "direct database URL set (integration test or CI mode)"
                );
                return Ok(url);
            }
        }
    }
    let client = build_client().await;
    let tls = TlsPaths::from_env()?;
    let pg_secret: PostgresSecret = fetch_secret_from_env(&client, "POSTGRES_SECRET_ID").await?;
    Ok(pg_secret.write_url(&tls.ca_bundle, &tls.cert, &tls.key))
}

/// Same as [`resolve_postgres_write_url_lazy`] but returns the read replica URL.
pub async fn resolve_postgres_read_url_lazy() -> Result<String, SecretError> {
    if let Ok(url) = env::var("DATABASE_URL") {
        if !url.is_empty() {
            return Ok(url);
        }
    }
    let client = build_client().await;
    let tls = TlsPaths::from_env()?;
    let pg_secret: PostgresSecret = fetch_secret_from_env(&client, "POSTGRES_SECRET_ID").await?;
    Ok(pg_secret.read_url(&tls.ca_bundle, &tls.cert, &tls.key))
}

/// Same as [`resolve_postgres_write_url`] but returns the read replica URL.
///
/// Falls back to `DATABASE_URL` in CI/test mode (read and write share the
/// same URL in those environments).
pub async fn resolve_postgres_read_url(client: &Client) -> Result<String, SecretError> {
    if let Ok(url) = env::var("DATABASE_URL") {
        if !url.is_empty() {
            return Ok(url);
        }
    }
    let tls = TlsPaths::from_env()?;
    let pg_secret: PostgresSecret = fetch_secret_from_env(client, "POSTGRES_SECRET_ID").await?;
    Ok(pg_secret.read_url(&tls.ca_bundle, &tls.cert, &tls.key))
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
    use super::urlencoded;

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
}
