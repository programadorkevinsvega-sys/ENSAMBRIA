import importlib.util
import subprocess
import unittest
from pathlib import Path
from unittest.mock import patch


class CoreStagingDeploymentScriptTests(unittest.TestCase):
    def setUp(self):
        repository_root = Path(__file__).resolve().parents[1]
        self.script_path = repository_root / "backend/core/deployment/deploy-staging.sh"
        self.script_source = self.script_path.read_text(encoding="utf-8")
        self.helper_path = repository_root / "backend/core/deployment/ensambria-postgres-ssm.py"
        self.helper_source = self.helper_path.read_text(encoding="utf-8")
        self.postgres_installer_path = (
            repository_root / "infra/postgres/install_all-2_postgres_pgbouncer_backup.sh"
        )
        self.postgres_installer_source = self.postgres_installer_path.read_text(encoding="utf-8")
        helper_spec = importlib.util.spec_from_file_location(
            "ensambria_postgres_ssm", self.helper_path
        )
        self.helper_module = importlib.util.module_from_spec(helper_spec)
        helper_spec.loader.exec_module(self.helper_module)

    def test_bash_syntax(self):
        result = subprocess.run(
            ["bash", "-n", str(self.script_path)],
            capture_output=True,
            check=False,
            text=True,
        )

        self.assertEqual(result.returncode, 0, result.stderr)

    def test_all_core_units_use_scoped_ssm_broker_and_isolate_database_credentials(self):
        deployment = Path(__file__).resolve().parents[1] / "backend/core/deployment"
        business_deployment = Path(__file__).resolve().parents[1] / "backend/business/deployment"
        units = {
            "core": (deployment / "ensambria-core.service").read_text(encoding="utf-8"),
            "core_migrate": (deployment / "ensambria-core-migrate.service").read_text(encoding="utf-8"),
            "email_worker": (deployment / "ensambria-core-email-worker.service").read_text(encoding="utf-8"),
            "business": (business_deployment / "ensambria-business.service").read_text(encoding="utf-8"),
            "business_migrate": (business_deployment / "ensambria-business-migrate.service").read_text(encoding="utf-8"),
        }
        expected_groups = {
            "core": "SupplementaryGroups=ensambria-core-artifacts ensambria-core-db-client",
            "email_worker": "SupplementaryGroups=ensambria-core-artifacts ensambria-core-db-client",
            "core_migrate": "SupplementaryGroups=ensambria-core-artifacts ensambria-core-db-client ensambria-business-db-client",
            "business": "SupplementaryGroups=ensambria-core-artifacts ensambria-business-db-client",
            "business_migrate": "SupplementaryGroups=ensambria-core-artifacts ensambria-core-db-client ensambria-business-db-client",
        }
        for name, service in units.items():
            self.assertIn("EnvironmentFile=/etc/apps/ensambria/core/.env", service)
            if name == "email_worker":
                unset_line = next(line for line in service.splitlines() if line.startswith("UnsetEnvironment="))
                self.assertNotIn("CORE_EMAIL_PROVIDER", unset_line)
                self.assertIn("Environment=RUST_LOG=info", service)
            else:
                unset_line = next(line for line in service.splitlines() if line.startswith("UnsetEnvironment="))
                self.assertIn("CORE_EMAIL_PROVIDER", unset_line)
            self.assertIn("Environment=ENSAMBRIA_ENV=staging", service)
            self.assertIn(expected_groups[name], service)
            self.assertNotIn("AWS_PROFILE=", service)
            self.assertNotIn("AWS_CONFIG_FILE=", service)
            self.assertNotIn("AWS_REGION=", service)
            self.assertNotIn("ensambria-aws", service)
            for variable in (
                "POSTGRES_SECRET_ID", "DATABASE_URL", "MIGRATIONS_DATABASE_URL",
                "BUSINESS_DATABASE_URL", "CORE_TENANCY_DATABASE_URL",
                "CORE_EMAIL_WORKER_DATABASE_URL", "CORE_OUTBOX_DATABASE_URL",
                "TLS_CA_BUNDLE", "TLS_CERT", "TLS_KEY",
                "CORE_SMTP_ALLOW_INSECURE",
                "CORE_EMAIL_RESEND_API_KEY", "CORE_EMAIL_RESEND_FROM_ADDRESS",
            ):
                self.assertIn(variable, service)

        self.assertIn("CORE_SMTP_PASSWORD", units["core"])
        self.assertIn("CORE_SMTP_PASSWORD", units["core_migrate"])
        for unit in units.values():
            self.assertIn("CORE_SMTP_ALLOW_INSECURE", unit)
        self.assertNotIn("CORE_SMTP_ALLOW_INSECURE=", self.script_source)
        self.assertNotIn("email-worker.env", self.script_source)
        self.assertNotIn('systemctl enable "$email_worker_service_name"', self.script_source)

    def test_environment_reload_clears_start_limits_before_restarting_services(self):
        unit_path = (
            Path(__file__).resolve().parents[1]
            / "backend/core/deployment/ensambria-env-reload.service"
        )
        unit_source = unit_path.read_text(encoding="utf-8")
        reset_line = (
            "ExecStartPre=/bin/systemctl reset-failed "
            "ensambria-core.service ensambria-core-email-worker.service "
            "ensambria-business.service"
        )
        self.assertIn(reset_line, unit_source)
        self.assertIn(
            "ExecStart=/bin/systemctl restart "
            "ensambria-core.service ensambria-core-email-worker.service ensambria-business.service",
            unit_source,
        )
        self.assertLess(unit_source.index("ExecStartPre="), unit_source.index("ExecStart="))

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
        forbidden_start = self.script_source.index("for forbidden_variable in ", required_start)
        required_block = self.script_source[required_start:forbidden_start]
        forbidden_end = self.script_source.index("health_address=", forbidden_start)
        forbidden_block = self.script_source[forbidden_start:forbidden_end]

        for name in (
            "POSTGRES_SECRET_ID", "AWS_PROFILE", "DATABASE_URL",
            "MIGRATIONS_DATABASE_URL", "BUSINESS_DATABASE_URL",
            "CORE_TENANCY_DATABASE_URL", "CORE_EMAIL_WORKER_DATABASE_URL",
            "TLS_CA_BUNDLE", "TLS_CERT", "TLS_KEY",
        ):
            self.assertNotIn(name, required_block)
            self.assertIn(name, forbidden_block)

        # The SSM prefix and accepted role path must remain synchronized with
        # the PostgreSQL installer instead of drifting into parallel config.
        self.assertIn(
            'APP_SECRET_PREFIX="${APP_SECRET_PREFIX:-$(ssm_value postgres/secret-prefix 1)}"',
            self.postgres_installer_source,
        )
        self.assertIn(
            '[[ "$APP_SECRET_PREFIX" == "${AWS_SSM_PREFIX%/}/postgres/credentials" ]]',
            self.postgres_installer_source,
        )
        self.assertIn(
            'prefix_parameter_name = postgres_secret_prefix_parameter_name(environment)',
            self.helper_source,
        )
        self.assertIn(
            'expected_prefix = f"{postgres_root}/credentials"',
            self.helper_source,
        )
        self.assertIn(
            "postgres_secret_prefix_parameter_name(environment)",
            self.helper_source,
        )
        self.assertIn(
            "postgres_role_parameter_name(environment, prefix, name)",
            self.helper_source,
        )
        self.assertIn('"--with-decryption"', self.helper_source)
        self.assertIn('"SecureString"', self.helper_source)
        self.assertIn('f"/ensambria/{environment}/postgres/capacity/{name}"', self.helper_source)
        self.assertIn("client-pool-max", self.helper_source)
        self.assertIn("worker-pool-max", self.helper_source)
        self.assertNotIn("/ensambria/staging/postgres/credentials/", self.helper_source)

        self.assertEqual(
            self.helper_module.postgres_secret_prefix_parameter_name("staging"),
            "/ensambria/staging/postgres/secret-prefix",
        )
        self.assertEqual(
            self.helper_module.postgres_role_parameter_name(
                "staging",
                "/ensambria/staging/postgres/credentials",
                "core_migrator",
            ),
            "/ensambria/staging/postgres/credentials/core_migrator",
        )
        self.assertEqual(
            self.helper_module.postgres_role_parameter_name(
                "staging",
                "/ensambria/staging/postgres/credentials",
                "business_establishment_catalog_runtime",
            ),
            "/ensambria/staging/postgres/credentials/business_establishment_catalog_runtime",
        )
        for invalid_prefix in (
            "/ensambria/production/postgres/credentials",
            "/ensambria/staging/postgres",
            "/ensambria/staging/postgres/role-credentials",
            "/ensambria/staging/postgres/credentials/../shared",
            "/ensambria/staging/postgresql/credentials",
            "/ensambria/staging/postgres/credentials/",
        ):
            with self.subTest(prefix=invalid_prefix):
                with self.assertRaises(self.helper_module.BrokerError):
                    self.helper_module.postgres_role_parameter_name(
                        "staging", invalid_prefix, "core_migrator"
                    )
        with self.assertRaises(self.helper_module.BrokerError):
            self.helper_module.postgres_role_parameter_name(
                "staging", "/ensambria/staging/postgres/roles", "invalid-role"
            )

        self.assertIn('/usr/local/sbin/ensambria-postgres-ssm', self.script_source)
        self.assertIn('ensambria-postgres-ssm.socket', self.script_source)
        self.assertIn('POSTGRES_SECRET_ID', self.script_source)
        self.assertIn('"TLS_CA_BUNDLE", "TLS_CERT", "TLS_KEY"', self.script_source)
        self.assertIn('secret or PostgreSQL setting must not remain in CORE .env', self.script_source)

    def test_selected_email_provider_secret_is_checked_through_uid_scoped_broker_before_migrations(self):
        required_start = self.script_source.index("for required_variable in ")
        forbidden_start = self.script_source.index("for forbidden_variable in ", required_start)
        required_block = self.script_source[required_start:forbidden_start]
        forbidden_end = self.script_source.index("health_address=", forbidden_start)
        forbidden_block = self.script_source[forbidden_start:forbidden_end]
        for variable in (
            "CORE_SMTP_HOST",
            "CORE_SMTP_PORT",
            "CORE_SMTP_USERNAME",
            "CORE_SMTP_PASSWORD",
            "CORE_SMTP_FROM",
            "CORE_SMTP_ALLOW_INSECURE",
            "CORE_EMAIL_RESEND_API_KEY",
            "CORE_EMAIL_RESEND_FROM_ADDRESS",
        ):
            with self.subTest(variable=variable):
                self.assertNotIn(variable, required_block)
                self.assertIn(variable, forbidden_block)

        preflight = self.script_source.index('if ! runuser -u "$email_worker_user"')
        first_migration = self.script_source.index('systemctl start "$migration_service_name"')
        self.assertLess(preflight, first_migration)
        self.assertIn('env ENSAMBRIA_ENV=staging', self.script_source)
        self.assertIn('--check-email-config', self.script_source)
        self.assertIn('CORE_EMAIL_PROVIDER', self.script_source)
        self.assertIn('[[ "$email_provider" == smtp || "$email_provider" == resend ]]', self.script_source)
        self.assertIn('provider_secret_name="ensambria/staging/core/email/${email_provider}"', self.script_source)
        self.assertIn("No CORE/BUSINESS migrations or application runtime services were started", self.script_source)
        self.assertNotIn('EnvironmentFile=$environment_file', self.script_source)

        worker_source = (
            Path(__file__).resolve().parents[1]
            / "backend/core/src/bin/core-email-worker.rs"
        ).read_text(encoding="utf-8")
        self.assertIn('--check-email-config', worker_source)
        self.assertIn("EmailProvider::parse", worker_source)
        self.assertIn("resolve_core_smtp_secret", worker_source)
        self.assertIn("resolve_core_resend_secret", worker_source)
        self.assertIn("serde_json::from_str", worker_source)
        self.assertNotIn("SmtpEmailDelivery::from_env()", worker_source)

        service_source = (
            Path(__file__).resolve().parents[1]
            / "backend/core-identity-auth/src/identity_authentication/service.rs"
        ).read_text(encoding="utf-8")
        self.assertNotIn("required_smtp_value", service_source)
        self.assertNotIn("CORE_SMTP_PASSWORD", service_source)

    def test_broker_limits_email_provider_secrets_to_dedicated_email_worker_identity(self):
        self.assertEqual(
            self.helper_module.SECRET_ACCESS,
            {"ensambria-core-email-worker": {"smtp", "resend"}},
        )
        self.assertNotIn("core_email_worker", self.helper_module.ROLE_ACCESS["ensambria-core"])
        self.assertEqual(
            self.helper_module.ROLE_ACCESS["ensambria-core-email-worker"],
            {"core_email_worker"},
        )
        secret_json = (
            '{"host":"smtp.resend.com","port":587,"username":"resend",'
            '"password":"test-key","from":"no-reply@example.test"}'
        )
        with patch.object(self.helper_module, "aws_cli", return_value={
            "Name": "ensambria/staging/core/email/smtp",
            "SecretString": secret_json,
        }) as aws_call:
            self.assertEqual(self.helper_module.get_smtp_secret("staging"), secret_json)
            aws_call.assert_called_once_with(
                "secretsmanager", "get-secret-value", "--secret-id",
                "ensambria/staging/core/email/smtp",
            )

        with patch.object(self.helper_module, "get_smtp_secret", return_value=secret_json) as fetch:
            with self.assertRaises(self.helper_module.BrokerError):
                self.helper_module.handle_request(
                    "ensambria-core", "secret", "staging", "smtp"
                )
            fetch.assert_not_called()
            self.assertEqual(
                self.helper_module.handle_request(
                    "ensambria-core-email-worker", "secret", "staging", "smtp"
                ),
                secret_json,
            )
            fetch.assert_called_once_with("staging")

        resend_secret_json = (
            '{"api_key":"re_test_sending_key","from":"no-reply@example.test"}'
        )
        with patch.object(self.helper_module, "aws_cli", return_value={
            "Name": "ensambria/staging/core/email/resend",
            "SecretString": resend_secret_json,
        }) as aws_call:
            self.assertEqual(self.helper_module.get_resend_secret("staging"), resend_secret_json)
            aws_call.assert_called_once_with(
                "secretsmanager", "get-secret-value", "--secret-id",
                "ensambria/staging/core/email/resend",
            )

        with patch.object(self.helper_module, "get_resend_secret", return_value=resend_secret_json) as fetch:
            with self.assertRaises(self.helper_module.BrokerError):
                self.helper_module.handle_request(
                    "ensambria-core", "secret", "staging", "resend"
                )
            fetch.assert_not_called()
            self.assertEqual(
                self.helper_module.handle_request(
                    "ensambria-core-email-worker", "secret", "staging", "resend"
                ),
                resend_secret_json,
            )
            fetch.assert_called_once_with("staging")

    def test_resend_secret_rejects_wrong_schema_invalid_key_and_invalid_sender(self):
        invalid_values = [
            '{"api_key":"re_test_key","from":"no-reply@example.test","extra":"x"}',
            '{"api_key":"REPLACE_WITH_KEY","from":"no-reply@example.test"}',
            '{"api_key":"re_test_key\\nInjected","from":"no-reply@example.test"}',
            '{"api_key":"","from":"no-reply@example.test"}',
            '{"api_key":"re_test_key","from":"not-an-email-address"}',
        ]
        for invalid in invalid_values:
            with self.subTest(secret=invalid):
                with patch.object(self.helper_module, "aws_cli", return_value={
                    "Name": "ensambria/staging/core/email/resend",
                    "SecretString": invalid,
                }):
                    with self.assertRaises(self.helper_module.BrokerError):
                        self.helper_module.get_resend_secret("staging")

    def test_smtp_secret_rejects_wrong_schema_and_unresolved_placeholders(self):
        invalid_values = [
            '{"host":"REPLACE_WITH_HOST","port":587,"username":"resend",'
            '"password":"test-key","from":"no-reply@example.test"}',
            '{"host":"smtp.resend.com","port":587,"username":"resend",'
            '"password":"REPLACE_WITH_KEY","from":"no-reply@example.test"}',
            '{"host":"smtp.resend.com","port":0,"username":"resend",'
            '"password":"test-key","from":"no-reply@example.test"}',
            '{"host":"https://smtp.resend.com","port":587,"username":"resend",'
            '"password":"test-key","from":"no-reply@example.test"}',
            '{"host":"smtp.resend.com","port":587,"username":"resend",'
            '"password":"test-key","from":"no-reply@example.test","extra":"x"}',
        ]
        for invalid in invalid_values:
            with self.subTest(secret=invalid):
                with patch.object(self.helper_module, "aws_cli", return_value={
                    "Name": "ensambria/staging/core/email/smtp",
                    "SecretString": invalid,
                }):
                    with self.assertRaises(self.helper_module.BrokerError):
                        self.helper_module.get_smtp_secret("staging")

    def test_smtp_secret_provisioner_uses_hidden_password_prompt_and_exact_iam_resource(self):
        provisioner = (
            Path(__file__).resolve().parents[1]
            / "infra/core/provision-core-smtp-secret.sh"
        ).read_text(encoding="utf-8")
        self.assertIn("getpass.getpass", provisioner)
        self.assertIn('os.open("/dev/tty"', provisioner)
        self.assertIn("io.TextIOWrapper", provisioner)
        self.assertNotIn("input(", provisioner)
        self.assertIn("secretsmanager:GetSecretValue", provisioner)
        self.assertIn("ReadCoreEmailWorkerSmtpSecret", provisioner)
        self.assertIn("core/email/smtp", provisioner)
        self.assertIn('"Resource": secret_arn', provisioner)
        self.assertIn('"kms:ViaService"', provisioner)
        self.assertIn('"kms:EncryptionContext:SecretARN"', provisioner)
        self.assertIn('APP_VM_ROLE', provisioner)
        self.assertIn('aws iam get-role --role-name "$APP_VM_ROLE_NAME"', provisioner)
        self.assertIn('APP_VM_ROLE_ARN', provisioner)
        self.assertIn('the supplied role ARN does not match the IAM role returned by AWS', provisioner)
        self.assertIn("secretsmanager create-secret", provisioner)
        self.assertIn('"password": password', provisioner)
        self.assertNotIn('"Resource": "*"', provisioner)
        self.assertNotIn("CORE_SMTP_PASSWORD=", provisioner)
        self.assertNotIn("CORE_EMAIL_RESEND_API_KEY=", provisioner)

    def test_resend_secret_provisioner_uses_hidden_api_key_prompt_and_exact_iam_resource(self):
        provisioner = (
            Path(__file__).resolve().parents[1]
            / "infra/core/provision-core-resend-secret.sh"
        ).read_text(encoding="utf-8")
        self.assertIn("getpass.getpass", provisioner)
        self.assertIn('os.open("/dev/tty"', provisioner)
        self.assertIn("Resend sending API key (hidden)", provisioner)
        self.assertIn("ensambria/${ENSAMBRIA_ENV}/core/email/resend", provisioner)
        self.assertIn("ReadCoreEmailWorkerResendSecret", provisioner)
        self.assertIn("secretsmanager:GetSecretValue", provisioner)
        self.assertIn('"Resource": secret_arn', provisioner)
        self.assertIn('"kms:ViaService"', provisioner)
        self.assertIn('"kms:EncryptionContext:SecretARN"', provisioner)
        self.assertIn("aws iam get-role --role-name", provisioner)
        self.assertNotIn('"Resource": "*"', provisioner)
        self.assertNotIn("CORE_EMAIL_RESEND_API_KEY=", provisioner)

    def test_service_accounts_use_scoped_root_broker_and_backend_postgres_tls_permissions(self):
        self.assertIn('/root/.aws/config', self.script_source)
        self.assertIn('/etc/ensambria/credentials/app-principal/service.key', self.script_source)
        self.assertIn("root:root:600", self.script_source)
        self.assertIn('readonly core_db_client_group=ensambria-core-db-client', self.script_source)
        self.assertIn('readonly business_db_client_group=ensambria-business-db-client', self.script_source)
        self.assertIn('prepare_postgres_tls_clients', self.script_source)
        # app-principal remains root-only for its private key; PostgreSQL uses the
        # existing backend-specific credential directories already present on the VM.
        self.assertIn('/etc/ensambria/credentials/app-principal', self.script_source)
        self.assertIn('local core_directory=/etc/ensambria/credentials/backend-core', self.script_source)
        self.assertIn('local business_directory=/etc/ensambria/credentials/backend-business', self.script_source)
        self.assertIn('prepare_backend_postgres_tls_client "$core_directory" "$core_db_client_group"', self.script_source)
        self.assertIn('prepare_backend_postgres_tls_client "$business_directory" "$business_db_client_group"', self.script_source)
        self.assertIn('usermod -aG "$core_db_client_group" "$email_worker_user"', self.script_source)
        self.assertIn('for user in "$service_user" "$email_worker_user" "$migrator_user"; do', self.script_source)
        self.assertIn('chmod 0750 -- "$directory"', self.script_source)
        self.assertIn('chmod 0640 -- "$path"', self.script_source)
        self.assertIn('for file in ca-bundle.crt service.crt service.key', self.script_source)
        self.assertIn('usermod -aG "$core_db_client_group" "$migrator_user"', self.script_source)
        self.assertIn('usermod -aG "$business_db_client_group" "$migrator_user"', self.script_source)
        # The app-principal private key remains root:root:0600.
        self.assertIn('"root:root:600"', self.script_source)
        self.assertNotIn('chmod 0640 -- "$private_key"', self.script_source)
        tls_fn = self.script_source.split("prepare_postgres_tls_clients() {", 1)[1].split("\n}\n", 1)[0]
        self.assertIn('cannot traverse BUSINESS PostgreSQL TLS directory', tls_fn)
        self.assertIn('cannot read BUSINESS PostgreSQL TLS file', tls_fn)
        self.assertIn('for file in ca-bundle.crt service.crt', tls_fn)
        self.assertIn('"root:root:600"', self.script_source)
        # Broker is socket-activated; sudo is incompatible with NoNewPrivileges=true.
        self.assertIn("prepare_postgres_ssm_socket", self.script_source)
        self.assertIn("ensambria-core-email-worker", self.script_source)
        self.assertIn("SECRET_ACCESS", self.helper_source)
        self.assertIn("ensambria-postgres-ssm.socket", self.script_source)
        self.assertIn('ensambria-postgres-ssm@.service', self.script_source)
        self.assertIn("AF_UNIX", self.script_source)
        self.assertNotIn("visudo", self.script_source)
        self.assertNotIn("NOPASSWD: /usr/local/sbin/ensambria-postgres-ssm", self.script_source)
        self.assertNotIn("ALL=(root)", self.script_source)
        # Broker source must use SO_PEERCRED for authorization (no SUDO_USER)
        self.assertIn("SO_PEERCRED", self.helper_source)
        self.assertIn("peer_uid", self.helper_source)
        self.assertNotIn("SUDO_USER", self.helper_source)
        self.assertIn('AWS_CONFIG_FILE = "/root/.aws/config"', self.helper_source)
        self.assertIn("core_migrator", self.helper_source)
        self.assertIn("business_establishment_catalog_runtime", self.helper_source)
        self.assertNotIn("usermod -aG \"$aws_group\"", self.script_source)
        self.assertNotIn("AWS_ACCESS_KEY_ID", self.script_source)
        self.assertNotIn("AWS_ACCESS_KEY_ID", self.helper_source)

    def test_etc_apps_parent_permissions_are_reconciled_safely(self):
        self.assertIn("normalize_directory /etc/apps ubuntu 750", self.script_source)
        self.assertNotIn("normalize_directory /etc/apps/ensambria", self.script_source)

        normalizer = self.script_source.split("normalize_directory() {", 1)[1].split("\n}\n", 1)[0]
        self.assertIn('chown "root:${group}" -- "$directory"', normalizer)
        self.assertIn('chmod "$mode" -- "$directory"', normalizer)
        self.assertIn('[[ -L "$directory" ]]', normalizer)
        self.assertNotRegex(normalizer, r"\bchown\b[^\n]*\s-R\b")
        self.assertIn("found ${actual}; expected root:${group}:${mode}", self.script_source)

    def test_documentation_validation_runs_for_mixed_pull_requests(self):
        workflow_path = (
            Path(__file__).resolve().parents[1]
            / ".github/workflows/repository-quality.yml"
        )
        workflow_source = workflow_path.read_text(encoding="utf-8")
        self.assertIn(
            "if: needs.changes.outputs.markdown_files != ''",
            workflow_source,
        )
        docs_job_start = workflow_source.index("  documentation-validation:")
        docs_job_end = workflow_source.index("\n  ", docs_job_start + 4)
        self.assertNotIn(
            "if: needs.changes.outputs.docs_only == 'true'",
            workflow_source[docs_job_start:docs_job_end],
        )

    def test_embedded_python_syntax(self):
        markers = [
            ("python3 - \"$environment_file\" <<'PY'\n", "\nPY\n"),
            ("python3 - \"$source_config\" <<'PY'\n", "\nPY\n"),
        ]
        for start_marker, end_marker in markers:
            start = self.script_source.index(start_marker) + len(start_marker)
            end = self.script_source.index(end_marker, start)
            python_source = self.script_source[start:end]
            try:
                compile(python_source, str(self.script_path), "exec")
            except SyntaxError as error:
                self.fail(f"embedded deployment Python is invalid: {error}")

        try:
            compile(self.helper_source, str(self.helper_path), "exec")
        except SyntaxError as error:
            self.fail(f"PostgreSQL SSM broker Python is invalid: {error}")

        provisioner_path = (
            Path(__file__).resolve().parents[1]
            / "infra/core/provision-core-smtp-secret.sh"
        )
        provisioner_source = provisioner_path.read_text(encoding="utf-8")
        embedded_python_blocks = [
            "python3 - \"$secret_file\" <<'PY'\n",
            "python3 - \"$secret_arn\" \"$account\" \"$AWS_REGION\" \"$ENSAMBRIA_ENV\" \"$kms_key_arn\" > \"$policy_file\" <<'PY'\n",
        ]
        for start_marker in embedded_python_blocks:
            with self.subTest(start_marker=start_marker):
                compile_start = provisioner_source.index(start_marker) + len(start_marker)
                compile_end = provisioner_source.index("\nPY\n", compile_start)
                try:
                    compile(
                        provisioner_source[compile_start:compile_end],
                        str(provisioner_path),
                        "exec",
                    )
                except SyntaxError as error:
                    self.fail(f"SMTP provisioning Python is invalid: {error}")
        shell = subprocess.run(
            ["bash", "-n", str(provisioner_path)],
            capture_output=True,
            check=False,
            text=True,
        )
        self.assertEqual(shell.returncode, 0, shell.stderr)


    def test_staging_bundle_contains_every_file_required_by_deployer(self):
        repository_root = Path(__file__).resolve().parents[1]
        workflow_path = repository_root / ".github/disabled-workflows/core-staging-deploy.yml.disabled"
        workflow_source = workflow_path.read_text(encoding="utf-8")

        required_block = self.script_source.split("for required_file in", 1)[1].split("do", 1)[0]
        required_files = [
            line.split("${staging_directory}/", 1)[1].split('"', 1)[0]
            for line in required_block.splitlines()
            if "${staging_directory}/" in line
        ]
        self.assertTrue(required_files, "the deployer's required-file preflight must be explicit")

        assembly_start = workflow_source.index(
            "      - name: Assemble single-stream staging deployment bundle"
        )
        assembly_end = workflow_source.index(
            "      - name: Validate Tailscale SSH deployment settings", assembly_start
        )
        assembly = workflow_source[assembly_start:assembly_end]
        tar_start = assembly.index('          tar --create --file "$bundle"')
        tar_end = assembly.index('          test -s "$bundle"', tar_start)
        tar_inputs = set(assembly[tar_start:tar_end].split())

        for filename in required_files:
            with self.subTest(filename=filename):
                self.assertIn(f'"$bundle_directory/{filename}"', assembly)
                self.assertIn(filename, tar_inputs)



if __name__ == "__main__":
    unittest.main()
