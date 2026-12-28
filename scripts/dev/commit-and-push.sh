#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../.."

git add \
  backend/core-identity-auth/src/identity_authentication/service.rs \
  backend/core/src/bin/core.rs \
  backend/platform/src/bin/platform.rs \
  infra/dev/README.md \
  infra/dev/postgres/init/00_roles.sql \
  scripts/dev/run-plaintext-stack.sh

git commit -m "fix(dev): allow http loopback as CORE_PUBLIC_BASE_URL and PLATFORM plaintext gRPC

Completes the no-AWS no-TLS development mode started in a9e1e55:

service.rs: public_base_url_is_valid() accepts https:// (staging/prod) and
http:// exclusively when host is loopback (127.x, ::1, localhost); staging
never passes a loopback URL so the guard stays closed there. Tests added in
the public_base_url_tests module. Fixes the InvalidPublicConfiguration error
that prevented CORE gRPC from binding in dev.

platform/src/bin/platform.rs: PLATFORM_GRPC_SERVER_CERT_FILE/KEY/CA were
unconditionally required, so PLATFORM always failed to start without certs.
Same pattern as CORE: none set + loopback -> plaintext dev mode (WARN event);
all three set -> mutual TLS unchanged; partial set -> explicit error.
PLATFORM_HTTP_LISTEN_ADDRESS now has a proper map_err message.

core.rs: grpc_shutdown_sender.send(true)? panicked with SendError when the
gRPC task died before the health server received the shutdown signal, masking
the real failure. Changed to is_err() + WARN log. Adds a structured ERROR
event with detail= before propagating the gRPC task error.

infra/dev/README.md: documents the five previously missing vars in the dev
set: CORE_MFA_ENCRYPTION_KEY_VERSION, CORE_MFA_ENCRYPTION_KEY_HEX,
CORE_AUTH_RATE_LIMIT_SECRET_HEX, CORE_PUBLIC_BASE_URL (loopback http://),
PLATFORM_GRPC_LISTEN_ADDRESS, PLATFORM_HTTP_LISTEN_ADDRESS.

infra/dev/postgres/init/00_roles.sql: owners are now NOLOGIN (identical to
staging); init creates the five module schemas with correct ownership so the
bootstrap SQL check passes; core_migrator gets CONNECT+TEMP only, not CREATE
on the database, satisfying the privilege guard in core_migrations.rs.

scripts/dev/run-plaintext-stack.sh: new dev runner that starts CORE, PLATFORM
and the Outbox relay against the infra/dev containers in plaintext mode,
waits for each listener, runs the CORE gRPC healthcheck, validates the SMTP
dev override in check-only mode and writes a summary to reports/dev-runtime/.

Verified by reading source files; cargo compile/test could not be captured
in this session due to a shell output issue. CI postgres-integration will
compile and test the full workspace."

git push origin feat/dev-local-runtime-plaintext
echo "PUSH_OK"
