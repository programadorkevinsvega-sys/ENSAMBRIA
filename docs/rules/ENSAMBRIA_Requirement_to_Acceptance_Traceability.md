# ENSAMBRIA — Cadena de trazabilidad de requisito a aceptación

**Tipo:** regla normativa transversal de ingeniería y gobierno
**Aplicación:** todo el repositorio, fases, subfases, backends, frontends,
módulos, workers, infraestructura, documentación, pruebas y agentes
**Autoridad:** complementa el requerimiento, el PRD, el roadmap, los criterios
de aceptación y los estándares especializados. No crea requisitos de producto
ni reemplaza el ownership de esas fuentes.

## 1. Cadena obligatoria

Toda tarea que defina, modifique, implemente, revise, verifique o acepte
requisitos, arquitectura, código, infraestructura, controles, documentación
o pruebas DEBE conservar y enlazar esta cadena, en este orden:

`REQUERIMIENTO → PRD → ROADMAP → CRITERIOS → IMPLEMENTACIÓN → PRUEBAS → EVIDENCIA → ACEPTACIÓN`

La cadena no es decorativa ni un listado orientativo. Cada cambio debe poder
recorrerse desde su fuente normativa hasta la aceptación explícita, sin saltar
etapas ni inferir una etapa a partir de otra.

## 2. Responsabilidad de cada eslabón

1. **REQUERIMIENTO** — `docs/requerimiento.md` conserva el alcance normativo,
   las reglas aprobadas y los criterios de cierre de fase.
2. **PRD** — `docs/PRD.md` organiza los requisitos funcionales y no
   funcionales del producto, identificadores, fuentes y fases. No crea
   funcionalidades que no estén respaldadas por el requerimiento.
3. **ROADMAP** — `ROADMAP.md` asigna fase/subfase, orden, dependencias y
   responsables. No convierte planificación en implementación.
4. **CRITERIOS** — `CRITERIOS.md` conserva los IDs estables, descripción
   observable, método de comprobación, estado y referencias de evidencia.
5. **IMPLEMENTACIÓN** — los cambios reales se identifican por rutas, PR y
   commit integrado en la rama objetivo.
6. **PRUEBAS** — se identifican escenarios, comandos/suites aplicables y
   resultados de ejecuciones reales. Una prueba escrita no está ejecutada.
7. **EVIDENCIA** — se conserva salida reproducible, SHA exacto, workflow,
   run/job, entorno, resultado y artefacto cuando corresponda.
8. **ACEPTACIÓN** — la realiza el propietario autorizado después de verificar
   todos los criterios obligatorios del alcance y revisar sus evidencias.

## 3. Reglas normativas transversales y N/A

Los controles de arquitectura, seguridad, privacidad, datos, observabilidad,
rendimiento, operación, accesibilidad, calidad documental y gobierno GitHub
también deben trazarse. Cada estándar especializado de `docs/rules/` conserva
su ámbito y autoridad técnica.

Cuando una regla normativa no sea un requisito funcional de producto:

- No inventar un RF ni alterar el alcance del PRD.
- Identificar el archivo, sección y control normativo exactos.
- Vincular ese control al roadmap, owner y criterio estable correspondiente
  en `CRITERIOS.md`.
- Registrar un N/A solo cuando esté justificado por el caso, el owner y la
  evidencia de no aplicabilidad.
- Si un control no tiene criterio comprobable, crearlo y obtener la
  aprobación exigida antes de implementar el alcance dependiente.

## 4. Estados que no se pueden confundir

`CRITERIOS.md` utiliza exclusivamente estos estados:

- **PENDIENTE:** comportamiento no implementado, prueba no ejecutada,
  bloqueo abierto o evidencia insuficiente.
- **IMPLEMENTADO:** el cambio existe y está integrado en la rama objetivo.
  No demuestra por sí mismo que haya pasado las pruebas.
- **VERIFICADO:** la prueba correspondiente fue ejecutada y aprobada; existe
  evidencia reproducible que identifica escenario, resultado y SHA/run.

Un PR fusionado acredita integración, no verificación. Un check verde solo
verifica los criterios y escenarios que realmente cubrió; no se extiende a
requisitos no ejecutados. Un criterio verificado no acepta automáticamente
una subfase. Una subfase aceptada no acepta la fase completa.

## 5. Evidencia mínima y aceptación formal

Para cada criterio que se marque VERIFICADO, registrar:

- ID del criterio y requisito/regla normativa de origen.
- Fase/subfase, owner y descripción del escenario.
- Prueba, comando o workflow realmente ejecutado.
- Estado final PASS/FAIL, salida relevante y motivo de cualquier caso
  bloqueado o no aplicable.
- SHA probado y, cuando provenga de CI, URL de workflow, run y job.
- Entorno y dependencias reales utilizadas cuando sean relevantes.

La fase o subfase permanece ABIERTA mientras exista un criterio obligatorio
en PENDIENTE o IMPLEMENTADO sin verificación. La aceptación formal exige
evidencia de todos los criterios obligatorios y aprobación explícita del
propietario. No se mueven, eliminan, rebajan ni aplazan criterios sin la
autorización requerida.

## 6. Aplicación a cambios y revisiones

Antes de implementar, documentar el requisito, el diseño, los criterios
numerados y cómo se verificará cada uno; esperar la aprobación exigida por
`AGENTS.md` y `CLAUDE.md`. Durante la revisión, rechazar afirmaciones de
cumplimiento que no enlacen la cadena o que confundan implementación,
verificación y aceptación.

La plantilla de PR, los perfiles de agentes y las Skills deben informar las
referencias concretas de cada eslabón afectado. La documentación de estado
debe actualizarse en el mismo cambio cuando se integren PRs o se produzca
nueva evidencia. Las fuentes normativas y técnicas se actualizan sin
duplicar ni contradecir el alcance de sus documentos propietarios.
