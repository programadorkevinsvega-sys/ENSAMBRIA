# PostgreSQL administrative operations

PostgreSQL role, schema, ownership, membership, and privilege administration is
separate from application deployment. The automatic CORE/BUSINESS staging CD is
currently paused by owner instruction; the archived workflow never provisioned
PostgreSQL roles or schemas. Development deployment applies only its packaged
module migrations against the `infra/dev` PostgreSQL instance.

## Explicit PR commands

Post exactly one of these comments on an open PR targeting `main`, or on a
merged PR that targeted `main`, in this repository:

- `/ensambria postgres verify` — read-only catalog audit.
- `/ensambria postgres provision` — idempotent role/schema bootstrap followed
  by the bootstrap SQL's catalog assertions.

Only repository collaborators with `admin` or `maintain` permission may run
the commands. Workflow code and SQL are checked out from trusted `main`, never
from the PR head. The `core-staging` GitHub Environment can require reviewer
approval before secrets are released.

The runner joins the existing Tailscale network with the OAuth client tagged
only as `tag:ci`. It invokes the Tailscale CLI's `tailscale ssh` command as
`ubuntu` against the PostgreSQL VM (host `CORE_STAGING_POSTGRES_HOST`,
default `postgres`), then runs `sudo -n -u postgres psql` against the host's
PostgreSQL service and database `ensambria`. It does not expect a Docker
container. The Tailscale CLI validates the SSH host key advertised by the
tailnet and uses the local `tailscaled` transport, including on userspace-networking runners.
No static AWS/EC2 SSH private key, manual `known_hosts` entry, or application VM
hop is used. The `ubuntu` account must have passwordless sudo to the `postgres`
OS user.

Neither command changes LOGIN passwords, writes application secrets, edits the
application `.env`, deploys services, or runs application migrations. Any
password rotation must be a separately reviewed operation.

## Required GitHub configuration

Use the existing `core-staging` Environment and secrets:
`TS_OAUTH_CLIENT_ID` and `TS_OAUTH_SECRET`. The OAuth client must be allowed
to register runners with only `tag:ci`. Set
`CORE_STAGING_POSTGRES_HOST` to the PostgreSQL VM's Tailscale DNS name if it
is not `postgres`. Configure Environment protection reviewers if an
additional approval is required.

The tailnet policy must permit both network traffic on TCP 22 in `grants`
and a Tailscale SSH rule for the CI device identity. Replace the existing
`tag:ci` SSH rule (which still lists `tag:core-staging-deployer` and allows
`root`) with this narrower rule:

```json
{
  "action": "accept",
  "src": ["tag:ci"],
  "dst": ["tag:app-principal", "tag:app-replicas", "tag:postgres", "tag:redis"],
  "users": ["ubuntu"]
}
```

The same policy allows the app deploy workflow to access its tagged target.
Enable Tailscale SSH on each destination VM with `sudo tailscale set --ssh`.
Both workflows use `tailscale ssh` for remote commands. The CORE deploy streams
its single deployment bundle through that authenticated SSH session rather than
using a separate `scp` client. Tailscale supplies the advertised host key to
its CLI; do not add VM host keys or private SSH keys to GitHub Actions.
The `ubuntu` account on the PostgreSQL VM must be able to run the PostgreSQL
audit command with `sudo -n -u postgres`.
