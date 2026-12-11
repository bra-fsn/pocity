# Compose services to Kubernetes

No manifests yet. The local stack and a later cluster use the same images
and the same environment variables (`.env.example`). This is the mapping.

| Compose service | Kubernetes | Notes |
|---|---|---|
| `postgres` | StatefulSet, or CloudNativePG | One primary and replicas. The init SQL becomes the bootstrap SQL or a chart hook. |
| `nats` | StatefulSet | JetStream on a persistent volume. Three replicas in production. |
| `nats-init` | Job | Runs after NATS is ready. Same script. |
| `floci` | External service | Production is R2 (or another S3 store). Not deployed in the cluster. |
| `s3-init` | Job, dev only | Production buckets are created out of band. |
| `mailpit` | External service | Production is a real SMTP provider. Mailpit stays a local Deployment if you want it. |
| `edge` | Deployment + Ingress | Static files can move to the CDN. `/api`, `/rt`, `/world`, and `/admin` stay on the ingress. `/admin/` uses the same auth subrequest. |
| `migrate` | Job | Runs `sqlx migrate` before app rollouts. |
| `config-publish` | Job | Runs `configctl publish` after migrate. |
| `registry-import` | Job or CronJob | Heavy. A temporary larger node is enough. |
| `mapbuild` | Job or CronJob | Same. Writes PMTiles to object storage. |
| `api` | Deployment | Stateless. HPA on CPU. Metrics on port 9100. |
| `tick` | Deployment | Locally one process with `--role all`. In the cluster, split the scheduler and the workers if you need to scale them apart. |
| `rt` | Deployment | HPA on open connections. |
| `snapshot` | Deployment | Subscribes to NATS and writes snapshots. |
| `admin` | Deployment | `terra-admin` on 8082, metrics on 9100. |
| `weather` | CronJob | One bake per cycle, instead of the local loop. |
| `reality` | Deployment | The local loop. A CronJob is the alternative if you drop the loop. |
| `alloy` | DaemonSet | Scrapes metrics and ships container logs. Mounts the runtime socket read-only. |
| `mimir` | Deployment | Monolithic locally. Blocks, ruler, and alertmanager state in the `terra-obs` bucket. |
| `loki` | Deployment | Single binary. Chunks and index in `terra-obs`. |
| `nats-exporter` | Deployment | NATS `/varz` for Alloy to scrape. |
| `postgres-exporter` | Deployment | Role `terra_ro`. |
| `grafana` | Deployment | Stateless. Served under `/admin/grafana/`. Provisioning and dashboards come from the same directories. |
| `photon` | Deployment, or an external geocoder | Country index on a volume. Optional. |
| `sim` | Job or CronJob | The bot simulator. Not part of the player path. |
