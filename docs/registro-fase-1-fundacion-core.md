# Registro de implementación — Fundación CORE y PLATFORM

## Estado de las fases

- **Fase 1.2:** implementación integrada; pruebas y aceptación formal pendientes para una ejecución posterior.
- **Fase 1.3:** implementación integrada y CI automatizado aprobado; runner E2E manual en staging y aceptación formal pendientes para una ejecución posterior.
- **Fase 1.4:** autorizada para implementación en paralelo con esos pendientes. La autorización no los cierra ni declara aceptadas 1.2/1.3.

## Fase 1.4 — alcance y estado

PLATFORM posee ofertas SaaS versionadas y suscripciones contractuales. CORE conserva la evaluación y aplicación runtime de entitlements. El alta técnica del tenant crea únicamente `onboarding_pending`; no asigna plan, trial, precio ni suscripción. Billing, pagos y facturas SaaS pertenecen a Fase 7.

**Estado: implementación parcial en `feat/phase-1-formal-close`; no aceptada.** El código presente contiene migraciones y lógica de suscripción, además de endpoints y un relay en desarrollo. Esto no demuestra integración real, autorización suficiente, despliegue independiente ni aceptación de los recorridos. El propietario aprobó explícitamente los términos técnicos de la versión 0.1 el 2026-12-18, según [phase-1-4-commercial-terms.md](phase-1-4-commercial-terms.md); no se aprobaron valores económicos ni capacidades concretas, y la fase sigue sin aceptación runtime.

### Matriz de integración y aceptación

| Frontera | Owner y diseño requerido | Estado/evidencia |
| --- | --- | --- |
| PostgreSQL y migraciones | PLATFORM posee schemas, migraciones y tablas de ofertas/suscripciones; rol migrator y roles runtime/worker con grants mínimos. Cada mutación requerida es local y transaccional, con auditoría y Outbox en la misma transacción. | Migraciones/código parciales en la rama; catálogo PostgreSQL, grants negativos y atomicidad real no verificados. |
| Frontend → HTTP/BFF | La consola global permanece en Fase 5. Para los casos de uso 1.4 se requiere una superficie de aplicación autorizada, sin lógica de dominio en el BFF. Las rutas administrativas de oferta requieren identidad global autorizada y MFA/step-up; una membresía tenant-scoped no concede ese permiso. | Se retiraron del router las rutas de administración de ofertas; las rutas tenant-scoped de suscripciones siguen parciales y sin E2E. No exponer el router actual como capacidad operativa. El alta, versionado y publicación de ofertas quedan bloqueados hasta implementar y probar autorización global reforzada. |
| PLATFORM → CORE síncrono | Solo consultas/comandos que requieran respuesta inmediata usan contratos públicos versionados y mTLS. CORE autentica y autoriza identidad, tenant, acción y privilegio reforzado antes de emitir contexto válido. El listener debe usar una interfaz de red privada autorizada, nunca exposición pública; la política debe vincular la identidad del certificado al caller permitido. | Cliente mTLS y transporte en desarrollo; MFA/step-up, autorización exacta de caller/certificado y pruebas de identidad no están validados. |
| Redis | Solo caché TTL si un caso concreto lo necesita; el estado contractual y de entitlements no depende de Redis. | No usarlo para autoridad ni coordinación. N/A para persistencia/ciclo contractual mientras no se identifique una lectura cacheable y segura. |
| JetStream durable | PLATFORM publica hechos persistidos desde Outbox confirmada; CORE consume el contrato versionado por durable consumer, guarda Inbox y aplica el snapshot de entitlement en su transacción antes del ACK. | Relay parcial; faltan contrato completo, configuración/confirmación real, consumer CORE, Inbox, recuperación y pruebas con PostgreSQL/JetStream reales. |
| Realtime y recuperación | Las transiciones visibles requieren señal entre réplicas, audiencia/autorización, deduplicación, cursor durable y recuperación REST por snapshot/cursor. El BFF no accede directamente a NATS, Redis ni PostgreSQL. | Gateway, señalización, permisos, cursor/snapshot, reconexión y pruebas multiinstancia no implementados/validados. |
| Despliegue | PLATFORM requiere artefacto, configuración, identidad, unidad y ciclo de despliegue independientes de CORE; CI/staging debe acreditar SHA, health y dependencias del servicio correcto. | El único destino ofrecido es la VM `redis`, compartida según el propietario por backends, BFF y frontends. Esto contradice la topología aprobada de despliegues independientes por backend/componente; no desplegar allí. Falta una VM PLATFORM independiente o una excepción aprobada y registrada mediante ADR antes de cualquier despliegue. |

No se introducen eventos artificiales ni se usa Redis como fuente de verdad. No hay evidencia actual para cerrar 1.4; los comandos unitarios/build no sustituyen PostgreSQL, JetStream, autorización ni staging real.
