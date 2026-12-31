#!/usr/bin/env bash
set -Eeuo pipefail

readonly service_root=/opt/apps/ensambria-dev
readonly current_link="$service_root/current"

fail() {
    printf 'development service verification failed: %s\n' "$1" >&2
    exit 1
}

verify_executable_as_core_dev() {
    local binary_path=$1
    sudo -n -u ensambria-core-dev /bin/sh -c 'test -x "$1"' sh "$binary_path"
}

[[ -L "$current_link" ]] || fail "current release symlink is missing: $current_link"
release_path="$(readlink -f "$current_link")"
[[ -d "$release_path" ]] || fail "current release target is missing"
printf 'release=%s\n' "$release_path"

for service in \
    ensambria-core-dev.service \
    ensambria-core-email-worker-dev.service \
    ensambria-business-dev.service \
    ensambria-platform-dev.service; do
    state="$(systemctl is-active "$service" 2>/dev/null || true)"
    [[ "$state" == active ]] || fail "$service state is $state"
    main_pid="$(systemctl show --property=MainPID --value "$service")"
    [[ "$main_pid" =~ ^[0-9]+$ ]] && (( main_pid > 1 )) || fail "$service has no live MainPID"
    printf 'systemd.%s=active pid=%s\n' "$service" "$main_pid"
done

sudo -n -u ensambria-core-dev \
    "$current_link/core" --healthcheck 127.0.0.1:22080
verify_executable_as_core_dev "$current_link/core-identity-auth-dev-e2e" \
    || fail "CORE development identity E2E runner is missing or not executable"
verify_executable_as_core_dev "$current_link/core-tenant-onboarding-e2e" \
    || fail "CORE development tenant-owner E2E runner is missing or not executable"
printf 'core.grpc_health=serving\n'
printf 'core.identity_auth_e2e_runner=available\n'

business_liveness="$(curl --fail --silent --show-error --max-time 5 \
    http://127.0.0.1:22100/health)"
[[ "$business_liveness" == ok ]] || fail "BUSINESS liveness response is invalid"
business_readiness="$(curl --fail --silent --show-error --max-time 8 \
    http://127.0.0.1:22100/health/ready)"
[[ "$business_readiness" == '{"status":"ok"}' ]] || fail "BUSINESS database-backed readiness is not ready"
printf 'business.http_liveness=ok\n'
printf 'business.database_readiness=ok (SELECT 1)\n'

platform_liveness="$(curl --fail --silent --show-error --max-time 5 \
    http://127.0.0.1:22190/health/live)"
[[ "$platform_liveness" == '{"status":"ok"}' ]] || fail "PLATFORM liveness response is invalid"
platform_readiness="$(curl --fail --silent --show-error --max-time 8 \
    http://127.0.0.1:22190/health/ready)"
[[ "$platform_readiness" == '{"status":"ok"}' ]] || fail "PLATFORM database-backed readiness is not ready"
printf 'platform.http_liveness=ok\n'
printf 'platform.database_readiness=ok (3 module pools; SELECT 1)\n'

email_provider="$(sudo -n sed -n 's/^EMAIL_PROVIDER=//p' /etc/apps/ensambria/dev/core-email-worker.env)"
[[ "$email_provider" == smtp || "$email_provider" == resend ]] \
    || fail "EMAIL_PROVIDER must be exactly smtp or resend"
printf 'email.provider=%s (worker active; real-provider delivery is verified by the controlled-mailbox E2E)\n' "$email_provider"

for port in 22080 22081 22100 22090 22190; do
    timeout 3 bash -c ":</dev/tcp/127.0.0.1/$port" \
        || fail "expected loopback listener is unavailable: $port"
    printf 'listener.127.0.0.1:%s=accepting\n' "$port"
done

printf 'ENSAMBRIA_DEVELOPMENT_VERIFICATION=healthy\n'
