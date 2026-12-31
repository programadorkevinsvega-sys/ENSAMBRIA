#!/usr/bin/env bash
set -Eeuo pipefail
umask 077

readonly domain=auth-dev.vegtrixgroup.com
readonly site_name=ensambria-auth-dev
readonly site_available="/etc/nginx/sites-available/$site_name"
readonly site_enabled="/etc/nginx/sites-enabled/$site_name"
readonly acme_root=/var/www/letsencrypt
readonly template_path=${1:?usage: configure-auth-dev-domain.sh /path/to/auth-dev.nginx.conf}

fail() {
    printf 'ENSAMBRIA auth domain setup failed: %s\n' "$1" >&2
    exit 1
}

[[ $EUID -eq 0 ]] || fail "run this script with sudo on vm-ovh"
[[ -r "$template_path" ]] || fail "Nginx template is missing: $template_path"

for command_name in nginx certbot curl getent; do
    command -v "$command_name" >/dev/null 2>&1 || fail "required command is not installed: $command_name"
done

systemctl is-active --quiet nginx || fail "Nginx must already be installed and active; do not install a second listener blindly"
nginx -t || fail "existing Nginx configuration is not valid"
[[ -d /etc/nginx/sites-available && -d /etc/nginx/sites-enabled ]]     || fail "expected Ubuntu Nginx sites-available/sites-enabled directories are missing"
[[ ! -e "$site_available" && ! -e "$site_enabled" ]]     || fail "ENSAMBRIA auth Nginx site already exists; inspect it before replacing anything"
if nginx -T 2>/dev/null | grep -Fq "$domain"; then
    fail "$domain already appears in the active Nginx configuration; inspect for conflicts"
fi

public_ipv4="${ENSAMBRIA_AUTH_PUBLIC_IPV4:-$(curl -4fsS --max-time 8 https://api.ipify.org)}"     || fail "could not determine this VM's public IPv4 address"
[[ "$public_ipv4" =~ ^([0-9]{1,3}\.){3}[0-9]{1,3}$ ]]     || fail "ENSAMBRIA_AUTH_PUBLIC_IPV4 is not a valid IPv4 address"
dns_ipv4="$(getent ahostsv4 "$domain" | awk '{print $1}' | sort -u || true)"
dns_ipv6="$(getent ahostsv6 "$domain" | awk '{print $1}' | sort -u || true)"
[[ -z "$dns_ipv6" ]] || fail "$domain has AAAA records ($dns_ipv6); remove them until this VM has confirmed public IPv6 ingress"
[[ -n "$dns_ipv4" ]] || fail "$domain does not resolve; create its DNS A record first"
grep -Fxq "$public_ipv4" <<<"$dns_ipv4"     || fail "DNS A record must resolve to this VM ($public_ipv4); current answers: $dns_ipv4. Use DNS-only mode during certificate issuance."

business_readiness="$(curl --fail --silent --show-error --max-time 5 http://127.0.0.1:22100/health/ready 2>/dev/null)"     || fail "BUSINESS HTTP is not ready on 127.0.0.1:22100"
[[ "$business_readiness" == '{"status":"ok"}' ]] || fail "BUSINESS database-backed readiness is not healthy"

install -d -o root -g root -m 0755 "$acme_root"
cat > "$site_available" <<'NGINX'
server {
    listen 80;
    server_name auth-dev.vegtrixgroup.com;
    access_log off;
    error_log /var/log/nginx/ensambria-auth-dev.error.log crit;
    location ^~ /.well-known/acme-challenge/ {
        root /var/www/letsencrypt;
        default_type text/plain;
        try_files $uri =404;
    }
    location / { return 404; }
}
NGINX
chown root:root "$site_available"
chmod 0644 "$site_available"
ln -s "$site_available" "$site_enabled"

if ! nginx -t; then
    rm -f "$site_enabled" "$site_available"
    fail "temporary ACME Nginx site failed validation; removed without reloading Nginx"
fi
systemctl reload nginx

if [[ ! -s "/etc/letsencrypt/live/$domain/fullchain.pem" || ! -s "/etc/letsencrypt/live/$domain/privkey.pem" ]]; then
    [[ -r /dev/tty && -w /dev/tty ]] || fail "certificate is missing; run through interactive SSH so Certbot can receive a contact email"
    read -r -p "ACME certificate contact email: " acme_email </dev/tty
    [[ "$acme_email" =~ ^[^@[:space:]]+@[^@[:space:]]+\.[^@[:space:]]+$ ]]         || fail "enter a valid ACME contact email"
    certbot certonly --webroot --webroot-path "$acme_root" \
        --cert-name "$domain" --domain "$domain" \
        --preferred-challenges http --non-interactive --agree-tos \
        --email "$acme_email"
fi

if systemctl list-unit-files --no-legend certbot.timer 2>/dev/null | grep -q '^certbot.timer'; then
    systemctl enable --now certbot.timer
else
    fail "certbot.timer is unavailable; configure an automatic renewal timer before exposing this domain"
fi

temporary_config="$(mktemp /etc/nginx/sites-available/.ensambria-auth-dev.XXXXXX)"
backup_config="$(mktemp /tmp/ensambria-auth-dev-http.XXXXXX)"
cp "$site_available" "$backup_config"
cp "$template_path" "$temporary_config"
chown root:root "$temporary_config"
chmod 0644 "$temporary_config"
if ! install -o root -g root -m 0644 "$temporary_config" "$site_available" || ! nginx -t; then
    install -o root -g root -m 0644 "$backup_config" "$site_available"
    rm -f "$temporary_config" "$backup_config"
    nginx -t >/dev/null 2>&1 || true
    fail "final HTTPS Nginx site failed validation; restored the HTTP ACME site"
fi
rm -f "$temporary_config" "$backup_config"
systemctl reload nginx

printf 'ENSAMBRIA_AUTH_DEV_DOMAIN_CONFIGURED=passed\n'
printf 'domain=https://%s\n' "$domain"
printf 'dns_ipv4=%s\n' "$dns_ipv4"
printf 'business_upstream=http://127.0.0.1:22100\n'
printf 'access_logs=disabled (one-time email tokens are never written to Nginx access logs)\n'
printf 'certificate_renewal=certbot.timer enabled\n'
printf 'next=deploy the BUSINESS auth-page release, then run scripts/dev/verify-auth-dev-domain.sh\n'
