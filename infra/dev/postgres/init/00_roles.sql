-- Roles de desarrollo para ENSAMBRIA — catálogo completo y cerrado.
-- Se ejecuta automáticamente al crear el contenedor por primera vez.
-- Solo para desarrollo local.
--
-- Los roles de ENSAMBRIA se declaran explícitamente por backend/módulo, conforme a:
--   backend/core/deployment/provision-module-ownership.sql
--   backend/business/deployment/provision-business-roles.sql
--   backend/core/deployment/verify-module-ownership.sql
--   scripts/ci/check-core-module-isolation.sh
--
-- Owners de schema (NOLOGIN — igual que en staging; el migrador accede a ellos
-- vía membresía SET ROLE, no con LOGIN directo):
--   core_identity_auth_schema_owner
--   core_tenancy_schema_owner
--   business_establishment_catalog_schema_owner
--   platform_product_catalog_schema_owner
--   platform_tenant_onboarding_schema_owner
--   platform_commercial_policies_schema_owner
--   platform_saas_subscriptions_schema_owner
--
-- Roles de login/worker:
--   core_migrator
--   core_identity_auth_runtime
--   core_tenancy_runtime
--   core_email_worker
--   core_outbox_relay
--   business_establishment_catalog_runtime
--   platform_product_catalog_runtime
--   platform_tenant_onboarding_runtime
--   platform_commercial_policies_runtime
--   platform_saas_subscriptions_runtime
--
-- IMPORTANTE — atributos del migrador:
--   El código de core_migrations.rs verifica que core_migrator NO tenga
--   CREATE en la base (has_database_privilege(..., 'CREATE') = false) ni sea
--   superusuario. GRANT ALL PRIVILEGES incluye CREATE y lo rompe.
--   En desarrollo se otorga CONNECT + TEMP + los privilegios mínimos funcionales
--   para que las migraciones puedan ejecutarse.
--
-- En staging/producción: contraseñas y grants mínimos desde los provisionadores
-- de backend/*/deployment/ y credenciales en Parameter Store.

-- ---------------------------------------------------------------------------
-- Extensiones
-- ---------------------------------------------------------------------------

CREATE EXTENSION IF NOT EXISTS pgcrypto;

-- ---------------------------------------------------------------------------
-- Schema owners: NOLOGIN (igual que staging)
-- ---------------------------------------------------------------------------

DO $$
DECLARE
  owners text[] := ARRAY[
    'core_identity_auth_schema_owner',
    'core_tenancy_schema_owner',
    'business_establishment_catalog_schema_owner',
    'platform_product_catalog_schema_owner',
    'platform_tenant_onboarding_schema_owner',
    'platform_commercial_policies_schema_owner',
    'platform_saas_subscriptions_schema_owner'
  ];
  r text;
BEGIN
  FOREACH r IN ARRAY owners LOOP
    IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = r) THEN
      EXECUTE format(
        'CREATE ROLE %I NOLOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE NOINHERIT NOBYPASSRLS',
        r
      );
    END IF;
  END LOOP;
END;
$$;

-- ---------------------------------------------------------------------------
-- core_migrator: LOGIN, NOINHERIT, sin SUPERUSER ni CREATEDB ni CREATE en base.
-- El migrador actúa vía SET ROLE a los owners (membresías al final del script).
-- ---------------------------------------------------------------------------

DO $$
BEGIN
  IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'core_migrator') THEN
    CREATE ROLE core_migrator LOGIN PASSWORD 'ensambria_dev'
      NOSUPERUSER NOCREATEDB NOCREATEROLE NOINHERIT NOBYPASSRLS;
  END IF;
END;
$$;
-- El migrador conserva TEMP por requerimiento de la herramienta; los roles
-- runtime no heredan TEMP de PUBLIC.
REVOKE TEMP ON DATABASE ensambria_dev FROM PUBLIC;
GRANT CONNECT ON DATABASE ensambria_dev TO core_migrator;
GRANT TEMP ON DATABASE ensambria_dev TO core_migrator;

-- ---------------------------------------------------------------------------
-- Runtime/worker roles: LOGIN, NOINHERIT
-- ---------------------------------------------------------------------------

DO $$
DECLARE
  runtimes text[] := ARRAY[
    'core_identity_auth_runtime',
    'core_tenancy_runtime',
    'core_email_worker',
    'core_outbox_relay',
    'business_establishment_catalog_runtime',
    'platform_product_catalog_runtime',
    'platform_tenant_onboarding_runtime',
    'platform_commercial_policies_runtime',
    'platform_saas_subscriptions_runtime'
  ];
  r text;
BEGIN
  FOREACH r IN ARRAY runtimes LOOP
    IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = r) THEN
      EXECUTE format(
        'CREATE ROLE %I LOGIN PASSWORD ''ensambria_dev'' NOSUPERUSER NOCREATEDB NOCREATEROLE NOINHERIT NOBYPASSRLS',
        r
      );
    END IF;
  END LOOP;
END;
$$;

-- Runtime roles: solo CONNECT inicial. Las migraciones de cada módulo otorgan
-- los privilegios exactos de schema/objeto que necesita su identidad runtime.
DO $$
DECLARE
  runtimes text[] := ARRAY[
    'core_identity_auth_runtime',
    'core_tenancy_runtime',
    'core_email_worker',
    'core_outbox_relay',
    'business_establishment_catalog_runtime',
    'platform_product_catalog_runtime',
    'platform_tenant_onboarding_runtime',
    'platform_commercial_policies_runtime',
    'platform_saas_subscriptions_runtime'
  ];
  r text;
BEGIN
  FOREACH r IN ARRAY runtimes LOOP
    EXECUTE format('GRANT CONNECT ON DATABASE ensambria_dev TO %I', r);
  END LOOP;
END;
$$;

-- ---------------------------------------------------------------------------
-- Membresías del migrador: en staging las otorga provision-module-ownership.sql.
-- Sin ellas core_migrations.rs falla al intentar SET ROLE <owner>.
-- ---------------------------------------------------------------------------
GRANT core_identity_auth_schema_owner         TO core_migrator;
GRANT core_tenancy_schema_owner               TO core_migrator;
GRANT business_establishment_catalog_schema_owner TO core_migrator;
GRANT platform_product_catalog_schema_owner   TO core_migrator;
GRANT platform_tenant_onboarding_schema_owner TO core_migrator;
GRANT platform_commercial_policies_schema_owner TO core_migrator;
GRANT platform_saas_subscriptions_schema_owner TO core_migrator;

-- ---------------------------------------------------------------------------
-- Schemas de módulo: se crean como el administrador del contenedor y se
-- asignan a sus owners NOLOGIN. El bootstrap de las migraciones verifica que
-- existan antes de aplicar cualquier migración.
-- ---------------------------------------------------------------------------
CREATE SCHEMA IF NOT EXISTS core_identity_auth
    AUTHORIZATION core_identity_auth_schema_owner;
REVOKE ALL ON SCHEMA core_identity_auth FROM PUBLIC;

CREATE SCHEMA IF NOT EXISTS core_tenancy
    AUTHORIZATION core_tenancy_schema_owner;
REVOKE ALL ON SCHEMA core_tenancy FROM PUBLIC;

CREATE SCHEMA IF NOT EXISTS business_establishment_catalog
    AUTHORIZATION business_establishment_catalog_schema_owner;
REVOKE ALL ON SCHEMA business_establishment_catalog FROM PUBLIC;

CREATE SCHEMA IF NOT EXISTS platform_product_catalog
    AUTHORIZATION platform_product_catalog_schema_owner;
REVOKE ALL ON SCHEMA platform_product_catalog FROM PUBLIC;

CREATE SCHEMA IF NOT EXISTS platform_tenant_onboarding
    AUTHORIZATION platform_tenant_onboarding_schema_owner;
REVOKE ALL ON SCHEMA platform_tenant_onboarding FROM PUBLIC;

CREATE SCHEMA IF NOT EXISTS platform_commercial_policies AUTHORIZATION platform_commercial_policies_schema_owner;
REVOKE ALL ON SCHEMA platform_commercial_policies FROM PUBLIC;
CREATE SCHEMA IF NOT EXISTS platform_saas_subscriptions AUTHORIZATION platform_saas_subscriptions_schema_owner;
REVOKE ALL ON SCHEMA platform_saas_subscriptions FROM PUBLIC;
