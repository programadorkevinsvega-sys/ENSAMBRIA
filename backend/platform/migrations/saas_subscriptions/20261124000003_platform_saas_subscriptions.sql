CREATE TABLE platform_saas_subscriptions.saas_subscriptions (
    id uuid PRIMARY KEY,
    tenant_id uuid NOT NULL,
    product_id uuid NOT NULL,
    offer_id uuid NOT NULL,
    offer_version integer NOT NULL,
    entitlements_snapshot jsonb NOT NULL DEFAULT '{}'::jsonb CHECK (jsonb_typeof(entitlements_snapshot) = 'object'),
    status text NOT NULL CHECK (status IN ('active', 'suspended', 'cancelled', 'expired')),
    starts_at timestamptz NOT NULL,
    ends_at timestamptz,
    suspended_at timestamptz,
    cancelled_at timestamptz,
    version bigint NOT NULL DEFAULT 1 CHECK (version > 0),
    created_by uuid NOT NULL,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    updated_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    UNIQUE (id, tenant_id),
    CHECK (ends_at IS NULL OR ends_at > starts_at),
    CHECK ((status = 'suspended') = (suspended_at IS NOT NULL)),
    CHECK ((status = 'cancelled') = (cancelled_at IS NOT NULL))
);
CREATE UNIQUE INDEX saas_subscriptions_one_live_contract
    ON platform_saas_subscriptions.saas_subscriptions (tenant_id, product_id)
    WHERE status IN ('active', 'suspended');
CREATE INDEX saas_subscriptions_expiry_idx
    ON platform_saas_subscriptions.saas_subscriptions (ends_at, id)
    WHERE status = 'active' AND ends_at IS NOT NULL;

CREATE TABLE platform_saas_subscriptions.saas_subscription_audit (
    audit_id uuid PRIMARY KEY,
    subscription_id uuid NOT NULL,
    tenant_id uuid NOT NULL,
    actor_id uuid NOT NULL,
    action text NOT NULL CHECK (action IN ('created', 'suspended', 'reactivated', 'renewed', 'cancelled', 'expired')),
    previous_status text,
    new_status text NOT NULL,
    previous_version bigint,
    new_version bigint NOT NULL,
    reason_code text,
    occurred_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    FOREIGN KEY (subscription_id, tenant_id) REFERENCES platform_saas_subscriptions.saas_subscriptions(id, tenant_id)
);
CREATE TABLE platform_saas_subscriptions.saas_subscription_commands (
    tenant_id uuid NOT NULL,
    idempotency_key text NOT NULL CHECK (length(idempotency_key) BETWEEN 16 AND 128),
    request_hash bytea NOT NULL CHECK (octet_length(request_hash) = 32),
    subscription_id uuid,
    response jsonb,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, idempotency_key),
    FOREIGN KEY (subscription_id, tenant_id) REFERENCES platform_saas_subscriptions.saas_subscriptions(id, tenant_id)
);

CREATE FUNCTION platform_saas_subscriptions.validate_subscription_transition()
RETURNS trigger LANGUAGE plpgsql SET search_path = pg_catalog, platform_saas_subscriptions AS $$
BEGIN
    IF NEW.tenant_id IS DISTINCT FROM OLD.tenant_id OR NEW.product_id IS DISTINCT FROM OLD.product_id
       OR NEW.offer_id IS DISTINCT FROM OLD.offer_id OR NEW.offer_version IS DISTINCT FROM OLD.offer_version
       OR NEW.created_by IS DISTINCT FROM OLD.created_by OR NEW.starts_at IS DISTINCT FROM OLD.starts_at THEN
        RAISE EXCEPTION 'subscription contract identity is immutable' USING ERRCODE = '55000';
    END IF;
    IF NEW.version <> OLD.version + 1 THEN
        RAISE EXCEPTION 'subscription version must increase exactly once' USING ERRCODE = '40001';
    END IF;
    IF NOT (
        (OLD.status = 'active' AND NEW.status IN ('active','suspended','cancelled','expired'))
        OR (OLD.status = 'suspended' AND NEW.status IN ('active','cancelled','expired'))
    ) THEN
        RAISE EXCEPTION 'invalid subscription lifecycle transition' USING ERRCODE = '23514';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER saas_subscription_transition_guard
BEFORE UPDATE ON platform_saas_subscriptions.saas_subscriptions
FOR EACH ROW EXECUTE FUNCTION platform_saas_subscriptions.validate_subscription_transition();

CREATE TABLE platform_saas_subscriptions.saas_subscription_outbox (
    event_id uuid PRIMARY KEY,
    tenant_id uuid NOT NULL,
    subscription_id uuid NOT NULL,
    aggregate_version bigint NOT NULL CHECK (aggregate_version > 0),
    event_type text NOT NULL CHECK (event_type IN ('platform.saas-subscription.created.v1', 'platform.saas-subscription.changed.v1')),
    schema_version integer NOT NULL DEFAULT 1 CHECK (schema_version = 1),
    payload jsonb NOT NULL CHECK (jsonb_typeof(payload) = 'object'),
    occurred_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    published_at timestamptz,
    attempts integer NOT NULL DEFAULT 0 CHECK (attempts >= 0),
    last_error_code text,
    UNIQUE (subscription_id, aggregate_version),
    FOREIGN KEY (subscription_id, tenant_id) REFERENCES platform_saas_subscriptions.saas_subscriptions(id, tenant_id)
);
CREATE INDEX saas_subscription_outbox_pending_idx
    ON platform_saas_subscriptions.saas_subscription_outbox (occurred_at, event_id) WHERE published_at IS NULL;

-- Trigger functions are internal implementation details. PostgreSQL grants EXECUTE
-- to PUBLIC by default; revoke it explicitly so the other PLATFORM runtime cannot
-- invoke product-catalog internals through PUBLIC privileges.
REVOKE ALL ON ALL FUNCTIONS IN SCHEMA platform_saas_subscriptions
    FROM PUBLIC, platform_saas_subscriptions_runtime;

DO $$
DECLARE table_name text;
BEGIN
    FOREACH table_name IN ARRAY ARRAY[
        'saas_subscriptions', 'saas_subscription_audit',
        'saas_subscription_commands', 'saas_subscription_outbox'
    ] LOOP
        EXECUTE format('ALTER TABLE platform_saas_subscriptions.%I ENABLE ROW LEVEL SECURITY', table_name);
        EXECUTE format('ALTER TABLE platform_saas_subscriptions.%I FORCE ROW LEVEL SECURITY', table_name);
        EXECUTE format(
            'CREATE POLICY tenant_scope ON platform_saas_subscriptions.%I USING (tenant_id = NULLIF(current_setting(''app.tenant_id'', true), '''')::uuid) WITH CHECK (tenant_id = NULLIF(current_setting(''app.tenant_id'', true), '''')::uuid)',
            table_name
        );
    END LOOP;
END $$;

REVOKE ALL ON ALL TABLES IN SCHEMA platform_saas_subscriptions FROM PUBLIC;
GRANT USAGE ON SCHEMA platform_saas_subscriptions TO platform_saas_subscriptions_runtime;
GRANT SELECT, INSERT, UPDATE ON platform_saas_subscriptions.saas_subscriptions,
    platform_saas_subscriptions.saas_subscription_audit,
    platform_saas_subscriptions.saas_subscription_commands,
    platform_saas_subscriptions.saas_subscription_outbox TO platform_saas_subscriptions_runtime;
COMMENT ON TABLE platform_saas_subscriptions.saas_subscriptions IS
    'Explicit tenant/product contracts; onboarding does not create subscriptions.';
COMMENT ON TABLE platform_saas_subscriptions.saas_subscription_outbox IS
    'Existing transactional subscription events; payment and billing effects remain out of scope.';
