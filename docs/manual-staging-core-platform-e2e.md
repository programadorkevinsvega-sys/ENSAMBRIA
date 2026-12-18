# Manual CORE -> PLATFORM staging E2E

This operator-invoked acceptance test builds and runs every E2E binary on the
local workstation. It reuses the existing remote PostgreSQL and NATS services;
AWS Systems Manager configuration is read from the workstation through the
dedicated local identity. The Redis VM is not used by this CORE -> PLATFORM
flow because the flow has no Redis dependency. No source or executable is
uploaded, and no test process runs on an infrastructure VM. GitHub Actions,
deployment workflows and systemd do not invoke it.

## What it proves

- Creates one fresh tenant through CORE's real tenant lifecycle transaction.
- Verifies its Outbox row, then runs the real Outbox relay against staging
  PostgreSQL and JetStream.
- Stops the relay after JetStream PubAck, waits for lease expiry, and restarts
  it locally.
- Runs the real PLATFORM consumer with a unique durable starting after the
  stream's current last sequence, without moving the regular consumer offset.
- Stops the consumer before the Inbox transaction and after Inbox/onboarding
  commit but before ACK; verifies redelivery takes the duplicate path.
- Asserts exactly one published Outbox event, applied Inbox row and onboarding
  projection.

## Requirements and credentials

Run from the repository root with Cargo, `psql`, AWS CLI v2, OpenSSL, SSH and
`jq`. Tailscale must be connected. Do not start local containers or point the
test at CI services.

The test uses the dedicated local Roles Anywhere profile
`ensambria-staging-local-e2e`, never the administrative `default` profile.
That role may read only the staging PostgreSQL parameters and public step-ca CA
parameters required by this test. Each SSM credential is resolved in memory;
no database URL or password is written to `.env`, a repository file, a report,
or a command-line argument. Local private keys stay outside the repository in
`~/.config/ensambria/staging-e2e/` with owner-only permissions. Do not copy VM
keys or reuse the deployed `app-principal`, CORE, PLATFORM or NATS identities.

The owner explicitly authorized a one-time bootstrap using the local AWS
`default` profile after verifying it resolves to account `939529920494` root.
This exception is limited to creating the dedicated local test identity and
its scoped IAM Roles Anywhere resources; it is not used by the E2E runner or
application workloads. Verify the AWS caller before any bootstrap operation.

The PLATFORM PostgreSQL roles already exist in staging, but their SSM
`SecureString` parameters must exist before this test can run. Provision only
`platform_product_catalog_runtime` and `platform_tenant_onboarding_runtime`;
do not rotate CORE or BUSINESS credentials. Use the existing PostgreSQL
credential provisioner in its credentials-only, explicit-role mode.

The matching PLATFORM migrations must already be applied to staging through a
dedicated, authorized PLATFORM release path. The repository currently has no
verified PLATFORM staging deployment workflow or target; do not use the CORE
deployment workflow or apply DDL manually as a substitute. The local E2E runner
does not apply DDL or repair staging schema state; it fails before creating
test records if the required schemas or tables are absent.

PostgreSQL permits the staging VM's loopback connection with TLS client
verification. The local runner opens a temporary SSH local port-forward to
PostgreSQL loopback and keeps the original database hostname for `verify-full`
certificate validation. It does not broaden PostgreSQL network access or run
SQL from the VM.

NATS is reachable at `redis.tail4eafc5.ts.net:4222`; this hostname matches the
server certificate. The NATS authorization configuration is shared with
another project. Before changing it, obtain authorization from both project
owners, add only a separately scoped ENSAMBRIA E2E identity, preserve the
other project's entry, validate the reload, and do not restart the NATS service.
Never reuse the deployed CORE identity for local testing.

The local PLATFORM identity must not be allowed to create arbitrary JetStream
consumers or read the stream broadly. An authorized NATS operator must
pre-create the durable `ensambria-staging-local-e2e` on stream `ENSAMBRIA` with
filter `ensambria.core.tenant.created.v1`, delivery policy `new`, explicit ACK,
2-second ACK wait, maximum 12 deliveries and 100 pending ACKs. The local
consumer can only inspect and pull from that exact durable and publish its ACKs;
it cannot create consumers, manage streams or read other subjects. The runner
checks the durable configuration before it creates any staging record.

Map the two local NATS certificates to these exact users while preserving all
existing users and the default-deny policy:

```text
{
  user: "CN=ensambria-staging-core-outbox-e2e,O=ENSAMBRIA Staging"
  permissions: {
    publish: { allow: ["ensambria.core.tenant.created.v1"] }
    subscribe: { allow: ["_INBOX.>"] }
  }
},
{
  user: "CN=ensambria-staging-platform-tenant-consumer-e2e,O=ENSAMBRIA Staging"
  permissions: {
    publish: {
      allow: [
        "$JS.API.CONSUMER.INFO.ENSAMBRIA.ensambria-staging-local-e2e",
        "$JS.API.CONSUMER.MSG.NEXT.ENSAMBRIA.ensambria-staging-local-e2e",
        "$JS.ACK.ENSAMBRIA.ensambria-staging-local-e2e.>"
      ]
    }
    subscribe: { allow: ["_INBOX.>"] }
  }
}
```

Do not grant `$JS.API.>`, consumer creation, stream administration, wildcard
event subjects or any permission to the other project's users.

An operator with the approved NATS administration identity can create it with:

```bash
nats --server tls://redis.tail4eafc5.ts.net:4222 \
  --tlsca "$AUTHORIZED_NATS_CA_FILE" \
  --tlscert "$AUTHORIZED_NATS_ADMIN_CERT" \
  --tlskey "$AUTHORIZED_NATS_ADMIN_KEY" \
  consumer add ENSAMBRIA ensambria-staging-local-e2e \
  --filter ensambria.core.tenant.created.v1 \
  --deliver new --ack explicit --pull --wait 2s \
  --max-deliver 12 --max-pending 100 --defaults
```

Keep the administration identity outside the repository and do not use it as
the E2E runtime identity. If the durable already exists, the operator should
inspect it rather than replace it; the E2E runner refuses a mismatched
configuration.

`ENSAMBRIA_E2E_PRODUCT_ID` must be the UUID of an active staging product whose
`configuration_version` is 1. This is an identifier, not a credential.

## Run

From the repository root:

```bash
AWS_PROFILE=ensambria-staging-local-e2e \
ENSAMBRIA_E2E_PRODUCT_ID=<active-staging-product-uuid> \
bash scripts/manual-staging-core-platform-e2e.sh
```

The runner verifies the account and role, obtains only the required SSM
parameters without displaying values, builds the debug fault-injection binaries
locally, and prompts for the exact confirmation `RUN-STAGING-E2E` before
creating staging records. It then starts the local PostgreSQL tunnel and runs
the relay and consumer locally. The report records the source commit,
worktree state and test outcomes, but never connection strings or credentials.
A dirty-worktree run validates those exact local artifacts, not acceptance of a
clean commit.

## Safety boundaries

- The test writes one real tenant, Outbox event, Inbox row and onboarding
  projection to staging. These business records are retained as evidence.
- It does not restart PostgreSQL, Redis, NATS, systemd or deployed application
  services. It does not compile or execute test binaries on any VM.
- It refuses to run outside staging, against production-like database names,
  with an inactive product, an already-running local Outbox relay, or
  pre-existing pending/expired CORE Outbox events.
- It reuses the dedicated `DeliverPolicy::New` durable, leaving the regular
  PLATFORM durable untouched. Run in a quiet staging window because concurrent
  tenant-created events on the same subject can be delivered to this consumer.
- The test durable is retained for audit and can be inspected in JetStream.
- A failure does not roll back already committed staging records. Inspect the
  report and staging rows before retrying.

This is separate from CI's isolated PostgreSQL/Redis/NATS integration services
and from CD's application deployment. The local E2E uses the existing remote
PostgreSQL and NATS staging services; it does not deploy or execute backend
applications on those infrastructure VMs. No CI/CD workflow invokes the
manual runner.
