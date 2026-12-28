-- PLATFORM owns the versioned commercial offer and subscription contract.
-- No price, currency, tax, trial, billing interval or payment behavior is seeded.
CREATE TABLE platform_commercial_policies.commercial_offers (
    id uuid PRIMARY KEY,
    product_id uuid NOT NULL,
    offer_key text NOT NULL CHECK (offer_key ~ '^[a-z][a-z0-9-]{2,63}$'),
    display_name text NOT NULL CHECK (length(btrim(display_name)) BETWEEN 1 AND 160),
    status text NOT NULL DEFAULT 'draft' CHECK (status IN ('draft', 'published', 'retired')),
    created_by uuid NOT NULL,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    updated_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    UNIQUE (product_id, offer_key),
    UNIQUE (id, product_id)
);
CREATE TABLE platform_commercial_policies.commercial_offer_versions (
    offer_id uuid NOT NULL REFERENCES platform_commercial_policies.commercial_offers(id),
    version integer NOT NULL CHECK (version > 0),
    entitlements jsonb NOT NULL DEFAULT '{}'::jsonb CHECK (jsonb_typeof(entitlements) = 'object'),
    commercial_terms jsonb NOT NULL DEFAULT '{}'::jsonb CHECK (jsonb_typeof(commercial_terms) = 'object'),
    status text NOT NULL DEFAULT 'draft' CHECK (status IN ('draft', 'published', 'retired')),
    created_by uuid NOT NULL,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    published_at timestamptz,
    PRIMARY KEY (offer_id, version),
    CHECK ((status = 'published') = (published_at IS NOT NULL))
);
ALTER TABLE platform_commercial_policies.commercial_offers ADD COLUMN published_version integer,
    ADD CONSTRAINT commercial_offers_published_version_fk
    FOREIGN KEY (id, published_version)
    REFERENCES platform_commercial_policies.commercial_offer_versions(offer_id, version)
    DEFERRABLE INITIALLY DEFERRED;

CREATE FUNCTION platform_commercial_policies.prevent_published_offer_version_mutation()
RETURNS trigger LANGUAGE plpgsql SET search_path = pg_catalog, platform_commercial_policies AS $$
BEGIN
    IF OLD.published_at IS NOT NULL AND (
        NEW.offer_id IS DISTINCT FROM OLD.offer_id OR NEW.version IS DISTINCT FROM OLD.version
        OR NEW.entitlements IS DISTINCT FROM OLD.entitlements
        OR NEW.commercial_terms IS DISTINCT FROM OLD.commercial_terms
        OR NEW.published_at IS DISTINCT FROM OLD.published_at
    ) THEN
        RAISE EXCEPTION 'published commercial offer versions are immutable' USING ERRCODE = '55000';
    END IF;
    IF OLD.published_at IS NOT NULL AND NEW.status = 'retired'
       AND EXISTS (SELECT 1 FROM platform_commercial_policies.commercial_offers o
                   WHERE o.id = OLD.offer_id AND o.published_version = OLD.version) THEN
        RAISE EXCEPTION 'current published offer version cannot be retired' USING ERRCODE = '55000';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER commercial_offer_version_immutable
BEFORE UPDATE ON platform_commercial_policies.commercial_offer_versions
FOR EACH ROW EXECUTE FUNCTION platform_commercial_policies.prevent_published_offer_version_mutation();

CREATE FUNCTION platform_commercial_policies.validate_published_offer()
RETURNS trigger LANGUAGE plpgsql SET search_path = pg_catalog, platform_commercial_policies AS $$
BEGIN
    IF NEW.status = 'published' AND (
        NEW.published_version IS NULL OR NOT EXISTS (
            SELECT 1 FROM platform_commercial_policies.commercial_offer_versions v
            WHERE v.offer_id = NEW.id AND v.version = NEW.published_version
              AND v.status = 'published' AND v.published_at IS NOT NULL
        )
    ) THEN
        RAISE EXCEPTION 'published offer requires an immutable published version' USING ERRCODE = '23514';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER commercial_offer_publication_required
BEFORE INSERT OR UPDATE OF status, published_version ON platform_commercial_policies.commercial_offers
FOR EACH ROW EXECUTE FUNCTION platform_commercial_policies.validate_published_offer();


CREATE FUNCTION platform_commercial_policies.prevent_published_offer_deletion()
RETURNS trigger LANGUAGE plpgsql SET search_path = pg_catalog, platform_commercial_policies AS $$
BEGIN
    IF OLD.published_at IS NOT NULL THEN
        RAISE EXCEPTION 'published offer versions cannot be deleted' USING ERRCODE = '55000';
    END IF;
    RETURN OLD;
END $$;
CREATE TRIGGER commercial_offer_version_no_delete
BEFORE DELETE ON platform_commercial_policies.commercial_offer_versions
FOR EACH ROW EXECUTE FUNCTION platform_commercial_policies.prevent_published_offer_deletion();

CREATE FUNCTION platform_commercial_policies.protect_published_offer_identity()
RETURNS trigger LANGUAGE plpgsql SET search_path = pg_catalog, platform_commercial_policies AS $$
BEGIN
    IF OLD.status <> 'draft' AND (
        NEW.id IS DISTINCT FROM OLD.id OR NEW.product_id IS DISTINCT FROM OLD.product_id
        OR NEW.offer_key IS DISTINCT FROM OLD.offer_key OR NEW.display_name IS DISTINCT FROM OLD.display_name
        OR NEW.created_by IS DISTINCT FROM OLD.created_by
    ) THEN
        RAISE EXCEPTION 'published offer identity is immutable' USING ERRCODE = '55000';
    END IF;
    IF OLD.status = 'published' AND NEW.status NOT IN ('published','retired') THEN
        RAISE EXCEPTION 'published offers can only remain published or be retired' USING ERRCODE = '55000';
    END IF;
    IF OLD.status = 'retired' AND NEW.status <> 'retired' THEN
        RAISE EXCEPTION 'retired offers cannot be reactivated' USING ERRCODE = '55000';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER commercial_offer_identity_immutable
BEFORE UPDATE ON platform_commercial_policies.commercial_offers
FOR EACH ROW EXECUTE FUNCTION platform_commercial_policies.protect_published_offer_identity();

REVOKE ALL ON ALL FUNCTIONS IN SCHEMA platform_commercial_policies FROM PUBLIC, platform_commercial_policies_runtime;
ALTER TABLE platform_commercial_policies.commercial_offers ENABLE ROW LEVEL SECURITY;
CREATE POLICY commercial_offers_published_read
    ON platform_commercial_policies.commercial_offers FOR SELECT USING (status = 'published');
CREATE POLICY commercial_offers_runtime_manage
    ON platform_commercial_policies.commercial_offers FOR ALL TO platform_commercial_policies_runtime
    USING (true) WITH CHECK (true);
ALTER TABLE platform_commercial_policies.commercial_offer_versions ENABLE ROW LEVEL SECURITY;
CREATE POLICY commercial_offer_versions_published_read
    ON platform_commercial_policies.commercial_offer_versions FOR SELECT USING (status = 'published');
CREATE POLICY commercial_offer_versions_runtime_manage
    ON platform_commercial_policies.commercial_offer_versions FOR ALL TO platform_commercial_policies_runtime
    USING (true) WITH CHECK (true);
REVOKE ALL ON platform_commercial_policies.commercial_offers,
    platform_commercial_policies.commercial_offer_versions FROM PUBLIC;
GRANT USAGE ON SCHEMA platform_commercial_policies TO platform_commercial_policies_runtime;
GRANT SELECT, INSERT, UPDATE ON platform_commercial_policies.commercial_offers,
    platform_commercial_policies.commercial_offer_versions TO platform_commercial_policies_runtime;

COMMENT ON TABLE platform_commercial_policies.commercial_offers IS
    'PLATFORM-owned SaaS offers; publication does not assign a tenant.';
COMMENT ON TABLE platform_commercial_policies.commercial_offer_versions IS
    'Immutable published offer snapshots consumed through the commercial-policies contract.';
