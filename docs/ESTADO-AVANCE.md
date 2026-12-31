# Estado de avance — ENSAMBRIA

Este documento recoge el estado operativo de cada subfase y los bloqueos vigentes. La cadena de trazabilidad está normada por [ENSAMBRIA — Cadena de trazabilidad de requisito a aceptación](rules/ENSAMBRIA_Requirement_to_Acceptance_Traceability.md). Los criterios y su evidencia trazable se mantienen en [`CRITERIOS.md`](../CRITERIOS.md); las fuentes normativas siguen siendo `AGENTS.md`, `CLAUDE.md`, `ARCHITECTURE_RULES.md` y `docs/requerimiento.md`.

---

## Estado vigente de fases

| Fase | Estado |
| --- | --- |
| **0** | **Fase 0 está ACEPTADA FORMALMENTE — CERRADA EL 2026-12-29.** El propietario aceptó expresamente el acta §14 para el SHA exacto de `main` `905aac01b08100b329c97326eda0edf1ad6f1b41`. F0-CIERRE-01 y F0.10-ACTA-C1 están VERIFICADOS. La matriz completa aplicable pasó en PR #106 ([run 52461334236](https://github.com/programadorkevinsvega-sys/ENSAMBRIA/actions/runs/52461334236)) y el CI posterior al merge pasó en [run 52464048691](https://github.com/programadorkevinsvega-sys/ENSAMBRIA/actions/runs/52464048691). La revisión profesional legal y las validaciones por tratamiento/mercado siguen como precondiciones de sus alcances dependientes, no como bloqueos de Fase 0. |
| **1.1** | Aceptada por el propietario. La aceptación de esta subfase no cierra Fase 1. |
| **1.2** | **ABIERTA — NO ACEPTADA.** RF-101 continúa implementado y con C3 verificado; F1.2-SEC-C5 y F1.2-CORE-C6 permanecen verificados. El 2026-12-31 pasaron en DEV la E2E CORE gRPC (`DEV_IDENTITY_AUTH_E2E=passed`) y la E2E BUSINESS HTTP (`BUSINESS_HTTP_AUTH_E2E=passed`). La segunda verificó registro, páginas públicas GET/POST de verificación y recuperación, headers, login, refresh rotation, detección de reuse y logout/revocación. Evidencia: [`docs/evidencia-dev-business-http-auth-2026-12-31.md`](evidencia-dev-business-http-auth-2026-12-31.md). C4 y B-02 siguen abiertos por la matriz integral MFA, tenancy, RLS/RBAC y escenarios negativos. B-08 queda parcialmente verificado: permanecen pendientes solo la denegación reproducible de rutas no autorizadas, HTTP 429 por rate limiting y la comprobación del efecto de limpieza URL/historial en un navegador real. F1.2-EMAIL-C8 continúa pendiente para SMTP STARTTLS, reintentos y revisión de secretos. La Fase 1 completa permanece ABIERTA y NO ACEPTADA. |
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
| B-08 | **PARCIALMENTE VERIFICADO; SIGUE ABIERTO.** Topología: Cloudflare TLS → `cloudflared` en `vm-ovh` → Nginx loopback `127.0.0.1:8088` → BUSINESS loopback `127.0.0.1:22100`. La E2E BUSINESS HTTP del 2026-12-31 verificó por el dominio público `/auth-links.js`, GET/POST de `/verify-email` y `/reset-password`, no-consumo en GET y headers; la API `/v1/auth/*` se probó por loopback, sin publicarla. Evidencia: [`docs/evidencia-dev-business-http-auth-2026-12-31.md`](evidencia-dev-business-http-auth-2026-12-31.md). **Pendientes concretos para la próxima comprobación:** (1) rechazo reproducible de rutas no autorizadas en origen y dominio público (p. ej. rutas sensibles y `/v1/auth/*`); (2) rate limiting efectivo mediante una ráfaga controlada que confirme HTTP 429 y respete la IP real del visitante; (3) navegador real: confirmar que el script `auth-links.js` elimina el token de la barra de direcciones y del historial tras cargar la página. No se ejecutaron estas tres pruebas. No crear DNS A directo, usar Certbot, abrir 80/443 ni publicar 22080/22081/22100/8088. | Usabilidad web de identidad/recuperación y aceptación integral de 1.2 |

## Bloqueos resueltos

| ID | Resolución | Evidencia |
| --- | --- | --- |
| B-01 | PR #86 dejó de estar abierto: fue fusionado el 2026-12-21 en el commit `6123a56cc89bc791a28d5295e4761df04fb4a11f`. | [PR #86](https://github.com/programadorkevinsvega-sys/ENSAMBRIA/pull/86); CI del head `d6eed8baa5fd115ed7ffc0fe52b8e190457945e3`, [run 50878091029](https://github.com/programadorkevinsvega-sys/ENSAMBRIA/actions/runs/50878091029), checks aplicables PASS. |
| B-06 | Resuelto: el propietario aceptó formalmente Fase 0 el 2026-12-29, tras la reconciliación de 0.1–0.10. | F0.2-ARCH-GATE-01/02/03 están VERIFICADOS: PR #96 head `b41356d42ed60c7d31ace04c7f10a340d4c79ae2`, [run 52382021649](https://github.com/programadorkevinsvega-sys/ENSAMBRIA/actions/runs/52382021649); merge `f8ca762a69ebcd84f8944ecaf954df28021f3026`, [run 52383207583](https://github.com/programadorkevinsvega-sys/ENSAMBRIA/actions/runs/52383207583). Acta §14 aceptada para SHA `905aac01b08100b329c97326eda0edf1ad6f1b41` (PR #106); matriz aplicable PASS en [run 52461334236](https://github.com/programadorkevinsvega-sys/ENSAMBRIA/actions/runs/52461334236) y CI posterior al merge PASS en [run 52464048691](https://github.com/programadorkevinsvega-sys/ENSAMBRIA/actions/runs/52464048691). |
| B-07 | RF-101: la E2E manual contra DEV (`vm-ovh`) pasó el 2026-12-30 con `EMAIL_PROVIDER=resend`. CORE Register/VerifyEmail, correo real en buzón controlado, login, refresh, recuperación, logout y bootstrap del tenant con `tenant_owner` y evento Outbox devolvieron `DEV_IDENTITY_AND_RF101_E2E=passed`. | [`docs/evidencia-dev-identidad-rf101-2026-12-30.md`](evidencia-dev-identidad-rf101-2026-12-30.md); release `f2d6e1f5dfa0288afa4bcdfec21be75f14661e7f`, deploy [52702936162](https://github.com/programadorkevinsvega-sys/ENSAMBRIA/actions/runs/52702936162), verify [52878831902](https://github.com/programadorkevinsvega-sys/ENSAMBRIA/actions/runs/52878831902). La brecha original de click-through de esa prueba se cubrió después con la E2E BUSINESS HTTP; B-08 conserva únicamente las tres pruebas aún pendientes descritas en su fila. |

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
