#!/usr/bin/env bash
set -Eeuo pipefail
umask 077

fail() {
    printf 'DEV identity/tenant E2E failed: %s\n' "$1" >&2
    exit 1
}

[[ $EUID -eq 0 ]] || fail "run this script through sudo on vm-ovh"
[[ "${ENSAMBRIA_ENV:-}" == development ]] || fail "ENSAMBRIA_ENV must be development"
[[ "${ENSAMBRIA_DEV_E2E_CONFIRM:-}" == RUN-DEV-IDENTITY-AUTH-E2E ]] \
    || fail "set ENSAMBRIA_DEV_E2E_CONFIRM=RUN-DEV-IDENTITY-AUTH-E2E to confirm the DEV writes"
[[ -r /dev/tty && -w /dev/tty ]] || fail "run this script over an interactive SSH session with a TTY"

readonly SERVICE_ROOT=/opt/apps/ensambria-dev
readonly RELEASE="$(readlink -f "$SERVICE_ROOT/current")"
readonly ENV_FILE=/etc/apps/ensambria/dev/core.env
readonly EMAIL_WORKER_ENV_FILE=/etc/apps/ensambria/dev/core-email-worker.env
readonly PRODUCT_ID=01a28854-224f-73e6-9638-9c3ccd7a3ec8

[[ -d "$RELEASE" ]] || fail "current development release is missing"
[[ -r "$ENV_FILE" ]] || fail "CORE development EnvironmentFile is missing"
[[ -r "$EMAIL_WORKER_ENV_FILE" ]] || fail "CORE email worker EnvironmentFile is missing"

provider_count="$(grep -c '^EMAIL_PROVIDER=' "$EMAIL_WORKER_ENV_FILE" || true)"
[[ "$provider_count" == 1 ]] || fail "CORE email worker must have exactly one EMAIL_PROVIDER setting"
email_provider="$(sed -n 's/^EMAIL_PROVIDER=//p' "$EMAIL_WORKER_ENV_FILE")"
[[ "$email_provider" == smtp || "$email_provider" == resend ]] \
    || fail "EMAIL_PROVIDER must be exactly smtp or resend"

for binary in core-identity-auth-dev-e2e core-tenant-onboarding-e2e; do
    [[ -x "$RELEASE/$binary" ]] || fail "required DEV E2E binary is missing: $binary"
done
systemctl is-active --quiet ensambria-core-dev.service || fail "CORE development service is not active"
systemctl is-active --quiet ensambria-core-email-worker-dev.service || fail "CORE email worker is not active"

common_args=(
    --quiet
    --wait
    --collect
    --uid=ensambria-core-dev
    --property=Group=ensambria-core-dev
    --property=SupplementaryGroups=ensambria-dev-artifacts
    --property=WorkingDirectory=/opt/apps/ensambria-dev
    "--property=EnvironmentFile=$ENV_FILE"
    --setenv=ENSAMBRIA_ENV=development
    --property=NoNewPrivileges=yes
    --property=PrivateTmp=yes
    --property=ProtectSystem=strict
    --property=ProtectHome=yes
)

printf 'DEV_IDENTITY_AUTH_E2E=starting\n'
printf 'email_provider=%s\n' "$email_provider"
printf 'The identity runner will ask for a controlled mailbox and the tokens received from the provider.\n'
systemd-run "${common_args[@]}" --pty "$RELEASE/core-identity-auth-dev-e2e"

printf '\n'
read -r -p "Paste the identity_id printed by the successful identity E2E: " creator_identity_id </dev/tty
[[ "$creator_identity_id" =~ ^[0-9a-fA-F-]{36}$ ]] \
    || fail "identity E2E did not provide a valid creator identity UUID"

printf 'DEV_RF101_TENANT_OWNER_E2E=starting\n'
tenant_output="$(
    systemd-run "${common_args[@]}" --pipe \
        --setenv=ENSAMBRIA_DEV_RF101_CONFIRM=RUN-DEV-RF101-E2E \
        "--setenv=ENSAMBRIA_E2E_CREATOR_IDENTITY_ID=$creator_identity_id" \
        "--setenv=ENSAMBRIA_E2E_PRODUCT_ID=$PRODUCT_ID" \
        "$RELEASE/core-tenant-onboarding-e2e"
)"
printf '%s\n' "$tenant_output"
grep -Fqx 'RF101_OWNER_BOOTSTRAP=passed' <<<"$tenant_output" \
    || fail "RF-101 owner bootstrap assertions did not pass"

tenant_id="$(sed -n 's/^TENANT_ID=//p' <<<"$tenant_output")"
event_id="$(sed -n 's/^EVENT_ID=//p' <<<"$tenant_output")"
[[ "$tenant_id" =~ ^[0-9a-fA-F-]{36}$ && "$event_id" =~ ^[0-9a-fA-F-]{36}$ ]] \
    || fail "tenant E2E did not return valid evidence IDs"

printf 'DEV_IDENTITY_AND_RF101_E2E=passed\n'
printf 'creator_identity_id=%s\n' "$creator_identity_id"
printf 'tenant_id=%s\n' "$tenant_id"
printf 'outbox_event_id=%s\n' "$event_id"
printf 'product_id=%s\n' "$PRODUCT_ID"
printf 'email_provider=%s\n' "$email_provider"
printf 'evidence_limit=DEV-only; test identity, tenant and Outbox row are retained\n'
