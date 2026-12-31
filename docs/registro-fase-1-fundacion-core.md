# Registro de implementación — Fundación CORE y PLATFORM

## Trazabilidad obligatoria para cada cambio

Antes de implementar o revisar, vincula el alcance a la cadena canónica:
`REQUERIMIENTO → PRD → ROADMAP → CRITERIOS → IMPLEMENTACIÓN → PRUEBAS → EVIDENCIA → ACEPTACIÓN`

Registra cada criterio en `CRITERIOS.md` con ID estable, estado
`PENDIENTE`, `IMPLEMENTADO` o `VERIFICADO`, y su método de prueba. Enlaza
la regla normativa y el requisito aplicable (sin inventar RF para controles
transversales), la fase/owner, los archivos/PR, las pruebas realmente
ejecutadas y su evidencia reproducible (SHA, run/job y resultado). La fusión
de un PR acredita integración, no verificación; un criterio verificado no
acepta una subfase; una subfase aceptada no acepta la fase completa. La
aceptación formal requiere todos los criterios obligatorios verificados y
aprobación explícita del propietario.

Consulta y aplica la [regla normativa de trazabilidad de requisito a aceptación](rules/ENSAMBRIA_Requirement_to_Acceptance_Traceability.md).

## Estado de las fases

- **Fase 1.2:** ABIERTA — NO ACEPTADA. RF-101 está implementado en `main` por [PR #90](https://github.com/programadorkevinsvega-sys/ENSAMBRIA/pull/90), merge commit `b868177ffd313eb9a9cc1705ed4804f70982a4b5`; su `postgres-integration` pasó en PostgreSQL real ([run 50961786053](https://github.com/programadorkevinsvega-sys/ENSAMBRIA/actions/runs/50961786053)). La E2E manual DEV del 2026-12-30 pasó con `EMAIL_PROVIDER=resend`: Register/VerifyEmail CORE gRPC, entrega de verificación y recuperación a buzón externo controlado, login, refresh, logout y bootstrap RF-101 con `tenant_owner`; `DEV_IDENTITY_AND_RF101_E2E=passed`. F1.2-RF101-C3 está VERIFICADO. Release activo `f2d6e1f5dfa0288afa4bcdfec21be75f14661e7f`, deploy [run 52702936162](https://github.com/programadorkevinsvega-sys/ENSAMBRIA/actions/runs/52702936162), verificación del host [run 52878831902](https://github.com/programadorkevinsvega-sys/ENSAMBRIA/actions/runs/52878831902). Evidencia/IDs: [`docs/evidencia-dev-identidad-rf101-2026-12-30.md`](evidencia-dev-identidad-rf101-2026-12-30.md). La ejecución consume los tokens en el runner; no acredita el click-through de los enlaces desde navegador. B-08 registra la brecha operativa restante: las páginas web y `CORE_PUBLIC_BASE_URL=https://auth-dev.vegtrixgroup.com` están en la rama `feat/dev-public-auth-domain-20261230`; la topología acordada es Cloudflare Tunnel → Nginx loopback `127.0.0.1:8088` → BUSINESS loopback `127.0.0.1:22100`. En DEV el servicio `cloudflared` está activo, Nginx pasa `nginx -t` y `/.env` devuelve 404 local y públicamente; las rutas de autenticación siguen en 404 porque falta desplegar la implementación BUSINESS. No se requiere DNS A directo, Certbot ni apertura pública 80/443. Falta verificar las rutas 200 a través del túnel y completar click-through externo. F1.2-C4 y la aceptación integral de 1.2 siguen pendientes; véase [`CRITERIOS.md`](../CRITERIOS.md).
- **Fase 1.3:** implementación integrada; E2E local contra staging pasó y la subfase fue aceptada formalmente por el propietario sobre el source commit probado `0950c17ddcd5c73af77ad87c4d1362d7a361c5ea`. PR #86 ya está fusionado en `6123a56cc89bc791a28d5295e4761df04fb4a11f`; el head `d6eed8baa5fd115ed7ffc0fe52b8e190457945e3` pasó los checks aplicables de CI en [run 50878091029](https://github.com/programadorkevinsvega-sys/ENSAMBRIA/actions/runs/50878091029). La fusión no cambia el SHA de la E2E usada para aceptar 1.3 ni cierra Fase 1. Ver sección "Fase 1.3 — aceptación formal" abajo.
- **Fase 1.4:** autorizada para implementación en paralelo con esos pendientes. La autorización no los cierra ni declara aceptadas 1.2/1.3.

## Fase 1.3 — aceptación formal

**Estado: SUBFASE ACEPTADA FORMALMENTE POR EL PROPIETARIO.**

### Alcance aceptado

Alta operativa CORE→PLATFORM: Outbox atómica en la transacción CORE, relay JetStream, Inbox idempotente en PLATFORM y proyección `onboarding_pending`. Incluye recuperación ante cortes del relay tras PubAck, cortes del consumer antes y después de Inbox, redelivery y unicidad de la proyección.

### Evidencia base de la aceptación

| Criterio | Valor registrado |
| --- | --- |
| Source commit probado | `0950c17ddcd5c73af77ad87c4d1362d7a361c5ea` |
| Fecha de ejecución E2E | 2026-12-21 (reporte `staging-e2e-20261221T172759Z.txt`) |
| Infraestructura de prueba | PostgreSQL de staging por túnel SSH; NATS JetStream de staging por TLS |
| Worktree en ejecución | Limpio |
| Tenant creado | `01a299a5-25e2-72b9-94f2-98187610b5f8` |
| Evento creado | `01a299a5-25e2-72b9-94f2-981b2f123666` |
| Estado final Outbox | `published` |
| Estado final Inbox | `applied`, una sola fila |
| Proyección final | `onboarding_pending`, única |
| JetStream ACK floor | 4; cero ACK pendientes; cero mensajes pendientes |
| CI PR #86 | Head `d6eed8baa5fd115ed7ffc0fe52b8e190457945e3`; checks aplicables PASS en [run 50878091029](https://github.com/programadorkevinsvega-sys/ENSAMBRIA/actions/runs/50878091029); fusionado en `6123a56cc89bc791a28d5295e4761df04fb4a11f` |

El reporte local `reports/manual-staging-e2e/staging-e2e-20261221T172759Z.txt` no se versiona (`.gitignore`). La evidencia trazable es este registro y el SHA del commit probado.

### Qué no cubre esta aceptación

- No declara cerrada la Fase 1 completa. Las subfases 1.2, 1.4 y 1.5 siguen abiertas.
- No certifica integraciones AWS posteriores ni revalida resultados de staging en SHAs distintos al probado.
- No sustituye la aceptación de 1.2: identidad, autenticación, sesiones, recuperación, MFA, tenancy, RLS/RBAC y su matriz de pruebas siguen pendientes. La prueba PostgreSQL de RF-101 tiene evidencia CI propia, pero no equivale a la aceptación integral de 1.2.
- No habilita lanzamiento comercial ni asigna suscripción, plan ni entitlement al tenant de prueba.

### Pendiente técnico tras la aceptación

PR #86 fue fusionado el 2026-12-21 en `6123a56cc89bc791a28d5295e4761df04fb4a11f`; sus correcciones del runner y su actualización documental pasaron los checks aplicables de CI en [run 50878091029](https://github.com/programadorkevinsvega-sys/ENSAMBRIA/actions/runs/50878091029). La aceptación de 1.3 sigue anclada al source commit E2E `0950c17ddcd5c73af77ad87c4d1362d7a361c5ea`; el merge de PR #86 no se presenta como una nueva ejecución de staging. No es necesario re-ejecutar la E2E para mantener válida esta aceptación, salvo que cambie el código del flujo probado o se requiera validar un SHA distinto.

---

## Fase 1.4 — alcance y estado

PLATFORM posee ofertas SaaS versionadas y suscripciones contractuales. CORE conserva la evaluación y aplicación runtime de entitlements. El alta técnica del tenant crea únicamente `onboarding_pending`; no asigna plan, trial, precio ni suscripción. Billing, pagos y facturas SaaS pertenecen a Fase 7.

**Estado: implementación parcial en `main`; no aceptada.** El código presente contiene migraciones y lógica de suscripción, además de endpoints y un relay en desarrollo. Esto no demuestra integración real, autorización suficiente, despliegue independiente ni aceptación de los recorridos. El propietario aprobó explícitamente los términos técnicos de la versión 0.1 el 2026-12-18, según [phase-1-4-commercial-terms.md](phase-1-4-commercial-terms.md); no se aprobaron valores económicos ni capacidades concretas, y la fase sigue sin aceptación runtime.

### Matriz de integración y aceptación

| Frontera | Owner y diseño requerido | Estado/evidencia |
| --- | --- | --- |
| PostgreSQL y migraciones | PLATFORM posee schemas, migraciones y tablas de ofertas/suscripciones; rol migrator y roles runtime/worker con grants mínimos. Cada mutación requerida es local y transaccional, con auditoría y Outbox en la misma transacción. | Run `50255908538` aplicó las migraciones PLATFORM iniciales en staging. El bootstrap `beauty-wellness` se aplicó mediante run `50355004333` sobre `main` SHA `3aa45af67da2232c80efd2093bfd8916932569cd`; el workflow verificó checksums y reportó `platform-migrate: OK` y `PLATFORM_MIGRATION=applied`. La E2E local confirmó el producto activo versión 1 mediante `platform_product_catalog_runtime`. La auditoría administrativa de solo lectura ejecutó su verificación SQL en `50256530076`; el job falló al publicar el informe por HTTP 403. La comprobación local read-only confirmó grants mínimos para ambos roles runtime. |
| Frontend → HTTP/BFF | La consola global permanece en Fase 5. Para los casos de uso 1.4 se requiere una superficie de aplicación autorizada, sin lógica de dominio en el BFF. Las rutas administrativas de oferta requieren identidad global autorizada y MFA/step-up; una membresía tenant-scoped no concede ese permiso. | Se retiraron del router las rutas de administración de ofertas; las rutas tenant-scoped de suscripciones siguen parciales y sin E2E. No exponer el router actual como capacidad operativa. El alta, versionado y publicación de ofertas quedan bloqueados hasta implementar y probar autorización global reforzada. |
| PLATFORM → CORE síncrono | Solo consultas/comandos que requieran respuesta inmediata usan contratos públicos versionados y mTLS. CORE autentica y autoriza identidad, tenant, acción y privilegio reforzado antes de emitir contexto válido. El listener debe usar una interfaz de red privada autorizada, nunca exposición pública; la política debe vincular la identidad del certificado al caller permitido. | Cliente mTLS y transporte en desarrollo; MFA/step-up, autorización exacta de caller/certificado y pruebas de identidad no están validados. |
| Redis | Solo caché TTL si un caso concreto lo necesita; el estado contractual y de entitlements no depende de Redis. | No usarlo para autoridad ni coordinación. N/A para persistencia/ciclo contractual mientras no se identifique una lectura cacheable y segura. |
| JetStream durable (suscripciones 1.4) | Para el flujo de suscripciones, PLATFORM publica hechos persistidos desde Outbox confirmada; CORE consume el contrato versionado por durable consumer, guarda Inbox y aplica el snapshot de entitlement en su transacción antes del ACK. | Relay parcial; faltan contrato completo, consumer CORE, Inbox, recuperación y aceptación de ese flujo con PostgreSQL/JetStream reales. Es distinto del onboarding CORE→PLATFORM validado abajo. |
| Realtime y recuperación | Las transiciones visibles requieren señal entre réplicas, audiencia/autorización, deduplicación, cursor durable y recuperación REST por snapshot/cursor. El BFF no accede directamente a NATS, Redis ni PostgreSQL. | Gateway, señalización, permisos, cursor/snapshot, reconexión y pruebas multiinstancia no implementados/validados. |
| Pruebas E2E contra staging | Los binarios de backend/E2E se compilan y ejecutan en la estación local. Se conectan a los servicios remotos existentes: PostgreSQL mediante túnel SSH y NATS JetStream mediante TLS. AWS Systems Manager se consulta desde la estación local con la identidad E2E restringida. Redis no participa en este flujo CORE→PLATFORM porque no existe una dependencia de caché que validar. No se sube ni ejecuta código de aplicación en las VMs de infraestructura. | La E2E local pasó en source commit `0950c17ddcd5c73af77ad87c4d1362d7a361c5ea` con el worktree limpio. Validó las cuatro identidades PostgreSQL, migraciones PLATFORM, el durable preconfigurado, recuperación de Outbox tras corte del relay en PubAck, cortes del consumer antes de Inbox y tras commit/antes de ACK, redelivery, e Inbox/proyección únicos. El reporte local es `reports/manual-staging-e2e/staging-e2e-20261221T172759Z.txt` (ignorado; no se versiona). Tras la prueba, el durable informó ACK floor 4 y cero mensajes pendientes o ACK pendientes. La ejecución y los procesos de aplicación fueron locales; no se reiniciaron servicios remotos. |
| Despliegue runtime | La arquitectura objetivo conserva backends, BFF y frontends con artefactos, identidades, unidades y ciclos de despliegue independientes. Para staging, el propietario confirmó que la única VM disponible `redis` también aloja procesos de aplicación; esta es una excepción de entorno y no cambia la topología objetivo. La E2E CORE→PLATFORM se ejecutó en la estación local contra los servicios remotos; no se desplegaron binarios E2E en las VMs. | El workflow existente despliega CORE/BUSINESS a `CORE_STAGING_HOST=redis`. El run `50255908538` aplicó las migraciones PLATFORM mediante su artefacto versionado y unidad de migración; no desplegó el runtime PLATFORM ni un frontend. No se verificó un frontend activo. |

No se introducen eventos artificiales ni se usa Redis como fuente de verdad. El runner está diseñado para ejecutar código local contra PostgreSQL y JetStream reales de staging; la disponibilidad de esos servicios no demuestra por sí sola que la prueba haya corrido. No hay evidencia actual para cerrar 1.4; los comandos unitarios/build no sustituyen la ejecución E2E, autorización ni aceptación formal.

### Bootstrap versionado del producto inicial

El diseño del cambio crea el registro técnico `beauty-wellness` en PLATFORM con el UUIDv7 estable `01a28854-224f-73e6-9638-9c3ccd7a3ec8`, nombre y marca `Beauty & Wellness`, estado `active` y configuración publicada `product-config.v1` versión 1. Los dominios, mercados, superficies y capacidades quedan vacíos. Este estado permite que CORE consulte la identidad y versión del producto para el recorrido técnico; **no** habilita lanzamiento comercial, jurisdicción, moneda, dominio público, superficie, capacidad, plan, oferta ni precio.

El alta se incorpora como migración SQL versionada propiedad de PLATFORM y se aplica únicamente por el flujo autorizado de migraciones. No se permite insertar o actualizar el catálogo mediante SQL ad hoc en staging. La migración es de avance: una corrección futura debe ser otra migración versionada que preserve la inmutabilidad de la configuración publicada. No se emiten Outbox/realtime para esta carga inicial de catálogo estático, previa a cualquier interfaz operativa o consumidor de cambios de configuración; toda mutación runtime posterior deberá documentar y cumplir sus garantías de evento durable, sincronización realtime y recuperación.

El runner E2E no enviará país, moneda, locale ni zona horaria: el esquema CORE permite que esos campos permanezcan nulos hasta que exista una decisión comercial/jurisdiccional aprobada. Así se evita que el registro técnico de prueba sugiera que Colombia u otro mercado está habilitado.

**Estado:** migración versionada integrada en `main` por PR #85; los checks aplicables pasaron en CI. Se aplicó a staging en run `50355004333` para el SHA `3aa45af67da2232c80efd2093bfd8916932569cd`. La preflight E2E confirmó el producto activo versión 1 con el rol runtime restringido y la E2E local contra staging pasó en source commit `0950c17ddcd5c73af77ad87c4d1362d7a361c5ea`. El producto está configurado solo como registro técnico sin mercados, dominios, superficies ni capacidades habilitadas; esto no autoriza lanzamiento comercial.

### Preflight y ejecución E2E de staging (2026-12-18—2026-12-21)

El run `50251848053` instaló inicialmente el artefacto/unidad de migración, pero
falló antes de iniciar el servicio. PR #82 corrigió la condición de primer
arranque. El run `50255908538`, sobre el commit
`cd2521645d2174e08a7c78fda3b2c653c40d930f`, terminó exitosamente y aplicó las
migraciones PLATFORM. El rol local E2E no puede leer parámetros del migrador y
no se usó para ese cambio; la migración se ejecutó por el workflow autorizado y
el broker existente.

La auditoría administrativa PostgreSQL del run `50256530076` completó su paso
de verificación SQL, que comprobó ownership de schemas y permisos efectivos.
El run terminó con error únicamente al publicar el resultado a la PR
(HTTP 403). Una comprobación local posterior, de solo lectura, usó los roles
runtime de PLATFORM y confirmó los accesos requeridos en su propio schema y la
denegación de acceso al schema PLATFORM ajeno. Las consultas de acceso usaron
`LIMIT 0`; no se leyeron filas de negocio. El run `50355004333` verificó los
checksums del artefacto PLATFORM y aplicó las migraciones y el bootstrap del
producto sobre el SHA `3aa45af67da2232c80efd2093bfd8916932569cd`; el log registra
`platform-migrate: OK` y `PLATFORM_MIGRATION=applied`. La preflight E2E posterior
confirmó con `platform_product_catalog_runtime` que
`01a28854-224f-73e6-9638-9c3ccd7a3ec8` (`beauty-wellness`) está activo en
configuración 1.

Los certificados públicos locales `nats-core-outbox.crt` y
`nats-platform-consumer.crt` pasaron verificación de cadena y propósito
`sslclient`; las claves privadas permanecieron fuera del repositorio con modo
`0600`. step-ca emitió los certificados con subjects solo `CN`, no con
`CN+O` solicitado. Antes de aplicar el mapeo exacto aprobado, ambos clientes
TLS recibieron `Authorization Violation`. El propietario confirmó que ambos
owners NATS aprobaron los cambios acotados; esa confirmación es una atestación
del propietario, no evidencia independiente. La identidad temporal de
provisión tuvo permisos exactos para el stream y durable; se eliminó de la
configuración después de la provisión. El stream `ENSAMBRIA` se creó desde el
manifiesto versionado y se verificó el durable
`ensambria-staging-local-e2e` con filtro tenant-created, entrega `new`, ACK
explícito, espera de 2 segundos, máximo 12 entregas y 100 ACK pendientes. NATS
se recargó sin reiniciar el broker; los usuarios existentes y default-deny se
conservaron. Los dos clientes E2E quedaron limitados a los subjects y permisos
mínimos del flujo.

La estación local no tiene configurado `aws-stack-2`. STS verificó que el
perfil administrativo `default` apunta a la cuenta `939529920494` como root;
el runner no lo usa. La E2E usa exclusivamente
`ensambria-staging-local-e2e`, cuyo alcance de producción se comprobó denegado.
No se reutilizó la identidad de aplicación de la VM `redis` ni se copiaron
claves de workload.

La primera ejecución local pasó los cuatro preflights PostgreSQL y el estado de
migraciones, pero falló en el preflight TLS Rustls antes de crear registros.
Tras corregir el proveedor, la segunda pasó el preflight NATS y creó tenant
`01a2999c-8408-7184-b161-b6fbccee8d5c` y evento
`01a2999c-8408-7184-b161-b6feb7ad1b6b`; el relay no llegó a reclamarlos porque
el runner no pasó `CORE_OUTBOX_DATABASE_URL` al proceso local. La fila
permaneció `pending` con cero intentos. El evento se recuperó luego mediante
los binarios locales reales: CORE lo publicó y PLATFORM lo aplicó y ACKeó. Las
filas protegidas por RLS se verificaron con el contexto tenant transaccional;
esta recuperación no sustituyó la E2E completa.

La E2E completa pasó con el worktree limpio en source commit
`0950c17ddcd5c73af77ad87c4d1362d7a361c5ea`, usando PostgreSQL de staging por
túnel SSH y NATS JetStream de staging por TLS. Creó tenant
`01a299a5-25e2-72b9-94f2-98187610b5f8` y evento
`01a299a5-25e2-72b9-94f2-981b2f123666`; probó la interrupción del relay después
del PubAck, consumer antes de Inbox y tras commit/antes de ACK, redelivery e
idempotencia. Terminó con Outbox `published`, una Inbox `applied` y una única
proyección `onboarding_pending`. El reporte local está en
`reports/manual-staging-e2e/staging-e2e-20261221T172759Z.txt` y no se versiona.
La verificación de solo lectura posterior confirmó JetStream delivered
consumer sequence 4, ACK floor 4, cero ACK pendientes y cero mensajes
pendientes. Todos los binarios y procesos de la E2E corrieron localmente; no se
reiniciaron servicios remotos ni se aplicaron migraciones desde el runner.

**Estado:** la E2E de staging del flujo CORE→PLATFORM pasó; su aceptación
formal de fase/subfase y los criterios pendientes de Fase 1.4 siguen abiertos.
Los registros de prueba permanecen en staging según el runbook. Este resultado
no declara cerrada la Fase 1.3/1.4 ni habilita el lanzamiento comercial del
producto inicial.
