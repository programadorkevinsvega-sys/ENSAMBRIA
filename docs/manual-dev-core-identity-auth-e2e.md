# E2E manual de identidad, autenticación y RF-101 en DEV

Esta prueba se ejecuta exclusivamente en el despliegue de desarrollo `vm-ovh`. No utiliza staging, AWS Roles Anywhere, SSM ni servicios PostgreSQL/NATS de staging.

## Alcance

El runner cubre dos tramos vinculados:

1. CORE recibe `Register` por gRPC y crea una identidad real. El worker independiente entrega el correo de verificación a Mailpit; el runner extrae el token del mensaje capturado y ejecuta `VerifyEmail`.
2. La identidad verificada realiza login, autenticación de bearer, refresh de sesión, recuperación de contraseña, login con la contraseña recuperada y logout con comprobación de revocación.
3. Con el UUID de esa identidad verificada, el runner RF-101 crea un tenant y el Outbox event mediante `create_tenant_with_outbox`. Luego verifica tenant activo, una sola membresía activa del creador, un único rol de sistema `tenant_owner`, asignación con scope `tenant`, `tenant.manage` permitido al creador y denegado a un outsider.

La prueba usa el contrato gRPC público de CORE, el Outbox de identidad, el servicio `ensambria-core-email-worker-dev.service`, Mailpit y PostgreSQL DEV con la identidad runtime `core_tenancy_runtime`. Mailpit está publicado solo en loopback y no reenvía correo a destinatarios externos.

Este runner exige `CORE_EMAIL_PROVIDER=smtp` porque extrae los tokens de verificación y recuperación desde Mailpit. Si el worker está configurado con `CORE_EMAIL_PROVIDER=resend`, el runner aborta antes de crear la identidad; la aceptación de Resend API debe probarse por separado con una bandeja externa controlada y no se considera evidencia de este recorrido con Mailpit.

## Precondiciones

- El cambio que añade Mailpit, el worker y los runners está integrado en `main` y el workflow `ENSAMBRIA development deploy` terminó correctamente en `vm-ovh`.
- `ensambria-core-dev.service` y `ensambria-core-email-worker-dev.service` están activos.
- Mailpit responde localmente en `http://127.0.0.1:8025` y SMTP acepta en `127.0.0.1:1025`.
- La migración `20261219000005_platform_initial_beauty_wellness_product.sql` está aplicada en PostgreSQL DEV. El runner usa el producto técnico activo `beauty-wellness`, UUID `01a28854-224f-73e6-9638-9c3ccd7a3ec8`, configuración publicada v1.
- La verificación read-only del workflow `ENSAMBRIA development verify` pasa para el mismo despliegue.

## Ejecución

Desde un checkout del repositorio con Tailscale conectado, ejecuta en el equipo operador:

```bash
ENSAMBRIA_ENV=development ENSAMBRIA_DEV_E2E_CONFIRM=RUN-DEV-IDENTITY-AUTH-E2E tailscale ssh ubuntu@vm-ovh "sudo -n env ENSAMBRIA_ENV=development ENSAMBRIA_DEV_E2E_CONFIRM=RUN-DEV-IDENTITY-AUTH-E2E bash -s" < scripts/dev/run-identity-auth-and-tenant-owner-e2e.sh
```

El doble gate evita ejecuciones accidentales: el script exige `ENSAMBRIA_ENV=development` y una confirmación explícita antes de escribir datos. Los binarios se ejecutan como `ensambria-core-dev` mediante unidades transitorias de systemd y cargan el EnvironmentFile del servicio CORE; las contraseñas y tokens no se imprimen.

## Evidencia

La salida satisfactoria debe incluir:

- `DEV_IDENTITY_AUTH_E2E=passed`
- `RF101_OWNER_BOOTSTRAP=passed`
- `DEV_IDENTITY_AND_RF101_E2E=passed`
- `creator_identity_id`, `tenant_id`, `outbox_event_id` y `product_id`

Conserva la salida íntegra junto al SHA de `main` desplegado y las referencias de los workflows `ENSAMBRIA development deploy` y `ENSAMBRIA development verify`. No registres passwords, tokens de verificación, tokens de recuperación, access tokens ni refresh tokens.

La identidad de prueba, el tenant y la fila Outbox quedan retenidos en DEV para poder inspeccionar la evidencia; no se borran automáticamente. No ejecutes el mismo script de nuevo sin revisar antes esos registros.

Esta E2E verifica el recorrido manual de registro/verificación y RF-101 en DEV. No sustituye la matriz integral C4 de identidad, autenticación, sesiones, recuperación, MFA, tenancy y RLS/RBAC, ni constituye por sí sola la aceptación formal de Fase 1.2.
