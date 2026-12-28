use std::{
    env,
    error::Error,
    fmt,
    path::{Path, PathBuf},
    str::FromStr,
    time::Instant,
};

use sqlx::{
    Connection,
    postgres::{PgConnectOptions, PgConnection},
};
use tracing::Instrument;
use uuid::Uuid;

const PLATFORM_MIGRATION_LOCK_NAMESPACE: i32 = 0x454E5341;
const PLATFORM_MIGRATION_LOCK_RESOURCE: i32 = 2;

#[derive(Clone, Copy)]
pub enum PlatformMigrationFailureKind {
    Configuration,
    Connection,
    OwnerRole,
    Migration,
}

impl PlatformMigrationFailureKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Configuration => "configuration",
            Self::Connection => "connection",
            Self::OwnerRole => "owner_role",
            Self::Migration => "migration",
        }
    }
}

pub struct PlatformMigrationError {
    failure_kind: PlatformMigrationFailureKind,
    message: &'static str,
    source: Option<Box<dyn Error + Send + Sync>>,
}

impl PlatformMigrationError {
    fn new(
        failure_kind: PlatformMigrationFailureKind,
        message: &'static str,
        source: Option<Box<dyn Error + Send + Sync>>,
    ) -> Self {
        Self {
            failure_kind,
            message,
            source,
        }
    }

    pub fn failure_kind(&self) -> PlatformMigrationFailureKind {
        self.failure_kind
    }

    fn sqlstate(&self) -> Option<String> {
        let mut source = self.source();
        while let Some(error) = source {
            if let Some(sqlx::Error::Database(database_error)) = error.downcast_ref::<sqlx::Error>()
            {
                return database_error.code().map(|code| code.into_owned());
            }
            source = error.source();
        }
        None
    }
}

impl fmt::Debug for PlatformMigrationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PlatformMigrationError")
            .field("failure_kind", &self.failure_kind.as_str())
            .field("message", &self.message)
            .finish_non_exhaustive()
    }
}

impl fmt::Display for PlatformMigrationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.message)
    }
}

impl Error for PlatformMigrationError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        self.source
            .as_deref()
            .map(|source| source as &(dyn Error + 'static))
    }
}

pub fn migration_database_url_from_env() -> Result<String, PlatformMigrationError> {
    match env::var("MIGRATIONS_DATABASE_URL") {
        Ok(database_url) => Ok(database_url),
        Err(env::VarError::NotPresent) | Err(env::VarError::NotUnicode(_)) => {
            Err(PlatformMigrationError::new(
                PlatformMigrationFailureKind::Configuration,
                "MIGRATIONS_DATABASE_URL is missing or invalid",
                None,
            ))
        }
    }
}

pub async fn run_platform_migrations(database_url: &str) -> Result<(), PlatformMigrationError> {
    let migrations_path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("migrations");
    run_platform_migrations_from_path(database_url, &migrations_path).await
}

pub async fn run_platform_migrations_from_path(
    database_url: &str,
    migrations_path: &Path,
) -> Result<(), PlatformMigrationError> {
    let correlation_id = Uuid::now_v7();
    let trace_id = Uuid::now_v7();
    let span = tracing::info_span!(
        "database.migrations",
        component = "backend-platform",
        operation = "migrations.apply",
        dependency = "postgresql",
        correlation_id = %correlation_id,
        trace_id = %trace_id.simple()
    );
    let started_at = Instant::now();

    let result = async {
        let connect_options = PgConnectOptions::from_str(database_url).map_err(|source| {
            PlatformMigrationError::new(
                PlatformMigrationFailureKind::Configuration,
                "MIGRATIONS_DATABASE_URL is invalid",
                Some(Box::new(source)),
            )
        })?;
        let mut connection =
            PgConnection::connect_with(&connect_options)
                .await
                .map_err(|source| {
                    PlatformMigrationError::new(
                        PlatformMigrationFailureKind::Connection,
                        "PLATFORM migration database connection failed",
                        Some(Box::new(source)),
                    )
                })?;

        let (
            migration_identity,
            is_superuser,
            can_create_database,
            can_create_roles,
            can_create_schema,
        ): (String, bool, bool, bool, bool) = sqlx::query_as(
            "SELECT session_user::text, rolsuper, rolcreatedb, rolcreaterole, \
                    has_database_privilege(session_user, current_database(), 'CREATE') \
             FROM pg_catalog.pg_roles WHERE rolname = session_user",
        )
        .fetch_one(&mut connection)
        .await
        .map_err(|source| {
            PlatformMigrationError::new(
                PlatformMigrationFailureKind::OwnerRole,
                "PLATFORM migration identity could not be verified",
                Some(Box::new(source)),
            )
        })?;

        if migration_identity != "core_migrator"
            || is_superuser
            || can_create_database
            || can_create_roles
            || can_create_schema
        {
            return Err(PlatformMigrationError::new(
                PlatformMigrationFailureKind::OwnerRole,
                "PLATFORM migration identity does not have the required restricted privileges",
                None,
            ));
        }

        let owner_roles = [
            (
                "platform_product_catalog_schema_owner",
                "platform_product_catalog",
            ),
            (
                "platform_tenant_onboarding_schema_owner",
                "platform_tenant_onboarding",
            ),
            (
                "platform_commercial_policies_schema_owner",
                "platform_commercial_policies",
            ),
            (
                "platform_saas_subscriptions_schema_owner",
                "platform_saas_subscriptions",
            ),
        ];
        for (owner_role, schema_name) in owner_roles {
            let (
                owner_can_login,
                owner_is_superuser,
                owner_can_create_database,
                owner_can_create_roles,
                owner_bypasses_rls,
                owner_can_create_schema,
            ): (bool, bool, bool, bool, bool, bool) = sqlx::query_as(
                "SELECT rolcanlogin, rolsuper, rolcreatedb, rolcreaterole, rolbypassrls, \
                        has_schema_privilege(rolname, $1, 'CREATE') \
                 FROM pg_catalog.pg_roles WHERE rolname = $2",
            )
            .bind(schema_name)
            .bind(owner_role)
            .fetch_one(&mut connection)
            .await
            .map_err(|source| {
                PlatformMigrationError::new(
                    PlatformMigrationFailureKind::OwnerRole,
                    "PLATFORM schema-owner privileges could not be verified",
                    Some(Box::new(source)),
                )
            })?;

            if owner_can_login
                || owner_is_superuser
                || owner_can_create_database
                || owner_can_create_roles
                || owner_bypasses_rls
                || !owner_can_create_schema
            {
                return Err(PlatformMigrationError::new(
                    PlatformMigrationFailureKind::OwnerRole,
                    "PLATFORM schema-owner role has invalid privileges",
                    None,
                ));
            }
        }

        let schema_owners: Vec<(String, String)> = sqlx::query_as(
            "SELECT n.nspname::text, pg_catalog.pg_get_userbyid(n.nspowner)::text \
             FROM pg_catalog.pg_namespace n \
             WHERE n.nspname IN ('platform_product_catalog', 'platform_tenant_onboarding', \
                                 'platform_commercial_policies', 'platform_saas_subscriptions') \
             ORDER BY n.nspname",
        )
        .fetch_all(&mut connection)
        .await
        .map_err(|source| {
            PlatformMigrationError::new(
                PlatformMigrationFailureKind::OwnerRole,
                "PLATFORM schema ownership could not be verified",
                Some(Box::new(source)),
            )
        })?;
        if schema_owners
            != vec![
                (
                    "platform_commercial_policies".to_owned(),
                    "platform_commercial_policies_schema_owner".to_owned(),
                ),
                (
                    "platform_product_catalog".to_owned(),
                    "platform_product_catalog_schema_owner".to_owned(),
                ),
                (
                    "platform_saas_subscriptions".to_owned(),
                    "platform_saas_subscriptions_schema_owner".to_owned(),
                ),
                (
                    "platform_tenant_onboarding".to_owned(),
                    "platform_tenant_onboarding_schema_owner".to_owned(),
                ),
            ]
        {
            return Err(PlatformMigrationError::new(
                PlatformMigrationFailureKind::OwnerRole,
                "PLATFORM module schemas must be owned by their dedicated non-login roles",
                None,
            ));
        }

        let (
            migrator_can_assume_product_owner,
            migrator_can_assume_onboarding_owner,
            migrator_can_assume_commercial_owner,
            migrator_can_assume_subscriptions_owner,
            migrator_can_assume_product_runtime,
            migrator_can_assume_onboarding_runtime,
            migrator_can_assume_commercial_runtime,
            migrator_can_assume_subscriptions_runtime,
        ): (bool, bool, bool, bool, bool, bool, bool, bool) = sqlx::query_as(
            "SELECT pg_has_role('core_migrator', 'platform_product_catalog_schema_owner', 'MEMBER'), \
                    pg_has_role('core_migrator', 'platform_tenant_onboarding_schema_owner', 'MEMBER'), \
                    pg_has_role('core_migrator', 'platform_commercial_policies_schema_owner', 'MEMBER'), \
                    pg_has_role('core_migrator', 'platform_saas_subscriptions_schema_owner', 'MEMBER'), \
                    pg_has_role('core_migrator', 'platform_product_catalog_runtime', 'MEMBER'), \
                    pg_has_role('core_migrator', 'platform_tenant_onboarding_runtime', 'MEMBER'), \
                    pg_has_role('core_migrator', 'platform_commercial_policies_runtime', 'MEMBER'), \
                    pg_has_role('core_migrator', 'platform_saas_subscriptions_runtime', 'MEMBER')",
        )
        .fetch_one(&mut connection)
        .await
        .map_err(|source| {
            PlatformMigrationError::new(
                PlatformMigrationFailureKind::OwnerRole,
                "PLATFORM migration role memberships could not be verified",
                Some(Box::new(source)),
            )
        })?;
        if !migrator_can_assume_product_owner
            || !migrator_can_assume_onboarding_owner
            || !migrator_can_assume_commercial_owner
            || !migrator_can_assume_subscriptions_owner
            || migrator_can_assume_product_runtime
            || migrator_can_assume_onboarding_runtime
            || migrator_can_assume_commercial_runtime
            || migrator_can_assume_subscriptions_runtime
        {
            return Err(PlatformMigrationError::new(
                PlatformMigrationFailureKind::OwnerRole,
                "PLATFORM migrator must assume only PLATFORM schema-owner roles",
                None,
            ));
        }

        sqlx::query("SELECT pg_advisory_lock($1, $2)")
            .bind(PLATFORM_MIGRATION_LOCK_NAMESPACE)
            .bind(PLATFORM_MIGRATION_LOCK_RESOURCE)
            .execute(&mut connection)
            .await
            .map_err(|source| {
                PlatformMigrationError::new(
                    PlatformMigrationFailureKind::Migration,
                    "PLATFORM migration lock could not be acquired",
                    Some(Box::new(source)),
                )
            })?;

        let batches = [
            (
                "SET ROLE platform_product_catalog_schema_owner",
                "product_catalog",
                "platform_product_catalog._sqlx_migrations",
            ),
            (
                "SET ROLE platform_tenant_onboarding_schema_owner",
                "tenant_onboarding",
                "platform_tenant_onboarding._sqlx_migrations",
            ),
            (
                "SET ROLE platform_commercial_policies_schema_owner",
                "commercial_policies",
                "platform_commercial_policies._sqlx_migrations",
            ),
            (
                "SET ROLE platform_saas_subscriptions_schema_owner",
                "saas_subscriptions",
                "platform_saas_subscriptions._sqlx_migrations",
            ),
        ];
        let migration_result = async {
            for (set_role, directory, migrations_table) in batches {
                apply_platform_migration_batch(
                    &mut connection,
                    set_role,
                    migrations_path.join(directory).as_path(),
                    migrations_table,
                )
                .await?;
            }
            Ok(())
        }
        .await;
        let lock_released: bool = sqlx::query_scalar("SELECT pg_advisory_unlock($1, $2)")
            .bind(PLATFORM_MIGRATION_LOCK_NAMESPACE)
            .bind(PLATFORM_MIGRATION_LOCK_RESOURCE)
            .fetch_one(&mut connection)
            .await
            .map_err(|source| {
                PlatformMigrationError::new(
                    PlatformMigrationFailureKind::Connection,
                    "PLATFORM migration lock could not be released",
                    Some(Box::new(source)),
                )
            })?;
        if !lock_released {
            return Err(PlatformMigrationError::new(
                PlatformMigrationFailureKind::Connection,
                "PLATFORM migration lock ownership was lost",
                None,
            ));
        }
        migration_result?;

        connection.close().await.map_err(|source| {
            PlatformMigrationError::new(
                PlatformMigrationFailureKind::Connection,
                "PLATFORM migration database connection did not close cleanly",
                Some(Box::new(source)),
            )
        })
    }
    .instrument(span.clone())
    .await;

    span.in_scope(|| {
        let duration_ms = started_at.elapsed().as_millis() as u64;
        match &result {
            Ok(()) => tracing::info!(
                event = "database.migrations.completed",
                result = "success",
                duration_ms
            ),
            Err(error) => tracing::error!(
                event = "database.migrations.failed",
                result = "failure",
                failure_class = error.failure_kind().as_str(),
                failure_reason = error.message,
                error_code = "PLATFORM_MIGRATION_FAILED",
                sqlstate = error.sqlstate().as_deref().unwrap_or(""),
                duration_ms
            ),
        }
    });

    result
}

async fn apply_platform_migration_batch(
    connection: &mut PgConnection,
    role_statement: &'static str,
    migrations_path: &Path,
    migration_table: &'static str,
) -> Result<(), PlatformMigrationError> {
    sqlx::query(role_statement)
        .execute(&mut *connection)
        .await
        .map_err(|source| {
            PlatformMigrationError::new(
                PlatformMigrationFailureKind::OwnerRole,
                "PLATFORM migration identity cannot assume the schema owner role",
                Some(Box::new(source)),
            )
        })?;

    let migration_result = async {
        let mut migrator = sqlx::migrate::Migrator::new(migrations_path)
            .await
            .map_err(|source| {
                PlatformMigrationError::new(
                    PlatformMigrationFailureKind::Migration,
                    "PLATFORM migration files could not be loaded",
                    Some(Box::new(source)),
                )
            })?;
        migrator.dangerous_set_table_name(migration_table);
        migrator.run(&mut *connection).await.map_err(|source| {
            PlatformMigrationError::new(
                PlatformMigrationFailureKind::Migration,
                "PLATFORM database migration failed",
                Some(Box::new(source)),
            )
        })
    }
    .await;

    sqlx::query("RESET ROLE")
        .execute(&mut *connection)
        .await
        .map_err(|source| {
            PlatformMigrationError::new(
                PlatformMigrationFailureKind::OwnerRole,
                "PLATFORM migration owner role could not be reset",
                Some(Box::new(source)),
            )
        })?;
    migration_result
}

#[cfg(test)]
mod tests {
    use super::{PlatformMigrationFailureKind, run_platform_migrations};

    #[tokio::test]
    async fn invalid_database_url_error_does_not_echo_credentials() {
        let database_url = "postgres://migration_user:private-value@";
        let error = run_platform_migrations(database_url)
            .await
            .expect_err("an invalid database URL must be rejected");

        assert!(matches!(
            error.failure_kind(),
            PlatformMigrationFailureKind::Configuration
        ));
        assert!(!error.to_string().contains("private-value"));
        assert!(!format!("{error:?}").contains("private-value"));
    }
}
