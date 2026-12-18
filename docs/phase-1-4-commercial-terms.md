# Términos comerciales — Fase 1.4

## 1. Ficha de la decisión

| Campo | Valor |
| --- | --- |
| Fase | 1.4 |
| Sistema | PLATFORM (con integración por contrato hacia CORE) |
| Estado | Términos técnicos aprobados explícitamente por el propietario |
| Fecha de aprobación | 2026-12-18 |
| Aprobador | Propietario del proyecto ENSAMBRIA; confirmación registrada en PR #81 |
| Versión del documento | 0.1 aprobada |
| Vigencia de la decisión | Aprobada para diseño e implementación técnica; no habilita valores económicos ni aceptación runtime |
| Reemplaza a | Ninguna |

## 2. Propósito

Este documento define **únicamente el comportamiento técnico del ciclo contractual** de las suscripciones SaaS de PLATFORM. Establece qué operaciones existen, quién puede ejecutarlas, qué garantías de integridad deben cumplir y qué condiciones deben darse antes de habilitar una oferta.

**No es una decisión de precios ni de facturación.** Habilita código y comportamiento; no habilita ningún valor económico.

## 3. Alcance

### 3.1 Incluido

- Catálogo inicial de nombres de plan.
- Ciclo de vida de una suscripción: crear, suspender, reactivar, renovar, cancelar, expirar.
- Transporte de entitlements como snapshot versionado.
- Reglas de autorización, idempotencia, concurrencia, auditoría y Outbox.
- Criterios para habilitar una oferta.

### 3.2 Excluido

- Billing y cobros.
- Facturas SaaS.
- Transmisión fiscal.
- Ledger y movimientos contables.
- Cualquier valor económico u oferta comercial concreta (ver sección 5).

### 3.3 Alcance de la autoridad

Esta decisión **no** habilita precios, moneda, impuestos, periodicidad, trial, renovación automática, gracia comercial ni cobros. Cualquier cosa no listada como aprobada en este documento se considera **no aprobada**.

## 4. Planes aprobados

Nombres del catálogo inicial:

| # | Plan |
| --- | --- |
| 1 | Básico |
| 2 | Profesional |
| 3 | Empresarial |
| 4 | Franquicia |

Reglas:

- Los planes son **referencias comerciales** de PLATFORM; esta decisión no les asigna precio, límites ni capacidades.
- **No se asignan automáticamente** durante el onboarding técnico de un tenant.
- Un plan solo se vincula a un tenant mediante una operación explícita de creación de suscripción (sección 6).

## 5. Términos no aprobados (permanecen deshabilitados)

| Término | Estado |
| --- | --- |
| Precio | No aprobado |
| Moneda | No aprobado |
| Impuesto | No aprobado |
| Periodicidad | No aprobado |
| Trial | No aprobado |
| Renovación automática | No aprobado |
| Período de gracia | No aprobado |
| Método de cobro | No aprobado |
| Factura SaaS | No aprobado |
| Obligación de pago | No aprobado |
| Elegibilidad comercial específica | No aprobado |

**Regla de activación futura:** una oferta que requiera cualquiera de estos valores solo puede habilitarse tras registrar una **decisión posterior** que indique, como mínimo: aprobador, vigencia y versión.

## 6. Ciclo contractual

### 6.1 Principio

Una suscripción **solo nace mediante una operación explícita y autorizada**. No se crea por efecto secundario del onboarding, de un cambio de plan implícito ni de ningún proceso automático.

### 6.2 Estados

| Estado | Descripción |
| --- | --- |
| `activa` | Suscripción vigente y operativa. |
| `suspendida` | Suscripción detenida temporalmente; conserva su vigencia contractual y puede reactivarse. |
| `cancelada` | Suscripción terminada por decisión explícita. |
| `expirada` | Suscripción terminada porque su vigencia contractual finalizó. |

> Nota: `onboarding_pending` es un estado del **tenant** (alta técnica), no de la suscripción. El alta técnica de tenant crea únicamente `onboarding_pending` y nunca crea una suscripción.

### 6.3 Operaciones y transiciones permitidas

| Operación | Estado de origen permitido | Estado resultante | Efecto |
| --- | --- | --- | --- |
| Crear | (no existe) | `activa` | Nace la suscripción con un snapshot de entitlements publicado. |
| Suspender | `activa` | `suspendida` | Detiene la suscripción sin terminarla. |
| Reactivar | `suspendida` | `activa` | Reanuda la suscripción. |
| Renovar | `activa` o `suspendida` | Se mantiene el estado | Modifica **solo** la vigencia contractual. |
| Cancelar | `activa` o `suspendida` | `cancelada` | Termina la suscripción por decisión explícita. |
| Expirar | `activa` o `suspendida` | `expirada` | Termina la suscripción porque su vigencia terminó. |

Cualquier transición no listada en esta tabla está **prohibida** y debe rechazarse con error explícito, sin modificar el estado.

### 6.4 Reglas de la renovación

- La renovación **modifica únicamente la vigencia contractual**.
- **No** crea pagos.
- **No** crea facturas.
- **No** crea obligaciones de billing.
- **No** crea movimientos del ledger.
- Es siempre **explícita**; no existe renovación automática (sección 5).

### 6.5 Puntos a confirmar por el propietario

El texto aprobado no define los siguientes casos. Mientras no se confirmen, la implementación debe **rechazarlos** (comportamiento seguro por defecto):

| # | Caso | Comportamiento por defecto |
| --- | --- | --- |
| 1 | ¿`cancelada` y `expirada` son estados terminales (sin reactivar ni renovar)? | Terminales: toda operación sobre ellas se rechaza. |
| 2 | ¿Se puede reactivar una suscripción suspendida cuya vigencia ya terminó? | Se rechaza; debe expirar o renovarse primero. |
| 3 | ¿Quién o qué dispara la expiración (operación manual de un actor o proceso programado)? | Solo mediante operación explícita autorizada, verificando que la vigencia terminó. |
| 4 | ¿Una suscripción suspendida sigue consumiendo su vigencia? | Sí, la vigencia sigue corriendo. |
| 5 | ¿Puede un tenant tener más de una suscripción activa a la vez? | No; una sola activa o suspendida por tenant. |

Estos puntos deben marcarse como **confirmados** o **corregidos** en la aprobación (sección 11).

## 7. Entitlements

- Los entitlements se transportan como un **snapshot versionado de una oferta publicada**.
- Esta decisión **no aprueba capacidades concretas** ni asignaciones predeterminadas.
- Cada oferta debe **publicar su snapshot explícitamente** antes de que se pueda crear una suscripción sobre ella.
- **CORE evalúa** el snapshot por contrato.
- **PLATFORM no escribe directamente** en los entitlements de CORE; solo publica el snapshot y CORE lo recibe y aplica.
- El snapshot asociado a una suscripción es inmutable por versión: un cambio de capacidades requiere publicar una nueva versión.

## 8. Autorización e integridad

| Requisito | Regla |
| --- | --- |
| Actor | Toda operación exige un actor autenticado. |
| Tenant | Toda operación exige un tenant autenticado. El tenant se **deriva del contexto autorizado**, nunca de un identificador libre enviado por el frontend. |
| Permiso | El actor debe tener permiso explícito para la operación solicitada. |
| Versión esperada | Todo cambio exige la versión esperada del agregado. Si no coincide, se rechaza. |
| Idempotencia | Todo cambio exige clave de idempotencia. Repetir la misma clave produce el mismo resultado, sin duplicar efectos. |
| Concurrencia | Las operaciones concurrentes se resuelven con la versión del agregado (control optimista). |
| Auditoría | Todo cambio persistido genera un registro de auditoría. |
| Outbox | Todo cambio persistido genera un evento en Outbox, dentro de la misma transacción. |
| Onboarding | El alta técnica de tenant crea únicamente `onboarding_pending`. |

## 9. Criterio de habilitación de una oferta

Una oferta puede habilitarse **solo si se cumplen los seis criterios**:

| # | Criterio | Evidencia requerida |
| --- | --- | --- |
| 1 | Su versión está publicada. | Registro de la versión publicada. |
| 2 | Su snapshot de entitlements está explícito. | Snapshot versionado asociado a la oferta. |
| 3 | Su actor y tenant están autorizados. | Prueba de autorización con actor y tenant reales del contexto. |
| 4 | Su operación tiene idempotencia y versión. | Prueba de repetición con la misma clave y de conflicto de versión. |
| 5 | El cambio tiene evidencia de PostgreSQL y JetStream reales. | Resultados de pruebas contra PostgreSQL y JetStream reales (no simulados). |
| 6 | CORE recibe y aplica el cambio por contrato. | Prueba de contrato: CORE consume el evento y aplica el snapshot. |

**Bloqueo:** no se habilita una oferta con precio, moneda, periodicidad, trial, renovación automática o cobro hasta que exista una decisión posterior aprobada.

## 10. Fuera de decisión (resumen)

- No hay precios, moneda ni impuestos.
- No hay periodicidad ni trial.
- No hay renovación automática ni período de gracia.
- No hay cobros, facturas SaaS, transmisión fiscal ni ledger.
- No hay capacidades (entitlements) concretas por plan.

## 11. Lista de verificación para la aprobación

El propietario confirmó explícitamente todos los puntos siguientes el 2026-12-18:

- [x] El alcance (sección 3) es correcto y excluye billing, cobros, facturas, fiscal y ledger.
- [x] Los cuatro nombres de plan (sección 4) son los correctos.
- [x] Todos los términos de la sección 5 permanecen deshabilitados.
- [x] La tabla de transiciones (sección 6.3) es completa y correcta.
- [x] Los cinco puntos de la sección 6.5 fueron confirmados o corregidos.
- [x] Las reglas de entitlements (sección 7) son correctas.
- [x] Las reglas de autorización e integridad (sección 8) son correctas.
- [x] Los seis criterios de habilitación (sección 9) son suficientes.

## 12. Registro de aprobación

| Campo | Valor |
| --- | --- |
| Aprobador | Propietario del proyecto ENSAMBRIA |
| Cargo | Propietario del proyecto |
| Fecha | 2026-12-18 |
| Versión aprobada | 0.1 |
| Observaciones / correcciones a la sección 6.5 | Se confirman los cinco comportamientos por defecto; no se aprueban valores económicos ni capacidades concretas. Confirmación registrada en PR #81. |

## 13. Glosario

| Término | Significado |
| --- | --- |
| PLATFORM | Sistema que gestiona tenants, ofertas y suscripciones. |
| CORE | Sistema que evalúa entitlements y aplica los cambios por contrato. |
| Tenant | Cliente u organización aislada dentro de la plataforma. |
| Oferta | Combinación publicada de plan y snapshot de entitlements. |
| Snapshot de entitlements | Conjunto versionado e inmutable de capacidades de una oferta. |
| Vigencia contractual | Período durante el cual la suscripción es válida. |
| Idempotencia | Garantía de que repetir una operación con la misma clave no duplica efectos. |
| Outbox | Tabla transaccional que garantiza la publicación de eventos junto con el cambio. |
| JetStream | Sistema de mensajería usado para entregar los eventos a CORE. |
