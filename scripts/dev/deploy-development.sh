#!/usr/bin/env bash
set -Eeuo pipefail
export PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin

readonly package=${1:?usage: deploy-development.sh PACKAGE.tar.gz RELEASE_ID}
readonly release_id=${2:?usage: deploy-development.sh PACKAGE.tar.gz RELEASE_ID}
readonly run_migrations=${3:-true}
readonly service_root=/opt/apps/ensambria-dev
readonly release_root="$service_root/releases"
readonly current_link="$service_root/current"
readonly env_root=/etc/apps/ensambria/dev
readonly artifact_group=ensambria-dev-artifacts
readonly release="$release_root/$release_id"
temporary_release="$release_root/.incoming-$release_id-$$"
previous_release=""
changed_current=false

fail() { printf 'development deployment failed: %s\n' "$1" >&2; exit 1; }

email_provider="${CORE_EMAIL_PROVIDER-smtp}"
[[ "$email_provider" == smtp || "$email_provider" == resend ]] \
    || fail "CORE_EMAIL_PROVIDER must be exactly smtp or resend"

[[ $EUID -eq 0 ]] || fail 'must run as root'
[[ $release_id =~ ^[0-9a-f]{40}-[0-9]+-[0-9]+$ ]] || fail 'invalid release id'
[[ $run_migrations == true || $run_migrations == false ]] || fail 'RUN_MIGRATIONS must be true or false'
[[ -f $package && ! -L $package ]] || fail 'package is missing or a symlink'
[[ ! -e $release && ! -e $temporary_release ]] || fail 'release path already exists'

rollback() {
    status=$?
    trap - ERR
    if (( status != 0 )); then
        if [[ $changed_current == true && -n $previous_release && -d $previous_release ]]; then
            ln -sfn "$previous_release" "$service_root/.current-rollback-$$"
            mv -Tf "$service_root/.current-rollback-$$" "$current_link"
            if [[ -x "$previous_release/core-email-worker" ]]; then
                systemctl restart ensambria-core-dev.service ensambria-platform-dev.service ensambria-business-dev.service ensambria-core-email-worker-dev.service || true
            else
                systemctl disable --now ensambria-core-email-worker-dev.service >/dev/null 2>&1 || true
                systemctl restart ensambria-core-dev.service ensambria-platform-dev.service ensambria-business-dev.service || true
            fi
        fi
        [[ -z $temporary_release ]] || rm -rf -- "$temporary_release"
    fi
    exit "$status"
}
trap rollback EXIT

python3 /usr/local/lib/ensambria-dev/validate_development_package.py "$package"
for container in ensambria-postgres-dev ensambria-redis-dev ensambria-nats-dev ensambria-mailpit-dev; do
    state="$(docker inspect -f '{{.State.Status}} {{if .State.Health}}{{.State.Health.Status}}{{else}}missing-healthcheck{{end}}' "$container")"
    [[ $state == 'running healthy' ]] || fail "$container is not healthy: $state"
done
docker exec ensambria-postgres-dev pg_isready -U ensambria_dev -d ensambria_dev >/dev/null
docker exec ensambria-redis-dev redis-cli ping | grep -Fxq PONG

ensure_system_group() {
    local group=$1
    getent group "$group" >/dev/null || groupadd --system "$group"
}

# The artifact group owns release and environment directories; create it before
# install(1) resolves the group name.
ensure_system_group "$artifact_group"
install -d -o root -g "$artifact_group" -m 0750 "$service_root" "$release_root" "$env_root"

ensure_service_account() {
    local account=$1
    getent passwd "$account" >/dev/null || useradd --system --gid "$account" --groups "$artifact_group" \
        --home-dir /nonexistent --no-create-home --shell /usr/sbin/nologin "$account"
    id -Gn "$account" | tr ' ' '\n' | grep -Fxq "$artifact_group" || usermod -aG "$artifact_group" "$account"
}

for account in ensambria-core-dev ensambria-core-email-worker-dev ensambria-business-dev ensambria-platform-dev ensambria-dev-migrator; do
    ensure_system_group "$account"
    ensure_service_account "$account"
done

install -d -o root -g "$artifact_group" -m 0750 "$temporary_release"
tar --extract --gzip --file "$package" --directory "$temporary_release" --no-same-owner --no-same-permissions
for binary in core core-migrate core-email-worker core-identity-auth-dev-e2e core-tenant-onboarding-e2e business business-migrate platform platform-migrate; do
    [[ -s "$temporary_release/$binary" && -x "$temporary_release/$binary" ]] || fail "invalid binary: $binary"
    chown root:"$artifact_group" "$temporary_release/$binary"
    chmod 0550 "$temporary_release/$binary"
done
chown -R root:"$artifact_group" "$temporary_release"/{core-migrations,business-migrations,platform-migrations}
find "$temporary_release"/{core-migrations,business-migrations,platform-migrations} -type d -exec chmod 0550 {} +
find "$temporary_release"/{core-migrations,business-migrations,platform-migrations} -type f -exec chmod 0440 {} +
mv "$temporary_release" "$release"
temporary_release=""

write_env() {
    local name=$1
    local content=$2
    local temp="$env_root/.$name.$$"
    printf '%s\n' "$content" > "$temp"
    chown root:root "$temp"
    chmod 0600 "$temp"
    mv -f "$temp" "$env_root/$name"
}

write_env core.env "ENSAMBRIA_ENV=development
ENSAMBRIA_DEV_INSECURE_GRPC=1
DATABASE_URL=postgres://core_identity_auth_runtime:ensambria_dev@127.0.0.1:5433/ensambria_dev
CORE_TENANCY_DATABASE_URL=postgres://core_tenancy_runtime:ensambria_dev@127.0.0.1:5433/ensambria_dev
CORE_HEALTH_LISTEN_ADDRESS=127.0.0.1:22080
CORE_HEALTH_CHECK_INTERVAL_MS=5000
CORE_HEALTH_CHECK_TIMEOUT_MS=3000
CORE_METRICS_LISTEN_ADDRESS=127.0.0.1:22082
CORE_GRPC_LISTEN_ADDRESS=127.0.0.1:22081
CORE_MFA_ENCRYPTION_KEY_VERSION=dev-key-1
CORE_MFA_ENCRYPTION_KEY_HEX=1111111111111111111111111111111111111111111111111111111111111111
CORE_AUTH_RATE_LIMIT_SECRET_HEX=2222222222222222222222222222222222222222222222222222222222222222
CORE_PUBLIC_BASE_URL=http://127.0.0.1:22080
RUST_LOG=info"
write_env business.env "ENSAMBRIA_ENV=development
ENSAMBRIA_DEV_INSECURE_GRPC=1
BUSINESS_DATABASE_URL=postgres://business_establishment_catalog_runtime:ensambria_dev@127.0.0.1:5433/ensambria_dev
CORE_GRPC_ENDPOINT=http://127.0.0.1:22081
PLATFORM_REDIS_URL=redis://127.0.0.1:6380/0
ENSAMBRIA_REDIS_REQUIRED=true
BUSINESS_HTTP_LISTEN_ADDRESS=127.0.0.1:22100
RUST_LOG=info"
write_env platform.env "ENSAMBRIA_ENV=development
ENSAMBRIA_DEV_INSECURE_GRPC=1
PLATFORM_PRODUCT_CATALOG_DATABASE_URL=postgres://platform_product_catalog_runtime:ensambria_dev@127.0.0.1:5433/ensambria_dev
PLATFORM_COMMERCIAL_POLICIES_DATABASE_URL=postgres://platform_commercial_policies_runtime:ensambria_dev@127.0.0.1:5433/ensambria_dev
PLATFORM_SAAS_SUBSCRIPTIONS_DATABASE_URL=postgres://platform_saas_subscriptions_runtime:ensambria_dev@127.0.0.1:5433/ensambria_dev
PLATFORM_REDIS_URL=redis://127.0.0.1:6380/0
CORE_GRPC_ENDPOINT=http://127.0.0.1:22081
PLATFORM_GRPC_LISTEN_ADDRESS=127.0.0.1:22090
PLATFORM_HTTP_LISTEN_ADDRESS=127.0.0.1:22190
RUST_LOG=info"
write_env migrator.env "ENSAMBRIA_ENV=development
MIGRATIONS_DATABASE_URL=postgres://core_migrator:ensambria_dev@127.0.0.1:5433/ensambria_dev
RUST_LOG=info"
write_env core-email-worker.env "ENSAMBRIA_ENV=development
CORE_EMAIL_PROVIDER=$email_provider
CORE_EMAIL_WORKER_DATABASE_URL=postgres://core_email_worker:ensambria_dev@127.0.0.1:5433/ensambria_dev
CORE_SMTP_HOST=127.0.0.1
CORE_SMTP_PORT=1025
CORE_SMTP_USERNAME=dev-user
CORE_SMTP_PASSWORD=dev-pass
CORE_SMTP_FROM_ADDRESS=dev@example.test
CORE_SMTP_ALLOW_INSECURE=1
RUST_LOG=info"

resend_credential_file="$env_root/core-email-resend.json"
if [[ ! -e "$resend_credential_file" ]]; then
    printf '%s\n' '{"api_key":"REPLACE_WITH_DEV_RESEND_API_KEY","from":"no-reply@example.test"}' > "$resend_credential_file"
    chown root:root "$resend_credential_file"
    chmod 0600 "$resend_credential_file"
else
    [[ -f "$resend_credential_file" && ! -L "$resend_credential_file" ]] \
        || fail "DEV Resend credential file is invalid"
    chown root:root "$resend_credential_file"
    chmod 0600 "$resend_credential_file"
fi

for unit in \
    ensambria-core-dev.service ensambria-core-dev-migrate.service \
    ensambria-core-email-worker-dev.service \
    ensambria-business-dev.service ensambria-business-dev-migrate.service \
    ensambria-platform-dev.service ensambria-platform-dev-migrate.service; do
    install -o root -g root -m 0644 "/usr/local/lib/ensambria-dev/$unit" "/etc/systemd/system/$unit"
done
systemctl daemon-reload

if [[ -L $current_link ]]; then previous_release=$(readlink -f "$current_link"); fi
ln -s "$release" "$service_root/.current-new-$$"
mv -Tf "$service_root/.current-new-$$" "$current_link"
changed_current=true

if [[ $run_migrations == true ]]; then
    systemctl restart ensambria-core-dev-migrate.service
    systemctl restart ensambria-business-dev-migrate.service
    systemctl restart ensambria-platform-dev-migrate.service
else
    printf 'Skipping CORE/BUSINESS/PLATFORM migrations: no migration files changed in this release.\n'
fi
systemctl enable --now ensambria-core-dev.service ensambria-platform-dev.service ensambria-business-dev.service ensambria-core-email-worker-dev.service
systemctl restart ensambria-core-dev.service ensambria-platform-dev.service ensambria-business-dev.service ensambria-core-email-worker-dev.service

for service in ensambria-core-dev.service ensambria-business-dev.service ensambria-platform-dev.service ensambria-core-email-worker-dev.service; do
    systemctl is-active --quiet "$service" || fail "$service is not active after restart"
    main_pid=$(systemctl show --property=MainPID --value "$service")
    [[ $main_pid =~ ^[0-9]+$ ]] && (( main_pid > 1 )) || fail "$service has no live MainPID"
done

for attempt in $(seq 1 30); do
    if "$current_link/core" --healthcheck 127.0.0.1:22080; then break; fi
    [[ $attempt -lt 30 ]] || fail 'CORE health/readiness did not become serving'
    sleep 2
done
for attempt in $(seq 1 30); do
    if business_readiness=$(curl --fail --silent --show-error --max-time 5 http://127.0.0.1:22100/health/ready 2>/dev/null) \
        && [[ $business_readiness == '{"status":"ok"}' ]]; then
        break
    fi
    [[ $attempt -lt 30 ]] || fail 'BUSINESS database-backed readiness did not become ready'
    sleep 2
done
for port in 22081 22090 22190; do
    timeout 2 bash -c "</dev/tcp/127.0.0.1/$port" || fail "expected development listener is unavailable: $port"
done
for attempt in $(seq 1 30); do
    if platform_readiness=$(curl --fail --silent --show-error --max-time 5 http://127.0.0.1:22190/health/ready 2>/dev/null) \
        && [[ $platform_readiness == '{"status":"ok"}' ]]; then
        break
    fi
    [[ $attempt -lt 30 ]] || fail 'PLATFORM database-backed readiness did not become ready'
    sleep 2
done

printf 'ENSAMBRIA_DEVELOPMENT_DEPLOYMENT=healthy\n'
printf 'release=%s\n' "$release_id"
printf 'core=127.0.0.1:22080,127.0.0.1:22081,127.0.0.1:22082\n'
printf 'business=http://127.0.0.1:22100/health\n'
printf 'platform=127.0.0.1:22090,http://127.0.0.1:22190\n'
