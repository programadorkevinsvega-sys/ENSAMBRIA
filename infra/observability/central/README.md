# Central Prometheus and Grafana configuration

This directory contains central monitoring configuration for Prometheus and
Grafana on the existing Nginx VM. The current scrape scope is **VM metrics
only**. No application targets or application instrumentation are configured.

Prometheus loads `infra/vm/<vm>/prometheus-scrape.yml` files through
`scrape_config_files`. Deploy each rendered VM config on the monitoring VM at
`/etc/prometheus/vm-<vm>.yml`, beside the main config because scrape config
globs are constrained to that directory. Templates ending in `.tmpl` must be
rendered with the existing private addresses, TLS names, CA paths, and
password-file paths before Prometheus can load them. Keep passwords, hashes,
certificates, and private keys out of this repository.

Provisioning files under `grafana/provisioning/` create a stable Prometheus
data source and read-only dashboard provider. The provider loads the owner's
dashboard `grafana/dashboards/ensambria-multi-app-overview.json` from
`/etc/ensambria/dashboards/`. Application panels intentionally have no scrape
targets yet and will remain empty until application metrics are brought into
scope.

Keep Prometheus, Grafana, and exporter endpoints on approved private paths; do
not expose their ports publicly. Prometheus binds loopback and Grafana binds
only the central VM's Tailscale address. Do not alter Nginx or firewall rules
unless an explicitly approved private route is provided. Validate the assembled
Prometheus configuration with `promtool check config` and verify live targets
on the monitoring VM before calling the integration active.

## Current deployment status

As of 2026-11-29, Prometheus 3.13.5 and Grafana OSS 13.3.2 run on `nginx-rag`.
Prometheus listens on `127.0.0.1:9090`; Grafana listens only on Tailscale at
`100.71.13.34:3000`, reachable from the operator's Tailscale client. Nginx and
firewall rules were not changed. The owner's dashboard and Prometheus datasource
are provisioned and verified through the Grafana API. Prometheus configuration
validation passes, and its seven active targets are healthy: local Prometheus,
node/process exporters on PostgreSQL and NATS, and node-exporters on Redis and
`secretos`. All 15 required node metric families were queried for every VM.
ADR-0014 limits the two additional server identities to the exact Redis and
`secretos` Tailscale DNS names. Their exporters use TLS plus Basic Auth, bind
only to their Tailscale addresses, and are verified from the monitoring VM for
valid credentials, invalid credentials, CA validation, and server-name
validation. The Redis service exporter and all application HTTP metrics are
intentionally not scraped.
No production capacity claim is made; Prometheus retention is configured for
15 days pending measured capacity approval.

The initial Grafana administrator password is stored only on the central VM in
`/root/ensambria-monitoring/grafana-admin-password` (root-only permissions).
Retrieve or rotate it on that VM; do not copy it to this repository or chat.
