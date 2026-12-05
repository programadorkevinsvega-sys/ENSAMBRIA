import subprocess
import unittest
from pathlib import Path


class CoreStagingDeploymentScriptTests(unittest.TestCase):
    def setUp(self):
        repository_root = Path(__file__).resolve().parents[1]
        self.script_path = repository_root / "backend/core/deployment/deploy-staging.sh"
        self.script_source = self.script_path.read_text(encoding="utf-8")

    def test_bash_syntax(self):
        result = subprocess.run(
            ["bash", "-n", str(self.script_path)],
            capture_output=True,
            check=False,
            text=True,
        )

        self.assertEqual(result.returncode, 0, result.stderr)

    def test_all_core_units_use_aws_identity_and_isolate_database_credentials(self):
        deployment = Path(__file__).resolve().parents[1] / "backend/core/deployment"
        business_deployment = Path(__file__).resolve().parents[1] / "backend/business/deployment"
        units = [
            (deployment / "ensambria-core.service").read_text(encoding="utf-8"),
            (deployment / "ensambria-core-migrate.service").read_text(encoding="utf-8"),
            (deployment / "ensambria-core-email-worker.service").read_text(encoding="utf-8"),
            (business_deployment / "ensambria-business.service").read_text(encoding="utf-8"),
            (business_deployment / "ensambria-business-migrate.service").read_text(encoding="utf-8"),
        ]

        self.assertIn("ensambria-core-email-worker.service", self.script_source)
        self.assertIn("core-email-worker", self.script_source)
        for service in units:
            self.assertIn("EnvironmentFile=/etc/apps/ensambria/core/.env", service)
            self.assertIn("Environment=AWS_PROFILE=ensambria-staging", service)
            self.assertIn("Environment=AWS_CONFIG_FILE=/etc/ensambria/aws/config", service)
            self.assertIn("Environment=AWS_REGION=us-east-1", service)
            self.assertIn("Environment=ENSAMBRIA_ENV=staging", service)
            self.assertIn("SupplementaryGroups=ensambria-core-artifacts ensambria-aws", service)
            self.assertIn("UnsetEnvironment=DATABASE_URL", service)
            self.assertIn("MIGRATIONS_DATABASE_URL", service)
            self.assertIn("BUSINESS_DATABASE_URL", service)
            self.assertIn("CORE_TENANCY_DATABASE_URL", service)
            self.assertIn("CORE_EMAIL_WORKER_DATABASE_URL", service)
            self.assertIn("CORE_OUTBOX_DATABASE_URL", service)

        self.assertIn("CORE_SMTP_PASSWORD", units[0])
        self.assertIn("CORE_SMTP_PASSWORD", units[1])
        self.assertNotIn("email-worker.env", self.script_source)
        self.assertNotIn('systemctl enable "$email_worker_service_name"', self.script_source)

    def test_business_health_uses_configured_non_conflicting_listener(self):
        self.assertIn('BUSINESS_HTTP_LISTEN_ADDRESS', self.script_source)
        self.assertIn('business_health_url', self.script_source)
        self.assertIn('report_business_migration_failure', self.script_source)
        self.assertNotIn('127.0.0.1:8080/health', self.script_source)
        self.assertIn('127.0.0.1:${business_address##*:}', self.script_source)

    def test_deployment_normalizes_all_runtime_listeners(self):
        self.assertIn('CORE_HEALTH_LISTEN_ADDRESS": "127.0.0.1:22080', self.script_source)
        self.assertIn('CORE_METRICS_LISTEN_ADDRESS": "127.0.0.1:22090', self.script_source)
        self.assertIn('BUSINESS_HTTP_LISTEN_ADDRESS": "127.0.0.1:22100', self.script_source)
        for occupied_port in ("8080", "18080", "19090", "3000", "3001", "3002", "3003", "3005", "3006", "50051", "50052", "50053", "50054", "50055", "50056", "50059"):
            self.assertNotIn(f'127.0.0.1:{occupied_port}', self.script_source)

    def test_release_validation_lock_immutability_and_rollback_guards(self):
        self.assertIn("flock -n 9", self.script_source)
        self.assertIn('temporary_link="${install_root}/.current-$"', self.script_source)
        self.assertIn('rollback_available=false', self.script_source)
        self.assertIn('No rollback-compatible previous release exists', self.script_source)
        self.assertIn('[[ -x "$previous_release/core" && -x "$previous_release/core-email-worker" && -x "$previous_release/business" ]]', self.script_source)
        self.assertIn("validate_staging_package.py", self.script_source)
        self.assertIn("deployment artifact validation failed before host changes", self.script_source)
        self.assertIn("sha256sum --check --strict SHA256SUMS", self.script_source)
        self.assertIn('[[ -s "$payload/$binary" && -x "$payload/$binary" ]]', self.script_source)
        self.assertIn('chmod 0550 "$release_directory"', self.script_source)
        self.assertIn('systemctl is-active --quiet "$business_service_name" || return 1', self.script_source)
        self.assertIn('ExecStart=/opt/apps/ensambria/current/business', self.script_source)

    def test_postgres_settings_are_loaded_from_parameter_store_not_env(self):
        required_start = self.script_source.index("for required_variable in ")
        required_end = self.script_source.index("health_address=", required_start)
        required_block = self.script_source[required_start:required_end]
        forbidden_start = self.script_source.index("for forbidden_variable in ")
        forbidden_end = self.script_source.index("health_address=", forbidden_start)
        forbidden_block = self.script_source[forbidden_start:forbidden_end]

        for name in (
            "POSTGRES_SECRET_ID", "AWS_PROFILE", "DATABASE_URL",
            "MIGRATIONS_DATABASE_URL", "BUSINESS_DATABASE_URL",
            "CORE_TENANCY_DATABASE_URL", "CORE_EMAIL_WORKER_DATABASE_URL",
        ):
            self.assertNotIn(name, required_block)
            self.assertIn(name, forbidden_block)

        self.assertIn('"/ensambria/staging/postgres/credentials/${role}"', self.script_source)
        self.assertIn('"/ensambria/staging/postgres/capacity/${capacity}"', self.script_source)
        self.assertIn('--with-decryption', self.script_source)
        self.assertIn('[[ "$account" == "SecureString" ]]', self.script_source)
        self.assertIn('[[ "$account" == "String" ]]', self.script_source)
        self.assertIn('AWS_CONFIG_FILE="$destination_config"', self.script_source)

    def test_service_accounts_use_existing_rolesanywhere_identity_without_access_keys(self):
        self.assertIn('readonly aws_group=ensambria-aws', self.script_source)
        self.assertIn('usermod -aG "$aws_group" "$user"', self.script_source)
        self.assertIn('prepare_aws_runtime_identity', self.script_source)
        self.assertIn('/root/.aws/config', self.script_source)
        self.assertIn('/etc/ensambria/aws/config', self.script_source)
        self.assertIn('/etc/ensambria/credentials/app-principal/service.key', self.script_source)
        self.assertIn('os.chmod(path, mode)', self.script_source)
        self.assertIn('/usr/local/bin/aws_signing_helper', self.script_source)
        self.assertNotIn('AWS_ACCESS_KEY_ID', self.script_source)

    def test_etc_apps_parent_permissions_are_reconciled_safely(self):
        self.assertIn("normalize_directory /etc/apps ubuntu 750", self.script_source)
        self.assertNotIn("normalize_directory /etc/apps/ensambria", self.script_source)

        normalizer = self.script_source.split("normalize_directory() {", 1)[1].split("\n}\n", 1)[0]
        self.assertIn('chown "root:${group}" -- "$directory"', normalizer)
        self.assertIn('chmod "$mode" -- "$directory"', normalizer)
        self.assertIn('[[ -L "$directory" ]]', normalizer)
        self.assertNotRegex(normalizer, r"\bchown\b[^\n]*\s-R\b")
        self.assertIn("found ${actual}; expected root:${group}:${mode}", self.script_source)

    def test_embedded_python_syntax(self):
        markers = [
            ('python3 - "$environment_file" <<\'PY'\n', '\nPY\n'),
            ('python3 - "$source_config" "$destination_config" "$aws_group" <<\'PY'\n', '\nPY\n'),
        ]
        for start_marker, end_marker in markers:
            start = self.script_source.index(start_marker) + len(start_marker)
            end = self.script_source.index(end_marker, start)
            python_source = self.script_source[start:end]
            try:
                compile(python_source, str(self.script_path), "exec")
            except SyntaxError as error:
                self.fail(f"embedded deployment Python is invalid: {error}")



if __name__ == "__main__":
    unittest.main()
