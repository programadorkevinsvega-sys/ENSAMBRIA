use ensambria_core::{
    core_migrations::run_core_migrations_from_path,
    postgres::{ActorContext, ActorId, PgPoolConfiguration, TenantContext, TenantId, create_pool},
    tenant_lifecycle::{CreateTenant, TenantLifecycleError, create_tenant_with_outbox},
};
use sqlx::{PgPool, postgres::PgConnectOptions, types::Uuid};
use std::{str::FromStr, time::Duration};
async fn connect_pool(variable: &str) -> PgPool {
    let database_url = std::env::var(variable)
        .unwrap_or_else(|_| panic!("{variable} must point to an isolated PostgreSQL runtime"));
    let options =
        PgConnectOptions::from_str(&database_url).expect("isolated PostgreSQL URL must be valid");
    let config = PgPoolConfiguration::new(
        2,
        Duration::from_secs(3),
        Some(Duration::from_secs(30)),
        Some(Duration::from_secs(300)),
    )
    .expect("integration pool settings must be valid");
    create_pool(options, config)
        .await
        .expect("non-privileged PostgreSQL runtime must connect")
}
async fn test_pools() -> (PgPool, PgPool) {
    let migration_url = std::env::var("CORE_TEST_MIGRATOR_DATABASE_URL")
        .expect("isolated PostgreSQL migration URL must be configured");
    let migrations = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations");
    run_core_migrations_from_path(&migration_url, &migrations)
        .await
        .expect("CORE migrations must apply with the restricted migration identity");
    let identity_pool = connect_pool("CORE_TEST_DATABASE_URL").await;
    let tenancy_pool = connect_pool("CORE_TENANT_DATABASE_URL").await;
    (identity_pool, tenancy_pool)
}
async fn create_active_identity(pool: &PgPool, identity_id: Uuid) {
    let email = format!("{identity_id}@example.test");
    let mut transaction = pool.begin().await.expect("identity transaction must begin");
    ActorContext::new(ActorId::new(identity_id))
        .establish(&mut transaction)
        .await
        .expect("identity actor context must be established");
    sqlx::query(
        "INSERT INTO core_identity_auth.identities (id, email_normalized, email_display, status, email_verified_at) VALUES ($1, $2, $2, 'active', clock_timestamp())",
    )
    .bind(identity_id)
    .bind(&email)
    .execute(&mut *transaction)
    .await
    .expect("active identity fixture must be created");
    transaction
        .commit()
        .await
        .expect("identity fixture must commit");
}
fn tenant_input(tenant_id: Uuid, organization_id: Uuid, creator: Uuid) -> CreateTenant {
    CreateTenant {
        tenant_id,
        organization_id,
        product_id: Uuid::now_v7(),
        validated_product_config_version: 1,
        creator_identity_id: creator,
        organization_name: "Owner bootstrap".to_string(),
        country_code: None,
        currency_code: None,
        locale: None,
        time_zone: None,
        correlation_id: Uuid::now_v7(),
    }
}
#[tokio::test]
async fn tenant_creation_grants_creator_the_system_owner_role_and_nothing_else() {
    let (identity_pool, tenancy_pool) = test_pools().await;
    // A tenant id whose creation must fail leaves no partial rows behind.
    let rejected_tenant = Uuid::now_v7();
    let unknown_creator = Uuid::now_v7();
    let rejected = create_tenant_with_outbox(
        &tenancy_pool,
        &tenant_input(rejected_tenant, Uuid::now_v7(), unknown_creator),
    )
    .await
    .expect_err("unknown creator must be rejected");
    assert_eq!(rejected, TenantLifecycleError::CreatorInvalid);
    let nil_creator = tenant_input(Uuid::now_v7(), Uuid::now_v7(), Uuid::nil());
    let nil_failure = create_tenant_with_outbox(&tenancy_pool, &nil_creator)
        .await
        .expect_err("nil creator must be rejected before any write");
    assert_eq!(nil_failure, TenantLifecycleError::InvalidInput);
    let mut verification = tenancy_pool.begin().await.expect("verification must begin");
    TenantContext::new(TenantId::new(rejected_tenant))
        .establish(&mut verification)
        .await
        .expect("rejected tenant context must be established");
    let leftover: i64 =
        sqlx::query_scalar("SELECT count(*) FROM core_tenancy.tenants WHERE id = $1")
            .bind(rejected_tenant)
            .fetch_one(&mut *verification)
            .await
            .expect("rejected tenant must be countable");
    assert_eq!(leftover, 0, "failed creation must not persist the tenant");
    let creator = Uuid::now_v7();
    create_active_identity(&identity_pool, creator).await;
    let outsider = Uuid::now_v7();
    create_active_identity(&identity_pool, outsider).await;
    let tenant = Uuid::now_v7();
    let organization = Uuid::now_v7();
    let event_id =
        create_tenant_with_outbox(&tenancy_pool, &tenant_input(tenant, organization, creator))
            .await
            .expect("tenant creation with active creator must succeed");
    assert!(!event_id.is_nil());
    let mut tx = tenancy_pool
        .begin()
        .await
        .expect("assertion transaction must begin");
    ActorContext::new(ActorId::new(creator))
        .establish(&mut tx)
        .await
        .expect("creator actor context must be established");
    TenantContext::new(TenantId::new(tenant))
        .establish(&mut tx)
        .await
        .expect("tenant context must be established");
    for permission in [
        "tenant.manage",
        "membership.manage",
        "organization.manage",
        "branch.manage",
        "product.association.read",
    ] {
        let allowed: bool =
            sqlx::query_scalar("SELECT core_tenancy.has_permission($1, $2, $3, NULL, NULL)")
                .bind(creator)
                .bind(tenant)
                .bind(permission)
                .fetch_one(&mut *tx)
                .await
                .unwrap_or_else(|_| panic!("owner permission {permission} must be evaluable"));
        assert!(allowed, "system owner role must grant {permission}");
    }
    let denied: bool =
        sqlx::query_scalar("SELECT core_tenancy.has_permission($1, $2, 'tenant.read', NULL, NULL)")
            .bind(outsider)
            .bind(tenant)
            .fetch_one(&mut *tx)
            .await
            .expect("outsider permission must be evaluable");
    assert!(
        !denied,
        "an identity without membership must hold no permission"
    );
    let system_roles: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM core_tenancy.tenant_roles WHERE tenant_id = $1 AND is_system",
    )
    .bind(tenant)
    .fetch_one(&mut *tx)
    .await
    .expect("system roles must be countable");
    assert_eq!(system_roles, 1, "exactly one system owner role must exist");
    let outbox_state: Option<String> =
        sqlx::query_scalar("SELECT status FROM core_tenancy.outbox_events WHERE event_id = $1")
            .bind(event_id)
            .fetch_optional(&mut *tx)
            .await
            .expect("outbox row must be readable");
    assert_eq!(
        outbox_state.as_deref(),
        Some("pending"),
        "owner bootstrap must keep the durable alta event pending for the relay"
    );
}
