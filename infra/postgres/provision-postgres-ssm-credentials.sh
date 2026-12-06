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
#     [--app-vm-role ensambria-staging-app-vm]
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
#   1. Updates the IAM inline policy of APP_VM_ROLE to allow ssm:GetParameter
#      and kms:Decrypt on the postgres SSM prefix.
#   2. Creates /ensambria/<env>/postgres/secret-prefix (String).
#   3. Generates a random password for each runtime role, sets it in PostgreSQL
#      via tailscale ssh root@postgres, and stores the JSON credential as a
#      SecureString in SSM.
#   4. Creates /ensambria/<env>/postgres/capacity/client-pool-max (String).
#   5. Creates /ensambria/<env>/postgres/capacity/worker-pool-max (String).
#
# SSM parameters created:
#   String         /ensambria/<env>/postgres/secret-prefix
#   SecureString   /ensambria/<env>/postgres/credentials/core_identity_auth_runtime
#   SecureString   /ensambria/<env>/postgres/credentials/core_email_worker
#   SecureString   /ensambria/<env>/postgres/credentials/core_outbox_relay
#   SecureString   /ensambria/<env>/postgres/credentials/core_migrator
#   SecureString   /ensambria/<env>/postgres/credentials/core_tenancy_runtime
#   SecureString   /ensambria/<env>/postgres/credentials/business_establishment_catalog_runtime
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

# ------------------------------------------------------------------ flags
while [[ $# -gt 0 ]]; do
    case "$1" in
        --region)       AWS_REGION="$2";    shift 2 ;;
        --env)          ENSAMBRIA_ENV="$2"; shift 2 ;;
        --pg-host)      PG_HOST="$2";       shift 2 ;;
        --pg-port)      PG_PORT="$2";       shift 2 ;;
        --pg-db)        PG_DB="$2";         shift 2 ;;
        --app-vm-role)  APP_VM_ROLE="$2";   shift 2 ;;
        -h|--help)
            sed -n '2,55p' "$0"
            exit 0
            ;;
        *) die "unknown option: $1" ;;
    esac
done

# ------------------------------------------------------------------ validation
[[ -n "$PG_HOST" ]]      || die "--pg-host / PG_HOST is required (Tailscale DNS name of the PostgreSQL VM)"
[[ -n "$APP_VM_ROLE" ]]  || die "--app-vm-role / APP_VM_ROLE is required (IAM role name of the application VM)"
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

RUNTIME_ROLES=(
    core_identity_auth_runtime
    core_email_worker
    core_outbox_relay
    core_migrator
    core_tenancy_runtime
    business_establishment_catalog_runtime
)

# ------------------------------------------------------------------ step 1: IAM policy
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

# ------------------------------------------------------------------ step 3: credential parameters
# Generate passwords on the local machine, set them in PostgreSQL over Tailscale
# SSH, and upload the JSON to SSM. Passwords never touch disk on the local machine.

WORK_DIR=$(mktemp -d /tmp/ensambria-pg-creds.XXXXXX)
chmod 0700 "$WORK_DIR"
cleanup() { rm -rf -- "$WORK_DIR"; }
trap cleanup EXIT

log "Generating passwords and setting PostgreSQL roles..."

for role in "${RUNTIME_ROLES[@]}"; do
    pw=$(openssl rand -hex 32)
    json=$(python3 -c "
import json
print(json.dumps({
    'username': '${role}',
    'password': '${pw}',
    'database': '${PG_DB}',
    'host':     '${PG_HOST}',
    'port':     ${PG_PORT},
    'sslmode':  'verify-full',
}, separators=(',', ':')))
")
    printf '%s\n' "$json" > "${WORK_DIR}/${role}.json"
    chmod 0600 "${WORK_DIR}/${role}.json"

    # Set password in PostgreSQL
    tailscale ssh "root@${PG_HOST%%.*}" \
        "sudo -u postgres psql -p ${PG_PORT} -c \"ALTER ROLE \\\"${role}\\\" PASSWORD '${pw}';\"" \
        > /dev/null 2>&1 \
        || die "failed to set password for PostgreSQL role ${role}"

    # Upload to SSM
    aws ssm put-parameter \
        --name "${CREDENTIALS_PREFIX}/${role}" \
        --value "$json" \
        --type SecureString \
        --description "PostgreSQL credentials for ${role} (${ENSAMBRIA_ENV})" \
        --overwrite \
        --region "$AWS_REGION" \
        --output json > /dev/null \
        || die "failed to create SSM parameter for ${role}"

    log "Provisioned credentials/${role}"
    unset pw json
done

# ------------------------------------------------------------------ step 4: capacity parameters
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

# ------------------------------------------------------------------ step 5: verify
log "Verifying all parameters are readable..."
aws ssm get-parameters-by-path \
    --path "$SSM_PREFIX" \
    --recursive \
    --region "$AWS_REGION" \
    --output json | python3 -c "
import json, sys
params = json.load(sys.stdin)['Parameters']
required = {
    '${SSM_PREFIX}/secret-prefix',
    '${SSM_PREFIX}/capacity/client-pool-max',
    '${SSM_PREFIX}/capacity/worker-pool-max',
$(for role in "${RUNTIME_ROLES[@]}"; do echo "    '${CREDENTIALS_PREFIX}/${role}',"; done)
}
found = {p['Name'] for p in params}
missing = required - found
if missing:
    for m in sorted(missing):
        print('MISSING:', m)
    raise SystemExit(1)
for p in sorted(params, key=lambda x: x['Name']):
    print(p['Type'].ljust(14), p['Name'])
"

printf '\nAll SSM parameters provisioned successfully.\n'
printf 'Next step: trigger the staging deploy workflow to verify end-to-end.\n'
