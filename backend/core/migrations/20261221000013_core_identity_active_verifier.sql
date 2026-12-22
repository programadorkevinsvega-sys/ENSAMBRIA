-- Narrow identity verifier consumed by tenant creation (RF-101, subphase 1.2).
-- Tenant creation runs under the tenancy runtime role and must confirm that the
-- creator identity exists, is active and has a verified email before it can be
-- granted the initial titular membership. Exposing the identity table across
-- module schemas is forbidden; this SECURITY DEFINER function is the only
-- contract surface, mirroring the pre-authentication lookup functions.
SET ROLE core_identity_auth_schema_owner;
DO $owner_check$
BEGIN
    IF current_user <> 'core_identity_auth_schema_owner'
       OR NOT has_schema_privilege(current_user, 'core_identity_auth', 'CREATE') THEN
        RAISE EXCEPTION 'CORE auth migration owner context is invalid: current_user=%', current_user;
    END IF;
END
$owner_check$;
CREATE OR REPLACE FUNCTION core_identity_auth.identity_is_active(p_identity_id uuid)
RETURNS boolean
LANGUAGE sql
STABLE
SECURITY DEFINER
SET search_path = pg_catalog, core
AS $$
    SELECT EXISTS (
        SELECT 1
          FROM core_identity_auth.identities AS i
         WHERE i.id = p_identity_id
           AND i.status = 'active'
           AND i.email_verified_at IS NOT NULL
    )
$$;
REVOKE ALL ON FUNCTION core_identity_auth.identity_is_active(uuid) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION core_identity_auth.identity_is_active(uuid) TO core_tenancy_runtime;
COMMENT ON FUNCTION core_identity_auth.identity_is_active(uuid) IS
    'Creator verification for tenant bootstrap; returns account state only and never identity rows.';
-- SQLx stores migration history in core_tenancy; finish as its schema owner.
SET ROLE core_tenancy_schema_owner;
