# BUSINESS runtime

The BUSINESS bounded context now has a runnable HTTP process and a first tenant-scoped vertical slice: establishment registration and listing.

## Process configuration

Staging PostgreSQL configuration is not stored in `.env`.
Each process resolves its own database login from AWS Systems Manager Parameter Store
using the existing IAM Roles Anywhere `ensambria-staging` identity through the root-owned
SSM broker. It first reads `/ensambria/staging/postgres/secret-prefix`; the installer
validates the current value as `/ensambria/staging/postgres/credentials`. The table below
shows the resulting role parameter paths, not paths stored in `.env`:

| Process / pool | SSM parameter |
|---|---|
| CORE authentication pool | `/ensambria/staging/postgres/credentials/core_identity_auth_runtime` |
| CORE tenancy pool | `/ensambria/staging/postgres/credentials/core_tenancy_runtime` |
| BUSINESS catalog pool | `/ensambria/staging/postgres/credentials/business_establishment_catalog_runtime` |
| CORE/BUSINESS migrators | `/ensambria/staging/postgres/credentials/core_migrator` |
| CORE email worker | `/ensambria/staging/postgres/credentials/core_email_worker` |

Each role parameter is an SSM `SecureString` JSON value with `username`, `password`,
`database`, `host`, `port`, and `sslmode` fields. The username must match the requested
PostgreSQL login. The runtime constructs the TLS connection string in memory using the
backend-specific enrolled PostgreSQL client certificate; no IAM `app-principal` key, connection URL or password is written to `.env`.

Pool budgets are read from SSM `String` parameters:
`/ensambria/staging/postgres/capacity/client-pool-max` and
`/ensambria/staging/postgres/capacity/worker-pool-max`.

Direct URL variables such as `DATABASE_URL`, `BUSINESS_DATABASE_URL`,
`CORE_TENANCY_DATABASE_URL`, and `MIGRATIONS_DATABASE_URL` are supported only
for ephemeral CI/integration tests. They must not be present in staging systemd environments
or the shared application `.env`.

Required non-PostgreSQL application settings:
- `CORE_MFA_ENCRYPTION_KEY_VERSION`, `CORE_MFA_ENCRYPTION_KEY_HEX`.
- `CORE_AUTH_RATE_LIMIT_SECRET_HEX`.
- `CORE_PUBLIC_BASE_URL`.

Optional:
- `BUSINESS_HTTP_LISTEN_ADDRESS` (default `127.0.0.1:22100`; loopback-only behind the BFF reverse proxy).
- `ENSAMBRIA_REDIS_REQUIRED` (default `false`): when `true`, BUSINESS refuses to start if either the CORE-auth or BUSINESS Redis cache cannot connect; use this in deployments where Redis is a required dependency.
- Redis configuration documented in `docs/architecture/core-email-outbox-and-platform-contract.md`.

Build and run:
```sh
cargo run -p ensambria-business-runtime --bin business
```

Apply CORE migrations first. As a PostgreSQL database administrator, run `psql "$BUSINESS_ADMIN_DATABASE_URL" -v ON_ERROR_STOP=1 -f backend/business/deployment/provision-business-roles.sql` after setting `BUSINESS_ADMIN_DATABASE_URL` to the target database. This idempotently provisions `business_establishment_catalog_schema_owner` and `business_establishment_catalog_runtime`, grants the required owner membership and database privileges, and does not create or rotate LOGIN passwords. The staging BUSINESS migrator resolves the already-provisioned `core_migrator` login from its SSM SecureString; CI can inject `MIGRATIONS_DATABASE_URL` directly. It preflights owner roles and permissions before applying `migrations/bootstrap/00000000000000_business_schema.sql` and the ordered migrations. The BUSINESS schema has no direct CORE table grants; membership, organization and branch validation is performed through CORE's public Tenancy contract. Runtime roles must not own tables or have BYPASSRLS.
## HTTP contract

- `GET /health`
- `POST /v1/auth/register` — `{ "email", "display_name"?, "password" }`
- `POST /v1/auth/login` — `{ "email", "password" }`
- `POST /v1/auth/verify-email` — `{ "token" }`
- `POST /v1/auth/recovery` — `{ "email" }`
- `POST /v1/auth/recovery/complete` — `{ "token", "new_password" }`
- `POST /v1/auth/refresh` — `{ "refresh_token" }`
- `POST /v1/auth/mfa/challenge` — `{ "challenge_token", "factor" }`
- `POST /v1/auth/mfa/enrollment/begin` — Bearer token plus `{ "current_password" }`
- `POST /v1/auth/mfa/enrollment/confirm` — Bearer token plus `{ "current_password", "code" }`
- `POST /v1/auth/mfa/disable` — Bearer token plus `{ "current_password" }`
- `POST /v1/auth/verification/resend` — `{ "email" }`
- `POST /v1/auth/logout` and `POST /v1/auth/logout-all` — Bearer token
- `GET /v1/business/establishments`
- `POST /v1/business/establishments` — `{ "organization_id", "branch_id"?, "display_name" }`

BUSINESS requests require `Authorization: Bearer <access-token>` and `X-Tenant-Id: <tenant-uuid>`. The identity must have an active CORE membership for that tenant. Every BUSINESS query sets `app.tenant_id` inside its database transaction; PostgreSQL RLS is the isolation boundary. Organization and branch identifiers remain opaque cross-context references and are checked against CORE before creation.

The initial slice deliberately does not claim to implement every placeholder module in `backend/business/modules`. CRM, orders, inventory, billing, workforce, marketing and vertical-specific workflows remain separate implementation work.
