# Manual CORE -> PLATFORM staging E2E

This operator-invoked acceptance test builds and runs every E2E binary on the
local workstation. It reuses the existing remote PostgreSQL and NATS services;
AWS Systems Manager configuration is read from the workstation through the
dedicated local identity. The flow has no Redis data dependency. The E2E runner
does not upload source/executables or run its test processes on a VM. Its
separate PLATFORM migration prerequisite uses the authorized staging workflow
described below and does not invoke this runner.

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
  projection, reading tenant-scoped rows under a transaction-local RLS context.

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
The local runner passes each resolved database URL only through the relevant
child process environment. In particular, both local CORE relay invocations
must receive `CORE_OUTBOX_DATABASE_URL`; otherwise the runtime falls back to
the systemd-only PostgreSQL SSM broker socket, which is not available on the
workstation. A premature child-process exit must include a redacted log tail
in the local run report so the failure is diagnosable without retaining
credentials.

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

The matching PLATFORM migrations must be applied to staging before this test.
The owner has clarified that the current staging application host is the
existing `redis` VM; this does not change the separate-process/artifact target
architecture. Read-only inspection confirmed CORE and BUSINESS services on
that host, but no installed PLATFORM migration unit or artifact. This staging
co-location is recorded as an environment exception in the phase register.

The dedicated workflow `ENSAMBRIA PLATFORM staging migrations` was integrated
through PR #81 and is active on GitHub. It is manual and restricted to `main`
and the existing `core-staging` GitHub Environment. That environment currently
has no reviewer-protection rules.
Before connecting to staging, it requires a successful `Repository quality`
push run for the exact checked-out `main` commit. Dispatch it only after the
authorized operator enters the exact confirmation
`APPLY-PLATFORM-MIGRATIONS-STAGING`.
It builds the PLATFORM migration binary and packages only PLATFORM migration
files on the GitHub runner, transfers that artifact over the existing Tailscale
SSH path, and runs a one-shot systemd migration unit as the existing restricted
`ensambria-core-migrator` identity. The migrator requests the existing
`backend-core` PostgreSQL TLS identity supported by the shared resolver. The
workflow preflights access to the root-owned PostgreSQL SSM broker and existing
CORE TLS files. That preflight succeeded in run `50255908538`. It applies only
the PLATFORM-owned schemas; it does not start the PLATFORM runtime or this
local E2E. The artifact has its own versioned path, separate from the
CORE/BUSINESS release directory. If migration execution fails, the workflow
fails without attempting a database rollback; inspect migration state and
prepare a forward recovery before retrying.

**Status:** run `50251848053` was dispatched on 2026-12-18 but failed before
`systemctl start`: the unit was not loaded when the deployment helper called
`systemctl reset-failed`. The run installed a versioned migration artifact,
service unit, and `current` symlink on the staging host, but did not start the
migrator. PR #82 corrected that first-start behavior. Run `50255908538` then
completed successfully on `main` commit
`cd2521645d2174e08a7c78fda3b2c653c40d930f` and applied the PLATFORM
migrations. Do not treat that run as acceptance of the runtime or E2E. The
local runner never applies migrations or repairs staging state.

The read-only PostgreSQL ownership audit ran in `50256530076`: its database
verification step succeeded, but the workflow ended as failed because GitHub
returned HTTP 403 while publishing the sanitized result to the requesting PR.
No database change was made by that audit.

PostgreSQL permits the staging VM's loopback connection with TLS client
verification. The local runner opens a temporary SSH local port-forward to
PostgreSQL loopback and keeps the original database hostname for `verify-full`
certificate validation. It does not broaden PostgreSQL network access or run
SQL from the VM.

NATS is reachable at `redis.tail4eafc5.ts.net:4222`; this hostname matches the
server certificate. The NATS authorization configuration is shared with
another project. The project owner confirmed that both NATS project owners
approved the scoped changes and explicitly authorized them in this task. This
is an owner attestation, not an independently collected approval from each
owner. Preserve the existing users and default-deny policy, add only the two
separately scoped ENSAMBRIA E2E identities below, validate the reload, and do
not restart the NATS service. Never reuse the deployed CORE identity for local
testing.

The existing local CSRs were signed, and the public client certificates were
copied to `~/.config/ensambria/staging-e2e/`; the private keys remain local with
mode `0600`. OpenSSL chain and `sslclient` purpose verification passed. The CSRs
request `CN` and `O=ENSAMBRIA Staging`, but step-ca issued certificates with
only `CN`. Both NATS owners explicitly approved mapping only the two exact
issued `CN` subjects listed below. This is an owner attestation, not an
independently collected approval, and does not authorize other CN-only
identities. Before the ACL update, each certificate reached NATS TLS but
received `Authorization Violation`.

Initial read-only NATS monitoring reported zero streams and zero consumers.
Provisioning was completed on 2026-12-21: the `ENSAMBRIA` stream was created
from its versioned manifest, and `ensambria-staging-local-e2e` was created and
verified with the exact filter, `new` delivery policy, explicit ACK, 2-second
ACK wait, 12 maximum deliveries and 100 pending ACKs. The NATS CLI's consumer
create request exceeded the provisioner's exact ACL subject, so it was
rejected; the durable was created through the already-authorized exact API
subject with its filter in the payload. No ACL was broadened. The temporary
provisioner identity was then removed from the authorization secret, the NATS
configuration was hot-reloaded without restarting the broker, and checks
confirmed that the persistent PLATFORM identity retained durable-info access
while the provisioner was denied. The two E2E runtime identities and both
default-deny entries remain present.

On the local workstation, `aws-stack-2` is absent. STS confirmed that the
owner-authorized `default` profile resolves to account `939529920494` as root;
the dedicated `ensambria-staging-local-e2e` profile is used by the E2E runner.
The first local runner attempt passed all four PostgreSQL role preflights and
the PLATFORM migration check, then stopped in the consumer TLS preflight
because Rustls had both `ring` and `aws-lc-rs` enabled without a selected
process-wide provider. It failed before creating a tenant.

After the Rustls fix, the second local attempt passed the consumer/NATS
preflight and created tenant `01a2999c-8408-7184-b161-b6fbccee8d5c` with
Outbox event `01a2999c-8408-7184-b161-b6feb7ad1b6b`. The relay exited before
the expected post-PubAck fault-injection marker. A read-only check with the
restricted `core_outbox_relay` PostgreSQL identity found that exact Outbox row
still `pending` with `attempt_count=0`, so the relay had not claimed or
published it. The ignored local report is
`reports/manual-staging-e2e/staging-e2e-20261221T171822Z.txt`.

The runner's relay commands omitted `CORE_OUTBOX_DATABASE_URL`. Without that
environment variable, the local binary resolves PostgreSQL credentials through
`/run/ensambria-postgres-ssm.sock`, which is available to the systemd workload
on the VM but not to a local workstation. The temporary relay log was deleted
by runner cleanup, so the exact process error was not retained. Source
inspection identified the omitted direct URL as the cause: the local process
would fall back to the systemd-only broker. The exact event was then processed
locally using the real relay and consumer after confirming it was the only
pending Outbox record and the durable had no prior delivery. CORE reports it
`published` with one attempt; PLATFORM logged `Applied` and ACKed it. A
read-only check using the restricted PLATFORM runtime identity returned one
Inbox row and one onboarding projection when `app.tenant_id` was set
transaction-locally. A read-only NATS durable check then showed delivered
sequence 1, ACK floor 1, zero ACK-pending, zero redelivered and zero pending.

The local runner now passes `CORE_OUTBOX_DATABASE_URL` through the environment
to both relay starts, emits a redacted log tail on premature exit, and sets
`app.tenant_id` transaction-locally for its RLS-protected readback assertions.
The full local E2E then passed on commit
`0950c17ddcd5c73af77ad87c4d1362d7a361c5ea` with a clean worktree. It ran from
`2026-12-21T17:27:42Z` to `2026-12-21T17:27:59Z`, and verified all four
PostgreSQL runtime identities, PLATFORM migrations, the preconfigured durable,
Outbox publish recovery after relay termination at PubAck, consumer termination
before the Inbox transaction, consumer termination after commit but before
ACK, JetStream redelivery, and the final one-row Inbox/onboarding assertions.
The report is
`reports/manual-staging-e2e/staging-e2e-20261221T172759Z.txt` (ignored local
evidence; do not commit it). A post-run read-only durable check reported
consumer sequence 4, ACK floor 4, zero ACK-pending and zero pending messages.
The earlier event recovery was separate from this full acceptance run.

A follow-up search on the `redis` VM found that its `ensambria-staging` profile
uses `ensambria-staging-app-vm`; the VM hosts the active NATS service, but that
application role is not the NATS administration identity. The NATS VM IAM role
is read-only for Secrets Manager. Do not use the application role or another
project's NATS client identity to change the shared authorization secret or
JetStream. NATS `verify_and_map` maps each certificate's actual subject, so
the two exact `CN`-only ACL entries below match the issued certificates. The
owner-approved change is additive: preserve every existing user and the
default-deny rules, and grant no permission beyond the listed E2E scopes.

The follow-up search on the step-ca VM found an `ensambria-staging` AWS profile
but no NATS CLI context or NATS administration certificate in the inspected
CA/NATS configuration paths. No private key was read or copied. The `redis`
VM does contain `/etc/ensambria/credentials/nats/identity.crt` and its matching
key, but the NATS installation guide identifies this pair as the VM's IAM
Roles Anywhere workload identity, not a NATS administrator identity. Do not
reuse it to administer NATS; use a separately authorized NATS-admin mTLS
identity.

The local PLATFORM identity must not be allowed to create arbitrary JetStream
consumers or read the stream broadly. The durable
`ensambria-staging-local-e2e` on stream `ENSAMBRIA` must use filter
`ensambria.core.tenant.created.v1`, delivery policy `new`, explicit ACK,
2-second ACK wait, maximum 12 deliveries and 100 pending ACKs. The local
consumer can only inspect and pull from that exact durable and publish its ACKs;
it cannot create consumers, manage streams or read other subjects. The runner
checks the durable configuration before it creates any staging record.

Add only these two exact issued subjects to the shared runtime authorization
secret while preserving every existing user and the default-deny policy:

```text
{
  user: "CN=ensambria-staging-core-outbox-e2e"
  permissions: {
    publish: { allow: ["ensambria.core.tenant.created.v1"] }
    subscribe: { allow: ["_INBOX.>"] }
  }
},
{
  user: "CN=ensambria-staging-platform-tenant-consumer-e2e"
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

Do not grant `$JS.API.>` or stream/consumer administration permissions to the
persistent E2E users or another project's users. The temporary provisioner
above is the only exception and is restricted to the exact API subjects listed
there. The source of truth for the stream is
[`infra/nats/nats-nativo/streams/ensambria.json`](../infra/nats/nats-nativo/streams/ensambria.json),
which specifies file storage, one replica, and retention up to 30 days or 8 GiB
(whichever limit is reached first). Do not substitute different limits or
defaults. Follow the provisioning procedure in
[`infra/nats/nats-nativo/README.md`](../infra/nats/nats-nativo/README.md) to
apply that manifest before creating the durable below. If the stream or durable
already exists at that time, inspect and compare it; do not replace it.

Stream and durable provisioning uses a separate, temporary mTLS identity. Its
private key is generated locally with mode `0600`; its certificate subject is
`CN=ensambria-staging-nats-provisioner-e2e`. While provisioning, its only NATS
permissions are publish to `$JS.API.STREAM.INFO.ENSAMBRIA`,
`$JS.API.STREAM.CREATE.ENSAMBRIA`,
`$JS.API.CONSUMER.INFO.ENSAMBRIA.ensambria-staging-local-e2e`, and
`$JS.API.CONSUMER.CREATE.ENSAMBRIA.ensambria-staging-local-e2e`, plus subscribe
to `_INBOX.>` for replies. It cannot publish business events, access stream
messages, manage other streams/consumers, or use wildcard JetStream APIs. Remove
this temporary user from the shared authorization secret and reload the NATS
configuration immediately after provisioning; delete its local key and
certificate after verification. Never store this identity on a VM or in AWS.

Use the temporary provisioning identity above to create the approved stream
and durable:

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
`configuration_version` is 1. This is an identifier, not a credential. The
versioned initial-product migration defines
`01a28854-224f-73e6-9638-9c3ccd7a3ec8` (`beauty-wellness`) for that purpose.
It was applied to staging by migration workflow run `50355004333` from
`main` SHA `3aa45af67da2232c80efd2093bfd8916932569cd`. Its empty markets,
domains, surfaces and capabilities do not authorize a commercial launch.
The E2E tenant and organization are created without country, currency, locale
or time-zone values; the test does not imply a market authorization.

The PostgreSQL runtime preflight has now succeeded through a temporary local
SSH tunnel, using the existing runtime credentials and TLS identities. The
product-catalog role can read its authorized active-catalog view but cannot
use the tenant-onboarding schema or read the underlying `products` table. The
tenant-onboarding role has the required `SELECT`/`INSERT`/`UPDATE` access to
its Inbox and onboarding tables and cannot use the product-catalog schema.
Direct zero-row access checks passed for the required view/tables. The
pre-migration read-only lookup found no active staging product at
configuration version 1. Workflow run `50355004333` subsequently verified
the migration artifact checksums and reported `platform-migrate: OK` and
`PLATFORM_MIGRATION=applied` for the initial product migration. The local E2E
preflight subsequently confirmed product
`01a28854-224f-73e6-9638-9c3ccd7a3ec8` as active at configuration version 1
using the restricted product-catalog runtime identity.

## F1.2 RF-101: identidad real del creador

The RF-101 staging assertion must use the UUID of a real CORE identity that
was registered and email-verified through the staging identity flow. Obtain
the ID from the successful `VerifyEmail` result; do not invent an UUID, reuse
a development/CI fixture, or insert an identity directly with SQL.

The runner does **not** register or verify the identity and does not query the
identity schema to prove its state. It accepts the supplied ID as the caller's
authenticated-identity contract. After creating the tenant, it independently
checks in the tenancy schema that the creator has exactly one active
membership, exactly one `tenant_owner` system role, and
`has_permission('tenant.manage') = true`. Preserve the successful
registration/verification evidence alongside the local E2E report; the
post-creation tenancy assertions alone do not prove how the identity was
created or verified.

Before using the identity flow, inspect the actual staging configuration to
confirm that CORE's optional gRPC listener is enabled with
`CORE_GRPC_LISTEN_ADDRESS` and all three mTLS files:
`CORE_GRPC_SERVER_CERT_FILE`, `CORE_GRPC_SERVER_KEY_FILE`, and
`CORE_GRPC_CLIENT_CA_CERT_FILE`. Staging must use mTLS; the plaintext
exception is development-only. The checked-in staging environment example
does not enable this optional listener, so do not assume it is available on
the VM. If it is not configured, stop and resolve the authorized identity
entry path; do not enable plaintext or bypass identity verification to make
the test pass.

This run verifies the RF-101 creator bootstrap against staging. It does not by
itself complete the full F1.2 acceptance matrix (identity, authentication,
sessions, recovery, MFA, tenancy, RLS/RBAC and negative cases), nor does it
change the separate formal acceptance record for F1.3.

## Run

From the repository root:

```bash
AWS_PROFILE=ensambria-staging-local-e2e \
ENSAMBRIA_E2E_PRODUCT_ID=<active-staging-product-uuid> \
ENSAMBRIA_E2E_CREATOR_IDENTITY_ID=<active-email-verified-core-identity-uuid> \
bash scripts/manual-staging-core-platform-e2e.sh
```

The runner verifies the account and role, obtains only the required SSM
parameters without displaying values, builds the debug fault-injection binaries
locally, and prompts for the exact confirmation `RUN-STAGING-E2E` before
creating staging records. It then starts the local PostgreSQL tunnel and runs
the relay and consumer locally. The report records the source commit,
worktree state and test outcomes, but never connection strings or credentials.
A dirty-worktree run validates those exact local artifacts, not acceptance of a
clean commit. Each run writes a local report under
`reports/manual-staging-e2e/`; Git ignores this directory because reports
contain environment-specific record identifiers. Keep those reports local and
do not commit them.

## Safety boundaries

- The test writes one real tenant, Outbox event, Inbox row and onboarding
  projection to staging. These business records are retained as evidence.
- It does not restart PostgreSQL, Redis, NATS, systemd or deployed application
  services. It does not compile or execute test binaries on any VM.
- The full local E2E passed on source commit
  `0950c17ddcd5c73af77ad87c4d1362d7a361c5ea` with a clean worktree; see the
  local report recorded above. The initial Rustls preflight failure and the
  later relay-start failure remain documented as failed attempts, not as
  acceptance. The orphaned event from the second attempt was recovered and
  applied before the full run. The stream and exact durable are provisioned,
  the temporary provisioning identity is removed, and the product bootstrap
  migration is applied.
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
manual runner. CI's separate CORE-to-PLATFORM recovery test uses the
versioned initial product from the PLATFORM migration in its isolated
PostgreSQL database and passes that product ID explicitly to the test process.
