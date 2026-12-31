#!/usr/bin/env bash
set -Eeuo pipefail

readonly domain=auth-dev.vegtrixgroup.com
readonly origin=http://127.0.0.1:8088
readonly public_origin="https://$domain"
readonly dummy_token=0000000000000000000000000000000000000000000000000000000000000000

fail() {
    printf 'ENSAMBRIA auth domain verification failed: %s\n' "$1" >&2
    exit 1
}

[[ $EUID -eq 0 ]] || fail "run this verification on vm-ovh with sudo"
for command_name in curl nginx systemctl; do
    command -v "$command_name" >/dev/null 2>&1 || fail "required command is not installed: $command_name"
done

systemctl is-active --quiet nginx || fail "Nginx is not active"
systemctl is-active --quiet cloudflared || fail "cloudflared is not active"
nginx -t >/dev/null || fail "Nginx configuration is invalid"

curl --fail --silent --show-error --max-time 5 http://127.0.0.1:22100/health/ready \
    | grep -Fqx '{"status":"ok"}' || fail "BUSINESS readiness is not healthy"

local_status() {
    curl --silent --show-error --output /dev/null --write-out '%{http_code}' \
        --connect-timeout 3 --max-time 10 \
        -H "Host: $domain" "$origin$1"
}

public_status() {
    curl --silent --show-error --output /dev/null --write-out '%{http_code}' \
        --connect-timeout 5 --max-time 15 "$public_origin$1"
}

assert_status() {
    local label=$1
    local actual=$2
    local expected=$3
    [[ $actual == "$expected" ]] || fail "$label returned HTTP $actual; expected $expected"
}

script_code="$(curl --silent --show-error --connect-timeout 3 --max-time 10 \
    -H "Host: $domain" "$origin/auth-links.js")" \
    || fail "could not load /auth-links.js from the loopback origin"
grep -Fq 'history.replaceState' <<<"$script_code" \
    || fail "loopback auth-links.js does not remove the token from browser history"

public_script_code="$(curl --silent --show-error --connect-timeout 5 --max-time 15 \
    "$public_origin/auth-links.js")" \
    || fail "could not load /auth-links.js through Cloudflare Tunnel"
grep -Fq 'history.replaceState' <<<"$public_script_code" \
    || fail "public auth-links.js does not remove the token from browser history"

for path in "/auth-links.js" "/verify-email?token=$dummy_token" "/reset-password?token=$dummy_token"; do
    assert_status "loopback $path" "$(local_status "$path")" 200
    assert_status "public $path" "$(public_status "$path")" 200
done

headers_file="$(mktemp)"
trap 'rm -f "$headers_file"' EXIT
curl --silent --show-error --dump-header "$headers_file" --output /dev/null \
    --connect-timeout 3 --max-time 10 -H "Host: $domain" \
    "$origin/verify-email?token=$dummy_token" \
    || fail "could not inspect loopback auth page response headers"
grep -Eiq '^cache-control:.*no-store' "$headers_file" \
    || fail "auth page is missing Cache-Control: no-store"
grep -Eiq '^referrer-policy: no-referrer' "$headers_file" \
    || fail "auth page is missing Referrer-Policy: no-referrer"
grep -Eiq '^content-security-policy:' "$headers_file" \
    || fail "auth page is missing Content-Security-Policy"

for path in "/.env" "/.git/config" "/v1/auth/login"; do
    assert_status "loopback blocked route $path" "$(local_status "$path")" 404
    assert_status "public blocked route $path" "$(public_status "$path")" 404
done

printf 'ENSAMBRIA_AUTH_DEV_DOMAIN_VERIFICATION=passed\n'
printf 'domain=%s\n' "$public_origin"
printf 'nginx_origin=%s\n' "$origin"
printf 'business_upstream=http://127.0.0.1:22100\n'
printf 'cloudflared=active\n'
printf 'verify_email_page=200_local_and_public\n'
printf 'reset_password_page=200_local_and_public\n'
printf 'auth_links_script=200_local_and_public\n'
printf 'cache_referrer_csp_headers=present\n'
printf 'sensitive_and_non_allowlisted_routes=404_local_and_public\n'
