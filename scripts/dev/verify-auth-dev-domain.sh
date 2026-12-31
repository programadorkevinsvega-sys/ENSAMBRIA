#!/usr/bin/env bash
set -Eeuo pipefail

readonly domain=auth-dev.vegtrixgroup.com
readonly dummy_token=0000000000000000000000000000000000000000000000000000000000000000
readonly origin=${ENSAMBRIA_AUTH_VERIFY_ORIGIN:-127.0.0.1}

fail() {
    printf 'ENSAMBRIA auth domain verification failed: %s\n' "$1" >&2
    exit 1
}

[[ $EUID -eq 0 ]] || fail "run this verification on vm-ovh with sudo"
for command_name in curl nginx systemctl; do
    command -v "$command_name" >/dev/null 2>&1 || fail "required command is not installed: $command_name"
done
systemctl is-active --quiet nginx || fail "Nginx is not active"
nginx -t >/dev/null || fail "Nginx configuration is invalid"
curl --fail --silent --show-error --max-time 5 http://127.0.0.1:22100/health/ready     | grep -Fqx '{"status":"ok"}' || fail "BUSINESS readiness is not healthy"

script_code="$(curl --resolve "$domain:443:$origin" --silent --show-error --output - --max-time 10 "https://$domain/auth-links.js")" \
    || fail "could not load the first-party token cleanup script"
grep -Fq 'history.replaceState' <<<"$script_code" || fail "browser token cleanup script is missing"

for path in "/verify-email?token=$dummy_token" "/reset-password?token=$dummy_token"; do
    code="$(curl --resolve "$domain:443:$origin" --silent --show-error --output /dev/null \
        --write-out '%{http_code}' --max-time 10 "https://$domain$path")"         || fail "HTTPS request failed for $path"
    [[ "$code" == 200 ]] || fail "$path returned HTTP $code instead of 200"
done

headers_file="$(mktemp)"
trap 'rm -f "$headers_file"' EXIT
curl --resolve "$domain:443:$origin" --silent --show-error --dump-header "$headers_file" \
    --output /dev/null --max-time 10 "https://$domain/verify-email?token=$dummy_token" \
    || fail "could not inspect auth page response headers"
grep -Eiq '^cache-control: no-store' "$headers_file" || fail "auth page is missing Cache-Control: no-store"
grep -Eiq '^referrer-policy: no-referrer' "$headers_file" || fail "auth page is missing Referrer-Policy: no-referrer"
grep -Eiq '^content-security-policy:' "$headers_file" || fail "auth page is missing Content-Security-Policy"

other_route="$(curl --resolve "$domain:443:$origin" --silent --show-error --output /dev/null \
    --write-out '%{http_code}' --max-time 10 "https://$domain/v1/auth/login")"     || fail "could not verify auth host allowlist"
[[ "$other_route" == 404 ]] || fail "auth host must return 404 for non-link routes, got HTTP $other_route"

printf 'ENSAMBRIA_AUTH_DEV_DOMAIN_VERIFICATION=passed\n'
printf 'domain=https://%s\n' "$domain"
printf 'verify_email_page=200\n'
printf 'reset_password_page=200\n'\nprintf 'auth_links_script=200\\n'
printf 'cache_referrer_csp_headers=present\n'
printf 'non_allowlisted_routes=404\n'
printf 'origin_tested=%s\n' "$origin"
