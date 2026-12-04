# ADR-0014: Identidades TLS acotadas para node-exporter de Redis y secretos

- **Estado:** Aceptada por el propietario el 2026-11-29.
- **Fecha:** 2026-11-29
- **Ámbito:** Certificados TLS de servidor de node-exporter en las VM existentes `redis-rag` y `secretos`. No habilita identidades para otros procesos, process-exporter, aplicaciones ni otros workloads.
- **Owners:** Plataforma/SRE y owner de las VM afectadas.
- **Relación:** Resuelve de forma limitada la selección de CA pendiente en ADR-0013 para estas dos identidades de métricas; no modifica su decisión general de AWS para configuración, secretos ni workloads.

## Contexto

La configuración de métricas del host exige HTTPS con validación estricta de CA y SAN. ADR-0013 mantiene pendiente la selección de PKI para workloads distintos de PostgreSQL. El propietario autorizó expresamente usar step-ca para emitir certificados TLS de servidor dedicados a node-exporter en Redis y `secretos`, con SAN limitados a los nombres Tailscale exactos, y registrar esta decisión antes del despliegue.

## Decisión

Se utilizará la instancia existente de step-ca en `secretos` únicamente para estas dos identidades:

| VM | Etiqueta de identidad | CN y único SAN DNS | Uso |
| --- | --- | --- | --- |
| `redis-rag` | `redis-node-exporter` | `redis.tail4eafc5.ts.net` | TLS server (`sslserver`) |
| `secretos` | `secretos-node-exporter` | `secretos.tail4eafc5.ts.net` | TLS server (`sslserver`) |

El firmador verificará el nombre de identidad, CN y único SAN exactos antes de autorizar un token vinculado al CSR. No aceptará wildcard, SAN adicionales, identidades genéricas, identidades cliente ni nombres distintos. No se emitirán certificados para process-exporter bajo esta decisión.

Cada clave privada se genera y permanece en su VM. El CSR de Redis es el único material que se copia a `secretos`; solo se devuelve el certificado firmado. El CSR de `secretos` permanece local. Los certificados se validan por cadena, SAN exacto, propósito de servidor y vigencia antes de habilitar los exporters. Prometheus conserva `insecure_skip_verify: false`, verifica el CA bundle aprobado y comprueba el nombre Tailscale aunque conecte a una IP privada.

Los exporters escuchan exclusivamente en la interfaz Tailscale. La autorización HTTP Basic Auth permanece habilitada y usa una contraseña distinta por VM; los valores y hashes se almacenan solo en los hosts. No se modifica el servicio Redis, la red, los grupos de seguridad ni servicios AWS.

## Consecuencias

- La lista de identidades permitidas del firmador se amplía solo con `redis-node-exporter` y `secretos-node-exporter`, ambas limitadas por CN/SAN exactos.
- Reutilizar certificados o claves de Redis/step-ca queda descartado; también queda descartado desactivar TLS o la validación de CA/SAN.
- Esta decisión no resuelve PKI para otras VM, servicios, process-exporter ni aplicaciones; cada alcance requiere su propia decisión.
- La emisión existente limita los certificados a 720 horas. El despliegue debe verificar el mecanismo de renovación y recuperación antes de declarar producción; no se afirma capacidad de producción por esta ADR.

## Aceptación operativa

Para cada VM se valida el CSR y el certificado emitido, incluyendo cadena, CN/SAN exactos, `sslserver` y vigencia. Se prueba una conexión autorizada, rechazo por credencial incorrecta, rechazo por CA equivocada y rechazo por nombre TLS incorrecto. Los listeners deben permanecer en la IP Tailscale. No se registra material secreto ni se entrega al repositorio.
