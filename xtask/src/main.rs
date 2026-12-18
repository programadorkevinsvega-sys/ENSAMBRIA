use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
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

    match Command::new("python3")
        .arg("scripts/ci/check-sql-ownership-inventory.py")
        .current_dir(root)
        .status()
    {
        Ok(status) if status.success() => {}
        Ok(status) => errors.push(format!(
            "SQL ownership inventory validation failed with status {status}"
        )),
        Err(error) => errors.push(format!(
            "cannot execute SQL ownership inventory validator: {error}"
        )),
    }

    let workspace = read(root.join("Cargo.toml"), &mut errors);
    let contracts = [
        (
            "ensambria-core-identity-auth-contracts",
            "backend/core-identity-auth-contracts",
        ),
        (
            "ensambria-core-tenancy-contracts",
            "backend/core-tenancy-contracts",
        ),
        (
            "ensambria-business-establishment-catalog-contracts",
            "backend/business-establishment-catalog-contracts",
        ),
        (
            "ensambria-platform-product-catalog-contracts",
            "backend/platform-product-catalog-contracts",
        ),
        (
            "ensambria-platform-tenant-onboarding-contracts",
            "backend/platform-tenant-onboarding-contracts",
        ),
    ];
    for (package_name, path) in contracts {
        if !workspace.contains(path) {
            errors.push(format!("{package_name} is not a workspace member"));
        }
        require_file(root, format!("{path}/Cargo.toml"), &mut errors);
        require_file(root, format!("{path}/src/lib.rs"), &mut errors);
    }

    let forbidden = [
        ("backend/business/Cargo.toml", "ensambria-core ="),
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

    let contract_implementations = [
        (
            "backend/core/src/identity_authentication/service.rs",
            "impl<D: EmailDelivery> IdentityAuthentication for AuthenticationService<D>",
        ),
        (
            "backend/core/src/tenancy_access.rs",
            "impl TenancyAccess for CoreTenancyAccess",
        ),
        (
            "backend/core/src/platform_product_catalog_grpc.rs",
            "impl ProductCatalogPort for GrpcPlatformProductCatalog",
        ),
        (
            "backend/business/src/service.rs",
            "impl EstablishmentCatalog for BusinessService",
        ),
        (
            "backend/platform/src/product_catalog.rs",
            "impl ProductCatalogPort for ProductCatalog",
        ),
        (
            "backend/platform/src/tenant_onboarding.rs",
            "impl TenantOnboarding for PlatformTenantOnboarding",
        ),
    ];
    for (source, implementation) in contract_implementations {
        let content = read(root.join(source), &mut errors);
        if !content.contains(implementation) {
            errors.push(format!(
                "{source} does not implement its declared public contract"
            ));
        }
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

    let ownership = read(root.join("architecture/data-ownership.yaml"), &mut errors);
    for schema in [
        "core_identity_auth",
        "core_tenancy",
        "business_establishment_catalog",
        "platform_product_catalog",
        "platform_tenant_onboarding",
    ] {
        if !ownership.contains(&format!("schema: {schema}")) {
            errors.push(format!("ownership inventory is missing schema {schema}"));
        }
    }

    require_file(root, "buf.yaml", &mut errors);
    require_file(root, "buf.gen.yaml", &mut errors);
    for proto in [
        "contracts/protobuf/ensambria/core/identity_authentication/v1/identity_authentication.proto",
        "contracts/protobuf/ensambria/core/tenancy/v1/tenancy.proto",
        "contracts/protobuf/ensambria/business/establishment_catalog/v1/establishment_catalog.proto",
        "contracts/protobuf/platform/product_catalog/v1/product_catalog.proto",
        "contracts/protobuf/ensambria/platform/tenant_onboarding/v1/tenant_onboarding.proto",
    ] {
        require_file(root, proto, &mut errors);
    }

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

    let business_service = read(root.join("backend/business/src/service.rs"), &mut errors);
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
        root.join("backend/platform/src/tenant_onboarding.rs"),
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

fn require_file(root: &Path, relative: impl AsRef<Path>, errors: &mut Vec<String>) {
    let path = root.join(relative.as_ref());
    if !path.is_file() {
        errors.push(format!(
            "required file is missing: {}",
            relative.as_ref().display()
        ));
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
