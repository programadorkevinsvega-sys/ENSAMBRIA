-- Add relay lease/retry state to the transactional SaaS subscription Outbox.
ALTER TABLE platform_saas_subscriptions.saas_subscription_outbox
    ADD COLUMN status text NOT NULL DEFAULT 'pending'
        CHECK (status IN ('pending', 'retry_wait', 'leased', 'published', 'quarantined')),
    ADD COLUMN available_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    ADD COLUMN lease_owner text,
    ADD COLUMN lease_until timestamptz,
    ADD CONSTRAINT saas_subscription_outbox_lease_consistency
        CHECK (
            (status = 'leased') = (lease_owner IS NOT NULL AND lease_until IS NOT NULL)
            AND (status <> 'leased') = (lease_owner IS NULL AND lease_until IS NULL)
        );

UPDATE platform_saas_subscriptions.saas_subscription_outbox
   SET status = CASE WHEN published_at IS NULL THEN 'pending' ELSE 'published' END,
       available_at = occurred_at;

CREATE INDEX saas_subscription_outbox_relay_idx
    ON platform_saas_subscriptions.saas_subscription_outbox
       (status, available_at, occurred_at, event_id)
    WHERE status IN ('pending', 'retry_wait', 'leased');
