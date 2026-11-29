# Central VM host-metrics deployment
Objective: deploy Prometheus/Grafana on `nginx-rag` and collect host metrics from the existing ENSAMBRIA VMs only.
Branch: `infra/local-worktree-checkpoint-2026-11-27`; delivery: `ask-on-risk`; checks: YAML/JSON validation, `promtool`, systemd, live Prometheus targets and Grafana provisioning.

## Specs

### S1 — VM-only scope
User requirement (verbatim):
> por el momento queremos recoger las metricas de las vm que ya tenemos desplegadas y de los servicios ejemplo ya tenemos postgres, redis, nats, la vm secretos dond esta step-ca esas vm ya las tenemos corriendo entonces debemos recoger las mtricas completas de esas vm. entonces la configuracion de cada vm la debes de crear dentro de infra/vm ojo solo de las metricas de las vm no de las aplicaciones todavia

Acceptance: monitor the existing PostgreSQL, Redis, NATS, and `secretos` VMs; collect host metrics only. Do not configure application HTTP metrics or invent application labels/data. Keep VM scrape definitions under `infra/vm/` and central Prometheus/Grafana config under `infra/observability/central/`.

### S2 — Authorized destinations and session
User requirement (verbatim):
> ahora necesito que despliegues eso en cada vm pasa primero cada carpeta s us vm si no recuerda que para entrar a la vm es ssh ubuntu@nats, postgres, nginx-rag, secretos, redis

User confirmation (verbatim):
> ya complete la verificacion en tailscale.

Account correction (verbatim):
> para secretos es root@secretos

Acceptance: use only the authorized SSH aliases and account per host (`root@secretos` for `secretos`); do not bypass a Tailscale SSH policy denial. Central Prometheus/Grafana belongs on the existing `nginx-rag` VM.

### S3 — Network and secret safety
Carry forward the explicit user constraints: keep all monitoring/exporter listeners private (VPC/Tailscale; never public), do not create or open Security Group rules without verified ownership, preserve strict TLS CA/SAN checks where configured, and never print or commit passwords, hashes, private keys, or certificates. Do not change Redis service behavior or unrelated VM services.

Acceptance: verify effective bind addresses and firewall/listeners after deployment; do not claim a private route is active without an observed probe.

### S4 — Dashboard and central collection
Use the owner-provided dashboard already present at `infra/observability/central/grafana/dashboards/ensambria-multi-app-overview.json`; preserve its content. Configure Grafana provisioning to load it and Prometheus as its data source. Host panels must be populated from the requested VM metrics; application panels remain empty until separately authorized.

Acceptance: central Prometheus loads the rendered VM scrape files, Prometheus targets for reachable VMs are `UP`, and Grafana provisions the specified dashboard. Do not claim application metrics are collected.

### S5 — Host metric coverage
Verify node-exporter metrics for CPU, memory, cached/buffer memory, load, filesystem, disk I/O, network I/O, and uname on every VM whose access and safe configuration permit. Process-exporter is optional; do not expand into application metrics.

Acceptance: query representative metrics from each reachable VM and record missing or blocked hosts explicitly.

### S6 — Narrow exporter TLS CA scope
Owner-approved proposal:
> ¿Autorizás extender step-ca para emitir certificados TLS server dedicados de node-exporter para Redis y secretos, con SAN restringidos a sus nombres Tailscale, y documentar esa decisión antes de desplegarlos?

Owner response (verbatim):
> si

Acceptance: first record an accepted ADR resolving the pending CA choice only for the Redis and `secretos` node-exporter TLS server identities. The identities must have one exact DNS SAN each: `redis.tail4eafc5.ts.net` and `secretos.tail4eafc5.ts.net`, respectively, with server-auth purpose. Generate each private key and CSR on its VM; transfer only the Redis CSR to `secretos`, return only its signed certificate chain, and keep the `secretos` key local. Enforce exact CN/SAN allowlisting, strict CA/SAN/validity/purpose verification, and do not broaden to wildcard, generic, process-exporter, application, or other workload identities.

### S7 — Complete Redis process observability
User requirement (verbatim):
> vamos con todo esto - ensambria-redis-process-exporter.service
> - Su listener y métricas de procesos
>
> Esto no se arregla reiniciando Redis: la unidad del process-exporter no está instalada en la VM. Además, Alloy/Loki sigue pendiente por diseño hasta configurar su endpoint e identidad mTLS.
>
> ## Key Learnings:
>
> 1. Redis está operativo, pero su observabilidad está incompleta: falta process-exporter.
>   debe de estar operando al 100% con todod

User approval (verbatim):
> si

Acceptance: record a narrowly scoped ADR before changing the signer. Issue only `redis-process-exporter` as a TLS server identity with CN and sole DNS SAN `redis.tail4eafc5.ts.net`; generate and retain its private key on Redis, and transfer only its CSR to `secretos`. Install and enable `ensambria-redis-process-exporter.service` with TLS, Basic Auth, a private Tailscale listener, and an allowlisted process configuration. Add a strictly verified central Prometheus scrape job and prove authorized metrics, 401 for invalid credentials, CA/SAN rejection, and process metric availability. Do not restart or reconfigure `redis-native.service` unless required by an observed dependency. Alloy/Loki remains blocked until its endpoint, CA, and dedicated mTLS identity are provided.

## Tasks
- T1 — S1,S3,S4: deploy central Prometheus and Grafana on `nginx-rag`, private binds only; route inline; status: complete; commit: pending.
- T2 — S1,S3,S4,S5: render and install central scrape configs for PostgreSQL and NATS; route inline; status: complete for PostgreSQL and NATS; commit: pending.
- T3 — S1,S3,S5,S6: provision node-exporter on Redis if absent, without changing Redis; route inline; status: complete; commit: pending.
- T4 — S1,S2,S3,S5,S6: provision node-exporter on `secretos`; route inline; status: complete; commit: pending.
- T5 — S1,S3,S4,S5: validate live targets, host metrics, datasource/dashboard provisioning, private listeners, and report gaps; route inline; status: complete; commit: pending.
- T6 — S2,S3,S4,S7: deploy Redis process-exporter and its central private scrape; route: inline; trigger evidence: high-risk item 5 (VM service, PKI, and monitoring deployment); status: complete — target, metrics, and TLS/Basic Auth checks observed; commit: pending.

## Log
- L1 (2026-11-29): User requested verbatim: “ahora necesito que despliegues eso en cada vm pasa primero cada carpeta s us vm si no recuerda que para entrar a la vm es ssh ubuntu@nats, postgres, nginx-rag, secretos, redis”. User later confirmed: “ya complete la verificacion en tailscale.”
- L2 (2026-11-29): Existing local assets are untracked owner work and must be preserved. Branch confirmed as `infra/local-worktree-checkpoint-2026-11-27`. Read-only SSH to `secretos` still returned `tailnet policy does not permit you to SSH as user "ubuntu"`; no remote mutations have occurred.
- L3 (2026-11-29): Installed Prometheus 3.13.5 and Grafana OSS 13.3.2 on `nginx-rag`. Prometheus binds only to `127.0.0.1:9090`; Grafana binds only to `100.71.13.34:3000`; Nginx and firewall rules were not changed. The owner dashboard and Prometheus datasource are provisioned and verified by Grafana API.
- L4 (2026-11-29): PostgreSQL and NATS node/process exporter targets are `UP`; all 15 required node metric families were queried for both VMs. NATS exporter credentials use distinct random passwords kept in root/Prometheus-only files; Basic Auth hashes stay on NATS. NATS TLS CA verification and SAN are valid. The application HTTP metric query returns zero series, as intended.
- L5 (2026-11-29): Fixed scrape configuration format after `promtool` rejected the original external-directory glob and a raw YAML sequence. Imported scrape files now wrap jobs in `scrape_configs:` and use `vm-*.yml` beside the main Prometheus config; `promtool check config` passes.
- L6 (2026-11-29): Redis host exporter deployment is not safe to complete yet: its documented design requires a dedicated HTTPS node-exporter cert/key, but current runtime has no node-exporter binary and the repo has no authorized initial certificate-signing path that bypasses neither `secretos` ACL nor identity separation. Existing Redis service metrics on 9121 remain intentionally out of VM-only scope. `secretos` SSH remains ACL-denied.
- L7 (2026-11-29): Revalidated after the owner's Tailscale confirmation. From the operator's Tailscale client, `http://100.71.13.34:3000/api/health` is reachable and reports Grafana 13.3.2. Central `promtool check config` succeeds; both services are active; targets are all `UP` (`prometheus`, PostgreSQL node/process, NATS node/process). PromQL returned all 15 requested node metric families on PostgreSQL and NATS; process-exporter counts were 18 and 16 series. Grafana datasource/dashboard API reads succeeded, binds remain `127.0.0.1:9090` and `100.71.13.34:3000`, and its admin-password file is mode 0600 root:root. A fresh `ssh ubuntu@secretos` still returned `tailnet policy does not permit you to SSH as user "ubuntu"`. Redis SSH works, but node-exporter and process-exporter remain inactive; only the out-of-scope Redis service exporter listens at `100.83.115.18:9121`. Local YAML/JSON parsing and whitespace scans pass. T3/T4 therefore remain blocked; T5 partial.
- L8 (2026-11-29): Owner corrected the SSH account for `secretos`: “para secretos es root@secretos”. `ssh root@secretos` succeeds. The host is Ubuntu 26.04.1 with Tailscale address `100.108.65.52`; its `step-ca-step-ca-1` Docker container is healthy. The `ensambria-step-ca` systemd unit reports failed, so container health—not that unit—is the current CA health evidence. No host exporter is installed yet. T4 is reopened/in progress; the signing helper currently allowlists PostgreSQL identities only, so no exporter CSR has been signed and CA policy has not been changed.
- L9 (2026-11-29): Read-only standards review found that ADR-0013 selected step-ca for PostgreSQL staging and leaves CA selection for other workloads pending (`docs/adr/ADR-0013-aws-configuration-secrets-mtls.md:31-36,70-75`). The installed `sign-step-ca-csr` allowlist also rejects node-exporter identities (`infra/step-ca/sign-csr.sh:23-52`). The generic enrollment guide's CSR procedure is not approval to extend the CA scope. Keep node-exporter uninstalled on Redis and `secretos`, do not sign or copy CSR/certificate material, and request the owner's decision on the exporter CA/identity scope.
- L10 (2026-11-29): Owner approved the proposal verbatim with “si”: extend step-ca only for dedicated node-exporter TLS server certificates for Redis and `secretos`, SAN-restricted to each VM's verified Tailscale DNS name, and document the decision before deployment. T3/T4 reopened; implement the ADR and exact signer allowlist before issuing any certificate.
- L11 (2026-11-29): Recorded the owner's CA-scope approval as accepted ADR-0014, updated ADR-0013 to point to the narrow exception, and indexed ADR-0014 in `docs/registro-fase-0-descubrimiento-arquitectura.md`. No signer or VM runtime was changed before the ADR was present. Continue with the exact-identity signer implementation and the approved initial issuance flow only.
- L12 (2026-11-29): Added exact CN/sole-DNS-SAN signer cases for `redis-node-exporter` and `secretos-node-exporter`, plus host node-exporter service/web templates under `infra/vm`; the Redis scrape template now omits the unapproved optional process-exporter job. Before the change, both valid host CSRs were rejected as unsupported identities (observed RED). Official node_exporter 1.13.1 was downloaded locally and its SHA-256 matched the official release page. `bash -n`, YAML/JSON parsing, whitespace checks, and `systemd-analyze verify` with a temporary executable stub pass. The first unit check using the not-yet-installed local `/usr/local/bin/node_exporter` failed as expected; the VM binaries are not deployed yet. No certificate was signed and no exporter is installed yet.
- L13 (2026-11-29): Deployed the approved signer allowlist to `secretos`. The first issuance attempt exposed a step-ca token/SAN mismatch: `ca token --san dns:<name>` produced a token that rejected the CSR's DNS SAN. Changing only the new exact exporter identities to raw DNS token SAN values made issuance succeed; both issued certificates have the approved sole SAN, `sslserver` purpose, and 720-hour validity.
- L14 (2026-11-29): Installed node_exporter 1.13.1 and `apache2-utils` on Redis and `secretos`. Exporter certificate/key copies are isolated in `/etc/ensambria/node-exporter` with a dedicated service group, rather than opening traversal access to broader service credential directories. Each exporter is systemd-managed, TLS/Basic-auth protected, and bound only to its Tailscale address (`100.83.115.18:9100`, `100.108.65.52:9100`). Central Prometheus now has private TLS scrape jobs and root-owned password files; both targets are `UP`. PromQL returned all 15 required node metric families per host. Authorized requests succeed; invalid Basic credentials return 401; incorrect CA and incorrect server name are rejected.
- L15 (2026-11-29): Owner required Redis observability to operate fully and approved the proposed narrow CA extension for a dedicated Redis process-exporter identity with “si”. T6 reopened for the missing process-exporter only. Alloy/Loki remains independently blocked by the absent endpoint, CA, and dedicated mTLS identity; do not infer or create them.
- L16 (2026-11-29): Added accepted ADR-0015 and exact `redis-process-exporter` signer allowlist. Observed RED with the prior deployed signer (unsupported identity), then deployed the signer, generated the private key only on Redis, issued a 720-hour server certificate with the approved sole SAN, and installed process-exporter 0.8.7 after SHA-256 verification. `ensambria-redis-process-exporter.service` is active and listens privately on `100.83.115.18:9101`; unauthenticated local access is rejected. A first central scrape template duplicated the existing Redis node job; it was replaced with a process-only template and `promtool check config` then passed. Prometheus does not support reload on this VM, so it was restarted. Its immediate `up{job="ensambria-redis-processes"}` query remained empty; investigate the target state and scrape error before claiming T6 complete. Do not resume Alloy/Loki without its endpoint, CA, and dedicated client identity.

- L17 (2026-11-29): On `nginx-rag`, `/api/v1/targets?state=any` reports `ensambria-redis-processes` as `up` with no scrape error; recent Prometheus logs show a clean restart and configuration load. PromQL returns `up=1` and `namedprocess_namegroup_cpu_seconds_total` for the Redis process allowlist. A direct TLS/Basic-Auth request from `nginx-rag` returns HTTP 200; invalid credentials return 401; the system CA rejects the service certificate; and the correct CA with the IP as TLS server name rejects the certificate. No Redis, firewall, Security Group, or Alloy/Loki change was made. T6 is complete.

- L18 (2026-11-29): Independent read-only high-risk verification passed after correcting L17 to accurately describe TLS server authentication plus HTTP Basic Auth, not mTLS. It independently confirmed target `up` with no scrape error, `up=1`, 16 process CPU metric series, authenticated 200, invalid-credential 401, and CA/SAN rejection; Redis process-exporter remained enabled/private and `redis-native.service` remained active. Static shell/YAML/whitespace checks passed.
