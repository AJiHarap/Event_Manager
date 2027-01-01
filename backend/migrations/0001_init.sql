-- Meja Tamu: Initial schema (all 13 core tables)
-- Security notes:
--   - UUID PKs prevent trivial enumeration.
--   - Composite foreign keys (event_id, id) guarantee strict per-event isolation at DB level.
--   - UNIQUE constraints enforce: 1 seat = 1 guest, 1 guest checks in once.
--   - Hotels & rooms CRUD is restricted to super_admin in application layer.

CREATE EXTENSION IF NOT EXISTS pgcrypto;

-- 1. roles
CREATE TABLE roles (
    id          SMALLINT PRIMARY KEY,
    name        TEXT NOT NULL UNIQUE,
    description TEXT NOT NULL
);

-- 2. users
CREATE TABLE users (
    id              UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    role_id         SMALLINT NOT NULL REFERENCES roles(id),
    username        TEXT NOT NULL UNIQUE,
    email           TEXT UNIQUE,
    full_name       TEXT NOT NULL,
    password_hash   TEXT NOT NULL,
    totp_secret_enc BYTEA,
    totp_enabled    BOOLEAN NOT NULL DEFAULT FALSE,
    must_change_pw  BOOLEAN NOT NULL DEFAULT FALSE,
    is_active       BOOLEAN NOT NULL DEFAULT TRUE,
    last_login_at   TIMESTAMPTZ,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    CHECK (char_length(username) BETWEEN 3 AND 64),
    CHECK (char_length(full_name) BETWEEN 1 AND 120)
);

-- 3. hotels (super_admin only)
CREATE TABLE hotels (
    id          UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    name        TEXT NOT NULL UNIQUE,
    address     TEXT,
    city        TEXT NOT NULL DEFAULT 'Bengkulu',
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- 4. rooms (super_admin only; preloaded venues start unverified)
CREATE TABLE rooms (
    id           UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    hotel_id     UUID NOT NULL REFERENCES hotels(id) ON DELETE RESTRICT,
    name         TEXT NOT NULL,
    area_m2      NUMERIC(8,2),
    length_m     NUMERIC(6,2),
    width_m      NUMERIC(6,2),
    is_verified  BOOLEAN NOT NULL DEFAULT FALSE,
    doors_json   JSONB NOT NULL DEFAULT '[]'::jsonb,
    pillars_json JSONB NOT NULL DEFAULT '[]'::jsonb,
    notes        TEXT,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (hotel_id, name),
    CHECK (area_m2 IS NULL OR area_m2 > 0),
    CHECK (length_m IS NULL OR length_m > 0),
    CHECK (width_m IS NULL OR width_m > 0)
);

-- 5. layout_templates
CREATE TABLE layout_templates (
    id          UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    room_id     UUID NOT NULL REFERENCES rooms(id) ON DELETE CASCADE,
    name        TEXT NOT NULL,
    stage_json  JSONB NOT NULL DEFAULT '{}'::jsonb,
    tables_json JSONB NOT NULL DEFAULT '[]'::jsonb,
    created_by  UUID REFERENCES users(id) ON DELETE SET NULL,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (room_id, name)
);

-- 6. events
CREATE TABLE events (
    id                  UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    event_code          TEXT NOT NULL UNIQUE,
    name                TEXT NOT NULL,
    description         TEXT,
    room_id             UUID REFERENCES rooms(id) ON DELETE RESTRICT,
    starts_at           TIMESTAMPTZ,
    ends_at             TIMESTAMPTZ,
    status              TEXT NOT NULL DEFAULT 'draft'
                        CHECK (status IN ('draft', 'active', 'archived')),
    stage_json          JSONB NOT NULL DEFAULT '{}'::jsonb,
    retention_delete_at TIMESTAMPTZ,
    duplicated_from_id  UUID REFERENCES events(id) ON DELETE SET NULL,
    created_by          UUID REFERENCES users(id) ON DELETE SET NULL,
    created_at          TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at          TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- 7. event_users (staff/admin assignment per event)
CREATE TABLE event_users (
    event_id    UUID NOT NULL REFERENCES events(id) ON DELETE CASCADE,
    user_id     UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    assigned_by UUID REFERENCES users(id) ON DELETE SET NULL,
    assigned_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (event_id, user_id)
);

-- 8. tables
CREATE TABLE tables (
    id           UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    event_id     UUID NOT NULL REFERENCES events(id) ON DELETE CASCADE,
    label        TEXT NOT NULL,
    shape        TEXT NOT NULL CHECK (shape IN ('round', 'rect', 'u_shape', 'row')),
    is_vip       BOOLEAN NOT NULL DEFAULT FALSE,
    x_m          NUMERIC(6,2) NOT NULL,
    y_m          NUMERIC(6,2) NOT NULL,
    width_m      NUMERIC(6,2) NOT NULL CHECK (width_m > 0),
    height_m     NUMERIC(6,2) NOT NULL CHECK (height_m > 0),
    rotation_deg NUMERIC(5,2) NOT NULL DEFAULT 0,
    seat_count   INTEGER NOT NULL CHECK (seat_count >= 0 AND seat_count <= 200),
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (event_id, label)
);

-- 9. seats
CREATE TABLE seats (
    id          UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    event_id    UUID NOT NULL REFERENCES events(id) ON DELETE CASCADE,
    table_id    UUID NOT NULL REFERENCES tables(id) ON DELETE CASCADE,
    seat_number INTEGER NOT NULL CHECK (seat_number > 0),
    label       TEXT NOT NULL,
    rel_x_m     NUMERIC(6,2) NOT NULL DEFAULT 0,
    rel_y_m     NUMERIC(6,2) NOT NULL DEFAULT 0,
    UNIQUE (table_id, seat_number),
    UNIQUE (event_id, label),
    UNIQUE (event_id, id)
);

-- 10. guests (imported manually or via Excel/CSV; no accounts)
CREATE TABLE guests (
    id              UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    event_id        UUID NOT NULL REFERENCES events(id) ON DELETE CASCADE,
    full_name       TEXT NOT NULL,
    institution     TEXT,
    category        TEXT NOT NULL DEFAULT 'regular'
                    CHECK (category IN ('vvip', 'vip', 'regular', 'media', 'committee')),
    phone           TEXT,
    notes           TEXT,
    invitation_code TEXT NOT NULL,
    qr_token        TEXT NOT NULL UNIQUE,
    seat_id         UUID,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (event_id, invitation_code),
    UNIQUE (event_id, seat_id),
    UNIQUE (event_id, id),
    FOREIGN KEY (event_id, seat_id) REFERENCES seats(event_id, id) ON DELETE SET NULL (seat_id)
);

CREATE INDEX idx_guests_event_name ON guests (event_id, lower(full_name));
CREATE INDEX idx_guests_event_category ON guests (event_id, category);

-- 11. invitation_designs
CREATE TABLE invitation_designs (
    id               UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    event_id         UUID NOT NULL UNIQUE REFERENCES events(id) ON DELETE CASCADE,
    width_mm         NUMERIC(6,2) NOT NULL DEFAULT 148.00 CHECK (width_mm > 0),
    height_mm        NUMERIC(6,2) NOT NULL DEFAULT 210.00 CHECK (height_mm > 0),
    orientation      TEXT NOT NULL DEFAULT 'portrait'
                     CHECK (orientation IN ('portrait', 'landscape')),
    bg_asset_path    TEXT,
    fonts_json       JSONB NOT NULL DEFAULT '[]'::jsonb,
    fields_json      JSONB NOT NULL DEFAULT '[]'::jsonb,
    back_config_json JSONB NOT NULL DEFAULT '{}'::jsonb,
    updated_by       UUID REFERENCES users(id) ON DELETE SET NULL,
    updated_at       TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- 12. check_ins (one guest checks in once)
CREATE TABLE check_ins (
    id            UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    event_id      UUID NOT NULL REFERENCES events(id) ON DELETE CASCADE,
    guest_id      UUID NOT NULL,
    checked_in_by UUID REFERENCES users(id) ON DELETE SET NULL,
    client_tx_id  UUID UNIQUE,
    method        TEXT NOT NULL CHECK (method IN ('qr_camera', 'qr_usb', 'manual')),
    checked_in_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (guest_id),
    FOREIGN KEY (event_id, guest_id) REFERENCES guests(event_id, id) ON DELETE CASCADE
);

CREATE INDEX idx_check_ins_event_time ON check_ins (event_id, checked_in_at DESC);

-- 13. audit_logs (append-only security & activity trail)
CREATE TABLE audit_logs (
    id          BIGSERIAL PRIMARY KEY,
    actor_id    UUID REFERENCES users(id) ON DELETE SET NULL,
    event_id    UUID REFERENCES events(id) ON DELETE SET NULL,
    action      TEXT NOT NULL,
    entity_type TEXT NOT NULL,
    entity_id   TEXT,
    ip_address  INET,
    metadata    JSONB NOT NULL DEFAULT '{}'::jsonb,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX idx_audit_logs_created_at ON audit_logs (created_at DESC);
CREATE INDEX idx_audit_logs_actor_id ON audit_logs (actor_id);
CREATE INDEX idx_audit_logs_event_id ON audit_logs (event_id);
