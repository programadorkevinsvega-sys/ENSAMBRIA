---
name: mtls-aws-workload-identity
description: "Use when connecting any backend, service, or VM to AWS resources (Secrets Manager, Parameter Store) using mTLS certificates and IAM Roles Anywhere instead of long-lived access keys. Covers certificate issuance, aws_signing_helper profile setup, automatic renewal, and verification."
---

# mTLS y AWS Workload Identity

Revisada el 2026-12-08.

## Objetivo

Conectar cualquier servicio o VM de ENSAMBRIA a AWS sin access keys permanentes usando IAM Roles Anywhere con certificados X.509 emitidos por step-ca. Los servicios se identifican con un certificado mTLS; Roles Anywhere valida ese certificado contra el Trust Anchor y emite credenciales temporales de corta duración (1 hora).

## Alcance

Emisión de certificados de workload con step-ca, configuración de `aws_signing_helper`, creación de roles IAM y profiles de Roles Anywhere, renovación automática de certificados, y verificación de identidad y aislamiento en la cuenta `939529920494` (`aws-stack-2`).

## Cuándo activarla

- Un backend, BFF, worker o VM nueva necesita acceso a AWS Secrets Manager o Parameter Store.
- Se va a enrolar una VM nueva en staging.
- Se rota o renueva un certificado de workload.
- Hay un error `AccessDeniedException` o `Untrusted signing certificate` en un workload existente.
- Se conecta un servicio nuevo a PostgreSQL, Redis o NATS y necesita leer sus credenciales de AWS.

## Referencias normativas obligatorias

- [ADR-0013 — AWS para configuración, secretos e identidad mTLS](../../../docs/adr/ADR-0013-aws-configuration-secrets-mtls.md)
- [ARCHITECTURE_RULES.md](../../../ARCHITECTURE_RULES.md) — sección de secretos y AWS
- [infra/step-ca/ENROLL-SERVICE.md](../../../infra/step-ca/ENROLL-SERVICE.md) — procedimiento de enrolamiento
- [infra/CONNECT-SERVICE.md](../../../infra/CONNECT-SERVICE.md) — cómo conectar aplicaciones a los servicios

## Aplicación obligatoria en ENSAMBRIA

Esta skill aplica desde la primera fase que conecte un servicio a AWS. Consulta [AGENTS.md](../../../AGENTS.md) y [ARCHITECTURE_RULES.md](../../../ARCHITECTURE_RULES.md) antes de actuar.

Para cada enrolamiento, distinguir:

- **REQUERIDO**: certificado mTLS, perfil AWS, rol IAM con mínimo privilegio
- **DISEÑADO**: Trust Anchor y profile de Roles Anywhere verificados o creados
- **IMPLEMENTADO**: certificado instalado, perfil configurado, timer activo
- **VALIDADO**: prueba de identidad + prueba de acceso denegado ejecutadas
- **APROBADO**: el propietario confirma el enrolamiento completo
- **BLOQUEADO**: documentar el bloqueo exacto si falta algún prerequisito

Revisar los ADR aplicables antes de crear recursos AWS:

- ADR ratificados: [ADR-0013](../../../docs/adr/ADR-0013-aws-configuration-secrets-mtls.md)

Registrar evidencia de cada paso: salida de `sts get-caller-identity`, resultado de `openssl verify`, estado del timer.

**Pasos obligatorios antes de actuar:**

1. Verificar con `aws --profile aws-stack-2 sts get-caller-identity` que el perfil apunta a la cuenta `939529920494`. **Nunca usar el perfil `default`** (apunta a `939529920494`).
2. Verificar que no existen ya los recursos en AWS antes de crearlos: `rolesanywhere list-trust-anchors`, `list-profiles`, `iam list-roles`.
3. El perfil canónico en `/root/.aws/config` de cada VM es siempre `ensambria-staging`.
4. Los certificados se firman **desde la VM de step-ca** (`secretos.tail4eafc5.ts.net`) usando el contenedor `step-ca-cli`. Nunca se copia la contraseña del provisioner a otras VMs.
5. Toda configuración nueva termina con dos pruebas: identidad correcta en cuenta `939529920494` y acceso denegado fuera del scope (`AccessDeniedException`).

## Procedimiento operativo

### Recursos existentes en aws-stack-2 (cuenta 939529920494)

| Recurso | ARN |
| --- | --- |
| Trust Anchor | `arn:aws:rolesanywhere:us-east-1:939529920494:trust-anchor/882f10e2-5c66-4c17-b8f2-d812436aed34` |
| Profile step-ca VM | `arn:aws:rolesanywhere:us-east-1:939529920494:profile/c8b15e33-7041-4527-8803-851794fe8501` |
| Profile postgres VM | `arn:aws:rolesanywhere:us-east-1:939529920494:profile/3117ccac-d51d-48c5-a011-cd76abf5c37d` |
| Profile redis VM | `arn:aws:rolesanywhere:us-east-1:939529920494:profile/b564d4fc-beb6-4367-8bce-31b913835d3d` |
| Profile NATS VM | `arn:aws:rolesanywhere:us-east-1:939529920494:profile/0e33b3b3-d74b-4b11-b0f3-51e860f3ccf7` |
| Profile app-principal | `arn:aws:rolesanywhere:us-east-1:939529920494:profile/9ecea8f2-dd43-428d-a4ea-1eb4e7490aa9` |
| Profile app-replica | `arn:aws:rolesanywhere:us-east-1:939529920494:profile/10a3a4e3-8ee7-4525-997d-a821344629bd` |

### Pasos para enrolar un servicio nuevo

Ver `infra/step-ca/ENROLL-SERVICE.md` para el procedimiento completo. Resumen:

1. Generar clave privada y CSR en la VM del servicio
2. Firmar el CSR desde `secretos` con el contenedor `step-ca-cli`
3. Instalar certificado y CA bundle en la VM
4. Crear rol IAM y profile en aws-stack-2 (si no existe para ese servicio)
5. Configurar `/root/.aws/config` con `credential_process = aws_signing_helper`
6. Verificar identidad + prueba de acceso denegado fuera de scope
7. Instalar timer de renovación automática

### Excepción PostgreSQL staging — SSM broker con identidad app-principal

PostgreSQL staging publica el prefijo de credenciales como SSM `String` en
`/ensambria/staging/postgres/secret-prefix`; el instalador valida que su valor sea
`/ensambria/staging/postgres/credentials`. El runtime deriva desde ese valor cada ruta
`<prefix>/<role>` y obtiene cada login como SSM `SecureString`. Los límites de pools se leen de SSM `String`:
`/ensambria/staging/postgres/capacity/client-pool-max` y
`/ensambria/staging/postgres/capacity/worker-pool-max`. No se usan URLs ni credenciales PostgreSQL
en `.env`.

Los procesos systemd no reciben `AWS_PROFILE`, `AWS_CONFIG_FILE` ni acceso de lectura a la clave
privada. El despliegue instala `/usr/local/sbin/ensambria-postgres-ssm` como broker root activado
por `systemd` mediante `/run/ensambria-postgres-ssm.sock` (`Accept=yes`). Los clientes Rust se
conectan directamente al socket Unix; no invocan `sudo`, AWS CLI ni SDK para leer credenciales
PostgreSQL. El broker verifica la UID del proceso con `SO_PEERCRED` y limita cada solicitud por
identidad del proceso, operación, ambiente y allowlist de roles/capacidades. El grupo del socket
solo permite conectar y no sustituye esa autorización interna. El broker usa el perfil existente
`/root/.aws/config` (`ensambria-staging`) y `aws_signing_helper`; el modo CLI root queda reservado
para la comprobación de identidad del despliegue.

La clave de `app-principal` se mantiene `root:root 0600` y nunca se entrega a procesos systemd.
Para el cliente PostgreSQL se usan certificados locales distintos, enrolados en step-ca:
`backend-core` en `/etc/ensambria/credentials/backend-core/` y `backend-business`
en `/etc/ensambria/credentials/backend-business/`. El despliegue crea los grupos
`ensambria-core-db-client` y `ensambria-business-db-client`, limita sus archivos a
`root:<grupo> 0640` y concede cada grupo solo a los procesos de ese backend.
CORE y su worker usan el primer grupo; BUSINESS usa el segundo; los migradores usan ambos.
No reutilices `app-principal` como certificado cliente PostgreSQL.

**No** añadas los usuarios de servicio a un grupo que pueda leer la clave privada IAM, no cambies
su modo `0600`, no copies el perfil root a `/home`, y no crees access keys permanentes.
El preflight consulta cada rol autorizado con `--with-decryption` y valida el tipo del parámetro
sin imprimir su valor. La autorización PostgreSQL sigue aplicándose con el login específico del rol.

### Errores comunes y solución

| Error | Causa | Solución |
| --- | --- | --- |
| `Untrusted signing certificate` | El Trust Anchor no tiene root + intermediate | Actualizar bundle del Trust Anchor |
| `AccessDeniedException` | Política IAM insuficiente o perfil incorrecto | Revisar rol y profile ARNs |
| `a sleep impl must be provided` | AWS SDK sin `rt-tokio` | Agregar `aws-smithy-async` con feature `rt-tokio` |
| SSH a secretos innecesario | step no se instala en el host | Usar el contenedor `step-ca-cli` via Docker Compose |
| `permission denied` en `/requests` | Usuario 1000 no puede escribir | `chown root:1000` y `chmod 0775` en el directorio |

## Restricciones

- **Una clave privada por VM.** Nunca copiar ni compartir claves entre VMs.
- **Mínimo privilegio por rol.** Cada rol solo accede a los secretos de su servicio y ambiente.
- **Sin access keys permanentes.** Ningún workload usa `AWS_ACCESS_KEY_ID` hardcodeado.
- **Siempre perfil `aws-stack-2`.** Verificar con `sts get-caller-identity` antes de crear cualquier recurso.
- **Certificados en `/etc/ensambria/credentials/<servicio>/`.** Permisos `0750` en el directorio, `0600` en la clave, `0644` en el certificado.
- La contraseña del provisioner vive solo en `secretos` — nunca copiarla a otra VM.

## Validaciones obligatorias

Antes de declarar un enrolamiento completo:

1. `openssl verify -CAfile ca-bundle.crt service.crt` responde `OK`
2. `AWS_PROFILE=ensambria-staging aws sts get-caller-identity` devuelve rol correcto en `939529920494`
3. `AWS_PROFILE=ensambria-staging aws ssm get-parameter --name /ensambria/production/...` falla con `AccessDeniedException`
4. Timer `ensambria-renew-vm-cert.timer` activo y en estado `waiting`
5. Ejecución manual del service reporta `certificado vence en N días`

## Criterios de finalización

La skill se considera aplicada correctamente cuando:

- El servicio tiene certificado mTLS emitido por `ENSAMBRIA Staging Intermediate CA`
- El perfil `ensambria-staging` en la VM devuelve identidad en cuenta `939529920494`
- El servicio puede leer los secretos de su alcance según el almacén aprobado; PostgreSQL staging usa el SSM broker descrito arriba
- El acceso fuera de scope falla con `AccessDeniedException`
- El timer de renovación está activo

## Conflictos y excepciones

- En CI de integración (GitHub Actions), los servicios usan `DATABASE_URL` directamente — no hay certificados mTLS en el runner. El código debe hacer fallback a variables de entorno directas cuando están presentes.
- Si el Trust Anchor necesita actualizarse, el tiempo de propagación en AWS es de ~5 segundos.

## Mandatory traceability chain and phase acceptance

Apply the [mandatory traceability standard](../../../docs/rules/ENSAMBRIA_Requirement_to_Acceptance_Traceability.md).

Every task that defines, changes, implements, reviews, verifies, or accepts
requirements, architecture, code, infrastructure, controls, documentation,
or tests MUST preserve and link this canonical chain:

`REQUERIMIENTO → PRD → ROADMAP → CRITERIOS → IMPLEMENTACIÓN → PRUEBAS → EVIDENCIA → ACEPTACIÓN`

Map each deliverable to the approved source requirement and normative
rule/section, PRD requirement (when it is a product requirement), roadmap
phase/subphase and owner, stable criterion ID in root `CRITERIOS.md`,
implementation path and PR/commit, executed test/scenario, and reproducible
evidence with exact SHA, workflow/run/job, environment, and result. For a
cross-cutting engineering or domain rule that is not a product requirement,
do not invent an RF: cite the normative source and map it directly to the
applicable phase criterion; justify any N/A.

Keep the criterion states distinct: `PENDIENTE`, `IMPLEMENTADO`, and
`VERIFICADO`. A merged PR proves integration, not verification. A written
test is not evidence until executed. Verification applies only to the
criterion and scenarios actually covered. A verified criterion does not
accept a whole subphase, and subphase acceptance does not accept the phase.
Formal acceptance requires all mandatory criteria verified and the owner's
explicit approval. Never skip a stage or overstate status.

## Mantenimiento

Actualizar esta skill cuando:

- Se agregue una VM nueva al tailnet y se enrole
- Se creen nuevos roles IAM o profiles de Roles Anywhere
- Cambien los ARNs de los recursos AWS existentes
- Se detecten nuevos errores comunes durante enrolamientos
