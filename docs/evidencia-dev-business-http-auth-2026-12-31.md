# Evidencia DEV — E2E de autenticación BUSINESS HTTP

**Fecha:** 2026-12-31 (America/Bogota).
**Entorno:** DEV, host `vm-ovh` (prompt `b3-16-2026-12-23-14-15`).
**Servicio BUSINESS:** `http://127.0.0.1:22100`.
**Dominio público de enlaces:** `https://auth-dev.vegtrixgroup.com`.
**Buzón controlado:** alias `programadorkevinsvega+ensambria-business-http-20261231-05@gmail.com`.
**Resultado:** `BUSINESS_HTTP_AUTH_E2E=passed`.

## Alcance y topología comprobada

La ejecución utilizó el BUSINESS desplegado en DEV, su contrato gRPC real hacia CORE, PostgreSQL DEV y el Outbox/worker con el proveedor real configurado (Resend). No se levantaron servidores simulados ni se modificó infraestructura.

La topología pública ejercitada para páginas y recurso estático fue:

`Gmail / cliente HTTPS → Cloudflare → cloudflared → Nginx 127.0.0.1:8088 → BUSINESS 127.0.0.1:22100`.

La API de autenticación `/v1/auth/*` se llamó directamente al listener loopback BUSINESS `127.0.0.1:22100`. **No se afirma que la API esté publicada en Internet**: el vhost público de autenticación conserva una allowlist limitada a `/verify-email`, `/reset-password` y `/auth-links.js`; las rutas API permanecen internas.

La identidad de esta prueba fue distinta de la usada en la E2E CORE/RF-101 anterior. No se eliminó ninguna identidad ni se vació la base DEV.

## Secuencia ejecutada y resultados

| Operación | Transporte | Resultado observado |
| --- | --- | --- |
| BUSINESS liveness `GET /health` | Loopback | HTTP 200 |
| BUSINESS readiness `GET /health/ready` | Loopback + PostgreSQL | HTTP 200 |
| `GET /auth-links.js` | Dominio público | HTTP 200 |
| Registro `POST /v1/auth/register` | BUSINESS loopback | HTTP 202 |
| `GET /verify-email?token=…` | Dominio público | HTTP 200 |
| Headers de seguridad de la página de verificación | Dominio público | Aprobados |
| `POST /verify-email` URL-encoded | Dominio público | HTTP 200; página «Correo confirmado» |
| Login inicial `POST /v1/auth/login` | BUSINESS loopback | HTTP 200 |
| Logout de sesión inicial | BUSINESS loopback | HTTP 200 |
| Solicitud `POST /v1/auth/recovery` | BUSINESS loopback | HTTP 202 |
| `GET /reset-password?token=…` | Dominio público | HTTP 200 |
| Headers de seguridad de la página de recuperación | Dominio público | Aprobados |
| `POST /reset-password` URL-encoded | Dominio público | HTTP 200; página «Contraseña actualizada» |
| Login con contraseña recuperada | BUSINESS loopback | HTTP 200 |
| Rotación `POST /v1/auth/refresh` | BUSINESS loopback | HTTP 200; tokens nuevos |
| Uso del access token anterior tras rotación | BUSINESS loopback | HTTP 401 |
| Reutilización del refresh anterior | BUSINESS loopback | HTTP 401 |
| Uso del access token rotado tras detección de reuse | BUSINESS loopback | HTTP 401 |
| Nuevo login tras revocar la familia anterior | BUSINESS loopback | HTTP 200 |
| Logout final | BUSINESS loopback | HTTP 200 |
| Uso del access token tras logout | BUSINESS loopback | HTTP 401 |

El mismo token se utilizó primero para el GET de la página y después para su POST correspondiente; ambas operaciones finalizaron correctamente. Esto verifica que el GET de verificación y el GET de recuperación no consumieron el token antes del POST explícito.

Las páginas públicas comprobaron los siguientes encabezados: `Cache-Control: no-store`, `Referrer-Policy: no-referrer`, `X-Frame-Options: DENY` y una CSP que incluye `frame-ancestors 'none'`.

La contraseña nueva fue generada por el harness y contenía caracteres especiales y Unicode. El harness no imprimió contraseñas, access tokens, refresh tokens ni tokens de un solo uso. Los dos tokens de correo se introdujeron de forma interactiva y oculta en la terminal. El operador confirmó recepción de los mensajes en el buzón controlado; los tokens no se copian en este documento.

## Diagnóstico del HTTP 403 inicial

Una primera ejecución del harness terminó antes del registro porque `urllib` usó su User-Agent predeterminado y recibió HTTP 403 al solicitar `/auth-links.js`. Las comprobaciones posteriores dieron:

- Nginx local con `curl`: HTTP 200.
- Cloudflare público con `curl` sin User-Agent explícito: HTTP 200.
- Cloudflare público con User-Agent de Chrome: HTTP 200.
- Python `urllib` por defecto: HTTP 403.
- Python `urllib` con el User-Agent de Chrome utilizado en la prueba: HTTP 200.

El harness se corrigió para enviar ese User-Agent únicamente en solicitudes al dominio público. La ejecución final completa pasó. No se cambiaron reglas de Cloudflare, Nginx, firewall ni servicios para resolver el 403; la evidencia solo establece la diferencia observada entre clientes/User-Agent, no atribuye una causa interna específica a Cloudflare.

## Verificación de B-08 — completada en DEV

El 2026-12-31 se completaron en `vm-ovh` las tres comprobaciones que estaban pendientes. Los resultados siguientes fueron observados por el operador en la configuración DEV activa y en el navegador Brave.

### Rechazo de rutas y métodos no autorizados

`nginx -t` terminó correctamente. La inspección de `nginx -T` confirmó el vhost `auth-dev.vegtrixgroup.com` escuchando en `127.0.0.1:8088`, la confianza de `CF-Connecting-IP` desde los proxies loopback, las zonas de límites y `limit_req_status 429`.

| Solicitud | Origen local | Dominio público |
| --- | ---: | ---: |
| `GET /.env` | 404 | 404 |
| `GET /.git/config` | 404 | 404 |
| `GET /v1/auth/login` | 404 | 404 |
| `GET /v1/auth/recovery` | 404 | 404 |
| `GET /admin` | 404 | 404 |
| `GET /auth-links.js/extra` | 404 | 404 |
| `PUT /verify-email` | 403 | 403 |
| `POST /auth-links.js` | 403 | 403 |

Las respuestas públicas y locales coinciden con la allowlist: el API `/v1/auth/*` no se publicó y las páginas/recurso mantienen únicamente sus métodos permitidos.

### Rate limiting HTTP 429

Se enviaron cuatro POST consecutivos a `https://auth-dev.vegtrixgroup.com/verify-email`, con cuerpo URL-encoded `token=x`. Ese valor no satisface el formato de token de 64 caracteres hexadecimales, por lo que la aplicación lo rechaza antes de invocar la operación de verificación.

| Intento | Respuesta |
| ---: | ---: |
| 1 | HTTP 400 |
| 2 | HTTP 400 |
| 3 | HTTP 400 |
| 4 | HTTP 429 |

Después de la ráfaga, `GET /auth-links.js` respondió HTTP 200. El límite se aplicó sin impedir la descarga del recurso GET permitido.

### Limpieza del token en navegador e historial

Se utilizó únicamente un token ficticio de 64 ceros; no se utilizaron tokens reales ni se envió ningún formulario.

| Página probada | Página y `auth-links.js` | URL después de cargar | Historial Atrás/Adelante |
| --- | --- | --- | --- |
| `/verify-email?token=<64 ceros>` | Página HTTP 200; script HTTP 200 | `/verify-email`, sin query | El token no reapareció |
| `/reset-password?token=<64 ceros>` | Script HTTP 200; página cargó y limpió la URL | `/reset-password`, sin query | El token no reapareció |

El operador confirmó que, después de navegar con Atrás y Adelante en ambas páginas, el parámetro `token` no volvió a aparecer. La respuesta de `auth-links.js` contenía el código que invoca `history.replaceState(null, '', url.pathname)`.

La CSP se mantuvo estricta (`script-src 'self'`); no se añadió `unsafe-inline`. Brave mostró avisos por un intento de script inline bloqueado y por el beacon externo de Cloudflare Insights, también bloqueado por CSP. La evidencia no identifica el origen del intento inline. Estos avisos no impidieron que el recurso first-party `/auth-links.js` se descargara con HTTP 200 ni que la URL quedara limpia.

**Resultado B-08:** las tres pruebas pendientes se completaron y pasaron en DEV el 2026-12-31. Esto resuelve B-08 en el alcance de rutas/métodos, rate limiting y limpieza URL/historial; no equivale a verificar todos los componentes del criterio `F1.2-AUTH-C9` ni a aceptar Fase 1.2.

## Limitaciones y no-claims

Estas ejecuciones no verifican MFA, toda la matriz de tenancy/RLS/RBAC, autorización de negocio por tenant/sucursal, ni la aceptación integral de Fase 1.2. Tampoco prueban SMTP STARTTLS, reintentos transitorios del proveedor ni la auditoría integral de no exposición de secretos/logs.

La API `/v1/auth/*` fue probada por loopback y no a través de Cloudflare; esto coincide con el diseño de exposición del vhost. No se probó que esas rutas deban ser públicas.

B-08 queda resuelto en el alcance de las tres pruebas descritas arriba. No se afirma verificación total de `F1.2-AUTH-C9`, cierre de Fase 1.2 ni aceptación de Fase 1. La matriz integral C4 y los bloqueos de correo indicados continúan vigentes.

## Salida final observada

```text
BUSINESS_HTTP_AUTH_E2E=passed
registration=passed
public_email_verification=passed
initial_login=passed
public_password_recovery_form=passed
login_after_recovery=passed
refresh_rotation=passed
refresh_reuse_detection=passed
logout_revocation=passed
public_security_headers=passed
```

La ejecución se realizó mediante un harness Python interactivo proporcionado para esta sesión en la terminal DEV. No se registraron ni versionaron tokens o contraseñas. El código fuente del harness no quedó archivado como script del repositorio; este documento conserva el alcance, la secuencia y los resultados observados.
