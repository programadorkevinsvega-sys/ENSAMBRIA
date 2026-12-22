# Estado de avance — ENSAMBRIA

Este documento recoge el estado real de cada subfase y las reglas de gobierno de CI y PR.
Es información operativa del proyecto; no es parte del PRD de producto.

---

## Estado vigente de fases

| Fase | Estado |
| --- | --- |
| **0** | Abierta. No aceptada como fase. 0.1 (inventario documental) completada. |
| **1.1** | Aceptada por el propietario. Sin sección formal de cierre con SHA/evidencia en el registro. |
| **1.2** | Implementada y mergeada. Aceptación pendiente: sin evidencia ejecutada de pruebas de identidad/MFA/RLS/RBAC. |
| **1.3** | Aceptada formalmente por el propietario. E2E pasó en SHA `0950c17ddcd5c73af77ad87c4d1362d7a361c5ea`. PR #86 abierto (correcciones del runner; no mergeado). |
| **1.4** | Implementación parcial en `main`. No aceptada. Pendiente: mTLS PLATFORM→CORE, JetStream de suscripciones, realtime/recovery. |
| **1.5** | No implementada. |
| **2–11** | No implementadas. |

Fuente de verdad del estado: `docs/registro-fase-1-fundacion-core.md` y `ROADMAP.md`.

---

## Bloqueos activos

| ID | Bloqueo | Fase afectada |
| --- | --- | --- |
| B-01 | PR #86 abierto; correcciones del runner Fase 1.3 no mergeadas a `main`. | Cierre definitivo 1.3 |
| B-02 | Sin evidencia ejecutada de pruebas de identidad/MFA/RLS/RBAC para Fase 1.2. | Cierre 1.2 |
| B-03 | mTLS PLATFORM→CORE pendiente; JetStream de suscripciones pendiente; realtime/recovery pendiente. | Cierre 1.4 |
| B-04 | Revisión jurídica profesional (Colombia) pendiente. | Activación de producción |
| B-05 | Validación contractual de reventa Factus pendiente. | Facturación establecimientos Fase 7 |
| B-06 | Fase 0 no cerrada formalmente con acta y evidencia. | Cierre formal Fase 0 |
| B-07 | RF-101: implementación preparada en rama `fix/tenant-owner-system-role` (migración de plantilla del rol de sistema registrada en el inventario de ownership, bootstrap transaccional en el alta con tenant confirmado en estado `active` para que los permisos del titular sean evaluables desde el commit, prueba `tenant_owner_bootstrap.rs`, y runner manual de staging extendido para exigir y verificar al creador contra el PostgreSQL remoto). Autenticidad del creador por contrato de la superficie de entrada; sin verificador SQL cruzado (el gate de aislamiento lo prohíbe). Bloquea el cierre de 1.2 hasta fusionar, ejecutar CI con PostgreSQL real y/o la E2E manual de staging, y registrar aceptación. | Cierre de Fase 1.2 |

---

## Reglas de CI y PR

Estas reglas pertenecen a `AGENTS.md` y `ARCHITECTURE_RULES.md` como fuentes normativas. Se registran aquí para consulta rápida; en caso de conflicto, prevalecen las fuentes normativas.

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
- Checks mínimos por PR: formato, lints (clippy sin warnings), build, pruebas unitarias, integración con dependencias reales, contratos/versionado, seguridad.
- Rendimiento, resiliencia y recuperación se ejecutan según riesgo y etapa, con entornos reproducibles.

### Trazabilidad

- Cada fase/subfase requiere la cadena: REQUISITO → CASO → PRUEBA → CI → EVIDENCIA.
- Una fase no se cierra por número de PRs integrados ni por checks omitidos/pendientes.
- Una fase no se cierra si falta una prueba obligatoria con servicios reales.
