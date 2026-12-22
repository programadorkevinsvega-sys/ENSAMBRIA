-- Declarative system-role template for tenant creation (RF-101, subphase 1.2).
-- Roles are tenant-scoped rows, so the titular/administrator baseline cannot be
-- pre-seeded per tenant by a migration; instead this migration installs the
-- versioned system-role vocabulary and its permission bindings. Tenant creation
-- instantiates exactly one tenant_roles row from this template and binds every
-- configured permission code, inside the same local transaction as the tenant.
SET LOCAL ROLE core_tenancy_schema_owner;
DO $owner_check$
BEGIN
    IF current_user <> 'core_tenancy_schema_owner'
       OR NOT has_schema_privilege(current_user, 'core_tenancy', 'CREATE') THEN
        RAISE EXCEPTION 'CORE tenancy migration owner context is invalid: current_user=%', current_user;
    END IF;
END
$owner_check$;
CREATE TABLE core_tenancy.system_roles (
    code text PRIMARY KEY
        CONSTRAINT system_roles_code_format CHECK (code ~ '^[a-z][a-z0-9_-]{1,63}$'),
    display_name text NOT NULL CHECK (length(btrim(display_name)) BETWEEN 1 AND 120),
    created_at timestamptz NOT NULL DEFAULT clock_timestamp()
);
CREATE TABLE core_tenancy.system_role_permissions (
    system_role_code text NOT NULL REFERENCES core_tenancy.system_roles(code) ON DELETE CASCADE,
    permission_code text NOT NULL REFERENCES core_tenancy.permissions(code),
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (system_role_code, permission_code)
);
INSERT INTO core_tenancy.system_roles (code, display_name) VALUES
    ('tenant_owner', 'Tenant owner');
INSERT INTO core_tenancy.system_role_permissions (system_role_code, permission_code) VALUES
    ('tenant_owner', 'tenant.read'),
    ('tenant_owner', 'tenant.manage'),
    ('tenant_owner', 'membership.read'),
    ('tenant_owner', 'membership.manage'),
    ('tenant_owner', 'organization.manage'),
    ('tenant_owner', 'branch.manage'),
    ('tenant_owner', 'product.association.read');
GRANT SELECT ON
    core_tenancy.system_roles,
    core_tenancy.system_role_permissions
TO core_tenancy_runtime;
COMMENT ON TABLE core_tenancy.system_roles IS
    'Global system-role vocabulary; tenant creation instantiates tenant_roles rows from this template.';
COMMENT ON TABLE core_tenancy.system_role_permissions IS
    'Versioned permission bindings granted to a system role when it is instantiated for a tenant.';
-- SQLx stores migration history in core_tenancy; finish as its schema owner.
SET LOCAL ROLE core_tenancy_schema_owner;
