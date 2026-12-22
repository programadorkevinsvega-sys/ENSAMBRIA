use ensambria_core::tenant_lifecycle::{CreateTenant, create_tenant_with_outbox};
use sqlx::{PgPool, postgres::PgPoolOptions};
use std::{env, error::Error, time::Duration};
use uuid::Uuid;

/// Creator resolution honours the caller contract of RF-101.
///
/// Staging supplies ENSAMBRIA_E2E_CREATOR_IDENTITY_ID referencing an identity
/// created by the identity flows. CI has no such flow, so it provides the
/// identity runtime URL and this runner provisions the fixture through the
/// same application SQL and actor-scoped RLS the runtime uses, then reports it.
async fn resolve_creator() -> Result<Uuid, Box<dyn Error + Send + Sync>> {
    if let Ok(provided) = env::var("ENSAMBRIA_E2E_CREATOR_IDENTITY_ID") {
        return Ok(Uuid::parse_str(&provided)?);
    }
    let identity_url = env::var("CORE_IDENTITY_DATABASE_URL")?;
    let identity_pool: PgPool = PgPoolOptions::new()
        .max_connections(1)
        .acquire_timeout(Duration::from_secs(5))
        .connect(&identity_url)
        .await?;
    let creator_identity_id = Uuid::now_v7();
    let email = format!("{creator_identity_id}@e2e.local");
    let mut tx = identity_pool.begin().await?;
    sqlx::query("SELECT set_config('app.actor_id', $1, true)")
        .bind(creator_identity_id.to_string())
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO core_identity_auth.identities
         (id, email_normalized, email_display, status, email_verified_at)
         VALUES ($1, $2, $2, 'active', clock_timestamp())",
    )
    .bind(creator_identity_id)
    .bind(&email)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(creator_identity_id)
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error + Send + Sync>> {
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .acquire_timeout(Duration::from_secs(5))
        .connect(&env::var("CORE_TENANT_DATABASE_URL")?)
        .await?;
    // Fresh IDs make every manual staging execution independently repeatable.
    let tenant_id = Uuid::now_v7();
    let organization_id = Uuid::now_v7();
    let product_id = Uuid::parse_str(&env::var("ENSAMBRIA_E2E_PRODUCT_ID")?)?;
    let creator_identity_id = resolve_creator().await?;
    let event_id = create_tenant_with_outbox(
        &pool,
        &CreateTenant {
            tenant_id,
            organization_id,
            product_id,
            validated_product_config_version: 1,
            creator_identity_id,
            organization_name: format!("ENSAMBRIA staging E2E {tenant_id}"),
            country_code: None,
            currency_code: None,
            locale: None,
            time_zone: None,
            correlation_id: Uuid::now_v7(),
        },
    )
    .await?;
    println!("TENANT_ID={tenant_id}");
    println!("EVENT_ID={event_id}");
    println!("PRODUCT_ID={product_id}");
    println!("CREATOR_IDENTITY_ID={creator_identity_id}");
    Ok(())
}
