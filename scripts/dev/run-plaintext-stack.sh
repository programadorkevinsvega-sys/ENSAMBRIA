#!/usr/bin/env bash
# Runs the local ENSAMBRIA development stack entirely without AWS, step-ca,
# TLS or mutual TLS against the infra/dev containers (PostgreSQL 5433, Redis
# 6380, NATS 4223/8223). It starts CORE, PLATFORM and the Outbox relay, checks
# their listeners and health endpoints, validates the development SMTP override
# in check-only mode, and writes a summary under reports/dev-runtime/.
#
# Usage:
#   bash scripts/dev/run-plaintext-stack.sh
#
# Preconditions:
#   docker compose -f infra/dev/postgres/docker-compose.yml up -d --wait
#   docker compose -f infra/dev/redis/docker-compose.yml up -d --wait
#   docker compose -f infra/dev/nats-jetstream/docker-compose.yml up -d --wait
#   cargo build --locked -p ensambria-core -p ensambria-platform --bins
set -Eeuo pipefail

readonly ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
readonly SUMMARY_DIR="$ROOT/reports/dev-runtime"
readonly SUMMARY="$SUMMARY_DIR/runtime-summary-dev.txt"
readonly CORE_LOG=/tmp/ensambria-dev-core.log
readonly PLATFORM_LOG=/tmp/ensambria-dev-platform.log
readonly RELAY_LOG=/tmp/ensambria-dev-relay.log
readonly PG_CONTAINER=ensambria-postgres-dev
readonly REDIS_CONTAINER=ensambria-redis-dev
readonly NATS_CONTAINER=ensambria-nats-dev

CORE_PID=""
PLATFORM_PID=""
RELAY_PID=""

cleanup() {
  [[ -n "$RELAY_PID" ]] && kill "$RELAY_PID" 2>/dev/null || true
  [[ -n "$PLATFORM_PID" ]] && kill "$PLATFORM_PID" 2>/dev/null || true
  [[ -n "$CORE_PID" ]] && kill "$CORE_PID" 2>/dev/null || true
}
trap cleanup EXIT

mkdir -p "$SUMMARY_DIR"
rm -f "$CORE_LOG" "$PLATFORM_LOG" "$RELAY_LOG"

readonly PG_BASE='postgres://%s:ensambria_dev@127.0.0.1:5433/ensambria_dev'
readonly DATABASE_URL="$(printf "$PG_BASE" core_identity_auth_runtime)"
readonly TENANCY_URL="$(printf "$PG_BASE" core_tenancy_runtime)"
readonly OUTBOX_URL="$(printf "$PG_BASE" core_outbox_relay)"
readonly EMAIL_URL="$(printf "$PG_BASE" core_email_worker)"
readonly PLATFORM_PRODUCT_URL="$(printf "$PG_BASE" platform_product_catalog_runtime)"
readonly PLATFORM_COMMERCIAL_URL="$(printf "$PG_BASE" platform_commercial_policies_runtime)"
readonly PLATFORM_SUBSCRIPTIONS_URL="$(printf "$PG_BASE" platform_saas_subscriptions_runtime)"
readonly MFA_KEY_HEX="$(printf '11%.0s' {1..32})"
readonly RATE_LIMIT_HEX="$(printf '22%.0s' {1..32})"

step() { printf '\n=== %s ===\n' "$1"; }

wait_for_listener() {
  local address="$1" name="$2" attempt
  for attempt in $(seq 1 60); do
    if ss -ltn | grep -q "$address"; then
      printf '%s listener ready on %s\n' "$name" "$address"
      return 0
    fi
    sleep 1
  done
  printf '%s listener did not become ready on %s\n' "$name" "$address" >&2
  return 1
}

{
step 'service preflights (infra/dev containers)'
docker exec "$REDIS_CONTAINER" redis-cli ping
curl --fail --silent http://127.0.0.1:8223/healthz
printf '\n'
docker exec "$PG_CONTAINER" psql -U ensambria_dev -d ensambria_dev -tAc \
  "SELECT count(*) FROM pg_roles WHERE rolname IN (
     'core_migrator','core_identity_auth_runtime','core_tenancy_runtime',
     'core_email_worker','core_outbox_relay','business_establishment_catalog_runtime',
     'platform_product_catalog_runtime','platform_tenant_onboarding_runtime',
     'platform_commercial_policies_runtime','platform_saas_subscriptions_runtime',
     'core_identity_auth_schema_owner','core_tenancy_schema_owner',
     'business_establishment_catalog_schema_owner','platform_product_catalog_schema_owner',
     'platform_tenant_onboarding_schema_owner',
     'platform_commercial_policies_schema_owner','platform_saas_subscriptions_schema_owner');"

step 'CORE (plaintext gRPC, loopback listener)'
env \
  ENSAMBRIA_ENV=development \
  ENSAMBRIA_DEV_INSECURE_GRPC=1 \
  DATABASE_URL="$DATABASE_URL" \
  CORE_TENANCY_DATABASE_URL="$TENANCY_URL" \
  CORE_HEALTH_LISTEN_ADDRESS=127.0.0.1:22080 \
  CORE_HEALTH_CHECK_INTERVAL_MS=2000 \
  CORE_HEALTH_CHECK_TIMEOUT_MS=1500 \
  CORE_METRICS_LISTEN_ADDRESS=127.0.0.1:22082 \
  CORE_GRPC_LISTEN_ADDRESS=127.0.0.1:22081 \
  CORE_MFA_ENCRYPTION_KEY_VERSION=dev-key-1 \
  CORE_MFA_ENCRYPTION_KEY_HEX="$MFA_KEY_HEX" \
  CORE_AUTH_RATE_LIMIT_SECRET_HEX="$RATE_LIMIT_HEX" \
  CORE_PUBLIC_BASE_URL=http://127.0.0.1:22080 \
  "$ROOT/target/debug/core" >"$CORE_LOG" 2>&1 &
CORE_PID=$!
wait_for_listener 127.0.0.1:22081 CORE-gRPC
wait_for_listener 127.0.0.1:22080 CORE-health
"$ROOT/target/debug/core" --healthcheck 127.0.0.1:22080

step 'PLATFORM (plaintext CORE client and loopback listeners)'
env \
  ENSAMBRIA_ENV=development \
  PLATFORM_PRODUCT_CATALOG_DATABASE_URL="$PLATFORM_PRODUCT_URL" \
  PLATFORM_COMMERCIAL_POLICIES_DATABASE_URL="$PLATFORM_COMMERCIAL_URL" \
  PLATFORM_SAAS_SUBSCRIPTIONS_DATABASE_URL="$PLATFORM_SUBSCRIPTIONS_URL" \
  PLATFORM_GRPC_LISTEN_ADDRESS=127.0.0.1:22090 \
  PLATFORM_HTTP_LISTEN_ADDRESS=127.0.0.1:22190 \
  ENSAMBRIA_NATS_URL=nats://127.0.0.1:4223 \
  ENSAMBRIA_DEV_INSECURE_GRPC=1 \
  CORE_GRPC_ENDPOINT=http://127.0.0.1:22081 \
  "$ROOT/target/debug/platform" >"$PLATFORM_LOG" 2>&1 &
PLATFORM_PID=$!
wait_for_listener 127.0.0.1:22090 PLATFORM-gRPC
wait_for_listener 127.0.0.1:22190 PLATFORM-http
sleep 3
if ! kill -0 "$PLATFORM_PID" 2>/dev/null; then
  printf 'PLATFORM exited during startup\n' >&2
  tail -20 "$PLATFORM_LOG" >&2 || true
  exit 1
fi

step 'Outbox relay (plaintext NATS)'
env \
  CORE_OUTBOX_DATABASE_URL="$OUTBOX_URL" \
  ENSAMBRIA_NATS_URL=nats://127.0.0.1:4223 \
  "$ROOT/target/debug/core-outbox-relay" >"$RELAY_LOG" 2>&1 &
RELAY_PID=$!
for _ in $(seq 1 30); do
  if grep -q 'connected successfully' "$RELAY_LOG"; then
    printf 'relay connected to plaintext NATS\n'
    break
  fi
  sleep 1
done
grep -q 'connected successfully' "$RELAY_LOG" || {
  printf 'relay did not connect to plaintext NATS\n' >&2
  tail -20 "$RELAY_LOG" >&2 || true
  exit 1
}

step 'SMTP development override (check-only, no network call)'
env \
  CORE_EMAIL_WORKER_DATABASE_URL="$EMAIL_URL" \
  CORE_SMTP_HOST=127.0.0.1 \
  CORE_SMTP_PORT=1025 \
  CORE_SMTP_USERNAME=dev-user \
  CORE_SMTP_PASSWORD=dev-pass \
  CORE_SMTP_FROM_ADDRESS=dev@example.test \
  "$ROOT/target/debug/core-email-worker" --check-smtp-config

step 'runtime listeners'
ss -ltn | grep -E '22080|22081|22082|22090|22190' || true

step 'CORE events'
grep '"event"' "$CORE_LOG" | head -12 || true
step 'CORE plaintext warning'
grep 'dev_plaintext_listener_enabled' "$CORE_LOG" || true
step 'PLATFORM stderr'
cat "$PLATFORM_LOG" || true
step 'relay connection evidence'
grep -E 'connected successfully|event: connected' "$RELAY_LOG" || true

step 'summary'
printf 'CORE_PID=%s PLATFORM_PID=%s RELAY_PID=%s\n' \
  "${CORE_PID:-none}" "${PLATFORM_PID:-none}" "${RELAY_PID:-none}"
printf 'runtime stack verified without AWS, step-ca, TLS or mTLS\n'
} > "$SUMMARY" 2>&1

cat "$SUMMARY"
