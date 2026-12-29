# Entorno de desarrollo local — ENSAMBRIA

Este stack permite desarrollar y ejecutar los backends de ENSAMBRIA **sin AWS,
sin step-ca, sin TLS y sin mTLS**. Cada exclusión es un modo explícito de
desarrollo que queda fuera de staging/producción; las unidades systemd de esos
entornos no definen las variables de bypass y por tanto siguen resolviendo
secretos por Parameter Store/Secrets Manager y exigiendo TLS/mTLS.

## Servicios

| Servicio | Endpoint local | Puerto interno |
| --- | --- | --- |
| PostgreSQL | `postgresql://<rol>:ensambria_dev@127.0.0.1:5433/ensambria_dev` | 5432 |
| Redis | `redis://127.0.0.1:6380/0` | 6379 |
| NATS | `nats://127.0.0.1:4223` (monitor `http://127.0.0.1:8223/healthz`) | 4222/8222 |
| Mailpit | SMTP `127.0.0.1:1025`; bandeja/API `http://127.0.0.1:8025` | 1025/8025 |

Los puertos host son exclusivos de ENSAMBRIA para poder correr a la vez otros
stacks del mismo host (p. ej. Restaurant OS en 5432/6379/4222/8222).

## Variables de entorno de desarrollo

```bash
ENSAMBRIA_ENV=development

# PostgreSQL (usuarios/runtime roles distintos; la contraseña dev coincide y el pool es propio por módulo)
MIGRATIONS_DATABASE_URL=postgres://core_migrator:ensambria_dev@127.0.0.1:5433/ensambria_dev
DATABASE_URL=postgres://core_identity_auth_runtime:ensambria_dev@127.0.0.1:5433/ensambria_dev
CORE_TENANCY_DATABASE_URL=postgres://core_tenancy_runtime:ensambria_dev@127.0.0.1:5433/ensambria_dev
CORE_OUTBOX_DATABASE_URL=postgres://core_outbox_relay:ensambria_dev@127.0.0.1:5433/ensambria_dev
CORE_EMAIL_WORKER_DATABASE_URL=postgres://core_email_worker:ensambria_dev@127.0.0.1:5433/ensambria_dev
# SMTP/Mailpit o resend (API directa)
CORE_EMAIL_PROVIDER=smtp
BUSINESS_DATABASE_URL=postgres://business_establishment_catalog_runtime:ensambria_dev@127.0.0.1:5433/ensambria_dev
PLATFORM_PRODUCT_CATALOG_DATABASE_URL=postgres://platform_product_catalog_runtime:ensambria_dev@127.0.0.1:5433/ensambria_dev
PLATFORM_COMMERCIAL_POLICIES_DATABASE_URL=postgres://platform_commercial_policies_runtime:ensambria_dev@127.0.0.1:5433/ensambria_dev
PLATFORM_SAAS_SUBSCRIPTIONS_DATABASE_URL=postgres://platform_saas_subscriptions_runtime:ensambria_dev@127.0.0.1:5433/ensambria_dev
PLATFORM_TENANT_ONBOARDING_DATABASE_URL=postgres://platform_tenant_onboarding_runtime:ensambria_dev@127.0.0.1:5433/ensambria_dev

# Health/metrics/gRPC de CORE en claro (requiere entorno development, flag explícita y loopback)
CORE_HEALTH_LISTEN_ADDRESS=127.0.0.1:22080
CORE_HEALTH_CHECK_INTERVAL_MS=5000
CORE_HEALTH_CHECK_TIMEOUT_MS=3000
CORE_METRICS_LISTEN_ADDRESS=127.0.0.1:22082
CORE_GRPC_LISTEN_ADDRESS=127.0.0.1:22081   # plaintext explícito solo en development + flag abajo

# Servicio de identidad de CORE (requerido por el listener gRPC)
# Genera claves hex de 32 bytes para desarrollo; NO las uses fuera de dev.
CORE_MFA_ENCRYPTION_KEY_VERSION=dev-key-1
CORE_MFA_ENCRYPTION_KEY_HEX=1111111111111111111111111111111111111111111111111111111111111111
CORE_AUTH_RATE_LIMIT_SECRET_HEX=2222222222222222222222222222222222222222222222222222222222222222
CORE_PUBLIC_BASE_URL=http://127.0.0.1:22080   # http loopback permitido solo en dev

# PLATFORM: listeners propios (plaintext explícito solo en development + loopback)
PLATFORM_GRPC_LISTEN_ADDRESS=127.0.0.1:22090
PLATFORM_HTTP_LISTEN_ADDRESS=127.0.0.1:22190

# PLATFORM -> CORE por gRPC en claro, solo con bandera explícita y endpoint loopback
ENSAMBRIA_DEV_INSECURE_GRPC=1
CORE_GRPC_ENDPOINT=http://127.0.0.1:22081

# NATS claro (no definir ENSAMBRIA_NATS_TLS_*)
ENSAMBRIA_NATS_URL=nats://127.0.0.1:4223

# Redis claro (solo pruebas/smoke hoy)
ENSAMBRIA_TEST_REDIS_URL=redis://127.0.0.1:6380/0

# Transporte seleccionable por el worker DEV. SMTP/Mailpit es el default.
CORE_EMAIL_PROVIDER=smtp

# SMTP capturado en Mailpit; nunca se retransmite a destinatarios externos.
# El bypass solo se acepta con ENSAMBRIA_ENV=development, DB URL directa y
# host SMTP loopback. No establecer esta variable fuera del servicio DEV.
CORE_SMTP_ALLOW_INSECURE=1
CORE_SMTP_HOST=127.0.0.1
CORE_SMTP_PORT=1025
CORE_SMTP_USERNAME=dev-user
CORE_SMTP_PASSWORD=dev-pass
CORE_SMTP_FROM_ADDRESS=dev@example.test
```

## Qué cubre cada modo sin AWS/TLS

- PostgreSQL: los binarios aceptan URLs directas por variable (misma ruta de
  inyección que usa CI); sin ellas resuelven Parameter Store y exigen
  `sslmode=verify-full` con certificados cliente. Las URLs directas conectan en
  claro contra el compose de desarrollo.
- NATS: `event-bus` aplica TLS solo con variables `ENSAMBRIA_NATS_TLS_*` o
  URLs `tls://`; con `nats://` claro conecta sin TLS.
- Redis: URL directa sin TLS/ACL; `business-runtime` además degrada a
  PostgreSQL si Redis no está disponible.
- gRPC CORE: el listener solo arranca en claro cuando `ENSAMBRIA_ENV=development`,
  `ENSAMBRIA_DEV_INSECURE_GRPC=1`, no hay rutas de certificados y la dirección
  es loopback; con el trío completo de certificados mantiene mTLS. Certificados
  parciales y plaintext en staging/producción provocan error de arranque. El listener requiere además la
  configuración del servicio de identidad (`CORE_MFA_ENCRYPTION_KEY_*`,
  `CORE_AUTH_RATE_LIMIT_SECRET_HEX`, `CORE_PUBLIC_BASE_URL`); en desarrollo la
  base pública acepta `http://` únicamente con host loopback. Si
  `CORE_GRPC_LISTEN_ADDRESS` no está configurada, CORE no crea un listener gRPC;
  esa ausencia no habilita ni configura plaintext.
- PLATFORM: expone `PLATFORM_GRPC_LISTEN_ADDRESS` y
  `PLATFORM_HTTP_LISTEN_ADDRESS`; el listener gRPC solo arranca en claro con
  `ENSAMBRIA_ENV=development`, `ENSAMBRIA_DEV_INSECURE_GRPC=1`, sin rutas de
  certificados y en loopback. Con el trío completo de certificados mantiene
  mTLS; certificados parciales y plaintext fuera de desarrollo fallan cerrados.
- PLATFORM→CORE: un endpoint `http://` solo se acepta con
  `ENSAMBRIA_DEV_INSECURE_GRPC=1` y host loopback; sin bandera o con host no
  loopback la configuración se rechaza.
- Correo CORE: el worker separado `ensambria-core-email-worker-dev.service`
  admite `CORE_EMAIL_PROVIDER=smtp|resend`. DEV usa `smtp` por defecto y
  captura los mensajes en Mailpit en loopback; Mailpit no retransmite correos
  externos. El worker usa la identidad PostgreSQL `core_email_worker`.
  `CORE_SMTP_ALLOW_INSECURE=1` solo se acepta con
  `ENSAMBRIA_ENV=development`, URL directa de PostgreSQL y host SMTP loopback.
  Fuera de esa combinación se conserva STARTTLS y la ruta de secretos por
  broker de staging.

  Para probar Resend API en DEV, establece `CORE_EMAIL_PROVIDER=resend` en
  `/etc/apps/ensambria/dev/core-email-worker.env`. La API key y el remitente se
  configuran en el JSON local `/etc/apps/ensambria/dev/core-email-resend.json`,
  cargado por systemd mediante `LoadCredential`; no se escriben en el env file
  ni en el repositorio. El archivo es root-only (0600); edítalo con `sudoedit`
  y reinicia el worker. El E2E manual que lee los mensajes de Mailpit exige
  `CORE_EMAIL_PROVIDER=smtp`; Resend requiere una bandeja externa controlada.
  Nunca copiar credenciales DEV a staging/producción.

## E2E manual de identidad y RF-101

El recorrido manual de Fase 1.2 en DEV está documentado en
[`docs/manual-dev-core-identity-auth-e2e.md`](../../docs/manual-dev-core-identity-auth-e2e.md).
Utiliza el flujo Register/VerifyEmail de CORE por gRPC y el correo capturado en
Mailpit; después comprueba el bootstrap RF-101 con esa identidad verificada.
No ejecuta pruebas contra staging y requiere confirmación explícita porque deja
una identidad, un tenant y un evento Outbox de evidencia en la base DEV.

## Qué sigue exigiendo AWS/step-ca/TLS

Despliegues y credenciales de staging, TLS/mTLS de PostgreSQL vía step-ca,
identidad Roles Anywhere, secreto SMTP por broker, E2E contra staging y la
integración mTLS PLATFORM↔CORE de Fase 1.4. El modo desarrollo no sustituye la
evidencia de aceptación exigida por ADR-0013 ni por los criterios de cierre de
fase (§23 del requerimiento).

## Entrega continua de desarrollo

El workflow [ENSAMBRIA development deploy](../../.github/workflows/development-deploy.yml)
mantiene `vm-ovh` como destino de desarrollo. Después de que `Repository quality`
termine correctamente para el SHA de `main`, actualiza PostgreSQL, Redis y NATS
JetStream cuando cambió `infra/dev/`; compila y despliega CORE, BUSINESS y
PLATFORM cuando cambió código, contratos, migraciones o configuración de esos
backends. El despliegue aplica las migraciones empaquetadas contra PostgreSQL de
desarrollo y verifica los listeners y health checks locales. Si el cambio solo
modifica código y no archivos de migración, el clasificador pasa
`RUN_MIGRATIONS=false` y el instalador no invoca los tres migradores. Las
migraciones se ejecutan cuando cambia un archivo bajo `backend/*/migrations/`.
La verificación posterior consulta los estados systemd, la salud gRPC/DB de CORE,
la readiness PostgreSQL de BUSINESS y los tres pools PostgreSQL de PLATFORM con
`SELECT 1`. El workflow [ENSAMBRIA development verify](../../.github/workflows/development-verify.yml)
es de solo lectura y también permite verificar manualmente sin desplegar ni
migrar. Despliega el worker de correo de CORE; SMTP/Mailpit es el default para el E2E aislado y Resend API puede activarse explícitamente mediante CORE_EMAIL_PROVIDER. El relay Outbox de tenants y el consumidor Inbox
de PLATFORM siguen fuera del runtime DEV; no deben confundirse con el outbox de
correo de identidad.

El CD automático de backends a staging está pausado por instrucción del
propietario. Los entornos staging/producción permanecen separados y conservan
TLS/mTLS y secretos operativos; ningún backend de esos entornos debe apuntar a
los servicios de `infra/dev`. Los cambios de CD solo se activan al integrarse
por PR a `main` y pasar sus checks obligatorios.

El workflow usa Tailscale SSH como `ubuntu` con la etiqueta `tag:ci`; el entorno
de GitHub `ensambria-dev` debe tener configurados los secretos
`TS_OAUTH_CLIENT_ID` y `TS_OAUTH_SECRET`, y la política de Tailscale debe
autorizar al runner a conectarse a `vm-ovh`. Los servicios conservan sus puertos
ligados a loopback en la VM.
