# E2E manual de identidad, autenticación y RF-101 en DEV

Esta prueba se ejecuta exclusivamente contra el despliegue de desarrollo `vm-ovh`. No utiliza staging ni los secretos de AWS.

## Alcance

El recorrido cubre:

1. Registro CORE por gRPC y envío del correo de verificación por el proveedor real seleccionado.
2. Verificación de email mediante el token recibido en el buzón controlado.
3. Login, autenticación bearer, refresh de sesión, solicitud de recuperación, restablecimiento de contraseña y nuevo login.
4. Logout y comprobación de revocación del access token.
5. Con el UUID de esa identidad verificada, creación de tenant y evento Outbox mediante RF-101. Se comprueban tenant activo, una sola membresía activa del creador, rol de sistema `tenant_owner`, asignación con scope `tenant`, permiso `tenant.manage` permitido al creador y denegado a un outsider.

El mismo recorrido se ejecuta con `EMAIL_PROVIDER=smtp` o `EMAIL_PROVIDER=resend`. SMTP utiliza un relay externo con STARTTLS; Resend utiliza la Email API por HTTPS. Ambos pasan por el mismo Outbox CORE.

## Precondiciones

- El cambio de correo CORE está integrado y el workflow `ENSAMBRIA development deploy` terminó correctamente en `vm-ovh`.
- `ensambria-core-dev.service` y `ensambria-core-email-worker-dev.service` están activos.
- `/etc/apps/ensambria/dev/core-email-worker.env` contiene exactamente un selector válido: `EMAIL_PROVIDER=smtp` o `EMAIL_PROVIDER=resend`.
- Para SMTP, `core-email-smtp.env` contiene los datos de un relay externo y el remitente está autorizado por el proveedor. No se acepta un host loopback ni la excepción STARTTLS deshabilitada.
- Para Resend, `core-email-resend.json` contiene una sending API key real y un remitente verificado.
- El buzón utilizado está bajo control del operador y puede recibir correos del remitente seleccionado.
- Para una E2E de registro, usa una dirección que todavía no exista en este entorno DEV. Un alias nuevo de Gmail con `+tag` permite reutilizar el buzón sin reutilizar la identidad.
- El registro de una dirección ya existente mantiene una respuesta genérica para evitar enumeración y no crea otra identidad ni otra fila Outbox. Una identidad ya verificada no recibe un segundo enlace de verificación; para probar recuperación usa el flujo de recuperación.
- No se cambia de proveedor mientras existan mensajes Outbox pendientes asignados al proveedor anterior.
- La verificación read-only `ENSAMBRIA development verify` pasa para el despliegue actual.

Los archivos de credenciales están en `/etc/apps/ensambria/dev/`, son propiedad de root y usan permisos `0600`. DEV no lee las credenciales de correo desde AWS Secrets Manager.

## Ejecución interactiva

Desde un checkout actualizado del repositorio, ejecuta:

```bash
ssh -tt ubuntu@vm-ovh \
  'sudo -n env ENSAMBRIA_ENV=development ENSAMBRIA_DEV_E2E_CONFIRM=RUN-DEV-IDENTITY-AUTH-E2E bash -s' \
  < scripts/dev/run-identity-auth-and-tenant-owner-e2e.sh
```

El doble gate impide ejecuciones accidentales. El runner solicita una dirección de correo real y controlada. Después del registro, abre el mensaje de verificación y pega únicamente el valor de 64 caracteres hexadecimales que aparece en el parámetro `verify-email?token=`. El token se introduce sin eco en la terminal. Después de solicitar recuperación, repite el proceso con el token de `reset-password?token=`.

No pegues el enlace completo ni compartas los tokens en el chat o en logs. Los tokens no se imprimen. Las contraseñas usadas por el runner se generan con aleatoriedad criptográfica, permanecen en memoria y tampoco se imprimen.

CORE conserva la respuesta genérica ante registros duplicados y reenvíos para no revelar si una dirección existe o está verificada. Los logs operativos distinguen los casos de correo suprimido (`identity_already_exists`, `no_pending_identity`, `token_not_issued`) de los casos encolados, sin registrar destinatarios, tokens ni contenido.

El binario de identidad se ejecuta como `ensambria-core-dev` en una unidad transitoria de systemd con PTY. Al completarse, imprime `identity_id`; el wrapper solicita al operador que introduzca ese UUID para ejecutar el tramo RF-101 con la misma identidad.

## Apertura de enlaces desde navegador

El runner de esta E2E consume directamente los tokens y verifica el flujo de backend; esa prueba CORE gRPC no demuestra por sí sola que el enlace del correo abra una página web. La prueba separada de BUSINESS HTTP ejecutada el 2026-12-31 sí verificó GET/POST públicos de verificación y recuperación, headers, registro/login, refresh y logout en DEV; su alcance y límites están en [evidencia E2E BUSINESS HTTP](evidencia-dev-business-http-auth-2026-12-31.md). Para completar B-08 todavía faltan el rechazo de rutas no autorizadas, HTTP 429 por rate limiting y comprobar en un navegador real la retirada efectiva del token de URL/historial. La topología del click-through usa el hostname `https://auth-dev.vegtrixgroup.com` descrito en [infra/dev/README.md](../infra/dev/README.md#dominio-https-para-enlaces-de-autenticacion-dev).

- Cloudflare termina TLS público y el túnel saliente `cloudflared` llega a Nginx por `http://127.0.0.1:8088`.
- Nginx solo escucha en loopback y reenvía las rutas exactas a BUSINESS en `127.0.0.1:22100`; no se publican puertos del backend ni se requiere Certbot o un certificado local.
- `GET /verify-email?token=...` muestra una confirmación explícita y no consume el token hasta que el usuario pulsa el botón.
- `GET /reset-password?token=...` presenta el formulario de nueva contraseña; el POST completa la recuperación mediante el contrato CORE.
- Las páginas cargan solo el script first-party `/auth-links.js` para retirar el token de la barra de direcciones e historial; no cargan recursos de terceros, prohíben framing, no se cachean y usan `Referrer-Policy: no-referrer`.
- Nginx desactiva access logs para no persistir query strings, bloquea archivos ocultos y aplica rate limits por IP de visitante restaurada desde `CF-Connecting-IP`. Cloudflare debe omitir caché para todo el hostname.

La comprobación se ejecuta con `scripts/dev/verify-auth-dev-domain.sh`. Comprueba las tres rutas en el origen local y en el hostname público, además de headers y bloqueos 404. Después debe hacerse una prueba manual externa usando un correo nuevo y controlado. No uses los tokens históricos de la E2E anterior.

## Evidencia esperada

- `DEV_IDENTITY_AUTH_E2E=passed`
- `registration_and_email_verification=passed`
- `login_bearer_authentication_and_refresh=passed`
- `password_recovery_and_relogin=passed`
- `logout_revocation=passed`
- `RF101_OWNER_BOOTSTRAP=passed`
- `DEV_IDENTITY_AND_RF101_E2E=passed`
- `creator_identity_id`, `tenant_id`, `outbox_event_id`, `product_id` y proveedor seleccionado.

Conserva la salida íntegra junto al SHA de `main` desplegado y las referencias de los workflows `ENSAMBRIA development deploy` y `ENSAMBRIA development verify`. No registres contraseñas, tokens de verificación/recuperación, access tokens ni refresh tokens.

La identidad de prueba, el tenant y la fila Outbox quedan retenidos en DEV para poder inspeccionar la evidencia; no se borran automáticamente. Revisa esos registros antes de repetir el recorrido.

Esta E2E acredita el recorrido real de email en DEV y el bootstrap RF-101. No sustituye la matriz integral C4 de identidad, autenticación, sesiones, recuperación, MFA, tenancy y RLS/RBAC, ni constituye por sí sola la aceptación formal de Fase 1.2.
