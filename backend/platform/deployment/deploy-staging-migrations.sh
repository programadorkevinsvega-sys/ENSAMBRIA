#!/usr/bin/env bash
set -Eeuo pipefail
umask 077

readonly service_name=ensambria-platform-migrate.service
readonly migrator_user=ensambria-core-migrator
readonly artifact_group=ensambria-core-artifacts
readonly database_client_group=ensambria-core-db-client
readonly broker_socket=/run/ensambria-postgres-ssm.sock
readonly tls_directory=/etc/ensambria/credentials/backend-core
readonly install_root=/opt/apps/ensambria/platform-migrations
readonly release_root="${install_root}/releases"
readonly current_link="${install_root}/current"

fail() {
    printf 'PLATFORM staging migration deployment failed: %s\n' "$1" >&2
    exit 1
}

[[ "$#" -eq 4 && "$(id -u)" -eq 0 ]] \
    || fail "run as root with the staging directory, commit SHA, workflow run ID and attempt"

readonly staging_directory="$1"
readonly commit_sha="$2"
readonly run_id="$3"
readonly run_attempt="$4"
[[ -d "$staging_directory" && ! -L "$staging_directory" ]] \
    || fail "staging directory is missing or invalid"
[[ "$commit_sha" =~ ^[0-9a-f]{40}$ ]] || fail "commit SHA is invalid"
[[ "$run_id" =~ ^[0-9]+$ && "$run_attempt" =~ ^[0-9]+$ ]] \
    || fail "workflow run identity is invalid"
readonly expected_staging_directory="/tmp/ensambria-platform-migrations-${run_id}-${run_attempt}"
readonly temporary_link="${install_root}/.current-${run_id}-${run_attempt}"
[[ "$staging_directory" == "$expected_staging_directory" ]] \
    || fail "staging directory does not match the workflow run identity"
[[ "$(stat -c '%U:%a' "$staging_directory")" == "ubuntu:700" ]] \
    || fail "staging directory must be owned by ubuntu with mode 0700"
[[ "$(uname -m)" == x86_64 ]] || fail "staging host architecture is not x86_64"

readonly package="${staging_directory}/platform-migrations.tar.gz"
readonly service_file="${staging_directory}/ensambria-platform-migrate.service"
[[ -s "$package" && ! -L "$package" ]] || fail "migration package is missing or invalid"
[[ -s "$service_file" && ! -L "$service_file" ]] || fail "migration service unit is missing or invalid"
grep -Fqx 'User=ensambria-core-migrator' "$service_file" \
    || fail "PLATFORM migrations must run as the restricted migrator identity"
grep -Fqx 'Environment=ENSAMBRIA_ENV=staging' "$service_file" \
    || fail "PLATFORM migration unit must be pinned to staging"
grep -Fqx 'ExecStart=/opt/apps/ensambria/platform-migrations/current/platform-migrate /opt/apps/ensambria/platform-migrations/current/migrations' \
    "$service_file" || fail "PLATFORM migration unit has an unexpected executable path"

id "$migrator_user" >/dev/null 2>&1 || fail "restricted PLATFORM migrator account is missing"
[[ "$(id -u "$migrator_user")" -ne 0 ]] || fail "PLATFORM migrator must not run as root"
groups=" $(id -Gn "$migrator_user") "
[[ "$groups" == *" ${artifact_group} "* ]] \
    || fail "PLATFORM migrator is not a member of the artifact group"
[[ "$groups" == *" ${database_client_group} "* ]] \
    || fail "PLATFORM migrator is not a member of the CORE PostgreSQL client group"
[[ -S "$broker_socket" ]] || fail "root-owned PostgreSQL SSM broker socket is unavailable"
[[ "$(stat -c '%U:%G:%a' "$broker_socket")" == "root:${artifact_group}:660" ]] \
    || fail "PostgreSQL SSM broker socket has unexpected ownership or permissions"
runuser -u "$migrator_user" -- test -w "$broker_socket" \
    || fail "restricted PLATFORM migrator cannot access the PostgreSQL SSM broker socket"
systemctl is-active --quiet ensambria-postgres-ssm.socket \
    || fail "PostgreSQL SSM broker socket is not active"

for directory in /opt/apps /opt/apps/ensambria "$install_root" "$release_root"; do
    [[ ! -L "$directory" ]] || fail "PLATFORM migration path contains a symbolic link"
    [[ ! -e "$directory" || -d "$directory" ]] \
        || fail "PLATFORM migration path contains a non-directory"
done

[[ -d "$tls_directory" && ! -L "$tls_directory" ]] \
    || fail "existing CORE migrator TLS directory is missing or invalid"
[[ "$(stat -c '%U:%G:%a' "$tls_directory")" == "root:${database_client_group}:750" ]] \
    || fail "existing CORE migrator TLS directory has unexpected ownership or permissions"
for file in ca-bundle.crt service.crt service.key; do
    path="${tls_directory}/${file}"
    [[ -s "$path" && ! -L "$path" ]] || fail "existing CORE migrator TLS file is missing or invalid"
    [[ "$(stat -c '%U:%G:%a' "$path")" == "root:${database_client_group}:640" ]] \
        || fail "existing CORE migrator TLS file has unexpected ownership or permissions"
    runuser -u "$migrator_user" -- test -r "$path" \
        || fail "restricted PLATFORM migrator cannot read its existing CORE TLS file"
done

temporary_directory="$(mktemp -d "${staging_directory}/.platform-migration.XXXXXX")"
temporary_link_created=0
trap '
    if [[ "$temporary_link_created" == 1 ]]; then
        rm -f -- "$temporary_link"
    fi
    rm -rf -- "$temporary_directory"
' EXIT
payload="${temporary_directory}/payload"
mkdir "$payload"

python3 - "$package" <<'PY'
import re
import sys
import tarfile

archive_path = sys.argv[1]
expected_files = {"SHA256SUMS", "platform-migrate"}
allowed_directories = {
    "migrations",
    "migrations/",
    "migrations/bootstrap",
    "migrations/bootstrap/",
    "migrations/product_catalog",
    "migrations/product_catalog/",
    "migrations/tenant_onboarding",
    "migrations/tenant_onboarding/",
}
bootstrap_migration = "migrations/bootstrap/00000000000000_platform_schema.sql"
domain_migration_pattern = re.compile(
    r"migrations/(product_catalog|tenant_onboarding)/[0-9]{14}_[a-z0-9_]+\.sql"
)
migration_patterns = (
    re.compile(re.escape(bootstrap_migration)),
    domain_migration_pattern,
)

try:
    with tarfile.open(archive_path, "r:gz") as archive:
        members = archive.getmembers()
        checksum_member = next(
            (member for member in members if member.name == "SHA256SUMS"),
            None,
        )
        if checksum_member is None or checksum_member.size > 256 * 1024:
            raise SystemExit("PLATFORM migration archive has an invalid checksum manifest")
        checksum_stream = archive.extractfile(checksum_member)
        if checksum_stream is None:
            raise SystemExit("PLATFORM migration archive checksum manifest is unreadable")
        checksum_lines = checksum_stream.read().decode("ascii").splitlines()
except (OSError, tarfile.TarError) as error:
    raise SystemExit(f"invalid PLATFORM migration archive: {type(error).__name__}")
except UnicodeDecodeError:
    raise SystemExit("PLATFORM migration archive checksum manifest is not ASCII")

if not members or len(members) > 1024:
    raise SystemExit("PLATFORM migration archive has an invalid member count")

names = set()
total_size = 0
checksum_paths = set()
checksum_pattern = re.compile(r"[a-f0-9]{64}  (.+)")
for member in members:
    name = member.name
    if name in names:
        raise SystemExit("PLATFORM migration archive contains duplicate paths")
    names.add(name)
    if name in expected_files:
        if not member.isfile():
            raise SystemExit("PLATFORM migration archive contains a non-file executable entry")
        expected_files.remove(name)
    elif name in allowed_directories:
        if not member.isdir():
            raise SystemExit("PLATFORM migration archive contains an invalid directory entry")
    elif any(pattern.fullmatch(name) for pattern in migration_patterns):
        if not member.isfile():
            raise SystemExit("PLATFORM migration archive contains a non-file migration entry")
    else:
        raise SystemExit("PLATFORM migration archive contains an unexpected path")

    if member.isfile():
        if member.size <= 0 or member.size > 64 * 1024 * 1024:
            raise SystemExit("PLATFORM migration archive contains an invalid file size")
        total_size += member.size

for line in checksum_lines:
    match = checksum_pattern.fullmatch(line)
    if match is None:
        raise SystemExit("PLATFORM migration checksum manifest contains an invalid line")
    path = match.group(1)
    if path == "SHA256SUMS" or path not in names or path in checksum_paths:
        raise SystemExit("PLATFORM migration checksum manifest contains an invalid path")
    checksum_paths.add(path)

if expected_files:
    raise SystemExit("PLATFORM migration archive is missing required files")
expected_checksum_paths = {
    name for name in names if name != "SHA256SUMS" and name not in allowed_directories
}
if checksum_paths != expected_checksum_paths:
    raise SystemExit("PLATFORM migration checksum manifest does not cover every file")
if total_size > 256 * 1024 * 1024:
    raise SystemExit("PLATFORM migration archive exceeds the allowed size")
if bootstrap_migration not in names:
    raise SystemExit("PLATFORM bootstrap migration is missing")
if not any(
    name.startswith("migrations/product_catalog/") and domain_migration_pattern.fullmatch(name)
    for name in names
):
    raise SystemExit("PLATFORM product catalog migrations are missing")
if not any(
    name.startswith("migrations/tenant_onboarding/") and domain_migration_pattern.fullmatch(name)
    for name in names
):
    raise SystemExit("PLATFORM tenant onboarding migrations are missing")
PY

tar -xzf "$package" --no-same-owner --no-same-permissions -C "$payload" \
    || fail "could not extract the validated PLATFORM migration package"
(cd "$payload" && sha256sum --check --strict SHA256SUMS) \
    || fail "PLATFORM migration package checksum verification failed"
[[ -x "$payload/platform-migrate" ]] || fail "PLATFORM migration binary is not executable"

readonly release_id="${commit_sha}-${run_id}-${run_attempt}"
readonly release_directory="${release_root}/${release_id}"
[[ ! -e "$release_directory" && ! -L "$release_directory" ]] \
    || fail "PLATFORM migration release already exists"
install -d -o root -g "$artifact_group" -m 0750 "$install_root" "$release_root"
install -d -o root -g "$artifact_group" -m 0750 "$release_directory"
install -o root -g "$artifact_group" -m 0550 "$payload/platform-migrate" \
    "${release_directory}/platform-migrate"
install -d -o root -g "$artifact_group" -m 0550 "${release_directory}/migrations"
cp -a --no-preserve=ownership "$payload/migrations/." "${release_directory}/migrations/"
chown -R "root:${artifact_group}" "$release_directory"
find "$release_directory" -type d -exec chmod 0550 {} +
find "$release_directory" -type f -name '*.sql' -exec chmod 0440 {} +
chmod 0550 "${release_directory}/platform-migrate"
install -o root -g root -m 0644 "$service_file" \
    "/etc/systemd/system/${service_name}"
systemctl daemon-reload

if [[ -e "$current_link" || -L "$current_link" ]]; then
    [[ -L "$current_link" ]] || fail "PLATFORM migration current path is not a symlink"
    current_release="$(readlink -f "$current_link")"
    [[ "$current_release" == "${release_root}/"* ]] \
        || fail "PLATFORM migration current symlink points outside its release directory"
fi

[[ ! -e "$temporary_link" && ! -L "$temporary_link" ]] \
    || fail "temporary PLATFORM migration symlink already exists"
ln -s "$release_directory" "$temporary_link"
temporary_link_created=1
mv -Tf "$temporary_link" "$current_link"
temporary_link_created=0

failed_unit="$(systemctl list-units --failed --all --plain --no-legend "$service_name")"
if [[ -n "$failed_unit" ]]; then
    systemctl reset-failed "$service_name" >/dev/null
fi
if ! systemctl start "$service_name"; then
    result="$(systemctl show "$service_name" --property=Result --value)"
    status="$(systemctl show "$service_name" --property=ExecMainStatus --value)"
    printf 'PLATFORM_MIGRATION=failed\nPLATFORM_MIGRATION_RESULT=%s\nPLATFORM_MIGRATION_EXIT_STATUS=%s\n' \
        "$result" "$status" >&2
    exit 1
fi

result="$(systemctl show "$service_name" --property=Result --value)"
status="$(systemctl show "$service_name" --property=ExecMainStatus --value)"
[[ "$result" == success && "$status" == 0 ]] \
    || fail "PLATFORM migration service did not report a successful exit"
printf 'PLATFORM_MIGRATION=applied\nPLATFORM_MIGRATION_SHA=%s\n' "$commit_sha"
