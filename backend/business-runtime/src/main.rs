use std::{error::Error, net::SocketAddr, sync::Arc};

mod auth_pages;
mod core_adapters;
mod http;

use crate::http::{ApiState, router};
use ensambria_aws_runtime_config::{resolve_postgres_pool_limit, resolve_postgres_url_for_role};
use ensambria_business::service::BusinessService;
use ensambria_shared_cache::TtlCache;
use sqlx::postgres::PgPoolOptions;
use tokio::net::TcpListener;

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    let (auth, tenancy) = core_adapters::connect_core_adapters()?;
    let auth = Arc::new(auth);
    let tenancy = Arc::new(tenancy);

    let business_url = resolve_postgres_url_for_role(
        "business_establishment_catalog_runtime",
        "BUSINESS_DATABASE_URL",
        "backend-business",
    )
    .await?;
    let business_max = resolve_postgres_pool_limit(
        "client-pool-max",
        "BUSINESS_DATABASE_MAX_CONNECTIONS",
        "BUSINESS_DATABASE_URL",
        32,
    )
    .await?;
    let business_pool = PgPoolOptions::new()
        .max_connections(business_max)
        .acquire_timeout(std::time::Duration::from_secs(5))
        .connect(&business_url)
        .await?;

    let redis_required = std::env::var("ENSAMBRIA_REDIS_REQUIRED")
        .is_ok_and(|value| value.eq_ignore_ascii_case("true"));
    let cache = match TtlCache::connect_from_env("business").await {
        Ok(cache) => Some(cache),
        Err(error) if redis_required => {
            return Err(format!("required Redis BUSINESS cache is unavailable: {error}").into());
        }
        Err(error) => {
            tracing::warn!(
                event = "cache.redis.business_unavailable",
                error = %error,
                fallback = "postgres"
            );
            None
        }
    };
    let business = BusinessService::new(business_pool.clone(), cache, tenancy);
    let state = Arc::new(ApiState {
        auth,
        business,
        readiness_pool: business_pool.clone(),
    });
    let app = router(state);

    let address: SocketAddr = std::env::var("BUSINESS_HTTP_LISTEN_ADDRESS")
        .unwrap_or_else(|_| "127.0.0.1:22100".to_owned())
        .parse()?;
    let listener = TcpListener::bind(address).await?;
    tracing::info!(event="business.http.started", address=%listener.local_addr()?);
    axum::serve(listener, app).await?;
    business_pool.close().await;
    Ok(())
}
