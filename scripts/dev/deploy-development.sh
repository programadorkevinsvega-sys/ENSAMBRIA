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

readonly email_worker_env_file="$env_root/core-email-worker.env"
readonly smtp_env_file="$env_root/core-email-smtp.env"
readonly resend_credential_file="$env_root/core-email-resend.json"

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
for container in ensambria-postgres-dev ensambria-redis-dev ensambria-nats-dev; do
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
    local temp="$env_root/.$name.$"
    printf '%s\n' "$content" > "$temp"
    chown root:root "$temp"
    chmod 0600 "$temp"
    mv -f "$temp" "$env_root/$name"
}

read_env_value() {
    local file=$1
    local key=$2
    awk -v wanted="$key" '
        index($0, "=") > 0 {
            name = substr($0, 1, index($0, "=") - 1)
            if (name == wanted) {
                count++
                value = substr($0, index($0, "=") + 1)
            }
        }
        END {
            if (count > 1) exit 2
            if (count == 1) {
                print value
                exit 0
            }
            exit 1
        }
    ' "$file"
}

get_env_value() {
    local file=$1
    local key=$2
    local value
    if value="$(read_env_value "$file" "$key")"; then
        printf '%s' "$value"
        return 0
    else
        local status=$?
        if [[ $status -eq 1 ]]; then
            return 1
        fi
        fail "duplicate $key entries in $file"
    fi
}

preserve_or_migrate_email_configuration() {
    local existing_provider smtp_content key value
    if [[ -e "$email_worker_env_file" ]]; then
        [[ -f "$email_worker_env_file" && ! -L "$email_worker_env_file" ]] \
            || fail "CORE email worker EnvironmentFile is not a regular file"
        if existing_provider="$(get_env_value "$email_worker_env_file" EMAIL_PROVIDER)"; then
            email_provider="$existing_provider"
        else
            email_provider=smtp
        fi
    else
        # EMAIL_PROVIDER may be supplied once during first bootstrap. Once the
        # file exists, its value is authoritative and survives future deploys.
        email_provider="${EMAIL_PROVIDER-smtp}"
    fi
    [[ "$email_provider" == smtp || "$email_provider" == resend ]] \
        || fail "EMAIL_PROVIDER in $email_worker_env_file must be exactly smtp or resend"

    if [[ -e "$smtp_env_file" ]]; then
        [[ -f "$smtp_env_file" && ! -L "$smtp_env_file" ]] \
            || fail "CORE SMTP EnvironmentFile is not a regular file"
    elif [[ -f "$email_worker_env_file" ]]; then
        # One-time migration from the old combined worker env file. The old
        # loopback values are preserved for review, never trusted as a working
        # SMTP configuration.
        smtp_content=""
        for key in CORE_SMTP_HOST CORE_SMTP_PORT CORE_SMTP_USERNAME CORE_SMTP_PASSWORD CORE_SMTP_FROM_ADDRESS; do
            if value="$(get_env_value "$email_worker_env_file" "$key")"; then
                smtp_content+="$key=$value"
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
\n'
            fi
        done
        if [[ -n "$smtp_content" ]]; then
            write_env core-email-smtp.env "$smtp_content"
        fi
    fi

    write_env core-email-worker.env "ENSAMBRIA_ENV=development
EMAIL_PROVIDER=$email_provider
CORE_EMAIL_WORKER_DATABASE_URL=postgres://core_email_worker:ensambria_dev@127.0.0.1:5433/ensambria_dev
RUST_LOG=info"

    if [[ ! -e "$resend_credential_file" ]]; then
        printf '%s\n' '{"api_key":"REPLACE_WITH_DEV_RESEND_API_KEY","from":"no-reply@example.test"}' > "$resend_credential_file"
    fi
    [[ -f "$resend_credential_file" && ! -L "$resend_credential_file" ]] \
        || fail "DEV Resend credential file is invalid"
    chown root:root "$resend_credential_file"
    chmod 0600 "$resend_credential_file"

    case "$email_provider" in
        smtp)
            [[ -f "$smtp_env_file" && ! -L "$smtp_env_file" ]] \
                || fail "SMTP is selected but $smtp_env_file is missing; configure a real SMTP relay first"
            local smtp_host smtp_port smtp_username smtp_password smtp_from
            smtp_host="$(get_env_value "$smtp_env_file" CORE_SMTP_HOST)" \
                || fail "CORE_SMTP_HOST is missing from $smtp_env_file"
            smtp_port="$(get_env_value "$smtp_env_file" CORE_SMTP_PORT)" \
                || fail "CORE_SMTP_PORT is missing from $smtp_env_file"
            smtp_username="$(get_env_value "$smtp_env_file" CORE_SMTP_USERNAME)" \
                || fail "CORE_SMTP_USERNAME is missing from $smtp_env_file"
            smtp_password="$(get_env_value "$smtp_env_file" CORE_SMTP_PASSWORD)" \
                || fail "CORE_SMTP_PASSWORD is missing from $smtp_env_file"
            smtp_from="$(get_env_value "$smtp_env_file" CORE_SMTP_FROM_ADDRESS)" \
                || fail "CORE_SMTP_FROM_ADDRESS is missing from $smtp_env_file"
            [[ "$smtp_host" != localhost && "$smtp_host" != 127.0.0.1 && "$smtp_host" != ::1 ]] \
                || fail "SMTP host must be a real provider; loopback SMTP is no longer supported"
            [[ "$smtp_port" =~ ^[0-9]{1,5}$ ]] && (( 10#$smtp_port > 0 && 10#$smtp_port <= 65535 )) \
                || fail "CORE_SMTP_PORT must be a valid TCP port"
            [[ -n "$smtp_username" && "$smtp_username" != dev-user ]] \
                || fail "configure the real CORE_SMTP_USERNAME in $smtp_env_file"
            [[ -n "$smtp_password" && "$smtp_password" != dev-pass ]] \
                || fail "configure the real CORE_SMTP_PASSWORD in $smtp_env_file"
            [[ "$smtp_from" == *@* && "$smtp_from" != *@example.test ]] \
                || fail "CORE_SMTP_FROM_ADDRESS must be a real sender address"
            if get_env_value "$smtp_env_file" CORE_SMTP_ALLOW_INSECURE >/dev/null; then
                fail "CORE_SMTP_ALLOW_INSECURE is not supported; DEV SMTP requires STARTTLS"
            fi
            chown root:root "$smtp_env_file"
            chmod 0600 "$smtp_env_file"
            ;;
        resend)
            python3 - "$resend_credential_file" <<'PY'
import json
import sys

try:
    with open(sys.argv[1], encoding="utf-8") as source:
        secret = json.load(source)
except (OSError, json.JSONDecodeError):
    raise SystemExit("DEV Resend credential file is not valid JSON")

if not isinstance(secret, dict) or set(secret) != {"api_key", "from"}:
    raise SystemExit("DEV Resend credential must contain exactly api_key and from")
api_key = secret.get("api_key")
sender = secret.get("from")
if not isinstance(api_key, str) or not api_key.startswith("re_") or "REPLACE_" in api_key:
    raise SystemExit("configure a real Resend sending API key in core-email-resend.json")
if not isinstance(sender, str) or "@" not in sender or sender.endswith("@example.test"):
    raise SystemExit("configure a real verified Resend sender in core-email-resend.json")
PY
            ;;
    esac

    printf 'development email provider configuration validated: %s\n' "$email_provider"
}

preserve_or_migrate_email_configuration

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
EMAIL_PROVIDER=$email_provider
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
