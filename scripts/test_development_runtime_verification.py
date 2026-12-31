#!/usr/bin/env python3
"""Regression checks for read-only development runtime verification."""

import subprocess
import unittest
from pathlib import Path


class DevelopmentRuntimeVerificationTests(unittest.TestCase):
    def setUp(self):
        self.root = Path(__file__).resolve().parents[1]
        self.verifier = self.root / "scripts/dev/verify-development-services.sh"
        self.verifier_source = self.verifier.read_text(encoding="utf-8")
        self.manual_identity_e2e = (
            self.root / "scripts/dev/run-identity-auth-and-tenant-owner-e2e.sh"
        ).read_text(encoding="utf-8")
        self.identity_e2e_binary = (
            self.root / "backend/core/src/bin/core-identity-auth-dev-e2e.rs"
        ).read_text(encoding="utf-8")
        self.auth_pages = (
            self.root / "backend/business-runtime/src/auth_pages.rs"
        ).read_text(encoding="utf-8")
        self.auth_nginx = (
            self.root / "infra/reverse-proxy/auth-dev.nginx.conf"
        ).read_text(encoding="utf-8")
        self.auth_nginx_limits = (
            self.root / "infra/reverse-proxy/ensambria-auth-dev-limits.conf"
        ).read_text(encoding="utf-8")
        self.auth_domain_setup = (
            self.root / "scripts/dev/configure-auth-dev-domain.sh"
        ).read_text(encoding="utf-8")
        self.auth_domain_verify = (
            self.root / "scripts/dev/verify-auth-dev-domain.sh"
        ).read_text(encoding="utf-8")
        self.email_worker_unit = (
            self.root / "backend/core/deployment/ensambria-core-email-worker-dev.service"
        ).read_text(encoding="utf-8")
        self.platform_http = (
            self.root / "backend/platform/src/http.rs"
        ).read_text(encoding="utf-8")
        self.business_http = (
            self.root / "backend/business-runtime/src/http.rs"
        ).read_text(encoding="utf-8")
        self.platform_bin = (
            self.root / "backend/platform/src/bin/platform.rs"
        ).read_text(encoding="utf-8")
        self.deployer = (
            self.root / "scripts/dev/deploy-development.sh"
        ).read_text(encoding="utf-8")
        self.quality_workflow = (
            self.root / ".github/workflows/repository-quality.yml"
        ).read_text(encoding="utf-8")
        self.deployment_workflow = (
            self.root / ".github/workflows/development-deploy.yml"
        ).read_text(encoding="utf-8")

    def test_platform_has_liveness_and_database_backed_readiness(self):
        self.assertIn('.route("/health/live", get(liveness))', self.platform_http)
        self.assertIn('.route("/health/ready", get(readiness))', self.platform_http)
        self.assertIn('sqlx::query_scalar::<_, i32>("SELECT 1")', self.platform_http)
        self.assertIn("tokio::join!(", self.platform_http)
        self.assertIn("readiness_pools: [PgPool; 3]", self.platform_http)
        self.assertIn("let readiness_pools = [", self.platform_bin)
        self.assertIn("commercial_pool.clone()", self.platform_bin)
        self.assertIn("subscriptions_pool.clone()", self.platform_bin)

    def test_installer_skips_migration_services_only_when_explicitly_disabled(self):
        self.assertIn("readonly run_migrations=${3:-true}", self.deployer)
        self.assertIn(
            "if [[ $run_migrations == true ]]; then",
            self.deployer,
        )
        self.assertIn(
            "systemctl restart ensambria-core-dev-migrate.service",
            self.deployer,
        )
        self.assertIn(
            "Skipping CORE/BUSINESS/PLATFORM migrations",
            self.deployer,
        )
        self.assertIn(
            "RUN_MIGRATIONS must be true or false",
            self.deployer,
        )

    def test_verifier_checks_all_services_and_platform_readiness(self):
        for service in (
            "ensambria-core-dev.service",
            "ensambria-core-email-worker-dev.service",
            "ensambria-business-dev.service",
            "ensambria-platform-dev.service",
        ):
            self.assertIn(service, self.verifier_source)
        self.assertIn("systemctl is-active", self.verifier_source)
        self.assertIn("EMAIL_PROVIDER", self.verifier_source)
        self.assertIn("email.provider=", self.verifier_source)
        self.assertNotIn("8025", self.verifier_source)
        self.assertNotIn("1025", self.verifier_source)
        self.assertIn("systemctl show --property=MainPID", self.verifier_source)
        self.assertIn("--healthcheck 127.0.0.1:22080", self.verifier_source)
        self.assertIn("core-identity-auth-dev-e2e", self.verifier_source)
        self.assertIn("core-tenant-onboarding-e2e", self.verifier_source)
        self.assertIn("core.identity_auth_e2e_runner=available", self.verifier_source)
        self.assertIn("http://127.0.0.1:22100/health", self.verifier_source)
        self.assertIn("http://127.0.0.1:22100/health/ready", self.verifier_source)
        self.assertIn('sqlx::query_scalar::<_, i32>("SELECT 1")', self.business_http)
        self.assertIn('.route("/health/ready", get(readiness))', self.business_http)
        self.assertIn("readiness_pool: business_pool.clone()", (self.root / "backend/business-runtime/src/main.rs").read_text(encoding="utf-8"))

    def test_public_auth_domain_pages_are_token_safe_and_restricted(self):
        self.assertIn('"/verify-email",', self.auth_pages)
        self.assertIn('get(verify_email_page).post(verify_email_submit)', self.auth_pages)
        self.assertIn('"/reset-password",', self.auth_pages)
        self.assertIn('get(reset_password_page).post(reset_password_submit)', self.auth_pages)
        self.assertIn('HeaderValue::from_static("no-store, max-age=0")', self.auth_pages)
        self.assertIn('HeaderValue::from_static("no-referrer")', self.auth_pages)
        self.assertIn('HeaderName::from_static("content-security-policy")', self.auth_pages)
        self.assertIn('minlength="12"', self.auth_pages)
        self.assertIn('<script src="/auth-links.js" defer></script>', self.auth_pages)
        self.assertIn("history.replaceState", self.auth_pages)
        self.assertIn("access_log off;", self.auth_nginx)
        self.assertIn("listen 127.0.0.1:8088;", self.auth_nginx)
        self.assertIn("location = /verify-email", self.auth_nginx)
        self.assertIn("location = /reset-password", self.auth_nginx)
        self.assertIn("location = /auth-links.js", self.auth_nginx)
        self.assertIn("proxy_pass http://127.0.0.1:22100;", self.auth_nginx)
        self.assertIn("return 404;", self.auth_nginx)
        self.assertIn("real_ip_header CF-Connecting-IP;", self.auth_nginx_limits)
        self.assertIn("set_real_ip_from 127.0.0.1;", self.auth_nginx_limits)
        self.assertIn("limit_req_zone", self.auth_nginx_limits)
        self.assertIn("127.0.0.1:8088", self.auth_domain_setup)
        self.assertIn("systemctl is-active --quiet cloudflared", self.auth_domain_setup)
        self.assertNotIn("certbot", self.auth_domain_setup.lower())
        self.assertNotIn("listen 443", self.auth_nginx)
        self.assertIn("127.0.0.1:8088", self.auth_domain_verify)
        self.assertIn("https://$domain", self.auth_domain_verify)
        self.assertIn("cloudflared", self.auth_domain_verify)
        self.assertIn("no-store", self.auth_domain_verify)
        for script in (
            self.root / "scripts/dev/configure-auth-dev-domain.sh",
            self.root / "scripts/dev/verify-auth-dev-domain.sh",
        ):
            result = subprocess.run(
                ["bash", "-n", str(script)],
                capture_output=True,
                check=False,
                text=True,
            )
            self.assertEqual(result.returncode, 0, result.stderr)

    def test_verifier_uses_shell_builtin_for_e2e_runner_executability(self):
        self.assertIn(
            "sudo -n -u ensambria-core-dev /bin/sh -c 'test -x \"$1\"' sh \"$binary_path\"",
            self.verifier_source,
        )
        for binary in (
            "core-identity-auth-dev-e2e",
            "core-tenant-onboarding-e2e",
        ):
            self.assertIn(
                f'verify_executable_as_core_dev "$current_link/{binary}"',
                self.verifier_source,
            )
        self.assertNotIn(
            "sudo -n -u ensambria-core-dev test -x",
            self.verifier_source,
        )

    def test_main_push_gate_initializes_and_publishes_migration_classification(self):
        push_gate = self.quality_workflow.split("  main-push-gate:", 1)[1]
        self.assertIn("backend_migrations_changed=false", push_gate)
        self.assertIn(
            "backend/*/migrations/*|backend/*/*migrations*.rs|scripts/check_expand_contract_migrations.py",
            push_gate,
        )
        self.assertIn(
            'printf \'%s\\n\' "$backend_migrations_changed" > "$RUNNER_TEMP/change-classification/backend_migrations_changed"',
            push_gate,
        )
        self.assertIn(
            "backend_migrations_changed: ${{ steps.read.outputs.backend_migrations_changed }}",
            self.deployment_workflow,
        )
        self.assertIn(
            'RUN_MIGRATIONS: ${{ needs.change-classification.outputs.backend_migrations_changed }}',
            self.deployment_workflow,
        )

    def test_verifier_is_read_only_and_never_runs_migrations_or_restarts_services(self):
        forbidden = (
            "core-migrate",
            "business-migrate",
            "platform-migrate",
            "systemctl restart",
            "systemctl start",
            "systemctl stop",
            "docker compose up",
            "docker compose down",
            "DROP TABLE",
            "TRUNCATE",
        )
        for token in forbidden:
            self.assertNotIn(token, self.verifier_source)

    def test_email_delivery_uses_only_real_external_providers(self):
        self.assertNotIn("1025", self.deployer)
        self.assertNotIn("8025", self.deployer)
        self.assertNotIn("CORE_SMTP_ALLOW_INSECURE=1", self.deployer)
        self.assertNotIn("CORE_SMTP_HOST=127.0.0.1", self.deployer)
        self.assertIn("core-email-smtp.env", self.deployer)
        self.assertIn("core-email-resend.json", self.deployer)
        self.assertIn("EMAIL_PROVIDER", self.deployer)
        self.assertIn("STARTTLS", self.deployer)
        self.assertIn("resend)", self.deployer)
        self.assertIn("EnvironmentFile=-/etc/apps/ensambria/dev/core-email-smtp.env", self.email_worker_unit)
        self.assertIn("LoadCredential=resend-secret.json:/etc/apps/ensambria/dev/core-email-resend.json", self.email_worker_unit)
        self.assertIn("docker rm -f ensambria-mailpit-dev", self.deployment_workflow)
        self.assertNotIn('docker compose -f "$base/mailpit/docker-compose.yml" up', self.deployment_workflow)

    def test_manual_identity_and_rf101_e2e_is_explicitly_dev_only_and_guarded(self):
        self.assertIn('ENSAMBRIA_ENV:-', self.manual_identity_e2e)
        self.assertNotIn(r"\${", self.manual_identity_e2e)
        self.assertIn("RUN-DEV-IDENTITY-AUTH-E2E", self.manual_identity_e2e)
        self.assertIn("RUN-DEV-RF101-E2E", self.manual_identity_e2e)
        self.assertIn("systemd-run", self.manual_identity_e2e)
        self.assertIn("--property=Group=ensambria-core-dev", self.manual_identity_e2e)
        self.assertIn("--property=SupplementaryGroups=ensambria-dev-artifacts", self.manual_identity_e2e)
        self.assertIn("--property=WorkingDirectory=/opt/apps/ensambria-dev", self.manual_identity_e2e)
        self.assertIn("core-identity-auth-dev-e2e", self.manual_identity_e2e)
        self.assertIn("core-tenant-onboarding-e2e", self.manual_identity_e2e)
        self.assertIn("01a28854-224f-73e6-9638-9c3ccd7a3ec8", self.manual_identity_e2e)
        self.assertIn("--pty", self.manual_identity_e2e)
        self.assertIn("EMAIL_PROVIDER", self.manual_identity_e2e)
        self.assertNotIn("8025", self.manual_identity_e2e)
        self.assertIn("stty", self.identity_e2e_binary)
        self.assertIn("verify-email?token=", self.identity_e2e_binary)
        self.assertIn("reset-password?token=", self.identity_e2e_binary)
        self.assertIn("is_valid_token", self.identity_e2e_binary)
        self.assertNotIn("staging", self.manual_identity_e2e.lower())
        shell = subprocess.run(
            ["bash", "-n", str(self.root / "scripts/dev/run-identity-auth-and-tenant-owner-e2e.sh")],
            capture_output=True,
            check=False,
            text=True,
        )
        self.assertEqual(shell.returncode, 0, shell.stderr)

    def test_development_release_contains_all_core_e2e_binaries(self):
        expected = (
            "core",
            "core-migrate",
            "core-email-worker",
            "core-identity-auth-dev-e2e",
            "core-tenant-onboarding-e2e",
        )
        for binary in expected:
            with self.subTest(binary=binary):
                self.assertIn(binary, self.deployer)
                self.assertIn(binary, self.deployment_workflow)
        self.assertIn(
            "find core core-migrate core-email-worker core-identity-auth-dev-e2e core-tenant-onboarding-e2e",
            self.deployment_workflow,
        )
        self.assertIn(
            "--directory \"$artifacts\" SHA256SUMS core core-migrate core-email-worker core-identity-auth-dev-e2e core-tenant-onboarding-e2e",
            self.deployment_workflow,
        )
        validator = (self.root / "scripts/validate_development_package.py").read_text(encoding="utf-8")
        for binary in expected:
            self.assertIn(f'"{binary}"', validator)

    def test_verifier_has_valid_bash_syntax(self):
        result = subprocess.run(
            ["bash", "-n", str(self.verifier)],
            capture_output=True,
            check=False,
            text=True,
        )
        self.assertEqual(result.returncode, 0, result.stderr)


if __name__ == "__main__":
    unittest.main()
