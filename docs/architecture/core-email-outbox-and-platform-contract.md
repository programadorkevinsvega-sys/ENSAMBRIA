# CORE transactional email and PLATFORM product policy

## Authentication composition and durable email

The production composition factory is `identity_authentication::production::authentication_service_from_env(pool)`. It constructs `AuthenticationService<OutboxEmailDelivery>`; production authentication must not instantiate the service with direct SMTP. The service persists verification and recovery tokens as hashes in CORE and enqueues the corresponding message in `core.email_outbox`.

Required authentication secrets/configuration are injected into the API process by the deployment secret manager:

- `CORE_MFA_ENCRYPTION_KEY_VERSION`
- `CORE_MFA_ENCRYPTION_KEY_HEX` (32-byte AES-256 key, 64 hexadecimal characters)
- `CORE_AUTH_RATE_LIMIT_SECRET_HEX` (at least 32 random bytes, hexadecimal)
- `CORE_PUBLIC_BASE_URL` (HTTPS origin)

The AES key is loaded from a secret-manager-provided environment variable and is not committed. This is an environment-backed key protector, not a native KMS/Vault integration; KMS/Vault key unwrap and rotation remain a deployment/security integration requirement before production acceptance.

## PostgreSQL role and schema provisioning before staging migrations

Staging PostgreSQL has five module schemas and dedicated identities. The restricted `core_migrator` login is **not** a database administrator: it must never create or alter roles, schemas, or database privileges. Provisioning is an explicit administrative operation, separate from migration execution.

The canonical administrative bootstrap is `backend/core/deployment/provision-module-ownership.sql`. It first requires these eight LOGIN identities to have been provisioned through the secret-management channel, with unique credentials and restricted attributes:

- `core_migrator`
- `core_identity_auth_runtime`, `core_tenancy_runtime`
- `business_establishment_catalog_runtime`
- `platform_product_catalog_runtime`, `platform_tenant_onboarding_runtime`
- `core_email_worker`, `core_outbox_relay`

The bootstrap deliberately does **not** create or rotate LOGIN passwords. If any login is absent or has unsafe attributes, it fails with the exact missing/invalid role names before changing schemas. It creates or repairs only the five NOLOGIN schema-owner roles: `core_identity_auth_schema_owner`, `core_tenancy_schema_owner`, `business_establishment_catalog_schema_owner`, `platform_product_catalog_schema_owner`, and `platform_tenant_onboarding_schema_owner`. Staging stores each login's credential JSON in its own SSM Parameter Store `SecureString` at `/ensambria/staging/postgres/credentials/<role>`; each parameter's `username` must match the PostgreSQL role name. The app-principal IAM Roles Anywhere identity reads only the configured staging parameter paths.

The bootstrap grants `core_migrator` membership only in the five schema-owner roles, creates and assigns ownership of the five canonical schemas, revokes database CREATE from `PUBLIC` and `core_migrator`, revokes schema access from `PUBLIC`, and grants only the cross-schema namespace usage required by CORE identity DDL. It verifies the exact five direct schema-owner memberships and rejects any additional role membership. It does not grant runtime table/function access; migrations own those narrowly scoped grants. It must not grant runtime roles to `core_migrator`.

Before applying migrations, the deployment must verify from PostgreSQL catalogs that all required roles exist with the expected LOGIN/NOLOGIN and restricted attributes; all five schemas have their dedicated owners; `core_migrator` is a member of exactly the five schema-owner roles and no runtime/worker roles; and the required database/schema privileges are present. A failed check must stop deployment before any migration runs and report the failed invariant, SQLSTATE, and missing role names without printing connection strings or secrets.

CORE's migration preflight currently verifies the CORE subset (`core_identity_auth` and `core_tenancy`) and requires `core_identity_auth_runtime`, `core_tenancy_runtime`, `core_email_worker`, and `core_outbox_relay`. BUSINESS and PLATFORM migrations must enforce their own owner/runtime subsets. The deployment-level catalog check is the cross-module source of truth for all five owners.

Never commit passwords or place them in CI logs.
## SMTP worker process

Build and run the separate `core-email-worker` binary. It connects using its own PostgreSQL login, polls every five seconds, and processes batches of 25. Before activating a release or applying either database migration, staging deployment validates SMTP using the worker binary's `--check-smtp-config` mode and the exact same systemd `EnvironmentFile`. If any required value is missing, still contains a `REPLACE_WITH` placeholder, or fails the runtime parser, deployment stops before migrations. A successful deployment enables and starts the worker with the other runtime services. Verify the Resend sending domain before deploying a populated SMTP configuration; the local preflight validates configuration shape but does not prove DNS verification, provider authentication, or real email delivery.

Before the first staging deployment, the database operator must provision the worker's dedicated login (the restricted migrator cannot create roles), grant database connection, and apply the outbox grants. The provisioned login's JSON credential record is stored as an SSM Parameter Store `SecureString` at `/ensambria/staging/postgres/credentials/core_email_worker`. The deployment verifies its presence and type without printing its value.

The worker's PostgreSQL pool limit is read from the SSM String parameter `/ensambria/staging/postgres/capacity/worker-pool-max`. PostgreSQL URLs and pool credentials are not entries in the shared `.env`. That file remains root-owned mode 0600 and carries only app settings and the SMTP configuration:

- `CORE_SMTP_HOST`
- `CORE_SMTP_PORT` (STARTTLS; Resend uses 587)
- `CORE_SMTP_USERNAME`
- `CORE_SMTP_PASSWORD`
- `CORE_SMTP_FROM`

The runtime, migrator, and email-worker systemd units load the same application `.env`, but receive the existing IAM Roles Anywhere `app-principal` identity via their systemd environment and a restricted local certificate group. Each process requests only its own SSM PostgreSQL role parameter; the shared IAM workload identity is used to authenticate to AWS, while PostgreSQL still enforces the distinct database login and grants. Direct URL variables remain available only in ephemeral CI/integration tests and are unset by staging systemd units.

The staging provider is Resend over SMTP; no provider-specific Rust SDK is required because the worker already uses the generic Lettre STARTTLS transport. Configure `smtp.resend.com`, port `587`, username `resend`, and a Resend API key as the SMTP password. Port 587 is intentional: the worker uses STARTTLS, while Resend's port 465 is implicit TLS and is not compatible with this STARTTLS transport. Create a Resend API key with sending permission limited to the verified sender domain, and set `CORE_SMTP_FROM` to an address on that verified domain.

Add the sending-domain records shown by Resend to the authoritative Cloudflare DNS zone, preserving each record's exact name and value. Do not change the registrar at IONOS or replace Cloudflare nameservers for this integration. Do not overwrite existing root MX records used to receive mail. If an SPF TXT record already exists at a hostname where Resend asks for one, merge the authorized senders into a single SPF policy rather than publishing multiple SPF records. Keep provider-specific MX/SPF records on the return-path hostname Resend specifies. Verify the domain in Resend before deploying the populated SMTP configuration.

The worker validates the SMTP configuration at startup and uses STARTTLS. CI's fake transport does not prove real provider delivery. Its PostgreSQL login is resolved from the `core_email_worker` SSM SecureString parameter, while SMTP settings remain application configuration supplied through the shared `.env`.

Messages are claimed with row locks and expiring leases, so crashed workers do not strand jobs. Failures are retried with exponential backoff, up to ten attempts; exhausted messages become `dead` for operator inspection. Delivery is at-least-once: a crash after SMTP accepts a message but before the database marks it sent can cause a duplicate. Message bodies contain short-lived links and are scrubbed after success or terminal failure; database access to the outbox must remain restricted.

The PostgreSQL integration test `authentication_outbox.rs` exercises the complete registration → outbox → worker → email verification and recovery request → outbox → worker → password reset path using a deterministic in-process delivery transport. The separate authentication integration suite exercises TOTP enrollment, challenge, recovery codes, replay rejection, and MFA disable. A real provider acceptance test still requires provisioned SMTP credentials and a controlled mailbox.

## CORE–PLATFORM contract enforcement

CORE must not query PLATFORM tables or create cross-schema foreign keys. Construct `PlatformProductPolicy` with the PLATFORM-owned `ProductCatalog` adapter and call `require_tenant_capability` before product-gated operations. The method:

1. Reads the tenant/product association under PostgreSQL tenant RLS.
2. Requires the association to be active and reads its pinned configuration version.
3. Resolves the active published product through PLATFORM's catalog API.
4. Requires the capability to be enabled and its contract version to match.

Domain resolution must use `resolve_domain`, which delegates normalization and verified-domain lookup to PLATFORM. PLATFORM and CORE pools use their respective least-privilege runtime identities.

CI's PostgreSQL integration job seeds a published PLATFORM product and exercises the CORE policy against that live PostgreSQL contract, including mismatched versions, unavailable capabilities, and tenant association.

## Redis shared-cache configuration

The shared cache reads `PLATFORM_REDIS_URL` and optional `PLATFORM_REDIS_POOL_SIZE` (default 4, maximum 64 connections per process). Set `ENSAMBRIA_ENV=production` in production deployments. In that mode startup rejects Redis URLs unless they use `rediss://` and include both an ACL username and password. Credentials must be injected by the deployment secret manager; do not commit them or place them in logs. Non-production environments may use an isolated `redis://` service.

The cache is an optimization only: PostgreSQL remains authoritative and PLATFORM falls back to PostgreSQL when Redis is unavailable. This client currently targets a Redis endpoint and does not implement Redis Sentinel discovery, Redis Cluster sharding, or managed failover orchestration; those capabilities must be supplied and tested by the deployment topology before claiming high availability or million-user capacity. Pool size is per process, so total Redis connections equal the configured pool multiplied by the number of service replicas.

## Runtime BUSINESS, Redis topologies and API entrypoint

The executable `ensambria-business` now serves the functional HTTP entrypoint. It composes the CORE authentication service and the BUSINESS establishment service in one process while retaining separate CORE and BUSINESS PostgreSQL pools and runtime roles. The first BUSINESS vertical slice is intentionally limited to tenant-scoped establishment listing/creation; the other module directories remain planned boundaries, not completed features.

BUSINESS endpoints require a valid CORE access token and `X-Tenant-Id`. The service verifies an active CORE tenant membership, validates organization/branch references through CORE, sets `app.tenant_id` transaction-locally, and relies on forced PostgreSQL RLS for BUSINESS row isolation. Redis caches only the establishment list for 10 seconds and is invalidated after creation. PostgreSQL remains authoritative.

Authentication endpoints are exposed from the same runtime, including registration, login, email verification/resend, recovery, refresh, MFA challenge/enrollment/disable, and logout. Redis is used for atomic cross-replica login/recovery/MFA throttling. If Redis is unavailable, CORE falls back to its PostgreSQL rate-limit function. Access tokens, refresh tokens, MFA secrets, and membership decisions are never cached.

### Redis topology selection

Set `PLATFORM_REDIS_MODE` to `direct` (default), `sentinel`, or `cluster`. Set `PLATFORM_REDIS_POOL_SIZE` to the per-process connection count (default 4, maximum 64).

- Direct: `PLATFORM_REDIS_URL=rediss://acl-user:secret@redis.example:6379/`.
- Sentinel: `PLATFORM_REDIS_SENTINEL_URLS` is a semicolon-separated list of authenticated Sentinel `rediss://` endpoints; `PLATFORM_REDIS_SENTINEL_MASTER_NAME` identifies the monitored primary; `PLATFORM_REDIS_USERNAME` and `PLATFORM_REDIS_PASSWORD` authenticate to the discovered data primary. Each operation requests the current primary from Sentinel, so the next operation rediscovers after failover.
- Cluster: `PLATFORM_REDIS_CLUSTER_URLS` is a semicolon-separated list of authenticated `rediss://` seed nodes. redis-rs discovers cluster slots and refreshes topology/reconnects when it observes topology changes.

In production set `ENSAMBRIA_ENV=production`. Production rejects non-TLS URLs or URLs without ACL credentials. Inject every credential from the secret manager; never commit it. Configure Sentinel with at least three independent Sentinel nodes and a primary plus replicas, or Redis Cluster with at least three primaries and replicas distributed across failure domains. Configure Redis persistence/replication and monitor replication lag, failovers, evictions, memory, command latency and connection saturation. These application clients implement topology discovery/routing; they do not provision Redis infrastructure or prove that a specific deployment has quorum, replicas, persistence or cross-zone resilience.

The staging k6 workflow is manually dispatched and requires `ENSAMBRIA_STAGING_FUNCTIONAL_URL`, `ENSAMBRIA_STAGING_TEST_TOKEN`, `ENSAMBRIA_STAGING_TEST_HEADERS_JSON` (including `X-Tenant-Id`), and optionally `ENSAMBRIA_STAGING_TEST_BODY_JSON`. It targets a real functional route over HTTPS, rejects health/metrics paths, and gates error rate and p95/p99 latency. A successful k6 run is still required before making a capacity claim; CI does not invent production credentials or run a synthetic health endpoint as a business benchmark.
