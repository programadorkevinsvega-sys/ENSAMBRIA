# ADR-0001: Base PostgreSQL compartida y aislamiento de datos

- **Estado:** diseño aceptado expresamente por el propietario el 2026-11-11; implementación futura
- **Fecha:** 2026-11-10
- **Ámbito:** CORE, BUSINESS, PLATFORM, PUBLIC y sus workers
- **Requisito:** Fase 0; §§14–16 y 21 de [docs/requerimiento.md](../requerimiento.md)
- **Fuentes normativas:** [contrato arquitectónico](../../ARCHITECTURE_RULES.md), [reglas de pooling PostgreSQL](../rules/ENSAMBRIA_Connection_Pooling_PostgreSQL.md)

## Contexto

El producto requiere una única base PostgreSQL compartida por los cuatro backends. La guía de pooling y el contrato arquitectónico precisan que se comparten la base y la infraestructura de conexiones, no la autoridad sobre los datos ni los permisos. A la fecha de esta propuesta no hay base desplegada, schemas, migraciones, roles de aplicación ni pruebas de aislamiento ejecutadas.

Esta decisión debe definir además cómo se aíslan las filas multi-tenant, qué backend/módulo posee cada schema, qué identidades pueden usarlos y dónde Row-Level Security (RLS) es obligatorio. Una base común sin límites verificables aumenta el impacto potencial de un error de consulta, una credencial sobredimensionada o un contexto tenant residual en una conexión reutilizada.

## Decisión arquitectónica

### Topología y ownership

1. Los cuatro backends usarán una única base de datos PostgreSQL compartida; no bases separadas por backend o módulo ni bases lógicas distintas solo por compartir un clúster.
2. Cada backend/módulo es dueño de sus schemas, tablas, secuencias, vistas, funciones y migraciones conforme al mapa de ownership. El backend propietario mantiene sus contratos de acceso. Ningún backend consulta o modifica tablas de otro backend ni realiza joins SQL entre dominios.
3. Las proyecciones de PUBLIC son datos propios de PUBLIC, minimizados y publicados mediante contrato por el owner del dato fuente. Una ficha pública no autoriza a PUBLIC a leer la tabla privada de BUSINESS.
4. Compartir base, host, pool de infraestructura o herramienta de migraciones no transfiere ownership ni otorga permisos.
5. Cada módulo propietario de datos mantiene un pool PostgreSQL acotado y un usuario runtime propio, incluso cuando comparte proceso con otros módulos. Cada worker independiente mantiene su pool/identidad según el ownership que procesa. No se crean pools por petición o tenant.

### Aislamiento multi-tenant y autorización

1. CORE es autoridad de identidad, tenant, membresías y contexto de seguridad. Cada backend dueño valida actor, tenant, sucursal y permisos en cada operación. Un UUID, `tenant_id`, header o parámetro del cliente nunca concede acceso.
2. Toda fila persistida que pertenezca a un tenant debe incluir el identificador canónico del tenant y mantenerlo en índices/constraints de unicidad y referencias. Las referencias entre filas tenant-scoped deben validar el mismo tenant, por ejemplo mediante claves foráneas compuestas que incluyan `tenant_id`; un ID válido de otro tenant no puede enlazarse accidentalmente.
3. Las consultas y mutaciones se ejecutan con contexto tenant derivado de una identidad verificada. La infraestructura lo establece transaccionalmente con alcance local (`SET LOCAL` o mecanismo equivalente revisado) antes de acceder a filas protegidas. Nunca se conserva un tenant en el estado de sesión de una conexión pooled; commit, rollback, cancelación y errores no pueden filtrar contexto a la siguiente operación.
4. La autorización del caso de uso y RLS son capas complementarias. RLS no reemplaza autenticación, membresía, autorización por acción/sucursal, validación de referencias ni seguridad de las consultas.
5. Trabajos administrativos o workers que deban abarcar varios tenants reciben identidad de workload, finalidad, scope, privilegios y concurrencia explícitos, mínimos y auditables. No reutilizan una credencial de superusuario ni se presentan como una solicitud de usuario con acceso global.

### Cuándo RLS es obligatorio

RLS es obligatorio en cada tabla con filas tenant-scoped, en todos los backends y módulos que las almacenen, incluidos los datos derivados no públicos, tablas de relación, índices persistidos, proyecciones privadas, estados de trabajo y tablas de integración que contengan información por tenant. Debe proteger lectura y escritura; las políticas de `SELECT`/`DELETE` usan predicados de fila y las de `INSERT`/`UPDATE` validan el tenant tanto con `USING` como con `WITH CHECK`, según corresponda. La política predeterminada es denegar cuando falta contexto o permiso.

Las tablas de catálogos globales que no representan datos ni relaciones de tenant pueden quedar fuera de RLS solo con una justificación concreta, owner y evidencia previa en el catálogo de datos. Una proyección que sea públicamente visible sigue requiriendo control explícito de publicación y de sus filas; la excepción “público” no habilita consultar el origen privado ni exponer borradores, retirados o datos personales.

Cada tabla con filas tenant-scoped debe habilitar y aplicar RLS. El diseño recomienda `FORCE ROW LEVEL SECURITY` como defensa adicional para que también se aplique al owner de la tabla; confirmar su uso por tabla al implementar no reabre ni debilita la obligación de RLS para todo dato tenant-scoped. Las cuentas de runtime no son superuser, no tienen `BYPASSRLS`, no son propietarias de tablas y no pueden asumir roles de migración. El owner de schema/migración es una identidad separada, no usada por la aplicación. Cualquier excepción a RLS requiere necesidad concreta, mitigación, owner y aprobación previa.

RLS se considera defensa en profundidad: PostgreSQL no autentica por sí mismo la membresía de producto a partir de un GUC que la aplicación establece. Por ello, el contexto solo puede establecerlo la capa de infraestructura después de autorización; las consultas son parametrizadas; no se ejecuta SQL arbitrario controlado por usuarios; y los casos de uso vuelven a validar el alcance autorizado. Un compromiso que permita ejecutar SQL arbitrario con la identidad de runtime puede intentar cambiar variables de contexto y debe tratarse como riesgo residual, no como una garantía que RLS elimine por sí sola.

### Ownership de schemas y separación de credenciales

- Un rol propietario `NOLOGIN` por schema/módulo mantiene ownership de objetos y migraciones. Las cuentas de migración son distintas de las de runtime, limitadas al schema propietario, usadas de forma coordinada y nunca configuradas en una aplicación.
- Cada módulo y workload usa un usuario PostgreSQL distinto por entorno. El propietario permite que la contraseña coincida entre usuarios, pero los nombres de usuario/roles y sus grants permanecen separados; no se comparte una identidad SQL ni se amplían permisos por compartir contraseña. No se comparten contraseñas entre entornos. Los grants de runtime se limitan al schema/objetos de su módulo; no se concede `CREATE`, `ALTER`, `DROP`, ownership, `BYPASSRLS` ni superusuario a roles de aplicación.
- Workers usan identidades propias con acceso acotado a las tablas/operaciones que requieren. Los relays pueden recibir acceso de lectura/actualización limitado al Outbox y no a las tablas de dominio de otros backends.
- Las credenciales y grants por backend/dominio se inventarían antes de implementar. La decisión no define proveedor, región, versión de PostgreSQL, número de réplicas, valores de pool ni instalación de PgBouncer.

### Pool y fronteras de acceso

Cada módulo propietario usa un pool creado con su usuario runtime exclusivo. El pool no tiene grants sobre schemas de otros módulos. Una contraseña coincidente no cambia la identidad PostgreSQL ni los grants vinculados al usuario. La inyección del pool permite reutilizar mecanismos técnicos, pero no compartir conexiones entre módulos con distintos permisos.

## Pruebas negativas de aceptación requeridas

La decisión no se considera implementada hasta que pruebas automatizadas contra PostgreSQL real, con los mismos roles no privilegiados del runtime, demuestren:

1. Tenant A no puede leer, insertar, modificar ni eliminar filas de Tenant B; el contexto ausente, inválido o revocado deniega por defecto.
2. Un usuario con membresía en varios tenants solo opera sobre el tenant/sucursal explícitamente autorizado para esa petición.
3. IDs válidos de otra organización/sucursal/tenant no permiten acceso, asociación de claves foráneas, cambio de estado ni efectos parciales.
4. `UPDATE` no puede cambiar una fila protegida al tenant de otro scope; `INSERT` con tenant falsificado falla.
5. RLS también se aplica al owner mediante `FORCE`; las credenciales de runtime no son superuser, no tienen `BYPASSRLS` y no pueden asumir el rol dueño/migración.
6. El rol de CORE no puede leer/escribir schemas de BUSINESS, PLATFORM o PUBLIC, y viceversa. Los permisos del worker/relay no exceden su Outbox/Inbox y tarea autorizada.
7. El acceso a schema de otro dominio falla con `permission denied`; no existen consultas/join cruzados en repositorios o contratos.
8. Reusar una conexión tras commit, rollback, cancelación, timeout o error no conserva contexto; una petición posterior de Tenant B no observa ni modifica datos de Tenant A.
9. La proyección pública expone solo filas publicadas y campos permitidos, nunca datos fuente privados, drafts o contenido retirado.
10. Tests de API/gRPC verifican que sesión ausente/expirada, rol insuficiente, membresía revocada, scope ajeno y carrera concurrente no produzcan efectos parciales. Los datos de prueba se crean y eliminan por flujos reales en infraestructura aislada, no por fixtures prefabricados.

## Alternativas consideradas

1. Una base distinta por backend/módulo: descartada para el diseño solicitado; contradice el requisito de una base compartida.
2. Compartir solo un clúster con bases separadas: descartada; no satisface la definición de base única.
3. Base única, schemas y roles por owner, RLS obligatoria en cada tabla tenant-scoped y autorización en el owner: arquitectura requerida por el producto.
4. Un rol/pool SQL compartido por backend: descartado; no puede demostrar que PostgreSQL deniegue acceso entre módulos co-residentes, requisito de ownership por rol/schema.
5. Filtrar por `tenant_id` únicamente en la aplicación: insuficiente; no ofrece defensa ante una consulta omitida y contradice la exigencia de RLS.

## Consecuencias y riesgos

- La base física común crea un dominio compartido de capacidad y disponibilidad; conexiones, réplicas máximas, workers y margen deben dimensionarse globalmente conforme a la guía de pooling y con valores medidos.
- Un error en roles, migraciones o políticas puede ampliar impacto. Se requieren tests negativos con privilegios reales, migraciones versionadas y revisión de cada nueva tabla/columna tenant-scoped.
- RLS puede bloquear datos legítimos si falta contexto; debe fallar cerrado y diagnosticar el error sin filtrar PII.
- RLS no protege ante superuser, `BYPASSRLS`, un owner sin `FORCE`, credenciales de migración expuestas o ejecución SQL arbitraria; esos roles se excluyen del runtime y se revisa el riesgo residual.
- Cada pool mantiene el presupuesto de su módulo y el total se suma globalmente por réplicas, módulos y workers. Las contraseñas coincidentes no sustituyen la identidad/grants exclusivos por módulo.
- Backups, restauración, HA, RPO/RTO y plan de contingencia quedan para diseño operacional; no se afirman ni implementan aquí.

## Ratificación y aspectos pendientes

El requerimiento determina la base física compartida, ownership separado, pools/usuarios por módulo propietario, RLS en tablas tenant-scoped y contexto de seguridad transaccional. La aclaración del propietario permite coincidir la contraseña entre usuarios de módulo, manteniendo usernames/roles y grants exclusivos. Los documentos de pooling y topología deben mantenerse alineados con esta decisión.

El propietario aceptó expresamente este diseño documental el 2026-11-11. La aceptación confirma coherencia con el requerimiento; no habilita otra topología, runtime ni una excepción a RLS. No hay excepciones solicitadas. Antes de la implementación, cada backend deberá completar su inventario de schemas, roles, grants, parámetros del pool y casos reales de RLS. Cualquier excepción futura —por ejemplo, una tabla sin alcance tenant o una política distinta de `FORCE ROW LEVEL SECURITY`— requiere justificación concreta, owner y aprobación previa conforme a las fuentes normativas. El dimensionamiento requiere datos del entorno y no es una decisión arquitectónica alternativa.

En la fecha de aprobación de esta ADR todavía no existían PostgreSQL runtime ni pruebas reales ejecutadas. La evidencia de implementación y validación posterior debe registrarse en CI sobre el SHA exacto; este estado histórico no equivale a una aceptación actual.

## Enmienda aprobada — identidad y pool por módulo (2026-12-28)

El propietario confirmó que cada módulo debe conservar un username/rol PostgreSQL exclusivo, grants limitados a su schema y su propio pool SQLx, incluso si módulos viven en el mismo proceso de backend. Se permite que la contraseña coincida entre usuarios de módulos; la identidad y autorización SQL dependen del username/rol y sus grants. No se comparte usuario, pool, grants, contraseña entre entornos ni credenciales del migrador/worker. La guía de pooling, el requerimiento, el contrato arquitectónico y los inventarios deben reflejar esta topología. El presupuesto de conexiones suma pools por módulo, réplicas y workers; sus valores requieren capacidad medida y no quedan aprobados por esta enmienda.

## Referencias

- [Requerimiento ENSAMBRIA](../requerimiento.md)
- [Contrato de arquitectura](../../ARCHITECTURE_RULES.md)
- [Guía de pooling PostgreSQL](../rules/ENSAMBRIA_Connection_Pooling_PostgreSQL.md)
- [Registro de Fase 0](../registro-fase-0-descubrimiento-arquitectura.md)


## Enmienda normativa — enforcement por roles PostgreSQL (ADR-0012)

El ownership de datos se impone en PostgreSQL, no solo por convenciones o análisis estático. Cada módulo propietario dispone de rol runtime mínimo y grants únicamente sobre su schema/objetos autorizados. Roles de migración/DDL y setup de pruebas son distintos y no se usan para ejecutar workloads. Workers y tests funcionales se conectan con el mismo rol runtime restringido del módulo propietario. Se revocan grants heredados de PUBLIC y se revisan memberships, secuencias, vistas, funciones, procedimientos y privilegios por defecto.

La suite PostgreSQL debe demostrar denegación real de SELECT/DML/uso de objetos ajenos, incluyendo secuencias, vistas y funciones pertinentes. RLS sigue aplicando donde corresponde para aislamiento tenant y no sustituye ownership por rol/schema. El análisis estático SQL es una segunda capa de consistencia del inventario. No se permiten joins, FKs ni transacciones entre bounded contexts. Véase [ADR-0012](ADR-0012-fronteras-modulares-y-cumplimiento-arquitectonico.md) y la [regla especializada](../rules/ENSAMBRIA_Modular_Boundaries_and_Architecture_Compliance.md).
