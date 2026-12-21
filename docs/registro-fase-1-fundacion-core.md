# Registro de implementación — Fundación CORE y PLATFORM

## Estado de las fases

- **Fase 1.2:** implementación integrada; pruebas y aceptación formal pendientes para una ejecución posterior.
- **Fase 1.3:** implementación integrada y CI automatizado aprobado; runner E2E manual en staging y aceptación formal pendientes para una ejecución posterior.
- **Fase 1.4:** autorizada para implementación en paralelo con esos pendientes. La autorización no los cierra ni declara aceptadas 1.2/1.3.

## Fase 1.4 — alcance y estado

PLATFORM posee ofertas SaaS versionadas y suscripciones contractuales. CORE conserva la evaluación y aplicación runtime de entitlements. El alta técnica del tenant crea únicamente `onboarding_pending`; no asigna plan, trial, precio ni suscripción. Billing, pagos y facturas SaaS pertenecen a Fase 7.

**Estado: implementación parcial en `main`; no aceptada.** El código presente contiene migraciones y lógica de suscripción, además de endpoints y un relay en desarrollo. Esto no demuestra integración real, autorización suficiente, despliegue independiente ni aceptación de los recorridos. El propietario aprobó explícitamente los términos técnicos de la versión 0.1 el 2026-12-18, según [phase-1-4-commercial-terms.md](phase-1-4-commercial-terms.md); no se aprobaron valores económicos ni capacidades concretas, y la fase sigue sin aceptación runtime.

### Matriz de integración y aceptación

| Frontera | Owner y diseño requerido | Estado/evidencia |
| --- | --- | --- |
| PostgreSQL y migraciones | PLATFORM posee schemas, migraciones y tablas de ofertas/suscripciones; rol migrator y roles runtime/worker con grants mínimos. Cada mutación requerida es local y transaccional, con auditoría y Outbox en la misma transacción. | Run `50255908538` aplicó las migraciones PLATFORM iniciales en staging. El bootstrap `beauty-wellness` se aplicó mediante run `50355004333` sobre `main` SHA `3aa45af67da2232c80efd2093bfd8916932569cd`; el workflow verificó checksums y reportó `platform-migrate: OK` y `PLATFORM_MIGRATION=applied`. La auditoría administrativa de solo lectura ejecutó su verificación SQL en `50256530076`; el job falló al publicar el informe por HTTP 403. La comprobación local read-only confirmó grants mínimos para ambos roles runtime; todavía falta una consulta independiente posterior a la migración del producto activo. |
| Frontend → HTTP/BFF | La consola global permanece en Fase 5. Para los casos de uso 1.4 se requiere una superficie de aplicación autorizada, sin lógica de dominio en el BFF. Las rutas administrativas de oferta requieren identidad global autorizada y MFA/step-up; una membresía tenant-scoped no concede ese permiso. | Se retiraron del router las rutas de administración de ofertas; las rutas tenant-scoped de suscripciones siguen parciales y sin E2E. No exponer el router actual como capacidad operativa. El alta, versionado y publicación de ofertas quedan bloqueados hasta implementar y probar autorización global reforzada. |
| PLATFORM → CORE síncrono | Solo consultas/comandos que requieran respuesta inmediata usan contratos públicos versionados y mTLS. CORE autentica y autoriza identidad, tenant, acción y privilegio reforzado antes de emitir contexto válido. El listener debe usar una interfaz de red privada autorizada, nunca exposición pública; la política debe vincular la identidad del certificado al caller permitido. | Cliente mTLS y transporte en desarrollo; MFA/step-up, autorización exacta de caller/certificado y pruebas de identidad no están validados. |
| Redis | Solo caché TTL si un caso concreto lo necesita; el estado contractual y de entitlements no depende de Redis. | No usarlo para autoridad ni coordinación. N/A para persistencia/ciclo contractual mientras no se identifique una lectura cacheable y segura. |
| JetStream durable | PLATFORM publica hechos persistidos desde Outbox confirmada; CORE consume el contrato versionado por durable consumer, guarda Inbox y aplica el snapshot de entitlement en su transacción antes del ACK. | Relay parcial; faltan contrato completo, configuración/confirmación real, consumer CORE, Inbox, recuperación y pruebas con PostgreSQL/JetStream reales. |
| Realtime y recuperación | Las transiciones visibles requieren señal entre réplicas, audiencia/autorización, deduplicación, cursor durable y recuperación REST por snapshot/cursor. El BFF no accede directamente a NATS, Redis ni PostgreSQL. | Gateway, señalización, permisos, cursor/snapshot, reconexión y pruebas multiinstancia no implementados/validados. |
| Pruebas E2E contra staging | Los binarios de backend/E2E se compilan y ejecutan en la estación local. Se conectan a los servicios remotos existentes: PostgreSQL mediante túnel SSH y NATS JetStream mediante TLS. AWS Systems Manager se consulta desde la estación local con la identidad E2E restringida. Redis no participa en este flujo CORE→PLATFORM porque no existe una dependencia de caché que validar. No se sube ni ejecuta código de aplicación en las VMs de infraestructura. | El runner local no se ejecutó. Las migraciones iniciales y el bootstrap versionado del producto están aplicados por workflow autorizado; run `50355004333` sobre SHA `3aa45af67da2232c80efd2093bfd8916932569cd`. Los certificados NATS emitidos pasan la verificación de cadena y propósito, pero sus subjects solo contienen `CN` y no coinciden con el mapeo aprobado `CN+O`; ambos intentos devolvieron `Authorization Violation`. La inspección NATS de solo lectura reportó 0 streams y 0 consumers. El propietario confirma que ambos owners de NATS aprobaron los cambios acotados, pero aún no se ha establecido una identidad autorizada para modificar la configuración compartida. No se modificó NATS ni se escribieron registros E2E en staging. |
| Despliegue runtime | La arquitectura objetivo conserva backends, BFF y frontends con artefactos, identidades, unidades y ciclos de despliegue independientes. Para staging, el propietario confirmó que la única VM disponible `redis` también aloja procesos de aplicación; esta es una excepción de entorno y no cambia la topología objetivo. La E2E CORE→PLATFORM sigue compilándose y ejecutándose en la estación local contra servicios remotos. | El workflow existente despliega CORE/BUSINESS a `CORE_STAGING_HOST=redis`. El run `50255908538` aplicó las migraciones PLATFORM mediante su artefacto versionado y unidad de migración; no desplegó el runtime PLATFORM ni un frontend. No se verificó un frontend activo. |

No se introducen eventos artificiales ni se usa Redis como fuente de verdad. El runner está diseñado para ejecutar código local contra PostgreSQL y JetStream reales de staging; la disponibilidad de esos servicios no demuestra por sí sola que la prueba haya corrido. No hay evidencia actual para cerrar 1.4; los comandos unitarios/build no sustituyen la ejecución E2E, autorización ni aceptación formal.

### Bootstrap versionado del producto inicial

El diseño del cambio crea el registro técnico `beauty-wellness` en PLATFORM con el UUIDv7 estable `01a28854-224f-73e6-9638-9c3ccd7a3ec8`, nombre y marca `Beauty & Wellness`, estado `active` y configuración publicada `product-config.v1` versión 1. Los dominios, mercados, superficies y capacidades quedan vacíos. Este estado permite que CORE consulte la identidad y versión del producto para el recorrido técnico; **no** habilita lanzamiento comercial, jurisdicción, moneda, dominio público, superficie, capacidad, plan, oferta ni precio.

El alta se incorpora como migración SQL versionada propiedad de PLATFORM y se aplica únicamente por el flujo autorizado de migraciones. No se permite insertar o actualizar el catálogo mediante SQL ad hoc en staging. La migración es de avance: una corrección futura debe ser otra migración versionada que preserve la inmutabilidad de la configuración publicada. No se emiten Outbox/realtime para esta carga inicial de catálogo estático, previa a cualquier interfaz operativa o consumidor de cambios de configuración; toda mutación runtime posterior deberá documentar y cumplir sus garantías de evento durable, sincronización realtime y recuperación.

El runner E2E no enviará país, moneda, locale ni zona horaria: el esquema CORE permite que esos campos permanezcan nulos hasta que exista una decisión comercial/jurisdiccional aprobada. Así se evita que el registro técnico de prueba sugiera que Colombia u otro mercado está habilitado.

**Estado:** migración versionada integrada en `main` por PR #85; los checks aplicables pasaron en CI. Se aplicó a staging en run `50355004333` para el SHA `3aa45af67da2232c80efd2093bfd8916932569cd`. La consulta independiente post-migración del catálogo y la E2E local de aceptación siguen pendientes. El producto está configurado solo como registro técnico sin mercados, dominios, superficies ni capacidades habilitadas; esto no autoriza lanzamiento comercial.

### Preflight y estado E2E de staging (2026-12-18)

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
`LIMIT 0`; no se leyeron filas de negocio. La búsqueda en la vista activa de
catálogo no encontró productos staging con `configuration_version = 1`.

Después, el run `50355004333` verificó los checksums del artefacto PLATFORM y
aplicó las migraciones sobre el SHA `3aa45af67da2232c80efd2093bfd8916932569cd`;
el log registra `platform-migrate: OK` y `PLATFORM_MIGRATION=applied`. No se
ejecutó una consulta independiente posterior del producto ni la E2E local.

Las solicitudes locales existentes se firmaron y los certificados públicos
`nats-core-outbox.crt` y `nats-platform-consumer.crt` se instalaron en el
directorio E2E fuera del repositorio; las claves privadas permanecen locales
con permisos `0600`. OpenSSL verificó la cadena y el propósito `sslclient`,
pero los certificados emitidos solo contienen el atributo `CN`, mientras que
el mapeo NATS documentado requiere `CN` y `O=ENSAMBRIA Staging`. Las conexiones
TLS alcanzaron NATS, pero ambas recibieron `Authorization Violation`.

El propietario confirmó que ambos owners de NATS aprobaron y autorizó los
cambios de mínimo privilegio descritos en el manual E2E, incluida la aprobación
explícita de ambos owners para mapear únicamente los dos subjects `CN`-only
emitidos. Esta aprobación es una atestación del propietario, no evidencia
independiente. La inspección sanitizada de la configuración runtime confirmó
default-deny, dos usuarios existentes y ausencia de los dos usuarios E2E. El
endpoint de monitorización de JetStream reportó 0 streams y 0 consumers; por
ello `ENSAMBRIA` y el durable `ensambria-staging-local-e2e` no existen. La
configuración todavía no se modificó.

El propietario reautenticó el perfil AWS local `default`; STS confirmó la
cuenta `939529920494` con ARN root. `aws-stack-2` no está configurado en la
estación. En la VM `redis`, el perfil `ensambria-staging` resuelve a
`ensambria-staging-app-vm`, no a una identidad administrativa. El rol IAM
`ensambria-staging-nats-vm` existe, pero sus permisos efectivos son de lectura
de secretos y parámetros; no se usará una identidad de aplicación ni una
identidad de otro proyecto para cambiar la configuración compartida.

El alcance NATS autorizado es estrictamente aditivo: añadir los dos subjects
exactos aprobados con sus permisos E2E mínimos, conservar todos los usuarios
actuales y default-deny, y no ampliar permisos de otros workloads. La provisión
usará además una identidad mTLS temporal y local, con publicación limitada a
la inspección/creación del stream `ENSAMBRIA` y del durable
`ensambria-staging-local-e2e`, y suscripción únicamente a `_INBOX.>` para
respuestas. Se eliminará su ACL y su material local al terminar. No tendrá
acceso a mensajes de negocio, otros streams o usuarios. La provisión deberá
usar el manifiesto aprobado existente de 30 días/8 GiB y una réplica, sin
alterarlo. La E2E aún no se ejecutó y no hay registros de staging.

El producto activo técnico de versión 1 ya fue aplicado por el workflow citado.
No se ejecutó la E2E ni se escribieron registros de prueba en staging. La fase
permanece abierta.
