# Local Development Infrastructure

Local Docker/Podman Compose stack for Relay development (`OPS-026`: local infrastructure only; never use Compose for non-local deployments).

## Services

All ports bind to `127.0.0.1` only:

| Service | Image | Local Address | Purpose |
|---|---|---|---|
| `postgres` | `docker.io/library/postgres:17-alpine` | `127.0.0.1:5432` | Primary relational store (`POSTGRES_USER=relay`, `POSTGRES_DB=relay`) |
| `redis` | `docker.io/library/redis:7-alpine` | `127.0.0.1:6379` | Ephemeral state, pub/sub `WakeBus`, rate limits |
| `mailpit` | `docker.io/axllent/mailpit:v1` | `127.0.0.1:1025` (SMTP), `127.0.0.1:8025` (Web UI) | Local email capture for verification and reset flows |

Compose project name is fixed to `relay-dev` in `compose.yml` so it does not collide with default project names or other local PostgreSQL instances (for example, test/CI dev DBs on port `55432`).

ADR-055 (Accepted) requires both Compose and Redis integration tests to use
`docker.io/library/redis:7.4-alpine@sha256:7f7d30b7fdd09467bac58198a1f166dd69789d348d4fe859cccb20e0cf287fbe`.
The table describes the current floating Compose image; applying the digest pin remains outstanding. No application code uses Redis yet. The selected client has no TLS feature: plaintext is restricted to loopback local development and automated test harnesses; decide and enable Redis TLS before any deployment (`SEC-023`).

## Setup

1. Copy `.env.example` to `.env` at the repository root and replace placeholder values (never commit `.env`, `SEC-032`):

   ```sh
   cp .env.example .env
   ```

2. Start the stack and run `relay-server`:

   ```sh
   ./scripts/dev.sh
   ```

   Or manage the Compose stack directly from the repository root:

   ```sh
   podman compose --env-file .env -f infrastructure/docker/compose.yml up -d
   podman compose --env-file .env -f infrastructure/docker/compose.yml ps
   podman compose --env-file .env -f infrastructure/docker/compose.yml down -v
   ```

   **Warning:** `down -v` deletes the Compose volumes, including the local `postgres` database and all of its data. Use `down` without `-v` to stop the stack and keep the database.

   (`docker compose` works identically in place of `podman compose`.)

## Verification

- Postgres readiness: `podman compose --env-file .env -f infrastructure/docker/compose.yml exec -T postgres pg_isready -U relay -d relay`
- Redis readiness: `podman compose --env-file .env -f infrastructure/docker/compose.yml exec -T redis redis-cli ping`
- Mailpit UI: `curl -fsS -o /dev/null -w '%{http_code}\n' http://127.0.0.1:8025/` (`200`)
