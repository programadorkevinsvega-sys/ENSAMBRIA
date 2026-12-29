#!/usr/bin/env python3
"""Regression tests for development deployment host bootstrap ordering."""

import subprocess
import unittest
from pathlib import Path


class DevelopmentDeploymentBootstrapTests(unittest.TestCase):
    def setUp(self):
        self.repository_root = Path(__file__).resolve().parents[1]
        self.script_path = self.repository_root / "scripts/dev/deploy-development.sh"
        self.script_source = self.script_path.read_text(encoding="utf-8")

    def test_artifact_group_exists_before_directories_use_it(self):
        group_helper = """ensure_system_group() {
    local group=$1
    getent group "$group" >/dev/null || groupadd --system "$group"
}"""
        group_creation = 'ensure_system_group "$artifact_group"'
        first_group_owned_directory = (
            'install -d -o root -g "$artifact_group" -m 0750 '
            '"$service_root" "$release_root" "$env_root"'
        )

        self.assertIn(group_helper, self.script_source)
        self.assertLess(
            self.script_source.index(group_creation),
            self.script_source.index(first_group_owned_directory),
            "artifact group must be created before install uses it as the directory group",
        )

    def test_each_service_group_exists_before_its_account_is_created(self):
        account_bootstrap = """for account in ensambria-core-dev ensambria-core-email-worker-dev ensambria-business-dev ensambria-platform-dev ensambria-dev-migrator; do
    ensure_system_group "$account"
    ensure_service_account "$account"
done"""
        self.assertIn(account_bootstrap, self.script_source)
        self.assertIn("write_env core-email-worker.env", self.script_source)
        self.assertIn(
            "CORE_EMAIL_WORKER_DATABASE_URL=postgres://core_email_worker:",
            self.script_source,
        )
        self.assertIn("CORE_SMTP_HOST=127.0.0.1", self.script_source)
        self.assertIn("CORE_SMTP_PORT=1025", self.script_source)
        self.assertIn("CORE_SMTP_ALLOW_INSECURE=1", self.script_source)
        self.assertIn("CORE_EMAIL_PROVIDER=$email_provider", self.script_source)
        self.assertIn('email_provider="${CORE_EMAIL_PROVIDER-smtp}"', self.script_source)
        self.assertIn("resend_credential_file=", self.script_source)
        self.assertIn("REPLACE_WITH_DEV_RESEND_API_KEY", self.script_source)
        self.assertIn('chmod 0600 "$resend_credential_file"', self.script_source)
        self.assertNotIn("CORE_EMAIL_RESEND_API_KEY=", self.script_source)
        self.assertIn("ensambria-mailpit-dev", self.script_source)
        self.assertIn("core-email-worker", self.script_source)
        worker_unit = (
            self.repository_root / "backend/core/deployment/ensambria-core-email-worker-dev.service"
        ).read_text(encoding="utf-8")
        self.assertIn(
            "LoadCredential=resend-secret.json:/etc/apps/ensambria/dev/core-email-resend.json",
            worker_unit,
        )
        e2e_script = (
            self.repository_root / "scripts/dev/run-identity-auth-and-tenant-owner-e2e.sh"
        ).read_text(encoding="utf-8")
        self.assertIn('[[ "$email_provider" == smtp ]]', e2e_script)

    def test_rollback_disables_worker_when_previous_release_does_not_contain_it(self):
        self.assertIn('if [[ -x "$previous_release/core-email-worker" ]]; then', self.script_source)
        self.assertIn(
            "systemctl disable --now ensambria-core-email-worker-dev.service",
            self.script_source,
        )
        self.assertIn(
            "systemctl restart ensambria-core-dev.service ensambria-platform-dev.service ensambria-business-dev.service || true",
            self.script_source,
        )

    def test_deployment_script_has_valid_bash_syntax(self):
        result = subprocess.run(
            ["bash", "-n", str(self.script_path)],
            capture_output=True,
            check=False,
            text=True,
        )
        self.assertEqual(result.returncode, 0, result.stderr)


if __name__ == "__main__":
    unittest.main()
