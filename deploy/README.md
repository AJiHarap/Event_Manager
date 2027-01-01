# Meja Tamu — Production Deployment Guide

This setup runs **PostgreSQL 16**, the **Rust/Axum backend** (non-root, read-only container), and **Nginx serving the Vue 3 SPA + proxying `/api/`**, with least-privilege DB roles and separated migrations.

## Files in `deploy/`

| File | Purpose |
| --- | --- |
| `docker-compose.prod.yml` | Production stack (`postgres`, `backend`, `frontend`, plus one-shot `ops` jobs `migrate` and `bootstrap`) |
| `Dockerfile.backend` | Multi-stage Rust release build → minimal `debian:bookworm-slim` non-root image |
| `Dockerfile.frontend` | Multi-stage Node 22 build → `nginx:1.27-alpine` |
| `nginx.conf` | SPA fallback, `/api/` reverse proxy, security headers, gzip, `8m` upload limit |
| `Caddyfile` | Optional host-level Caddy config for automatic HTTPS |
| `.env.prod.example` | Production environment template (copy to `.env.prod`; never commit `.env.prod`) |
| `db-roles.sql` | Least-privilege `meja_tamu_app` role (DML only: no `DROP`/`ALTER`/`TRUNCATE`) |
| `backup.sh` | Encrypted PostgreSQL backup using `age` |

## 1. Prepare Environment Secrets

```bash
cp deploy/.env.prod.example deploy/.env.prod
chmod 600 deploy/.env.prod
```

Generate strong random secrets and fill `deploy/.env.prod`:

```bash
# SESSION_SECRET (64 bytes hex)
openssl rand -hex 64

# TOTP_ENC_KEY (32 bytes base64)
openssl rand -base64 32

# Strong DB passwords
openssl rand -base64 24
```

Set `FRONTEND_ORIGIN` to your public HTTPS origin (for example `https://app.example.com`) and keep `COOKIE_SECURE=true`.

## 2. Start PostgreSQL & Run Initial Migrations (Owner Role)

```bash
# 1. Start database only
docker compose -f deploy/docker-compose.prod.yml --env-file deploy/.env.prod up -d postgres

# 2. Run schema + session table migrations using meja_tamu_owner
docker compose -f deploy/docker-compose.prod.yml --env-file deploy/.env.prod --profile ops run --rm migrate
```

## 3. Provision the Least-Privilege App Role

Create `meja_tamu_app` with DML-only permissions so the running backend never holds DDL rights:

```bash
docker compose -f deploy/docker-compose.prod.yml --env-file deploy/.env.prod exec -T postgres \
  psql -U meja_tamu_owner -d meja_tamu <<'SQL'
CREATE ROLE meja_tamu_app LOGIN PASSWORD 'REPLACE_WITH_POSTGRES_APP_PASSWORD' NOSUPERUSER NOCREATEDB NOCREATEROLE NOINHERIT;
GRANT CONNECT ON DATABASE meja_tamu TO meja_tamu_app;
GRANT USAGE ON SCHEMA public TO meja_tamu_app;
ALTER DEFAULT PRIVILEGES FOR ROLE meja_tamu_owner IN SCHEMA public
    GRANT SELECT, INSERT, UPDATE, DELETE ON TABLES TO meja_tamu_app;
ALTER DEFAULT PRIVILEGES FOR ROLE meja_tamu_owner IN SCHEMA public
    GRANT USAGE, SELECT ON SEQUENCES TO meja_tamu_app;
GRANT SELECT, INSERT, UPDATE, DELETE ON ALL TABLES IN SCHEMA public TO meja_tamu_app;
GRANT USAGE, SELECT ON ALL SEQUENCES IN SCHEMA public TO meja_tamu_app;
SQL
```

*(Make sure `POSTGRES_APP_PASSWORD` in `deploy/.env.prod` matches the password used above. If `meja_tamu_owner` already exists as the Docker `POSTGRES_USER`, skip the `CREATE ROLE meja_tamu_owner` line from `db-roles.sql`.)*

## 4. Bootstrap First Super Admin

Ensure `BOOTSTRAP_ADMIN_USERNAME`, `BOOTSTRAP_ADMIN_FULL_NAME`, and `BOOTSTRAP_ADMIN_PASSWORD` (min 12 chars, upper/lower/digit) are set in `deploy/.env.prod`, then run:

```bash
docker compose -f deploy/docker-compose.prod.yml --env-file deploy/.env.prod --profile ops run --rm bootstrap
```

Remove `BOOTSTRAP_ADMIN_PASSWORD` from `deploy/.env.prod` after bootstrapping. You will be required to enroll 2FA (TOTP) on first login.

## 5. Build and Start the Application

```bash
docker compose -f deploy/docker-compose.prod.yml --env-file deploy/.env.prod up -d --build
```

Verify health:

```bash
curl -fsS http://127.0.0.1:8088/nginx-health
curl -fsS http://127.0.0.1:8088/api/health
```

## 6. Terminate HTTPS with Caddy (Recommended)

The `frontend` container binds to `127.0.0.1:8088` by default. Put a TLS-terminating reverse proxy in front of it:

- Edit `deploy/Caddyfile` with your domain (`app.example.com`).
- Copy or load it in your host Caddy service (`systemctl reload caddy`).

## 7. Upgrading Later

```bash
# Run new migrations as owner first
docker compose -f deploy/docker-compose.prod.yml --env-file deploy/.env.prod --profile ops run --rm migrate

# Rebuild and restart app containers
docker compose -f deploy/docker-compose.prod.yml --env-file deploy/.env.prod up -d --build backend frontend
```

## 8. Encrypted Backups

Use `deploy/backup.sh` via cron (requires `pg_dump` and `age` on the host or backup container):

```bash
export DATABASE_URL="postgres://meja_tamu_owner:...@127.0.0.1:5432/meja_tamu"
export AGE_RECIPIENT="age1..."
/opt/meja-tamu/deploy/backup.sh
```

Store the `age` private key offline and test restores regularly.
