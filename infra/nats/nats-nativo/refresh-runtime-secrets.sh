#!/usr/bin/env bash
set -euo pipefail
umask 077

die() { printf 'nats-secret-refresh: %s\n' "$1" >&2; exit 1; }
[[ $(id -u) -eq 0 ]] || die 'must run as root'
command -v aws >/dev/null 2>&1 || die 'AWS CLI v2 is required'
AWS_PROFILE=${NATS_AWS_PROFILE:-ensambria-staging-nats}
NATS_DIR=/etc/ensambria/nats
CREDENTIALS_DIR=/etc/ensambria/credentials/nats

for group in nats nats-exporter node-exporter process-exporter nats-tls; do
  getent group "$group" >/dev/null || die "system group is missing: $group"
done
install -d -o root -g root -m 0755 /etc/ensambria
install -d -o root -g root -m 0755 "$NATS_DIR"
install -d -o root -g nats-tls -m 0750 "$CREDENTIALS_DIR"

validate_authorization_file() {
  local file=$1 deny_count user_count
  grep -Eq '^[[:space:]]*authorization[[:space:]]*[{:]' "$file" || die 'NATS authorization block is missing'
  grep -Eq '^[[:space:]]*default_permissions[[:space:]]*[{:]' "$file" || die 'default deny permissions are required'
  grep -Eq '^[[:space:]]*users[[:space:]]*:' "$file" || die 'at least one mTLS-mapped workload user is required'
  grep -Eq '^[[:space:]]*publish[[:space:]]*[{:]' "$file" || die 'explicit publish scopes are required'
  grep -Eq '^[[:space:]]*subscribe[[:space:]]*[{:]' "$file" || die 'explicit subscribe scopes are required'
  deny_count=$(grep -Eic 'deny:[[:space:]]*\[[[:space:]]*">"[[:space:]]*\]' "$file" || true)
  [[ "$deny_count" -ge 2 ]] || die 'default publish and subscribe must both deny all subjects'
  user_count=$(grep -Eic '^[[:space:]]*user:' "$file" || true)
  [[ "$user_count" -ge 1 ]] || die 'at least one workload identity is required'
  if grep -Eiq 'allow:[[:space:]]*\[[[:space:]]*">"[[:space:]]*\]' "$file"; then
    die 'unrestricted publish/subscribe permissions are not accepted'
  fi
}

fetch_secret() {
  local secret_name=$1 destination=$2 group=$3 temp_file
  temp_file=$(mktemp "${destination}.XXXXXX")
  if ! AWS_PROFILE="$AWS_PROFILE" aws secretsmanager get-secret-value \
    --secret-id "$secret_name" --query SecretString --output text > "$temp_file"; then
    die "could not fetch required secret: $secret_name"
  fi
  [[ -s "$temp_file" ]] || die "required secret is empty: $secret_name"
  if [[ "$destination" == "$NATS_DIR/authorization.conf" ]]; then
    validate_authorization_file "$temp_file"
  fi
  chown "root:$group" "$temp_file"
  chmod 0640 "$temp_file"
  mv -f "$temp_file" "$destination"
}

fetch_secret ensambria/staging/nats/authorization-runtime-v1 "$NATS_DIR/authorization.conf" nats
fetch_secret ensambria/staging/nats/exporter-auth-runtime-v1 "$CREDENTIALS_DIR/exporter-auth.env" nats-exporter
fetch_secret ensambria/staging/nats/node-exporter-auth-runtime-v1 "$CREDENTIALS_DIR/node-exporter-auth.env" node-exporter
fetch_secret ensambria/staging/nats/process-exporter-auth-runtime-v1 "$CREDENTIALS_DIR/process-exporter-auth.env" process-exporter

for pair in \
  'NATS_EXPORTER_HTTP_USER|NATS_EXPORTER_HTTP_BCRYPT_PASSWORD|exporter-auth.env' \
  'NATS_NODE_EXPORTER_HTTP_USER|NATS_NODE_EXPORTER_HTTP_BCRYPT_PASSWORD|node-exporter-auth.env' \
  'NATS_PROCESS_EXPORTER_HTTP_USER|NATS_PROCESS_EXPORTER_HTTP_BCRYPT_PASSWORD|process-exporter-auth.env'; do
  IFS='|' read -r user_key hash_key file <<< "$pair"
  file="$CREDENTIALS_DIR/$file"
  user_value=$(sed -n "s/^${user_key}=//p" "$file")
  hash_value=$(sed -n "s/^${hash_key}=//p" "$file")
  [[ "$user_value" =~ ^[A-Za-z0-9._-]{1,64}$ ]] || die 'invalid exporter authentication username'
  [[ "$hash_value" =~ ^\$2a\$[0-9]{2}\$[./A-Za-z0-9]{53}$ ]] || die 'invalid exporter bcrypt hash'
done
validate_authorization_file "$NATS_DIR/authorization.conf"
printf 'NATS runtime authorization and exporter hashes refreshed from Secrets Manager.\n'
