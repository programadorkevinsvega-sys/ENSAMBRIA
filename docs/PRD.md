# PRD — ENSAMBRIA

## 1. Objetivo del producto

ENSAMBRIA es una plataforma SaaS multi-tenant, multiproducto y multivertical orientada inicialmente a la industria de belleza, estética y bienestar (Beauty & Wellness). Su propósito es proveer a establecimientos, profesionales independientes y redes de sucursales un sistema operativo integral que gestione reservas, pagos, inventario, CRM, marketing, facturación y analítica, con garantías de multi-tenancy estricto, escalabilidad, extensibilidad, seguridad, integridad financiera, observabilidad e internacionalización. (requerimiento §1)

Las verticales futuras (Automotive, Veterinary, etc.) son horizonte estratégico, no alcance del producto actual. (requerimiento §1)

Los escenarios de escala (1.000 establecimientos, 10.000 empleados, 100.000 clientes) son orientativos del diseño, no compromisos contractuales de capacidad. (requerimiento §1)

---

## 2. Usuarios y actores

| Actor | Descripción | Backend propietario |
| --- | --- | --- |
| **Propietario / Administrador de establecimiento** | Opera el panel BUSINESS; gestiona sucursales, empleados, servicios, reservas, pagos y analítica. | BUSINESS / BFF |
| **Empleado / Profesional** | Agenda, atiende clientes, consulta su calendario y comisiones. | BUSINESS / BFF |
| **Cliente final** | Reserva, paga, recibe notificaciones, acumula fidelización. | BUSINESS / PUBLIC / BFF público |
| **Profesional independiente** | Opera sin establecimiento físico fijo; puede usar dirección privada o zona de cobertura. | BUSINESS / BFF |
| **Administrador global ENSAMBRIA** | Gestiona planes, suscripciones, tenants, facturación SaaS desde Platform Admin. | PLATFORM / BFF |
| **Franquiciador / Franquiciado** | Gestiona jerarquías, catálogos centralizados, regalías y cajas independientes. | BUSINESS + PLATFORM |
| **Desarrollador externo** | Consume la API pública de ENSAMBRIA con scopes autorizados. | BUSINESS / PUBLIC (API) |
| **Sistema (máquina)** | Consumers de eventos JetStream, workers de Outbox, relay de email. | CORE / PLATFORM / BUSINESS |

(requerimiento §2.1, §2.2, §4, §5, §6, ADR-0005, ADR-0006)

---

Consulta también la [regla normativa de trazabilidad de requisito a aceptación](rules/ENSAMBRIA_Requirement_to_Acceptance_Traceability.md).

## 3. Requisitos funcionales

> **Nota:** este PRD es la fuente de requisitos de producto. El estado operativo de las subfases y los bloqueos está en [`docs/ESTADO-AVANCE.md`](ESTADO-AVANCE.md); los criterios, sus estados y la evidencia se mantienen en [`CRITERIOS.md`](../CRITERIOS.md). La implementación, la verificación y la aceptación se registran por separado.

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

---

### 3.1 Plataforma y arquitectura base (requisitos transversales; fundamento CORE en Fase 1.1)

Los RF de esta sección definen restricciones arquitectónicas y controles transversales de ENSAMBRIA; su inclusión en esta sección no significa que los cuatro backends, todos sus módulos o todas las integraciones estén implementados en la subfase 1.1. Su materialización es progresiva, por owner y por primer comportamiento funcional, conforme a `docs/requerimiento.md` §22 y al [ROADMAP](../ROADMAP.md). La subfase 1.1 aceptada entrega el fundamento técnico ejecutable de CORE y conserva los N/A explícitos de su acta; no crea runtime ficticio ni adelanta las capacidades de otras subfases.

**RF-01.** El repositorio mantiene un único workspace Cargo con manifiesto en la raíz para los cuatro backends, sus contratos y las bibliotecas técnicas neutrales. El workspace incorpora únicamente paquetes, crates y targets funcionales: cada backend y bounded context se materializa cuando introduce su primer comportamiento propio, sin crear crates, bins, targets o manifests placeholder para aparentar que todos existen. Cada backend que se materializa conserva composición, artefacto y despliegue independientes. (requerimiento §22 Fase 0–1; ADR-0003 y ADR-0012)

**RF-02.** Cada backend ejecutable expone health/liveness/readiness mediante su interfaz operativa definida. La readiness verifica con dependencias reales y timeouts las dependencias críticas que el proceso utiliza y tiene configuradas para sus comportamientos implementados; no exige conectar PostgreSQL, Redis y NATS indiscriminadamente en cada backend ni simular dependencias no utilizadas. En la subfase 1.1, CORE implementa health gRPC interno: liveness es independiente de PostgreSQL y readiness comprueba PostgreSQL. Redis, NATS Core y JetStream/Outbox son N/A para el alcance aceptado de 1.1; se incorporan y verifican en el owner/subfase que introduzca un caso que los requiera. (requerimiento §22 Fase 1; ROADMAP.md, subfase 1.1; acta de aceptación PR #11)

**RF-03.** Cada módulo propietario de datos, desde que incorpora comportamiento ejecutable, inicializa su propio pool SQLx y utiliza su propio usuario PostgreSQL, con grants mínimos acotados a su schema/objetos autorizados, incluso si comparte proceso con otros módulos; solo las contraseñas pueden coincidir. La subfase 1.1 verifica el corte CORE que introduce, sin exigir pools ficticios para módulos aún no implementados. (requerimiento §16 y §22 Fase 1; ADR-0001)

**RF-04.** La arquitectura de ENSAMBRIA utiliza PostgreSQL compartido entre los cuatro backends; cada módulo propietario, cuando se implementa, posee su schema, migraciones versionadas, pool SQLx, usuario/rol y grants independientes, sin acceso cruzado a tablas de otro módulo. La definición de la topología no afirma que los cuatro backends estén desplegados ni obliga a implementarlos todos en 1.1. (requerimiento §16 y §22 Fase 1; ADR-0001)

**RF-05.** Los IDs canónicos de las entidades que se introducen en ENSAMBRIA son UUID v7 y se preservan entre persistencia, contratos y eventos; el uso de BIGINT requiere evidencia técnica documentada y nunca puede exponerse en APIs ni eventos. La regla se aplica al introducir cada entidad y no exige crear entidades placeholder durante 1.1. (requerimiento §2.1; ARCHITECTURE_RULES.md)

**RF-06.** El sistema implementa observabilidad desde el primer corte ejecutable de cada comportamiento: logs estructurados, métricas, trazas y correlación mediante `correlation_id` / `trace_id`. La propagación distribuida se verifica en las integraciones síncronas o durables reales desde que existen; no se exige crear tráfico artificial ni exportación externa sin un destino aprobado y configurado. En 1.1, CORE entrega logs JSON locales, métricas Prometheus loopback y diagnósticos correlacionados de health/migraciones; la exportación Sentry/OpenTelemetry y las trazas distribuidas de flujos de negocio no forman parte de la aceptación de 1.1. (requerimiento §17 y §22 Fase 1; registro de aceptación de F1.1)

#### Reglas y casos límite — sección 3.1

- El `compose.yaml` raíz es exclusivamente para infraestructura compartida de desarrollo (PostgreSQL, Redis, NATS, observabilidad); los procesos de los backends no se agregan a ese Compose para producción.
- Una imagen o unidad de despliegue no puede arrancar más de un backend.
- Aclaración de materialización: la topología de cuatro backends no exige crear cuatro paquetes ejecutables en la misma subfase. PUBLIC se materializa cuando incorpora su primer comportamiento propietario, inicialmente las proyecciones autorizadas de 5.3; no se crea un crate placeholder para anticipar ese runtime. (ADR-0003, ADR-0012; requerimiento §22 Fases 5.3/9)

> Las reglas de paridad local/CI y de integración mediante PR son reglas de proceso, no requisitos de producto. Se encuentran en [`docs/ESTADO-AVANCE.md`](ESTADO-AVANCE.md).

---

### 3.2 Identidad, autenticación y tenancy (Fase 1.2)

**RF-09.** CORE debe permitir el registro de personas (usuarios) con credenciales de email/contraseña, almacenando contraseñas con hashing seguro. (requerimiento §2.1)

**RF-10.** CORE debe implementar autenticación con sesiones, tokens de acceso y refresh tokens, incluyendo rotación de refresh tokens y revocación. (requerimiento §2.1)

**RF-11.** CORE debe soportar autenticación multifactor (MFA) mediante TOTP como mínimo. (requerimiento §2.1)

**RF-12.** CORE debe implementar flujos de recuperación de cuenta (restablecimiento de contraseña por email verificado). (requerimiento §2.1)

**Contrato de enlaces de identidad RF-09/RF-12.** Los mensajes de verificación y recuperación deben usar un origen HTTPS público configurable por entorno. El GET del enlace solo presenta la acción; no consume el token. La verificación y el restablecimiento se ejecutan mediante un POST explícito al backend propietario. Los tokens no se almacenan en caché ni se filtran por logs o Referer; los listeners internos de CORE/BUSINESS permanecen privados detrás de la superficie pública autorizada.

**Contrato técnico de correo transaccional de RF-09/RF-12.** El worker Outbox de CORE debe soportar SMTP genérico con STARTTLS y Resend Email API por HTTPS, seleccionados mediante EMAIL_PROVIDER=smtp|resend (default smtp). Cada proveedor usa un secreto independiente en AWS Secrets Manager, accesible únicamente por la identidad del worker a través del broker; las credenciales nunca se almacenan en .env ni se exponen a CORE API, BUSINESS o migradores. La API de Resend reutiliza el UUID persistido del Outbox como Idempotency-Key y clasifica los conflictos HTTP 409 para reintentar solo la solicitud concurrente con la misma clave. La selección del transporte no modifica los flujos de verificación o recuperación ni su semántica de negocio.

**RF-13.** CORE debe mantener una identidad técnica inmutable por tenant (UUID v7), separada de las membresías y roles dentro del tenant. (requerimiento §2.1, ADR-0005)

**RF-14.** CORE debe aislar datos entre tenants mediante RLS en PostgreSQL, con contexto tenant validado en cada transacción; nunca debe aceptar `tenant_id` del frontend como prueba de identidad. (requerimiento §15, §16)

**RF-15.** CORE debe registrar auditoría de eventos de seguridad (login, logout, cambio de contraseña, MFA, cambios de acceso) con timestamp, actor, resultado y metadatos seguros. (requerimiento §2.1)

**RF-16.** CORE debe evaluar en tiempo de ejecución los entitlements y capacidades contratadas del tenant para activar/desactivar módulos y aplicar límites de uso. (requerimiento §2.1)

**RF-17.** Las tres modalidades de onboarding (negocio/establecimiento, profesional independiente, negocio con múltiples sucursales) son rutas de configuración, no tipos inmutables de tenant; una persona, tenant, organización, sucursal y establecimiento son conceptos distintos y no se crean automáticamente entre sí. (requerimiento §2.2, ADR-0005)

**RF-18.** Una dirección privada, zona de cobertura o ubicación temporal NO constituye un establecimiento en el sistema. (requerimiento §2.2)

**RF-19.** Ningún dato enviado por el cliente durante el onboarding demuestra titularidad ni concede acceso a recursos del tenant. (requerimiento §2.2)

#### Reglas y casos límite — sección 3.2

- El contexto RLS debe establecerse por transacción y no puede filtrarse al reutilizar conexiones del pool.
- MFA solo se activa una vez que el factor ha sido verificado; no se puede marcar MFA como activo con el setup incompleto.
- Un refresh token rotado no puede reutilizarse; el intento de reutilización debe revocar la familia de sesión completa (detección de robo).
- La auditoría no debe registrar contraseñas, tokens, cookies ni valores sensibles.

**Modelo de roles y permisos (ya decidido e implementado en schema):**

- Los permisos viven en `core_tenancy.permissions` con catálogo cerrado por migración versionada: `tenant.read`, `tenant.manage`, `membership.read`, `membership.manage`, `organization.manage`, `branch.manage`, `product.association.read`. Extender el catálogo exige una migración nueva, no SQL ad hoc. (migración `20261122000001_core_identity_tenancy.sql`)
- Los roles son filas por tenant en `core_tenancy.tenant_roles` (campo `is_system` para roles de sistema); no existe un rol global compartido entre tenants. (misma migración)
- La asignación es explícita y acotada por scope en `core_tenancy.membership_role_assignments` (`scope_type` ∈ `tenant`, `organization`, `branch`, con validación de forma); no hay rol por defecto ni membresía implícita. (misma migración)
- La evaluación es la función `core_tenancy.has_permission(actor, tenant, permiso, organización, sucursal)`, que exige membresía activa, tenant activo y coincidencia del contexto transaccional `app.actor_id`/`app.tenant_id`; un permiso de sucursal no concede scope de organización ni de tenant. (migración `20261122000004_core_auth_authorization.sql`, pruebas `identity_authorization.rs`)
- Los actores semánticos del dominio (titular, representante verificado, administrador, miembro) están definidos en la matriz de dominios CORE; la titularidad no equivale a permiso general. (`docs/arquitectura-dominios.md`, fila "Identidad, titularidad y tenancy"; requerimiento §2.2)

**RF-101.** El alta confirmada de un tenant debe crear la membresía activa del actor creador y asignarle el rol de sistema de titular/administración inicial con los permisos base del catálogo, dentro del scope del tenant, sin conceder permisos globales. *(Fase 1.2)* (requerimiento §2.2 "concede al actor creador la titularidad/administración inicial"; `tenant_roles.is_system` de la migración de tenancy)

**RF-102.** CORE y PLATFORM solo pueden iniciar un listener gRPC sin TLS en `ENSAMBRIA_ENV=development`, con `ENSAMBRIA_DEV_INSECURE_GRPC=1` y enlace IP loopback. En staging y producción, el listener exige certificado de servidor, clave y CA de cliente completos y válidos; configuraciones parciales o inválidas deben fallar durante el arranque. *(Fase 1.2; requerimiento §15 y política de seguridad de servicios)*

**RF-103.** PLATFORM solo puede conectar a CORE por `http://` en development cuando `ENSAMBRIA_DEV_INSECURE_GRPC=1` y el destino es una IP loopback. Las conexiones `https://` deben validar el certificado de servidor y presentar la identidad cliente mTLS configurada. *(Fase 1.2; requerimiento §15)*

**RF-104.** CORE no reporta readiness hasta que `SELECT 1` termine con éxito por separado en los pools PostgreSQL de identidad/autenticación y tenancy. Un fallo de adquisición o consulta en cualquiera deja readiness en estado no disponible; liveness permanece independiente. *(Fase 1.2; requerimiento §22 Fase 1, §15; fundamento de health/readiness establecido en ROADMAP.md, subfase 1.1)*

---

### 3.2b Sucursales, catálogo de servicios, roles y permisos (Fase 1 — complementos)

> Estos requisitos se derivan de las mismas fuentes que §3.2 y §3.5. Se agrupan aquí porque el PRD original los omitió pese a tener fuente directa.
>
> **Subfase asignada por RF:**
>
> - RF-92, RF-93, RF-94, RF-95 → **Fase 1.2** (identidad, tenancy, autorización). Código ya mergeado en `main`; la aceptación de 1.2 está pendiente. Estos RF cubren comportamiento que debe quedar verificado antes de cerrar esa subfase.
> - RF-96, RF-97, RF-98 → **Fase 2** (catálogo operativo de servicios en BUSINESS). No implementados.
> - RF-99, RF-100 → **Fase 1.5** (motor de reservas, abstracción de pagos). No implementados. El contrato contable del anticipo (ledger separado) requiere la abstracción de pagos de Fase 1.5 y el ledger de CORE.

**RF-92.** CORE debe mantener las identidades centrales de organizaciones, sucursales y sus relaciones estructurales, con permisos y configuración propios por sucursal. *(Fase 1.2)* (requerimiento §2.1, §2.2)

**RF-93.** CORE no debe crear automáticamente una sucursal predeterminada ni ficticia al crear un tenant; una sucursal se crea solo cuando el usuario la autoriza explícitamente. *(Fase 1.2)* (requerimiento §2.2)

**RF-94.** El sistema de autorización de CORE debe distinguir actor, tenant, organización, sucursal, producto, acción y recurso; ser titular u operador de un tenant no concede acceso automático a todas las sucursales. *(Fase 1.2)* (requerimiento §15, ADR-0005)

**RF-95.** CORE debe implementar roles y permisos evaluables en tiempo de ejecución; los permisos de un actor se delimitan por producto, tenant, organización, sucursal, función y recurso, y no se heredan globalmente entre tenants. *(Fase 1.2)* (requerimiento §2.1, §2.2, §15)

**RF-96.** BUSINESS debe poseer el catálogo operativo de servicios del establecimiento: identidad estable por servicio, establecimiento asociado, nombre, modalidades admitidas, estado de ciclo de vida y versión. *(Fase 2)* (requerimiento §2.2, §3.5)

**RF-97.** El módulo `establishment-catalog-verticals` de BUSINESS debe ser el registro común de servicios operativos; cada vertical conserva sus definiciones, atributos y reglas específicas relacionadas con el registro común por identificador y contratos publicados, sin que el registro imponga un modelo universal. *(Fase 2)* (requerimiento §3.5)

**RF-98.** Cada servicio en BUSINESS debe declarar explícitamente las modalidades que admite (en establecimiento, domicilio del cliente, ubicación acordada, remoto); una combinación no permitida se rechaza en el backend aunque la interfaz la ofrezca. *(Fase 2)* (requerimiento §2.2)

**RF-99.** CORE debe gestionar anticipos (depósitos de reserva) como entidades contables distintas del pago final; su devolución sigue las políticas de cancelación configuradas por el tenant, y el ledger registra por separado el anticipo y su liquidación o reembolso. *(Fase 1.5)* (requerimiento §2.1)

**RF-100.** Las políticas de anticipo (monto, momento de cobro, condiciones de devolución) son configurables por tenant en BUSINESS; CORE aplica la política vigente al momento de la operación sin modificarla. *(Fase 1.5)* (requerimiento §2.1)

#### Reglas y casos límite — sección 3.2b

- Una sucursal puede tener permisos distintos a los de la organización que la contiene; la herencia de configuración desde organización a sucursal requiere una regla explícita, no se presume.
- El catálogo de servicios de un tenant no es visible para otros tenants ni para PUBLIC salvo proyección explícitamente autorizada.
- Un anticipo no confirma la reserva automáticamente; la confirmación requiere la acción explícita correspondiente según las reglas del tenant.
- La devolución de un anticipo ante cancelación dentro del plazo permitido debe producir un asiento de crédito en el ledger; no puede eliminarse el registro del anticipo original.

---

### 3.3 Alta operativa CORE→PLATFORM y eventos durables (Fase 1.3)

**RF-20.** El alta confirmada de un tenant debe seguir el patrón Outbox → NATS JetStream → Inbox: CORE persiste la mutación y el evento Outbox en una misma transacción local, publica fuera de la transacción, y PLATFORM consume idempotentemente mediante Inbox. (requerimiento §2.2, ADR-0002)

**RF-21.** Al completarse el alta, PLATFORM debe iniciar el estado `onboarding_pending` para el tenant sin asignar automáticamente plan, precio ni entitlement. (requerimiento §2.2, ADR-0002)

**RF-22.** El relay de Outbox de CORE debe publicar eventos pendientes con reintentos acotados, confirmación de entrega y recuperación ante fallos de NATS, sin bloquear operaciones de negocio si el broker no está disponible. (requerimiento §16, ENSAMBRIA_Transactional_Outbox_Inbox.md)

**RF-23.** El consumer de Inbox en PLATFORM debe procesar eventos idempotentemente: un evento duplicado o re-entregado no debe producir efectos adicionales. (requerimiento §16, ENSAMBRIA_Transactional_Outbox_Inbox.md)

**RF-24.** Cada evento del sistema debe preservar `event_id`, versión de agregado, timestamp y `correlation_id`; nunca debe contener PII ni secretos. (requerimiento §16, ENSAMBRIA_Transactional_Outbox_Inbox.md)

#### Reglas y casos límite — sección 3.3

- Política de reintentos ya definida e implementada: reintento con backoff exponencial y jitter estable por evento hasta `MAX_ATTEMPTS = 12`; al agotarlos el evento pasa a estado `quarantined` (fila persistida, nunca descartada), se registran métricas de intentos y cuarentena, y la reposición requiere replay autorizado. Los umbrales de alerta y la retención en cuarentena se calibran por entorno conforme a la guía Outbox/Inbox. (código `outbox_relay.rs`; migración `20261122000011_core_tenant_created_outbox.sql`; `ENSAMBRIA_Transactional_Outbox_Inbox.md` §§cuarentena/DLQ/alertas)
- El consumer de Inbox no emite ACK al broker hasta que la transacción local (Inbox + efecto) haya hecho commit.

---

### 3.4 Catálogo SaaS y suscripciones (Fase 1.4)

**RF-25.** PLATFORM debe gestionar el catálogo de planes SaaS (Básico, Profesional, Empresarial, Franquicia) con sus atributos: precio, período de facturación, límites de uso y módulos incluidos. (requerimiento §5, ADR-0007)

**RF-26.** PLATFORM debe permitir crear y gestionar ofertas comerciales vinculadas a planes, incluyendo descuentos, períodos de prueba y condiciones de promoción. (requerimiento §5)

**RF-27.** PLATFORM debe gestionar el ciclo de vida de suscripciones SaaS: creación, activación, renovación, suspensión, cancelación y cambio de plan. (requerimiento §5, ADR-0007)

**RF-28.** PLATFORM debe publicar eventos de cambio de suscripción mediante Outbox → JetStream para que CORE actualice los entitlements del tenant. (requerimiento §5, §2.1, ADR-0002)

**RF-29.** CORE nunca debe administrar catálogo de planes ni precios SaaS; esa responsabilidad es exclusiva de PLATFORM. (requerimiento §2.1)

**RF-30.** PLATFORM no debe dar de alta tenants, operadores ni clientes finales manualmente desde su consola. (requerimiento §5)

#### Reglas y casos límite — sección 3.4

- Un tenant en estado `onboarding_pending` no tiene plan asignado; PLATFORM debe gestionar explícitamente la transición a un plan activo.
- Cambiar de plan no debe generar entitlements inconsistentes: la actualización de CORE debe ocurrir tras confirmación del evento de suscripción.
- La consola global de PLATFORM es parte de Fase 5; en Fase 1.4 se implementan las capacidades del backend, no la interfaz completa.
- mTLS entre PLATFORM y CORE está pendiente de implementación (Fase 1.4 no aceptada).

---

### 3.5 Reservas y disponibilidad (Fase 1.5)

**RF-31.** CORE debe implementar el motor de reservas con gestión de horarios, calendarios, disponibilidad, bloqueos, estados de reserva, reprogramaciones y cancelaciones. (requerimiento §2.1)

**RF-32.** El motor de reservas debe resolver concurrencia: dos solicitudes simultáneas para el mismo slot y recurso deben producir como máximo una reserva confirmada. (requerimiento §2.1, §16)

**RF-33.** El motor de reservas debe soportar zonas horarias por establecimiento y por cliente, almacenando internamente en UTC. (requerimiento §2.1)

**RF-34.** El motor de reservas debe gestionar listas de espera y asignación de recursos/profesionales a reservas. (requerimiento §2.1)

**RF-35.** BUSINESS debe exponer contratos síncronos gRPC para consultar disponibilidad y crear/modificar reservas, delegando la lógica del motor a CORE. (requerimiento §22 Fase 1.5, ADR-0012)

#### Reglas y casos límite — sección 3.5

- Una reserva no puede confirmarse si el slot ya está ocupado o el recurso está bloqueado; el sistema debe devolver un error tipado y diagnosticable, no silenciar el conflicto.
- Las reprogramaciones respetan las mismas reglas de disponibilidad que una reserva nueva.
- Ownership de las reglas de cancelación/anticipo ya decidido: BUSINESS conserva la regla comercial del servicio y las políticas configurables de confirmación, cancelación y sobrecupo por tenant; CORE posee el ciclo de vida de la reserva, valida la política vigente en cada transición y registra los efectos financieros solicitados. Los valores concretos de plazo y penalización son datos de configuración del tenant, no constantes de plataforma. (requerimiento §2.2)

---

### 3.6 Verticales de belleza y bienestar (Fase 2)

**RF-36.** BUSINESS debe implementar el módulo de Barberías con gestión de cortes, barba, membresías de barbería, sillas y barberos, y cálculo de comisiones por barbero. (requerimiento §3)

**RF-37.** BUSINESS debe implementar el módulo de Peluquerías con gestión de estilistas, fórmulas de tinte e historial de tintes/tratamientos capilares. (requerimiento §3)

**RF-38.** El diagnóstico capilar es cosmético y no clínico; si requiere almacenar datos sensibles de salud, debe obtenerse aprobación previa documentada antes de habilitar esa capacidad. (requerimiento §3)

**RF-39.** BUSINESS debe implementar el módulo de Salones de belleza con gestión de manicura, pedicura, uñas, pestañas, cejas, maquillaje y depilación. (requerimiento §3)

**RF-40.** BUSINESS debe implementar el módulo de Spas y estética con gestión de masajes, tratamientos, cabinas, equipos y planes de tratamiento con seguimiento de sesiones. (requerimiento §3)

**RF-41.** Las fotografías de evolución de tratamientos solo pueden almacenarse con autorización específica y documentada del cliente. (requerimiento §3)

**RF-42.** Cada módulo vertical debe ser instalable y activable por tenant de forma independiente, controlado por los entitlements evaluados en CORE. (requerimiento §3, §2.1)

#### Reglas y casos límite — sección 3.6

- Un tenant puede tener activos múltiples módulos verticales simultáneamente si su plan lo permite.
- La desactivación de un módulo no debe destruir los datos existentes; debe ocultarlos operativamente hasta reactivación o eliminación solicitada.
- Mecanismo de activación ya decidido: la activación/desactivación de un módulo se valida en backend mediante la evaluación runtime de entitlements de CORE (RF-16); no existe ni se requiere un mecanismo de plugins separado ni re-despliegue. (requerimiento §2.1 "La activación de un módulo debe validarse en el backend")

---

### 3.7 CRM y fidelización (Fase 3)

**RF-43.** BUSINESS debe gestionar perfiles de clientes con historial de visitas, servicios y preferencias, estrictamente privado por tenant. (requerimiento §4)

**RF-44.** El historial de cliente no puede ser compartido entre tenants distintos ni accedido por PLATFORM o PUBLIC sin proyección explícitamente autorizada. (requerimiento §4, §15)

**RF-45.** BUSINESS debe implementar segmentación de clientes para uso interno del tenant. (requerimiento §4)

**RF-46.** Las fotografías de clientes solo pueden almacenarse con consentimiento explícito y registrado. (requerimiento §4, §18)

**RF-47.** BUSINESS debe implementar programa de fidelización con créditos, consumos, renovaciones, vencimientos, gift cards, referidos y puntos. (requerimiento §4)

**RF-48.** BUSINESS debe implementar gestión de membresías de cliente con ciclo de vida completo (activación, consumo, renovación, vencimiento y cancelación). (requerimiento §4)

#### Reglas y casos límite — sección 3.7

- Los créditos y puntos no pueden transferirse entre clientes ni entre tenants sin una funcionalidad explícita de transferencia documentada.
- El vencimiento de membresías/créditos debe ejecutarse por proceso automático, no solo en el momento de consulta.
- Una gift card no utilizada al vencer debe seguir una política de retención de fondos definida por el tenant (o por la jurisdicción aplicable).
- INFERRED: El historial de cliente puede contener datos personales sujetos a PDLM; se requiere implementación de portabilidad y eliminación por solicitud de titular.

---

### 3.8 Operaciones comerciales (Fase 4)

**RF-49.** BUSINESS debe implementar gestión de inventario/compras con productos, insumos, lotes, Kardex y control de stock. (requerimiento §4)

**RF-50.** BUSINESS debe implementar recetas de servicios para calcular el costo real de insumos por servicio prestado. (requerimiento §4)

**RF-51.** BUSINESS debe gestionar workforce: empleados, turnos, disponibilidad, comisiones y liquidación. (requerimiento §4, §6)

**RF-52.** BUSINESS debe gestionar caja por sucursal con apertura, cierre, movimientos y cuadre. (requerimiento §6)

**RF-53.** CORE debe mantener el ledger inmutable de todas las transacciones financieras; BUSINESS y PLATFORM no mantienen ledgers paralelos. (requerimiento §11)

**RF-54.** CORE debe distinguir y registrar por separado cobros SaaS (PLATFORM/CORE), cobros de establecimientos (BUSINESS/CORE) y comisiones Marketplace (PLATFORM define, CORE registra). (requerimiento §11)

**RF-55.** CORE debe garantizar idempotencia en el registro de transacciones financieras; una misma operación no puede registrarse dos veces en el ledger. (requerimiento §11, §16)

#### Reglas y casos límite — sección 3.8

- El Kardex debe reflejar el estado real del inventario en tiempo real; los ajustes manuales deben quedar auditados con actor y justificación.
- Las comisiones de empleados no pueden calcularse sobre transacciones anuladas o reembolsadas sin política explícita.
- El cierre de caja no puede eliminarse ni modificarse retroactivamente; solo se pueden hacer asientos de corrección con trazabilidad.

---

### 3.9 Web y aplicaciones (Fase 5)

**RF-56.** El Tenant Portal (Next.js) debe implementar onboarding progresivo que guíe al nuevo tenant por las tres modalidades de configuración hasta alcanzar estado operativo. (requerimiento §22 Fase 5, §2.2)

**RF-57.** El Platform Admin (Next.js) debe exponer la consola global de PLATFORM, accesible solo para administradores ENSAMBRIA. (requerimiento §5, §22 Fase 5)

**RF-58.** Las páginas públicas de cada tenant (perfil, servicios, reserva online) deben implementar SEO técnico completo con metadatos, Open Graph y datos estructurados. (requerimiento §13, ENSAMBRIA_Open_Graph_SEO_Metadata.md)

**RF-59.** El sitio Corporate (Next.js) debe publicar contenido institucional estático o mediante superficie pública autorizada, sin acceder directamente a servicios de dominio. (requerimiento §13, ADR-0006)

**RF-60.** La aplicación Business (Flutter) debe cubrir la operación del establecimiento desde móvil. (requerimiento §13, ADR-0006)

**RF-61.** La aplicación App (Flutter) debe cubrir la experiencia del cliente final en móvil, incluyendo reservas y fidelización. (requerimiento §13, ADR-0006)

**RF-62.** Ningún frontend debe comunicarse directamente con gRPC, NATS, PostgreSQL ni acceder a repositorios internos; toda comunicación se realiza a través del BFF autorizado por REST/OpenAPI/WebSocket. (requerimiento §13, ADR-0006)

#### Reglas y casos límite — sección 3.9

- Las páginas de panel de administración, borradores y datos de sesión son `noindex` y no se incluyen en sitemaps ni datos estructurados públicos.
- El Tenant Portal y ENSAMBRIA Business consumen los mismos contratos empresariales del BFF.
- Mecanismo de sesión ya decidido: patrón BFF con sesiones gestionadas mediante cookies seguras (`httpOnly`, `Secure`, `SameSite` adecuado) y defensas CSRF correspondientes; no tokens en URL ni sesión compartida entre apps/audiencias. (`ENSAMBRIA_frontend_security_accessibility_ux_ui_performance_observability_rules.md` §§sesiones/CSRF; `ENSAMBRIA_reglas-estrictas-de-arquitectura-monolito-modular.md` §realtime/sesiones)

---

### 3.10 Comunicación y marketing (Fase 6)

**RF-63.** El sistema debe integrarse con WhatsApp Business Cloud API en modalidad multi-tenant, con configuración, credenciales y plantillas independientes por tenant. (requerimiento §12)

**RF-64.** Cada tenant debe gestionar los consentimientos de sus clientes para recibir comunicaciones por WhatsApp; sin consentimiento registrado no se envían mensajes de marketing. (requerimiento §12, §18)

**RF-65.** BUSINESS debe implementar notificaciones y recordatorios automáticos de reservas por los canales configurados (WhatsApp, email). (requerimiento §12)

**RF-66.** BUSINESS debe implementar campañas de marketing con segmentación, donde el envío masivo requiere acción explícita del operador. (requerimiento §4)

**RF-67.** El sistema debe gestionar webhooks entrantes de WhatsApp por tenant de forma aislada; un fallo en el procesamiento de un tenant no debe afectar a otros. (requerimiento §12)

#### Reglas y casos límite — sección 3.10

- Las plantillas de WhatsApp deben estar aprobadas por Meta antes de usarse en producción; el sistema debe reflejar el estado de aprobación.
- La venta cruzada automatizada requiere acción explícita del usuario (operador del establecimiento), no puede activarse por defecto. (requerimiento §4)
- Los consentimientos de marketing deben almacenarse con timestamp, canal, versión de política y mecanismo de retiro.

---

### 3.11 Facturación e integraciones (Fase 7)

**RF-68.** CORE debe integrarse con Wompi como proveedor inicial de pagos mediante un adapter extensible; Wompi no es el proveedor exclusivo ni permanente. (requerimiento §11, ADR-0009)

**RF-69.** PLATFORM debe integrarse con Factus como proveedor inicial de facturación electrónica SaaS; BUSINESS debe integrarse con Factus para facturación de establecimientos, con contextos estrictamente separados. (requerimiento §11, ADR-0009)

**RF-70.** La reventa del servicio Factus requiere validación contractual previa; no se puede activar en producción sin esa validación documentada. (ADR-0009)

**RF-71.** El sistema debe exponer una API pública versionada con scopes de autorización, rate limiting y sandbox para desarrolladores externos. (requerimiento §4)

**RF-72.** La API pública debe soportar webhooks hacia sistemas externos con reintentos, firmado de payload y gestión de endpoints por tenant. (requerimiento §4)

**RF-73.** Los adapters de pago y facturación deben estar desacoplados del núcleo de dominio; agregar o retirar un proveedor no debe obligar a reescribir módulos de negocio. (requerimiento §4, AGENTS.md)

#### Reglas y casos límite — sección 3.11

- Los cobros SaaS (PLATFORM) y los cobros de establecimientos (BUSINESS) nunca se mezclan en el mismo flujo de pago ni en el mismo contexto de facturación.
- Las credenciales de Wompi y Factus se almacenan en AWS Secrets Manager, nunca en el repositorio ni en logs. (ADR-0013)
- Un reembolso debe registrarse en el ledger de CORE con referencia a la transacción original; no puede existir un reembolso sin transacción original trazable.

---

### 3.12 Inteligencia empresarial (Fase 8)

**RF-74.** BUSINESS debe implementar un dashboard ejecutivo con métricas de negocio versionadas y exportaciones de datos para el tenant. (requerimiento §4)

**RF-75.** Las métricas expuestas en el dashboard deben tener definición versionada y estable; un cambio en la fórmula de una métrica requiere versionado explícito, no silencioso. (requerimiento §4)

**RF-76.** El módulo de BI no debe exponer acceso SQL directo al tenant; toda consulta se realiza mediante contratos autorizados. (requerimiento §4)

#### Reglas y casos límite — sección 3.12

- Las exportaciones de datos de clientes están sujetas a PDLM y consentimientos vigentes; no se pueden exportar datos de clientes sin verificar derechos de portabilidad.
- Ownership ya decidido: BI/analítica operativa es un módulo de BUSINESS (requerimiento §4 lo agrupa entre los módulos de ese backend, con dashboard ejecutivo e indicadores por tenant); su granularidad exacta de crate interno o separado se rige por ADR-0012 cuando el bounded context exista, sin crear crates ficticios anticipados. (requerimiento §4.6; ADR-0012; `docs/arquitectura-dominios.md`)

---

### 3.13 Marketplace y comercio electrónico (Fase 9)

**RF-77.** PUBLIC debe gestionar el directorio público de establecimientos con búsqueda y filtrado, mostrando solo proyecciones explícitamente autorizadas por cada tenant. (requerimiento §4, §2.1 PUBLIC)

**RF-78.** PUBLIC no debe poseer catálogo operativo privado, inventario ni datos de operación de los establecimientos. (requerimiento §4)

**RF-79.** BUSINESS debe implementar Commerce con carrito, checkout, gestión de pedidos y devoluciones. (requerimiento §4)

**RF-80.** Las comisiones del Marketplace deben ser definidas por PLATFORM y registradas en el ledger de CORE; BUSINESS registra la venta, no la comisión de plataforma. (requerimiento §11)

**RF-81.** La atribución del canal de origen (Marketplace vs directo) debe registrarse por reserva/venta para efectos de comisión y analítica. (requerimiento §4)

#### Reglas y casos límite — sección 3.13

- Un establecimiento que retire su perfil de PUBLIC no pierde sus datos operativos en BUSINESS; solo deja de ser visible en el directorio.
- El BFF público que consume PUBLIC por gRPC es una aplicación independiente de los BFFs de BUSINESS y PLATFORM.

---

### 3.14 Franquicias y expansión (Fase 10)

**RF-82.** BUSINESS debe implementar gestión de franquicias con jerarquías franquiciador/franquiciado, catálogos de servicios centralizados y políticas de precios por franquicia. (requerimiento §4)

**RF-83.** Cada sucursal franquiciada debe mantener caja separada e independiente; las consolidaciones financieras son reportes, no unificación de cajas. (requerimiento §4)

**RF-84.** BUSINESS debe calcular y liquidar regalías de franquicia conforme a las reglas definidas por el franquiciador. (requerimiento §3, §4)

**RF-85.** La arquitectura debe soportar múltiples monedas y múltiples jurisdicciones fiscales desde su diseño, aunque el mercado inicial sea Colombia. (requerimiento §18, §22 Fase 10)

**RF-86.** La internacionalización de interfaces debe soportar múltiples idiomas desde la arquitectura base; Colombia (español) es el idioma y mercado inicial. (requerimiento §13)

#### Reglas y casos límite — sección 3.14

- Las reglas de regalías deben ser auditables y no modificables retroactivamente para períodos ya liquidados.
- INFERRED: La habilitación de nuevos países/monedas puede requerir validación legal por jurisdicción; no se debe habilitar un mercado sin registro en la matriz de cumplimiento PDLM.

---

### 3.15 IA, ecosistema abierto y seguridad centralizada (Fase 11)

**RF-87.** El módulo de IA debe operar sobre consultas autorizadas por el tenant; no puede tener acceso SQL directo a ninguna base de datos. (requerimiento §4)

**RF-88.** Las acciones sensibles iniciadas o sugeridas por el módulo de IA (ej. modificación de precios, envíos masivos) requieren confirmación humana explícita antes de ejecutarse. (requerimiento §4)

**RF-89.** Las predicciones del módulo de IA deben ser trazables: el sistema debe registrar qué modelo, versión y datos de entrada generaron cada predicción usada en decisiones de negocio. (requerimiento §4)

**RF-90.** En Fase 11.4, el sistema debe implementar gestión centralizada de identidades y certificados AWS (Parameter Store, Secrets Manager, Private CA) como capacidad de operación gestionada. (requerimiento §22 Fase 11, ADR-0013)

**RF-91.** La API pública de Fase 7 debe evolucionar en Fase 11 hacia un ecosistema de extensiones con modelo de Marketplace de plugins con scopes, versionado y sandboxing. (requerimiento §4)

#### Reglas y casos límite — sección 3.15

- Los sorteos están desactivados hasta que exista revisión y aprobación legal documentada. (requerimiento §19)
- El módulo de IA no puede acceder a datos de otros tenants bajo ninguna circunstancia, ni siquiera en modo agregado sin anonimización verificada.

---

### 3.16 Dependencias entre fases

Esta sección registra los casos donde una fase necesita una capacidad que solo se construye en una fase posterior. Solo se listan dependencias hacia fases posteriores (no dependencias internas de la misma fase). La columna "qué adelantar" indica el contrato mínimo que la fase receptora puede definir o reservar antes de que la fase proveedora esté lista.

| Fase receptora | Capacidad necesaria | Fase proveedora | Consecuencia si llega sin la dependencia | Qué adelantar en la fase receptora |
| --- | --- | --- | --- | --- |
| **1.5** (reservas) | Perfiles operativos de empleados/profesionales y su disponibilidad en BUSINESS | **Fase 4** (workforce) | El motor de reservas de 1.5 solo valida disponibilidad de recursos físicos (sillas, cabinas). La asignación a un profesional específico con comprobación de turno queda pendiente. (requerimiento §22 Fase 1.5, §9.1) | Definir en 1.5 el contrato gRPC de consulta de disponibilidad de profesional con un campo opcional; el campo vacío indica "cualquier profesional disponible" hasta que Fase 4 lo popule. |
| **1.5** (reservas) | Catálogo de servicios con duración, modalidades y recursos por servicio | **Fase 2** (verticales) | El motor de reservas necesita la duración del servicio para calcular disponibilidad de slot. Sin catálogo real, 1.5 no puede confirmar una reserva de servicio específico. (requerimiento §22 Fase 1.5) | Definir en 1.5 la interfaz de consulta de duración de servicio (gRPC o contrato interno) con un valor de duración fija configurable como placeholder; Fase 2 implementa el catálogo real que resuelve ese contrato. |
| **1.5** (anticipos) | Abstracción de pagos y ledger de CORE operativos | **Fase 1.5** (misma fase, pero RF-99/RF-100 dependen de que el motor de reservas y la abstracción de pagos coexistan) | Sin la abstracción de pagos, el anticipo no puede registrarse en el ledger ni devolverse. El motor de reservas puede implementarse antes, pero la gestión de anticipos requiere la abstracción de pagos en el mismo corte. (RF-99, RF-100, requerimiento §2.1) | Separar la implementación de 1.5 en dos partes: (a) motor de disponibilidad/reservas sin pago, (b) políticas de anticipo y ledger. Parte (b) no se acepta hasta que la abstracción de pagos esté disponible en el mismo corte o en un corte previo dentro de 1.5. |
| **2** (verticales) | Turnos y horarios de empleados para asignación a reservas de vertical | **Fase 4** (workforce) | Los verticales pueden implementar catálogo y servicios, pero la asignación completa a un empleado con turno verificado depende de Fase 4. (requerimiento §3.5, §9.1) | Fase 2 define la interfaz de asignación de profesional como campo opcional en la reserva del vertical; documenta explícitamente que la comprobación de turno queda como deuda técnica hasta Fase 4. |
| **5** (Tenant Portal / onboarding progresivo) | Motor de reservas y catálogo de servicios para configurar disponibilidad desde el onboarding | **Fases 1.5 y 2** | El paso de configuración de servicios y disponibilidad del onboarding no puede completarse sin las APIs de 1.5 y 2. (requerimiento §22 Fase 5) | Fase 5 puede implementar los pasos de onboarding que no dependen de servicios/reservas (identidad, modalidad, perfil) y marcar los pasos de servicios/disponibilidad como "completar más tarde" hasta que 1.5 y 2 estén aceptadas. |
| **5.3** (páginas públicas tenant) | Catálogo de servicios de BUSINESS con campos SEO y estado de publicación | **Fase 2** (verticales) | PUBLIC no puede recibir proyecciones de servicios hasta que BUSINESS tenga el catálogo con slug, metadata SEO y estado de publicación implementados. (requerimiento §22 Fase 5.3) | Fase 5.3 puede implementar la infraestructura de proyección (contrato BUSINESS→PUBLIC, pipeline de publicación) usando un catálogo de prueba; el contenido real llega cuando Fase 2 esté aceptada. |
| **6** (notificaciones de reserva) | Motor de reservas con eventos de transición de estado | **Fase 1.5** | Los recordatorios y confirmaciones requieren que el motor de 1.5 emita eventos de cambio de estado de reserva que el módulo de comunicaciones pueda consumir. (requerimiento §22 Fase 6) | Fase 6 define el consumer del evento de reserva como parte de su diseño; no puede implementarse hasta que 1.5 emita esos eventos. |
| **9** (Marketplace) | Proyecciones de establecimientos/servicios autorizadas en PUBLIC | **Fase 5.3** | El Marketplace se construye sobre proyecciones tenant aceptadas en 5.3; dependencia unidireccional declarada explícitamente. (requerimiento §22 Fase 9) | Fase 9 puede diseñar contratos y UI de búsqueda/filtrado sin proyecciones reales; no despliega contenido público hasta que 5.3 esté aceptada. |
| **9** (pagos anticipados en Marketplace) | Integración real de Wompi (adapter de pagos) | **Fase 7** | Los cobros en Marketplace requieren el adapter de Wompi de Fase 7; Fase 9 no puede activar cobros sin esa integración aceptada. (requerimiento §22 Fase 9, §11) | Fase 9 implementa el flujo de checkout hasta el punto de pago y lo deja bloqueado por feature flag; Fase 7 desbloquea el cobro real. |
| **Toda subfase que consuma configuración AWS, secretos o mTLS** | Certificados step-ca / AWS Private CA, Parameter Store y Secrets Manager configurados | **Cada subfase propietaria; automatización centralizada en Fase 11.4** | Cada subfase que consuma estos recursos aplica ADR-0013 y valida la integración real en ese corte. No se aplaza al 11.4. (ADR-0013, requerimiento §22 Fase 1) | Definir en el diseño de la subfase qué parámetros/secretos/certificados necesita antes de implementar; provisionar las identidades mínimas necesarias y probarlas antes de aceptar la subfase. |

---

## 4. Reglas de negocio transversales y casos límite

### 4.1 Multi-tenancy y aislamiento

- El `tenant_id` siempre proviene del contexto autenticado de CORE; cualquier `tenant_id` recibido del frontend se ignora o rechaza. (requerimiento §15)
- RLS en PostgreSQL es la última línea de defensa de aislamiento; los controles de aplicación no la reemplazan. (requerimiento §15, ADR-0001)
- Un empleado de un tenant no puede acceder a datos de otro tenant aunque use la misma instancia del sistema. (requerimiento §15)
- Los schemas de PostgreSQL por backend son la frontera de ownership; ningún módulo ejecuta JOINs SQL sobre tablas de otro backend. (ADR-0001)

### 4.2 Integridad financiera

- El ledger de CORE es inmutable: solo se permiten asientos de corrección con referencia al asiento original, nunca modificaciones. (requerimiento §11)
- Idempotencia obligatoria: toda operación financiera debe tener un `idempotency_key` verificado antes de registrar en el ledger. (requerimiento §11, §16)
- Los anticipos (depósitos de reserva) deben distinguirse contablemente de los pagos finales; su devolución sigue reglas de cancelación configuradas por tenant. (requerimiento §2.1)

### 4.3 Privacidad y datos personales

- Colombia es la jurisdicción inicial; la arquitectura debe soportar extensión a otras jurisdicciones sin rediseño estructural. (requerimiento §18)
- El consentimiento para fotografías, datos de salud y marketing es explícito, granular, registrable y revocable. (requerimiento §3, §4, §18)
- Los datos personales deben soportar portabilidad (exportación por solicitud del titular) y eliminación (derecho al olvido), con excepción de registros contables sujetos a retención legal. (requerimiento §18)
- La revisión jurídica profesional de políticas de privacidad está pendiente; hasta su aprobación, el aviso correspondiente debe ser visible en las interfaces. (requerimiento §18)

### 4.4 Eventos y comunicación entre backends

- gRPC se usa exclusivamente para consultas/comandos síncronos que necesitan respuesta inmediata. (requerimiento §13, AGENTS.md)
- Outbox + NATS JetStream se usa para distribuir hechos ya persistidos que requieren procesamiento asíncrono, durable, con reintento y replay. (requerimiento §13, ENSAMBRIA_Transactional_Outbox_Inbox.md)
- NATS Core se usa únicamente para fan-out efímero entre réplicas (realtime); no es un sustituto de JetStream para durabilidad. (requerimiento §13)
- Redis se usa exclusivamente para caché con TTL; no se usa como almacén primario ni como bus de mensajes. (requerimiento §13)
- Los eventos nunca se usan como RPC; los RPC síncronos no sustituyen entrega durable. (requerimiento §13)

### 4.5 Seguridad y secretos

- Ningún secreto, token, credencial, SecretID de Vault ni certificado privado puede existir en el repositorio, archivos de ejemplo, logs, trazas ni respuestas de API. (requerimiento §15, ADR-0013)
- Los workloads obtienen secretos en arranque y renovación controlada mediante AWS Secrets Manager / Parameter Store; no por petición HTTP ad-hoc. (ADR-0013)
- El rate limiting y la protección contra abuso son obligatorios en todos los endpoints expuestos externamente. (requerimiento §15)

### 4.6 Errores y observabilidad

- Todos los errores deben ser tipados, diagnosticables y contener: clase/código estable, componente, operación, dependencia y `correlation_id`/`trace_id`. (requerimiento §17, AGENTS.md)
- El cliente nunca recibe SQL, stack traces ni secretos en respuestas de error. (AGENTS.md)
- El log de status HTTP/gRPC no sustituye los eventos de diagnóstico de cada frontera; cada capa registra inicio, llamada a dependencia, fallo clasificado y respuesta final. (AGENTS.md)

---

## 5. Requisitos no funcionales

Los valores numéricos marcados con `[PROPUESTO]` son propuestas para aprobación; no son compromisos de implementación hasta que el propietario los confirme.

**RNF-01.** El sistema debe garantizar aislamiento de datos entre tenants en todo momento; cualquier consulta que devuelva datos de un tenant distinto al del contexto autenticado se trata como defecto crítico de severidad bloqueante. (requerimiento §15, §16)

**RNF-02.** Las transacciones financieras deben ser idempotentes: registrar dos veces la misma operación con el mismo `idempotency_key` debe producir exactamente un asiento en el ledger; el segundo intento retorna el resultado del primero sin efectos adicionales. (requerimiento §11, §16)

**RNF-03.** El tiempo de respuesta p95 de las operaciones síncronas de reserva (consulta de disponibilidad, confirmación) debe ser `≤ 500 ms` bajo carga sostenida, medido con k6 a 50 VUs durante 2 minutos. `[PROPUESTO — pendiente aprobación]` (requerimiento §1, §16)

> **Nota de unificación RNF-03/04/13:** los tres RNF hablan de latencia en endpoints críticos. Para evitar contradicción se adopta un único umbral de referencia: **p95 ≤ 500 ms** para operaciones de reserva en condiciones de carga sostenida (50 VUs / 2 min con k6). RNF-04 usa ese umbral para el SLI de staging. RNF-13 usa ese umbral como threshold de k6. Los tres valores están marcados `[PROPUESTO]` y deben calibrarse con el baseline real del primer despliegue funcional en staging.

**RNF-04.** El sistema debe exponer métricas de observabilidad desde el primer corte ejecutable de Fase 1 con los siguientes SLI objetivo en staging: disponibilidad del servicio `≥ 99,5 %`, latencia p95 de endpoints críticos `≤ 500 ms` (ver nota RNF-03/04/13), tasa de error de operaciones normales `< 0,1 %`. `[PROPUESTO — pendiente aprobación; los valores de producción se calibran con baseline real]` (requerimiento §17)

**RNF-05.** La rotación de un secreto o certificado mTLS no debe provocar downtime; el tiempo máximo de degradación observable durante una rotación es `< 30 s` con solapamiento de versiones. `[PROPUESTO — pendiente aprobación]` (requerimiento §15, ADR-0013)

**RNF-06.** La arquitectura debe soportar al menos `2` réplicas activas de cada backend sin estado compartido en memoria local; el failover entre réplicas no debe requerir intervención manual ni perder operaciones en curso. `[PROPUESTO — el número mínimo de réplicas; la fuente dice "múltiples" sin valor concreto]` (requerimiento §13, §16)

**RNF-07.** Cada backend debe poder desplegarse de forma independiente sin reiniciar los demás; el tiempo de despliegue continuo (zero-downtime deploy) de un backend en staging debe ser `< 2 min` desde el push hasta el health check verde. `[PROPUESTO — pendiente aprobación]` (requerimiento §13, ADR-0003, ADR-0004)

**RNF-08.** Las migraciones de base de datos deben ser aplicables sin bloquear operaciones en producción más de `5 s` por tabla; cualquier migración que requiera un lock de tabla completo más largo debe revisarse y justificarse antes de integrarse. `[PROPUESTO — pendiente aprobación]` (requerimiento §16, ADR-0001)

**RNF-09.** El código Rust debe compilar sin warnings (`cargo clippy -- -D warnings`) y superar formato (`cargo fmt --check`) con cero supresiones introducidas para ocultar diagnósticos; TypeScript debe pasar `tsc --noEmit` y `eslint` con cero errores. (requerimiento §19, AGENTS.md)

**RNF-10.** Las páginas públicas de tenants y fichas de servicios deben obtener puntuación `≥ 90` en Lighthouse para Performance, Accessibility y SEO, y superar la validación de datos estructurados de Google Rich Results Test. `[PROPUESTO — pendiente aprobación]` (requerimiento §13, ENSAMBRIA_Website_Launch_SEO_Performance_Accessibility.md)

**RNF-11.** Las interfaces deben superar la auditoría automática de accesibilidad de axe-core con cero violaciones de nivel WCAG 2.1 AA; los problemas de nivel AAA no son bloqueantes pero se registran. `[PROPUESTO — pendiente aprobación]` (ENSAMBRIA_frontend_security_accessibility_ux_ui_performance_observability_rules.md)

**RNF-12.** El sistema debe soportar español, inglés y portugués desde la arquitectura base; estos tres idiomas están en la fuente como "idiomas iniciales previstos". El criterio de verificación — el `100 %` de los textos visibles al usuario pasan por el sistema de i18n sin strings hardcodeados — es una métrica de implementación. `[PROPUESTO — el 100 % como umbral de verificación; la fuente no establece un porcentaje]` (requerimiento §14)

**RNF-13.** Las pruebas de carga con k6 sobre endpoints críticos (reservas, autenticación, pagos) deben ejecutarse antes del cierre de cada fase que los introduzca, usando thresholds mínimos: tasa de error `< 1 %` y latencia p95 `≤ 500 ms` (ver nota RNF-03/04/13) a 50 VUs sostenidos durante 2 minutos. `[PROPUESTO — pendiente aprobación; los parámetros finales se aprueban por subfase]` (ENSAMBRIA_k6_performance_load_stress_and_capacity_testing_rules.md)

**RNF-14.** Cada fase debe contar con trazabilidad completa REQUISITO → CASO → PRUEBA → CI → EVIDENCIA; una fase no puede declararse cerrada si falta evidencia ejecutada para cualquier criterio requerido. (requerimiento §21, §23, AGENTS.md)

**RNF-15.** El sistema debe recuperarse de un fallo de conectividad con Redis o NATS en `≤ 10 s` (backoff acotado con jitter) y retomar operaciones sin intervención manual; el fallo del exportador de observabilidad no debe bloquear operaciones de negocio. `[PROPUESTO — pendiente aprobación]` (ENSAMBRIA_Transactional_Outbox_Inbox.md, AGENTS.md)

---

## 6. Fuera de alcance

Los siguientes ítems están explícitamente excluidos según las fuentes:

1. **Verticales industriales futuras** (Automotive, Veterinary, etc.): horizonte estratégico, no parte del producto actual. (requerimiento §1)
2. **Sorteos y promociones tipo lotería**: desactivados hasta revisión y aprobación legal documentada. (requerimiento §19)
3. **Alta manual de tenants, operadores o clientes finales desde PLATFORM**: no provista en ninguna fase. (requerimiento §5)
4. **Acceso SQL directo al tenant** desde BI, IA o cualquier módulo. (requerimiento §4)
5. **Lambda@Edge**: excluido explícitamente del stack. (AGENTS.md aws-agent-toolkit)
6. **CloudFormation StackSets ni despliegues multi-región**: arquitectura de región única. (AGENTS.md aws-agent-toolkit)
7. **Replicación cross-region de DynamoDB/S3/RDS**: no aplica. (AGENTS.md aws-agent-toolkit)
8. **Ledgers paralelos en BUSINESS o PLATFORM**: el único ledger financiero es el de CORE. (requerimiento §11)
9. **Acceso directo de frontends a gRPC, NATS, PostgreSQL o repositorios internos**: toda comunicación pasa por BFF. (requerimiento §13, ADR-0006)
10. **Mocks, stubs o fixtures prefabricados en pruebas de integración/aceptación**: las pruebas deben ejecutar adapters reales contra infraestructura aislada. (AGENTS.md)
11. **JOINs SQL cruzados entre backends**: la única integración válida es gRPC síncrono o JetStream asíncrono. (ADR-0001, ADR-0012)
12. **Reventa de Factus sin validación contractual previa**: bloqueado hasta acuerdo documentado. (ADR-0009)
13. **Datos de salud clínicos sin aprobación previa**: el diagnóstico capilar y fotografías de evolución requieren aprobación explícita. (requerimiento §3)
14. **Consola global de PLATFORM como interfaz completa antes de Fase 5**. (requerimiento §22)
15. **Billing/facturas SaaS con Factus antes de Fase 7**. (requerimiento §22)

---

## 7. Decisiones de producto resueltas y trazabilidad de implementación

Las preguntas abiertas originales (Q-01 a Q-07) se resolvieron contra la documentación normativa, los ADR, las migraciones SQL y el código presente en `main`. Ninguna requiere una decisión nueva del propietario; quedan registradas aquí con su fuente para que el PRD no vuelva a plantearlas.

| Ítem original | Resolución con fuente |
| --- | --- |
| **Roles y permisos base** (era Q-01) | Modelo ya definido e implementado en schema: catálogo cerrado de permisos en `core_tenancy.permissions` (`tenant.read`, `tenant.manage`, `membership.read`, `membership.manage`, `organization.manage`, `branch.manage`, `product.association.read`), roles por tenant en `core_tenancy.tenant_roles` con `is_system`, asignación acotada por scope en `membership_role_assignments` y evaluación por `core_tenancy.has_permission` con validación de membresía activa y contexto transaccional. Actores semánticos (titular, representante, administrador, miembro) definidos en la matriz de dominios CORE. Ver detalle en §3.2. (migraciones `20261122000001` y `20261122000004`; `docs/arquitectura-dominios.md`; requerimiento §2.2) |
| **Reglas de cancelación de reservas** (era Q-02) | BUSINESS posee la regla comercial del servicio y las políticas configurables de confirmación/cancelación/sobrecupo por tenant; CORE posee las transiciones autorizadas de la reserva, valida la política vigente en cada transición y registra los efectos financieros. Los valores concretos son configuración del tenant. Ver §3.5. (requerimiento §2.2) |
| **Crate PUBLIC** (era Q-03) | No se crean crates ficticios; PUBLIC se materializa cuando exista su primer comportamiento propietario, que es la proyección base de 5.3 (Marketplace/Discovery llegan en 9 sobre esa proyección). Ver §3.1. (`docs/arquitectura-dominios.md`; requerimiento §22 Fases 5.3/9) |
| **Mecanismo de activación de módulos verticales** (era Q-04) | La activación/desactivación se valida en backend mediante la evaluación runtime de entitlements de CORE; no existe ni se requiere un mecanismo de plugins separado. Ver §3.6. (requerimiento §2.1) |
| **Autenticación del Tenant Portal** (era Q-05) | Patrón BFF con sesiones por cookies seguras (`httpOnly`, `Secure`, `SameSite`) y defensas CSRF; sin tokens en URL ni sesión compartida entre apps/audiencias. Ver §3.9. (`ENSAMBRIA_frontend_security_accessibility_ux_ui_performance_observability_rules.md`; `ENSAMBRIA_reglas-estrictas-de-arquitectura-monolito-modular.md`) |
| **Ownership del módulo BI** (era Q-06) | BI/analítica operativa es módulo de BUSINESS; la granularidad de crate interno o separado se decide por ADR-0012 cuando exista el bounded context, sin crates anticipados. Ver §3.12. (requerimiento §4.6; ADR-0012) |
| **Política de dead-letter del Outbox** (era Q-07) | Ya implementada: reintentos con backoff exponencial y jitter por evento hasta `MAX_ATTEMPTS = 12`; agotados los intentos el evento pasa a `quarantined` (fila persistida, nunca descartada), con métricas de intentos/cuarentena, alertas mínimas por eventos en cuarentena y reposición solo por replay autorizado. Ver §3.3. (`outbox_relay.rs`; migración `20261122000011`; `ENSAMBRIA_Transactional_Outbox_Inbox.md`) |

### Trazabilidad de implementación de RF-101

RF-101 (ver §3.2) sigue siendo un requisito obligatorio de producto; su texto normativo no cambia. Su implementación ya está integrada en `main` mediante [PR #90](https://github.com/programadorkevinsvega-sys/ENSAMBRIA/pull/90), merge commit `b868177ffd313eb9a9cc1705ed4804f70982a4b5`. El cambio incorpora la plantilla versionada `tenant_owner`, la membresía activa del creador y la asignación con scope `tenant` dentro de la transacción de alta.

La ejecución `postgres-integration` del PR #90 pasó en PostgreSQL real ([run 50961786053](https://github.com/programadorkevinsvega-sys/ENSAMBRIA/actions/runs/50961786053)). Además, la E2E manual de DEV (`vm-ovh`) pasó el 2026-12-30 con Resend y una identidad activa/verificada por CORE gRPC; la misma identidad creó un tenant con el bootstrap RF-101 y su evento Outbox. `F1.2-RF101-C3` está VERIFICADO. El release desplegado fue `f2d6e1f5dfa0288afa4bcdfec21be75f14661e7f`, deploy [run 52702936162](https://github.com/programadorkevinsvega-sys/ENSAMBRIA/actions/runs/52702936162), verificado por [run 52878831902](https://github.com/programadorkevinsvega-sys/ENSAMBRIA/actions/runs/52878831902). La evidencia e identificadores están en [`docs/evidencia-dev-identidad-rf101-2026-12-30.md`](evidencia-dev-identidad-rf101-2026-12-30.md). Esta E2E consume los tokens dentro del runner y no verifica por sí sola la apertura de los enlaces en un navegador. La corrección implementó páginas GET/POST de verificación y recuperación, el origen `https://auth-dev.vegtrixgroup.com`, el proxy Nginx limitado a loopback `127.0.0.1:8088` detrás de Cloudflare Tunnel y el script first-party que retira el token del historial. El TLS público termina en Cloudflare; no se requiere Certbot ni apertura pública de 80/443. B-08 quedó RESUELTO en DEV el 2026-12-31: las rutas y métodos no autorizados devolvieron 404/403, el rate limiting produjo HTTP 429 y la limpieza del token en URL e historial se comprobó en Brave para ambas páginas. La E2E también completó el click-through público de verificación y recuperación. La evidencia de los recorridos y controles está en [`docs/evidencia-dev-business-http-auth-2026-12-31.md`](evidencia-dev-business-http-auth-2026-12-31.md). Esto no equivale a la aceptación integral de la subfase 1.2: la matriz completa de identidad, autenticación, sesiones, recuperación, MFA, tenancy y RLS/RBAC sigue pendiente; F1.2-AUTH-C9 permanece IMPLEMENTADO hasta adjuntar la inspección efectiva de `access_log off` y el SHA del release DEV activo.
