# Conectar una aplicación a los servicios de infraestructura ENSAMBRIA

Usa este documento cuando un backend, BFF, worker o proceso necesite conectarse
a PostgreSQL, Redis, NATS o step-ca. Todos estos servicios están desplegados
en VMs independientes, funcionando con mTLS y credenciales obtenidas de AWS
Secrets Manager y Parameter Store vía IAM Roles Anywhere.

Este documento no instala ni configura los servicios de infraestructura —
eso está en `infra/postgres/`, `infra/redis-native/`, `infra/nats/nats-nativo/`
y `infra/step-ca/`. Este documento explica cómo las **aplicaciones** se conectan
a ellos.

---

## Topología real de VMs en staging

| Servicio | VM Tailscale | Usuario SSH | IP Tailscale |
| --- | --- | --- | --- |
| step-ca (CA) | `secretos.tail4eafc5.ts.net` | `root` | `100.108.65.52` |
| PostgreSQL primario + réplica | `postgres.tail4eafc5.ts.net` | `ubuntu` | `100.124.217.53` |
| Redis | `redis-rag` (nodo Tailscale `redis`) | `ubuntu` | `100.83.115.18` |
| NATS | `nats.tail4eafc5.ts.net` | `ubuntu` | `100.124.106.99` |

**Cada servicio vive en su propia VM.** No hay servicios de infraestructura en la VM
de step-ca (`secretos`) salvo step-ca y node_exporter. No mezcles servicios entre VMs.

---

## Antes de empezar

### La aplicación necesita identidad mTLS propia

Cada proceso que se conecta a PostgreSQL, Redis o NATS debe tener su propio
certificado mTLS emitido por step-ca. La identidad AWS de la VM se mantiene
separada: el perfil `ensambria-staging` y la clave privada `app-principal`
son root-only; los procesos de aplicación no reciben ese perfil ni esa clave.
Los procesos solicitan secretos únicamente mediante el broker local y sus
allowlists por UID. El rol IAM de `app-principal` debe tener permisos mínimos
para los secretos y parámetros concretos que sirve el broker.

Si la aplicación aún no tiene certificado mTLS, seguir primero
`infra/step-ca/ENROLL-SERVICE.md` completo antes de continuar aquí.

### Perfil AWS correcto — siempre `ensambria-staging`

```text
Cuenta:    939529920494  (aws-stack-2)
Región:    us-east-1
Perfil:    ensambria-staging
```

**Nunca usar el perfil `default`** — apunta a la cuenta `939529920494` que no tiene
los recursos de ENSAMBRIA. Verificar siempre antes de cualquier operación AWS:

```bash
AWS_PROFILE=ensambria-staging aws sts get-caller-identity
# Debe devolver Account: 939529920494
```

**Perfiles con nombre distinto en VMs existentes:** algunas VMs tienen el perfil
nombrado diferente por instalaciones anteriores (`ensambria-postgres`,
`ensambria-staging-nats`). El nombre canónico es `ensambria-staging`. El
`/root/.aws/config` debe tener ambos nombres apuntando al mismo rol hasta que
se unifiquen. Los scripts de infra usan `${AWS_PROFILE:-ensambria-staging}`.

### Perfil IAM que necesita el rol para leer secretos

El perfil AWS en la VM usa `credential_process` con `aws_signing_helper` y el
certificado mTLS de esa VM. Ejemplo de `/root/.aws/config` correcto:

```ini
[profile ensambria-staging]
region = us-east-1
credential_process = /usr/local/bin/aws_signing_helper credential-process \
  --certificate /etc/ensambria/credentials/<servicio>-vm/service.crt \
  --private-key /etc/ensambria/credentials/<servicio>-vm/service.key \
  --trust-anchor-arn arn:aws:rolesanywhere:us-east-1:939529920494:trust-anchor/882f10e2-5c66-4c17-b8f2-d812436aed34 \
  --profile-arn arn:aws:rolesanywhere:us-east-1:939529920494:profile/<PROFILE-ID> \
  --role-arn arn:aws:iam::939529920494:role/ensambria-staging-<servicio>-vm \
  --region us-east-1
```

---

## PostgreSQL

### Estado actual del cluster

PostgreSQL tiene **dos instancias en VMs separadas**:

| Instancia | VM | Puerto | Uso |
| --- | --- | --- | --- |
| Primario (escritura) | `postgres.tail4eafc5.ts.net` | `5432` | INSERT, UPDATE, DELETE, DDL |
| Réplica (lectura) | `app-replica.tail4eafc5.ts.net` | `5432` | SELECT, queries de solo lectura |
| PgBouncer (pool) | `postgres.tail4eafc5.ts.net` | `6432` | Pool hacia el primario |

La réplica está en streaming replication async del primario en VM separada.
Los backends deben usar **el primario para escritura y la réplica para lectura**.

### Cómo conectarse desde una aplicación

Las credenciales PostgreSQL de staging no se almacenan en Secrets Manager ni en `.env`.
El instalador PostgreSQL publica el prefijo de los parámetros de login como
SSM `String` en `/ensambria/staging/postgres/secret-prefix`. El instalador
valida que su valor sea exactamente `/ensambria/staging/postgres/credentials`.
Cada credencial se publica como `SecureString` en
`<valor-de-secret-prefix>/<role>`. El runtime lee el parámetro de prefijo y
deriva de él la ruta del rol; no obtiene ni guarda ese valor en `.env`.

Roles consumidos por los procesos ENSAMBRIA:

| Proceso | Login PostgreSQL / parámetro |
| --- | --- |
| CORE API | `core_identity_auth_runtime` |
| CORE tenancy | `core_tenancy_runtime` |
| BUSINESS API | `business_establishment_catalog_runtime` |
| CORE y BUSINESS migrations | `core_migrator` |
| CORE email worker | `core_email_worker` |
| CORE outbox relay | `core_outbox_relay` |

Cada `SecureString` contiene un objeto JSON con `username`, `password`, `database`, `host`, `port`, `sslmode`.
El `username` debe coincidir con el nombre del rol. El backend lo lee con `--with-decryption`, valida
el rol y construye la URL PostgreSQL en memoria. No imprime ni persiste el valor recuperado.

Comprobación operativa sin revelar el valor del parámetro:

```bash
POSTGRES_SECRET_PREFIX="$(AWS_PROFILE=ensambria-staging aws ssm get-parameter \
  --name /ensambria/staging/postgres/secret-prefix \
  --query Parameter.Value --output text)"

AWS_PROFILE=ensambria-staging aws ssm get-parameter \
  --name "${POSTGRES_SECRET_PREFIX%/}/core_identity_auth_runtime" \
  --with-decryption --query Parameter.Type --output text
# Debe responder: SecureString. No mostrar ni guardar Parameter.Value.
```

Los límites de pool se leen como `String` en:

- `/ensambria/staging/postgres/capacity/client-pool-max`
- `/ensambria/staging/postgres/capacity/worker-pool-max`

Hay dos identidades mTLS distintas y no se comparten sus claves privadas:

- **AWS IAM Roles Anywhere:** `app-principal`, con clave privada

  `/etc/ensambria/credentials/app-principal/service.key`, root:root 0600.
  Solo el broker root `/usr/local/sbin/ensambria-postgres-ssm` utiliza
  `/root/.aws/config` y `aws_signing_helper`. Los procesos systemd no reciben
  `AWS_PROFILE`, no leen el perfil root ni pueden leer esta clave.

- **Cliente PostgreSQL:** certificados locales separados por backend:

  `/etc/ensambria/credentials/backend-core/` y
  `/etc/ensambria/credentials/backend-business/`. El despliegue los deja
  root-owned con grupo específico, directorios 0750 y archivos 0640.
  CORE y su email worker reciben `ensambria-core-db-client`; BUSINESS recibe
  `ensambria-business-db-client`; ambos migradores reciben ambos grupos.

Enrolar los certificados `backend-core` y `backend-business` siguiendo
`infra/step-ca/ENROLL-SERVICE.md` antes del primer despliegue que use SSM.
No reutilizar el certificado `app-principal` como certificado cliente PostgreSQL.

El broker ejecuta SSM como root bajo el perfil Roles Anywhere existente y limita
cada usuario Linux a sus roles y parámetros de pool autorizados. No utiliza access keys
permanentes ni entrega contraseñas o URLs al archivo `.env`.

El broker usa el rol AWS existente de `app-principal`. Su política debe permitir
`ssm:GetParameter` sobre: (1) el parámetro exacto
`parameter/ensambria/staging/postgres/secret-prefix`; (2) los parámetros de roles
bajo el prefijo validado por el instalador
`parameter/ensambria/staging/postgres/credentials/*`; y (3) los dos parámetros de
capacidad que consume el servicio. El broker limita además los logins por usuario
Linux. Si los SecureString usan una CMK administrada por ENSAMBRIA, el rol también
necesita `kms:Decrypt` sobre esa clave concreta.

Ejemplo de recursos SSM — limitarlo a los roles utilizados por el servicio:

```json
{
  "Effect": "Allow",
  "Action": "ssm:GetParameter",
  "Resource": [
    "arn:aws:ssm:us-east-1:939529920494:parameter/ensambria/staging/postgres/secret-prefix",
    "arn:aws:ssm:us-east-1:939529920494:parameter/ensambria/staging/postgres/credentials/*",
    "arn:aws:ssm:us-east-1:939529920494:parameter/ensambria/staging/postgres/capacity/client-pool-max",
    "arn:aws:ssm:us-east-1:939529920494:parameter/ensambria/staging/postgres/capacity/worker-pool-max"
  ]
}
```

**Paso 2 — Obtener el CA bundle desde Parameter Store:**

```bash
AWS_PROFILE=ensambria-staging aws ssm get-parameter \
  --name /ensambria/staging/pki/step-ca/root-ca-pem \
  --query "Parameter.Value" --output text \
  | tee /etc/ensambria/credentials/<app>/root_ca.crt > /dev/null

AWS_PROFILE=ensambria-staging aws ssm get-parameter \
  --name /ensambria/staging/pki/step-ca/intermediate-ca-pem \
  --query "Parameter.Value" --output text \
  | tee /etc/ensambria/credentials/<app>/intermediate_ca.crt > /dev/null

cat /etc/ensambria/credentials/<app>/root_ca.crt \
    /etc/ensambria/credentials/<app>/intermediate_ca.crt \
    > /etc/ensambria/credentials/<app>/ca-bundle.crt

# Verificar
openssl verify -CAfile /etc/ensambria/credentials/<app>/ca-bundle.crt \
  /etc/ensambria/credentials/<app>/service.crt
# Debe responder: OK
```

**Paso 3 — Cadenas de conexión con mTLS:**

Escritura (primario, `postgres.tail4eafc5.ts.net:5432`):

```text
postgresql://<usuario>:<contraseña>@postgres.tail4eafc5.ts.net:5432/ensambria?sslmode=verify-full&sslrootcert=/etc/ensambria/credentials/<app>/ca-bundle.crt&sslcert=/etc/ensambria/credentials/<app>/service.crt&sslkey=/etc/ensambria/credentials/<app>/service.key
```

Lectura (réplica, `app-replica.tail4eafc5.ts.net:5432`):

```text
postgresql://<usuario>:<contraseña>@app-replica.tail4eafc5.ts.net:5432/ensambria?sslmode=verify-full&sslrootcert=/etc/ensambria/credentials/<app>/ca-bundle.crt&sslcert=/etc/ensambria/credentials/<app>/service.crt&sslkey=/etc/ensambria/credentials/<app>/service.key
```

**Paso 4 — Verificar la conexión antes de arrancar la app:**

```bash
# Escritura — primario
psql "postgresql://<usuario>:<contraseña>@postgres.tail4eafc5.ts.net:5432/<dbname>?sslmode=verify-full&sslrootcert=...&sslcert=...&sslkey=..." \
  -c "SELECT pg_is_in_recovery(), current_user, inet_server_addr();"
# pg_is_in_recovery = f  ← es el primario

# Lectura — réplica
psql "postgresql://<usuario>:<contraseña>@app-replica.tail4eafc5.ts.net:5432/<dbname>?sslmode=verify-full&sslrootcert=...&sslcert=...&sslkey=..." \
  -c "SELECT pg_is_in_recovery(), current_user, inet_server_addr();"
# pg_is_in_recovery = t  ← es la réplica
```

### PgBouncer

PgBouncer escucha en `postgres.tail4eafc5.ts.net:6432` y hace pool hacia el primario.
Úsalo para escritura cuando la aplicación no gestione su propio pool.
Ver `docs/rules/ENSAMBRIA_Connection_Pooling_PostgreSQL.md` para la política de pools.

PostgreSQL no requiere un secreto de Secrets Manager ni permisos
`secretsmanager:GetSecretValue`. El permiso de Parameter Store y el acceso al CA
bundle se conceden por el rol existente usado por el broker; no se deben duplicar
credenciales PostgreSQL para cada backend.

Los permisos de Parameter Store para leer el CA bundle (ya incluidos en el rol
`ensambria-staging-postgres-vm` y necesarios para el enrolamiento de clientes):

```json
{
  "Effect": "Allow",
  "Action": "ssm:GetParameter",
  "Resource": [
    "arn:aws:ssm:us-east-1:939529920494:parameter/ensambria/staging/pki/step-ca/*"
  ]
}
```

### Error común — perfil AWS mal nombrado en la VM postgres

La VM postgres tiene históricamente el perfil nombrado `ensambria-postgres`.
Todos los scripts y aplicaciones deben usar `ensambria-staging`. El archivo
`/root/.aws/config` debe tener ambos nombres apuntando al mismo rol para
compatibilidad hacia atrás hasta que se unifique.

---

## Redis

### Estado actual — Redis

Redis corre en `100.83.115.18` (nodo Tailscale `redis`).
TLS mTLS habilitado con ACL — usuario `default` desactivado.
Configuración activa en `/etc/redis/ensambria.conf` con `port 0` (plaintext
desactivado) y `tls-port 6379`.

| Puerto | Uso |
| --- | --- |
| `6379` en Tailscale | Redis TLS (mTLS requerido, `tls-auth-clients yes`) |
| `9100` | node_exporter HTTPS + basic auth |
| `9101` | process_exporter HTTPS + basic auth |
| `9121` | redis_exporter HTTP |

### Cómo conectarse a Redis

**Obtener credenciales ACL:**

```bash
AWS_PROFILE=ensambria-staging aws secretsmanager get-secret-value \
  --secret-id "ensambria/staging/redis/acl" \
  --query SecretString --output text
```

Formato:

```json
{
  "username": "ensambria-cache",
  "password": "<contraseña>"
}
```

**Cadena de conexión con mTLS:**

```text
rediss://<username>:<password>@100.83.115.18:6379
```

Configuración TLS que el cliente debe pasar:

```text
CA bundle:    /etc/ensambria/credentials/<app>/ca-bundle.crt
Certificado:  /etc/ensambria/credentials/<app>/service.crt
Clave:        /etc/ensambria/credentials/<app>/service.key
```

Verificar la conexión antes de arrancar:

```bash
redis-cli --tls \
  --cacert /etc/ensambria/credentials/<app>/ca-bundle.crt \
  --cert /etc/ensambria/credentials/<app>/service.crt \
  --key /etc/ensambria/credentials/<app>/service.key \
  -h 100.83.115.18 -p 6379 \
  --user ensambria-cache --pass <password> \
  ping
# Debe responder: PONG
```

### Reglas de uso obligatorias de Redis

- **Solo caché con TTL** — siempre `SET ... EX <segundos>` o `SETEX`
- **No es fuente de verdad** — si Redis cae, la app reconstruye desde PostgreSQL
- **No es canal de mensajería** — para eventos durables usar NATS JetStream

### Rol IAM de Redis

```json
{
  "Effect": "Allow",
  "Action": ["secretsmanager:GetSecretValue", "secretsmanager:DescribeSecret"],
  "Resource": "arn:aws:secretsmanager:us-east-1:939529920494:secret:ensambria/staging/redis/acl*"
}
```

---

## NATS JetStream

### Estado actual — NATS

NATS corre en `nats.tail4eafc5.ts.net` (`100.124.106.99`), puerto `4222`.
JetStream está activo con stream `ENSAMBRIA` configurado.

| Puerto | Uso |
| --- | --- |
| `4222` | Clientes mTLS (TLS requerido) |
| `8222` | HTTP monitoring — solo localhost |
| `7777` | Prometheus exporter HTTPS |
| `9100` | node_exporter HTTPS + basic auth |
| `9256` | process_exporter HTTPS + basic auth |

### Cómo conectarse a NATS

**Obtener credenciales del usuario ACL:**

```bash
AWS_PROFILE=ensambria-staging aws secretsmanager get-secret-value \
  --secret-id "ensambria/staging/nats/<nombre-app>" \
  --query SecretString --output text
```

**Cadena de conexión (Rust/async-nats):**

```rust
async_nats::ConnectOptions::new()
    .tls_client_config(/* CA bundle, cert y key de /etc/ensambria/credentials/<app>/ */)
    .user_and_password("<usuario>", "<contraseña>")
    .connect("tls://nats.tail4eafc5.ts.net:4222")
    .await?
```

### Reglas de uso obligatorias de NATS

- **JetStream** para eventos durables (Outbox/Inbox) — ver `docs/rules/ENSAMBRIA_Transactional_Outbox_Inbox.md`
- **NATS Core** solo para fan-out efímero entre réplicas de un mismo servicio
- **No usar NATS como RPC** — para llamadas síncronas usar gRPC
- Consumir idempotentemente — asumir at-least-once delivery
- Cada aplicación tiene su propio namespace de subjects — no publicar en subjects ajenos

### Rol IAM de NATS

```json
{
  "Effect": "Allow",
  "Action": ["secretsmanager:GetSecretValue", "secretsmanager:DescribeSecret"],
  "Resource": "arn:aws:secretsmanager:us-east-1:939529920494:secret:ensambria/staging/nats/<nombre-app>*"
}
```

---

## SMTP transaccional de CORE

La configuración SMTP y la API key de Resend se guardan en AWS Secrets Manager,
no en `.env`, SSM PostgreSQL ni variables del proceso.

- Secret ID: `ensambria/staging/core/email/smtp`
- Tipo: `SecretString` JSON
- Campos exactos: `host`, `port` (número), `username`, `password` y `from`.

Ejemplo de estructura (usar valores reales de Resend; no guardar el ejemplo
como secreto de producción):

```json
{
  "host": "smtp.resend.com",
  "port": 587,
  "username": "resend",
  "password": "<Resend API key>",
  "from": "notificaciones@dominio-verificado.example"
}
```

Crear o rotar el secreto y conceder lectura al rol IAM existente de
`app-principal` antes del primer despliegue que use el worker, mediante:

**Orden obligatorio para staging:** el workflow de despliegue se dispara automáticamente
cuando la validación de un push a `main` termina correctamente. Por eso, en la primera
implantación ejecuta este provisionador desde un checkout de la rama que contiene el
cambio, **antes de fusionar el PR**. Así el primer despliegue ya encontrará el secreto y
su permiso IAM; el preflight seguirá fallando de forma cerrada antes de migrar si alguno
falta o no puede leerse.

```bash
AWS_PROFILE=<perfil-administrativo> bash infra/core/provision-core-smtp-secret.sh \
  --app-vm-role <role-arn-exacto-de-app-principal>
```

El script solicita la contraseña sin eco, crea/actualiza el secreto y crea una
política inline separada que concede únicamente
`secretsmanager:GetSecretValue` sobre el ARN exacto de ese secreto. Si se usa
una clave KMS administrada por el cliente, el script añade también `kms:Decrypt`
sobre esa clave exacta, condicionado a `kms:ViaService` de Secrets Manager y al
contexto ARN del mismo secreto. La política de la clave KMS debe permitir que
el rol use permisos IAM para ese acceso; el script no reemplaza ni amplía la
key policy existente.

El perfil administrativo que ejecuta el script necesita permisos de
`sts:GetCallerIdentity`, `secretsmanager:DescribeSecret`,
`secretsmanager:CreateSecret` (solo para la primera creación),
`secretsmanager:PutSecretValue`, `iam:GetRole` y `iam:PutRolePolicy` sobre
el rol indicado. Para un secreto existente cifrado con una CMK administrada por
el cliente, necesita además `kms:DescribeKey`, `kms:GenerateDataKey` y
`kms:Decrypt` en esa clave; su key policy debe permitir esas operaciones a
través de Secrets Manager. El provisionador no altera la key policy ni cambia
la clave del secreto. Pasa exactamente el `role-arn` que aparece en
`/root/.aws/config` bajo `[profile ensambria-staging]` en la VM de aplicación.
El script valida el ARN con `iam:GetRole` y extrae el nombre que exige
`iam:PutRolePolicy`; no tienes que convertir el ARN a mano.

El worker se ejecuta como el usuario no-login `ensambria-core-email-worker`,
distinto de `ensambria-core`. El broker root-owned utiliza el perfil
`ensambria-staging` y la clave `app-principal` ya instalada; valida la UID
del socket Unix y permite exclusivamente a ese usuario solicitar
`secret staging smtp`. CORE API, BUSINESS y los migradores no reciben esa
autorización. El worker no obtiene perfil AWS, access keys, clave privada
`app-principal` ni variables `CORE_SMTP_*`. El despliegue consulta el secreto
a través del broker como el usuario del worker y falla antes de las migraciones
si falta, está mal formado, la política IAM no permite leerlo o la allowlist
no coincide. Después de rotar el valor, reinicia
`ensambria-core-email-worker.service` en la VM de aplicación o ejecuta el
despliegue de staging para que el proceso cargue la nueva versión.

Para Resend se usa STARTTLS en `smtp.resend.com:587`. El campo `from` debe
pertenecer al dominio de envío verificado en Resend. Añade a Cloudflare los
registros DNS exactos solicitados por Resend; no alteres los nameservers de
IONOS/Cloudflare ni los MX raíz existentes.

---

## step-ca

```text
VM:          secretos.tail4eafc5.ts.net  (root@100.108.65.52)
Puerto:      9000
URL:         https://secretos.tail4eafc5.ts.net:9000
Fingerprint: 2753516800467d8b151faa2f7ce5251eb43476a732c1b4c20d2c9ca86ecef76f
```

step-ca no es un servicio al que las aplicaciones se conecten directamente en runtime.
Su función es emitir certificados durante el enrolamiento. Ver `infra/step-ca/ENROLL-SERVICE.md`.

---

## Checklist de conexión para una aplicación nueva

- [ ] Seguido `infra/step-ca/ENROLL-SERVICE.md` completo — certificado mTLS emitido
- [ ] CA bundle (`root_ca.crt` + `intermediate_ca.crt` → `ca-bundle.crt`) creado con `tee`, no con `echo >`
- [ ] `openssl verify -CAfile ca-bundle.crt service.crt` responde `OK`
- [ ] Perfil `ensambria-staging` en `/root/.aws/config` apunta a cuenta `939529920494`
- [ ] `AWS_PROFILE=ensambria-staging aws sts get-caller-identity` devuelve rol correcto
- [ ] Prueba de acceso denegado fuera de scope falla con `AccessDeniedException`
- [ ] `postgres/secret-prefix` existe como SSM `String` y cada login requerido existe como SSM `SecureString` bajo ese prefijo; el broker puede leerlos con la identidad existente
- [ ] Conexión a primario (`5432`) verificada — `pg_is_in_recovery = f`
- [ ] Conexión a réplica (`5433`) verificada — `pg_is_in_recovery = t`
- [ ] Secreto de Redis existe y la app puede leerlo (si usa Redis)
- [ ] Secreto de NATS existe y la app puede leerlo (si usa NATS)
- [ ] Timer de renovación de certificado instalado y activo

---

## Referencia rápida

| Servicio | Host Tailscale | Puerto escritura | Puerto lectura | Configuración AWS |
| --- | --- | --- | --- | --- |
| PostgreSQL primario | `postgres.tail4eafc5.ts.net` | `5432` | — | SSM `SecureString` por rol |
| PostgreSQL réplica | `app-replica.tail4eafc5.ts.net` | — | `5432` | mismo contrato SSM por rol |
| PgBouncer | `postgres.tail4eafc5.ts.net` | `6432` | — | mismo contrato SSM por rol |
| Redis (TLS mTLS) | `100.83.115.18` | `6379` | — | `ensambria/staging/redis/acl` |
| NATS JetStream | `nats.tail4eafc5.ts.net` | `4222` | — | `ensambria/staging/nats/<app>` |
| step-ca | `secretos.tail4eafc5.ts.net` | `9000` | — | — |

| Recurso IAM | ARN |
| --- | --- |
| Trust Anchor | `arn:aws:rolesanywhere:us-east-1:939529920494:trust-anchor/882f10e2-5c66-4c17-b8f2-d812436aed34` |
| Profile postgres VM | `arn:aws:rolesanywhere:us-east-1:939529920494:profile/3117ccac-d51d-48c5-a011-cd76abf5c37d` |
| Profile redis VM | `arn:aws:rolesanywhere:us-east-1:939529920494:profile/b564d4fc-beb6-4367-8bce-31b913835d3d` |
| Profile NATS VM | `arn:aws:rolesanywhere:us-east-1:939529920494:profile/0e33b3b3-d74b-4b11-b0f3-51e860f3ccf7` |
| Profile step-ca VM | `arn:aws:rolesanywhere:us-east-1:939529920494:profile/c8b15e33-7041-4527-8803-851794fe8501` |
| Rol postgres VM | `arn:aws:iam::939529920494:role/ensambria-staging-postgres-vm` |
| Rol redis VM | `arn:aws:iam::939529920494:role/ensambria-staging-redis-vm` |
| Rol NATS VM | `arn:aws:iam::939529920494:role/ensambria-staging-nats-vm` |
| Rol step-ca VM | `arn:aws:iam::939529920494:role/ensambria-staging-step-ca-vm` |

---

## Cómo conectar un backend Rust en runtime

### Regla fundamental

Las contraseñas y credenciales **nunca van en `.env`, archivos de configuración
ni en el repositorio**. Cada servicio obtiene la identidad AWS mediante el
certificado `app-principal` que permanece root-only; los procesos de aplicación
no reciben el perfil AWS ni acceso a esa clave privada.

### PostgreSQL — SSM Parameter Store, por rol

PostgreSQL staging no usa `POSTGRES_SECRET_ID`, `DATABASE_URL` ni URLs por rol en `.env`.
Cada login se lee desde su propio SSM `SecureString`. La ruta completa se construye
como `<valor-de-/ensambria/staging/postgres/secret-prefix>/<role>`; el valor actual,
validado por el instalador, es `/ensambria/staging/postgres/credentials`:

| Pool / proceso | Login PostgreSQL |
| --- | --- |
| CORE API | `core_identity_auth_runtime` |
| CORE Tenancy | `core_tenancy_runtime` |
| BUSINESS | `business_establishment_catalog_runtime` |
| Migraciones CORE/BUSINESS | `core_migrator` |
| Email worker | `core_email_worker` |
| Outbox relay | `core_outbox_relay` |

Cada valor JSON contiene `username`, `password`, `database`, `host`, `port` y `sslmode`.
El backend valida que `username` coincida con el rol solicitado y construye la URL mTLS
en memoria. El broker root `/usr/local/sbin/ensambria-postgres-ssm` ejecuta
`aws ssm get-parameter --with-decryption` con IAM Roles Anywhere y autoriza cada usuario
Linux únicamente para sus roles permitidos.

Los límites de pool se leen de SSM `String`: `client-pool-max` y `worker-pool-max` bajo
`/ensambria/staging/postgres/capacity/`. No se incluyen URLs, usuarios, passwords,
hosts/puertos ni límites de pool PostgreSQL en `.env`.

El cliente mTLS de PostgreSQL usa certificados independientes:

- CORE: `/etc/ensambria/credentials/backend-core/`.
- BUSINESS: `/etc/ensambria/credentials/backend-business/`.

El certificado `app-principal` es únicamente la identidad IAM. No se usa como certificado
cliente PostgreSQL ni se comparte con systemd. Los grupos `ensambria-core-db-client` y
`ensambria-business-db-client` otorgan lectura solo al backend correspondiente; los
migradores usan ambos.

### Qué va en el `.env` del backend

Solo referencias para las dependencias que continúan usando Secrets Manager y ajustes
de aplicación no sensibles. Ejemplo:

```env
NATS_SECRET_ID=ensambria/staging/nats/backend-core
REDIS_SECRET_ID=ensambria/staging/redis/acl
NATS_HOST=nats.tail4eafc5.ts.net
NATS_PORT=4222
REDIS_HOST=100.83.115.18
REDIS_PORT=6379
CORE_PUBLIC_BASE_URL=https://<dominio-publico>
```

No añadas `AWS_PROFILE`, `POSTGRES_SECRET_ID`, `DATABASE_URL`, `MIGRATIONS_DATABASE_URL`,
`BUSINESS_DATABASE_URL`, `CORE_TENANCY_DATABASE_URL`, `TLS_CA_BUNDLE`, `TLS_CERT` o
`TLS_KEY` al `.env` de staging.

### Flujo de arranque

```text
1. systemd inicia el proceso sin credenciales AWS ni URLs PostgreSQL heredadas.
2. El runtime selecciona el login PostgreSQL que corresponde a su pool.
3. El runtime consulta los secretos autorizados mediante el socket Unix local del broker root-owned; no ejecuta sudo ni AWS CLI.
4. El broker obtiene el SecureString del rol con IAM Roles Anywhere y lo devuelve en memoria.
5. El runtime construye la conexión mTLS con el certificado backend-core o backend-business.
6. El pool aplica el límite obtenido desde el SSM String correspondiente.
```

Las contraseñas no se escriben en disco ni se imprimen en logs.

### Ejemplo Rust — leer secreto y conectar Redis con TLS

```rust
use redis::AsyncCommands;

async fn build_redis_client(config: &AppConfig) -> Result<redis::Client, Error> {
    let aws_cfg = aws_config::defaults(BehaviorVersion::latest()).load().await;
    let sm_client = Client::new(&aws_cfg);

    let secret = sm_client
        .get_secret_value()
        .secret_id(&config.redis_secret_id)
        .send()
        .await?;

    #[derive(Deserialize)]
    struct RedisSecret { username: String, password: String }
    let creds: RedisSecret = serde_json::from_str(
        secret.secret_string().unwrap_or_default()
    )?;

    // rediss:// activa TLS; el cliente debe configurar el CA bundle
    let url = format!(
        "rediss://{}:{}@{}:{}",
        creds.username, creds.password,
        config.redis_host, config.redis_port
    );

    redis::Client::open(url).map_err(Into::into)
}
```

### Ejemplo Rust — leer secreto y conectar NATS con mTLS

```rust
use async_nats::ConnectOptions;

async fn build_nats_client(config: &AppConfig) -> Result<async_nats::Client, Error> {
    let aws_cfg = aws_config::defaults(BehaviorVersion::latest()).load().await;
    let sm_client = Client::new(&aws_cfg);

    let secret = sm_client
        .get_secret_value()
        .secret_id(&config.nats_secret_id)
        .send()
        .await?;

    #[derive(Deserialize)]
    struct NatsSecret { username: String, password: String }
    let creds: NatsSecret = serde_json::from_str(
        secret.secret_string().unwrap_or_default()
    )?;

    ConnectOptions::new()
        .tls_client_config(
            build_tls_config(
                &config.tls_ca_bundle,
                &config.tls_cert,
                &config.tls_key,
            )?
        )
        .user_and_password(creds.username, creds.password)
        .connect(format!("tls://{}:{}", config.nats_host, config.nats_port))
        .await
        .map_err(Into::into)
}
```

### Qué crear en AWS antes de arrancar el backend

Antes de arrancar un backend nuevo en staging, crear su secreto en Secrets Manager
desde la máquina local con el perfil `aws-stack-2`:

```bash
# PostgreSQL — usuario específico para este backend
aws --profile aws-stack-2 secretsmanager create-secret \
  --name "ensambria/staging/postgres/backend-core" \
  --secret-string '{"username":"backend_core","password":"<contraseña-generada>"}' \
  --tags Key=ManagedBy,Value=ENSAMBRIA Key=Environment,Value=staging

# NATS — usuario ACL para este backend
aws --profile aws-stack-2 secretsmanager create-secret \
  --name "ensambria/staging/nats/backend-core" \
  --secret-string '{"username":"CN=backend-core","password":"<contraseña-generada>"}' \
  --tags Key=ManagedBy,Value=ENSAMBRIA Key=Environment,Value=staging
```

Redis usa un secreto compartido (`ensambria/staging/redis/acl`) — todos los
backends que usan Redis leen el mismo secreto con el usuario `ensambria-cache`.

### Qué NO hacer nunca

```env
# MAL — contraseñas en .env
POSTGRES_PASSWORD=mi_contraseña_secreta
REDIS_PASSWORD=otra_contraseña

# MAL — connection string con credenciales
DATABASE_URL=postgresql://user:password@host/db
```

```rust
// MAL — credenciales hardcodeadas en código
let conn = PgPool::connect("postgresql://user:hardcoded@host/db").await?;

// MAL — loguear credenciales
tracing::info!("Connecting with password: {}", creds.password);
```

---

## Documentos relacionados

- `infra/step-ca/ENROLL-SERVICE.md` — enrolar una VM nueva en mTLS e IAM Roles Anywhere
- `.github/skills/mtls-aws-workload-identity/SKILL.md` — ARNs, roles y procedimiento AWS completo
- `docs/rules/ENSAMBRIA_Connection_Pooling_PostgreSQL.md` — política de pools PostgreSQL
- `docs/rules/ENSAMBRIA_Transactional_Outbox_Inbox.md` — Outbox/Inbox con NATS JetStream
- `docs/adr/ADR-0013-aws-configuration-secrets-mtls.md` — decisión de arquitectura mTLS
