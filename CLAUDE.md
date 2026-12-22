# Cierre de fases

1. Antes de programar una fase o subfase, escribe sus criterios de
   aceptación numerados (F2.1-C1, C2...) y cómo se comprueba cada uno.
   Espera mi aprobación. Después no se cambian sin mi permiso.
2. Mantén [CRITERIOS.md](CRITERIOS.md) con cada criterio en: PENDIENTE, IMPLEMENTADO
   o VERIFICADO.
3. VERIFICADO exige evidencia: prueba ejecutada con su salida, o pasos
   que yo pueda repetir. Leer el código no basta.
4. Un mock, stub, TODO o función sin conectar cuenta como PENDIENTE.
5. No puedes declarar una fase cerrada ni abrir la siguiente si queda
   un criterio sin VERIFICAR, incluidas las fases anteriores.
6. No muevas, borres ni aplaces criterios por tu cuenta. Si uno está
   bloqueado, dímelo y la fase queda ABIERTA.

## Cadena transversal obligatoria de trazabilidad y aceptación

Consulta y aplica la [regla normativa de trazabilidad de requisito a aceptación](docs/rules/ENSAMBRIA_Requirement_to_Acceptance_Traceability.md). Toda tarea que defina, modifique, implemente, revise o acepte requisitos,
arquitectura, código, infraestructura, controles, documentación o pruebas
DEBE conservar y enlazar esta cadena canónica:

`REQUERIMIENTO → PRD → ROADMAP → CRITERIOS → IMPLEMENTACIÓN → PRUEBAS → EVIDENCIA → ACEPTACIÓN`

- **REQUERIMIENTO:** `docs/requerimiento.md` es la fuente normativa del
  alcance y de las reglas aprobadas.
- **PRD:** `docs/PRD.md` organiza los requisitos de producto (RF/RNF) y sus
  fuentes; no inventa ni sustituye alcance aprobado.
- **ROADMAP:** `ROADMAP.md` asigna fase/subfase, orden, dependencias y owners.
- **CRITERIOS:** `CRITERIOS.md` conserva IDs estables, método de comprobación,
  estado permitido y enlaces de evidencia.
- **IMPLEMENTACIÓN:** el cambio real queda identificado por rutas y PR/commit.
- **PRUEBAS:** se identifica el escenario, comando/suite y resultado ejecutado.
- **EVIDENCIA:** se enlaza la salida reproducible, SHA exacto, workflow/run/job
  y entorno; los checks omitidos, pendientes o no ejecutados no pasan.
- **ACEPTACIÓN:** corresponde al propietario y solo se registra cuando todos
  los criterios obligatorios del alcance están verificados.

Las reglas técnicas, de seguridad, privacidad, arquitectura, operación y
calidad también forman parte de la trazabilidad. Cuando una regla normativa
no sea un requisito funcional de producto, NO se inventa un RF: se cita el
documento/sección normativa, se mapea al criterio de fase correspondiente
en `CRITERIOS.md` y se justifica explícitamente cualquier N/A.

Los estados no son intercambiables: **PENDIENTE** significa que falta
implementación, ejecución o evidencia; **IMPLEMENTADO** significa que el
cambio está integrado, no que haya sido probado; **VERIFICADO** exige una
prueba ejecutada y aprobada con evidencia. Fusionar un PR no verifica por sí
mismo el requisito; verificar un criterio no acepta toda la subfase; aceptar
una subfase no acepta la fase completa. Ningún agente puede saltar etapas,
rebajar estados ni declarar aceptación sin la evidencia y aprobación exigidas.
