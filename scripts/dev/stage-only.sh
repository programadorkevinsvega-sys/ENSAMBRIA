#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../.."
git add \
  backend/core-identity-auth/src/identity_authentication/service.rs \
  backend/core/src/bin/core.rs \
  backend/platform/src/bin/platform.rs \
  infra/dev/README.md \
  infra/dev/postgres/init/00_roles.sql \
  scripts/dev/run-plaintext-stack.sh \
  scripts/dev/commit-and-push.sh \
  scripts/dev/stage-only.sh
git status --porcelain
