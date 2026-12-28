use std::{env, error::Error, io, net::SocketAddr, str::FromStr, sync::Arc, time::Duration};

use ensambria_aws_runtime_config::{resolve_postgres_pool_limit, resolve_postgres_url_for_role};
use ensambria_platform::{
    core_authentication::CoreAuthenticationClient,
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
    let listen_address = env::var("PLATFORM_GRPC_LISTEN_ADDRESS")
        .map_err(|_| io::Error::other("PLATFORM_GRPC_LISTEN_ADDRESS is required"))?
        .parse::<SocketAddr>()?;

    let http_listen_address = env::var("PLATFORM_HTTP_LISTEN_ADDRESS")
        .map_err(|_| io::Error::other("PLATFORM_HTTP_LISTEN_ADDRESS is required"))?
        .parse::<SocketAddr>()?;
    let core_authentication = CoreAuthenticationClient::from_env().await?;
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
    let http_state = PlatformHttpState::new(subscriptions, core_authentication);
    let http_task = tokio::spawn(serve(http_listen_address, http_state));

    // gRPC server: mutual TLS when all three cert vars are present, dev plaintext
    // on a loopback listener when none are set, error on any partial configuration.
    let platform_grpc_tls = {
        let cert_file = env::var("PLATFORM_GRPC_SERVER_CERT_FILE").ok();
        let key_file = env::var("PLATFORM_GRPC_SERVER_KEY_FILE").ok();
        let ca_file = env::var("PLATFORM_GRPC_CLIENT_CA_CERT_FILE").ok();
        match (cert_file, key_file, ca_file) {
            (None, None, None) => {
                if !listen_address.ip().is_loopback() {
                    return Err(io::Error::other(
                        "PLATFORM_GRPC_LISTEN_ADDRESS must be a loopback address when no TLS certificates are configured",
                    ).into());
                }
                tracing::warn!(
                    event = "platform.grpc.dev_plaintext_listener_enabled",
                    component = "backend-platform",
                    operation = "grpc.listen",
                    listen_address = %listen_address,
                    result = "development_only_plaintext"
                );
                None
            }
            (Some(cert), Some(key), Some(ca)) => {
                let server_certificate = std::fs::read(cert)?;
                let server_key = std::fs::read(key)?;
                let client_ca_certificate = std::fs::read(ca)?;
                Some(
                    ServerTlsConfig::new()
                        .identity(Identity::from_pem(server_certificate, server_key))
                        .client_ca_root(Certificate::from_pem(client_ca_certificate))
                        .client_auth_optional(false),
                )
            }
            _ => {
                return Err(io::Error::other(
                    "PLATFORM gRPC TLS requires all three: PLATFORM_GRPC_SERVER_CERT_FILE, PLATFORM_GRPC_SERVER_KEY_FILE and PLATFORM_GRPC_CLIENT_CA_CERT_FILE",
                ).into());
            }
        }
    };
    let listener = TcpListener::bind(listen_address).await?;
    let bound_address = listener.local_addr()?;
    eprintln!("event=platform.product_catalog.started address={bound_address}");
    let mut server = Server::builder();
    if let Some(tls) = platform_grpc_tls {
        server = server.tls_config(tls)?;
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
