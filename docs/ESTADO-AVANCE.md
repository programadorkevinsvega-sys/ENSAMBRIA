# Estado de avance — ENSAMBRIA

Este documento recoge el estado operativo de cada subfase y los bloqueos vigentes. La cadena de trazabilidad está normada por [ENSAMBRIA — Cadena de trazabilidad de requisito a aceptación](rules/ENSAMBRIA_Requirement_to_Acceptance_Traceability.md). Los criterios y su evidencia trazable se mantienen en [`CRITERIOS.md`](../CRITERIOS.md); las fuentes normativas siguen siendo `AGENTS.md`, `CLAUDE.md`, `ARCHITECTURE_RULES.md` y `docs/requerimiento.md`.

---

## Estado vigente de fases

| Fase | Estado |
| --- | --- |
| **0** | **LISTA PARA ACEPTACIÓN FORMAL — ABIERTA / NO ACEPTADA.** La reconciliación de 0.1–0.9 y sus evidencias está completada; 0.10 tiene el acta preparada. El único pendiente de cierre de fase es la aceptación explícita del propietario mediante F0-CIERRE-01. Las validaciones jurídicas profesionales siguen como precondiciones de los tratamientos/mercados dependientes, no como bloqueo de arquitectura documental. |
| **1.1** | Aceptada por el propietario. La aceptación de esta subfase no cierra Fase 1. |
| **1.2** | ABIERTA — NO ACEPTADA. RF-101 está implementado por PR #90 y su prueba de integración con PostgreSQL real pasó en CI (run 50961786053). Falta la E2E manual de staging para el creador y la evidencia/aceptación del resto de los casos de identidad, autenticación, sesiones, recuperación, MFA, tenancy y RLS/RBAC. |
| **1.3** | Aceptada formalmente por el propietario con E2E de staging sobre el source commit `0950c17ddcd5c73af77ad87c4d1362d7a361c5ea`. PR #86 está fusionado en `6123a56cc89bc791a28d5295e4761df04fb4a11f`; sus checks aplicables pasaron en run 50878091029. |
| **1.4** | Implementación parcial en `main`. No aceptada. Pendiente: mTLS PLATFORM→CORE, JetStream de suscripciones, realtime y recuperación. |
| **1.5** | No implementada. |
| **2–11** | No implementadas. |

Fuente operativa: [`ROADMAP.md`](../ROADMAP.md) y [registro de Fase 1](registro-fase-1-fundacion-core.md). El detalle criterio por criterio está en [`CRITERIOS.md`](../CRITERIOS.md).

---

## Bloqueos activos

| ID | Bloqueo | Fase afectada |
| --- | --- | --- |
| B-02 | Falta completar y registrar la matriz de pruebas de identidad, autenticación, sesiones, recuperación, MFA, tenancy y RLS/RBAC, además de la aceptación formal de 1.2. F1.2-SEC-C5 y F1.2-CORE-C6 pasaron en CI exacto del head `f965d37685cb6fefb98371af671158543157e4ea`, run [52406453692](https://github.com/programadorkevinsvega-sys/ENSAMBRIA/actions/runs/52406453692); esto no verifica ni acepta el resto de 1.2. | Cierre de 1.2 |
| B-03 | mTLS PLATFORM→CORE pendiente; JetStream durable de suscripciones pendiente; realtime y recuperación pendiente. | Cierre de 1.4 |
| B-04 | Revisión jurídica profesional (Colombia) pendiente. | Activación de producción |
| B-05 | Validación contractual de reventa Factus pendiente. | Facturación de establecimientos, Fase 7 |
| B-06 | Fase 0 está técnicamente/documentalmente lista para aceptación: 0.1–0.9 están reconciliadas en el acta §14 del registro de Fase 0; los BFF y seis frontends tienen inventario canónico y validación de arquitectura. Fase 0 permanece ABIERTA — NO ACEPTADA hasta que el propietario emita su aceptación explícita; F0-CIERRE-01 continúa PENDIENTE exclusivamente por esa decisión sobre el corte identificado por SHA. F0.2-ARCH-GATE-01/02/03 están VERIFICADOS: PR #96 head `b41356d42ed60c7d31ace04c7f10a340d4c79ae2` pasó CI en [run 52382021649](https://github.com/programadorkevinsvega-sys/ENSAMBRIA/actions/runs/52382021649), y el merge `f8ca762a69ebcd84f8944ecaf954df28021f3026` pasó CI en [run 52383207583](https://github.com/programadorkevinsvega-sys/ENSAMBRIA/actions/runs/52383207583). La reconciliación de Fase 0 pasó CI en PR #106, head `ceb177717f4c95f4cadd141ee14dda01673dc62d`, [Repository quality run 52460180414](https://github.com/programadorkevinsvega-sys/ENSAMBRIA/actions/runs/52460180414), con todos los jobs aplicables en PASS; `main-push-gate` fue SKIPPED porque el evento era PR y no resultaba aplicable. La revisión profesional legal sigue separada y bloquea solo los tratamientos/mercados que dependan de ella. | Aceptación formal de Fase 0 (propietario) |
| B-07 | RF-101: la E2E manual de staging aún no está ejecutada/registrada con `ENSAMBRIA_E2E_CREATOR_IDENTITY_ID` de una identidad activa y verificada. El runner comprueba la membresía activa, el único rol `tenant_owner` y `has_permission('tenant.manage')`; hasta ejecutar y conservar su salida, ese escenario permanece PENDIENTE. La prueba de integración PostgreSQL del PR #90 ya pasó en CI. | Verificación de staging de RF-101 y cierre de 1.2 |

## Bloqueos resueltos

| ID | Resolución | Evidencia |
| --- | --- | --- |
| B-01 | PR #86 dejó de estar abierto: fue fusionado el 2026-12-21 en el commit `6123a56cc89bc791a28d5295e4761df04fb4a11f`. | [PR #86](https://github.com/programadorkevinsvega-sys/ENSAMBRIA/pull/86); CI del head `d6eed8baa5fd115ed7ffc0fe52b8e190457945e3`, [run 50878091029](https://github.com/programadorkevinsvega-sys/ENSAMBRIA/actions/runs/50878091029), checks aplicables PASS. |

---

## Reglas de CI, PR y aceptación

Estas reglas pertenecen a las fuentes normativas del repositorio. Este resumen no las reemplaza.

### Cadena de trazabilidad

`REQUERIMIENTO → PRD → ROADMAP → CRITERIOS → IMPLEMENTACIÓN → PRUEBAS → EVIDENCIA → ACEPTACIÓN`

- El requerimiento conserva la autoridad del alcance funcional; el PRD lo organiza y lo hace trazable.
- El roadmap organiza la secuencia y las dependencias; `CRITERIOS.md` registra criterios numerados, estado y evidencia para cada fase/subfase trabajada.
- La implementación no acredita por sí sola que un caso esté verificado. Una prueba escrita tampoco: debe haberse ejecutado.
- Un PR fusionado prueba integración en la rama destino, no la verificación automática de todos sus requisitos.
- Una subfase aceptada no significa que la fase completa esté aceptada. Una fase no se cierra por cantidad de PR fusionados ni por checks omitidos, fallidos, pendientes o cancelados.

### Estados de criterio

- **PENDIENTE:** no implementado, no ejecutado, bloqueado o sin evidencia suficiente.
- **IMPLEMENTADO:** el cambio requerido existe y está integrado en la rama objetivo; no implica que la prueba haya pasado.
- **VERIFICADO:** existe evidencia reproducible de una prueba ejecutada y aprobada, con comando/escenario, resultado y referencia al SHA/run correspondiente. Leer el código o encontrar un test no es suficiente.

### Integración

- Todo cambio entra mediante Pull Request; el push directo a `main` está prohibido.
- Los checks requeridos deben estar en verde antes de integrar; checks fallidos, pendientes, cancelados u omitidos no cuentan como aprobados.
- Tras integrar, verificar CI del commit exacto de `main`; ningún PR despliega a producción.
- En proyectos con mantenedor único, el propietario puede autorizar explícitamente la integración y aceptar el riesgo en el PR una vez satisfechos los checks y controles documentados.

### Ramas

- Ramas breves y descriptivas: `feat/`, `fix/`, `refactor/`, `test/`, `docs/`, `security/`, `infra/`.
- No mezclar objetivos sin razón técnica documentada.
- No hacer `push --force` sobre `main` ni reescribir historial compartido.

### CI

- El entorno local reproduce íntegramente el entorno de CI con los mismos comandos.
- CI invoca el mismo punto de entrada versionado; los scripts no pueden ocultar fallos ni omitir suites.
- Checks mínimos por PR: formato, lints (clippy sin warnings), build, pruebas unitarias, integración con dependencias reales, contratos/versionado y seguridad.
- Rendimiento, resiliencia y recuperación se ejecutan según riesgo y etapa, con entornos reproducibles.

### Trazabilidad

- Cada fase/subfase requiere la cadena requisito → caso → prueba → CI → evidencia → aceptación.
- Una fase no se cierra por número de PRs integrados ni por checks omitidos/pendientes.
- Una fase no se cierra si falta una prueba obligatoria con servicios reales o la aceptación explícita del propietario.
