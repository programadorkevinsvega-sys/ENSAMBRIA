# Entorno de desarrollo — ENSAMBRIA

Este stack ejecuta los backends de ENSAMBRIA en `vm-ovh` **sin depender de AWS, step-ca ni TLS/mTLS para PostgreSQL y gRPC internos**. Los bypass de desarrollo no se trasladan a staging ni producción.

## Servicios de infraestructura

| Servicio | Endpoint local | Puerto interno |
| --- | --- | --- |
| PostgreSQL | `postgresql://<rol>:<password-dev>@127.0.0.1:5433/ensambria_dev` | 5432 |
| Redis | `redis://127.0.0.1:6380/0` | 6379 |
| NATS | `nats://127.0.0.1:4223` (monitor `http://127.0.0.1:8223/healthz`) | 4222/8222 |

Los puertos host están ligados a loopback y son exclusivos de ENSAMBRIA para convivir con otros stacks del host.

## Configuración local de servicios

Los archivos de entorno se crean en `/etc/apps/ensambria/dev/`, con propietario `root:root` y permisos `0600`:

| Archivo | Uso |
| --- | --- |
| `core.env` | CORE |
| `business.env` | BUSINESS |
| `platform.env` | PLATFORM |
| `migrator.env` | Migradores CORE, BUSINESS y PLATFORM |
| `core-email-worker.env` | Selector de proveedor y configuración no secreta del worker |
| `core-email-smtp.env` | Credenciales del relay SMTP real; solo cuando se selecciona SMTP |
| `core-email-resend.json` | API key y remitente Resend; se carga como credencial systemd |

DEV no resuelve secretos PostgreSQL ni de correo desde AWS Secrets Manager. Las URLs PostgreSQL de desarrollo apuntan a PostgreSQL local; las credenciales de correo se guardan únicamente en los archivos locales protegidos.

## Proveedores de correo reales

El worker CORE admite exactamente dos opciones mediante `EMAIL_PROVIDER`:

- `smtp`: relay SMTP externo con STARTTLS.
- `resend`: Resend Email API por HTTPS.

No existe un proveedor local de captura, relay ficticio ni fallback entre transportes. El worker usa el mismo Outbox CORE para ambas opciones.

### Selección persistente

Archivo: `/etc/apps/ensambria/dev/core-email-worker.env`

```dotenv
ENSAMBRIA_ENV=development
EMAIL_PROVIDER=smtp
CORE_EMAIL_WORKER_DATABASE_URL=postgres://core_email_worker:<password-dev>@127.0.0.1:5433/ensambria_dev
RUST_LOG=info
```

Cambia el selector a `EMAIL_PROVIDER=resend` para usar Resend. El despliegue conserva el valor existente; solo utiliza el valor de entorno como opción inicial cuando crea el archivo por primera vez.

### SMTP genérico

Archivo: `/etc/apps/ensambria/dev/core-email-smtp.env`

```dotenv
CORE_SMTP_HOST=<smtp-hostname-del-proveedor>
CORE_SMTP_PORT=587
CORE_SMTP_USERNAME=<smtp-username>
CORE_SMTP_PASSWORD=<smtp-password>
CORE_SMTP_FROM_ADDRESS=<remitente-verificado>
```

El adaptador exige STARTTLS. No se admite SMTP en loopback ni la variable `CORE_SMTP_ALLOW_INSECURE`. No coloques estas credenciales en `core-email-worker.env`, en el repositorio ni en argumentos de procesos.

### Resend API

Archivo: `/etc/apps/ensambria/dev/core-email-resend.json`

```json
{
  "api_key": "<resend-sending-api-key>",
  "from": "<remitente-verificado>"
}
```

La unidad systemd lo carga con `LoadCredential`; la API key no se exporta como variable de entorno. El archivo debe pertenecer a root y tener permisos `0600`.

### Cambiar de proveedor o sus credenciales

Edita solo el archivo correspondiente:

```bash
sudoedit /etc/apps/ensambria/dev/core-email-worker.env
sudoedit /etc/apps/ensambria/dev/core-email-smtp.env
sudoedit /etc/apps/ensambria/dev/core-email-resend.json
sudo systemctl restart ensambria-core-email-worker-dev.service
```

El worker usa el proveedor seleccionado al arrancar. No cambies de proveedor mientras haya mensajes Outbox pendientes asignados al proveedor anterior; el control de proveedor del Outbox impide mezclar transportes.

El despliegue migra una sola vez los campos SMTP del antiguo archivo combinado hacia `core-email-smtp.env`, preserva el selector y elimina las credenciales del archivo del worker. La configuración SMTP heredada con host loopback y credenciales de prueba se rechaza: debe reemplazarse por un relay real antes de seleccionar SMTP.

## Modo local sin AWS/TLS para otros componentes

- PostgreSQL acepta URLs directas solo en el modo DEV; los pools y roles siguen separados por propietario.
- NATS usa `nats://` local sin TLS.
- Redis usa URL local sin TLS/ACL.
- CORE y PLATFORM solo aceptan gRPC plaintext con `ENSAMBRIA_ENV=development`, `ENSAMBRIA_DEV_INSECURE_GRPC=1` y listeners loopback.
- El correo es una excepción deliberada: SMTP externo siempre usa STARTTLS y Resend siempre usa HTTPS, incluso en DEV.

## Dominio HTTPS para enlaces de autenticación DEV

Los correos de desarrollo usan el origen público fijo `https://auth-dev.vegtrixgroup.com`. El deploy configura ese valor en `CORE_PUBLIC_BASE_URL`; no debe apuntar a `127.0.0.1` ni al listener gRPC health de CORE.

### Topología aprobada

Cloudflare termina TLS público y `cloudflared` mantiene un túnel saliente desde `vm-ovh`. El origen del túnel es Nginx local; Nginx reenvía únicamente las rutas de autenticación a BUSINESS.

- Hostname público: `auth-dev.vegtrixgroup.com`.
- Ruta publicada en Cloudflare Zero Trust: tipo **Aplicación publicada**, hostname `auth-dev.vegtrixgroup.com`, path vacío, servicio `HTTP`, URL `127.0.0.1:8088`.
- Nginx escucha únicamente en `127.0.0.1:8088`; no necesita certificado local ni listener público 80/443.
- BUSINESS HTTP escucha en `127.0.0.1:22100`; Nginx solo reenvía `GET/POST /verify-email`, `GET/POST /reset-password` y `GET /auth-links.js`. Las demás rutas devuelven 404.
- CORE health/gRPC en `127.0.0.1:22080` y `127.0.0.1:22081` nunca se publican.
- No se crea un A record hacia la IP de la VM, no se abre el firewall para 80/443 y no se usa Certbot/ACME. Cloudflare administra el DNS del túnel y el TLS público.
- Nginx desactiva access logs en el vhost porque los query strings contienen tokens de un solo uso. Las páginas y el asset emiten no-store; las páginas aplican no-referrer, CSP same-origin y anti-framing.

### Protección de origen y abuso

El archivo `infra/reverse-proxy/ensambria-auth-dev-limits.conf` restaura la IP del visitante desde `CF-Connecting-IP`, pero solo confía en el proxy local `127.0.0.1/::1` usado por `cloudflared`. Aplica límites separados para carga de páginas, envíos POST y el recurso JavaScript; el exceso devuelve HTTP 429. Nginx escucha en loopback, por lo que no se debe publicar el origen ni confiar en cabeceras de visitantes recibidas directamente desde Internet.

En el panel de Cloudflare:

- Mantén el caché desactivado para todo el hostname de autenticación (bypass cache).
- Mantén activas las reglas administradas WAF disponibles en el plan.
- Si el plan permite reglas de rate limiting, añade una protección de respaldo para POST a `/verify-email` y `/reset-password` por IP. No apliques desafíos interactivos a los GET de esos enlaces: los escáneres de seguridad de correo pueden abrirlos antes que el destinatario y la operación GET nunca debe consumir el token.
- No registres ni exportes query strings completos de estas rutas; contienen credenciales de un solo uso.

### Provisionamiento en vm-ovh

1. Confirma que `nginx`, `cloudflared` y BUSINESS estén activos. BUSINESS debe responder `{"status":"ok"}` en `http://127.0.0.1:22100/health/ready`.
2. Desde la raíz del repositorio, copia los dos archivos Nginx y el instalador:

   ```bash
   scp scripts/dev/configure-auth-dev-domain.sh \
     infra/reverse-proxy/auth-dev.nginx.conf \
     infra/reverse-proxy/ensambria-auth-dev-limits.conf \
     ubuntu@vm-ovh:/tmp/
   ```

3. Ejecuta en **vm-ovh**:

   ```bash
   ssh ubuntu@vm-ovh \
     'sudo bash /tmp/configure-auth-dev-domain.sh \
       /tmp/auth-dev.nginx.conf \
       /tmp/ensambria-auth-dev-limits.conf'
   ```

   El instalador no instala paquetes ni modifica Cloudflare. Comprueba Nginx, `cloudflared` y readiness de BUSINESS; respalda los archivos Nginx existentes, instala el vhost y los límites, valida `nginx -t` y recarga Nginx. Si falla, restaura los archivos anteriores.

4. En Cloudflare Zero Trust, abre el túnel que ya utiliza `vm-ovh`, selecciona **Agregar una ruta → Aplicación publicada** y configura hostname `auth-dev.vegtrixgroup.com`, path vacío, servicio `HTTP` y URL `127.0.0.1:8088`. No agregues una ruta local `ingress` a cloudflared ni alteres las otras aplicaciones del túnel.

5. Una vez fusionado y desplegado el cambio de BUSINESS, copia y ejecuta el verificador en **vm-ovh**:

   ```bash
   scp scripts/dev/verify-auth-dev-domain.sh ubuntu@vm-ovh:/tmp/
   ssh ubuntu@vm-ovh 'sudo bash /tmp/verify-auth-dev-domain.sh'
   ```

   El verificador usa un token ficticio de 64 caracteres, comprueba las tres rutas tanto en el origen local como a través de Cloudflare, inspecciona headers y verifica 404 para archivos sensibles y rutas no permitidas. Completa además una prueba manual desde un navegador externo con un correo nuevo y controlado. B-08 permanece abierto hasta obtener esa evidencia de click-through real.

**Orden obligatorio:** primero configura y valida el origen local de Nginx y la ruta de Cloudflare; después fusiona y despliega el código BUSINESS que sirve las páginas; finalmente ejecuta la verificación local/pública y la prueba manual de enlaces. No publiques 22080, 22081, 22100 ni 8088 en interfaces públicas.

## E2E manual de identidad y RF-101

El recorrido manual registra una identidad real, entrega los mensajes de verificación y recuperación mediante el proveedor seleccionado y pide al operador introducir los tokens recibidos en un buzón controlado. Funciona con SMTP o Resend; no requiere una API de bandeja local. La guía está en [E2E manual de identidad, autenticación y RF-101](../../docs/manual-dev-core-identity-auth-e2e.md).

La prueba deja una identidad de prueba, un tenant y una fila Outbox de evidencia en la base DEV. No es una prueba contra staging ni sustituye la matriz integral ni la aceptación formal de Fase 1.2.

## Entrega continua de desarrollo

El workflow [ENSAMBRIA development deploy](../../.github/workflows/development-deploy.yml) mantiene `vm-ovh` como destino de desarrollo. Actualiza PostgreSQL, Redis y NATS cuando cambia `infra/dev/`, y compila/despliega CORE, BUSINESS y PLATFORM cuando cambian sus fuentes, contratos, migraciones o configuración. La verificación posterior consulta systemd, la salud gRPC/DB de CORE y la readiness PostgreSQL de BUSINESS y PLATFORM.

El workflow [ENSAMBRIA development verify](../../.github/workflows/development-verify.yml) es de solo lectura: no despliega ni migra. Los servicios DEV permanecen ligados a loopback.

El CD automático a staging está pausado por instrucción del propietario. Staging y producción conservan sus secretos operativos, PostgreSQL TLS/mTLS y las restricciones de ADR-0013. Ningún backend de esos entornos debe apuntar a los servicios de `infra/dev`.

El workflow usa Tailscale SSH como `ubuntu` con `tag:ci`. El entorno de GitHub `ensambria-dev` debe tener los secretos `TS_OAUTH_CLIENT_ID` y `TS_OAUTH_SECRET`, y la política de Tailscale debe autorizar al runner a conectarse a `vm-ovh`.
