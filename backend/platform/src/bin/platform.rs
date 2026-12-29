use std::{
    env, error::Error, fs, io, net::SocketAddr, path::PathBuf, str::FromStr, sync::Arc,
    time::Duration,
};

use ensambria_aws_runtime_config::{resolve_postgres_pool_limit, resolve_postgres_url_for_role};
use ensambria_platform::{
    core_authentication::CoreAuthenticationClient,
    grpc_security::{GrpcListenerSecurity, listener_security},
    http::{PlatformHttpState, serve},
    product_catalog::ProductCatalog,
    product_catalog_rpc::ProductCatalogRpc,
};
use ensambria_platform_commercial_policies::CommercialOffers;
use ensambria_platform_contract::platform::product_catalog::v1::ProductCatalogServer;
use ensambria_platform_saas_subscriptions::SaaSSubscriptions;
use ensambria_shared_cache::TtlCache;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use tokio::net::TcpListener;
use tokio_stream::wrappers::TcpListenerStream;
use tonic::transport::{Certificate, Identity, Server, ServerTlsConfig};

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error + Send + Sync>> {
    let environment = env::var("ENSAMBRIA_ENV")
        .map_err(|_| io::Error::other("ENSAMBRIA_ENV is required for PLATFORM startup"))?;
    let insecure_flag = optional_env("ENSAMBRIA_DEV_INSECURE_GRPC")?;
    let listen_address = env::var("PLATFORM_GRPC_LISTEN_ADDRESS")
        .map_err(|_| io::Error::other("PLATFORM_GRPC_LISTEN_ADDRESS is required"))?
        .parse::<SocketAddr>()?;
    let security = listener_security(
        &environment,
        insecure_flag.as_deref(),
        listen_address,
        optional_path("PLATFORM_GRPC_SERVER_CERT_FILE")?,
        optional_path("PLATFORM_GRPC_SERVER_KEY_FILE")?,
        optional_path("PLATFORM_GRPC_CLIENT_CA_CERT_FILE")?,
    )
    .map_err(|error| io::Error::other(error.to_string()))?;

    let product_pool = module_pool(
        "platform_product_catalog_runtime",
        "PLATFORM_PRODUCT_CATALOG_DATABASE_URL",
        "PLATFORM_PRODUCT_CATALOG_DATABASE_MAX_CONNECTIONS",
    )
    .await?;
    let commercial_pool = module_pool(
        "platform_commercial_policies_runtime",
        "PLATFORM_COMMERCIAL_POLICIES_DATABASE_URL",
        "PLATFORM_COMMERCIAL_POLICIES_DATABASE_MAX_CONNECTIONS",
    )
    .await?;
    let subscriptions_pool = module_pool(
        "platform_saas_subscriptions_runtime",
        "PLATFORM_SAAS_SUBSCRIPTIONS_DATABASE_URL",
        "PLATFORM_SAAS_SUBSCRIPTIONS_DATABASE_MAX_CONNECTIONS",
    )
    .await?;
    let http_listen_address = env::var("PLATFORM_HTTP_LISTEN_ADDRESS")
        .map_err(|_| io::Error::other("PLATFORM_HTTP_LISTEN_ADDRESS is required"))?
        .parse::<SocketAddr>()?;
    let core_authentication = CoreAuthenticationClient::from_env().await?;
    let readiness_pools = [
        product_pool.clone(),
        commercial_pool.clone(),
        subscriptions_pool.clone(),
    ];
    let catalog = if env::var("PLATFORM_REDIS_URL").is_ok() {
        match TtlCache::connect_from_env("platform").await {
            Ok(cache) => ProductCatalog::with_cache(product_pool.clone(), cache),
            Err(_) => {
                eprintln!("event=cache.redis.startup_failed result=postgres_fallback");
                ProductCatalog::new(product_pool.clone())
            }
        }
    } else {
        ProductCatalog::new(product_pool.clone())
    };
    let commercial_policies = Arc::new(CommercialOffers::new(
        commercial_pool,
        Arc::new(catalog.clone()),
    ));
    let subscriptions = Arc::new(SaaSSubscriptions::new(
        subscriptions_pool,
        commercial_policies,
    ));
    let http_state =
        PlatformHttpState::new(subscriptions, core_authentication, readiness_pools);
    let http_task = tokio::spawn(serve(http_listen_address, http_state));

    let platform_grpc_tls = match security {
        GrpcListenerSecurity::DevelopmentPlaintext => {
            tracing::warn!(
                event = "platform.grpc.dev_plaintext_listener_enabled",
                component = "backend-platform",
                operation = "grpc.listen",
                listen_address = %listen_address,
                result = "development_only_plaintext"
            );
            None
        }
        GrpcListenerSecurity::MutualTls {
            server_certificate,
            server_key,
            client_ca_certificate,
        } => Some(platform_server_tls_config(
            &server_certificate,
            &server_key,
            &client_ca_certificate,
        )?),
    };
    let listener = TcpListener::bind(listen_address).await?;
    let bound_address = listener.local_addr()?;
    eprintln!("event=platform.product_catalog.started address={bound_address}");
    let mut server = Server::builder();
    if let Some(tls) = platform_grpc_tls {
        server = server
            .tls_config(tls)
            .map_err(|_| io::Error::other("PLATFORM gRPC TLS material is invalid"))?;
    }
    let grpc = server
        .add_service(ProductCatalogServer::new(ProductCatalogRpc::new(catalog)))
        .serve_with_incoming_shutdown(TcpListenerStream::new(listener), shutdown_signal());

    let result: Result<(), Box<dyn Error + Send + Sync>> = tokio::select! {
        result = grpc => match result {
            Ok(()) => Ok(()),
            Err(error) => Err(Box::new(error)),
        },
        result = http_task => {
            match result {
                Ok(Ok(())) => Ok(()),
                Ok(Err(error)) => Err(Box::new(error)),
                Err(error) => Err(Box::new(error)),
            }
        }
    };
    result?;
    Ok(())
}

fn optional_env(name: &'static str) -> Result<Option<String>, io::Error> {
    match env::var(name) {
        Ok(value) if value.trim().is_empty() => Err(io::Error::other(format!(
            "{name} must not be empty when configured"
        ))),
        Ok(value) => Ok(Some(value)),
        Err(env::VarError::NotPresent) => Ok(None),
        Err(env::VarError::NotUnicode(_)) => {
            Err(io::Error::other(format!("{name} is not valid Unicode")))
        }
    }
}

fn optional_path(name: &'static str) -> Result<Option<PathBuf>, io::Error> {
    optional_env(name).map(|value| value.map(PathBuf::from))
}

fn read_tls_file(path: &std::path::Path, variable: &'static str) -> Result<Vec<u8>, io::Error> {
    fs::read(path)
        .map_err(|_| io::Error::other(format!("configured {variable} file could not be read")))
}

fn platform_server_tls_config(
    server_certificate_path: &std::path::Path,
    server_key_path: &std::path::Path,
    client_ca_certificate_path: &std::path::Path,
) -> Result<ServerTlsConfig, io::Error> {
    let server_certificate =
        read_tls_file(server_certificate_path, "PLATFORM_GRPC_SERVER_CERT_FILE")?;
    let server_key = read_tls_file(server_key_path, "PLATFORM_GRPC_SERVER_KEY_FILE")?;
    let client_ca_certificate = read_tls_file(
        client_ca_certificate_path,
        "PLATFORM_GRPC_CLIENT_CA_CERT_FILE",
    )?;
    Ok(ServerTlsConfig::new()
        .identity(Identity::from_pem(server_certificate, server_key))
        .client_ca_root(Certificate::from_pem(client_ca_certificate))
        .client_auth_optional(false))
}

async fn module_pool(
    role: &'static str,
    database_url_env: &'static str,
    max_connections_env: &'static str,
) -> Result<sqlx::PgPool, Box<dyn Error + Send + Sync>> {
    let database_url =
        resolve_postgres_url_for_role(role, database_url_env, "backend-platform").await?;
    let max_connections =
        resolve_postgres_pool_limit("client-pool-max", max_connections_env, database_url_env, 10)
            .await?;
    Ok(PgPoolOptions::new()
        .max_connections(max_connections)
        .acquire_timeout(Duration::from_secs(5))
        .connect_with(
            PgConnectOptions::from_str(&database_url)
                .map_err(|_| io::Error::other("PLATFORM module database URL is invalid"))?,
        )
        .await?)
}

async fn shutdown_signal() {
    #[cfg(unix)]
    {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut terminate) => {
                tokio::select! {
                    result = tokio::signal::ctrl_c() => {
                        if let Err(error) = result {
                            tracing::error!(
                                event = "platform.shutdown_signal.failed",
                                signal = "SIGINT",
                                error = %error,
                            );
                        }
                    }
                    terminate_result = terminate.recv() => {
                        if terminate_result.is_none() {
                            tracing::error!(
                                event = "platform.shutdown_signal.failed",
                                signal = "SIGTERM",
                                error = "signal stream ended",
                            );
                        }
                    }
                }
            }
            Err(error) => {
                tracing::error!(
                    event = "platform.shutdown_signal.failed",
                    signal = "SIGTERM",
                    error = %error,
                );
                if let Err(signal_error) = tokio::signal::ctrl_c().await {
                    tracing::error!(
                        event = "platform.shutdown_signal.failed",
                        signal = "SIGINT",
                        error = %signal_error,
                    );
                }
            }
        }
    }
    #[cfg(not(unix))]
    {
        if let Err(error) = tokio::signal::ctrl_c().await {
            tracing::error!(
                event = "platform.shutdown_signal.failed",
                signal = "SIGINT",
                error = %error,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::platform_server_tls_config;
    use std::{fs, io, path::PathBuf, process::Command};
    use tonic::transport::Server;

    struct TemporaryTlsMaterial(PathBuf);

    impl TemporaryTlsMaterial {
        fn generate() -> Self {
            let directory = std::env::temp_dir().join(format!(
                "ensambria-platform-tls-test-{}",
                uuid::Uuid::now_v7()
            ));
            fs::create_dir(&directory).expect("temporary TLS directory must be created");
            let certificate = directory.join("service.crt");
            let key = directory.join("service.key");
            let status = Command::new("openssl")
                .args(["req", "-x509", "-newkey", "rsa:2048", "-nodes", "-keyout"])
                .arg(&key)
                .arg("-out")
                .arg(&certificate)
                .args(["-subj", "/CN=localhost", "-days", "1"])
                .output()
                .expect("OpenSSL must be available for ephemeral TLS test material");
            assert!(
                status.status.success(),
                "OpenSSL could not generate test TLS material"
            );
            Self(directory)
        }

        fn path(&self, name: &str) -> PathBuf {
            self.0.join(name)
        }
    }

    impl Drop for TemporaryTlsMaterial {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn complete_valid_tls_material_configures_mandatory_client_authentication() {
        let material = TemporaryTlsMaterial::generate();
        let tls = platform_server_tls_config(
            &material.path("service.crt"),
            &material.path("service.key"),
            &material.path("service.crt"),
        )
        .expect("complete TLS files must load");

        Server::builder()
            .tls_config(tls)
            .expect("valid certificate, private key and client CA must configure mTLS");
    }

    #[test]
    fn invalid_tls_material_fails_closed_without_disclosing_file_contents() {
        let material = TemporaryTlsMaterial::generate();
        fs::write(material.path("service.key"), b"not a private key")
            .expect("invalid test key must be written");
        let result = platform_server_tls_config(
            &material.path("service.crt"),
            &material.path("service.key"),
            &material.path("service.crt"),
        )
        .and_then(|tls| {
            Server::builder()
                .tls_config(tls)
                .map(|_| ())
                .map_err(|_| io::Error::other("PLATFORM gRPC TLS material is invalid"))
        });

        assert!(result.is_err());
        assert!(
            !result
                .unwrap_err()
                .to_string()
                .contains("not a private key")
        );
    }
}
