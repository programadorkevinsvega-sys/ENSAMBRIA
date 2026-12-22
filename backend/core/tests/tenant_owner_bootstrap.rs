use ensambria_core::{
    core_migrations::run_core_migrations_from_path,
    postgres::{ActorContext, ActorId, PgPoolConfiguration, TenantContext, TenantId, create_pool},
    tenant_lifecycle::{CreateTenant, TenantLifecycleError, create_tenant_with_outbox},
};
use sqlx::{PgPool, postgres::PgConnectOptions, types::Uuid};
use std::{str::FromStr, time::Duration};
async fn tenancy_pool() -> PgPool {
    let migration_url = std::env::var("CORE_TEST_MIGRATOR_DATABASE_URL")
        .expect("isolated PostgreSQL migration URL must be configured");
    let migrations = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations");
    run_core_migrations_from_path(&migration_url, &migrations)
        .await
        .expect("CORE migrations must apply with the restricted migration identity");
    let database_url = std::env::var("CORE_TENANT_DATABASE_URL")
        .expect("isolated PostgreSQL tenancy runtime URL must be configured");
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
        .expect("non-privileged PostgreSQL tenancy runtime must connect")
}
async fn relay_pool() -> Option<PgPool> {
    // The Outbox read belongs to the relay identity; the tenancy runtime holds
    // INSERT-only by contract. CI provides the relay URL, so the durable-event
    // assertion runs there and is skipped where the identity is absent.
    let database_url = std::env::var("CORE_OUTBOX_DATABASE_URL").ok()?;
    let options =
        PgConnectOptions::from_str(&database_url).expect("isolated PostgreSQL URL must be valid");
    let config = PgPoolConfiguration::new(
        1,
        Duration::from_secs(3),
        Some(Duration::from_secs(30)),
        Some(Duration::from_secs(300)),
    )
    .expect("integration pool settings must be valid");
    create_pool(options, config).await.ok()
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
    let pool = tenancy_pool().await;
    // Creator authenticity is a caller contract; invalid identifiers are
    // rejected before any write and the database enforces grant shape.
    let nil_creator = tenant_input(Uuid::now_v7(), Uuid::now_v7(), Uuid::nil());
    let nil_failure = create_tenant_with_outbox(&pool, &nil_creator)
        .await
        .expect_err("nil creator must be rejected before any write");
    assert_eq!(nil_failure, TenantLifecycleError::InvalidInput);
    // The template-missing branch is exercised at the unit boundary; the
    // runtime role intentionally holds read-only grants on the template tables.
    let rejected_tenant = nil_creator.tenant_id;
    let mut verification = pool.begin().await.expect("verification must begin");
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
    let outsider = Uuid::now_v7();
    let tenant = Uuid::now_v7();
    let organization = Uuid::now_v7();
    let event_id = create_tenant_with_outbox(&pool, &tenant_input(tenant, organization, creator))
        .await
        .expect("tenant creation with a creator identity must succeed");
    assert!(!event_id.is_nil());
    let mut tx = pool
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
    drop(tx);
    if let Some(relay) = relay_pool().await {
        let outbox_state: Option<String> =
            sqlx::query_scalar("SELECT status FROM core_tenancy.outbox_events WHERE event_id = $1")
                .bind(event_id)
                .fetch_optional(&relay)
                .await
                .expect("outbox row must be readable by the relay identity");
        assert_eq!(
            outbox_state.as_deref(),
            Some("pending"),
            "owner bootstrap must keep the durable alta event pending for the relay"
        );
    }
}
