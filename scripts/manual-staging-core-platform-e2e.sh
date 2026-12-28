#!/usr/bin/env bash
set -Eeuo pipefail
umask 077

usage() {
  cat <<'USAGE'
Usage:
  AWS_PROFILE=ensambria-staging-local-e2e \
  ENSAMBRIA_E2E_PRODUCT_ID=<active-staging-product-uuid> \
  ENSAMBRIA_E2E_CREATOR_IDENTITY_ID=<active-verified-core-identity-uuid> \
    bash scripts/manual-staging-core-platform-e2e.sh

The script builds and runs the E2E binaries locally. It uses a temporary SSH
port-forward only for PostgreSQL and connects to the existing staging JetStream.
It never uploads or executes code on a staging VM.

Required local tools: cargo, aws, psql, jq, openssl, ssh, python3, tail,
sha256sum, pgrep and timeout; the AWS profile must have a working credential
process backed by the local Roles Anywhere certificate.
USAGE
}

fail() { printf 'ERROR: %s\n' "$*" >&2; exit 2; }
[[ "${1:-}" != "--help" && "${1:-}" != "-h" ]] || { usage; exit 0; }
[[ $# -eq 0 ]] || fail "unexpected arguments"

readonly EXPECTED_ACCOUNT="939529920494"
readonly EXPECTED_AWS_ROLE="ensambria-staging-local-e2e"
readonly AWS_REGION="us-east-1"
readonly PG_HOST="${ENSAMBRIA_STAGING_PG_HOST:-postgres.tail4eafc5.ts.net}"
readonly PG_SSH_TARGET="${ENSAMBRIA_STAGING_PG_SSH_TARGET:-ubuntu@postgres.tail4eafc5.ts.net}"
readonly PG_LOCAL_PORT="${ENSAMBRIA_STAGING_PG_LOCAL_PORT:-15432}"
readonly PG_REMOTE_PORT=5432
readonly NATS_URL="tls://redis.tail4eafc5.ts.net:4222"
readonly JETSTREAM_DURABLE="ensambria-staging-local-e2e"
readonly TLS_DIR="${ENSAMBRIA_E2E_TLS_DIR:-$HOME/.config/ensambria/staging-e2e}"

[[ "${AWS_PROFILE:-}" == "$EXPECTED_AWS_ROLE" ]] || fail "AWS_PROFILE must be ${EXPECTED_AWS_ROLE}; the administrative default profile is forbidden"
[[ "$PG_LOCAL_PORT" =~ ^[0-9]+$ ]] && (( PG_LOCAL_PORT >= 1024 && PG_LOCAL_PORT <= 65535 )) || fail "ENSAMBRIA_STAGING_PG_LOCAL_PORT must be 1024-65535"
: "${ENSAMBRIA_E2E_PRODUCT_ID:?Set ENSAMBRIA_E2E_PRODUCT_ID to an active staging product UUID}"
[[ "$ENSAMBRIA_E2E_PRODUCT_ID" =~ ^[0-9a-fA-F-]{36}$ ]] || fail "ENSAMBRIA_E2E_PRODUCT_ID must be a UUID"
: "${ENSAMBRIA_E2E_CREATOR_IDENTITY_ID:?Set ENSAMBRIA_E2E_CREATOR_IDENTITY_ID to an active, email-verified CORE identity UUID; tenant creation grants it the initial titular membership and system owner role}"
[[ "$ENSAMBRIA_E2E_CREATOR_IDENTITY_ID" =~ ^[0-9a-fA-F-]{36}$ ]] || fail "ENSAMBRIA_E2E_CREATOR_IDENTITY_ID must be a UUID"
for tool in cargo aws psql jq openssl ssh python3 tail sha256sum pgrep timeout stat; do
  command -v "$tool" >/dev/null 2>&1 || fail "$tool is required locally"
done
[[ -d "$TLS_DIR" && ! -L "$TLS_DIR" ]] || fail "local E2E identity directory is missing"
[[ "$(stat -c '%a:%u' "$TLS_DIR")" == "700:$(id -u)" ]] || fail "local E2E identity directory must be owned by this user with mode 0700"
command -v tailscale >/dev/null 2>&1 || fail "tailscale is required locally"
tailscale status --json >/dev/null 2>&1 || fail "Tailscale must be connected"

[[ -f Cargo.toml && -d backend/core && -d backend/platform ]] || fail "run from the ENSAMBRIA repository root"
readonly AWS_CERT="$TLS_DIR/aws-rolesanywhere.crt"
readonly AWS_KEY="$TLS_DIR/aws-rolesanywhere.key"
readonly CORE_TENANT_CERT="$TLS_DIR/postgres-core-tenancy.crt"
readonly CORE_TENANT_KEY="$TLS_DIR/postgres-core-tenancy.key"
readonly CORE_OUTBOX_CERT="$TLS_DIR/postgres-core-outbox.crt"
readonly CORE_OUTBOX_KEY="$TLS_DIR/postgres-core-outbox.key"
readonly PLATFORM_PRODUCT_CERT="$TLS_DIR/postgres-platform-product-catalog.crt"
readonly PLATFORM_PRODUCT_KEY="$TLS_DIR/postgres-platform-product-catalog.key"
readonly PLATFORM_ONBOARDING_CERT="$TLS_DIR/postgres-platform-tenant-onboarding.crt"
readonly PLATFORM_ONBOARDING_KEY="$TLS_DIR/postgres-platform-tenant-onboarding.key"
readonly NATS_CORE_CERT="$TLS_DIR/nats-core-outbox.crt"
readonly NATS_CORE_KEY="$TLS_DIR/nats-core-outbox.key"
readonly NATS_PLATFORM_CERT="$TLS_DIR/nats-platform-consumer.crt"
readonly NATS_PLATFORM_KEY="$TLS_DIR/nats-platform-consumer.key"

check_identity() {
  local certificate="$1" private_key="$2"
  [[ -f "$certificate" && ! -L "$certificate" ]] || fail "required local certificate is missing"
  [[ -f "$private_key" && ! -L "$private_key" ]] || fail "required local private key is missing"
  [[ "$(stat -c '%u:%a' "$private_key")" == "$(id -u):600" ]] || fail "local private keys must be owned by this user with mode 0600"
  openssl x509 -in "$certificate" -noout >/dev/null 2>&1 || fail "invalid local client certificate"
  openssl pkey -in "$private_key" -noout >/dev/null 2>&1 || fail "invalid local private key"
}

for identity in \
  "$AWS_CERT:$AWS_KEY" \
  "$CORE_TENANT_CERT:$CORE_TENANT_KEY" \
  "$CORE_OUTBOX_CERT:$CORE_OUTBOX_KEY" \
  "$PLATFORM_PRODUCT_CERT:$PLATFORM_PRODUCT_KEY" \
  "$PLATFORM_ONBOARDING_CERT:$PLATFORM_ONBOARDING_KEY" \
  "$NATS_CORE_CERT:$NATS_CORE_KEY" \
  "$NATS_PLATFORM_CERT:$NATS_PLATFORM_KEY"; do
  check_identity "${identity%%:*}" "${identity#*:}"
done

caller_account="$(aws --profile "$AWS_PROFILE" --region "$AWS_REGION" sts get-caller-identity --query Account --output text)" ||
  fail "AWS Roles Anywhere identity could not be verified"
caller_arn="$(aws --profile "$AWS_PROFILE" --region "$AWS_REGION" sts get-caller-identity --query Arn --output text)" ||
  fail "AWS Roles Anywhere identity could not be verified"
[[ "$caller_account" == "$EXPECTED_ACCOUNT" ]] || fail "AWS identity is outside account ${EXPECTED_ACCOUNT}"
[[ "$caller_arn" == "arn:aws:sts::${EXPECTED_ACCOUNT}:assumed-role/${EXPECTED_AWS_ROLE}/"* ]] ||
  fail "AWS identity is not the dedicated local E2E role"
printf 'AWS_IDENTITY=verified\nAWS_ACCOUNT=%s\n' "$caller_account"

set +e
denied_result="$(aws --profile "$AWS_PROFILE" --region "$AWS_REGION" ssm get-parameter \
  --name /ensambria/production/postgres/secret-prefix \
  --query Parameter.Type --output text 2>&1)"
denied_status=$?
set -e
[[ $denied_status -ne 0 && "$denied_result" == *AccessDeniedException* ]] ||
  fail "local E2E AWS identity did not prove production SSM access is denied"
unset denied_result
printf 'AWS_SCOPE_DENIAL=verified\n'

aws_parameter_value() {
  local parameter_name="$1" decrypt="${2:-false}"
  if [[ "$decrypt" == true ]]; then
    aws --profile "$AWS_PROFILE" --region "$AWS_REGION" ssm get-parameter \
      --name "$parameter_name" --with-decryption \
      --query Parameter.Value --output text
  else
    aws --profile "$AWS_PROFILE" --region "$AWS_REGION" ssm get-parameter \
      --name "$parameter_name" \
      --query Parameter.Value --output text
  fi
}

aws_parameter_type() {
  local parameter_name="$1"
  aws --profile "$AWS_PROFILE" --region "$AWS_REGION" ssm get-parameter \
    --name "$parameter_name" \
    --query Parameter.Type --output text
}

readonly EXPECTED_SSM_PREFIX="/ensambria/staging/postgres/credentials"
ssm_prefix="$(aws_parameter_value /ensambria/staging/postgres/secret-prefix)" ||
  fail "could not read the staging PostgreSQL credential prefix"
[[ "$ssm_prefix" == "$EXPECTED_SSM_PREFIX" ]] || fail "staging PostgreSQL SSM prefix did not match the approved value"

for role in \
  core_tenancy_runtime \
  core_outbox_relay \
  platform_product_catalog_runtime \
  platform_tenant_onboarding_runtime \
  platform_commercial_policies_runtime \
  platform_saas_subscriptions_runtime; do
  parameter_type="$(aws_parameter_type "${ssm_prefix}/${role}")" ||
    fail "could not verify the type of credentials/${role}"
  [[ "$parameter_type" == "SecureString" ]] || fail "credentials/${role} is not a SecureString"
done

CORE_TENANT_CREDENTIALS="$(aws_parameter_value "${ssm_prefix}/core_tenancy_runtime" true)" ||
  fail "could not resolve CORE tenancy credentials"
CORE_OUTBOX_CREDENTIALS="$(aws_parameter_value "${ssm_prefix}/core_outbox_relay" true)" ||
  fail "could not resolve CORE Outbox credentials"
PLATFORM_PRODUCT_CREDENTIALS="$(aws_parameter_value "${ssm_prefix}/platform_product_catalog_runtime" true)" ||
  fail "could not resolve PLATFORM product catalog credentials"
PLATFORM_ONBOARDING_CREDENTIALS="$(aws_parameter_value "${ssm_prefix}/platform_tenant_onboarding_runtime" true)" ||
  fail "could not resolve PLATFORM onboarding credentials"
PLATFORM_COMMERCIAL_CREDENTIALS="$(aws_parameter_value "${ssm_prefix}/platform_commercial_policies_runtime" true)" ||
  fail "could not resolve PLATFORM commercial policies credentials"
PLATFORM_SUBSCRIPTIONS_CREDENTIALS="$(aws_parameter_value "${ssm_prefix}/platform_saas_subscriptions_runtime" true)" ||
  fail "could not resolve PLATFORM subscriptions credentials"

run_dir="$(mktemp -d "${TMPDIR:-/tmp}/ensambria-manual-staging-e2e.XXXXXX")"
chmod 0700 "$run_dir"
cleanup_preflight() { rm -rf -- "$run_dir"; }
trap cleanup_preflight EXIT INT TERM
report="$run_dir/report.txt"
readonly CA_FILE="$run_dir/ca-bundle.crt"
root_ca="$(aws_parameter_value /ensambria/staging/pki/step-ca/root-ca-pem)" ||
  fail "could not read the staging root CA"
intermediate_ca="$(aws_parameter_value /ensambria/staging/pki/step-ca/intermediate-ca-pem)" ||
  fail "could not read the staging intermediate CA"
printf '%s\n%s\n' "$root_ca" "$intermediate_ca" >"$CA_FILE"
chmod 0600 "$CA_FILE"
unset root_ca intermediate_ca

for certificate in \
  "$CORE_TENANT_CERT" "$CORE_OUTBOX_CERT" \
  "$PLATFORM_PRODUCT_CERT" "$PLATFORM_ONBOARDING_CERT" \
  "$NATS_CORE_CERT" "$NATS_PLATFORM_CERT"; do
  openssl verify -CAfile "$CA_FILE" "$certificate" >/dev/null 2>&1 ||
    fail "local client certificate is not trusted by the staging CA"
done

build_database_url() {
  local credential_json="$1" local_port="$2" certificate="$3" private_key="$4"
  printf '%s' "$credential_json" | python3 -c '
import json
import sys
from urllib.parse import quote, urlencode

credential = json.load(sys.stdin)
if credential.get("host") != "postgres.tail4eafc5.ts.net":
    raise SystemExit("unexpected PostgreSQL host")
if int(credential.get("port", 0)) != 5432:
    raise SystemExit("unexpected PostgreSQL port")
if credential.get("database") != "ensambria":
    raise SystemExit("unexpected PostgreSQL database")
if credential.get("sslmode") != "verify-full":
    raise SystemExit("PostgreSQL credentials must require verify-full")
username = quote(credential["username"], safe="")
password = quote(credential["password"], safe="")
host = credential["host"]
port, ca_file, certificate, private_key = sys.argv[1:]
parameters = urlencode({
    "sslmode": "verify-full",
    "sslrootcert": ca_file,
    "sslcert": certificate,
    "sslkey": private_key,
    "hostaddr": "127.0.0.1",
})
database = quote(credential["database"], safe="")
print(f"postgresql://{username}:{password}@{host}:{port}/{database}?{parameters}")
' "$local_port" "$CA_FILE" "$certificate" "$private_key"
}

CORE_TENANT_DATABASE_URL="$(build_database_url "$CORE_TENANT_CREDENTIALS" "$PG_LOCAL_PORT" "$CORE_TENANT_CERT" "$CORE_TENANT_KEY")" ||
  fail "could not prepare CORE tenancy connection"
CORE_OUTBOX_DATABASE_URL="$(build_database_url "$CORE_OUTBOX_CREDENTIALS" "$PG_LOCAL_PORT" "$CORE_OUTBOX_CERT" "$CORE_OUTBOX_KEY")" ||
  fail "could not prepare CORE Outbox connection"
PLATFORM_PRODUCT_DATABASE_URL="$(build_database_url "$PLATFORM_PRODUCT_CREDENTIALS" "$PG_LOCAL_PORT" "$PLATFORM_PRODUCT_CERT" "$PLATFORM_PRODUCT_KEY")" ||
  fail "could not prepare PLATFORM product catalog connection"
PLATFORM_ONBOARDING_DATABASE_URL="$(build_database_url "$PLATFORM_ONBOARDING_CREDENTIALS" "$PG_LOCAL_PORT" "$PLATFORM_ONBOARDING_CERT" "$PLATFORM_ONBOARDING_KEY")" ||
  fail "could not prepare PLATFORM onboarding connection"

credential_field() {
  jq -er "$2" <<<"$1"
}

pg_query() {
  local credential_json="$1" certificate="$2" private_key="$3" query="$4"
  local username password database
  username="$(credential_field "$credential_json" '.username')"
  password="$(credential_field "$credential_json" '.password')"
  database="$(credential_field "$credential_json" '.database')"
  PGPASSWORD="$password" PGHOST="$PG_HOST" PGHOSTADDR=127.0.0.1 \
    PGPORT="$PG_LOCAL_PORT" PGUSER="$username" PGDATABASE="$database" \
    PGSSLMODE=verify-full PGSSLROOTCERT="$CA_FILE" \
    PGSSLCERT="$certificate" PGSSLKEY="$private_key" PGCONNECT_TIMEOUT=5 \
    psql -X -v ON_ERROR_STOP=1 -Atqc "$query"
}

sql_scalar() {
  local connection="$1" query="$2"
  case "$connection" in
    core-tenant) pg_query "$CORE_TENANT_CREDENTIALS" "$CORE_TENANT_CERT" "$CORE_TENANT_KEY" "$query" ;;
    core-outbox) pg_query "$CORE_OUTBOX_CREDENTIALS" "$CORE_OUTBOX_CERT" "$CORE_OUTBOX_KEY" "$query" ;;
    platform-product) pg_query "$PLATFORM_PRODUCT_CREDENTIALS" "$PLATFORM_PRODUCT_CERT" "$PLATFORM_PRODUCT_KEY" "$query" ;;
    platform-onboarding) pg_query "$PLATFORM_ONBOARDING_CREDENTIALS" "$PLATFORM_ONBOARDING_CERT" "$PLATFORM_ONBOARDING_KEY" "$query" ;;
    *) fail "unknown database connection alias" ;;
  esac
}

tenant_sql_scalar() {
  local tenant_id="$1" query="$2"
  [[ "$tenant_id" =~ ^[0-9a-fA-F-]{36}$ ]] || fail "tenant-scoped verification requires a valid tenant UUID"
  sql_scalar platform-onboarding \
    "BEGIN; SET LOCAL app.tenant_id = '${tenant_id}'; ${query}; COMMIT"
}
core_owner_sql_scalar() {
  local tenant_id="$1" query="$2"
  [[ "$tenant_id" =~ ^[0-9a-fA-F-]{36}$ ]] || fail "core owner verification requires a valid tenant UUID"
  sql_scalar core-tenant \
    "BEGIN; SET LOCAL app.tenant_id = '${tenant_id}'; SET LOCAL app.actor_id = '${ENSAMBRIA_E2E_CREATOR_IDENTITY_ID}'; ${query}; COMMIT"
}

printf 'This creates one real tenant and Outbox event in staging, publishes to the real JetStream, and writes PLATFORM Inbox/onboarding rows. It does not apply migrations or restart any remote service.\n'
read -r -p 'Type RUN-STAGING-E2E to continue: ' confirmation
[[ "$confirmation" == "RUN-STAGING-E2E" ]] || fail "confirmation did not match; no staging records were created"

source_commit="$(git rev-parse --verify HEAD)"
worktree_dirty=false
if [[ -n "$(git status --porcelain --untracked-files=normal)" ]]; then
  worktree_dirty=true
fi

cargo build --locked \
  -p ensambria-core \
  --bin core-tenant-onboarding-e2e \
  --bin core-outbox-relay \
  -p ensambria-platform \
  --bin platform-tenant-onboarding-consumer

relay_pid=""
consumer_pid=""
tunnel_pid=""
cleanup() {
  local status=$?
  trap - EXIT INT TERM
  set +e
  for pid in "$relay_pid" "$consumer_pid" "$tunnel_pid"; do
    if [[ -n "$pid" ]] && kill -0 "$pid" 2>/dev/null; then
      kill "$pid" 2>/dev/null || true
      wait "$pid" 2>/dev/null || true
    fi
  done
  if [[ -n "${report:-}" && -f "$report" ]]; then
    printf '\nRESULT=%s\nUTC_FINISHED=%s\n' "$([[ $status -eq 0 ]] && echo PASS || echo FAIL)" "$(date -u +%FT%TZ)" >>"$report"
    mkdir -p reports/manual-staging-e2e
    local_report="reports/manual-staging-e2e/staging-e2e-$(date -u +%Y%m%dT%H%M%SZ).txt"
    cp "$report" "$local_report"
    printf 'Local report: %s\n' "$local_report"
  fi
  [[ -z "${run_dir:-}" ]] || rm -rf -- "$run_dir"
  exit "$status"
}
trap cleanup EXIT INT TERM
exec > >(tee -a "$report") 2>&1

printf 'ENSAMBRIA manual local CORE -> PLATFORM staging E2E\nSOURCE_COMMIT=%s\nWORKTREE_DIRTY=%s\nUTC_STARTED=%s\n' \
  "$source_commit" "$worktree_dirty" "$(date -u +%FT%TZ)"
printf 'STAGING_ENDPOINTS=PostgreSQL:%s:%s,NATS:%s\n' "$PG_HOST" "$PG_REMOTE_PORT" "$NATS_URL"
printf 'EXECUTION=local; remote commands limited to PostgreSQL SSH port-forward\n'

ssh -N -o BatchMode=yes -o ExitOnForwardFailure=yes -o StrictHostKeyChecking=yes \
  -o ServerAliveInterval=30 \
  -L "127.0.0.1:${PG_LOCAL_PORT}:127.0.0.1:${PG_REMOTE_PORT}" \
  "$PG_SSH_TARGET" >"$run_dir/postgres-tunnel.log" 2>&1 &
tunnel_pid=$!
tunnel_ready=false
for _ in $(seq 1 30); do
  kill -0 "$tunnel_pid" 2>/dev/null || fail "PostgreSQL SSH tunnel exited; verify local SSH access and known_hosts"
  if python3 -c 'import socket,sys; s=socket.create_connection(("127.0.0.1", int(sys.argv[1])), timeout=1); s.close()' "$PG_LOCAL_PORT" >/dev/null 2>&1; then
    tunnel_ready=true
    break
  fi
  sleep 1
done
[[ "$tunnel_ready" == true ]] || fail "PostgreSQL SSH tunnel did not become ready"

for connection in core-tenant core-outbox platform-product platform-onboarding; do
  sql_scalar "$connection" 'SELECT 1' >/dev/null || fail "PostgreSQL preflight failed for ${connection}"
  printf 'PREFLIGHT_POSTGRES_%s=ok\n' "$connection"
done

core_tenant_db="$(sql_scalar core-tenant 'SELECT current_database()')"
core_outbox_db="$(sql_scalar core-outbox 'SELECT current_database()')"
platform_product_db="$(sql_scalar platform-product 'SELECT current_database()')"
platform_onboarding_db="$(sql_scalar platform-onboarding 'SELECT current_database()')"
for dbname in "$core_tenant_db" "$core_outbox_db" "$platform_product_db" "$platform_onboarding_db"; do
  [[ "$dbname" == "ensambria" ]] || fail "database connection did not target the expected ENSAMBRIA database"
  [[ "$dbname" != *prod* && "$dbname" != *production* ]] || fail "database name looks production-like; refusing to continue"
done

platform_tables_ready="$(sql_scalar platform-onboarding \
  "SELECT to_regclass('platform_tenant_onboarding.inbox_messages') IS NOT NULL AND to_regclass('platform_tenant_onboarding.tenant_onboardings') IS NOT NULL")"
product_table_ready="$(sql_scalar platform-product \
  "SELECT to_regclass('platform_product_catalog.active_product_catalog') IS NOT NULL")"
[[ "$platform_tables_ready" == "t" && "$product_table_ready" == "t" ]] ||
  fail "matching PLATFORM migrations are not deployed; the E2E runner does not apply DDL"
printf 'PREFLIGHT_PLATFORM_MIGRATIONS=present\n'

for connection in core-tenant core-outbox platform-product platform-onboarding; do
  sql_scalar "$connection" 'SELECT 1' >/dev/null || fail "PostgreSQL connection failed after staging preflight"
done

platform_active="$(sql_scalar platform-product \
  "SELECT EXISTS (SELECT 1 FROM platform_product_catalog.active_product_catalog WHERE product_id='${ENSAMBRIA_E2E_PRODUCT_ID}' AND configuration_version=1)")"
[[ "$platform_active" == "t" ]] || fail "ENSAMBRIA_E2E_PRODUCT_ID is not active at configuration version 1 in staging"

command -v pgrep >/dev/null || fail "pgrep is required to avoid competing with another local Outbox relay"
if pgrep -af '[c]ore-outbox-relay' >/dev/null; then
  fail "a CORE Outbox relay process is already running locally"
fi
pending_before="$(sql_scalar core-outbox "SELECT count(*) FROM core_tenancy.outbox_events WHERE status IN ('pending','retry_wait') OR (status='leased' AND lease_until < clock_timestamp())")"
[[ "$pending_before" == "0" ]] || fail "CORE Outbox has pending or expired events; inspect and drain them before this test"

printf 'JETSTREAM_STREAM=ENSAMBRIA\nJETSTREAM_DURABLE=%s\nJETSTREAM_SUBJECT=ensambria.core.tenant.created.v1\n' "$JETSTREAM_DURABLE"
PLATFORM_PRODUCT_CATALOG_DATABASE_URL="$PLATFORM_PRODUCT_DATABASE_URL" \
PLATFORM_TENANT_ONBOARDING_DATABASE_URL="$PLATFORM_ONBOARDING_DATABASE_URL" \
ENSAMBRIA_NATS_TLS_CA_FILE="$CA_FILE" \
ENSAMBRIA_NATS_TLS_CLIENT_CERT_FILE="$NATS_PLATFORM_CERT" \
ENSAMBRIA_NATS_TLS_CLIENT_KEY_FILE="$NATS_PLATFORM_KEY" \
ENSAMBRIA_NATS_URL="$NATS_URL" \
PLATFORM_TENANT_ONBOARDING_DURABLE="$JETSTREAM_DURABLE" \
PLATFORM_TENANT_ONBOARDING_REQUIRE_PRECONFIGURED_DURABLE=1 \
PLATFORM_TENANT_ONBOARDING_PREFLIGHT_ONLY=1 \
RUST_LOG=info \
  "$PWD/target/debug/platform-tenant-onboarding-consumer"

wait_value() {
  local connection="$1" query="$2" expected="$3" label="$4" actual=""
  for _ in $(seq 1 90); do
    actual="$(sql_scalar "$connection" "$query")"
    [[ "$actual" == "$expected" ]] && { printf '%s=%s\n' "$label" "$actual"; return 0; }
    sleep 1
  done
  printf 'Timed out: %s expected=%s actual=%s\n' "$label" "$expected" "$actual" >&2
  return 1
}

wait_log() {
  local file="$1" needle="$2" pid="$3"
  for _ in $(seq 1 90); do
    grep -Fq "$needle" "$file" && return 0
    if ! kill -0 "$pid" 2>/dev/null; then
      printf 'Process exited before expected event: %s\n' "$needle" >&2
      if [[ -s "$file" ]]; then
        printf 'Recent child-process output (redacted):\n' >&2
        tail -n 40 "$file" |
          sed -E \
            -e 's#postgres(ql)?://[^[:space:]"]+#[REDACTED_DATABASE_URL]#g' \
            -e 's#(password|token|secret)([=:])[[:graph:]]+#\1\2[REDACTED]#Ig' >&2
      fi
      return 1
    fi
    sleep 1
  done
  printf 'Timed out waiting for expected process event: %s\n' "$needle" >&2
  return 1
}

stop_pid() {
  local pid="$1"
  [[ -n "$pid" ]] || return 0
  kill "$pid" 2>/dev/null || true
  wait "$pid" 2>/dev/null || true
}

e2e_output="$(CORE_TENANT_DATABASE_URL="$CORE_TENANT_DATABASE_URL" \
  ENSAMBRIA_E2E_PRODUCT_ID="$ENSAMBRIA_E2E_PRODUCT_ID" \
  ENSAMBRIA_E2E_CREATOR_IDENTITY_ID="$ENSAMBRIA_E2E_CREATOR_IDENTITY_ID" \
  "$PWD/target/debug/core-tenant-onboarding-e2e")"
printf '%s\n' "$e2e_output"
event_id="$(sed -n 's/^EVENT_ID=//p' <<<"$e2e_output")"
tenant_id="$(sed -n 's/^TENANT_ID=//p' <<<"$e2e_output")"
[[ "$event_id" =~ ^[0-9a-fA-F-]{36}$ && "$tenant_id" =~ ^[0-9a-fA-F-]{36}$ ]] ||
  fail "CORE E2E binary did not return valid IDs"
printf 'CORRELATION_EVENT_ID=%s\nTENANT_ID=%s\n' "$event_id" "$tenant_id"

outbox="SELECT status FROM core_tenancy.outbox_events WHERE event_id='${event_id}'"
wait_value core-outbox "$outbox" pending outbox_initial_pending
owner_permissions="$(core_owner_sql_scalar "$tenant_id" \
  "SELECT core_tenancy.has_permission('${ENSAMBRIA_E2E_CREATOR_IDENTITY_ID}','${tenant_id}','tenant.manage',NULL,NULL)")"
owner_role_count="$(core_owner_sql_scalar "$tenant_id" \
  "SELECT count(*) FROM core_tenancy.tenant_roles WHERE tenant_id='${tenant_id}' AND is_system AND code='tenant_owner'")"
owner_membership="$(core_owner_sql_scalar "$tenant_id" \
  "SELECT count(*) FROM core_tenancy.tenant_memberships WHERE tenant_id='${tenant_id}' AND identity_id='${ENSAMBRIA_E2E_CREATOR_IDENTITY_ID}' AND status='active'")"
[[ "$owner_permissions" == "t" && "$owner_role_count" == "1" && "$owner_membership" == "1" ]] ||
  fail "creator did not receive the active membership and tenant_owner system role"

ENSAMBRIA_NATS_TLS_CA_FILE="$CA_FILE" \
ENSAMBRIA_NATS_TLS_CLIENT_CERT_FILE="$NATS_CORE_CERT" \
ENSAMBRIA_NATS_TLS_CLIENT_KEY_FILE="$NATS_CORE_KEY" \
ENSAMBRIA_NATS_URL="$NATS_URL" \
CORE_OUTBOX_DATABASE_URL="$CORE_OUTBOX_DATABASE_URL" \
ENSAMBRIA_ENABLE_FAULT_INJECTION=1 \
ENSAMBRIA_TEST_PAUSE_AFTER_PUBACK_EVENT_ID="$event_id" \
CORE_OUTBOX_LEASE_SECONDS=3 \
  "$PWD/target/debug/core-outbox-relay" >"$run_dir/relay-before-crash.log" 2>&1 &
relay_pid=$!
wait_log "$run_dir/relay-before-crash.log" 'FAULT_INJECTION: paused after JetStream PubAck' "$relay_pid"
stop_pid "$relay_pid"; relay_pid=""
sleep 4
ENSAMBRIA_NATS_TLS_CA_FILE="$CA_FILE" \
ENSAMBRIA_NATS_TLS_CLIENT_CERT_FILE="$NATS_CORE_CERT" \
ENSAMBRIA_NATS_TLS_CLIENT_KEY_FILE="$NATS_CORE_KEY" \
ENSAMBRIA_NATS_URL="$NATS_URL" \
CORE_OUTBOX_DATABASE_URL="$CORE_OUTBOX_DATABASE_URL" \
RUST_LOG=info \
  "$PWD/target/debug/core-outbox-relay" >"$run_dir/relay-restarted.log" 2>&1 &
relay_pid=$!
wait_value core-outbox "$outbox" published outbox_after_relay_recovery
stop_pid "$relay_pid"; relay_pid=""

PLATFORM_PRODUCT_CATALOG_DATABASE_URL="$PLATFORM_PRODUCT_DATABASE_URL" \
PLATFORM_TENANT_ONBOARDING_DATABASE_URL="$PLATFORM_ONBOARDING_DATABASE_URL" \
ENSAMBRIA_NATS_TLS_CA_FILE="$CA_FILE" \
ENSAMBRIA_NATS_TLS_CLIENT_CERT_FILE="$NATS_PLATFORM_CERT" \
ENSAMBRIA_NATS_TLS_CLIENT_KEY_FILE="$NATS_PLATFORM_KEY" \
ENSAMBRIA_NATS_URL="$NATS_URL" \
ENSAMBRIA_ENABLE_FAULT_INJECTION=1 \
ENSAMBRIA_TEST_PAUSE_BEFORE_APPLY_EVENT_ID="$event_id" \
PLATFORM_TENANT_ONBOARDING_DURABLE="$JETSTREAM_DURABLE" \
PLATFORM_TENANT_ONBOARDING_REQUIRE_PRECONFIGURED_DURABLE=1 \
PLATFORM_JETSTREAM_ACK_WAIT_SECONDS=2 \
  "$PWD/target/debug/platform-tenant-onboarding-consumer" >"$run_dir/consumer-before-inbox.log" 2>&1 &
consumer_pid=$!
wait_log "$run_dir/consumer-before-inbox.log" 'FAULT_INJECTION: paused after JetStream delivery and before Inbox transaction' "$consumer_pid"
stop_pid "$consumer_pid"; consumer_pid=""
inbox_zero="$(tenant_sql_scalar "$tenant_id" "SELECT count(*) FROM platform_tenant_onboarding.inbox_messages WHERE event_id='${event_id}'")"
onboarding_zero="$(tenant_sql_scalar "$tenant_id" "SELECT count(*) FROM platform_tenant_onboarding.tenant_onboardings WHERE tenant_id='${tenant_id}'")"
[[ "$inbox_zero" == "0" && "$onboarding_zero" == "0" ]] || fail "unexpected PLATFORM rows before Inbox commit"

PLATFORM_PRODUCT_CATALOG_DATABASE_URL="$PLATFORM_PRODUCT_DATABASE_URL" \
PLATFORM_TENANT_ONBOARDING_DATABASE_URL="$PLATFORM_ONBOARDING_DATABASE_URL" \
ENSAMBRIA_NATS_TLS_CA_FILE="$CA_FILE" \
ENSAMBRIA_NATS_TLS_CLIENT_CERT_FILE="$NATS_PLATFORM_CERT" \
ENSAMBRIA_NATS_TLS_CLIENT_KEY_FILE="$NATS_PLATFORM_KEY" \
ENSAMBRIA_NATS_URL="$NATS_URL" \
ENSAMBRIA_ENABLE_FAULT_INJECTION=1 \
ENSAMBRIA_TEST_PAUSE_AFTER_COMMIT_EVENT_ID="$event_id" \
PLATFORM_TENANT_ONBOARDING_DURABLE="$JETSTREAM_DURABLE" \
PLATFORM_TENANT_ONBOARDING_REQUIRE_PRECONFIGURED_DURABLE=1 \
PLATFORM_JETSTREAM_ACK_WAIT_SECONDS=2 \
  "$PWD/target/debug/platform-tenant-onboarding-consumer" >"$run_dir/consumer-after-commit.log" 2>&1 &
consumer_pid=$!
wait_log "$run_dir/consumer-after-commit.log" 'FAULT_INJECTION: paused after Inbox/onboarding commit and before JetStream ACK' "$consumer_pid"
stop_pid "$consumer_pid"; consumer_pid=""
inbox_one="$(tenant_sql_scalar "$tenant_id" "SELECT count(*) FROM platform_tenant_onboarding.inbox_messages WHERE event_id='${event_id}' AND status='applied'")"
onboarding_one="$(tenant_sql_scalar "$tenant_id" "SELECT count(*) FROM platform_tenant_onboarding.tenant_onboardings WHERE tenant_id='${tenant_id}' AND source_event_id='${event_id}' AND status='onboarding_pending'")"
[[ "$inbox_one" == "1" && "$onboarding_one" == "1" ]] || fail "Inbox/onboarding transaction did not produce exactly one row"

PLATFORM_PRODUCT_CATALOG_DATABASE_URL="$PLATFORM_PRODUCT_DATABASE_URL" \
PLATFORM_TENANT_ONBOARDING_DATABASE_URL="$PLATFORM_ONBOARDING_DATABASE_URL" \
ENSAMBRIA_NATS_TLS_CA_FILE="$CA_FILE" \
ENSAMBRIA_NATS_TLS_CLIENT_CERT_FILE="$NATS_PLATFORM_CERT" \
ENSAMBRIA_NATS_TLS_CLIENT_KEY_FILE="$NATS_PLATFORM_KEY" \
ENSAMBRIA_NATS_URL="$NATS_URL" \
RUST_LOG=info \
PLATFORM_TENANT_ONBOARDING_DURABLE="$JETSTREAM_DURABLE" \
PLATFORM_TENANT_ONBOARDING_REQUIRE_PRECONFIGURED_DURABLE=1 \
PLATFORM_JETSTREAM_ACK_WAIT_SECONDS=2 \
  "$PWD/target/debug/platform-tenant-onboarding-consumer" >"$run_dir/consumer-final-redelivery.log" 2>&1 &
consumer_pid=$!
wait_log "$run_dir/consumer-final-redelivery.log" 'Duplicate' "$consumer_pid"
grep -Fq 'PLATFORM tenant event committed and ACKed' "$run_dir/consumer-final-redelivery.log" ||
  fail "duplicate delivery was not ACKed"
stop_pid "$consumer_pid"; consumer_pid=""

final_inbox="$(tenant_sql_scalar "$tenant_id" "SELECT count(*) FROM platform_tenant_onboarding.inbox_messages WHERE event_id='${event_id}' AND status='applied'")"
final_onboarding="$(tenant_sql_scalar "$tenant_id" "SELECT count(*) FROM platform_tenant_onboarding.tenant_onboardings WHERE tenant_id='${tenant_id}' AND product_id='${ENSAMBRIA_E2E_PRODUCT_ID}' AND source_event_id='${event_id}' AND status='onboarding_pending'")"
final_outbox="$(sql_scalar core-outbox "SELECT count(*) FROM core_tenancy.outbox_events WHERE event_id='${event_id}' AND status='published'")"
[[ "$final_inbox" == "1" && "$final_onboarding" == "1" && "$final_outbox" == "1" ]] ||
  fail "final Outbox/Inbox/onboarding assertions failed"
printf 'ASSERTIONS=outbox_published:1,inbox_applied:1,onboarding_pending:1\n'
printf 'FAULTS=relay_crash_after_puback,consumer_crash_before_inbox,consumer_crash_after_commit_before_ack,jetstream_redelivery\n'
printf 'PASS: local CORE -> Outbox -> staging JetStream -> PLATFORM Inbox -> onboarding; no duplicate projection.\n'
