-- Roles de desarrollo para ENSAMBRIA
-- Se ejecuta automáticamente al crear el contenedor por primera vez.
-- Solo para desarrollo local.
-- En staging los roles se crean con backend/core/deployment/provision-module-ownership.sql
-- y backend/business/deployment/provision-business-roles.sql.
--
-- En desarrollo todos los roles usan la contraseña 'ensambria_dev'
-- y tienen privilegios completos para facilitar migraciones y pruebas.
-- En staging y producción los grants son de mínimo privilegio por módulo.

-- ---------------------------------------------------------------------------
-- Extensiones
-- ---------------------------------------------------------------------------

CREATE EXTENSION IF NOT EXISTS pgcrypto;

-- ---------------------------------------------------------------------------
-- Schema owners (no-login; en dev se crean como LOGIN para simplificar)
-- ---------------------------------------------------------------------------

DO $$
DECLARE
  owners text[] := ARRAY[
    'core_identity_auth_schema_owner',
    'core_tenancy_schema_owner',
    'business_establishment_catalog_schema_owner',
    'platform_product_catalog_schema_owner',
    'platform_tenant_onboarding_schema_owner'
  ];
  r text;
BEGIN
  FOREACH r IN ARRAY owners LOOP
    IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = r) THEN
      EXECUTE format(
        'CREATE ROLE %I LOGIN PASSWORD ''ensambria_dev'' NOSUPERUSER NOCREATEDB NOCREATEROLE NOINHERIT NOBYPASSRLS',
        r
      );
    END IF;
  END LOOP;
END;
$$;

-- ---------------------------------------------------------------------------
-- Runtime roles
-- ---------------------------------------------------------------------------

DO $$
DECLARE
  runtimes text[] := ARRAY[
    'core_migrator',
    'core_identity_auth_runtime',
    'core_tenancy_runtime',
    'core_email_worker',
    'core_outbox_relay',
    'business_establishment_catalog_runtime',
    'platform_product_catalog_runtime',
    'platform_tenant_onboarding_runtime'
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

-- ---------------------------------------------------------------------------
-- En desarrollo todos los roles tienen privilegios completos sobre la base
-- y el schema public para facilitar migraciones y pruebas.
-- ---------------------------------------------------------------------------

DO $$
DECLARE
  all_roles text[] := ARRAY[
    'core_identity_auth_schema_owner',
    'core_tenancy_schema_owner',
    'business_establishment_catalog_schema_owner',
    'platform_product_catalog_schema_owner',
    'platform_tenant_onboarding_schema_owner',
    'core_migrator',
    'core_identity_auth_runtime',
    'core_tenancy_runtime',
    'core_email_worker',
    'core_outbox_relay',
    'business_establishment_catalog_runtime',
    'platform_product_catalog_runtime',
    'platform_tenant_onboarding_runtime'
  ];
  r text;
BEGIN
  FOREACH r IN ARRAY all_roles LOOP
    EXECUTE format('GRANT ALL PRIVILEGES ON DATABASE ensambria_dev TO %I', r);
    EXECUTE format('GRANT ALL ON SCHEMA public TO %I', r);
  END LOOP;
END;
$$;

ALTER DEFAULT PRIVILEGES IN SCHEMA public
  GRANT ALL ON TABLES TO PUBLIC;
ALTER DEFAULT PRIVILEGES IN SCHEMA public
  GRANT ALL ON SEQUENCES TO PUBLIC;
