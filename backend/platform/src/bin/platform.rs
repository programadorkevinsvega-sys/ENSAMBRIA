use std::{env, error::Error, io, net::SocketAddr, str::FromStr, time::Duration};

use ensambria_aws_runtime_config::{resolve_postgres_pool_limit, resolve_postgres_url_for_role};
use ensambria_platform::{
    core_authentication::CoreAuthenticationClient,
    http::{PlatformHttpState, serve},
    product_catalog::ProductCatalog,
    product_catalog_rpc::ProductCatalogRpc,
    saas_subscriptions::SaaSSubscriptions,
};
use ensambria_platform_contract::platform::product_catalog::v1::ProductCatalogServer;
use ensambria_shared_cache::TtlCache;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use tokio::net::TcpListener;
use tokio_stream::wrappers::TcpListenerStream;
use tonic::transport::{Certificate, Identity, Server, ServerTlsConfig};

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error + Send + Sync>> {
    let database_url = resolve_postgres_url_for_role(
        "platform_product_catalog_runtime",
        "PLATFORM_PRODUCT_CATALOG_DATABASE_URL",
        "backend-platform",
    )
    .await?;
    let max_connections = resolve_postgres_pool_limit(
        "client-pool-max",
        "PLATFORM_DATABASE_MAX_CONNECTIONS",
        "PLATFORM_PRODUCT_CATALOG_DATABASE_URL",
        10,
    )
    .await?;
    let listen_address = env::var("PLATFORM_GRPC_LISTEN_ADDRESS")
        .map_err(|_| io::Error::other("PLATFORM_GRPC_LISTEN_ADDRESS is required"))?
        .parse::<SocketAddr>()?;

    let pool = PgPoolOptions::new()
        .max_connections(max_connections)
        .acquire_timeout(Duration::from_secs(5))
        .connect_with(
            PgConnectOptions::from_str(&database_url)
                .map_err(|_| io::Error::other("PLATFORM_DATABASE_URL is invalid"))?,
        )
        .await?;
    let http_listen_address = env::var("PLATFORM_HTTP_LISTEN_ADDRESS")?.parse::<SocketAddr>()?;
    let core_authentication = CoreAuthenticationClient::from_env().await?;
    let http_state =
        PlatformHttpState::new(SaaSSubscriptions::new(pool.clone()), core_authentication);
    let http_task = tokio::spawn(serve(http_listen_address, http_state));

    let server_certificate = std::fs::read(
        env::var("PLATFORM_GRPC_SERVER_CERT_FILE")
            .map_err(|_| io::Error::other("PLATFORM_GRPC_SERVER_CERT_FILE is required"))?,
    )?;
    let server_key = std::fs::read(
        env::var("PLATFORM_GRPC_SERVER_KEY_FILE")
            .map_err(|_| io::Error::other("PLATFORM_GRPC_SERVER_KEY_FILE is required"))?,
    )?;
    let client_ca_certificate = std::fs::read(
        env::var("PLATFORM_GRPC_CLIENT_CA_CERT_FILE")
            .map_err(|_| io::Error::other("PLATFORM_GRPC_CLIENT_CA_CERT_FILE is required"))?,
    )?;
    let tls = ServerTlsConfig::new()
        .identity(Identity::from_pem(server_certificate, server_key))
        .client_ca_root(Certificate::from_pem(client_ca_certificate))
        .client_auth_optional(false);
    let catalog = if env::var("PLATFORM_REDIS_URL").is_ok() {
        match TtlCache::connect_from_env("platform").await {
            Ok(cache) => ProductCatalog::with_cache(pool, cache),
            Err(_) => {
                eprintln!("event=cache.redis.startup_failed result=postgres_fallback");
                ProductCatalog::new(pool)
            }
        }
    } else {
        ProductCatalog::new(pool)
    };

    let listener = TcpListener::bind(listen_address).await?;
    let bound_address = listener.local_addr()?;
    eprintln!("event=platform.product_catalog.started address={bound_address}");
    let grpc = Server::builder()
        .tls_config(tls)?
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
