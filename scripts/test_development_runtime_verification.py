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
            "ensambria-business-dev.service",
            "ensambria-platform-dev.service",
        ):
            self.assertIn(service, self.verifier_source)
        self.assertIn("systemctl is-active", self.verifier_source)
        self.assertIn("systemctl show --property=MainPID", self.verifier_source)
        self.assertIn("--healthcheck 127.0.0.1:22080", self.verifier_source)
        self.assertIn("http://127.0.0.1:22100/health", self.verifier_source)
        self.assertIn("http://127.0.0.1:22100/health/ready", self.verifier_source)
        self.assertIn('sqlx::query_scalar::<_, i32>("SELECT 1")', self.business_http)
        self.assertIn('.route("/health/ready", get(readiness))', self.business_http)
        self.assertIn("readiness_pool: business_pool.clone()", (self.root / "backend/business-runtime/src/main.rs").read_text(encoding="utf-8"))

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
