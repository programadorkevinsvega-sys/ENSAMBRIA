use ensambria_core::tenant_lifecycle::{CreateTenant, create_tenant_with_outbox};
use sqlx::postgres::PgPoolOptions;
use std::{env, error::Error, time::Duration};
use uuid::Uuid;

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
    // The creator must reference an active, email-verified CORE identity created
    // through the identity flows; tenant creation verifies it before granting
    // the initial titular membership and system owner role.
    let creator_identity_id = Uuid::parse_str(&env::var("ENSAMBRIA_E2E_CREATOR_IDENTITY_ID")?)?;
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
