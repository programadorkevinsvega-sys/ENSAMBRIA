---
name: mtls-aws-workload-identity
description: "Use when connecting any backend, service, or VM to AWS resources (Secrets Manager, Parameter Store, S3, etc.) using mTLS certificates and IAM Roles Anywhere instead of long-lived access keys. Covers certificate issuance, aws_signing_helper profile setup, automatic renewal, and verification."
---

# mTLS y AWS Workload Identity — ENSAMBRIA Staging

## Objetivo

Conectar cualquier servicio o VM de ENSAMBRIA a AWS sin access keys permanentes.
El servicio se identifica con un certificado X.509 emitido por step-ca; IAM Roles Anywhere
valida ese certificado contra el Trust Anchor y emite credenciales temporales de corta
duración (1 hora) que el SDK de AWS consume de forma transparente.

## Cuándo activar esta skill

- Un backend, BFF, worker o script necesita leer secretos de AWS Secrets Manager.
- Un servicio necesita leer parámetros de AWS Parameter Store.
- Una VM nueva se incorpora a staging y necesita identidad AWS.
- Se va a configurar PostgreSQL, Redis, NATS u otro servicio de infraestructura que necesite credenciales AWS.
- Se va a rotar o renovar un certificado de workload manualmente.
- Hay un error `AccessDeniedException` o `Untrusted signing certificate` en un workload existente.

## Infraestructura existente en aws-stack-2 (cuenta 965010002417, us-east-1)

Antes de crear cualquier recurso, **verifica que no existe ya** con:

```bash
aws --profile aws-stack-2 rolesanywhere list-trust-anchors --output table
aws --profile aws-stack-2 rolesanywhere list-profiles --output table
aws --profile aws-stack-2 iam list-roles \
  --query "Roles[?contains(RoleName,'ensambria')].RoleName" --output table
```

Los recursos de staging ya desplegados son:

| Recurso | Nombre | ID / ARN |
|---|---|---|
| Trust Anchor | `ensambria-staging-step-ca` | `arn:aws:rolesanywhere:us-east-1:965010002417:trust-anchor/d541efc6-944f-4daa-94fe-2f47f549e931` |
| Profile step-ca VM | `ensambria-staging-step-ca-vm` | `arn:aws:rolesanywhere:us-east-1:965010002417:profile/f75fea0c-c48f-46bf-92ad-a0975811c3d8` |
| Profile postgres VM | `ensambria-staging-postgres-vm` | `arn:aws:rolesanywhere:us-east-1:965010002417:profile/ba9e2a58-adbd-4bc9-a773-4f493fcd97f9` |
| Profile redis VM | `ensambria-staging-redis-vm` | `arn:aws:rolesanywhere:us-east-1:965010002417:profile/7f545f3a-7f7f-42ef-8178-fc1d3cc0cc51` |
| Profile NATS VM | `ensambria-staging-nats-vm` | `arn:aws:rolesanywhere:us-east-1:965010002417:profile/450b2fe6-db78-4bab-a633-2a56b46f2f3e` |
| Rol step-ca VM | `ensambria-staging-step-ca-vm` | `arn:aws:iam::965010002417:role/ensambria-staging-step-ca-vm` |
| Rol postgres VM | `ensambria-staging-postgres-vm` | `arn:aws:iam::965010002417:role/ensambria-staging-postgres-vm` |
| Rol redis VM | `ensambria-staging-redis-vm` | `arn:aws:iam::965010002417:role/ensambria-staging-redis-vm` |
| Rol NATS VM | `ensambria-staging-nats-vm` | `arn:aws:iam::965010002417:role/ensambria-staging-nats-vm` |
| Root CA | — | fingerprint `2753516800467d8b151faa2f7ce5251eb43476a732c1b4c20d2c9ca86ecef76f` |

**Perfil AWS a usar siempre:** `aws-stack-2` (cuenta `965010002417`).
Nunca trabajar en el perfil `default` (cuenta `939529920494`) para recursos ENSAMBRIA.

## Procedimiento: conectar un nuevo servicio

### Paso 1 — Determinar si el servicio necesita un perfil nuevo o puede usar uno existente

Cada VM física o grupo de servicios co-residentes comparte un rol IAM y un profile de
Roles Anywhere. Un servicio nuevo en una VM ya enrolada **no necesita un perfil nuevo**;
solo necesita que su proceso tenga acceso al certificado y la clave privada de esa VM.

Crea un rol y profile nuevos únicamente cuando:
- Es una VM física distinta.
- El servicio necesita permisos AWS distintos a los de los roles existentes.

### Paso 2 — Crear rol IAM y profile (solo si aplica el paso 1)

**2a. Trust policy** — siempre igual para todos los roles de Roles Anywhere de ENSAMBRIA:

```bash
cat > /tmp/trust-policy.json <<EOF
{
  "Version": "2012-10-17",
  "Statement": [{
    "Effect": "Allow",
    "Principal": { "Service": "rolesanywhere.amazonaws.com" },
    "Action": ["sts:AssumeRole", "sts:TagSession", "sts:SetSourceIdentity"],
    "Condition": {
      "ArnEquals": {
        "aws:SourceArn": "arn:aws:rolesanywhere:us-east-1:965010002417:trust-anchor/d541efc6-944f-4daa-94fe-2f47f549e931"
      }
    }
  }]
}
EOF
```

**2b. Crear el rol** con mínimo privilegio — solo los recursos que ese servicio necesita:

```bash
aws --profile aws-stack-2 iam create-role \
  --role-name "ensambria-staging-<nombre-servicio>-vm" \
  --assume-role-policy-document file:///tmp/trust-policy.json \
  --description "Rol para <nombre-servicio> ENSAMBRIA staging via IAM Roles Anywhere" \
  --tags Key=ManagedBy,Value=ENSAMBRIA Key=Environment,Value=staging

# Adjuntar política inline con permisos mínimos necesarios
aws --profile aws-stack-2 iam put-role-policy \
  --role-name "ensambria-staging-<nombre-servicio>-vm" \
  --policy-name "ensambria-staging-<nombre-servicio>" \
  --policy-document file:///tmp/service-policy.json
```

**2c. Crear el profile de Roles Anywhere:**

```bash
aws --profile aws-stack-2 rolesanywhere create-profile \
  --name "ensambria-staging-<nombre-servicio>-vm" \
  --role-arns "arn:aws:iam::965010002417:role/ensambria-staging-<nombre-servicio>-vm" \
  --duration-seconds 3600 \
  --enabled \
  --tags key=ManagedBy,value=ENSAMBRIA key=Environment,value=staging
```

Notas:
- `--tags` usa `key=` / `value=` en minúsculas (no `Key=` / `Value=`).
- `--duration-seconds` máximo 3600 (1 hora).
- No usar `--session-duration`; el parámetro correcto es `--duration-seconds`.

### Paso 3 — Generar clave privada y certificado en la VM del servicio

La clave privada **nunca sale de la VM**. Ejecutar en la VM destino como root:

```bash
# Ajustar estas variables
SERVICE_NAME="<nombre-servicio>"           # p.ej. backend-core, postgres
VM_TAILSCALE_FQDN="<host>.tail4eafc5.ts.net"
CERT_DIR="/etc/ensambria/credentials/${SERVICE_NAME}"

mkdir -p "$CERT_DIR"
chmod 0700 "$CERT_DIR"

# Generar clave privada EC P-256
openssl ecparam -name prime256v1 -genkey -noout -out "$CERT_DIR/service.key"
chmod 0600 "$CERT_DIR/service.key"

# Generar CSR
openssl req -new \
  -key "$CERT_DIR/service.key" \
  -subj "/O=ENSAMBRIA Staging/CN=${SERVICE_NAME}.${VM_TAILSCALE_FQDN}" \
  -out "$CERT_DIR/service.csr"
```

### Paso 4 — Firmar el certificado con step-ca

Ejecutar en la **VM donde corre step-ca** (100.108.65.52):

```bash
# Copiar el CSR desde la VM del servicio a la VM de step-ca
# (o copiarlo manualmente si es la misma VM)
scp <vm-servicio>:/etc/ensambria/credentials/<servicio>/service.csr \
    /run/step-ca/requests/

chown 1000:1000 /run/step-ca/requests/service.csr
chmod 0775 /run/step-ca/requests/

docker compose \
  --env-file /etc/ensambria/step-ca/step-ca.env \
  -f /etc/ensambria/step-ca/compose.yml \
  --profile cli run --rm --no-deps \
  step-ca-cli \
  ca sign \
  --ca-url https://secretos.tail4eafc5.ts.net:9000 \
  --root /home/step/certs/root_ca.crt \
  --provisioner ensambria-step-ca-admin \
  --provisioner-password-file /run/secrets/provisioner-password \
  --not-after 720h \
  /requests/service.csr /requests/service.crt

# Copiar el certificado firmado de vuelta a la VM del servicio
scp /run/step-ca/requests/service.crt \
    <vm-servicio>:/etc/ensambria/credentials/<servicio>/service.crt

# Limpiar archivos temporales
rm /run/step-ca/requests/service.csr /run/step-ca/requests/service.crt
```

Notas:
- El directorio `/run/step-ca/requests` debe tener owner `root:1000` y permisos `0775`
  para que el contenedor (usuario 1000) pueda escribir el certificado.
- Vigencia recomendada: `720h` (30 días). Nunca más de `8760h` (1 año).
- El certificado lo firma el **intermediate CA**, no el root CA directamente.

### Paso 5 — Configurar el perfil AWS en la VM del servicio

```bash
mkdir -p /root/.aws  # o el home del usuario del servicio

cat >> /root/.aws/config <<EOF

[profile ensambria-staging]
region = us-east-1
credential_process = /usr/local/bin/aws_signing_helper credential-process \
  --certificate /etc/ensambria/credentials/<servicio>/service.crt \
  --private-key /etc/ensambria/credentials/<servicio>/service.key \
  --trust-anchor-arn arn:aws:rolesanywhere:us-east-1:965010002417:trust-anchor/d541efc6-944f-4daa-94fe-2f47f549e931 \
  --profile-arn arn:aws:rolesanywhere:us-east-1:965010002417:profile/<PROFILE-ID> \
  --role-arn arn:aws:iam::965010002417:role/ensambria-staging-<nombre-servicio>-vm \
  --region us-east-1
EOF

chmod 0600 /root/.aws/config
```

Usar el `--profile-arn` del profile creado en el paso 2c o el existente del paso 1.

### Paso 6 — Verificar que las credenciales funcionan

```bash
# Identidad
AWS_PROFILE=ensambria-staging aws sts get-caller-identity

# Leer un parámetro del servicio (debe funcionar)
AWS_PROFILE=ensambria-staging aws ssm get-parameter \
  --name /ensambria/staging/pki/step-ca/url \
  --query 'Parameter.Value' --output text

# Leer fuera del scope (debe fallar con AccessDeniedException)
AWS_PROFILE=ensambria-staging aws ssm get-parameter \
  --name /ensambria/production/pki/step-ca/url 2>&1
```

La prueba de acceso denegado fuera del scope **es obligatoria** — confirma que el
mínimo privilegio funciona correctamente.

### Paso 7 — Instalar renovación automática del certificado

Copiar el script y los archivos systemd desde el repositorio:

```bash
# Desde la máquina local con el repositorio
scp infra/step-ca/renew-vm-cert.sh \
    root@<vm-ip>:/usr/local/sbin/ensambria-renew-vm-cert
scp infra/step-ca/systemd/ensambria-renew-vm-cert.service \
    infra/step-ca/systemd/ensambria-renew-vm-cert.timer \
    root@<vm-ip>:/etc/systemd/system/

ssh root@<vm-ip> "
  chmod 0755 /usr/local/sbin/ensambria-renew-vm-cert

  # Ajustar VM_CERT_DIR en step-ca.env si el servicio usa un directorio distinto
  # al default /etc/ensambria/credentials/step-ca-vm
  # Agregar al archivo /etc/ensambria/step-ca/step-ca.env:
  # VM_CERT_DIR=/etc/ensambria/credentials/<servicio>

  systemctl daemon-reload
  systemctl enable ensambria-renew-vm-cert.timer
  systemctl start ensambria-renew-vm-cert.timer

  # Verificar
  systemctl list-timers ensambria-renew-vm-cert.timer --no-pager
  systemctl start ensambria-renew-vm-cert.service
  journalctl -u ensambria-renew-vm-cert.service -n 10 --no-pager
"
```

El timer verifica diariamente a las 03:00 ± 1h. Renueva solo cuando quedan menos de
15 días para el vencimiento.

## Diagnóstico de errores comunes

### `Untrusted signing certificate`

El Trust Anchor no puede construir la cadena hasta el certificado presentado.
Causas y soluciones:

1. **El Trust Anchor solo tiene el root** — debe contener root + intermediate en el mismo bundle PEM. Verificar:
   ```bash
   aws --profile aws-stack-2 rolesanywhere get-trust-anchor \
     --trust-anchor-id d541efc6-944f-4daa-94fe-2f47f549e931 \
     --query "trustAnchor.source.sourceData.x509CertificateData" --output text \
     | openssl crl2pkcs7 -nocrl -certfile /dev/stdin \
     | openssl pkcs7 -print_certs -noout 2>/dev/null | grep "subject="
   ```
   Debe aparecer tanto el Root CA como el Intermediate CA.

2. **El certificado fue emitido por una CA distinta** — verificar que el issuer del certificado coincide con el intermediate del bundle del Trust Anchor.

3. **El certificado expiró** — renovar siguiendo los pasos 3 y 4.

### `AccessDeniedException` en un workload

1. Verificar que el rol tiene la política inline correcta:
   ```bash
   aws --profile aws-stack-2 iam list-role-policies \
     --role-name ensambria-staging-<servicio>-vm
   aws --profile aws-stack-2 iam get-role-policy \
     --role-name ensambria-staging-<servicio>-vm \
     --policy-name ensambria-staging-<servicio>
   ```

2. Verificar que el ARN del recurso en la política coincide exactamente con el recurso
   que se intenta acceder (ambiente, nombre, región).

3. Verificar que el profile de Roles Anywhere tiene el rol correcto:
   ```bash
   aws --profile aws-stack-2 rolesanywhere get-profile \
     --profile-id <profile-id> \
     --query "profile.roleArns"
   ```

### `open /requests/service.crt: permission denied` al firmar

El directorio `/run/step-ca/requests` necesita permisos de escritura para el usuario 1000:

```bash
chown root:1000 /run/step-ca/requests/
chmod 0775 /run/step-ca/requests/
chown 1000:1000 /run/step-ca/requests/service.csr
```

### El perfil `default` apunta a la cuenta equivocada

Siempre usar `--profile aws-stack-2` o `AWS_PROFILE=ensambria-staging` en la VM.
Nunca omitir el perfil en comandos AWS dentro de ENSAMBRIA.

## Reglas obligatorias

- **Una clave privada por VM.** Nunca copiar ni compartir claves privadas entre VMs.
- **Mínimo privilegio por rol.** Cada rol solo accede a los recursos de su servicio y ambiente.
- **Sin access keys permanentes.** Ningún workload de ENSAMBRIA usa `AWS_ACCESS_KEY_ID` hardcodeado ni `~/.aws/credentials` con claves estáticas.
- **Siempre perfil `aws-stack-2`.** Todos los recursos de ENSAMBRIA viven en la cuenta `965010002417`. Verificar con `aws sts get-caller-identity` antes de crear cualquier recurso.
- **Verificar acceso denegado.** Toda configuración nueva debe incluir una prueba que confirme que el rol no puede acceder a recursos fuera de su scope.
- **Certificados en `/etc/ensambria/credentials/<servicio>/`.** Permisos `0700` en el directorio, `0600` en la clave privada, `0644` en el certificado.

## Referencias normativas

- [ADR-0013 — AWS para configuración, secretos e identidad mTLS](../../../docs/adr/ADR-0013-aws-configuration-secrets-mtls.md)
- [ARCHITECTURE_RULES.md](../../../ARCHITECTURE_RULES.md) — sección de secretos y Vault/AWS
- [infra/step-ca/](../../../infra/step-ca/) — scripts de instalación, renovación y compose de step-ca
- [IAM Roles Anywhere — documentación oficial](https://docs.aws.amazon.com/rolesanywhere/latest/userguide/introduction.html)
