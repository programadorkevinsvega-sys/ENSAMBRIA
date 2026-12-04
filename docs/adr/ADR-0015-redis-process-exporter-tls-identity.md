# ADR-0015: Identidad TLS acotada para process-exporter de Redis

- **Estado:** Aceptada por el propietario el 2026-11-29.
- **Fecha:** 2026-11-29
- **Ámbito:** Certificado TLS de servidor para `process-exporter` en la VM existente `redis-rag`. No habilita identidades para aplicaciones, Alloy/Loki, otros exporters ni otros workloads.
- **Owners:** Plataforma/SRE y owner de la VM afectada.
- **Relación:** Complementa ADR-0014 para completar la observabilidad de procesos de Redis; no amplía la selección general de PKI pendiente en ADR-0013.

## Contexto

La revisión de la VM confirmó que `redis-native.service`, el Redis exporter y
node-exporter están activos, pero que falta
`ensambria-redis-process-exporter.service`. El propietario autorizó emitir una
identidad TLS de servidor dedicada y limitada para instalarlo sin reutilizar
claves ni certificados existentes.

## Decisión

La instancia existente de step-ca emitirá únicamente la identidad
`redis-process-exporter`, con CN y único SAN DNS
`redis.tail4eafc5.ts.net`, propósito `sslserver` y vigencia máxima de 720
horas.

La clave privada se genera y permanece en `redis-rag`. Solo su CSR viaja a
`secretos`; vuelve únicamente la cadena de certificado firmada. El firmador
validará exactamente identidad, CN y único SAN antes de emitir un token para el
CSR. Quedan prohibidos wildcard, SAN adicionales, identidades de cliente,
identidades genéricas y reutilizar el certificado o clave de Redis,
node-exporter o cualquier otro proceso.

El servicio escucha solo en la dirección Tailscale privada, exige TLS y HTTP
Basic Auth con un secreto específico de process-exporter. Prometheus valida CA
y SAN sin `insecure_skip_verify`; las métricas se limitan a una allowlist fija
de procesos de infraestructura. El despliegue no reinicia ni reconfigura
`redis-native.service` salvo una dependencia observada y justificada.

Alloy/Loki queda fuera de esta ADR: requiere endpoint HTTPS, CA de servidor y
una identidad mTLS de cliente dedicada, que todavía no fueron proporcionados.

## Consecuencias

- El firmador acepta solo `redis-process-exporter` adicionalmente a las
  identidades ya aceptadas.
- El despliegue debe validar cadena, CN/SAN, propósito de servidor y vigencia;
  además de requests autorizadas, credencial incorrecta, CA errónea y nombre
  TLS erróneo.
- Los logs y etiquetas no incorporan secretos, PII ni cardinalidad no acotada.
- Esta decisión no aprueba ni instala Alloy/Loki, ni modifica redes, Security
  Groups, Redis, AWS o identidades de otros workloads.

## Aceptación operativa

Se habilita `ensambria-redis-process-exporter.service` solo tras comprobar el
listener privado, la allowlist de procesos y las métricas de proceso desde el
Prometheus autorizado. La validación incluye la configuración de scrape central
y la recuperación del exporter sin afectar el servicio Redis.
