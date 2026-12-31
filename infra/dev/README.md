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

La publicación web conserva todos los backends en loopback:

- CORE health/gRPC: `127.0.0.1:22080` y `127.0.0.1:22081`; nunca se publican.
- BUSINESS HTTP: `127.0.0.1:22100`; solo recibe el proxy interno del Nginx para las rutas de páginas de correo.
- Dominio público: `auth-dev.vegtrixgroup.com`, TCP 80/443. Nginx permite solo las acciones `GET/POST /verify-email` y `GET/POST /reset-password`, más el recurso first-party `GET /auth-links.js`; cualquier otra ruta devuelve 404.
- Nginx tiene `access_log off` en este vhost porque el query string contiene tokens de un solo uso. Las páginas emiten `Cache-Control: no-store`, `Referrer-Policy: no-referrer` y una CSP que solo admite el script first-party que elimina el token de la barra de direcciones e historial; no cargan recursos de terceros.

### Provisionamiento (antes de desplegar el cambio que activa el dominio)

1. En el panel DNS de `vegtrixgroup.com`, crea un registro **A**:
   - Nombre: `auth-dev`
   - Dirección: IPv4 pública de `vm-ovh`
   - TTL: 300 segundos (o el mínimo permitido)
   - Proxy/CDN: desactivado / DNS-only de forma permanente para este flujo HTTP-01 directo a `vm-ovh`, incluida la renovación automática.
   - No crees un registro AAAA mientras la entrada IPv6 pública no esté configurada y probada.

   Obtén la IPv4 pública ejecutando desde tu equipo:

   ```bash
   ssh ubuntu@vm-ovh 'curl -4fsS https://api.ipify.org; printf "\\n"'
   ```

2. Asegura en el firewall de OVH y en el firewall del host que TCP 80 y 443 entrantes llegan a `vm-ovh`. No abras los puertos 22080, 22081 ni 22100.

3. Desde la raíz del repositorio, copia el instalador y la plantilla al host:

   ```bash
   scp scripts/dev/configure-auth-dev-domain.sh infra/reverse-proxy/auth-dev.nginx.conf ubuntu@vm-ovh:/tmp/
   ```

4. Ejecuta el instalador en **vm-ovh** por SSH interactivo. Solicitará un correo de contacto ACME para Let's Encrypt:

   ```bash
   ssh -tt ubuntu@vm-ovh 'sudo -n bash /tmp/configure-auth-dev-domain.sh /tmp/auth-dev.nginx.conf'
   ```

   El script reutiliza el Nginx y Certbot que ya estén instalados y activos; si faltan, se detiene sin instalar paquetes ni ocupar los puertos. Verifica que el A record resuelva a la IPv4 pública del host, emite el certificado con HTTP-01, instala el vhost limitado a las dos rutas de acción y el recurso first-party de limpieza, valida `nginx -t` y habilita `certbot.timer` para renovación. Si la validación falla, restaura el vhost HTTP de ACME.

5. Una vez fusionado y desplegado el cambio de BUSINESS/CORE, copia y ejecuta la verificación de rutas:

   ```bash
   scp scripts/dev/verify-auth-dev-domain.sh ubuntu@vm-ovh:/tmp/
   ssh ubuntu@vm-ovh 'sudo -n bash /tmp/verify-auth-dev-domain.sh'
   ```

La verificación usa un token ficticio de 64 caracteres (no consume identidades ni tokens reales), comprueba HTTPS, headers de seguridad y 404 para rutas no permitidas. Después confirma también desde un navegador externo que los correos nuevos abren el dominio correcto. B-08 permanece abierto hasta completar esa prueba real desde fuera de la VM.

**Orden obligatorio:** primero DNS, firewall y certificado; luego fusionar/desplegar el cambio de aplicación que reemplaza `CORE_PUBLIC_BASE_URL`; finalmente verificar las páginas. Así no se envían correos con un dominio todavía no publicado.
 
## E2E manual de identidad y RF-101

El recorrido manual registra una identidad real, entrega los mensajes de verificación y recuperación mediante el proveedor seleccionado y pide al operador introducir los tokens recibidos en un buzón controlado. Funciona con SMTP o Resend; no requiere una API de bandeja local. La guía está en [E2E manual de identidad, autenticación y RF-101](../../docs/manual-dev-core-identity-auth-e2e.md).

La prueba deja una identidad de prueba, un tenant y una fila Outbox de evidencia en la base DEV. No es una prueba contra staging ni sustituye la matriz integral ni la aceptación formal de Fase 1.2.

## Entrega continua de desarrollo

El workflow [ENSAMBRIA development deploy](../../.github/workflows/development-deploy.yml) mantiene `vm-ovh` como destino de desarrollo. Actualiza PostgreSQL, Redis y NATS cuando cambia `infra/dev/`, y compila/despliega CORE, BUSINESS y PLATFORM cuando cambian sus fuentes, contratos, migraciones o configuración. La verificación posterior consulta systemd, la salud gRPC/DB de CORE y la readiness PostgreSQL de BUSINESS y PLATFORM.

El workflow [ENSAMBRIA development verify](../../.github/workflows/development-verify.yml) es de solo lectura: no despliega ni migra. Los servicios DEV permanecen ligados a loopback.

El CD automático a staging está pausado por instrucción del propietario. Staging y producción conservan sus secretos operativos, PostgreSQL TLS/mTLS y las restricciones de ADR-0013. Ningún backend de esos entornos debe apuntar a los servicios de `infra/dev`.

El workflow usa Tailscale SSH como `ubuntu` con `tag:ci`. El entorno de GitHub `ensambria-dev` debe tener los secretos `TS_OAUTH_CLIENT_ID` y `TS_OAUTH_SECRET`, y la política de Tailscale debe autorizar al runner a conectarse a `vm-ovh`.
