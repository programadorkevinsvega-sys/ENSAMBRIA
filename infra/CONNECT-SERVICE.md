# Conectar una aplicación a los servicios de infraestructura ENSAMBRIA

Usa este documento cuando un backend, BFF, worker o proceso necesite conectarse
a PostgreSQL, Redis, NATS o step-ca. Todos estos servicios ya están desplegados
en sus VMs, funcionando con mTLS y credenciales obtenidas de AWS Secrets Manager
y Parameter Store vía IAM Roles Anywhere.

Este documento no instala ni configura los servicios de infraestructura —
eso está en `infra/postgres/`, `infra/redis-native/`, `infra/nats/nats-nativo/`
y `infra/step-ca/`. Este documento explica cómo las **aplicaciones** se conectan
a ellos.

---

## Antes de empezar — lee esto

### La aplicación necesita identidad mTLS propia

Cada proceso que se conecta a PostgreSQL, Redis o NATS debe tener:
- Su propio certificado mTLS emitido por step-ca (no compartir certificados entre procesos)
- Su propio perfil AWS en `/root/.aws/config` usando `aws_signing_helper`
- Su propio rol IAM con permisos mínimos en `aws-stack-2` (cuenta `965010002417`)

Si la aplicación aún no tiene certificado ni identidad AWS, seguir primero
`infra/step-ca/ENROLL-SERVICE.md` completo antes de continuar aquí.

### Infraestructura de red

Todos los servicios se comunican por **Tailscale** (tailnet `tail4eafc5.ts.net`).
Las aplicaciones deben estar en el mismo tailnet o tener acceso a él.
Nunca usar IPs públicas ni puertos expuestos en internet para estos servicios.

### Perfil AWS que deben usar las aplicaciones

```
Cuenta:          965010002417 (aws-stack-2)
Región:          us-east-1
Perfil local:    ensambria-staging
Trust Anchor:    arn:aws:rolesanywhere:us-east-1:965010002417:trust-anchor/d541efc6-944f-4daa-94fe-2f47f549e931
```

Los secretos y parámetros están bajo los prefijos:
- Secrets Manager: `ensambria/staging/<servicio>/`
- Parameter Store:  `/ensambria/staging/`

---

## PostgreSQL

### Dónde está

```
VM:              secretos.tail4eafc5.ts.net
Puerto TLS:      5432
```

### Cómo obtener las credenciales de conexión

Las credenciales de runtime (usuario, contraseña, nombre de base de datos) viven
en AWS Secrets Manager. La aplicación las lee al arrancar usando su perfil AWS:

```bash
# Leer el secreto de conexión de la aplicación
AWS_PROFILE=ensambria-staging aws secretsmanager get-secret-value \
  --secret-id "ensambria/staging/postgres/<nombre-app>" \
  --query SecretString --output text
```

El secreto tiene formato JSON:
```json
{
  "host": "secretos.tail4eafc5.ts.net",
  "port": 5432,
  "dbname": "ensambria",
  "username": "<usuario-de-la-app>",
  "password": "<contraseña>"
}
```

Si el secreto no existe para tu aplicación, crearlo en aws-stack-2 con permisos
mínimos para ese usuario PostgreSQL específico.

### Certificados TLS para la conexión

PostgreSQL usa mTLS. La aplicación necesita:

```
CA bundle:       /etc/ensambria/credentials/<app>/ca-bundle.crt  (root + intermediate)
Certificado:     /etc/ensambria/credentials/<app>/service.crt
Clave privada:   /etc/ensambria/credentials/<app>/service.key
```

Parámetros de conexión con mTLS en la cadena de conexión:
```
sslmode=verify-full
sslrootcert=/etc/ensambria/credentials/<app>/ca-bundle.crt
sslcert=/etc/ensambria/credentials/<app>/service.crt
sslkey=/etc/ensambria/credentials/<app>/service.key
```

### Cadena de conexión completa (ejemplo Rust/SQLx)

```
postgresql://<usuario>:<contraseña>@secretos.tail4eafc5.ts.net:5432/ensambria\
?sslmode=verify-full\
&sslrootcert=/etc/ensambria/credentials/<app>/ca-bundle.crt\
&sslcert=/etc/ensambria/credentials/<app>/service.crt\
&sslkey=/etc/ensambria/credentials/<app>/service.key
```

### Pool de conexiones — PgBouncer

Las aplicaciones se conectan a **PgBouncer** (puerto `5432` en la misma VM),
no directamente a PostgreSQL. PgBouncer gestiona el pool.
Ver `infra/postgres/ENSAMBRIA_Connection_Pooling_PostgreSQL.md` para los
límites y la política de pools por proceso.

### Rol IAM que necesita la aplicación para PostgreSQL

El rol de la aplicación debe tener permiso de lectura sobre su propio secreto:

```json
{
  "Effect": "Allow",
  "Action": ["secretsmanager:GetSecretValue", "secretsmanager:DescribeSecret"],
  "Resource": "arn:aws:secretsmanager:us-east-1:965010002417:secret:ensambria/staging/postgres/<nombre-app>*"
}
```

---

## Redis

### Dónde está

```
VM:              redis.tail4eafc5.ts.net  (verificar FQDN real en Parameter Store)
Puerto TLS:      6380  (plaintext 6379 desactivado)
```

Obtener el FQDN real desde Parameter Store:
```bash
AWS_PROFILE=ensambria-staging aws ssm get-parameter \
  --name /ensambria/staging/redis/url --query "Parameter.Value" --output text
```

### Credenciales ACL

Redis usa ACL con el usuario `default` desactivado. Las credenciales del usuario
de la aplicación están en Secrets Manager:

```bash
AWS_PROFILE=ensambria-staging aws secretsmanager get-secret-value \
  --secret-id "ensambria/staging/redis/acl" \
  --query SecretString --output text
```

Formato del secreto:
```json
{
  "username": "ensambria-cache",
  "password": "<contraseña>"
}
```

### Cadena de conexión con mTLS (ejemplo Rust/redis-rs)

```
rediss://<username>:<password>@redis.tail4eafc5.ts.net:6380
```

Configuración TLS adicional que la aplicación debe pasar al cliente:
```
CA bundle:    /etc/ensambria/credentials/<app>/ca-bundle.crt
Certificado:  /etc/ensambria/credentials/<app>/service.crt
Clave:        /etc/ensambria/credentials/<app>/service.key
```

### Uso exclusivo como caché con TTL

Redis en ENSAMBRIA es **solo caché efímera**. Obligatorio:
- Siempre establecer TTL en cada clave (`SETEX` / `SET ... EX ...`)
- Nunca almacenar fuente de verdad — si Redis cae, la aplicación debe funcionar
  sin él (degraded mode), reconstruyendo desde PostgreSQL
- Nunca usar Redis como canal de mensajería — para eso está NATS

### Rol IAM que necesita la aplicación para Redis

```json
{
  "Effect": "Allow",
  "Action": ["secretsmanager:GetSecretValue", "secretsmanager:DescribeSecret"],
  "Resource": "arn:aws:secretsmanager:us-east-1:965010002417:secret:ensambria/staging/redis/acl*"
}
```

---

## NATS JetStream

### Dónde está

```
VM:             nats.tail4eafc5.ts.net  (verificar FQDN real en Parameter Store)
Puerto mTLS:    4222
```

Obtener el FQDN real:
```bash
AWS_PROFILE=ensambria-staging aws ssm get-parameter \
  --name /ensambria/staging/nats/url --query "Parameter.Value" --output text
```

### Autenticación — certificado mTLS + usuario ACL

NATS usa mTLS para transporte y usuarios ACL para autorización de subjects.
La aplicación se conecta con su certificado de identidad y un usuario ACL
definido en la configuración de NATS.

La contraseña del usuario ACL de la aplicación está en Secrets Manager:
```bash
AWS_PROFILE=ensambria-staging aws secretsmanager get-secret-value \
  --secret-id "ensambria/staging/nats/<nombre-app>" \
  --query SecretString --output text
```

### Cadena de conexión (ejemplo Rust/async-nats)

```rust
async_nats::ConnectOptions::new()
    .tls_client_config(
        // CA bundle, cert y key de /etc/ensambria/credentials/<app>/
    )
    .user_and_password("<usuario>", "<contraseña>")
    .connect("tls://nats.tail4eafc5.ts.net:4222")
    .await?
```

### Subjects y streams

Cada aplicación tiene su propio namespace de subjects. No publicar ni suscribirse
a subjects de otra aplicación. El stream `ENSAMBRIA` está definido en
`infra/nats/nats-nativo/streams/ensambria.json`.

Reglas obligatorias:
- Usar `JetStream` para eventos durables que requieran entrega garantizada
  (patrón Outbox/Inbox definido en `docs/rules/ENSAMBRIA_Transactional_Outbox_Inbox.md`)
- Usar `NATS Core` solo para fan-out efímero entre réplicas (señales que pueden perderse)
- No usar NATS como sustituto de gRPC para llamadas síncronas
- Consumir idempotentemente — asumir at-least-once delivery

### Rol IAM que necesita la aplicación para NATS

```json
{
  "Effect": "Allow",
  "Action": ["secretsmanager:GetSecretValue", "secretsmanager:DescribeSecret"],
  "Resource": "arn:aws:secretsmanager:us-east-1:965010002417:secret:ensambria/staging/nats/<nombre-app>*"
}
```

---

## step-ca — obtener certificados para TLS interno

### Dónde está

```
VM:              secretos.tail4eafc5.ts.net
Puerto HTTPS:    9000
URL:             https://secretos.tail4eafc5.ts.net:9000
Fingerprint:     2753516800467d8b151faa2f7ce5251eb43476a732c1b4c20d2c9ca86ecef76f
```

### Obtener el CA bundle para validar certificados del servidor

La aplicación necesita el CA bundle para verificar los certificados TLS de
PostgreSQL, Redis y NATS. Obtenerlo desde Parameter Store al arrancar:

```bash
# Root CA
AWS_PROFILE=ensambria-staging aws ssm get-parameter \
  --name /ensambria/staging/pki/step-ca/root-ca-pem \
  --query "Parameter.Value" --output text \
  > /etc/ensambria/credentials/<app>/root_ca.crt

# Intermediate CA
AWS_PROFILE=ensambria-staging aws ssm get-parameter \
  --name /ensambria/staging/pki/step-ca/intermediate-ca-pem \
  --query "Parameter.Value" --output text \
  > /etc/ensambria/credentials/<app>/intermediate_ca.crt

# Bundle para verificación TLS
cat /etc/ensambria/credentials/<app>/root_ca.crt \
    /etc/ensambria/credentials/<app>/intermediate_ca.crt \
    > /etc/ensambria/credentials/<app>/ca-bundle.crt
```

### Verificar que el bundle es correcto

```bash
openssl verify -CAfile /etc/ensambria/credentials/<app>/ca-bundle.crt \
  /etc/ensambria/credentials/<app>/service.crt
# Debe responder: service.crt: OK
```

---

## Checklist de conexión para una aplicación nueva

Marcar cada punto antes de arrancar la aplicación en staging:

- [ ] Certificado mTLS emitido por step-ca con CN correcto para esta app/VM
- [ ] CA bundle (root + intermediate) en `/etc/ensambria/credentials/<app>/ca-bundle.crt`
- [ ] `openssl verify` responde `OK` para el certificado de la app
- [ ] AWS CLI v2 instalado y `aws --version` responde `aws-cli/2.x.x`
- [ ] `aws_signing_helper` instalado en la VM
- [ ] Perfil `ensambria-staging` en `/root/.aws/config` con el certificado de la app
- [ ] `AWS_PROFILE=ensambria-staging aws sts get-caller-identity` devuelve rol correcto en `965010002417`
- [ ] Prueba de acceso denegado fuera de scope falla con `AccessDeniedException`
- [ ] Secreto de PostgreSQL existe y la app puede leerlo
- [ ] Secreto de Redis ACL existe y la app puede leerlo (si usa Redis)
- [ ] Secreto de NATS existe y la app puede leerlo (si usa NATS)
- [ ] Conexión TLS a PostgreSQL verificada con `psql` + `sslmode=verify-full`
- [ ] Conexión TLS a Redis verificada con `redis-cli --tls`
- [ ] Conexión mTLS a NATS verificada con `nats sub` o cliente de prueba
- [ ] Timer de renovación de certificado instalado y activo

---

## Referencia rápida

| Servicio | VM Tailscale | Puerto | Secreto AWS | Parámetro URL |
|---|---|---|---|---|
| PostgreSQL/PgBouncer | `secretos.tail4eafc5.ts.net` | `5432` | `ensambria/staging/postgres/<app>` | `/ensambria/staging/postgres/url` |
| Redis | `redis.tail4eafc5.ts.net` | `6380` | `ensambria/staging/redis/acl` | `/ensambria/staging/redis/url` |
| NATS | `nats.tail4eafc5.ts.net` | `4222` | `ensambria/staging/nats/<app>` | `/ensambria/staging/nats/url` |
| step-ca | `secretos.tail4eafc5.ts.net` | `9000` | — | `/ensambria/staging/pki/step-ca/url` |

| Recurso IAM | ARN |
|---|---|
| Trust Anchor | `arn:aws:rolesanywhere:us-east-1:965010002417:trust-anchor/d541efc6-944f-4daa-94fe-2f47f549e931` |
| Profile Redis VM | `arn:aws:rolesanywhere:us-east-1:965010002417:profile/7f545f3a-7f7f-42ef-8178-fc1d3cc0cc51` |
| Profile Postgres VM | `arn:aws:rolesanywhere:us-east-1:965010002417:profile/ba9e2a58-adbd-4bc9-a773-4f493fcd97f9` |
| Profile step-ca VM | `arn:aws:rolesanywhere:us-east-1:965010002417:profile/f75fea0c-c48f-46bf-92ad-a0975811c3d8` |

## Documentos relacionados

- `infra/step-ca/ENROLL-SERVICE.md` — cómo enrolar una VM nueva en mTLS e IAM Roles Anywhere
- `.github/skills/mtls-aws-workload-identity/SKILL.md` — skill para agentes: ARNs, roles y procedimiento AWS
- `docs/rules/ENSAMBRIA_Connection_Pooling_PostgreSQL.md` — política de pools PostgreSQL
- `docs/rules/ENSAMBRIA_Transactional_Outbox_Inbox.md` — patrón Outbox/Inbox con NATS JetStream
- `docs/adr/ADR-0013-aws-configuration-secrets-mtls.md` — decisión de arquitectura de secretos y mTLS
