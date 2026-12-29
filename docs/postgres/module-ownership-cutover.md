# PostgreSQL desde cero: propiedad modular y bootstrap reproducible

**Decisión:** ADR-0012 y confirmaciones del propietario del 2026-11-24 y 2026-12-28.
**Estado al 2026-12-29:** ownership, inventario y pruebas de aislamiento verificados para el conjunto de módulos/migraciones implementado en los SHAs de evidencia indicados en §7. El procedimiento no autoriza ni ejecuta traslado de datos históricos, cutover ni modificación de bases persistentes.
**Alcance:** crear una base nueva y vacía. No existe cutover de datos históricos.

Este documento sustituye cualquier procedimiento anterior de traslado, reconciliación, comparación de hashes o rollback de registros históricos. La base anterior fue eliminada por el propietario. No se deben inventar mecanismos para recuperar o reconciliar datos que ya no existen.

## 1. Propietarios canónicos

La única fuente de verdad para la asignación de tablas es `architecture/data-ownership.yaml`. Los bounded contexts implementados y sus identidades destino son:

| Bounded context | Backend | Schema | Rol propietario | Rol runtime |
| --- | --- | --- | --- | --- |
| identity-authentication | CORE | `core_identity_auth` | `core_identity_auth_schema_owner` | `core_identity_auth_runtime` |
| tenancy-membership-organization-branch-product | CORE | `core_tenancy` | `core_tenancy_schema_owner` | `core_tenancy_runtime` |
| establishment-catalog-verticals | BUSINESS | `business_establishment_catalog` | `business_establishment_catalog_schema_owner` | `business_establishment_catalog_runtime` |
| product-catalog-configuration | PLATFORM | `platform_product_catalog` | `platform_product_catalog_schema_owner` | `platform_product_catalog_runtime` |
| commercial-account-onboarding | PLATFORM | `platform_tenant_onboarding` | `platform_tenant_onboarding_schema_owner` | `platform_tenant_onboarding_runtime` |
| commercial-policies-monetization | PLATFORM | `platform_commercial_policies` | `platform_commercial_policies_schema_owner` | `platform_commercial_policies_runtime` |
| saas-subscriptions | PLATFORM | `platform_saas_subscriptions` | `platform_saas_subscriptions_schema_owner` | `platform_saas_subscriptions_runtime` |

No se permite doble propiedad, FK entre propietarios, consultas SQL a tablas privadas ajenas, vistas puente, funciones SECURITY DEFINER para ocultar acceso, triggers puente ni transacciones PostgreSQL entre propietarios. Las referencias entre módulos son IDs opacos y se resuelven mediante contratos públicos autorizados.

## 2. Identidades y privilegios

Cada módulo tendrá un rol propietario NOLOGIN, un rol runtime LOGIN con un pool propio, NOINHERIT, NOSUPERUSER, NOCREATEDB, NOCREATEROLE y NOBYPASSRLS. Los roles propietarios no son credenciales de aplicación. Los usernames son exclusivos por módulo; las contraseñas pueden coincidir entre usuarios de módulos, pero eso no comparte identidad ni grants. No se comparten contraseñas entre entornos ni con migradores/workers.

El migrador es una identidad separada. `core_migrator` puede recibir membresía explícita en los roles propietarios únicamente para ejecutar migraciones controladas mediante `SET ROLE`; ningún runtime ni worker puede asumir roles propietarios o migradores. La configuración debe eliminar membresías heredadas o grants previos que contradigan esta política y comprobarlos en CI.

Las credenciales LOGIN se provisionan fuera del repositorio y del historial de CI. Ninguna contraseña se almacena en SQL, YAML, documentación, variables versionadas ni logs.

Los permisos de runtime se conceden explícitamente y solo sobre los objetos del propietario correspondiente. PUBLIC no recibe acceso indebido. El runtime no recibe CREATE en schemas ni privilegios DDL. Los permisos de conexión a la base se evalúan y conceden explícitamente conforme al modelo de ejecución, sin confundir CONNECT con permisos sobre objetos.

## 3. Bootstrap desde base vacía

El procedimiento reproducible deberá ejecutar, en este orden:

1. Crear la base vacía y las identidades administrativas/migradoras mediante el mecanismo operativo autorizado.
2. Ejecutar `backend/core/deployment/provision-module-ownership.sql` con la identidad administrativa de bootstrap.
3. Verificar todos los roles declarados, sus flags, membresías, schemas y ACLs antes de aplicar migraciones.
4. Ejecutar las migraciones de cada módulo con el migrador autorizado y `SET ROLE` al propietario correspondiente.
5. Crear tablas, secuencias, índices, constraints, vistas, funciones, triggers y políticas RLS dentro del schema de su propietario.
6. Aplicar grants runtime mínimos y explícitos para tablas, secuencias y funciones requeridas.
7. Ejecutar pruebas positivas y negativas conectándose como cada identidad runtime real.
8. Repetir el bootstrap completo en una segunda base vacía y comprobar que el resultado es reproducible.

Las migraciones no pueden depender de superusuario, crear objetos en schemas ajenos, consultar datos privados de otro módulo ni conceder privilegios de migración al runtime. La idempotencia se exige donde la herramienta y el diseño la permitan; no se debe ocultar una migración no repetible envolviéndola en comprobaciones que ignoren fallos.

## 4. Inventario de objetos y validación

`architecture/data-ownership.yaml` es el inventario canónico. Debe enumerar, por módulo, todos los objetos persistentes y sus atributos de propiedad: tablas, particiones, secuencias, vistas/materialized views, funciones/procedimientos, triggers, tipos, policies RLS y grants relevantes. Índices y constraints deben verificarse asociados a su tabla propietaria.

CI debe comparar el inventario con los catálogos reales de PostgreSQL después de las migraciones. Un objeto sin propietario declarado, un objeto extra no inventariado o un objeto ubicado en schema ajeno falla el gate. No se aceptan dos owners para el mismo objeto.

La cobertura del inventario para el conjunto de migraciones ejecutado quedó contrastada contra los catálogos PostgreSQL reales en el run 52185176046 (SHA `6f2ab14d6b36d1695e9845669637676195ae8ca6`), con comprobación de objetos estáticos/dinámicos y permisos efectivos. Esta evidencia cierra el corte probado; toda nueva migración u objeto debe volver a pasar la misma comparación en el SHA que lo introduce. No se extrapola la cobertura a módulos u objetos futuros.

## 5. Pruebas PostgreSQL obligatorias

Las pruebas se ejecutan contra PostgreSQL real y con conexiones independientes para cada rol runtime. Deben demostrar:

- acceso permitido a los objetos propios que el módulo necesita;
- SELECT, INSERT, UPDATE y DELETE denegados sobre tablas ajenas;
- USAGE/CREATE denegados en schemas ajenos;
- acceso denegado a secuencias y funciones ajenas;
- imposibilidad de asumir roles owner o migradores;
- ausencia de privilegios PUBLIC indebidos;
- ausencia de permisos DDL para runtime;
- persistencia de los grants correctos después de migraciones;
- uso de la identidad runtime correcta por API, workers, consumers y tests funcionales.

La identidad administrativa solo puede preparar la base y consultar metadatos de verificación. No puede ejecutar operaciones de aplicación ni sustituir las pruebas con runtime real.

## 6. Dependencias entre módulos

Antes de habilitar grants runtime, el código debe consumir exclusivamente contratos públicos:

- BUSINESS resuelve identidad, membresía, organización y sucursal mediante contratos CORE; no consulta tablas CORE.
- CORE identity-authentication no consulta tablas de tenancy; utiliza el contrato público de CORE tenancy cuando una operación lo requiere.
- PLATFORM tenant-onboarding consulta product-catalog mediante su contrato y mantiene sus datos Inbox/onboarding en su schema.
- CORE tenancy consume el contrato de PLATFORM product-catalog cuando necesita información del catálogo.
- Ningún módulo importa crates de implementación ajenos ni comparte entidades de dominio.

La llamada síncrona in-process implementa el mismo trait que podrá adaptar a Tonic al separar procesos. No se crea un runtime gRPC ficticio en esta fase.

## 7. Estado verificable y evidencia del corte

La preparación de ownership de PostgreSQL para los módulos actualmente implementados dejó de ser una brecha pendiente de Fase 0. La verificación se limita a las migraciones, objetos, roles y contratos presentes en los SHAs indicados; no declara que contextos aún no implementados tengan schemas, crates o tablas.

| Control | Evidencia exacta | Resultado / límite |
| --- | --- | --- |
| Inventario SQL frente a PostgreSQL | `postgres-integration`, Repository quality, run [52185176046](https://github.com/programadorkevinsvega-sys/ENSAMBRIA/actions/runs/52185176046), SHA `6f2ab14d6b36d1695e9845669637676195ae8ca6`. | PASS: comparación del inventario con catálogos PostgreSQL, ownership de objetos, ACLs/membresías, FK entre contextos, forced RLS, políticas estáticas/dinámicas y pruebas negativas. |
| Fronteras/crates/contratos | PR #96 head `b41356d42ed60c7d31ace04c7f10a340d4c79ae2`, run [52382021649](https://github.com/programadorkevinsvega-sys/ENSAMBRIA/actions/runs/52382021649); merge `f8ca762a69ebcd84f8944ecaf954df28021f3026`, run [52383207583](https://github.com/programadorkevinsvega-sys/ENSAMBRIA/actions/runs/52383207583). | PASS: inventarios canónicos, separación de contextos PLATFORM, contratos v2 y eliminación de dependencias de implementación cruzadas para los módulos implementados. |
| Suite completa más reciente antes del merge de desarrollo | PR #105 head `4bad2ec96eb2ba8d8d71d6ed7783896627d38c21`, run [52450205265](https://github.com/programadorkevinsvega-sys/ENSAMBRIA/actions/runs/52450205265). | PASS: PostgreSQL, Redis HA, NATS JetStream HA, Protobuf, workspace Rust, arquitectura, seguridad, deployment contract y quality aggregate. Esta suite valida el código de ese head; no sustituye las referencias exactas anteriores para el inventario SQL ni para PR #96. |
| Alcance actual | `architecture/data-ownership.yaml` y este procedimiento. | Solo los bounded contexts implementados tienen owners/schema/rol/crate/contracts. Los módulos futuros no reciben objetos vacíos ni se declaran implementados. |

No queda una brecha de evidencia de ownership PostgreSQL para el conjunto probado. Permanecen como obligaciones recurrentes por cada cambio: regenerar el inventario cuando se agreguen objetos, ejecutar comparación automática después de migraciones, demostrar denegaciones con roles runtime y mantener las pruebas RLS aplicables. La futura creación de contextos no es un pendiente de provisión de Fase 0.

## 8. Fuera de alcance

No se ejecuta ningún traslado de datos, reconciliación, comparación de hashes históricos, cutover expand/contract ni rollback de registros anteriores. Tampoco se despliega ni se modifica una base existente como parte de este trabajo. La validación de esta fase se realiza en PostgreSQL efímero creado desde cero.
