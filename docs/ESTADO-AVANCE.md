# Estado de avance — ENSAMBRIA

Este documento recoge el estado operativo de cada subfase y los bloqueos vigentes. La cadena de trazabilidad está normada por [ENSAMBRIA — Cadena de trazabilidad de requisito a aceptación](rules/ENSAMBRIA_Requirement_to_Acceptance_Traceability.md). Los criterios y su evidencia trazable se mantienen en [`CRITERIOS.md`](../CRITERIOS.md); las fuentes normativas siguen siendo `AGENTS.md`, `CLAUDE.md`, `ARCHITECTURE_RULES.md` y `docs/requerimiento.md`.

---

## Estado vigente de fases

| Fase | Estado |
| --- | --- |
| **0** | ABIERTA — NO ACEPTADA COMO FASE. La subfase 0.1 (inventario documental) está completada; el cierre formal y la evidencia de salida de 0.2–0.10 siguen pendientes. |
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
| B-02 | Falta completar y registrar la matriz de pruebas de identidad, autenticación, sesiones, recuperación, MFA, tenancy y RLS/RBAC, además de la aceptación formal de 1.2. La prueba PostgreSQL de RF-101 sí pasó en CI; no se generaliza ese resultado al resto de 1.2. | Cierre de 1.2 |
| B-03 | mTLS PLATFORM→CORE pendiente; JetStream durable de suscripciones pendiente; realtime y recuperación pendiente. | Cierre de 1.4 |
| B-04 | Revisión jurídica profesional (Colombia) pendiente. | Activación de producción |
| B-05 | Validación contractual de reventa Factus pendiente. | Facturación de establecimientos, Fase 7 |
| B-06 | Fase 0 no cerrada formalmente con acta y evidencia de salida. F0.2-ARCH-GATE-01/02 están VERIFICADOS por PR #96 en el head `1bb942d44ceab75d0c180ce8477e8b38213bdc79` (run 52196657111); F0.2-ARCH-GATE-03 sigue PENDIENTE. | Cierre formal de Fase 0 |
| B-07 | RF-101: la E2E manual de staging aún no está ejecutada/registrada con `ENSAMBRIA_E2E_CREATOR_IDENTITY_ID` de una identidad activa y verificada. El runner comprueba la membresía activa, el único rol `tenant_owner` y `has_permission('tenant.manage')`; hasta ejecutar y conservar su salida, ese escenario permanece PENDIENTE. La prueba de integración PostgreSQL del PR #90 ya pasó en CI. | Verificación de staging de RF-101 y cierre de 1.2 |
| B-08 | F0.2-ARCH-GATE-03 sigue PENDIENTE. En la rama local se separaron crates, contratos, schemas, roles, migraciones y pools de `commercial-policies-monetization` y `saas-subscriptions`; sus referencias SQL dejaron de usar FKs entre contextos. BUSINESS ya no depende de la implementación `ensambria-core`: las rutas conservadas llaman los contratos tipados/versionados de identity-auth y tenancy mediante adapters gRPC; PLATFORM también consume esos contratos vigentes y se retiraron sus referencias a respuestas de transporte obsoletas. `cargo check --locked --workspace`, Clippy, `cargo xtask architecture`, `cargo test --locked --workspace`, Buf lint/breaking y los checks PostgreSQL/RLS pasaron sobre una instancia limpia del volumen de `infra/dev`. La suite E2E HA de JetStream del workflow no se repitió localmente porque arranca un Compose CI de tres nodos fuera de `infra/dev`; el workflow remoto de #96 conserva su falla en el SHA anterior. No hay CI verde para el SHA local ni integración. La aceptación humana de PDLM sigue pendiente. | Cierre de F0.2-ARCH-GATE-03 |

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
