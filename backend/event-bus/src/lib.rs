pub use async_nats;
pub use async_nats::jetstream;

use std::{
    env,
    error::Error,
    io::{Error as IoError, ErrorKind},
    path::PathBuf,
};

pub type EventBusError = Box<dyn Error + Send + Sync>;

pub async fn connect_jetstream(url: &str) -> Result<jetstream::Context, EventBusError> {
    let tls_paths = tls_file_paths_from_env(url)?;
    let client = match tls_paths {
        Some(paths) => {
            ensure_rustls_crypto_provider()?;
            async_nats::ConnectOptions::new()
                .add_root_certificates(paths.ca_bundle)
                .add_client_certificate(paths.client_certificate, paths.client_private_key)
                .require_tls(true)
                .connect(url)
                .await?
        }
        None => async_nats::connect(url).await?,
    };
    Ok(jetstream::new(client))
}

fn ensure_rustls_crypto_provider() -> Result<(), EventBusError> {
    if rustls::crypto::CryptoProvider::get_default().is_some() {
        return Ok(());
    }

    let initialized = rustls::crypto::aws_lc_rs::default_provider().install_default();
    if initialized.is_ok() || rustls::crypto::CryptoProvider::get_default().is_some() {
        return Ok(());
    }

    Err(Box::new(IoError::other(
        "could not initialize the process-wide Rustls crypto provider",
    )))
}

const NATS_TLS_CA_FILE: &str = "ENSAMBRIA_NATS_TLS_CA_FILE";
const NATS_TLS_CLIENT_CERT_FILE: &str = "ENSAMBRIA_NATS_TLS_CLIENT_CERT_FILE";
const NATS_TLS_CLIENT_KEY_FILE: &str = "ENSAMBRIA_NATS_TLS_CLIENT_KEY_FILE";

struct TlsFilePaths {
    ca_bundle: PathBuf,
    client_certificate: PathBuf,
    client_private_key: PathBuf,
}

fn tls_file_paths_from_env(url: &str) -> Result<Option<TlsFilePaths>, EventBusError> {
    tls_file_paths(
        env::var_os(NATS_TLS_CA_FILE).map(PathBuf::from),
        env::var_os(NATS_TLS_CLIENT_CERT_FILE).map(PathBuf::from),
        env::var_os(NATS_TLS_CLIENT_KEY_FILE).map(PathBuf::from),
        url_requires_tls(url),
    )
}

fn tls_file_paths(
    ca_bundle: Option<PathBuf>,
    client_certificate: Option<PathBuf>,
    client_private_key: Option<PathBuf>,
    tls_url: bool,
) -> Result<Option<TlsFilePaths>, EventBusError> {
    let any_path_configured =
        ca_bundle.is_some() || client_certificate.is_some() || client_private_key.is_some();

    if !any_path_configured {
        if tls_url {
            return Err(invalid_tls_configuration(
                "TLS NATS URLs require CA, client certificate, and private-key file paths",
            ));
        }
        return Ok(None);
    }

    let (Some(ca_bundle), Some(client_certificate), Some(client_private_key)) =
        (ca_bundle, client_certificate, client_private_key)
    else {
        return Err(invalid_tls_configuration(
            "NATS TLS configuration requires all three file paths: CA bundle, client certificate, and private key",
        ));
    };

    if ca_bundle.as_os_str().is_empty()
        || client_certificate.as_os_str().is_empty()
        || client_private_key.as_os_str().is_empty()
    {
        return Err(invalid_tls_configuration(
            "NATS TLS file paths must not be empty",
        ));
    }

    Ok(Some(TlsFilePaths {
        ca_bundle,
        client_certificate,
        client_private_key,
    }))
}

fn url_requires_tls(url: &str) -> bool {
    url.split(',')
        .map(str::trim)
        .any(|server| server.starts_with("tls://") || server.starts_with("wss://"))
}

fn invalid_tls_configuration(message: &'static str) -> EventBusError {
    Box::new(IoError::new(ErrorKind::InvalidInput, message))
}

/// Waits for the durable JetStream PubAck and uses the Outbox event ID for
/// broker-side deduplication within the stream's configured duplicate window.
pub async fn publish_confirmed(
    context: &jetstream::Context,
    subject: &str,
    message_id: &str,
    payload: Vec<u8>,
) -> Result<(), EventBusError> {
    let mut headers = async_nats::HeaderMap::new();
    headers.append("Nats-Msg-Id", message_id.to_owned());
    context
        .publish_with_headers(subject.to_owned(), headers, payload.into())
        .await?
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rustls_crypto_provider_initialization_is_available_and_idempotent()
    -> Result<(), EventBusError> {
        ensure_rustls_crypto_provider()?;
        assert!(rustls::crypto::CryptoProvider::get_default().is_some());
        ensure_rustls_crypto_provider()?;
        Ok(())
    }

    #[test]
    fn plain_nats_without_tls_paths_preserves_existing_connection_mode() {
        assert!(tls_file_paths(None, None, None, false).unwrap().is_none());
    }

    #[test]
    fn tls_url_without_mtls_paths_fails_closed() {
        assert!(tls_file_paths(None, None, None, true).is_err());
    }

    #[test]
    fn url_scheme_detection_preserves_plain_nats_and_recognizes_tls() {
        assert!(!url_requires_tls("nats://127.0.0.1:4222"));
        assert!(url_requires_tls("tls://nats.example.test:4222"));
        assert!(url_requires_tls(
            "nats://nats-local:4222,tls://nats.example.test:4222"
        ));
    }

    #[test]
    fn partial_mtls_paths_fail_closed() {
        assert!(
            tls_file_paths(
                Some(PathBuf::from("/run/process/ca.pem")),
                Some(PathBuf::from("/run/process/client.pem")),
                None,
                false,
            )
            .is_err()
        );
    }

    #[test]
    fn complete_mtls_paths_enable_tls_configuration() {
        let paths = tls_file_paths(
            Some(PathBuf::from("/run/process/ca.pem")),
            Some(PathBuf::from("/run/process/client.pem")),
            Some(PathBuf::from("/run/process/client-key.pem")),
            false,
        )
        .unwrap()
        .unwrap();

        assert_eq!(paths.ca_bundle, PathBuf::from("/run/process/ca.pem"));
        assert_eq!(
            paths.client_certificate,
            PathBuf::from("/run/process/client.pem")
        );
        assert_eq!(
            paths.client_private_key,
            PathBuf::from("/run/process/client-key.pem")
        );
    }

    #[test]
    fn empty_configured_path_fails_closed() {
        assert!(
            tls_file_paths(
                Some(PathBuf::new()),
                Some(PathBuf::from("/run/process/client.pem")),
                Some(PathBuf::from("/run/process/client-key.pem")),
                false,
            )
            .is_err()
        );
    }
}
