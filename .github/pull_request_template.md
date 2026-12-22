# Pull Request

## Alcance

<!-- Describe el problema y los cambios incluidos. -->

## Criterios de aceptación

- [ ] <!-- Criterio observable y verificable. -->

## Trazabilidad obligatoria para cada cambio

Aplica la [regla normativa de trazabilidad](../docs/rules/ENSAMBRIA_Requirement_to_Acceptance_Traceability.md).

Antes de implementar o revisar, vincula el alcance a la cadena canónica:
`REQUERIMIENTO → PRD → ROADMAP → CRITERIOS → IMPLEMENTACIÓN → PRUEBAS → EVIDENCIA → ACEPTACIÓN`

Registra cada criterio en `CRITERIOS.md` con ID estable, estado
`PENDIENTE`, `IMPLEMENTADO` o `VERIFICADO`, y su método de prueba. Enlaza
la regla normativa y el requisito aplicable (sin inventar RF para controles
transversales), la fase/owner, los archivos/PR, las pruebas realmente
ejecutadas y su evidencia reproducible (SHA, run/job y resultado). La fusión
de un PR acredita integración, no verificación; un criterio verificado no
acepta una subfase; una subfase aceptada no acepta la fase completa. La
aceptación formal requiere todos los criterios obligatorios verificados y
aprobación explícita del propietario.

## Riesgos, decisiones y bloqueos

- Riesgos:
- Decisiones/ADR afectados:
- Bloqueos o aprobaciones pendientes:

## Validación

- Comandos ejecutados y resultados:
- Checks de CI del PR:
- Casos no ejecutados y motivo:

## Seguridad, privacidad y datos

- [ ] Revisé autorización, aislamiento tenant/sucursal y redacción cuando aplican.
- [ ] No incluí secretos, datos personales ni archivos locales sensibles.
- [ ] Revisé migraciones, contratos, eventos y efectos externos cuando aplican.

## Documentación y revisión

- [ ] Actualicé la documentación propietaria del cambio.
- [ ] Revisé el diff completo, los cambios de workflow y la presencia de secretos.
- [ ] Solicité revisión independiente cuando la exigen el riesgo o las reglas aplicables; la auto-revisión no se presenta como aprobación independiente.
