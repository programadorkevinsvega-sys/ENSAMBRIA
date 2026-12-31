# CORE transactional email and PLATFORM product policy

## Authentication composition and durable email

The production composition factory is `identity_authentication::production::authentication_service_from_env(pool)`. It constructs `AuthenticationService<OutboxEmailDelivery>`; production authentication must not instantiate the service with direct SMTP. The service persists verification and recovery tokens as hashes in CORE and enqueues the corresponding message in `core.email_outbox`.

Registration and verification-resend operations emit structured, privacy-safe CORE events after their decision/transaction: an enqueue success, an enqueue rollback, or a suppressed response reason (`identity_already_exists`, `no_pending_identity`, `token_not_issued`). These events must never include recipient addresses, token values, message bodies, or identity identifiers. The public registration/resend responses remain non-enumerating; HTTP 202 does not imply that a new Outbox row was created. A duplicate registration does not create another identity or another verification message, and a verified identity does not receive a new verification token.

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

## CORE email worker and provider selection

Build and run the separate `core-email-worker` binary. It connects using its own PostgreSQL login, polls every five seconds, and handles up to 25 messages per batch. It claims one Outbox row immediately before sending it rather than leasing a whole batch and processing it serially, so later rows do not lose their lease while waiting. The worker supports two delivery adapters behind the same CORE `EmailDelivery` contract:

- **`EMAIL_PROVIDER=smtp`:** generic SMTP with STARTTLS. It supports any compatible SMTP relay, including a provider associated with the organization's domain.
- **`EMAIL_PROVIDER=resend`:** Resend Email API over HTTPS using `POST https://api.resend.com/emails` and Bearer authentication.

If `EMAIL_PROVIDER` is absent, the worker defaults to `smtp` for backward compatibility. Only the exact lowercase values `smtp` and `resend` are accepted; any other value, including an empty value, fails startup. Selection is strict: the worker loads only the selected provider secret and does not fall back to the other adapter when configuration, authentication, or delivery fails. Change this non-secret setting in `/etc/apps/ensambria/core/.env`; the existing environment reload path restarts the worker. Each Outbox row is pinned to the first provider that claims it. The migration backfills legacy `pending`/`processing` rows to `smtp`, because that was the only transport before this selector existed. If pending or processing rows belong to a different provider than the selected value, the worker fails closed with `ProviderMismatch`; drain the old provider's queue before switching. Do not switch a pending SMTP row to Resend or vice versa, because that would bypass the original transport's delivery history. CORE API, BUSINESS and migration units explicitly remove `EMAIL_PROVIDER` from their process environments.

Provider credentials never belong in `.env`, systemd `Environment=` assignments, command-line arguments, repository files or logs. Store each provider's independent JSON `SecretString` in AWS Secrets Manager:

- SMTP: secret ID `ensambria/{environment}/core/email/smtp`; exact JSON fields `host`, numeric `port`, `username`, `password` and `from`.
- Resend API: secret ID `ensambria/{environment}/core/email/resend`; exact JSON fields `api_key` and `from`.

The staging email worker reads the shared `.env` only so systemd can supply the non-secret provider selector. Its `UnsetEnvironment` list removes all other CORE/BUSINESS settings, MFA and rate-limit keys, TLS paths, database settings, SMTP values and Resend API credentials. The process still receives no AWS credential chain, app-principal private key or PostgreSQL URL. The root-owned IAM Roles Anywhere `app-principal` broker verifies the caller UID using `SO_PEERCRED`; only the dedicated `ensambria-core-email-worker` UID may request the fixed `smtp` or `resend` secret operation. CORE API, BUSINESS and migrator identities are denied. The broker obtains the selected secret with its existing root-only AWS profile and returns it only over the bounded local Unix socket.

The existing app-principal IAM role receives only `secretsmanager:GetSecretValue` on each exact secret ARN that is provisioned. When a secret uses a customer-managed KMS key, the corresponding provisioner also grants `kms:Decrypt` on that exact key, constrained by Secrets Manager's `kms:ViaService` and the secret ARN encryption context. Reuse the existing app-principal role; do not create identities or access keys. Provision or rotate the selected provider secret using:

- SMTP: `infra/core/provision-core-smtp-secret.sh --app-vm-role <existing-app-principal-role>`.
- Resend API: `infra/core/provision-core-resend-secret.sh --app-vm-role <existing-app-principal-role>`.

Both scripts prompt for passwords or API keys without echoing them and never place credential values in command-line arguments or `.env`. The PostgreSQL login remains separately resolved from the worker's `core_email_worker` SSM SecureString parameter.

For SMTP, configure the relay host, port, username and password supplied by that vendor. Lettre enforces a 15-second per-command timeout and a 60-second total send timeout, shorter than the 120-second Outbox lease. Each Outbox UUID produces a stable RFC Message-ID so operators can correlate provider logs across retries; this header is not a server-side deduplication guarantee. SMTP 4yz replies are retried because RFC 5321 defines them as rejected commands whose requested action did not occur. Network failures/timeouts with no definitive SMTP response, and an expired in-flight SMTP lease after a worker crash, are marked delivery_outcome=unknown and are never automatically replayed. This deliberately prefers no automatic duplicate over automatic recovery in an ambiguous case; operators must reconcile against the SMTP relay before taking manual action. The existing Resend SMTP configuration is `smtp.resend.com`, port `587`, username `resend`, and a Resend API key as the SMTP password. Port 587 is intentional because this worker uses STARTTLS; Resend port 465 is implicit TLS and is not compatible with this transport. For another SMTP provider, change only the SMTP secret values and select `smtp`.

For Resend API, the Outbox UUID is sent as the same `Idempotency-Key` for every attempt. Retries and expired worker leases are allowed only within a 23-hour safety window, shorter than the provider's documented 24-hour idempotency retention. After that window, unresolved items become delivery_outcome=unknown and are not replayed. For Resend API, create a **Sending access** API key and restrict it to the verified sender domain. Set the secret's `from` field to an address on that verified domain. The API adapter uses HTTPS with certificate validation, bounds the provider response body, and never logs the authorization header or response body. The worker never reads the Resend API key from an environment variable: staging gets it from Secrets Manager through the broker, while DEV uses a root-only local JSON file injected through systemd `LoadCredential`.

Add the sending-domain records shown by Resend to the authoritative Cloudflare DNS zone, preserving each record's exact name and value. Do not change the registrar at IONOS or replace Cloudflare nameservers. Do not overwrite existing root MX records used to receive mail. If an SPF TXT record already exists at a hostname where Resend asks for one, merge authorized senders into one SPF policy rather than publishing multiple SPF records. Keep provider-specific MX/SPF records on the return-path hostname Resend specifies. DNS changes depend on the selected provider and sending domain.

Before activating the release or applying either database migration, deployment reads `EMAIL_PROVIDER` (defaulting to `smtp` only when the variable is absent), validates that it is exactly `smtp` or `resend`, and runs the worker's own Rust deserializer as the dedicated Unix identity with `--check-email-config`. This verifies the selected Secrets Manager secret through the broker and fails closed if it is missing, unreadable, malformed or unauthorized. It validates configuration shape and broker access, not provider authentication, domain verification or actual mail delivery. CI's fake transport does not prove real provider delivery. After rotating the selected Secrets Manager value, restart `ensambria-core-email-worker.service`; the worker intentionally does not poll Secrets Manager for credentials while running. The staging backend CD is paused by owner instruction.

Messages are claimed with row locks and expiring leases, so crashed workers do not strand jobs. Failures are retried with exponential backoff, up to ten attempts; exhausted messages become `dead` for operator inspection. Delivery semantics are provider-specific; the system does not claim a universal at-least-once or exactly-once guarantee. For Resend API, each attempt uses the persisted Outbox row UUID as the same `Idempotency-Key`; worker retries are limited to a 23-hour safety window. An HTTP 409 `concurrent_idempotent_requests` response is retryable with that same key, while `invalid_idempotent_request` (key/payload mismatch) and unknown 409 errors are permanent. SMTP uses a stable RFC Message-ID for correlation, retries only explicit negative 4yz replies, and moves ambiguous network failures or expired in-flight leases to `dead` with `delivery_outcome=unknown` so no automatic duplicate submission occurs. Generic SMTP cannot guarantee server-side deduplication or exactly-once acceptance; the at-most-once policy in ambiguous cases can sacrifice delivery and requires operational reconciliation. Message bodies contain short-lived links and are scrubbed after success or terminal failure; database access to the outbox must remain restricted.

The PostgreSQL integration test `authentication_outbox.rs` exercises the complete registration → outbox → worker → email verification and recovery request → outbox → worker → password reset path using a deterministic in-process delivery transport. The separate authentication integration suite exercises TOTP enrollment, challenge, recovery codes, replay rejection, and MFA disable. A real provider acceptance test still requires provisioned credentials, a verified sender domain where applicable, and a controlled mailbox.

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
