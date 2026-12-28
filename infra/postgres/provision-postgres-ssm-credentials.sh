#!/usr/bin/env bash
# provision-postgres-ssm-credentials.sh
#
# Creates or updates all AWS SSM Parameter Store entries required by the
# ENSAMBRIA PostgreSQL credential broker (ensambria-postgres-ssm.py).
#
# Run this script once after the PostgreSQL installer has provisioned the
# runtime roles, and again whenever credentials need to be bootstrapped from
# scratch (e.g. after account migration or full reprovisioning).
#
# The rotate-postgres-login-secrets.sh script handles ongoing rotation of
# the SecureString parameters; it requires them to exist first.
#
# Prerequisites:
#   - AWS CLI v2 with a profile that can call ssm:PutParameter and kms:Decrypt
#     on the target prefix, and iam:PutRolePolicy on the app-vm role.
#   - Tailscale SSH access to the PostgreSQL VM (tailscale ssh root@postgres).
#   - The PostgreSQL runtime roles must already exist (created by the installer).
#
# Usage:
#   AWS_PROFILE=<admin-profile> bash provision-postgres-ssm-credentials.sh \
#     [--region us-east-1] \
#     [--env staging] \
#     [--pg-host postgres.tail4eafc5.ts.net] \
#     [--pg-port 5432] \
#     [--pg-db ensambria] \
#     [--app-vm-role ensambria-staging-app-vm] \
#     [--credentials-only --roles role1,role2]
#
# For a targeted credential update without touching IAM or shared capacity
# parameters, pass both --credentials-only and an explicit --roles allowlist.
# This still changes the password of each selected PostgreSQL role.
#
# Environment variables (all override their corresponding flag):
#   AWS_REGION          AWS region (default: us-east-1)
#   ENSAMBRIA_ENV       Environment name (default: staging)
#   PG_HOST             PostgreSQL Tailscale DNS hostname
#   PG_PORT             PostgreSQL port (default: 5432)
#   PG_DB               Application database name (default: ensambria)
#   APP_VM_ROLE         IAM role name for the application VM
#
# What this script does:
#   Default mode updates the IAM policy, shared SSM prefix/capacity parameters,
#   and credentials for the existing runtime-role allowlist.
#   --credentials-only skips IAM and shared parameter updates and changes only
#   the explicitly selected PostgreSQL role credentials.
#
# SSM parameters created:
#   String         /ensambria/<env>/postgres/secret-prefix
#   SecureString   /ensambria/<env>/postgres/credentials/core_identity_auth_runtime
#   SecureString   /ensambria/<env>/postgres/credentials/core_email_worker
#   SecureString   /ensambria/<env>/postgres/credentials/core_outbox_relay
#   SecureString   /ensambria/<env>/postgres/credentials/core_migrator
#   SecureString   /ensambria/<env>/postgres/credentials/core_tenancy_runtime
#   SecureString   /ensambria/<env>/postgres/credentials/business_establishment_catalog_runtime
#   SecureString   /ensambria/<env>/postgres/credentials/platform_product_catalog_runtime
#   SecureString   /ensambria/<env>/postgres/credentials/platform_tenant_onboarding_runtime
#   SecureString   /ensambria/<env>/postgres/credentials/platform_commercial_policies_runtime
#   SecureString   /ensambria/<env>/postgres/credentials/platform_saas_subscriptions_runtime
#   String         /ensambria/<env>/postgres/capacity/client-pool-max
#   String         /ensambria/<env>/postgres/capacity/worker-pool-max
#
# Existing parameters are overwritten (--overwrite). Existing passwords in
# PostgreSQL are replaced. Run rotate-postgres-login-secrets.sh for ongoing
# rotation.

set -Eeuo pipefail

die()  { printf 'provision-postgres-ssm-credentials failed: %s\n' "$1" >&2; exit 1; }
log()  { printf '  • %s\n' "$*"; }

# ------------------------------------------------------------------ defaults
AWS_REGION="${AWS_REGION:-us-east-1}"
ENSAMBRIA_ENV="${ENSAMBRIA_ENV:-staging}"
PG_HOST="${PG_HOST:-}"
PG_PORT="${PG_PORT:-5432}"
PG_DB="${PG_DB:-ensambria}"
APP_VM_ROLE="${APP_VM_ROLE:-}"
CLIENT_POOL_MAX="${CLIENT_POOL_MAX:-20}"
WORKER_POOL_MAX="${WORKER_POOL_MAX:-5}"
CREDENTIALS_ONLY=false
ROLE_LIST=""

# ------------------------------------------------------------------ flags
while [[ $# -gt 0 ]]; do
    case "$1" in
        --region)       AWS_REGION="$2";    shift 2 ;;
        --env)          ENSAMBRIA_ENV="$2"; shift 2 ;;
        --pg-host)      PG_HOST="$2";       shift 2 ;;
        --pg-port)      PG_PORT="$2";       shift 2 ;;
        --pg-db)        PG_DB="$2";         shift 2 ;;
        --app-vm-role)  APP_VM_ROLE="$2";   shift 2 ;;
        --roles)        ROLE_LIST="$2";   shift 2 ;;
        --credentials-only) CREDENTIALS_ONLY=true; shift ;;
        -h|--help)
            sed -n '2,55p' "$0"
            exit 0
            ;;
        *) die "unknown option: $1" ;;
    esac
done

# ------------------------------------------------------------------ validation
[[ -n "$PG_HOST" ]]      || die "--pg-host / PG_HOST is required (Tailscale DNS name of the PostgreSQL VM)"
if [[ "$CREDENTIALS_ONLY" != true ]]; then
    [[ -n "$APP_VM_ROLE" ]] || die "--app-vm-role / APP_VM_ROLE is required in default mode"
else
    [[ -n "$ROLE_LIST" ]] || die "--credentials-only requires an explicit --roles allowlist"
fi
[[ "$ENSAMBRIA_ENV" =~ ^[a-zA-Z0-9][a-zA-Z0-9_.-]{0,31}$ ]] || die "environment name is invalid"
[[ "$PG_PORT" =~ ^[0-9]+$ ]] && (( PG_PORT >= 1 && PG_PORT <= 65535 )) || die "PG_PORT must be 1-65535"
[[ "$CLIENT_POOL_MAX" =~ ^[0-9]+$ ]] && (( CLIENT_POOL_MAX >= 1 )) || die "CLIENT_POOL_MAX must be a positive integer"
[[ "$WORKER_POOL_MAX" =~ ^[0-9]+$ ]]  && (( WORKER_POOL_MAX >= 1 ))  || die "WORKER_POOL_MAX must be a positive integer"

command -v aws          >/dev/null || die "AWS CLI v2 is not installed"
command -v tailscale    >/dev/null || die "Tailscale CLI is not installed"
command -v openssl      >/dev/null || die "openssl is not installed"

aws sts get-caller-identity --region "$AWS_REGION" --output json >/dev/null \
    || die "AWS credentials are unavailable — authenticate before running this script"

SSM_PREFIX="/ensambria/${ENSAMBRIA_ENV}/postgres"
CREDENTIALS_PREFIX="${SSM_PREFIX}/credentials"
ACCOUNT_ID=$(aws sts get-caller-identity --query Account --output text --region "$AWS_REGION")
[[ "$ACCOUNT_ID" == "939529920494" ]] || die "AWS caller is not in the ENSAMBRIA account"

DEFAULT_RUNTIME_ROLES=(
    core_identity_auth_runtime
    core_email_worker
    core_outbox_relay
    core_migrator
    core_tenancy_runtime
    business_establishment_catalog_runtime
    platform_product_catalog_runtime
    platform_tenant_onboarding_runtime
    platform_commercial_policies_runtime
    platform_saas_subscriptions_runtime
)
ALLOWED_RUNTIME_ROLES=(
    "${DEFAULT_RUNTIME_ROLES[@]}"
)
if [[ "$CREDENTIALS_ONLY" == true ]]; then
    [[ -n "$ROLE_LIST" ]] || die "--credentials-only requires --roles"
    IFS=',' read -r -a RUNTIME_ROLES <<< "$ROLE_LIST"
else
    [[ -z "$ROLE_LIST" ]] || die "--roles is supported only with --credentials-only"
    RUNTIME_ROLES=("${DEFAULT_RUNTIME_ROLES[@]}")
fi
(( ${#RUNTIME_ROLES[@]} > 0 )) || die "at least one runtime role must be selected"
declare -A SELECTED_ROLES=()
for role in "${RUNTIME_ROLES[@]}"; do
    [[ " ${ALLOWED_RUNTIME_ROLES[*]} " == *" ${role} "* ]] || die "runtime role is not in the allowlist: ${role}"
    [[ -z "${SELECTED_ROLES[$role]:-}" ]] || die "runtime role is listed more than once: ${role}"
    SELECTED_ROLES["$role"]=1
done

# ------------------------------------------------------------------ step 1: IAM policy
if [[ "$CREDENTIALS_ONLY" != true ]]; then
log "Updating IAM inline policy on ${APP_VM_ROLE}..."

EXISTING_POLICY=$(aws iam get-role-policy \
    --role-name "$APP_VM_ROLE" \
    --policy-name ensambria-staging-secrets \
    --region "$AWS_REGION" \
    --output json 2>/dev/null | python3 -c "
import json, sys
doc = json.load(sys.stdin)
print(json.dumps(doc['PolicyDocument']))
" 2>/dev/null || echo "{}")

NEW_POLICY=$(python3 - "$EXISTING_POLICY" "$ACCOUNT_ID" "$AWS_REGION" "$SSM_PREFIX" << 'PY'
import json, sys

existing = json.loads(sys.argv[1])
account  = sys.argv[2]
region   = sys.argv[3]
prefix   = sys.argv[4]

statements = existing.get("Statement", [])

# Remove any previous postgres statements so we can replace them cleanly
statements = [
    s for s in statements
    if s.get("Sid") not in {"ReadPostgresParams", "DecryptPostgresSecureStrings"}
]

statements += [
    {
        "Sid": "ReadPostgresParams",
        "Effect": "Allow",
        "Action": "ssm:GetParameter",
        "Resource": [
            f"arn:aws:ssm:{region}:{account}:parameter{prefix}/secret-prefix",
            f"arn:aws:ssm:{region}:{account}:parameter{prefix}/credentials/*",
            f"arn:aws:ssm:{region}:{account}:parameter{prefix}/capacity/*",
        ],
    },
    {
        "Sid": "DecryptPostgresSecureStrings",
        "Effect": "Allow",
        "Action": "kms:Decrypt",
        "Resource": f"arn:aws:kms:{region}:{account}:key/*",
        "Condition": {
            "StringEquals": {
                "kms:ViaService": f"ssm.{region}.amazonaws.com"
            },
            "StringLike": {
                "kms:EncryptionContext:PARAMETER_ARN":
                    f"arn:aws:ssm:{region}:{account}:parameter{prefix}/*"
            },
        },
    },
]

doc = {"Version": "2012-10-17", "Statement": statements}
print(json.dumps(doc))
PY
)

aws iam put-role-policy \
    --role-name "$APP_VM_ROLE" \
    --policy-name ensambria-staging-secrets \
    --region "$AWS_REGION" \
    --policy-document "$NEW_POLICY" \
    || die "failed to update IAM policy on ${APP_VM_ROLE}"
log "IAM policy updated."

# ------------------------------------------------------------------ step 2: secret-prefix
log "Creating ${SSM_PREFIX}/secret-prefix..."
aws ssm put-parameter \
    --name "${SSM_PREFIX}/secret-prefix" \
    --value "${CREDENTIALS_PREFIX}" \
    --type String \
    --description "Installer-managed prefix for PostgreSQL role credentials (${ENSAMBRIA_ENV})" \
    --overwrite \
    --region "$AWS_REGION" \
    --output json > /dev/null
log "Created ${SSM_PREFIX}/secret-prefix → ${CREDENTIALS_PREFIX}"
fi

# ------------------------------------------------------------------ step 3: credential parameters
# Generate credentials in memory, set them through psql's stdin, and stage the
# SSM request only in a mode-0600 tmpfs file so passwords are not command
# arguments or written to persistent storage.
log "Generating credentials for selected PostgreSQL roles..."
[[ "$(stat -f -c %T /dev/shm)" == "tmpfs" ]] || die "/dev/shm must be a tmpfs for credential-only provisioning"
WORK_DIR=$(mktemp -d /dev/shm/ensambria-pg-creds.XXXXXX)
chmod 0700 "$WORK_DIR"
cleanup() { rm -rf -- "$WORK_DIR"; }
trap cleanup EXIT
MODULE_SHARED_PASSWORD=$(openssl rand -hex 32)

module_runtime_role() {
    case "$1" in
        core_identity_auth_runtime|core_tenancy_runtime|business_establishment_catalog_runtime|platform_product_catalog_runtime|platform_tenant_onboarding_runtime|platform_commercial_policies_runtime|platform_saas_subscriptions_runtime)
            return 0
            ;;
        *)
            return 1
            ;;
    esac
}

for role in "${RUNTIME_ROLES[@]}"; do
    parameter_name="${CREDENTIALS_PREFIX}/${role}"
    if [[ "$CREDENTIALS_ONLY" == true ]]; then
        parameter_count=$(aws ssm describe-parameters \
            --parameter-filters "Key=Name,Values=${parameter_name}" \
            --query 'length(Parameters)' \
            --output text \
            --region "$AWS_REGION") || die "could not check credentials/${role} before provisioning"
        if [[ "$parameter_count" != "0" ]]; then
            parameter_type=$(aws ssm get-parameter \
                --name "$parameter_name" \
                --query 'Parameter.Type' \
                --output text \
                --region "$AWS_REGION") || die "could not verify existing credentials/${role}"
            [[ "$parameter_type" == "SecureString" ]] || die "existing credentials/${role} is not a SecureString"
            log "Retaining existing SecureString credentials/${role}; no password was changed."
            continue
        fi

        role_login=$(tailscale ssh "root@${PG_HOST%%.*}" \
            "sudo -u postgres psql -X -p ${PG_PORT} -Atqc \"SELECT rolcanlogin FROM pg_catalog.pg_roles WHERE rolname='${role}'\"" \
            2>/dev/null) || die "could not verify PostgreSQL role ${role}"
        [[ "$role_login" == "t" ]] || die "PostgreSQL role ${role} is missing or cannot log in"
    fi

    if module_runtime_role "$role"; then
        pw="$MODULE_SHARED_PASSWORD"
    else
        pw=$(openssl rand -hex 32)
    fi
    credential_json=$(python3 -c '
import json
import sys

role, database, host, port = sys.argv[1:]
password = sys.stdin.read().strip()
if not password:
    raise SystemExit("generated password is empty")
print(json.dumps({
    "username": role,
    "password": password,
    "database": database,
    "host": host,
    "port": int(port),
    "sslmode": "verify-full",
}, separators=(",", ":")))
    ' "$role" "$PG_DB" "$PG_HOST" "$PG_PORT" <<<"$pw"
    ) || die "failed to prepare credential for PostgreSQL role ${role}"

    printf '\\password %s\n%s\n%s\n' "$role" "$pw" "$pw" |
        tailscale ssh "root@${PG_HOST%%.*}" \
            "sudo -u postgres psql -X -v ON_ERROR_STOP=1 -p ${PG_PORT}" \
            >/dev/null 2>&1 \
        || die "failed to set password for PostgreSQL role ${role}"

    parameter_request=$(python3 -c '
import json
import sys

name, environment = sys.argv[1:]
credential = json.load(sys.stdin)
username = credential["username"]
print(json.dumps({
    "Name": name,
    "Value": json.dumps(credential, separators=(",", ":")),
    "Type": "SecureString",
    "Description": f"PostgreSQL credentials for {username} ({environment})",
    "Overwrite": True,
}, separators=(",", ":")))
    ' "$CREDENTIALS_PREFIX/$role" "$ENSAMBRIA_ENV" <<<"$credential_json"
    ) || die "failed to prepare SSM request for PostgreSQL role ${role}"

    request_file="$WORK_DIR/${role}.json"
    printf '%s' "$parameter_request" > "$request_file"
    chmod 0600 "$request_file"
    aws ssm put-parameter \
            --cli-input-json "file://${request_file}" \
            --region "$AWS_REGION" \
            --output json >/dev/null \
        || die "failed to create SSM parameter for ${role}"

    log "Provisioned credentials/${role}"
    rm -f -- "$request_file"
    unset pw credential_json parameter_request request_file
done
unset MODULE_SHARED_PASSWORD

# ------------------------------------------------------------------ step 4: capacity parameters
if [[ "$CREDENTIALS_ONLY" != true ]]; then
log "Creating capacity parameters..."
aws ssm put-parameter \
    --name "${SSM_PREFIX}/capacity/client-pool-max" \
    --value "$CLIENT_POOL_MAX" \
    --type String \
    --description "Max PostgreSQL client pool connections (${ENSAMBRIA_ENV})" \
    --overwrite \
    --region "$AWS_REGION" \
    --output json > /dev/null
log "Created capacity/client-pool-max → ${CLIENT_POOL_MAX}"

aws ssm put-parameter \
    --name "${SSM_PREFIX}/capacity/worker-pool-max" \
    --value "$WORKER_POOL_MAX" \
    --type String \
    --description "Max PostgreSQL worker pool connections (${ENSAMBRIA_ENV})" \
    --overwrite \
    --region "$AWS_REGION" \
    --output json > /dev/null
log "Created capacity/worker-pool-max → ${WORKER_POOL_MAX}"
fi

# ------------------------------------------------------------------ step 5: verify
log "Verifying selected credentials without displaying values..."
for role in "${RUNTIME_ROLES[@]}"; do
    parameter_type=$(aws ssm get-parameter \
        --name "${CREDENTIALS_PREFIX}/${role}" \
        --query 'Parameter.Type' \
        --output text \
        --region "$AWS_REGION") || die "could not verify credentials/${role}"
    [[ "$parameter_type" == "SecureString" ]] || die "credentials/${role} is not a SecureString"
    printf 'SecureString    %s\n' "${CREDENTIALS_PREFIX}/${role}"
done

printf '\nSelected PostgreSQL credentials provisioned and verified.\n'
