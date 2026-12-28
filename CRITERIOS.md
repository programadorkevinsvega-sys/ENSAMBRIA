# Criterios de aceptación y evidencia — ENSAMBRIA

Este archivo es el registro operativo de criterios numerados y sus estados. Su aplicación transversal se rige por [ENSAMBRIA — Cadena de trazabilidad de requisito a aceptación](docs/rules/ENSAMBRIA_Requirement_to_Acceptance_Traceability.md). No sustituye las fuentes normativas ni crea requisitos de producto nuevos. Las reglas de alcance están en [`docs/requerimiento.md`](docs/requerimiento.md), los requisitos trazables en [`docs/PRD.md`](docs/PRD.md), y la secuencia y dependencias en [`ROADMAP.md`](ROADMAP.md).

## Cadena obligatoria

`REQUERIMIENTO → PRD → ROADMAP → CRITERIOS → IMPLEMENTACIÓN → PRUEBAS → EVIDENCIA → ACEPTACIÓN`

Cada criterio conserva un ID estable, el estado permitido, la prueba que lo demuestra y su referencia exacta. No se cambia un criterio aprobado, ni se elimina, mueve o aplaza por conveniencia. Antes de implementar una fase/subfase nueva, sus criterios numerados y su forma de comprobación deben aprobarse por el propietario.

## Significado de los estados

| Estado | Significado |
| --- | --- |
| **PENDIENTE** | No implementado, no ejecutado, bloqueado o sin evidencia suficiente. |
| **IMPLEMENTADO** | El cambio existe y está integrado en la rama objetivo. No declara que el comportamiento haya sido probado. |
| **VERIFICADO** | La prueba se ejecutó y pasó; existe evidencia reproducible con escenario/comando, resultado y SHA o run asociado. Leer el código o encontrar una prueba escrita no basta. |

Un PR fusionado no se marca automáticamente como VERIFICADO. Un criterio verificado no acepta por sí solo una subfase. Una subfase aceptada no acepta toda la fase. La aceptación formal requiere todos los criterios obligatorios verificados y la aprobación explícita del propietario conforme a [§23 del requerimiento](docs/requerimiento.md#23-criterios-de-cierre-de-cada-fase).

---

## Fase 0 — cierre de fase

| ID | Criterio | Estado | Evidencia / faltante |
| --- | --- | --- | --- |
| **F0.2-ARCH-GATE-01** | El gate `cargo xtask architecture` carga cada inventario canónico aplicable una vez, comparte la representación entre validadores y deriva de ella las listas de ownership/contratos que hoy estén duplicadas. | **VERIFICADO** | PR #96 integrado en `main` como `f8ca762a69ebcd84f8944ecaf954df28021f3026`. La suite completa pasó en el head actualizado de PR [b41356d42ed60c7d31ace04c7f10a340d4c79ae2](https://github.com/programadorkevinsvega-sys/ENSAMBRIA/actions/runs/52382021649); el SHA integrado pasó CI en [run 52383207583](https://github.com/programadorkevinsvega-sys/ENSAMBRIA/actions/runs/52383207583). |
| **F0.2-ARCH-GATE-02** | Los inventarios canónicos requeridos por ADR-0012 cubren módulos/crates, dependencias, SQL, contratos, superficies, eventos, despliegue/runtime y trazabilidad, y el gate valida su consistencia sin listas paralelas. | **VERIFICADO** | PR #96 integrado en `main` como `f8ca762a69ebcd84f8944ecaf954df28021f3026`. La suite completa pasó en el head actualizado de PR [b41356d42ed60c7d31ace04c7f10a340d4c79ae2](https://github.com/programadorkevinsvega-sys/ENSAMBRIA/actions/runs/52382021649); el SHA integrado pasó CI en [run 52383207583](https://github.com/programadorkevinsvega-sys/ENSAMBRIA/actions/runs/52383207583). Los estados `declared`, `producer_only` y `not_implemented` conservan su alcance real. |
| **F0.2-ARCH-GATE-03** | Los bounded contexts implementados cumplen la propiedad por crate y contrato establecida en ADR-0012; el gate comprueba el grafo y las fronteras sin declarar conformidad por nombres de archivo. | **VERIFICADO** | PR #96 head actualizado `b41356d42ed60c7d31ace04c7f10a340d4c79ae2` pasó la suite completa en [run 52382021649](https://github.com/programadorkevinsvega-sys/ENSAMBRIA/actions/runs/52382021649); el merge `f8ca762a69ebcd84f8944ecaf954df28021f3026` pasó `Repository quality` en [run 52383207583](https://github.com/programadorkevinsvega-sys/ENSAMBRIA/actions/runs/52383207583). El head integrado separa los contextos PLATFORM propietarios, elimina la dependencia de implementación BUSINESS→CORE, conserva las rutas BUSINESS y migra sus consumidores a contratos tipados v2. |
| **F0-CIERRE-01** | Cerrar Fase 0 solo después de reconciliar y evidenciar todos los criterios aplicables de 0.1–0.10, registrar acta y obtener aceptación explícita. | **PENDIENTE** | La historia confirma aceptación de diseños/subfases, pero la Fase 0 no tiene aceptación formal como fase. F0.2-ARCH-GATE-01/02/03 están VERIFICADOS con CI del SHA integrado de PR #96. El propietario aprobó el diseño técnico/documental PDLM el 2026-11-11 y lo reafirmó el 2026-11-18; la revisión profesional legal y las validaciones específicas por jurisdicción siguen separadas. Falta reconciliar y aceptar formalmente todos los entregables de Fase 0. Ver [reconciliación §13](docs/registro-fase-0-descubrimiento-arquitectura.md#13-reconciliaci%C3%B3n-y-acta-de-salida--2026-12-27) y [B-06](docs/ESTADO-AVANCE.md). |

Seguimiento de los gates documentales F0.2-ARCH-GATE-01/02/03, conservando su redacción aprobada: ver [trazabilidad canónica](architecture/traceability.yaml) y [estado vigente de Fase 0](docs/ESTADO-AVANCE.md#bloqueos-activos). Al 2026-12-28, F0.2-ARCH-GATE-01/02/03 están VERIFICADOS; PR #96 se integró como `f8ca762a69ebcd84f8944ecaf954df28021f3026` y su CI exacto pasó en el run 52383207583. El diseño técnico/documental PDLM tiene aprobación del propietario registrada el 2026-11-11 y reafirmada el 2026-11-18. F0-CIERRE-01 permanece PENDIENTE: la Fase 0 continúa ABIERTA — NO ACEPTADA.

## Fase 1.2 — CORE / RF-101

| ID | Criterio | Estado | Evidencia / faltante |
| --- | --- | --- | --- |
| **F1.2-RF101-C1** | En el alta confirmada, crear dentro de la misma transacción el tenant activo, la membresía activa del creador y una instancia del rol de sistema `tenant_owner`, con los permisos base del catálogo y scope `tenant`, sin permisos globales. | **IMPLEMENTADO** | Integrado por [PR #90](https://github.com/programadorkevinsvega-sys/ENSAMBRIA/pull/90), merge commit `b868177ffd313eb9a9cc1705ed4804f70982a4b5`. Migración `20261220000012`, lógica `backend/core/src/tenant_lifecycle.rs` y plantilla `system_roles/system_role_permissions`. |
| **F1.2-RF101-C2** | Ejecutar la prueba de integración de bootstrap del titular contra PostgreSQL real, incluyendo atomicidad para creador inválido, membresía/rol tenant-scoped y evaluación de permisos. | **VERIFICADO** | `backend/core/tests/tenant_owner_bootstrap.rs`; job `postgres-integration` del PR #90 PASS en [run 50961786053](https://github.com/programadorkevinsvega-sys/ENSAMBRIA/actions/runs/50961786053), head SHA `1c4c0c7e9b45c0116be5e099e54da19fc867f59b`. |
| **F1.2-RF101-C3** | Ejecutar la E2E manual contra staging con `ENSAMBRIA_E2E_CREATOR_IDENTITY_ID` de una identidad activa y verificada; comprobar membresía activa, rol `tenant_owner` único y `has_permission('tenant.manage')` del creador. | **PENDIENTE** | El PR #90 amplió el runner y documentó esta verificación, pero la descripción del PR la dejó como ejecución futura. No hay salida de una ejecución manual de staging registrada para RF-101. |
| **F1.2-C4** | Completar la matriz de pruebas y aceptación integral de Fase 1.2: identidad, autenticación, sesiones, recuperación, MFA, tenancy, RLS/RBAC y sus escenarios negativos, con evidencia y aceptación del propietario. | **PENDIENTE** | La prueba de RF-101 en PostgreSQL está verificada por separado. No equivale a verificar todos los comportamientos de 1.2 ni a aceptar la subfase. Ver bloqueos B-02 y B-07 en [`docs/ESTADO-AVANCE.md`](docs/ESTADO-AVANCE.md). |
| **F1.2-SEC-C5** | RF-102/RF-103: CORE y PLATFORM solo permiten gRPC plaintext con `ENSAMBRIA_ENV=development`, listener/destino IP loopback y `ENSAMBRIA_DEV_INSECURE_GRPC=1`; staging/producción requieren TLS/mTLS completo y válido y las unidades systemd eliminan la variable de bypass. El runner `infra/dev` asigna explícitamente entorno y flag a ambos procesos sin depender del shell invocador. | **VERIFICADO** | El head exacto `accd582c97f362b9aa8b7f5aa591f128ece1f827` pasó `deployment-contract` y todos los checks aplicables en [run 52410625821](https://github.com/programadorkevinsvega-sys/ENSAMBRIA/actions/runs/52410625821), incluidos workspace Rust, PostgreSQL, Redis/NATS HA, seguridad, Protobuf, documentación y agregado. Ver `architecture/traceability.yaml`. |
| **F1.2-CORE-C6** | RF-104: la readiness de CORE ejecuta `SELECT 1` con el pool e identidad propios de CORE identity/auth y CORE tenancy; fallo/acquisition timeout de cualquiera produce no-ready y recuperación de conectividad vuelve a ready sin unificar pools. | **VERIFICADO** | `postgres-integration` PASS con PostgreSQL real y head exacto `f965d37685cb6fefb98371af671158543157e4ea`, run [52406453692](https://github.com/programadorkevinsvega-sys/ENSAMBRIA/actions/runs/52406453692). Ver `architecture/traceability.yaml`. |

## Fase 1.3 — CORE → PLATFORM

| ID | Criterio | Estado | Evidencia / faltante |
| --- | --- | --- | --- |
| **F1.3-C1** | Completar y aceptar la E2E de staging de Outbox, relay JetStream, Inbox idempotente, redelivery y proyección `onboarding_pending`. | **VERIFICADO** | Aceptación formal del propietario registrada en [`docs/registro-fase-1-fundacion-core.md`](docs/registro-fase-1-fundacion-core.md), sobre source commit `0950c17ddcd5c73af77ad87c4d1362d7a361c5ea`, ejecución 2026-12-21; reporte local indicado en ese registro. |
| **F1.3-C2** | Integrar las correcciones del runner y sincronización documental de PR #86 con los checks aplicables en verde. | **VERIFICADO** | [PR #86](https://github.com/programadorkevinsvega-sys/ENSAMBRIA/pull/86), merge commit `6123a56cc89bc791a28d5295e4761df04fb4a11f`; head `d6eed8baa5fd115ed7ffc0fe52b8e190457945e3`; checks aplicables PASS en [run 50878091029](https://github.com/programadorkevinsvega-sys/ENSAMBRIA/actions/runs/50878091029). La fusión no representa una nueva ejecución de la E2E de staging. |

## Regla de aceptación de fase

- **Fase 0:** ABIERTA — NO ACEPTADA.
- **Fase 1:** ABIERTA — NO ACEPTADA. 1.1 está aceptada por el propietario; 1.2 no está aceptada; 1.3 está aceptada formalmente; 1.4 y 1.5 siguen abiertas.
- Las fases futuras no reciben criterios inventados en este registro: antes de iniciar cada una, se incorporan criterios numerados con el método de comprobación y se espera la aprobación del propietario.
