use crate::tenant_outbox::{TenantCreatedOutboxEvent, enqueue_tenant_created};
// File-length exception (246 code lines, above the 200-line default): the owner
// bootstrap must stay in the same module as the tenant transaction it extends;
// extracting it would split one atomic contract across files without reducing
// complexity. Documented per docs/requerimiento.md §20 file-size policy.
use sqlx::PgPool;
use uuid::Uuid;

#[derive(Clone, Debug)]
pub struct CreateTenant {
    pub tenant_id: Uuid,
    pub organization_id: Uuid,
    pub product_id: Uuid,
    /// Product version already validated through the PLATFORM product contract.
    pub validated_product_config_version: i32,
    /// Global identity that receives the initial titular/administration membership.
    pub creator_identity_id: Uuid,
    pub organization_name: String,
    pub country_code: Option<String>,
    pub currency_code: Option<String>,
    pub locale: Option<String>,
    pub time_zone: Option<String>,
    pub correlation_id: Uuid,
}

const TENANT_OWNER_SYSTEM_ROLE: &str = "tenant_owner";

pub async fn create_tenant_with_outbox(
    pool: &PgPool,
    input: &CreateTenant,
) -> Result<Uuid, TenantLifecycleError> {
    if input.tenant_id.is_nil()
        || input.organization_id.is_nil()
        || input.product_id.is_nil()
        || input.creator_identity_id.is_nil()
        || input.correlation_id.is_nil()
        || input.validated_product_config_version <= 0
        || input.organization_name.trim().is_empty()
        || !valid_regional_context(
            input.country_code.as_deref(),
            input.currency_code.as_deref(),
            input.locale.as_deref(),
            input.time_zone.as_deref(),
        )
    {
        return Err(TenantLifecycleError::InvalidInput);
    }

    let event_id = Uuid::now_v7();
    let payload = serde_json::json!({
        "tenantId": input.tenant_id,
        "productId": input.product_id,
        "productConfigVersion": input.validated_product_config_version
    });
    let payload_json =
        serde_json::to_string(&payload).map_err(|_| TenantLifecycleError::InvalidInput)?;
    let mut tx = pool
        .begin()
        .await
        .map_err(|_| TenantLifecycleError::Storage)?;

    sqlx::query("SELECT set_config('app.tenant_id', $1, true)")
        .bind(input.tenant_id.to_string())
        .execute(&mut *tx)
        .await
        .map_err(|_| TenantLifecycleError::Storage)?;
    sqlx::query(
        "INSERT INTO core_tenancy.tenants (id,status,country_code,currency_code,locale,time_zone)
         VALUES ($1,'provisioning',$2,$3,$4,$5)",
    )
    .bind(input.tenant_id)
    .bind(input.country_code.as_deref())
    .bind(input.currency_code.as_deref())
    .bind(input.locale.as_deref())
    .bind(input.time_zone.as_deref())
    .execute(&mut *tx)
    .await
    .map_err(|_| TenantLifecycleError::Storage)?;
    sqlx::query(
        "INSERT INTO core_tenancy.organizations
         (id,tenant_id,display_name,country_code,currency_code,locale,time_zone)
         VALUES ($1,$2,$3,$4,$5,$6,$7)",
    )
    .bind(input.organization_id)
    .bind(input.tenant_id)
    .bind(input.organization_name.trim())
    .bind(input.country_code.as_deref())
    .bind(input.currency_code.as_deref())
    .bind(input.locale.as_deref())
    .bind(input.time_zone.as_deref())
    .execute(&mut *tx)
    .await
    .map_err(|_| TenantLifecycleError::Storage)?;
    sqlx::query(
        "INSERT INTO core_tenancy.tenant_products
         (tenant_id,product_id,product_config_version,association_status,validated_at)
         VALUES ($1,$2,$3,'pending',clock_timestamp())",
    )
    .bind(input.tenant_id)
    .bind(input.product_id)
    .bind(input.validated_product_config_version)
    .execute(&mut *tx)
    .await
    .map_err(|_| TenantLifecycleError::Storage)?;
    bootstrap_tenant_owner(&mut tx, input).await?;

    enqueue_tenant_created(
        &mut tx,
        &TenantCreatedOutboxEvent {
            event_id,
            tenant_id: input.tenant_id,
            product_id: input.product_id,
            product_config_version: input.validated_product_config_version,
            aggregate_version: 1,
            correlation_id: input.correlation_id,
            payload_json: &payload_json,
        },
    )
    .await
    .map_err(|_| TenantLifecycleError::Storage)?;
    tx.commit()
        .await
        .map_err(|_| TenantLifecycleError::Storage)?;
    Ok(event_id)
}

/// Grants the creator the initial active membership and the tenant-scoped
/// system owner role instantiated from the versioned template tables, inside
/// the same local transaction as the tenant rows (RF-101, requerimiento §2.2).
async fn bootstrap_tenant_owner(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    input: &CreateTenant,
) -> Result<(), TenantLifecycleError> {
    let creator_active: bool =
        sqlx::query_scalar("SELECT core_identity_auth.identity_is_active($1)")
            .bind(input.creator_identity_id)
            .fetch_one(&mut **tx)
            .await
            .map_err(|_| TenantLifecycleError::Storage)?;
    if !creator_active {
        return Err(TenantLifecycleError::CreatorInvalid);
    }
    let template: Option<(String, String)> =
        sqlx::query_as("SELECT code, display_name FROM core_tenancy.system_roles WHERE code = $1")
            .bind(TENANT_OWNER_SYSTEM_ROLE)
            .fetch_optional(&mut **tx)
            .await
            .map_err(|_| TenantLifecycleError::Storage)?;
    let Some((role_code, role_display)) = template else {
        return Err(TenantLifecycleError::SystemRoleTemplateMissing);
    };
    let expected_bindings: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM core_tenancy.system_role_permissions WHERE system_role_code = $1",
    )
    .bind(&role_code)
    .fetch_one(&mut **tx)
    .await
    .map_err(|_| TenantLifecycleError::Storage)?;
    if expected_bindings == 0 {
        return Err(TenantLifecycleError::SystemRoleTemplateMissing);
    }
    let role_id = Uuid::now_v7();
    let membership_id = Uuid::now_v7();
    let instantiated = sqlx::query(
        "INSERT INTO core_tenancy.tenant_roles (id, tenant_id, code, display_name, is_system)
         SELECT $1, $2, $3, $4, true",
    )
    .bind(role_id)
    .bind(input.tenant_id)
    .bind(&role_code)
    .bind(&role_display)
    .execute(&mut **tx)
    .await
    .map_err(|_| TenantLifecycleError::Storage)?
    .rows_affected();
    if instantiated != 1 {
        return Err(TenantLifecycleError::Storage);
    }
    let bound = sqlx::query(
        "INSERT INTO core_tenancy.tenant_role_permissions (tenant_id, role_id, permission_code)
         SELECT $1, $2, permission_code
           FROM core_tenancy.system_role_permissions
          WHERE system_role_code = $3",
    )
    .bind(input.tenant_id)
    .bind(role_id)
    .bind(&role_code)
    .execute(&mut **tx)
    .await
    .map_err(|_| TenantLifecycleError::Storage)?
    .rows_affected();
    if bound != expected_bindings as u64 {
        return Err(TenantLifecycleError::Storage);
    }
    sqlx::query(
        "INSERT INTO core_tenancy.tenant_memberships (id, tenant_id, identity_id, status)
         VALUES ($1, $2, $3, 'active')",
    )
    .bind(membership_id)
    .bind(input.tenant_id)
    .bind(input.creator_identity_id)
    .execute(&mut **tx)
    .await
    .map_err(|_| TenantLifecycleError::Storage)?;
    sqlx::query(
        "INSERT INTO core_tenancy.membership_role_assignments
         (id, tenant_id, membership_id, role_id, scope_type)
         VALUES ($1, $2, $3, $4, 'tenant')",
    )
    .bind(Uuid::now_v7())
    .bind(input.tenant_id)
    .bind(membership_id)
    .bind(role_id)
    .execute(&mut **tx)
    .await
    .map_err(|_| TenantLifecycleError::Storage)?;
    Ok(())
}

fn valid_regional_context(
    country_code: Option<&str>,
    currency_code: Option<&str>,
    locale: Option<&str>,
    time_zone: Option<&str>,
) -> bool {
    let valid_code = |value: Option<&str>, length| {
        value.is_none_or(|value| {
            value.len() == length && value.bytes().all(|byte| byte.is_ascii_uppercase())
        })
    };

    valid_code(country_code, 2)
        && valid_code(currency_code, 3)
        && locale.is_none_or(|value| !value.trim().is_empty())
        && time_zone.is_none_or(|value| !value.trim().is_empty())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TenantLifecycleError {
    InvalidInput,
    CreatorInvalid,
    SystemRoleTemplateMissing,
    Storage,
}

impl std::fmt::Display for TenantLifecycleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::InvalidInput => "tenant creation input is invalid",
            Self::CreatorInvalid => "tenant creator identity is missing or not active",
            Self::SystemRoleTemplateMissing => "tenant owner system role template is not installed",
            Self::Storage => "CORE tenant creation transaction failed",
        })
    }
}
impl std::error::Error for TenantLifecycleError {}

#[cfg(test)]
mod tests {
    use super::valid_regional_context;

    #[test]
    fn regional_context_can_remain_absent_until_a_market_is_authorized() {
        assert!(valid_regional_context(None, None, None, None));
        assert!(!valid_regional_context(Some("co"), None, None, None));
        assert!(!valid_regional_context(None, Some("COP"), Some(" "), None));
    }
}
