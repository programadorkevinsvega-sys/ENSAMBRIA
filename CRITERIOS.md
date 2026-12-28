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
| **F0.2-ARCH-GATE-01** | El gate `cargo xtask architecture` carga cada inventario canónico aplicable una vez, comparte la representación entre validadores y deriva de ella las listas de ownership/contratos que hoy estén duplicadas. | **VERIFICADO** | PR #96, head `1bb942d44ceab75d0c180ce8477e8b38213bdc79`; `Repository quality` run [52196657111](https://github.com/programadorkevinsvega-sys/ENSAMBRIA/actions/runs/52196657111) terminó PASS, incluidos `cargo xtask architecture`, Clippy y compilación del workspace. |
| **F0.2-ARCH-GATE-02** | Los inventarios canónicos requeridos por ADR-0012 cubren módulos/crates, dependencias, SQL, contratos, superficies, eventos, despliegue/runtime y trazabilidad, y el gate valida su consistencia sin listas paralelas. | **VERIFICADO** | PR #96, head `1bb942d44ceab75d0c180ce8477e8b38213bdc79`; run [52196657111](https://github.com/programadorkevinsvega-sys/ENSAMBRIA/actions/runs/52196657111) terminó PASS con validación de PostgreSQL, Redis HA, NATS, Protobuf, documentación y gate de arquitectura. Los estados `declared`, `producer_only` y `not_implemented` conservan su alcance real. |
| **F0.2-ARCH-GATE-03** | Los bounded contexts implementados cumplen la propiedad por crate y contrato establecida en ADR-0012; el gate comprueba el grafo y las fronteras sin declarar conformidad por nombres de archivo. | **PENDIENTE** | PR #96 separa los cinco módulos presentes en el inventario de ownership y el contexto neutral PostgreSQL, pero no cubre todo el código funcional: `saas-subscriptions` y `commercial-policies-monetization` siguen agrupados en PLATFORM y `business-runtime` importa implementación CORE directamente. No se declara cumplimiento; falta resolver y validar estos contextos/fronteras. |
| **F0-CIERRE-01** | Cerrar Fase 0 solo después de reconciliar y evidenciar todos los criterios aplicables de 0.1–0.10, registrar acta y obtener aceptación explícita. | **PENDIENTE** | La historia confirma aceptación de diseños/subfases, pero los PR #43, #44, #46 y #92 mantienen Fase 0 abierta. PR #96 verificó F0.2-ARCH-GATE-01/02 en el head exacto y run registrados; F0.2-ARCH-GATE-03 permanece pendiente, y PR #96 aún requiere revisión/integración. La revisión técnica/documental PDLM requiere concurrencia de responsables humanos, sin presumir aceptación. Luego se necesita aceptación explícita de la fase. Ver [reconciliación §13](docs/registro-fase-0-descubrimiento-arquitectura.md#13-reconciliaci%C3%B3n-y-acta-de-salida--2026-12-27) y [B-06](docs/ESTADO-AVANCE.md). |

## Fase 1.2 — CORE / RF-101

| ID | Criterio | Estado | Evidencia / faltante |
| --- | --- | --- | --- |
| **F1.2-RF101-C1** | En el alta confirmada, crear dentro de la misma transacción el tenant activo, la membresía activa del creador y una instancia del rol de sistema `tenant_owner`, con los permisos base del catálogo y scope `tenant`, sin permisos globales. | **IMPLEMENTADO** | Integrado por [PR #90](https://github.com/programadorkevinsvega-sys/ENSAMBRIA/pull/90), merge commit `b868177ffd313eb9a9cc1705ed4804f70982a4b5`. Migración `20261220000012`, lógica `backend/core/src/tenant_lifecycle.rs` y plantilla `system_roles/system_role_permissions`. |
| **F1.2-RF101-C2** | Ejecutar la prueba de integración de bootstrap del titular contra PostgreSQL real, incluyendo atomicidad para creador inválido, membresía/rol tenant-scoped y evaluación de permisos. | **VERIFICADO** | `backend/core/tests/tenant_owner_bootstrap.rs`; job `postgres-integration` del PR #90 PASS en [run 50961786053](https://github.com/programadorkevinsvega-sys/ENSAMBRIA/actions/runs/50961786053), head SHA `1c4c0c7e9b45c0116be5e099e54da19fc867f59b`. |
| **F1.2-RF101-C3** | Ejecutar la E2E manual contra staging con `ENSAMBRIA_E2E_CREATOR_IDENTITY_ID` de una identidad activa y verificada; comprobar membresía activa, rol `tenant_owner` único y `has_permission('tenant.manage')` del creador. | **PENDIENTE** | El PR #90 amplió el runner y documentó esta verificación, pero la descripción del PR la dejó como ejecución futura. No hay salida de una ejecución manual de staging registrada para RF-101. |
| **F1.2-C4** | Completar la matriz de pruebas y aceptación integral de Fase 1.2: identidad, autenticación, sesiones, recuperación, MFA, tenancy, RLS/RBAC y sus escenarios negativos, con evidencia y aceptación del propietario. | **PENDIENTE** | La prueba de RF-101 en PostgreSQL está verificada por separado. No equivale a verificar todos los comportamientos de 1.2 ni a aceptar la subfase. Ver bloqueos B-02 y B-07 en [`docs/ESTADO-AVANCE.md`](docs/ESTADO-AVANCE.md). |

## Fase 1.3 — CORE → PLATFORM

| ID | Criterio | Estado | Evidencia / faltante |
| --- | --- | --- | --- |
| **F1.3-C1** | Completar y aceptar la E2E de staging de Outbox, relay JetStream, Inbox idempotente, redelivery y proyección `onboarding_pending`. | **VERIFICADO** | Aceptación formal del propietario registrada en [`docs/registro-fase-1-fundacion-core.md`](docs/registro-fase-1-fundacion-core.md), sobre source commit `0950c17ddcd5c73af77ad87c4d1362d7a361c5ea`, ejecución 2026-12-21; reporte local indicado en ese registro. |
| **F1.3-C2** | Integrar las correcciones del runner y sincronización documental de PR #86 con los checks aplicables en verde. | **VERIFICADO** | [PR #86](https://github.com/programadorkevinsvega-sys/ENSAMBRIA/pull/86), merge commit `6123a56cc89bc791a28d5295e4761df04fb4a11f`; head `d6eed8baa5fd115ed7ffc0fe52b8e190457945e3`; checks aplicables PASS en [run 50878091029](https://github.com/programadorkevinsvega-sys/ENSAMBRIA/actions/runs/50878091029). La fusión no representa una nueva ejecución de la E2E de staging. |

## Regla de aceptación de fase

- **Fase 0:** ABIERTA — NO ACEPTADA.
- **Fase 1:** ABIERTA — NO ACEPTADA. 1.1 está aceptada por el propietario; 1.2 no está aceptada; 1.3 está aceptada formalmente; 1.4 y 1.5 siguen abiertas.
- Las fases futuras no reciben criterios inventados en este registro: antes de iniciar cada una, se incorporan criterios numerados con el método de comprobación y se espera la aprobación del propietario.
