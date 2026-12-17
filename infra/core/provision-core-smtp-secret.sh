#!/usr/bin/env bash
set -Eeuo pipefail
umask 077

AWS_REGION="${AWS_REGION:-us-east-1}"
ENSAMBRIA_ENV="${ENSAMBRIA_ENV:-staging}"
APP_VM_ROLE="${APP_VM_ROLE:-}"

usage() {
    cat <<'USAGE'
Create/update the CORE email SMTP secret and grant the existing app-principal
IAM role read access to that one secret. --app-vm-role accepts the exact role ARN
from /root/.aws/config or the corresponding IAM role name.

Usage:
  AWS_PROFILE=<admin-profile> bash infra/core/provision-core-smtp-secret.sh \
    --app-vm-role <app-principal-role-arn> [--region us-east-1] [--env staging]

The script prompts for SMTP fields; the password is entered without echo.
The administrative caller needs Secrets Manager create/describe/put permissions,
iam:GetRole and iam:PutRolePolicy for the target role, and sts:GetCallerIdentity.
For an existing secret encrypted with a customer-managed KMS key, it also needs
kms:DescribeKey, kms:GenerateDataKey and kms:Decrypt on that key; its key policy
must permit those operations through Secrets Manager.
It never accepts secret values as command-line arguments or writes them to .env.
USAGE
}

die() { printf 'CORE SMTP secret provisioning failed: %s\n' "$1" >&2; exit 1; }

while [[ $# -gt 0 ]]; do
    case "$1" in
        --app-vm-role) APP_VM_ROLE="$2"; shift 2 ;;
        --region) AWS_REGION="$2"; shift 2 ;;
        --env) ENSAMBRIA_ENV="$2"; shift 2 ;;
        -h|--help) usage; exit 0 ;;
        *) die "unknown argument: $1" ;;
    esac
done

[[ -n "$APP_VM_ROLE" ]] || die "--app-vm-role is required"
[[ "$ENSAMBRIA_ENV" =~ ^[a-zA-Z0-9][a-zA-Z0-9_.-]{0,31}$ ]] || die "environment name is invalid"
[[ "$AWS_REGION" =~ ^[a-z0-9-]+$ ]] || die "AWS region is invalid"
command -v aws >/dev/null || die "AWS CLI v2 is required"
command -v python3 >/dev/null || die "python3 is required"

account="$(aws sts get-caller-identity --region "$AWS_REGION" --query Account --output text)" \
    || die "AWS caller identity could not be verified"
[[ "$account" == "939529920494" ]] || die "AWS account is not the ENSAMBRIA account"

if [[ "$APP_VM_ROLE" == arn:aws:iam::939529920494:role/* ]]; then
    APP_VM_ROLE_NAME="${APP_VM_ROLE##*/}"
else
    APP_VM_ROLE_NAME="$APP_VM_ROLE"
fi
[[ "$APP_VM_ROLE_NAME" =~ ^[A-Za-z0-9+=,.@_-]{1,64}$ ]] \
    || die "--app-vm-role must be an IAM role name or its exact ENSAMBRIA account role ARN"
APP_VM_ROLE_ARN="$(aws iam get-role --role-name "$APP_VM_ROLE_NAME" \
    --region "$AWS_REGION" --query Role.Arn --output text)" \
    || die "the app-principal IAM role could not be resolved"
[[ "$APP_VM_ROLE_ARN" == arn:aws:iam::939529920494:role/* ]] \
    || die "the target role is not in the ENSAMBRIA AWS account"
if [[ "$APP_VM_ROLE" == arn:aws:iam::*:role/* && "$APP_VM_ROLE_ARN" != "$APP_VM_ROLE" ]]; then
    die "the supplied role ARN does not match the IAM role returned by AWS"
fi

secret_name="ensambria/${ENSAMBRIA_ENV}/core/email/smtp"
policy_name="ensambria-${ENSAMBRIA_ENV}-core-email-worker-smtp-read"
temporary_directory="$(mktemp -d)"
trap 'rm -rf -- "$temporary_directory"' EXIT
secret_file="$temporary_directory/smtp-secret.json"
policy_file="$temporary_directory/smtp-policy.json"

python3 - "$secret_file" <<'PY'
import getpass
import io
import json
import os
import re
import sys
from email.utils import parseaddr

target = sys.argv[1]
tty_fd = os.open("/dev/tty", os.O_RDWR | os.O_NOCTTY)
tty = io.TextIOWrapper(io.FileIO(tty_fd, "w+"), encoding="utf-8")

def prompt(label):
    tty.write(label)
    tty.flush()
    value = tty.readline()
    if value == "":
        raise EOFError("TTY input ended")
    return value.rstrip("\r\n")

host = prompt("SMTP host [smtp.resend.com]: ").strip() or "smtp.resend.com"
port_text = prompt("SMTP port [587]: ").strip() or "587"
username = prompt("SMTP username [resend]: ").strip() or "resend"
sender = prompt("Verified sender address: ").strip()
password = getpass.getpass("Resend SMTP/API key (hidden): ")

if not re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9.-]{0,252}", host):
    raise SystemExit("SMTP host is invalid")
try:
    port = int(port_text)
except ValueError:
    raise SystemExit("SMTP port must be an integer")
if not 1 <= port <= 65535:
    raise SystemExit("SMTP port must be in the range 1-65535")
if not username or not password or "replace_with" in password.casefold():
    raise SystemExit("SMTP username/password is empty or unresolved")
address = parseaddr(sender)[1]
if not address or "@" not in address or address.startswith("@") or address.endswith("@"):
    raise SystemExit("Verified sender address is invalid")
if any("replace_with" in value.casefold() for value in (host, username, sender)):
    raise SystemExit("SMTP configuration contains an unresolved placeholder")

document = {
    "host": host,
    "port": port,
    "username": username,
    "password": password,
    "from": sender,
}
fd = os.open(target, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
with os.fdopen(fd, "w", encoding="utf-8") as output:
    json.dump(document, output, separators=(",", ":"))
    output.write("\n")
PY

if secret_arn="$(aws secretsmanager describe-secret \
    --secret-id "$secret_name" --region "$AWS_REGION" \
    --query ARN --output text 2>/dev/null)" && [[ -n "$secret_arn" && "$secret_arn" != "None" ]]; then
    aws secretsmanager put-secret-value \
        --secret-id "$secret_name" \
        --secret-string "file://$secret_file" \
        --region "$AWS_REGION" >/dev/null \
        || die "existing SMTP secret could not be updated"
else
    secret_arn="$(aws secretsmanager create-secret \
        --name "$secret_name" \
        --description "ENSAMBRIA CORE email worker SMTP configuration for $ENSAMBRIA_ENV" \
        --secret-string "file://$secret_file" \
        --region "$AWS_REGION" \
        --query ARN --output text)" \
        || die "SMTP secret could not be created"
fi

secret_description="$(aws secretsmanager describe-secret \
    --secret-id "$secret_name" --region "$AWS_REGION" --output json)" \
    || die "SMTP secret metadata could not be read"
secret_arn="$(python3 -c 'import json,sys; print(json.load(sys.stdin)["ARN"])' <<< "$secret_description")"
kms_key_id="$(python3 -c 'import json,sys; print(json.load(sys.stdin).get("KmsKeyId") or "")' <<< "$secret_description")"
kms_key_arn=""
if [[ -n "$kms_key_id" ]]; then
    key_metadata="$(aws kms describe-key --key-id "$kms_key_id" --region "$AWS_REGION" \
        --query KeyMetadata --output json)" \
        || die "the SMTP secret KMS key metadata could not be inspected"
    key_manager="$(python3 -c 'import json,sys; print(json.load(sys.stdin)["KeyManager"])' <<< "$key_metadata")"
    if [[ "$key_manager" == "CUSTOMER" ]]; then
        kms_key_arn="$(python3 -c 'import json,sys; print(json.load(sys.stdin)["Arn"])' <<< "$key_metadata")"
    fi
fi

python3 - "$secret_arn" "$account" "$AWS_REGION" "$ENSAMBRIA_ENV" "$kms_key_arn" > "$policy_file" <<'PY'
import json
import sys

secret_arn, account, region, environment, kms_key_arn = sys.argv[1:]
expected_prefix = (
    f"arn:aws:secretsmanager:{region}:{account}:secret:"
    f"ensambria/{environment}/core/email/smtp-"
)
if not secret_arn.startswith(expected_prefix) or len(secret_arn) <= len(expected_prefix):
    raise SystemExit("AWS returned an unexpected SMTP secret ARN")
statements = [{
    "Sid": "ReadCoreEmailWorkerSmtpSecret",
    "Effect": "Allow",
    "Action": ["secretsmanager:GetSecretValue"],
    "Resource": secret_arn,
}]
if kms_key_arn:
    statements.append({
        "Sid": "DecryptCoreEmailWorkerSmtpSecret",
        "Effect": "Allow",
        "Action": ["kms:Decrypt"],
        "Resource": kms_key_arn,
        "Condition": {
            "StringEquals": {
                "kms:ViaService": f"secretsmanager.{region}.amazonaws.com",
                "kms:EncryptionContext:SecretARN": secret_arn,
            }
        },
    })
print(json.dumps({"Version": "2012-10-17", "Statement": statements}))
PY

aws iam put-role-policy \
    --role-name "$APP_VM_ROLE_NAME" \
    --policy-name "$policy_name" \
    --policy-document "file://$policy_file" \
    --region "$AWS_REGION" >/dev/null \
    || die "the least-privilege SMTP secret read policy could not be attached to $APP_VM_ROLE"

printf 'SMTP secret provisioned: %s\n' "$secret_name"
printf 'IAM policy attached to app-principal role: %s / %s\n' "$APP_VM_ROLE_ARN" "$policy_name"
printf 'Runtime access is restricted by the broker to UID ensambria-core-email-worker.\n'
