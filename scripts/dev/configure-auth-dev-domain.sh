#!/usr/bin/env bash
set -Eeuo pipefail
umask 077

readonly domain=auth-dev.vegtrixgroup.com
readonly site_name=ensambria-auth-dev
readonly site_available="/etc/nginx/sites-available/$site_name"
readonly site_enabled="/etc/nginx/sites-enabled/$site_name"
readonly limits_target=/etc/nginx/conf.d/ensambria-auth-dev-limits.conf

if [[ $# -ne 2 ]]; then
    printf 'usage: %s /path/to/auth-dev.nginx.conf /path/to/ensambria-auth-dev-limits.conf\n' "$0" >&2
    exit 2
fi
readonly template_path=$1
readonly limits_template=$2

backup_dir=""
had_site=false
had_limits=false
had_link=false
old_link=""
changes_started=false

fail() {
    printf 'ENSAMBRIA auth domain setup failed: %s\n' "$1" >&2
    exit 1
}

rollback() {
    local status=$?
    trap - EXIT
    if (( status != 0 )) && [[ $changes_started == true ]]; then
        if [[ $had_site == true ]]; then
            cp -a "$backup_dir/site" "$site_available"
        else
            rm -f "$site_available"
        fi
        if [[ $had_limits == true ]]; then
            cp -a "$backup_dir/limits" "$limits_target"
        else
            rm -f "$limits_target"
        fi
        if [[ $had_link == true ]]; then
            ln -sfn "$old_link" "$site_enabled"
        else
            rm -f "$site_enabled"
        fi
        if nginx -t >/dev/null 2>&1; then
            systemctl reload nginx >/dev/null 2>&1 || true
        fi
    fi
    if [[ -n $backup_dir ]]; then
        rm -rf "$backup_dir"
    fi
    exit "$status"
}
trap rollback EXIT

[[ $EUID -eq 0 ]] || fail "run this script through sudo on vm-ovh"
[[ -r $template_path ]] || fail "Nginx vhost template is missing: $template_path"
[[ -r $limits_template ]] || fail "Nginx limits template is missing: $limits_template"

for command_name in nginx curl systemctl install cp readlink mktemp; do
    command -v "$command_name" >/dev/null 2>&1 || fail "required command is not installed: $command_name"
done

systemctl is-active --quiet nginx || fail "Nginx must already be installed and active"
systemctl is-active --quiet cloudflared || fail "cloudflared must already be active on vm-ovh"
nginx -t || fail "the existing Nginx configuration is not valid"

[[ -d /etc/nginx/sites-available && -d /etc/nginx/sites-enabled ]] \
    || fail "expected Nginx sites-available/sites-enabled directories are missing"
[[ -d /etc/nginx/conf.d ]] || fail "Nginx conf.d directory is missing"
nginx_dump="$(nginx -T 2>&1)" || fail "could not read the active Nginx configuration"
grep -Fq 'include /etc/nginx/conf.d/*.conf;' <<<"$nginx_dump" \
    || fail "Nginx does not include /etc/nginx/conf.d/*.conf"

grep -Fq 'listen 127.0.0.1:8088;' "$template_path" \
    || fail "vhost must listen only on 127.0.0.1:8088"
grep -Fq "server_name $domain;" "$template_path" \
    || fail "vhost does not contain the approved hostname"
grep -Fq 'proxy_pass http://127.0.0.1:22100;' "$template_path" \
    || fail "vhost must proxy to BUSINESS on 127.0.0.1:22100"
grep -Fq 'real_ip_header CF-Connecting-IP;' "$limits_template" \
    || fail "limits template must use the Cloudflare visitor IP header"
grep -Fq 'set_real_ip_from 127.0.0.1;' "$limits_template" \
    || fail "only the local cloudflared proxy may be trusted for real IP restoration"

business_readiness="$(curl --fail --silent --show-error --max-time 5 \
    http://127.0.0.1:22100/health/ready 2>/dev/null)" \
    || fail "BUSINESS HTTP is not ready on 127.0.0.1:22100"
[[ $business_readiness == '{"status":"ok"}' ]] \
    || fail "BUSINESS database-backed readiness is not healthy"

if [[ -e $site_enabled || -L $site_enabled ]]; then
    [[ -L $site_enabled ]] || fail "$site_enabled exists but is not a symlink; inspect it manually"
    old_link="$(readlink "$site_enabled")"
    [[ $(readlink -f "$site_enabled") == "$site_available" ]] \
        || fail "enabled auth site does not point to $site_available"
fi
if [[ -e $site_available ]]; then
    [[ -f $site_available && ! -L $site_available ]] \
        || fail "$site_available exists but is not a regular file"
fi

existing_host_count="$(grep -Fc "server_name $domain;" <<<"$nginx_dump" || true)"
if [[ -e $site_available ]]; then
    (( existing_host_count <= 1 )) || fail "$domain is configured in more than one Nginx server block"
else
    (( existing_host_count == 0 )) || fail "$domain already exists in another Nginx server block"
fi

backup_dir="$(mktemp -d /tmp/ensambria-auth-dev.XXXXXX)"
if [[ -f $site_available ]]; then
    cp -a "$site_available" "$backup_dir/site"
    had_site=true
fi
if [[ -f $limits_target ]]; then
    cp -a "$limits_target" "$backup_dir/limits"
    had_limits=true
fi
if [[ -L $site_enabled ]]; then
    had_link=true
fi

changes_started=true
install -o root -g root -m 0644 "$template_path" "$site_available"
install -o root -g root -m 0644 "$limits_template" "$limits_target"
if [[ $had_link == false ]]; then
    ln -s "$site_available" "$site_enabled"
fi

nginx -t || fail "installed Cloudflare Tunnel origin configuration failed nginx -t"
systemctl reload nginx || fail "Nginx reload failed; previous configuration will be restored"

changes_started=false

printf 'ENSAMBRIA_AUTH_DEV_NGINX_CONFIGURED=passed\n'
printf 'domain=https://%s\n' "$domain"
printf 'nginx_origin=http://127.0.0.1:8088\n'
printf 'business_upstream=http://127.0.0.1:22100\n'
printf 'cloudflared=active\n'
printf 'public_tls=terminated_by_cloudflare\n'
printf 'access_logs=disabled_for_token_safety\n'
printf 'rate_limits=visitor_ip_restored_from_CF-Connecting-IP\n'
printf 'next=configure the Cloudflare Dashboard published-application route to http://127.0.0.1:8088, then run verify-auth-dev-domain.sh\n'
