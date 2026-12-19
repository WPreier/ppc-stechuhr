-- Copyright 2026 Ing. Wolfgang Preier
-- SPDX-License-Identifier: Apache-2.0
--
-- 0001: Grundschema mit Mandantentrennung (ADR-0006) und unveränderlichen
-- Stempeln/Audit (ADR-0005). Läuft als Eigentümer-Rolle über `stechuhr-ctl migrate`.
-- Rollen `stechuhr_app` und `stechuhr_owner` legt der Betrieb an (DEPLOY_KMBHELP.md A4).

-- Mandanten-Kontext der laufenden Transaktion; NULL, wenn nicht gesetzt.
CREATE FUNCTION stechuhr_current_org() RETURNS uuid
    LANGUAGE sql STABLE PARALLEL SAFE
    AS $$ SELECT NULLIF(current_setting('stechuhr.org_id', true), '')::uuid $$;

-- Verhindert UPDATE/DELETE auf unveränderlichen Tabellen.
CREATE FUNCTION stechuhr_forbid_change() RETURNS trigger
    LANGUAGE plpgsql
    AS $$
BEGIN
    RAISE EXCEPTION 'Tabelle % ist unveränderlich (% nicht erlaubt)', TG_TABLE_NAME, TG_OP
        USING ERRCODE = 'insufficient_privilege';
END
$$;

CREATE TABLE organization (
    id          uuid PRIMARY KEY,
    name        text NOT NULL CHECK (length(name) BETWEEN 1 AND 200),
    status      text NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'suspended')),
    time_zone   text NOT NULL DEFAULT 'Europe/Vienna',
    -- Ortsstempel beim Kommen/Gehen (Opt-in je Mandant, Standard aus).
    location_stamping boolean NOT NULL DEFAULT false,
    created_at  timestamptz NOT NULL DEFAULT now(),
    updated_at  timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE app_user (
    id          uuid PRIMARY KEY,
    email       text NOT NULL CHECK (length(email) BETWEEN 3 AND 254 AND position('@' in email) > 1),
    name        text NOT NULL CHECK (length(name) BETWEEN 1 AND 200),
    locale      text NOT NULL DEFAULT 'de-AT',
    time_zone   text NOT NULL DEFAULT 'Europe/Vienna',
    status      text NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'disabled')),
    created_at  timestamptz NOT NULL DEFAULT now(),
    updated_at  timestamptz NOT NULL DEFAULT now()
);
CREATE UNIQUE INDEX app_user_email_uq ON app_user (lower(email));

CREATE TABLE membership (
    organization_id uuid NOT NULL REFERENCES organization (id),
    user_id         uuid NOT NULL REFERENCES app_user (id),
    role            text NOT NULL CHECK (role IN ('owner', 'admin', 'manager', 'member', 'accountant', 'kiosk')),
    status          text NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'invited', 'disabled')),
    created_at      timestamptz NOT NULL DEFAULT now(),
    updated_at      timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (organization_id, user_id)
);
CREATE INDEX membership_user_idx ON membership (user_id);

-- Alle Mandantentabellen haben (organization_id, id) als Schlüssel. Fremdschlüssel
-- schließen organization_id ein, damit Verweise nie über Mandantengrenzen gehen.
CREATE TABLE client (
    organization_id uuid NOT NULL REFERENCES organization (id),
    id              uuid NOT NULL,
    name            text NOT NULL CHECK (length(name) BETWEEN 1 AND 200),
    archived_at     timestamptz,
    created_at      timestamptz NOT NULL DEFAULT now(),
    updated_at      timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (organization_id, id)
);

CREATE TABLE project (
    organization_id uuid NOT NULL REFERENCES organization (id),
    id              uuid NOT NULL,
    client_id       uuid,
    name            text NOT NULL CHECK (length(name) BETWEEN 1 AND 200),
    color           text NOT NULL DEFAULT '#3366cc' CHECK (color ~ '^#[0-9a-f]{6}$'),
    billable        boolean NOT NULL DEFAULT true,
    visibility      text NOT NULL DEFAULT 'public' CHECK (visibility IN ('public', 'private')),
    archived_at     timestamptz,
    created_at      timestamptz NOT NULL DEFAULT now(),
    updated_at      timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (organization_id, id),
    FOREIGN KEY (organization_id, client_id) REFERENCES client (organization_id, id)
);

CREATE TABLE task (
    organization_id uuid NOT NULL,
    id              uuid NOT NULL,
    project_id      uuid NOT NULL,
    name            text NOT NULL CHECK (length(name) BETWEEN 1 AND 200),
    archived_at     timestamptz,
    created_at      timestamptz NOT NULL DEFAULT now(),
    updated_at      timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (organization_id, id),
    FOREIGN KEY (organization_id, project_id) REFERENCES project (organization_id, id)
);

CREATE TABLE tag (
    organization_id uuid NOT NULL REFERENCES organization (id),
    id              uuid NOT NULL,
    name            text NOT NULL CHECK (length(name) BETWEEN 1 AND 100),
    archived_at     timestamptz,
    created_at      timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (organization_id, id)
);
CREATE UNIQUE INDEX tag_name_uq ON tag (organization_id, lower(name));

CREATE TABLE time_entry (
    organization_id uuid NOT NULL,
    id              uuid NOT NULL,
    user_id         uuid NOT NULL,
    project_id      uuid,
    task_id         uuid,
    description     text NOT NULL DEFAULT '' CHECK (length(description) <= 2000),
    start_at        timestamptz NOT NULL,
    end_at          timestamptz,
    time_zone       text NOT NULL,
    billable        boolean NOT NULL DEFAULT false,
    rate_cents      bigint CHECK (rate_cents >= 0),
    currency        char(3) CHECK (currency ~ '^[A-Z]{3}$'),
    source          text NOT NULL CHECK (source IN ('web', 'app', 'kiosk', 'api', 'mcp', 'import')),
    voided_at       timestamptz,
    void_reason     text CHECK (length(void_reason) BETWEEN 3 AND 500),
    created_at      timestamptz NOT NULL DEFAULT now(),
    updated_at      timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (organization_id, id),
    FOREIGN KEY (organization_id, user_id) REFERENCES membership (organization_id, user_id),
    FOREIGN KEY (organization_id, project_id) REFERENCES project (organization_id, id),
    FOREIGN KEY (organization_id, task_id) REFERENCES task (organization_id, id),
    CHECK (end_at IS NULL OR end_at > start_at),
    CHECK ((voided_at IS NULL) = (void_reason IS NULL))
);
-- Höchstens ein laufender Timer je Person und Mandant.
CREATE UNIQUE INDEX time_entry_running_uq ON time_entry (organization_id, user_id)
    WHERE end_at IS NULL AND voided_at IS NULL;
CREATE INDEX time_entry_user_start_idx ON time_entry (organization_id, user_id, start_at);
CREATE INDEX time_entry_project_start_idx ON time_entry (organization_id, project_id, start_at);

CREATE TABLE time_entry_tag (
    organization_id uuid NOT NULL,
    time_entry_id   uuid NOT NULL,
    tag_id          uuid NOT NULL,
    PRIMARY KEY (organization_id, time_entry_id, tag_id),
    FOREIGN KEY (organization_id, time_entry_id) REFERENCES time_entry (organization_id, id),
    FOREIGN KEY (organization_id, tag_id) REFERENCES tag (organization_id, id)
);

-- Stempel (Kommen/Gehen/Pause): unveränderliche Rohdaten der Arbeitszeit.
CREATE TABLE clock_event (
    organization_id uuid NOT NULL,
    id              uuid NOT NULL,
    user_id         uuid NOT NULL,
    kind            text NOT NULL CHECK (kind IN ('in', 'out', 'break_start', 'break_end')),
    server_time     timestamptz NOT NULL DEFAULT now(),
    client_time     timestamptz,
    source          text NOT NULL CHECK (source IN ('web', 'app', 'kiosk', 'api', 'import')),
    device_id       uuid,
    signature       bytea,
    location_lat    double precision CHECK (location_lat BETWEEN -90 AND 90),
    location_lon    double precision CHECK (location_lon BETWEEN -180 AND 180),
    location_accuracy_m real CHECK (location_accuracy_m >= 0),
    PRIMARY KEY (organization_id, id),
    FOREIGN KEY (organization_id, user_id) REFERENCES membership (organization_id, user_id),
    CHECK ((location_lat IS NULL) = (location_lon IS NULL))
);
CREATE INDEX clock_event_user_time_idx ON clock_event (organization_id, user_id, server_time);
CREATE TRIGGER clock_event_immutable BEFORE UPDATE OR DELETE ON clock_event
    FOR EACH ROW EXECUTE FUNCTION stechuhr_forbid_change();
CREATE TRIGGER clock_event_no_truncate BEFORE TRUNCATE ON clock_event
    FOR EACH STATEMENT EXECUTE FUNCTION stechuhr_forbid_change();

-- Audit-Hash-Kette (ADR-0005): hash = SHA-256(prev_hash || kanonisches JSON), berechnet im Dienst.
CREATE TABLE audit_log (
    seq             bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    organization_id uuid REFERENCES organization (id),
    ts              timestamptz NOT NULL DEFAULT now(),
    actor_user_id   uuid,
    action          text NOT NULL CHECK (length(action) BETWEEN 1 AND 100),
    entity          text NOT NULL CHECK (length(entity) BETWEEN 1 AND 100),
    entity_id       uuid,
    payload         jsonb NOT NULL DEFAULT '{}'::jsonb,
    prev_hash       bytea NOT NULL CHECK (length(prev_hash) = 32),
    hash            bytea NOT NULL UNIQUE CHECK (length(hash) = 32)
);
CREATE INDEX audit_log_org_seq_idx ON audit_log (organization_id, seq);
CREATE TRIGGER audit_log_immutable BEFORE UPDATE OR DELETE ON audit_log
    FOR EACH ROW EXECUTE FUNCTION stechuhr_forbid_change();
CREATE TRIGGER audit_log_no_truncate BEFORE TRUNCATE ON audit_log
    FOR EACH STATEMENT EXECUTE FUNCTION stechuhr_forbid_change();

-- Row-Level-Security: zweite Schutzschicht neben der Prüfung im Code (ADR-0006).
-- FORCE gilt auch für die Eigentümer-Rolle.
ALTER TABLE organization   ENABLE ROW LEVEL SECURITY;
ALTER TABLE organization   FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON organization USING (id = stechuhr_current_org()) WITH CHECK (id = stechuhr_current_org());

ALTER TABLE app_user ENABLE ROW LEVEL SECURITY;
ALTER TABLE app_user FORCE ROW LEVEL SECURITY;
-- Sichtbar sind nur Personen, die Mitglied des aktuellen Mandanten sind.
CREATE POLICY tenant_members ON app_user
    USING (EXISTS (SELECT 1 FROM membership m WHERE m.user_id = app_user.id AND m.organization_id = stechuhr_current_org()));
CREATE POLICY tenant_insert ON app_user FOR INSERT WITH CHECK (stechuhr_current_org() IS NOT NULL);

DO $$
DECLARE
    t text;
BEGIN
    FOREACH t IN ARRAY ARRAY['membership', 'client', 'project', 'task', 'tag', 'time_entry', 'time_entry_tag', 'clock_event']
    LOOP
        EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY', t);
        EXECUTE format('ALTER TABLE %I FORCE ROW LEVEL SECURITY', t);
        EXECUTE format('CREATE POLICY tenant ON %I USING (organization_id = stechuhr_current_org())'
                       ' WITH CHECK (organization_id = stechuhr_current_org())', t);
    END LOOP;
END
$$;

ALTER TABLE audit_log ENABLE ROW LEVEL SECURITY;
ALTER TABLE audit_log FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON audit_log
    USING (organization_id = stechuhr_current_org())
    WITH CHECK (organization_id = stechuhr_current_org());

-- Rechte der Dienst-Rolle: kein DDL, kein DELETE auf Fachdaten (Archivieren/Stornieren statt Löschen).
REVOKE ALL ON ALL TABLES IN SCHEMA public FROM PUBLIC;
GRANT SELECT ON schema_migrations TO stechuhr_app;
GRANT SELECT, UPDATE ON organization TO stechuhr_app;
GRANT SELECT, INSERT, UPDATE ON app_user, membership, client, project, task, tag, time_entry TO stechuhr_app;
GRANT SELECT, INSERT, DELETE ON time_entry_tag TO stechuhr_app;
GRANT SELECT, INSERT ON clock_event, audit_log TO stechuhr_app;
GRANT EXECUTE ON FUNCTION stechuhr_current_org() TO stechuhr_app;
