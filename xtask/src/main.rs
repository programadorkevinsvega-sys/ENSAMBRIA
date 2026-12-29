use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
};

fn main() -> ExitCode {
    let mut args = env::args().skip(1);
    match (args.next().as_deref(), args.next()) {
        (Some("architecture"), None) => match architecture() {
            Ok(()) => {
                println!("Architecture contracts and ownership guardrails passed.");
                ExitCode::SUCCESS
            }
            Err(errors) => {
                for error in errors {
                    eprintln!("architecture: {error}");
                }
                ExitCode::FAILURE
            }
        },
        _ => {
            eprintln!("usage: cargo xtask architecture");
            ExitCode::from(2)
        }
    }
}

fn architecture() -> Result<(), Vec<String>> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask must be directly under workspace root");
    let mut errors = Vec::new();
    let ownership = load_ownership_inventory(root, &mut errors);
    if let Some(inventory) = ownership.as_ref() {
        validate_sql_ownership_inventory(root, inventory, &mut errors);
    }
    let surfaces = load_inventory(root, "architecture/surfaces.yaml", "surfaces", &mut errors);
    let events = load_inventory(root, "architecture/events.yaml", "events", &mut errors);
    let runtime = load_inventory(root, "architecture/runtime.yaml", "artifacts", &mut errors);
    let traceability = load_inventory(
        root,
        "architecture/traceability.yaml",
        "traces",
        &mut errors,
    );
    validate_canonical_inventories(
        root,
        ownership.as_ref(),
        surfaces.as_ref(),
        events.as_ref(),
        runtime.as_ref(),
        traceability.as_ref(),
        &mut errors,
    );
    validate_phase0_traceability(root, traceability.as_ref(), &mut errors);

    let workspace = read(root.join("Cargo.toml"), &mut errors);
    for module in ownership_modules(ownership.as_ref()) {
        let Some(module_id) = inventory_string(module, "id") else {
            continue;
        };
        let Some(package_name) = inventory_string(module, "contract_package") else {
            errors.push(format!("{module_id} is missing canonical contract_package"));
            continue;
        };
        let Some(path) = inventory_string(module, "contract_manifest") else {
            errors.push(format!(
                "{module_id} is missing canonical contract_manifest"
            ));
            continue;
        };
        if !workspace.contains(path) {
            errors.push(format!("{package_name} is not a workspace member"));
        }
        require_file(root, format!("{path}/Cargo.toml"), &mut errors);
        require_file(root, format!("{path}/src/lib.rs"), &mut errors);
        if let Some(proto) = inventory_string(module, "contract_proto") {
            require_file(root, proto, &mut errors);
        } else {
            errors.push(format!("{module_id} is missing canonical contract_proto"));
        }
        let (Some(source), Some(implementation)) = (
            inventory_string(module, "contract_implementation_file"),
            inventory_string(module, "contract_implementation"),
        ) else {
            errors.push(format!(
                "{module_id} is missing canonical contract implementation evidence"
            ));
            continue;
        };
        let content = read(root.join(source), &mut errors);
        if !content.contains(implementation) {
            errors.push(format!(
                "{source} does not implement its declared public contract"
            ));
        }
        if let (Some(contract_package), Some(manifest)) = (
            inventory_string(module, "contract_package"),
            inventory_string(module, "implementation_manifest"),
        ) {
            let implementation_manifest = read(root.join(manifest), &mut errors);
            if !implementation_manifest.lines().any(|line| {
                line.trim_start()
                    .starts_with(&format!("{contract_package} ="))
            }) {
                errors.push(format!(
                    "{} implementation crate does not depend on its published contract {contract_package}",
                    inventory_string(module, "id").unwrap_or_default()
                ));
            }
        }
    }

    let forbidden = [
        ("backend/business/Cargo.toml", "ensambria-core ="),
        // The independently deployed BUSINESS runtime is also a composition
        // root. It must consume CORE through published contracts/adapters.
        ("backend/business-runtime/Cargo.toml", "ensambria-core ="),
        ("backend/business/Cargo.toml", "ensambria-platform ="),
        ("backend/platform/Cargo.toml", "ensambria-core ="),
        ("backend/platform/Cargo.toml", "ensambria-business ="),
        ("backend/core/Cargo.toml", "ensambria-business ="),
    ];
    for (manifest, dependency) in forbidden {
        let content = read(root.join(manifest), &mut errors);
        if content
            .lines()
            .any(|line| line.trim_start().starts_with(dependency))
        {
            errors.push(format!(
                "{manifest} has forbidden implementation dependency {dependency}"
            ));
        }
    }

    let required_contract_dependencies = [
        (
            "backend/core/Cargo.toml",
            "ensambria-core-identity-auth-contracts =",
        ),
        (
            "backend/core/Cargo.toml",
            "ensambria-core-tenancy-contracts =",
        ),
        (
            "backend/core/Cargo.toml",
            "ensambria-platform-product-catalog-contracts =",
        ),
        (
            "backend/business/Cargo.toml",
            "ensambria-business-establishment-catalog-contracts =",
        ),
        (
            "backend/business/Cargo.toml",
            "ensambria-core-tenancy-contracts =",
        ),
        (
            "backend/platform/Cargo.toml",
            "ensambria-platform-product-catalog-contracts =",
        ),
        (
            "backend/platform/Cargo.toml",
            "ensambria-platform-tenant-onboarding-contracts =",
        ),
        (
            "backend/platform/Cargo.toml",
            "ensambria-platform-commercial-policies-contracts =",
        ),
        (
            "backend/platform/Cargo.toml",
            "ensambria-platform-saas-subscriptions-contracts =",
        ),
    ];
    for (manifest, dependency) in required_contract_dependencies {
        let content = read(root.join(manifest), &mut errors);
        if !content
            .lines()
            .any(|line| line.trim_start().starts_with(dependency))
        {
            errors.push(format!(
                "{manifest} must depend on its public contract {dependency}"
            ));
        }
    }

    validate_business_core_boundary(root, surfaces.as_ref(), &mut errors);

    let grpc_adapter = read(
        root.join("backend/core/src/platform_product_catalog_grpc.rs"),
        &mut errors,
    );
    if !grpc_adapter.contains("impl ProductCatalogPort for GrpcPlatformProductCatalog") {
        errors.push("CORE gRPC adapter does not implement its declared public contract".to_owned());
    }

    require_file(
        root,
        "backend/architecture-e2e/tests/core_product_catalog_contract.rs",
        &mut errors,
    );
    require_file(
        root,
        "scripts/ci/check-core-module-isolation.sh",
        &mut errors,
    );
    require_file(
        root,
        "scripts/ci/check-platform-module-isolation.sh",
        &mut errors,
    );
    for required in [
        "scripts/ci/check-core-identity-rls.sh",
        "scripts/ci/check-platform-onboarding-rls.sh",
        "scripts/ci/check-postgres-ownership-catalog.sql",
        "scripts/ci/render_postgres_policy_values.py",
        "scripts/test_sql_ownership_inventory.py",
    ] {
        require_file(root, required, &mut errors);
    }
    let quality_workflow = read(
        root.join(".github/workflows/repository-quality.yml"),
        &mut errors,
    );
    if !quality_workflow.contains("bash scripts/ci/check-platform-module-isolation.sh") {
        errors.push("PostgreSQL CI must execute the PLATFORM runtime isolation proof".to_owned());
    }
    if !quality_workflow.contains("bash scripts/ci/check-core-module-isolation.sh") {
        errors.push(
            "PostgreSQL CI must execute the CORE runtime and worker isolation proof".to_owned(),
        );
    }
    for required in [
        "bash scripts/ci/check-core-identity-rls.sh",
        "bash scripts/ci/check-platform-onboarding-rls.sh",
        "scripts/ci/check-postgres-ownership-catalog.sql",
        "render_postgres_policy_values.py",
    ] {
        if !quality_workflow.contains(required) {
            errors.push(format!("PostgreSQL CI must execute {required}"));
        }
    }

    let ownership_rule = read(
        root.join("docs/rules/ENSAMBRIA_Modular_Boundaries_and_Architecture_Compliance.md"),
        &mut errors,
    );
    for phrase in [
        "Fase 0 — reconciliación SQL",
        "check-sql-ownership-inventory.py",
        "check-postgres-ownership-catalog.sql",
        "EXECUTE format",
    ] {
        if !ownership_rule.contains(phrase) {
            errors.push(format!(
                "modular-boundaries rule is missing Phase 0 ownership requirement: {phrase}"
            ));
        }
    }
    let postgres_skill = read(
        root.join(".github/skills/postgresql-engineering/SKILL.md"),
        &mut errors,
    );
    for phrase in [
        "check-sql-ownership-inventory.py",
        "check-postgres-ownership-catalog.sql",
        "EXECUTE format()",
    ] {
        if !postgres_skill.contains(phrase) {
            errors.push(format!(
                "PostgreSQL Engineering Skill is missing ownership validation: {phrase}"
            ));
        }
    }
    let architecture_adr = read(
        root.join("docs/adr/ADR-0012-fronteras-modulares-y-cumplimiento-arquitectonico.md"),
        &mut errors,
    );
    if !architecture_adr.contains("evidencia de ownership PostgreSQL en Fase 0")
        || !architecture_adr.contains("políticas creadas dinámicamente")
    {
        errors.push(
            "ADR-0012 is missing the Fase 0 PostgreSQL catalog and dynamic-DDL acceptance gate"
                .to_owned(),
        );
    }
    if quality_workflow.contains("core.outbox_events")
        || quality_workflow.contains("core.auth_rotate_refresh_token")
    {
        errors.push("PostgreSQL CI must not reference the removed legacy CORE schema".to_owned());
    }
    let e2e_manifest = read(
        root.join("backend/architecture-e2e/Cargo.toml"),
        &mut errors,
    );
    for dependency in ["ensambria-core =", "ensambria-platform ="] {
        if !e2e_manifest.contains(dependency) {
            errors.push(format!(
                "architecture E2E harness must compose {dependency}"
            ));
        }
    }

    let core_policy = read(
        root.join("backend/core/src/platform_product_policy.rs"),
        &mut errors,
    );
    if core_policy.contains("ensambria_platform_contract") || core_policy.contains("tonic::") {
        errors.push(
            "CORE application policy must depend on the application contract, not Protobuf/Tonic"
                .to_owned(),
        );
    }
    let core_transport_adapter = read(
        root.join("backend/core/src/platform_product_catalog_grpc.rs"),
        &mut errors,
    );
    if !core_transport_adapter.contains("ensambria_platform_contract")
        || !core_transport_adapter.contains("ProductCatalogPort for GrpcPlatformProductCatalog")
    {
        errors.push(
            "CORE gRPC transport adapter must implement the PLATFORM application contract"
                .to_owned(),
        );
    }

    let business_forbidden = ["ensambria_core::", "ensambria_platform::"];
    let platform_forbidden = ["ensambria_core::", "ensambria_business::"];
    let core_forbidden = ["ensambria_platform::", "ensambria_business::"];
    for (directory, forbidden_tokens) in [
        ("backend/business/src", business_forbidden.as_slice()),
        ("backend/platform/src", platform_forbidden.as_slice()),
        ("backend/core/src", core_forbidden.as_slice()),
    ] {
        for file in rust_files(root.join(directory), &mut errors) {
            let content = read(file.clone(), &mut errors);
            for token in forbidden_tokens {
                if content.contains(token) {
                    errors.push(format!(
                        "{} imports forbidden implementation path {token}",
                        file.display()
                    ));
                }
            }
        }
    }

    require_file(root, "buf.yaml", &mut errors);
    require_file(root, "buf.gen.yaml", &mut errors);
    let outbox = read(
        root.join("backend/core/migrations/20261122000011_core_tenant_created_outbox.sql"),
        &mut errors,
    );
    let inbox = read(
        root.join(
            "backend/platform/migrations/tenant_onboarding/20261122000002_platform_tenant_onboarding_inbox.sql",
        ),
        &mut errors,
    );
    for field in [
        "event_id",
        "aggregate_version",
        "correlation_id",
        "payload",
        "published_at",
    ] {
        if !outbox.contains(field) {
            errors.push(format!("CORE Outbox contract is missing {field}"));
        }
    }
    for field in [
        "event_id",
        "aggregate_version",
        "correlation_id",
        "payload_hash",
        "applied_at",
        "quarantined",
    ] {
        if !inbox.contains(field) {
            errors.push(format!("PLATFORM Inbox contract is missing {field}"));
        }
    }

    let email_outbox_migration = read(
        root.join("backend/core/migrations/20261122000010_core_email_outbox.sql"),
        &mut errors,
    );
    let tenant_outbox_migration = read(
        root.join("backend/core/migrations/20261122000011_core_tenant_created_outbox.sql"),
        &mut errors,
    );
    if email_outbox_migration.contains("GRANT USAGE ON SCHEMA core ")
        || tenant_outbox_migration.contains("GRANT USAGE ON SCHEMA core ")
    {
        errors.push(
            "CORE migrations reference the removed legacy core schema instead of one of the five owned schemas"
                .to_owned(),
        );
    }

    let business_service = read(
        root.join("backend/business-establishment-catalog/src/lib.rs"),
        &mut errors,
    );
    if business_service.contains("core.") || business_service.contains("platform.") {
        errors.push(
            "BUSINESS implementation contains a direct cross-owner schema reference".to_owned(),
        );
    }
    let business_bootstrap = read(
        root.join("backend/business/migrations/bootstrap/00000000000000_business_schema.sql"),
        &mut errors,
    );
    if business_bootstrap.contains("GRANT USAGE ON SCHEMA core") {
        errors.push("BUSINESS bootstrap grants direct CORE schema access".to_owned());
    }
    let business_migration = read(
        root.join("backend/business/migrations/20261122000001_business_establishments.sql"),
        &mut errors,
    );
    if !business_migration.contains("business_establishment_catalog.establishments")
        || business_migration.contains("business.establishments")
    {
        errors.push("BUSINESS establishments are not migrated to the owned schema".to_owned());
    }
    require_file(
        root,
        "scripts/ci/check-business-module-isolation.sh",
        &mut errors,
    );

    let product_catalog_migration = read(
        root.join(
            "backend/platform/migrations/product_catalog/20261122000001_platform_product_catalog.sql",
        ),
        &mut errors,
    );
    if !product_catalog_migration.contains("platform_product_catalog.products")
        || !product_catalog_migration.contains("platform_product_catalog_runtime")
        || !product_catalog_migration.contains(
            "GRANT USAGE ON SCHEMA platform_product_catalog TO platform_product_catalog_runtime",
        )
    {
        errors.push(
            "PLATFORM product catalog is not owned by its isolated schema/runtime".to_owned(),
        );
    }
    let initial_product_migration = read(
        root.join(
            "backend/platform/migrations/product_catalog/20261219000005_platform_initial_beauty_wellness_product.sql",
        ),
        &mut errors,
    );
    if !initial_product_migration.contains("01a28854-224f-73e6-9638-9c3ccd7a3ec8")
        || !initial_product_migration.contains("'beauty-wellness'")
        || !initial_product_migration
            .contains("\"domains\":[],\"markets\":[],\"surfaces\":[],\"capabilities\":[]")
        || !initial_product_migration.contains("'published'")
        || !initial_product_migration.contains("'active'")
    {
        errors.push(
            "PLATFORM initial product bootstrap must remain technical, empty, published, and active"
                .to_owned(),
        );
    }
    let onboarding_migration = read(
        root.join(
            "backend/platform/migrations/tenant_onboarding/20261122000002_platform_tenant_onboarding_inbox.sql",
        ),
        &mut errors,
    );
    if !onboarding_migration.contains("platform_tenant_onboarding.inbox_messages")
        || !onboarding_migration.contains("platform_tenant_onboarding_runtime")
        || onboarding_migration.contains("GRANT SELECT ON\n    platform.products")
    {
        errors
            .push("PLATFORM onboarding is not isolated from the product catalog schema".to_owned());
    }
    let onboarding_service = read(
        root.join("backend/platform-tenant-onboarding/src/tenant_onboarding.rs"),
        &mut errors,
    );
    if onboarding_service.contains("platform_product_catalog.") {
        errors.push(
            "PLATFORM onboarding implementation queries product catalog tables directly".to_owned(),
        );
    }

    let onboarding_consumer = read(
        root.join("scripts/ci/check-core-platform-tenant-onboarding.sh"),
        &mut errors,
    );
    if onboarding_consumer.contains("platform.inbox_messages")
        || onboarding_consumer.contains("platform.tenant_onboardings")
        || !onboarding_consumer.contains("PLATFORM_PRODUCT_CATALOG_DATABASE_URL")
        || !onboarding_consumer.contains("PLATFORM_TENANT_ONBOARDING_DATABASE_URL")
    {
        errors.push(
            "CORE-to-PLATFORM E2E does not use isolated PLATFORM schemas and identities".to_owned(),
        );
    }

    let ci = read(
        root.join(".github/workflows/repository-quality.yml"),
        &mut errors,
    );
    if !ci.contains("cargo xtask architecture") {
        errors.push("CI does not execute cargo xtask architecture".to_owned());
    }

    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

fn validate_phase0_traceability(
    root: &Path,
    traceability: Option<&serde_json::Value>,
    errors: &mut Vec<String>,
) {
    let criteria = read(root.join("CRITERIOS.md"), errors);
    let roadmap = read(root.join("ROADMAP.md"), errors);
    let advancement = read(root.join("docs/ESTADO-AVANCE.md"), errors);
    let registry = read(
        root.join("docs/registro-fase-0-descubrimiento-arquitectura.md"),
        errors,
    );
    let ownership = read(root.join("architecture/data-ownership.yaml"), errors);
    validate_phase0_gate_statuses(
        traceability,
        &criteria,
        &roadmap,
        &advancement,
        &registry,
        &ownership,
        errors,
    );
}

fn validate_phase0_gate_statuses(
    traceability: Option<&serde_json::Value>,
    criteria: &str,
    roadmap: &str,
    advancement: &str,
    registry: &str,
    ownership: &str,
    errors: &mut Vec<String>,
) {
    let traces = traceability
        .and_then(|inventory| inventory.get("traces"))
        .and_then(serde_json::Value::as_array);
    let expected_evidence = [(
        "b41356d42ed60c7d31ace04c7f10a340d4c79ae2",
        "52382021649",
        "f8ca762a69ebcd84f8944ecaf954df28021f3026",
        "52383207583",
    )];
    for id in [
        "F0.2-ARCH-GATE-01",
        "F0.2-ARCH-GATE-02",
        "F0.2-ARCH-GATE-03",
    ] {
        let criterion = markdown_criterion_row(criteria, id);
        if !criterion.is_some_and(|row| row.contains("**VERIFICADO**")) {
            errors.push(format!("{id} must be VERIFICADO in CRITERIOS.md"));
        }
        let trace = traces.and_then(|entries| {
            entries
                .iter()
                .find(|entry| inventory_string(entry, "id") == Some(id))
        });
        let Some(trace) = trace else {
            errors.push(format!("architecture/traceability.yaml is missing {id}"));
            continue;
        };
        if inventory_string(trace, "status") != Some("verified") {
            errors.push(format!(
                "{id} must be verified in architecture/traceability.yaml"
            ));
        }
        let evidence = inventory_string(trace, "evidence").unwrap_or_default();
        let criterion_evidence = criterion.unwrap_or_default();
        for (pr_sha, pr_run, merge_sha, merge_run) in expected_evidence {
            for (name, source) in [("trace", evidence), ("criterion", criterion_evidence)] {
                if !source.contains(pr_sha)
                    || !source.contains(pr_run)
                    || !source.contains(merge_sha)
                    || !source.contains(merge_run)
                    || !source.contains(&format!("https://github.com/programadorkevinsvega-sys/ENSAMBRIA/actions/runs/{pr_run}"))
                    || !source.contains(&format!("https://github.com/programadorkevinsvega-sys/ENSAMBRIA/actions/runs/{merge_run}"))
                {
                    errors.push(format!("{id} {name} evidence must bind PR and merge runs to their exact SHAs"));
                }
            }
        }
    }

    let closure = markdown_criterion_row(criteria, "F0-CIERRE-01");
    let closure_trace = traces.and_then(|entries| {
        entries
            .iter()
            .find(|entry| inventory_string(entry, "id") == Some("F0-CIERRE-01"))
    });
    let closure_status = closure_trace.and_then(|entry| inventory_string(entry, "status"));
    let accepted_sha = closure_trace.and_then(|entry| inventory_string(entry, "accepted_sha"));
    let accepted_on = closure_trace.and_then(|entry| inventory_string(entry, "accepted_on"));
    let acceptance_status =
        closure_trace.and_then(|entry| inventory_string(entry, "owner_acceptance_status"));
    let acceptance_record =
        closure_trace.and_then(|entry| inventory_string(entry, "acceptance_record"));
    let accepted_main_sha = "905aac01b08100b329c97326eda0edf1ad6f1b41";
    let accepted_date = "2026-12-29";
    let closure_marked_verified = closure.is_some_and(|row| row.contains("**VERIFICADO**"));
    let closure_marked_pending = closure.is_some_and(|row| row.contains("**PENDIENTE**"));
    let explicit_owner_acceptance = closure_status == Some("verified")
        && accepted_sha == Some(accepted_main_sha)
        && accepted_on == Some(accepted_date)
        && acceptance_status == Some("accepted")
        && acceptance_record.is_some_and(|record| record.contains("explicitly accepted"));

    let current_registry_section = registry
        .split("## 14. Reconciliación final de brechas y acta de salida")
        .nth(1)
        .unwrap_or_default();
    let accepted_phase = closure_marked_verified && explicit_owner_acceptance;
    let pending_phase = closure_marked_pending && closure_status == Some("pending");

    if accepted_phase {
        let acta = markdown_criterion_row(criteria, "F0.10-ACTA-C1");
        let acta_trace = traces.and_then(|entries| {
            entries
                .iter()
                .find(|entry| inventory_string(entry, "id") == Some("F0.10-ACTA-C1"))
        });
        if !acta.is_some_and(|row| row.contains("**VERIFICADO**"))
            || !acta_trace
                .is_some_and(|entry| inventory_string(entry, "status") == Some("verified"))
        {
            errors.push("F0.10-ACTA-C1 must be verified when Phase 0 is accepted".to_owned());
        }
        let evidence = closure_trace
            .and_then(|entry| inventory_string(entry, "evidence"))
            .unwrap_or_default();
        if !evidence.contains(accepted_main_sha) || !evidence.contains("52464048691") {
            errors.push(
                "F0-CIERRE-01 evidence must bind owner acceptance to the exact merged main SHA and post-merge CI run"
                    .to_owned(),
            );
        }
        if !roadmap.contains("Fase 0 fue **ACEPTADA FORMALMENTE el 2026-12-29**")
            || !advancement.contains("Fase 0 está ACEPTADA FORMALMENTE — CERRADA")
            || !current_registry_section
                .contains("**ACEPTADA FORMALMENTE — CERRADA EL 2026-12-29**")
        {
            errors.push(
                "current roadmap, advancement, and §14 registry must agree that Phase 0 is formally accepted"
                    .to_owned(),
            );
        }
    } else if pending_phase {
        if !roadmap.contains("Fase 0 sigue ABIERTA — NO ACEPTADA")
            || !advancement.contains("Fase 0 permanece ABIERTA — NO ACEPTADA")
            || !current_registry_section.contains("Fase 0 **ABIERTA — NO ACEPTADA COMO FASE**")
        {
            errors.push(
                "Phase 0 must remain open in all current status documents until exact owner acceptance is recorded"
                    .to_owned(),
            );
        }
    } else {
        errors.push(
            "F0-CIERRE-01 must be consistently pending or verified with an exact explicit owner acceptance record"
                .to_owned(),
        );
    }
    let current_reconciliation = registry
        .split("## 13. Reconciliación y evidencia base")
        .nth(1)
        .unwrap_or_default()
        .split("\n## ")
        .next()
        .unwrap_or_default();
    let current_architecture_row = current_reconciliation
        .lines()
        .find(|line| line.starts_with("| 0.2 Topología y ownership |"));
    if !current_architecture_row.is_some_and(|row| {
        row.contains("F0.2-ARCH-GATE-01/02/03 VERIFICADOS")
            && row.contains("52382021649")
            && row.contains("52383207583")
    }) {
        errors.push(
            "current §13 row for subphase 0.2 must show all three verified gates and both CI runs"
                .to_owned(),
        );
    }
    if !advancement.contains("F0.2-ARCH-GATE-01/02/03")
        || !advancement.contains("52382021649")
        || !advancement.contains("52383207583")
    {
        errors.push(
            "docs/ESTADO-AVANCE.md must reference the verified architecture gates and both CI runs"
                .to_owned(),
        );
    }
    if !ownership.contains("F0.2-ARCH-GATE-03 is verified")
        || !ownership.contains("52382021649")
        || !ownership.contains("52383207583")
        || (accepted_phase
            && (!ownership.contains("F0-CIERRE-01 is verified")
                || !ownership.contains("Phase 0 is formally accepted")
                || !ownership.contains(accepted_main_sha)
                || !ownership.contains("52464048691")))
        || (pending_phase
            && (!ownership.contains("F0-CIERRE-01 remains pending")
                || !ownership.contains("Fase 0 remains open, not accepted")))
    {
        errors.push("architecture/data-ownership.yaml must agree with verified architecture evidence and the current Phase 0 acceptance state".to_owned());
    }
}

fn markdown_criterion_row<'a>(markdown: &'a str, id: &str) -> Option<&'a str> {
    markdown
        .lines()
        .find(|line| line.starts_with(&format!("| **{id}** |")))
}

fn validate_business_core_boundary(
    root: &Path,
    surfaces: Option<&serde_json::Value>,
    errors: &mut Vec<String>,
) {
    let manifest = read(root.join("backend/business-runtime/Cargo.toml"), errors);
    for required in [
        "ensambria-core-identity-auth-contracts =",
        "ensambria-core-tenancy-contracts =",
    ] {
        if !manifest
            .lines()
            .any(|line| line.trim_start().starts_with(required))
        {
            errors.push(format!(
                "backend/business-runtime/Cargo.toml must depend on CORE contract {required}"
            ));
        }
    }
    if manifest
        .lines()
        .any(|line| line.trim_start().starts_with("ensambria-core ="))
    {
        errors
            .push("backend/business-runtime/Cargo.toml depends on CORE implementation".to_owned());
    }

    let routes = read(root.join("backend/business-runtime/src/http.rs"), errors);
    for operation in [
        "register",
        "login",
        "verify_email",
        "request_recovery",
        "complete_recovery",
        "refresh_session",
        "verify_mfa_challenge",
        "resend_verification",
        "begin_totp_enrollment",
        "confirm_totp_enrollment",
        "disable_totp",
        "logout",
        "logout_all",
        "authenticate_bearer",
    ] {
        if !routes.contains(&format!(".{operation}(")) {
            errors.push(format!(
                "BUSINESS authentication route is missing CORE contract operation {operation}"
            ));
        }
    }
    let identity_proto = read(root.join("contracts/protobuf/ensambria/core/identity_authentication/v2/identity_authentication.proto"), errors);
    let identity_adapter = read(
        root.join("backend/core-identity-auth/src/identity_authentication/grpc.rs"),
        errors,
    );
    let identity_contract = read(
        root.join("backend/contracts/core-identity-auth-contracts/src/lib.rs"),
        errors,
    );
    let platform_core_consumer = read(
        root.join("backend/platform/src/core_authentication.rs"),
        errors,
    );
    for current_contract_type in ["IdentityAuthentication", "TenancyAccess"] {
        if !platform_core_consumer.contains(current_contract_type) {
            errors.push(format!(
                "PLATFORM CORE adapter does not consume the current typed {current_contract_type} contract"
            ));
        }
    }
    for obsolete_type in [
        "AuthenticatedIdentityResponse",
        "ActiveTenantMembershipResponse",
        "ActiveOrganizationResponse",
        "ActiveBranchResponse",
    ] {
        if backend_source_contains(root, obsolete_type, errors) {
            errors.push(format!(
                "obsolete CORE transport type {obsolete_type} remains in backend Rust sources"
            ));
        }
    }
    let identity_operations =
        inventory_surface_operations(root, surfaces, "core.identity-auth.grpc", errors);
    for operation in identity_operations {
        if !identity_proto.contains(&operation)
            || !identity_adapter.contains(&format!("Operation::{operation}"))
            || !identity_contract.contains(&format!("fn {}<'a>", to_snake_case(&operation)))
        {
            errors.push(format!("CORE identity operation {operation} is missing a versioned protobuf or server transport adapter"));
        }
    }
    let tenancy_proto = read(
        root.join("contracts/protobuf/ensambria/core/tenancy/v2/tenancy.proto"),
        errors,
    );
    let tenancy_adapter = read(
        root.join("backend/core-tenancy/src/tenancy_grpc.rs"),
        errors,
    );
    let tenancy_contract = read(
        root.join("backend/contracts/core-tenancy-contracts/src/lib.rs"),
        errors,
    );
    for operation in inventory_surface_operations(root, surfaces, "core.tenancy.grpc", errors) {
        let wire_name = to_pascal_case(&operation);
        if !tenancy_contract.contains(&format!("fn {operation}<'a>"))
            || !tenancy_adapter.contains(&operation)
            || !tenancy_proto.contains(&wire_name)
        {
            errors.push(format!("CORE tenancy operation {operation} is missing a contract, protobuf or server adapter"));
        }
    }
    for surface_id in [
        "business.core-identity-auth.grpc-client",
        "business.core-tenancy.grpc-client",
    ] {
        let Some(surface) = surfaces
            .and_then(|inventory| inventory.get("surfaces"))
            .and_then(serde_json::Value::as_array)
            .and_then(|items| {
                items
                    .iter()
                    .find(|item| inventory_string(item, "id") == Some(surface_id))
            })
        else {
            errors.push(format!(
                "canonical surfaces inventory is missing {surface_id}"
            ));
            continue;
        };
        let Some(source) = inventory_string(surface, "source") else {
            errors.push(format!("{surface_id} is missing source"));
            continue;
        };
        let adapter = read(root.join(source), errors);
        let expected_adapter = if surface_id.contains("identity-auth") {
            "GrpcIdentityAuthentication"
        } else {
            "GrpcTenancyAccess"
        };
        if !adapter.contains(expected_adapter) {
            errors.push(format!(
                "{surface_id} has no CORE transport adapter in {source}"
            ));
        }
        let Some(contract_source) = inventory_string(surface, "contract_source") else {
            errors.push(format!("{surface_id} is missing contract_source"));
            continue;
        };
        let contract = read(root.join(contract_source), errors);
        for operation in surface_operations(surface, errors) {
            let contract_file = inventory_string(surface, "contract_proto").unwrap_or_default();
            let proto = read(root.join(contract_file), errors);
            let method = to_snake_case(&operation);
            if !proto.contains(&to_pascal_case(&operation))
                || !contract.contains(&format!("fn {method}<'a>"))
            {
                errors.push(format!("{surface_id} operation {operation} is missing from its adapter or versioned protobuf"));
            }
        }
    }
}

fn backend_source_contains(root: &Path, needle: &str, errors: &mut Vec<String>) -> bool {
    rust_files(root.join("backend"), errors)
        .into_iter()
        .any(|path| read(path, errors).contains(needle))
}

fn inventory_surface_operations(
    root: &Path,
    surfaces: Option<&serde_json::Value>,
    id: &str,
    errors: &mut Vec<String>,
) -> Vec<String> {
    let Some(surface) = surfaces
        .and_then(|inventory| inventory.get("surfaces"))
        .and_then(serde_json::Value::as_array)
        .and_then(|items| {
            items
                .iter()
                .find(|item| inventory_string(item, "id") == Some(id))
        })
    else {
        errors.push(format!("canonical surfaces inventory is missing {id}"));
        return Vec::new();
    };
    let Some(adapter_source) = inventory_string(surface, "adapter_source") else {
        errors.push(format!("{id} is missing adapter_source"));
        return Vec::new();
    };
    if !root.join(adapter_source).is_file() {
        errors.push(format!("{id} adapter source is missing: {adapter_source}"));
    }
    surface_operations(surface, errors)
}

fn surface_operations(surface: &serde_json::Value, errors: &mut Vec<String>) -> Vec<String> {
    let Some(operations) = surface
        .get("operations")
        .and_then(serde_json::Value::as_array)
    else {
        errors.push(format!(
            "{} is missing its canonical operations list",
            inventory_string(surface, "id").unwrap_or("surface")
        ));
        return Vec::new();
    };
    operations
        .iter()
        .filter_map(|operation| operation.as_str().map(str::to_owned))
        .collect()
}

fn to_snake_case(value: &str) -> String {
    let mut result = String::new();
    for (index, character) in value.chars().enumerate() {
        if character.is_uppercase() && index > 0 {
            result.push('_');
        }
        result.extend(character.to_lowercase());
    }
    result
}

fn to_pascal_case(value: &str) -> String {
    value
        .split('_')
        .map(|part| {
            let mut characters = part.chars();
            characters
                .next()
                .map(|first| first.to_uppercase().collect::<String>() + characters.as_str())
                .unwrap_or_default()
        })
        .collect()
}

fn require_file(root: &Path, relative: impl AsRef<Path>, errors: &mut Vec<String>) {
    let path = root.join(relative.as_ref());
    if !path.is_file() {
        errors.push(format!(
            "required file is missing: {}",
            relative.as_ref().display()
        ));
    }
}

fn load_ownership_inventory(root: &Path, errors: &mut Vec<String>) -> Option<serde_json::Value> {
    let path = root.join("architecture/data-ownership.yaml");
    let content = match fs::read_to_string(&path) {
        Ok(content) => content,
        Err(error) => {
            errors.push(format!("cannot read {}: {error}", path.display()));
            return None;
        }
    };
    let inventory = match yaml_serde::from_str::<serde_json::Value>(&content) {
        Ok(inventory) => inventory,
        Err(error) => {
            errors.push(format!("cannot parse {}: {error}", path.display()));
            return None;
        }
    };
    validate_ownership_inventory(&inventory, errors);
    Some(inventory)
}

fn load_inventory(
    root: &Path,
    relative: &str,
    entries_key: &str,
    errors: &mut Vec<String>,
) -> Option<serde_json::Value> {
    let path = root.join(relative);
    let content = match fs::read_to_string(&path) {
        Ok(content) => content,
        Err(error) => {
            errors.push(format!("cannot read {}: {error}", path.display()));
            return None;
        }
    };
    let inventory = match yaml_serde::from_str::<serde_json::Value>(&content) {
        Ok(inventory) => inventory,
        Err(error) => {
            errors.push(format!("cannot parse {}: {error}", path.display()));
            return None;
        }
    };
    if inventory.get("version").and_then(serde_json::Value::as_u64) != Some(1) {
        errors.push(format!("{relative} must declare version: 1"));
    }
    if !inventory
        .get(entries_key)
        .is_some_and(serde_json::Value::is_array)
    {
        errors.push(format!("{relative} must contain a {entries_key} list"));
    }
    Some(inventory)
}

fn validate_canonical_inventories(
    root: &Path,
    ownership: Option<&serde_json::Value>,
    surfaces: Option<&serde_json::Value>,
    events: Option<&serde_json::Value>,
    runtime: Option<&serde_json::Value>,
    traceability: Option<&serde_json::Value>,
    errors: &mut Vec<String>,
) {
    let module_ids: std::collections::BTreeSet<_> = ownership_modules(ownership)
        .into_iter()
        .filter_map(|module| inventory_string(module, "id"))
        .collect();
    if let Some(platform) = runtime
        .and_then(|inventory| inventory.get("artifacts"))
        .and_then(serde_json::Value::as_array)
        .and_then(|artifacts| {
            artifacts
                .iter()
                .find(|artifact| inventory_string(artifact, "id") == Some("platform"))
        })
    {
        let pools = platform
            .get("module_pools")
            .and_then(serde_json::Value::as_array);
        let mut pool_modules = std::collections::BTreeSet::new();
        if let Some(pools) = pools {
            for pool in pools {
                let module = inventory_string(pool, "module").unwrap_or_default();
                if !module_ids.contains(module) {
                    errors.push(format!(
                        "PLATFORM runtime pool references unknown owner module {module}"
                    ));
                }
                if !pool_modules.insert(module) {
                    errors.push(format!(
                        "PLATFORM runtime declares duplicate pool for {module}"
                    ));
                }
                for field in ["runtime_role", "database_url_env", "max_connections_env"] {
                    if inventory_string(pool, field).is_none() {
                        errors.push(format!(
                            "PLATFORM runtime pool for {module} is missing {field}"
                        ));
                    }
                }
                if let Some(owner) = ownership_modules(ownership)
                    .into_iter()
                    .find(|owner| inventory_string(owner, "id") == Some(module))
                    && inventory_string(owner, "runtime_role")
                        != inventory_string(pool, "runtime_role")
                {
                    errors.push(format!(
                        "PLATFORM runtime pool for {module} uses a role different from canonical SQL ownership"
                    ));
                }
            }
        } else {
            errors.push("PLATFORM runtime is missing its module_pools inventory".to_owned());
        }
        for module in [
            "platform.product-catalog",
            "platform.commercial-policies-monetization",
            "platform.saas-subscriptions",
        ] {
            if !pool_modules.contains(module) {
                errors.push(format!(
                    "PLATFORM runtime is missing the dedicated pool for {module}"
                ));
            }
        }
    }
    for module in ownership_modules(ownership) {
        let Some(id) = inventory_string(module, "id") else {
            continue;
        };
        for field in [
            "implementation_package",
            "implementation_manifest",
            "implementation_entry",
        ] {
            if inventory_string(module, field).is_none() {
                errors.push(format!("{id} is missing canonical {field}"));
            }
        }
        if let (Some(package), Some(manifest), Some(entry)) = (
            inventory_string(module, "implementation_package"),
            inventory_string(module, "implementation_manifest"),
            inventory_string(module, "implementation_entry"),
        ) {
            let manifest_text = read(root.join(manifest), errors);
            if !manifest_text
                .lines()
                .any(|line| line.trim() == format!("name = \"{package}\""))
            {
                errors.push(format!(
                    "{id} implementation manifest does not declare {package}"
                ));
            }
            require_file(root, entry, errors);
            if !read(root.join("Cargo.toml"), errors)
                .contains(manifest.trim_end_matches("/Cargo.toml"))
            {
                errors.push(format!("{id} owner crate is not a workspace member"));
            }
        }
    }

    for (relative, inventory, key) in [
        ("architecture/surfaces.yaml", surfaces, "surfaces"),
        ("architecture/events.yaml", events, "events"),
        ("architecture/runtime.yaml", runtime, "artifacts"),
        ("architecture/traceability.yaml", traceability, "traces"),
    ] {
        let Some(entries) = inventory
            .and_then(|value| value.get(key))
            .and_then(serde_json::Value::as_array)
        else {
            continue;
        };
        let mut ids = std::collections::BTreeSet::new();
        for entry in entries {
            let Some(id) = inventory_string(entry, "id") else {
                errors.push(format!("{relative} entries require id"));
                continue;
            };
            if !ids.insert(id) {
                errors.push(format!("{relative} contains duplicate id {id}"));
            }
            match key {
                "surfaces" => {
                    let module = inventory_string(entry, "module").unwrap_or_default();
                    if !module_ids.contains(module)
                        && inventory_string(entry, "status") != Some("not_implemented")
                    {
                        errors.push(format!(
                            "surface {id} references unknown owner module {module}"
                        ));
                    }
                    if let Some(source) = inventory_string(entry, "source") {
                        require_file(root, source, errors);
                        let source_text = read(root.join(source), errors);
                        if let Some(routes) =
                            entry.get("routes").and_then(serde_json::Value::as_array)
                        {
                            for route in routes.iter().filter_map(serde_json::Value::as_str) {
                                let path = route.split_whitespace().last().unwrap_or(route);
                                if !source_text.contains(path) {
                                    errors.push(format!(
                                        "surface {id} route {route} is absent from {source}"
                                    ));
                                }
                            }
                        }
                    } else if inventory_string(entry, "status") != Some("not_implemented") {
                        errors.push(format!("implemented surface {id} has no source"));
                    }
                    if let Some(proto) = inventory_string(entry, "contract_proto") {
                        require_file(root, proto, errors);
                    }
                }
                "events" => {
                    let owner = inventory_string(entry, "owner_module").unwrap_or_default();
                    if !module_ids.contains(owner) {
                        errors.push(format!("event {id} has unknown owner {owner}"));
                    }
                    for field in ["producer", "relay"] {
                        if let Some(path) = inventory_string(entry, field) {
                            require_file(root, path, errors);
                        }
                    }
                    if let Some(consumer) = inventory_string(entry, "consumer") {
                        require_file(root, consumer, errors);
                    }
                    let status = inventory_string(entry, "status").unwrap_or_default();
                    if status == "implemented"
                        && ["outbox", "subject", "consumer_module", "consumer", "inbox"]
                            .iter()
                            .any(|field| entry.get(field).is_none_or(serde_json::Value::is_null))
                    {
                        errors.push(format!("implemented event {id} lacks its durable chain"));
                    }
                }
                "artifacts" => {
                    for field in ["manifest", "source"] {
                        if let Some(path) = inventory_string(entry, field) {
                            require_file(root, path, errors);
                        }
                    }
                    if let Some(unit) = inventory_string(entry, "unit") {
                        require_file(root, unit, errors);
                    }
                    if inventory_string(entry, "status") == Some("active") {
                        errors.push(format!("runtime artifact {id} cannot claim active without SHA-bound release evidence"));
                    }
                }
                "traces" => {
                    for field in ["requirement", "owner", "evidence", "status"] {
                        if inventory_string(entry, field).is_none() {
                            errors.push(format!("trace {id} is missing {field}"));
                        }
                    }
                    for field in ["cases", "tests"] {
                        if !entry.get(field).is_some_and(serde_json::Value::is_array) {
                            errors.push(format!("trace {id} is missing {field} list"));
                        }
                    }
                    if inventory_string(entry, "status") == Some("verified") {
                        let evidence = inventory_string(entry, "evidence").unwrap_or_default();
                        let has_sha = evidence.split_whitespace().any(|part| {
                            part.len() == 40 && part.bytes().all(|byte| byte.is_ascii_hexdigit())
                        });
                        let has_run = evidence.split_whitespace().any(|part| {
                            part.len() >= 8 && part.bytes().all(|byte| byte.is_ascii_digit())
                        });
                        if !has_sha || !has_run {
                            errors.push(format!(
                                "trace {id} is verified without a CI run number and exact SHA"
                            ));
                        }
                    }
                }
                _ => unreachable!(),
            }
        }
    }
    validate_bff_frontend_inventory(root, surfaces, errors);
}

fn validate_bff_frontend_inventory(
    root: &Path,
    inventory: Option<&serde_json::Value>,
    errors: &mut Vec<String>,
) {
    let bffs = inventory
        .and_then(|value| value.get("bffs"))
        .and_then(serde_json::Value::as_array);
    let Some(bffs) = bffs else {
        errors.push("canonical surfaces inventory must declare a bffs list".to_owned());
        return;
    };

    let expected_bffs = [
        (
            "product.bff.beauty-wellness",
            "PRODUCT",
            "product",
            "apps/bffs/products/beauty-wellness",
            "independent_application",
            &["CORE", "BUSINESS", "PLATFORM"][..],
            &[
                "ensambria-business",
                "ensambria-tenant-portal",
                "ensambria-app",
            ][..],
        ),
        (
            "public.bff.discovery",
            "PUBLIC",
            "public_discovery",
            "bff-public",
            "independent_application",
            &["PUBLIC"][..],
            &["ensambria-marketplace", "ensambria-app"][..],
        ),
        (
            "platform.admin.bff",
            "PLATFORM",
            "platform_admin",
            "backend/platform",
            "integrated_in_platform",
            &["PLATFORM", "CORE", "BUSINESS", "PUBLIC"][..],
            &["ensambria-platform-admin"][..],
        ),
    ];
    let mut bff_ids = std::collections::BTreeSet::new();
    for bff in bffs {
        let id = inventory_string(bff, "id").unwrap_or_default();
        if id.is_empty() {
            errors.push("BFF inventory entries require id".to_owned());
            continue;
        }
        if !bff_ids.insert(id) {
            errors.push(format!("BFF inventory contains duplicate id {id}"));
        }
        for field in [
            "owner",
            "kind",
            "repository_path",
            "hosting",
            "transport",
            "status",
            "decision_ref",
        ] {
            if inventory_string(bff, field).is_none() {
                errors.push(format!("BFF {id} is missing {field}"));
            }
        }
        if inventory_string(bff, "status") != Some("not_implemented") {
            errors.push(format!(
                "BFF {id} must remain not_implemented until its executable app is delivered"
            ));
        }
        if bff
            .get("direct_store_access")
            .and_then(serde_json::Value::as_bool)
            != Some(false)
        {
            errors.push(format!(
                "BFF {id} must not access PostgreSQL, Redis or NATS directly"
            ));
        }
        if bff
            .get("owns_domain_rules")
            .and_then(serde_json::Value::as_bool)
            != Some(false)
        {
            errors.push(format!("BFF {id} must not own backend domain rules"));
        }
        let contracts = bff
            .get("authorized_backend_contracts")
            .and_then(serde_json::Value::as_array);
        if !contracts.is_some_and(|items| {
            !items.is_empty() && items.iter().all(serde_json::Value::is_string)
        }) {
            errors.push(format!(
                "BFF {id} must declare authorized backend contracts"
            ));
        }
        if let Some(reference) = inventory_string(bff, "decision_ref") {
            require_file(root, reference, errors);
        }
    }
    if bff_ids.len() != expected_bffs.len() {
        errors.push(format!(
            "BFF inventory must contain exactly {} approved boundaries",
            expected_bffs.len()
        ));
    }
    for (id, owner, kind, path, hosting, contracts, consumers) in expected_bffs {
        let entry = bffs
            .iter()
            .find(|entry| inventory_string(entry, "id") == Some(id));
        let Some(entry) = entry else {
            errors.push(format!("canonical BFF inventory is missing {id}"));
            continue;
        };
        if inventory_string(entry, "owner") != Some(owner)
            || inventory_string(entry, "kind") != Some(kind)
            || inventory_string(entry, "repository_path") != Some(path)
            || inventory_string(entry, "hosting") != Some(hosting)
            || inventory_string(entry, "transport") != Some("http_openapi")
        {
            errors.push(format!(
                "{id} owner, repository path or hosting differs from the approved ADRs"
            ));
        }
        let actual_contracts = entry
            .get("authorized_backend_contracts")
            .and_then(serde_json::Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(serde_json::Value::as_str)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        if actual_contracts.as_slice() != contracts {
            errors.push(format!(
                "{id} authorized backend contract list differs from the approved topology"
            ));
        }
        let actual_consumers = entry
            .get("consumers")
            .and_then(serde_json::Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(serde_json::Value::as_str)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        if actual_consumers.as_slice() != consumers {
            errors.push(format!(
                "{id} consumer list differs from the approved topology"
            ));
        }
    }

    let frontends = inventory
        .and_then(|value| value.get("frontends"))
        .and_then(serde_json::Value::as_array);
    let Some(frontends) = frontends else {
        errors.push("canonical surfaces inventory must declare a frontends list".to_owned());
        return;
    };
    let expected_frontends: [(&str, &str, &[&str]); 6] = [
        (
            "ensambria-business",
            "Flutter + Dart",
            &["product.bff.beauty-wellness"],
        ),
        (
            "ensambria-tenant-portal",
            "React + TypeScript + Next.js",
            &["product.bff.beauty-wellness"],
        ),
        (
            "ensambria-app",
            "Flutter + Dart",
            &["product.bff.beauty-wellness", "public.bff.discovery"],
        ),
        (
            "ensambria-marketplace",
            "React + TypeScript + Next.js",
            &["public.bff.discovery"],
        ),
        (
            "ensambria-platform-admin",
            "React + TypeScript + Next.js",
            &["platform.admin.bff"],
        ),
        (
            "ensambria-corporate",
            "React + TypeScript + Next.js",
            &[] as &[&str],
        ),
    ];
    let mut frontend_ids = std::collections::BTreeSet::new();
    for frontend in frontends {
        let id = inventory_string(frontend, "id").unwrap_or_default();
        if id.is_empty() {
            errors.push("frontend inventory entries require id".to_owned());
            continue;
        }
        if !frontend_ids.insert(id) {
            errors.push(format!("frontend inventory contains duplicate id {id}"));
        }
        for field in [
            "technology",
            "audience",
            "delivery",
            "status",
            "decision_ref",
        ] {
            if inventory_string(frontend, field).is_none() {
                errors.push(format!("frontend {id} is missing {field}"));
            }
        }
        if inventory_string(frontend, "status") != Some("not_implemented") {
            errors.push(format!(
                "frontend {id} must remain not_implemented until its executable app is delivered"
            ));
        }
        let refs = frontend
            .get("entry_bffs")
            .and_then(serde_json::Value::as_array);
        if !refs.is_some_and(|items| items.iter().all(serde_json::Value::is_string)) {
            errors.push(format!(
                "frontend {id} must declare entry_bffs as a string list"
            ));
        } else if let Some(refs) = refs {
            for reference in refs.iter().filter_map(serde_json::Value::as_str) {
                if !bff_ids.contains(reference) {
                    errors.push(format!("frontend {id} references unknown BFF {reference}"));
                }
            }
        }
        if let Some(reference) = inventory_string(frontend, "decision_ref") {
            require_file(root, reference, errors);
        }
    }
    if frontend_ids.len() != expected_frontends.len() {
        errors.push(format!(
            "frontend inventory must contain exactly {} approved applications",
            expected_frontends.len()
        ));
    }
    for (id, technology, expected_refs) in expected_frontends {
        let entry = frontends
            .iter()
            .find(|entry| inventory_string(entry, "id") == Some(id));
        let Some(entry) = entry else {
            errors.push(format!("canonical frontend inventory is missing {id}"));
            continue;
        };
        if inventory_string(entry, "technology") != Some(technology) {
            errors.push(format!("{id} technology differs from ADR-0006"));
        }
        let actual_refs = entry
            .get("entry_bffs")
            .and_then(serde_json::Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(serde_json::Value::as_str)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        if actual_refs.as_slice() != expected_refs {
            errors.push(format!("{id} BFF mapping differs from ADR-0004/0006"));
        }
    }
    if let Some(corporate) = frontends
        .iter()
        .find(|entry| inventory_string(entry, "id") == Some("ensambria-corporate"))
        && (inventory_string(corporate, "delivery") != Some("static_or_authorized_public_contract")
            || inventory_string(corporate, "content_owner") != Some("PLATFORM"))
    {
        errors.push("ENSAMBRIA Corporate must remain PLATFORM-owned static/public-contract content, not a product BFF consumer".to_owned());
    }
}

fn ownership_modules(inventory: Option<&serde_json::Value>) -> Vec<&serde_json::Value> {
    inventory
        .and_then(|value| value.get("modules"))
        .and_then(serde_json::Value::as_array)
        .map(|modules| modules.iter().collect())
        .unwrap_or_default()
}

fn inventory_string<'a>(value: &'a serde_json::Value, field: &str) -> Option<&'a str> {
    value.get(field).and_then(serde_json::Value::as_str)
}

fn validate_ownership_inventory(inventory: &serde_json::Value, errors: &mut Vec<String>) {
    if inventory.get("version").and_then(serde_json::Value::as_u64) != Some(1) {
        errors.push("ownership inventory must declare version: 1".to_owned());
    }
    let Some(modules) = inventory
        .get("modules")
        .and_then(serde_json::Value::as_array)
    else {
        errors.push("ownership inventory must declare a modules list".to_owned());
        return;
    };
    if modules.is_empty() {
        errors.push("ownership inventory contains no modules".to_owned());
        return;
    }

    let mut ids = std::collections::BTreeSet::new();
    let mut schemas = std::collections::BTreeSet::new();
    let mut module_ids = std::collections::BTreeSet::new();
    for (index, module) in modules.iter().enumerate() {
        let label = format!("ownership inventory module[{}]", index + 1);
        let Some(module) = module.as_object() else {
            errors.push(format!("{label} must be a mapping"));
            continue;
        };
        for field in [
            "id",
            "backend",
            "context",
            "schema",
            "schema_owner_role",
            "runtime_role",
            "contract_package",
            "contract_manifest",
            "contract_proto",
            "contract_implementation_file",
            "contract_implementation",
        ] {
            if !module
                .get(field)
                .and_then(serde_json::Value::as_str)
                .is_some_and(|v| !v.trim().is_empty())
            {
                errors.push(format!("{label} is missing non-empty {field}"));
            }
        }
        if let Some(id) = module.get("id").and_then(serde_json::Value::as_str) {
            if !ids.insert(id) {
                errors.push(format!("ownership inventory has duplicate module id {id}"));
            }
            module_ids.insert(id.to_owned());
        }
        if let Some(schema) = module.get("schema").and_then(serde_json::Value::as_str)
            && !schemas.insert(schema)
        {
            errors.push(format!("ownership inventory has duplicate schema {schema}"));
        }
        for section in [
            "tables",
            "views",
            "sequences",
            "functions",
            "triggers",
            "policies",
        ] {
            let Some(items) = module.get(section) else {
                continue;
            };
            if items.is_null() {
                continue;
            }
            let Some(items) = items.as_array() else {
                errors.push(format!("{label}.{section} must be a list"));
                continue;
            };
            let mut unique = std::collections::BTreeSet::new();
            for item in items {
                let Some(name) = item.as_str() else {
                    errors.push(format!("{label}.{section} entries must be strings"));
                    continue;
                };
                if !unique.insert(name) {
                    errors.push(format!("{label}.{section} contains duplicate {name}"));
                }
            }
        }
    }

    for module in modules {
        let Some(id) = module.get("id").and_then(serde_json::Value::as_str) else {
            continue;
        };
        let Some(dependencies) = module.get("contract_dependencies") else {
            continue;
        };
        let Some(dependencies) = dependencies.as_array() else {
            errors.push(format!("{id}.contract_dependencies must be a list"));
            continue;
        };
        let mut unique = std::collections::BTreeSet::new();
        for dependency in dependencies {
            let Some(dependency) = dependency.as_str() else {
                errors.push(format!(
                    "{id}.contract_dependencies entries must be strings"
                ));
                continue;
            };
            if !unique.insert(dependency) {
                errors.push(format!(
                    "{id}.contract_dependencies contains duplicate {dependency}"
                ));
            }
            if !module_ids.contains(dependency) {
                errors.push(format!(
                    "{id} depends on unknown module contract {dependency}"
                ));
            }
        }
    }
}

fn validate_sql_ownership_inventory(
    root: &Path,
    inventory: &serde_json::Value,
    errors: &mut Vec<String>,
) {
    let serialized = match serde_json::to_vec(inventory) {
        Ok(serialized) => serialized,
        Err(error) => {
            errors.push(format!(
                "cannot serialize loaded ownership inventory: {error}"
            ));
            return;
        }
    };
    let mut child = match Command::new("python3")
        .arg("scripts/ci/check-sql-ownership-inventory.py")
        .current_dir(root)
        .stdin(Stdio::piped())
        .spawn()
    {
        Ok(child) => child,
        Err(error) => {
            errors.push(format!(
                "cannot execute SQL ownership inventory validator: {error}"
            ));
            return;
        }
    };
    if let Some(mut stdin) = child.stdin.take()
        && let Err(error) = stdin.write_all(&serialized)
    {
        errors.push(format!(
            "cannot pass loaded ownership inventory to SQL validator: {error}"
        ));
        let _ = child.kill();
        let _ = child.wait();
        return;
    }
    match child.wait() {
        Ok(status) if status.success() => {}
        Ok(status) => errors.push(format!(
            "SQL ownership inventory validation failed with status {status}"
        )),
        Err(error) => errors.push(format!(
            "cannot wait for SQL ownership inventory validator: {error}"
        )),
    }
}

fn read(path: PathBuf, errors: &mut Vec<String>) -> String {
    match fs::read_to_string(&path) {
        Ok(content) => content,
        Err(error) => {
            errors.push(format!("cannot read {}: {error}", path.display()));
            String::new()
        }
    }
}

fn rust_files(path: PathBuf, errors: &mut Vec<String>) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let entries = match fs::read_dir(&path) {
        Ok(entries) => entries,
        Err(error) => {
            errors.push(format!("cannot list {}: {error}", path.display()));
            return files;
        }
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            files.extend(rust_files(path, errors));
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            files.push(path);
        }
    }
    files
}

#[cfg(test)]
mod tests {
    use super::{
        validate_bff_frontend_inventory, validate_business_core_boundary,
        validate_ownership_inventory, validate_phase0_gate_statuses,
    };
    use std::path::Path;

    #[test]
    fn business_runtime_uses_all_core_contract_adapters_and_preserves_routes() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("workspace root");
        let surfaces_content = std::fs::read_to_string(root.join("architecture/surfaces.yaml"))
            .expect("canonical surfaces inventory");
        let surfaces = yaml_serde::from_str::<serde_json::Value>(&surfaces_content)
            .expect("valid canonical surfaces inventory");
        let mut errors = Vec::new();
        validate_business_core_boundary(root, Some(&surfaces), &mut errors);
        assert!(errors.is_empty(), "{errors:#?}");
    }

    #[test]
    fn canonical_bff_frontend_inventory_matches_approved_product_boundaries() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("workspace root");
        let content = std::fs::read_to_string(root.join("architecture/surfaces.yaml"))
            .expect("canonical surfaces inventory");
        let inventory = yaml_serde::from_str::<serde_json::Value>(&content)
            .expect("valid canonical surfaces inventory");
        let mut errors = Vec::new();

        validate_bff_frontend_inventory(root, Some(&inventory), &mut errors);

        assert!(errors.is_empty(), "{errors:#?}");
    }

    #[test]
    fn canonical_bff_inventory_rejects_direct_store_access() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("workspace root");
        let content = std::fs::read_to_string(root.join("architecture/surfaces.yaml"))
            .expect("canonical surfaces inventory");
        let mut inventory = yaml_serde::from_str::<serde_json::Value>(&content)
            .expect("valid canonical surfaces inventory");
        inventory["bffs"][0]["direct_store_access"] = serde_json::Value::Bool(true);
        let mut errors = Vec::new();

        validate_bff_frontend_inventory(root, Some(&inventory), &mut errors);

        assert!(
            errors
                .iter()
                .any(|error| error.contains("BFF product.bff.beauty-wellness must not access")),
            "{errors:#?}"
        );
    }

    #[test]
    fn ownership_inventory_rejects_unknown_contract_dependencies() {
        let inventory = serde_json::json!({
            "version": 1,
            "modules": [{
                "id": "core.identity-authentication",
                "backend": "CORE",
                "context": "identity-authentication",
                "schema": "core_identity_auth",
                "schema_owner_role": "core_identity_auth_schema_owner",
                "runtime_role": "core_identity_auth_runtime",
                "contract_package": "ensambria-core-identity-auth-contracts",
                "contract_manifest": "backend/contracts/core-identity-auth-contracts",
                "contract_proto": "contracts/protobuf/ensambria/core/identity_authentication/v2/identity_authentication.proto",
                "contract_implementation_file": "backend/core-identity-auth/src/identity_authentication/service.rs",
                "contract_implementation": "IdentityAuthentication for AuthenticationService",
                "implementation_manifest": "backend/core-identity-auth/Cargo.toml",
                "contract_dependencies": ["missing.module"]
            }]
        });
        let mut errors = Vec::new();

        validate_ownership_inventory(&inventory, &mut errors);

        assert!(
            errors
                .iter()
                .any(|error| error.contains("unknown module contract missing.module"))
        );
    }

    #[test]
    fn ownership_inventory_rejects_duplicate_schema_owners() {
        let inventory = serde_json::json!({
            "version": 1,
            "modules": [
                {"id": "core.first", "schema": "shared"},
                {"id": "core.second", "schema": "shared"}
            ]
        });
        let mut errors = Vec::new();

        validate_ownership_inventory(&inventory, &mut errors);

        assert!(
            errors
                .iter()
                .any(|error| error.contains("duplicate schema shared"))
        );
    }

    #[test]
    fn phase_zero_gate_validator_requires_exact_owner_acceptance_before_closure() {
        let ids = [
            "F0.2-ARCH-GATE-01",
            "F0.2-ARCH-GATE-02",
            "F0.2-ARCH-GATE-03",
        ];
        let architecture_evidence = "PR #96 head b41356d42ed60c7d31ace04c7f10a340d4c79ae2 https://github.com/programadorkevinsvega-sys/ENSAMBRIA/actions/runs/52382021649; merge f8ca762a69ebcd84f8944ecaf954df28021f3026 https://github.com/programadorkevinsvega-sys/ENSAMBRIA/actions/runs/52383207583";
        let accepted_sha = "905aac01b08100b329c97326eda0edf1ad6f1b41";
        let owner_evidence = "PR #106 head SHA 57a48215da95f0e17a6f8b835912512f5e4bd903 run 52461334236 PASS; merged main SHA 905aac01b08100b329c97326eda0edf1ad6f1b41 post-merge CI run 52464048691 PASS; explicit project-owner acceptance recorded 2026-12-29";
        let mut traces = ids
            .iter()
            .map(|id| {
                serde_json::json!({
                    "id": id,
                    "status": "verified",
                    "evidence": architecture_evidence
                })
            })
            .collect::<Vec<_>>();
        traces.push(serde_json::json!({
            "id": "F0.10-ACTA-C1",
            "status": "verified",
            "evidence": owner_evidence
        }));
        traces.push(serde_json::json!({
            "id": "F0-CIERRE-01",
            "status": "verified",
            "accepted_sha": accepted_sha,
            "accepted_on": "2026-12-29",
            "owner_acceptance_status": "accepted",
            "acceptance_record": "Project owner explicitly accepted the §14 exit act for this exact main SHA in the project conversation on 2026-12-29.",
            "requirement": "Explicit owner acceptance for the exact verified Phase 0 SHA",
            "owner": "project-owner",
            "cases": ["Owner accepts the act after reviewing exact evidence", "Closure cannot be inferred from CI or merge"],
            "tests": ["CI traceability gate", "explicit owner acceptance record"],
            "evidence": owner_evidence
        }));
        let inventory = serde_json::json!({ "traces": traces });
        let criteria = format!(
            "{}\n{}\n{}\n| **F0.10-ACTA-C1** | Acta | **VERIFICADO** | {owner_evidence} |\n| **F0-CIERRE-01** | Cierre | **VERIFICADO** | {owner_evidence} |",
            ids.iter()
                .map(|id| format!(
                    "| **{id}** | criterio | **VERIFICADO** | {architecture_evidence} |"
                ))
                .collect::<Vec<_>>()
                .join("\n"),
            "",
            ""
        );
        let roadmap = "Fase 0 fue **ACEPTADA FORMALMENTE el 2026-12-29**";
        let advancement = "Fase 0 está ACEPTADA FORMALMENTE — CERRADA; F0.2-ARCH-GATE-01/02/03 52382021649 52383207583";
        let registry = "## 13. Reconciliación y evidencia base\n| 0.2 Topología y ownership | F0.2-ARCH-GATE-01/02/03 VERIFICADOS | 52382021649 52383207583 |\n## 14. Reconciliación final de brechas y acta de salida\n**Estado de fase:** **ACEPTADA FORMALMENTE — CERRADA EL 2026-12-29**";
        let ownership = "F0.2-ARCH-GATE-03 is verified; F0-CIERRE-01 is verified; Phase 0 is formally accepted; 905aac01b08100b329c97326eda0edf1ad6f1b41; 52382021649 52383207583 52464048691";
        let mut errors = Vec::new();

        validate_phase0_gate_statuses(
            Some(&inventory),
            &criteria,
            roadmap,
            advancement,
            registry,
            ownership,
            &mut errors,
        );
        assert!(errors.is_empty(), "{errors:#?}");

        let mut drifted_gate = inventory.clone();
        drifted_gate["traces"][2]["status"] = serde_json::Value::String("pending".to_owned());
        let mut errors = Vec::new();
        validate_phase0_gate_statuses(
            Some(&drifted_gate),
            &criteria,
            roadmap,
            advancement,
            registry,
            ownership,
            &mut errors,
        );
        assert!(
            errors
                .iter()
                .any(|error| error.contains("F0.2-ARCH-GATE-03 must be verified")),
            "{errors:#?}"
        );

        let mut wrong_sha = inventory.clone();
        wrong_sha["traces"][4]["accepted_sha"] =
            serde_json::Value::String("e556ffc562481b113348b307e8e6788e8797e68a".to_owned());
        let mut errors = Vec::new();
        validate_phase0_gate_statuses(
            Some(&wrong_sha),
            &criteria,
            roadmap,
            advancement,
            registry,
            ownership,
            &mut errors,
        );
        assert!(
            errors
                .iter()
                .any(|error| error.contains("consistently pending or verified")),
            "{errors:#?}"
        );

        let mut pending_trace = inventory.clone();
        pending_trace["traces"][4]["status"] = serde_json::Value::String("pending".to_owned());
        let pending_criteria = criteria.replace(
            "| **F0-CIERRE-01** | Cierre | **VERIFICADO**",
            "| **F0-CIERRE-01** | Cierre | **PENDIENTE**",
        );
        let pending_roadmap = "Fase 0 sigue ABIERTA — NO ACEPTADA";
        let pending_advancement = "Fase 0 permanece ABIERTA — NO ACEPTADA; F0.2-ARCH-GATE-01/02/03 52382021649 52383207583";
        let pending_registry = "## 13. Reconciliación y evidencia base\n| 0.2 Topología y ownership | F0.2-ARCH-GATE-01/02/03 VERIFICADOS | 52382021649 52383207583 |\n## 14. Reconciliación final de brechas y acta de salida\nFase 0 **ABIERTA — NO ACEPTADA COMO FASE**";
        let pending_ownership = "F0.2-ARCH-GATE-03 is verified; F0-CIERRE-01 remains pending; Fase 0 remains open, not accepted; 52382021649 52383207583";
        let mut errors = Vec::new();
        validate_phase0_gate_statuses(
            Some(&pending_trace),
            &pending_criteria,
            pending_roadmap,
            pending_advancement,
            pending_registry,
            pending_ownership,
            &mut errors,
        );
        assert!(errors.is_empty(), "{errors:#?}");
    }
}
