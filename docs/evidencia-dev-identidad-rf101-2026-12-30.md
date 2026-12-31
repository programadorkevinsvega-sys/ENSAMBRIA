# Evidencia DEV — identidad CORE y bootstrap RF-101

**Fecha de ejecución:** 2026-12-30 (America/Bogota)
**Entorno:** desarrollo, host `vm-ovh`
**Proveedor real de correo:** Resend Email API (`EMAIL_PROVIDER=resend`)
**Resultado global:** `DEV_IDENTITY_AND_RF101_E2E=passed`

## Identificación del código y despliegue

- **SHA de `main` usado por el wrapper/documentación de la ejecución:** `62263cf3461f4a6a02a105e7e752cc7db3fe108d`.
- **SHA del release de aplicación realmente activo durante la prueba:** `f2d6e1f5dfa0288afa4bcdfec21be75f14661e7f`.
- **Release observado por el workflow de verificación:** `/opt/apps/ensambria-dev/releases/f2d6e1f5dfa0288afa4bcdfec21be75f14661e7f-52702785037-2`.
- **Deploy del release:** [ENSAMBRIA development deploy — run 52702936162](https://github.com/programadorkevinsvega-sys/ENSAMBRIA/actions/runs/52702936162), concluido correctamente.
- **Verificación del host:** [ENSAMBRIA development verify — run 52878831902](https://github.com/programadorkevinsvega-sys/ENSAMBRIA/actions/runs/52878831902), concluido correctamente. Sus logs identifican el release activo anterior `f2d6e1f…` y confirman CORE gRPC health, BUSINESS/PLATFORM readiness y listeners locales.
- El workflow de deploy asociado al SHA `62263cf…` ([run 52878806926](https://github.com/programadorkevinsvega-sys/ENSAMBRIA/actions/runs/52878806926)) clasificó el cambio como sin necesidad de redeploy y omitió el job `deploy`. Por eso no se declara `62263cf…` como el release desplegado.

## Resultado de identidad y autenticación

Salida observada del runner:

- `DEV_IDENTITY_AUTH_E2E=passed`
- `registration_and_email_verification=passed`
- `login_bearer_authentication_and_refresh=passed`
- `password_recovery_and_relogin=passed`
- `logout_revocation=passed`
- `email_provider_delivery=operator-confirmed`
- `email_provider=resend`

Se recibió el correo de verificación y el de recuperación en un buzón externo controlado. Los tokens se introdujeron directamente en el runner interactivo y no se reproducen en este registro. No se registra la dirección personal del buzón.

## Resultado RF-101

El runner de tenant devolvió:

- `RF101_OWNER_BOOTSTRAP=passed`
- `DEV_IDENTITY_AND_RF101_E2E=passed`

Identificadores persistidos en DEV:

| Registro | Identificador |
| --- | --- |
| Creator identity | `01a2c9c3-53a0-7027-9ee9-fd2b95a3db40` |
| Tenant | `01a2c9c9-8d61-74eb-bedf-cceb6b40008f` |
| Outbox event | `01a2c9c9-8d61-74eb-bedf-ccee7bdf1440` |
| Product | `01a28854-224f-73e6-9638-9c3ccd7a3ec8` |

El binario E2E validó el tenant activo, la membresía inicial del creador, el rol de sistema `tenant_owner` en scope `tenant`, el permiso `tenant.manage` concedido al creador y denegado a un outsider.

## Alcance y limitaciones

Esta evidencia verifica el recorrido manual de backend CORE gRPC + Outbox/worker + proveedor Resend real + bootstrap RF-101 en DEV. **No verifica el click-through de los enlaces desde un navegador.**

La prueba detectó que los correos contenían enlaces basados en `CORE_PUBLIC_BASE_URL=http://127.0.0.1:22080`. El puerto `22080` de CORE es un listener gRPC de health, no un servidor HTTP público. La implementación del dominio agrega en BUSINESS páginas GET/POST `/verify-email` y `/reset-password` y el recurso first-party `/auth-links.js`, y `scripts/dev/deploy-development.sh` fija `CORE_PUBLIC_BASE_URL=https://auth-dev.vegtrixgroup.com`. Las páginas requieren una acción POST explícita, eliminan el token de la barra de direcciones e historial, usan `Cache-Control: no-store`, `Referrer-Policy: no-referrer` y CSP same-origin. La plantilla Nginx y los scripts de Certbot/provisionamiento están versionados; sin embargo, al registrar esta evidencia el DNS, certificado, proxy en `vm-ovh` y click-through desde navegador externo todavía requieren ejecución operativa. B-08 permanece activo hasta esa verificación.

### Estado posterior del origen web (2026-12-31)

La topología operativa seleccionada para DEV es Cloudflare Tunnel → `cloudflared` en `vm-ovh` → Nginx en `127.0.0.1:8088` → BUSINESS en `127.0.0.1:22100`. Se confirmó `cloudflared=active`, `nginx -t` satisfactorio y el bloqueo 404 de `/.env` en el origen local y en el hostname público. En la versión BUSINESS activa durante la comprobación, `/auth-links.js`, `/verify-email` y `/reset-password` devolvieron 404 incluso consultando directamente BUSINESS; por tanto, el click-through aún no está verificado y requiere desplegar la implementación de este PR. No se requiere Certbot, DNS A directo ni apertura pública de 80/443.

Esta ejecución no acredita SMTP, pruebas de fallo transitorio/reintentos del proveedor, auditoría completa del estado Outbox ni revisión específica de no exposición de secretos. Por eso F1.2-EMAIL-C8 y la aceptación integral de Fase 1.2 permanecen pendientes. La identidad, el tenant y la fila Outbox de DEV se conservan; no repetir el recorrido sin inspeccionar primero esos datos.

### Actualización posterior — BUSINESS HTTP (2026-12-31)

La E2E CORE/RF-101 documentada arriba conserva su alcance histórico. Posteriormente se ejecutó una prueba separada contra BUSINESS desplegado en DEV: `BUSINESS_HTTP_AUTH_E2E=passed`. El nuevo recorrido verificó registro HTTP, GET/POST públicos de verificación y recuperación a través de Cloudflare/Nginx, headers, login, refresh rotation, detección de reutilización y logout/revocación. La API `/v1/auth/*` se ejercitó por loopback BUSINESS; no se afirma que esté publicada en Internet. La evidencia completa y sus límites están en [evidencia E2E BUSINESS HTTP](evidencia-dev-business-http-auth-2026-12-31.md). B-08 continúa abierto únicamente para rechazo reproducible de rutas no autorizadas, HTTP 429 por rate limiting y comprobación en navegador del efecto de limpieza de URL/historial. Esto no modifica la aceptación histórica de RF-101 ni acepta Fase 1.2.
