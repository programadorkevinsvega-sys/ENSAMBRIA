use ensambria_core::{
    postgres::{ActorContext, ActorId, TenantContext, TenantId},
    tenant_lifecycle::{CreateTenant, create_tenant_with_outbox},
};
use sqlx::{PgPool, postgres::PgPoolOptions};
use std::{env, error::Error, time::Duration};
use uuid::Uuid;

/// Creator resolution honours the caller contract of RF-101.
///
/// Manual staging/DEV execution supplies ENSAMBRIA_E2E_CREATOR_IDENTITY_ID
/// from the actual CORE identity registration and email-verification flow.
/// CI has no such flow, so it provides the identity runtime URL and this
/// runner provisions the fixture through actor-scoped application SQL.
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
    if env::var("ENSAMBRIA_ENV").as_deref() == Ok("development")
        && env::var("ENSAMBRIA_DEV_RF101_CONFIRM").as_deref() != Ok("RUN-DEV-RF101-E2E")
    {
        return Err(
            "development tenant E2E requires ENSAMBRIA_DEV_RF101_CONFIRM=RUN-DEV-RF101-E2E".into(),
        );
    }
    let tenant_database_url =
        env::var("CORE_TENANT_DATABASE_URL").or_else(|_| env::var("CORE_TENANCY_DATABASE_URL"))?;
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .acquire_timeout(Duration::from_secs(5))
        .connect(&tenant_database_url)
        .await?;
    // Fresh IDs make every manual staging/DEV execution independently repeatable.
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
            organization_name: format!("ENSAMBRIA tenant-owner E2E {tenant_id}"),
            country_code: None,
            currency_code: None,
            locale: None,
            time_zone: None,
            correlation_id: Uuid::now_v7(),
        },
    )
    .await?;
    verify_owner_bootstrap(&pool, tenant_id, creator_identity_id).await?;
    println!("RF101_OWNER_BOOTSTRAP=passed");
    println!("TENANT_ID={tenant_id}");
    println!("EVENT_ID={event_id}");
    println!("PRODUCT_ID={product_id}");
    println!("CREATOR_IDENTITY_ID={creator_identity_id}");
    Ok(())
}

async fn verify_owner_bootstrap(
    pool: &PgPool,
    tenant_id: Uuid,
    creator_identity_id: Uuid,
) -> Result<(), Box<dyn Error + Send + Sync>> {
    let mut tx = pool.begin().await?;
    ActorContext::new(ActorId::new(creator_identity_id))
        .establish(&mut tx)
        .await?;
    TenantContext::new(TenantId::new(tenant_id))
        .establish(&mut tx)
        .await?;

    let active_tenant: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM core_tenancy.tenants WHERE id = $1 AND status = 'active')",
    )
    .bind(tenant_id)
    .fetch_one(&mut *tx)
    .await?;

    let active_memberships: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM core_tenancy.tenant_memberships \
         WHERE tenant_id = $1 AND identity_id = $2 AND status = 'active'",
    )
    .bind(tenant_id)
    .bind(creator_identity_id)
    .fetch_one(&mut *tx)
    .await?;

    let owner_roles: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM core_tenancy.tenant_roles \
         WHERE tenant_id = $1 AND is_system",
    )
    .bind(tenant_id)
    .fetch_one(&mut *tx)
    .await?;

    let owner_assignments: i64 = sqlx::query_scalar(
        "SELECT count(*) \
           FROM core_tenancy.membership_role_assignments AS assignment \
           JOIN core_tenancy.tenant_memberships AS membership \
             ON membership.tenant_id = assignment.tenant_id \
            AND membership.id = assignment.membership_id \
           JOIN core_tenancy.tenant_roles AS role \
             ON role.tenant_id = assignment.tenant_id \
            AND role.id = assignment.role_id \
          WHERE assignment.tenant_id = $1 \
            AND membership.identity_id = $2 \
            AND membership.status = 'active' \
            AND role.is_system \
            AND role.code = 'tenant_owner'",
    )
    .bind(tenant_id)
    .bind(creator_identity_id)
    .fetch_one(&mut *tx)
    .await?;

    let tenant_scope_assignments: i64 = sqlx::query_scalar(
        "SELECT count(*) \
           FROM core_tenancy.membership_role_assignments AS assignment \
           JOIN core_tenancy.tenant_memberships AS membership \
             ON membership.tenant_id = assignment.tenant_id \
            AND membership.id = assignment.membership_id \
           JOIN core_tenancy.tenant_roles AS role \
             ON role.tenant_id = assignment.tenant_id \
            AND role.id = assignment.role_id \
          WHERE assignment.tenant_id = $1 \
            AND membership.identity_id = $2 \
            AND membership.status = 'active' \
            AND role.is_system \
            AND role.code = 'tenant_owner' \
            AND assignment.scope_type = 'tenant' \
            AND assignment.organization_id IS NULL \
            AND assignment.branch_id IS NULL",
    )
    .bind(tenant_id)
    .bind(creator_identity_id)
    .fetch_one(&mut *tx)
    .await?;

    let tenant_manage: bool = sqlx::query_scalar(
        "SELECT core_tenancy.has_permission($1, $2, 'tenant.manage', NULL, NULL)",
    )
    .bind(creator_identity_id)
    .bind(tenant_id)
    .fetch_one(&mut *tx)
    .await?;

    let outsider_manage: bool = sqlx::query_scalar(
        "SELECT core_tenancy.has_permission($1, $2, 'tenant.manage', NULL, NULL)",
    )
    .bind(Uuid::now_v7())
    .bind(tenant_id)
    .fetch_one(&mut *tx)
    .await?;

    if !active_tenant
        || active_memberships != 1
        || owner_roles != 1
        || owner_assignments != 1
        || tenant_scope_assignments != 1
        || !tenant_manage
        || outsider_manage
    {
        return Err(format!(
            "RF-101 verification failed: tenant_active={active_tenant}, active_creator_memberships={active_memberships}, system_roles={owner_roles}, tenant_owner_assignments={owner_assignments}, tenant_scope_assignments={tenant_scope_assignments}, creator_tenant_manage={tenant_manage}, outsider_tenant_manage={outsider_manage}"
        )
        .into());
    }

    tx.commit().await?;
    Ok(())
}
