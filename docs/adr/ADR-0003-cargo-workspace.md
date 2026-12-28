# ADR-0003: Workspace Cargo único en la raíz y unidades de despliegue independientes

- **Estado del repositorio al 2026-11-26:** `Cargo.toml` existe en la raíz con crates backend, contracts y técnicos de Fase 1; la CI del `main` actual los compila/prueba. Las observaciones históricas del contexto de abajo no describen este worktree. La composición actual todavía debe reconciliarse con ADR-0012: hay bounded contexts funcionales implementados dentro de crates de backend compartidos, aunque ADR-0012 exige crate propietario y `*-contracts` por módulo.
- **Estado:** diseño aceptado expresamente por el propietario el 2026-11-11; materialización ejecutable reservada para la fase de implementación
- **Fecha:** 2026-11-10
- **Ámbito:** composición de Rust para CORE, BUSINESS, PLATFORM, PUBLIC y BFF público si aplica
- **Fuentes normativas:** [contrato arquitectónico](../../ARCHITECTURE_RULES.md), [requerimiento ENSAMBRIA](../requerimiento.md)

## Contexto comprobado

La arquitectura objetivo define cuatro backends Rust como monolitos modulares, con ownership de dominio y despliegues independientes. Compartir compilación no debe fusionar identidades, procesos, configuración, imágenes ni responsabilidades operativas.

En el corte histórico que originó este ADR, el manifiesto raíz `Cargo.toml` se inspeccionó así:

- paquete `[package]` llamado `ENSAMBRIA`, versión `0.1.0`, edición `2024`;
- no declara `[workspace]`, dependencias ni target mediante `src/main.rs`, `src/lib.rs`, `[lib]`, `[[bin]]` u otra ruta;
- no hay crates/backend funcionales declarados por este manifiesto.

La verificación ejecutada fue `cargo metadata --no-deps --format-version 1`. Falló con código de salida 101 porque el manifiesto declara un paquete sin targets. Por ello, en ese corte no se podía afirmar que el workspace estuviera configurado, tuviera miembros definidos o pudiera construir alguno de los cuatro backends. Esa ejecución no describe el estado actual. Tras el reinicio, `Cargo.toml` y los paquetes Rust no están presentes; no se ejecutó `cargo metadata` en el worktree actual.

## Decisión arquitectónica

1. El único workspace Cargo se declara en `Cargo.toml` en la raíz del repositorio. La forma virtual o con paquete raíz legítimo se determina al crear el primer miembro funcional; no cambia el requisito de un solo workspace.
2. No crear crates vacíos, targets ficticios, bins placeholder, bibliotecas técnicas sin uso ni manifests para aparentar que los cuatro backends ya existen.
3. Agregar cada paquete al workspace solo cuando implemente una unidad real, con identidad, ownership y pruebas propios. Cada backend y el BFF público independiente, si corresponde, conserva configuración de build, artefacto ejecutable, imagen/binario, puertos, secretos y operación de despliegue separados.
4. Compartir workspace o crates neutrales no autoriza imports de implementación ni acceso cruzado a tablas. La composición debe mantener contratos y dirección de dependencias del monolito modular.
5. El workspace facilita resolver dependencias y compilar en una raíz; no implica que todos los paquetes se construyan en una sola imagen o arranquen en un mismo proceso.

### Dirección de dependencias y composición

- Cada módulo conserva sus capas Domain, Application, Adapters e Infrastructure. Domain no depende de capas externas ni de otro módulo. Application depende de Domain y define puertos/casos de uso. Adapters implementa los puertos y puede depender de contratos estables y bibliotecas técnicas neutrales. Infrastructure/composition root construye el grafo, configura un pool SQLx con usuario PostgreSQL propio por cada módulo propietario, incluso si varios módulos comparten proceso, y conecta adapters sin trasladar reglas de dominio.
- Un módulo consume otro módulo o backend únicamente por su contrato publicado; se prohíben imports de implementación, consultas a tablas ajenas y joins entre schemas de ownership distinto.
- Las bibliotecas compartidas se limitan a primitivas técnicas sin modelos/reglas de negocio. Los crates de contrato pertenecen a los bounded contexts propietarios y no contienen lógica de dominio ajena.
- Los BFF y frontends dependen de contratos HTTP/OpenAPI o gRPC autorizados, nunca de repositorios, tablas, NATS, Redis ni lógica interna del módulo.
- La estructura objetivo completa está definida en [ARCHITECTURE_RULES.md](../../ARCHITECTURE_RULES.md) y el diseño de los contextos en [modelo de dominios y estructura objetivo](../arquitectura-dominios.md). Es un mapa documental, no una orden de crear todos esos directorios o paquetes en Fase 0.

## Cómo resolver la diferencia entre objetivo y estado actual

En Fase 0 se registra la composición objetivo y el manifiesto actual, sin adelantar implementación. La comprobación de aceptación se hace cuando exista al menos un paquete ejecutable legítimo:

1. `cargo metadata --no-deps --format-version 1` debe completarse y mostrar la raíz esperada, un único workspace y cada miembro funcional presente con su manifest/target real.
2. Revisar la composición declarada contra el mapa de ownership: ningún dominio o frontend se cuenta como backend adicional; no hay workspace anidado ni miembro ficticio.
3. Para cada backend que se haya implementado, ejecutar su build y pruebas con su selección de paquete, revisar que produzca un binario/artefacto identificable y que la configuración de despliegue construya una unidad separada. El BFF independiente se valida como unidad separada solo cuando exista.
4. Revisar CI, Dockerfiles/manifiestos del componente y contratos para confirmar que no se genera una imagen que arranque varios backends. `cargo metadata` por sí solo no demuestra independencia de despliegue ni aceptación arquitectónica.
5. Hasta que haya targets válidos, el fallo actual de `cargo metadata` es evidencia del estado del manifiesto, no una razón para crear scaffolding durante Fase 0. La composición futura queda pendiente de un cambio de implementación con artefactos reales.

## Alternativas consideradas

1. Crear ya cuatro crates mínimos, vacíos o placeholder: descartada; no demuestra arquitectura y contradice la separación entre Fase 0 documental y runtime.
2. Un workspace por backend: descartada por la obligación de workspace Cargo único en la raíz.
3. Un único paquete/proceso que aloje y despliegue todos los backends: descartada; confunde composición de compilación con límites de despliegue y ownership.
4. Workspace raíz que incorpore paquetes legítimos gradualmente y preserve binarios/despliegues separados: decisión del requerimiento.

## Consecuencias y pendientes

- El requisito arquitectónico puede estar decidido documentalmente antes de completarse la estructura ejecutable. El inventario vigente distingue los crates reales de Fase 1 y las brechas de composición frente a ADR-0012.
- Antes de implementar backend Rust, se necesita definir el primer paquete real, su target, dependencias, pruebas, composición y modo de build sin crear código fuera del roadmap.
- No se afirma que Edition 2024, el toolchain, la compatibilidad de dependencias o CI estén validados; la metadata falla antes de permitir esa comprobación.
- El nombre y versión actuales del paquete raíz son datos comprobados, no decisiones aprobadas sobre naming/versionado de los futuros backends.

## Estado de aceptación y aspectos pendientes

El workspace único en la raíz y los despliegues independientes son decisiones ya fijadas por el requerimiento y fueron aceptados documentalmente por el propietario el 2026-11-11. No se ratifica una alternativa arquitectónica ni se declara que Cargo tenga un workspace ejecutable.

La selección entre workspace virtual y paquete raíz con target legítimo se resuelve según la composición funcional presente. El estado actual sí tiene manifiesto raíz y paquetes Rust. La aceptación de ADR-0012 requiere además crates de implementación y contratos separados para cada bounded context funcional, composición correcta en `cargo xtask architecture`, build/test por paquete y unidades de despliegue independientes; ver el registro actual de Fase 0 para resultados y brechas. La falta de `cargo` local en el entorno de auditoría no se presenta como un resultado de `cargo metadata`.

## Referencias

- [Requerimiento ENSAMBRIA](../requerimiento.md)
- [Contrato de arquitectura](../../ARCHITECTURE_RULES.md)
- [Registro de Fase 0](../registro-fase-0-descubrimiento-arquitectura.md)

## Enmienda normativa — granularidad de crate por módulo (ADR-0012)

ADR-0012 precisa la decisión de este ADR sin cambiar el requisito de un único workspace Cargo raíz ni los cuatro backends. Cada bounded context/módulo funcional implementado tendrá un crate propietario y un crate `*-contracts` separado. Los demás módulos consumen exclusivamente el crate contracts, nunca el crate de implementación. La composición en memoria inyecta una implementación del trait público. Protobuf versionado se define desde el inicio y Tonic es un adapter futuro al separar procesos.

La alternativa de un único crate por backend ya no es válida como materialización de módulos funcionales. No se crean crates vacíos para módulos no implementados. El grafo de Cargo y el compilador son la defensa primaria; `cargo metadata` y cargo-deny/cargo-modules verifican el grafo y las políticas. Véase [ADR-0012](ADR-0012-fronteras-modulares-y-cumplimiento-arquitectonico.md).
