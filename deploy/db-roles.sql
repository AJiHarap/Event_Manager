-- Least-privilege PostgreSQL setup for Meja Tamu
-- Run as PostgreSQL superuser during provisioning.

CREATE ROLE meja_tamu_owner NOLOGIN;
CREATE ROLE meja_tamu_app LOGIN PASSWORD 'CHANGE_ME_STRONG_APP_PASSWORD' NOSUPERUSER NOCREATEDB NOCREATEROLE NOINHERIT;

GRANT CONNECT ON DATABASE meja_tamu TO meja_tamu_app;
GRANT USAGE ON SCHEMA public TO meja_tamu_app;

-- Only DML privileges for runtime app user (no DROP/ALTER/TRUNCATE).
ALTER DEFAULT PRIVILEGES FOR ROLE meja_tamu_owner IN SCHEMA public
    GRANT SELECT, INSERT, UPDATE, DELETE ON TABLES TO meja_tamu_app;
ALTER DEFAULT PRIVILEGES FOR ROLE meja_tamu_owner IN SCHEMA public
    GRANT USAGE, SELECT ON SEQUENCES TO meja_tamu_app;

GRANT SELECT, INSERT, UPDATE, DELETE ON ALL TABLES IN SCHEMA public TO meja_tamu_app;
GRANT USAGE, SELECT ON ALL SEQUENCES IN SCHEMA public TO meja_tamu_app;
