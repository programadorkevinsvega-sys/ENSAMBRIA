use std::{error::Error, net::SocketAddr, sync::Arc};

mod http;

use crate::http::{ApiState, router};
use ensambria_aws_runtime_config::{resolve_postgres_pool_limit, resolve_postgres_url_for_role};
use ensambria_business::service::BusinessService;
use ensambria_core::tenancy_access::CoreTenancyAccess;
use ensambria_core::{
    identity_authentication::{
        email_outbox::OutboxEmailDelivery, production::authentication_service_from_env,
    },
    postgres::PgDatabaseConfiguration,
};
use ensambria_shared_cache::TtlCache;
use sqlx::postgres::PgPoolOptions;
use tokio::net::TcpListener;

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    // Each PostgreSQL identity is resolved independently from its own SSM
    // SecureString. Direct URLs are only a CI/test injection path.
    let core_url = resolve_postgres_url_for_role(
        "core_identity_auth_runtime",
        "DATABASE_URL",
        "backend-business",
    )
    .await?;
    let core_max = resolve_postgres_pool_limit(
        "client-pool-max",
        "CORE_DATABASE_MAX_CONNECTIONS",
        "DATABASE_URL",
        10,
    )
    .await?;
    let core_config = PgDatabaseConfiguration::from_url_with_max_connections(&core_url, core_max)?;
    let core_pool = core_config.connect_lazy();

    let tenancy_url = resolve_postgres_url_for_role(
        "core_tenancy_runtime",
        "CORE_TENANCY_DATABASE_URL",
        "backend-business",
    )
    .await?;
    let tenancy_max = resolve_postgres_pool_limit(
        "client-pool-max",
        "CORE_TENANCY_DATABASE_MAX_CONNECTIONS",
        "CORE_TENANCY_DATABASE_URL",
        16,
    )
    .await?;
    let tenancy_pool = PgPoolOptions::new()
        .max_connections(tenancy_max)
        .acquire_timeout(std::time::Duration::from_secs(5))
        .connect(&tenancy_url)
        .await?;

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
    let auth_cache = match TtlCache::connect_from_env("auth").await {
        Ok(cache) => Some(cache),
        Err(error) if redis_required => {
            return Err(format!("required Redis auth cache is unavailable: {error}").into());
        }
        Err(error) => {
            tracing::warn!(
                event = "auth.rate_limit.redis_unavailable",
                error = %error,
                fallback = "postgres"
            );
            None
        }
    };
    let auth_service = authentication_service_from_env(core_pool.clone())?;
    let auth_service = match auth_cache {
        Some(cache) => auth_service.with_rate_limit_cache(cache),
        None => auth_service,
    };
    let auth = Arc::new(auth_service);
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
    let tenancy = Arc::new(CoreTenancyAccess::new(tenancy_pool.clone()));
    let business = BusinessService::new(business_pool.clone(), cache, tenancy);
    let state = Arc::new(ApiState { auth, business });
    let app = router::<OutboxEmailDelivery>(state);

    let address: SocketAddr = std::env::var("BUSINESS_HTTP_LISTEN_ADDRESS")
        .unwrap_or_else(|_| "127.0.0.1:22100".to_owned())
        .parse()?;
    let listener = TcpListener::bind(address).await?;
    tracing::info!(event="business.http.started", address=%listener.local_addr()?);
    axum::serve(listener, app).await?;
    business_pool.close().await;
    tenancy_pool.close().await;
    Ok(())
}
