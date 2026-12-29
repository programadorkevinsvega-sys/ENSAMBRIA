SET LOCAL ROLE core_identity_auth_schema_owner;

-- Persist the first attempt and selected provider for each Outbox row.
-- Generic SMTP cannot deduplicate at the relay; ambiguous outcomes become terminal/unknown.
ALTER TABLE core_identity_auth.email_outbox
    ADD COLUMN first_attempt_at timestamptz,
    ADD COLUMN delivery_outcome text NOT NULL DEFAULT 'known',
    ADD COLUMN delivery_provider text;

-- Before this selector existed, the only CORE email transport was SMTP.
-- Pin any existing in-flight/pending message to SMTP so a later provider switch
-- cannot re-submit an old message through Resend and bypass its delivery history.
UPDATE core_identity_auth.email_outbox
SET delivery_provider = 'smtp'
WHERE status IN ('pending', 'processing')
  AND delivery_provider IS NULL;

ALTER TABLE core_identity_auth.email_outbox
    ADD CONSTRAINT email_outbox_delivery_outcome_check
    CHECK (delivery_outcome IN ('known', 'unknown')),
    ADD CONSTRAINT email_outbox_delivery_provider_check
    CHECK (delivery_provider IS NULL OR delivery_provider IN ('smtp', 'resend'));

COMMENT ON COLUMN core_identity_auth.email_outbox.first_attempt_at IS
    'Timestamp of the first worker claim; bounds provider-enforced idempotent retries.';
COMMENT ON COLUMN core_identity_auth.email_outbox.delivery_outcome IS
    'known means the provider outcome is confirmed; unknown means automatic retry was suppressed because delivery may already have occurred.';
COMMENT ON COLUMN core_identity_auth.email_outbox.delivery_provider IS
    'Provider pinned on the first delivery attempt; pending work cannot be switched to a different transport.';

SET LOCAL ROLE core_tenancy_schema_owner;
