-- Copyright 2026 Ing. Wolfgang Preier
-- SPDX-License-Identifier: Apache-2.0
--
-- 0002: Anmeldung (Passwort, TOTP, Sessions) und Zugriffe außerhalb eines Mandanten.
--
-- Kontext-Variablen je Transaktion (immer mit set_config(..., true), also nur bis Transaktionsende):
--   stechuhr.org_id         Mandant (0001)
--   stechuhr.user_id        angemeldete Person: eigene Zeile, eigene Mitgliedschaften, eigene Sessions
--   stechuhr.login_email    nur während der Anmeldung: Suche des Kontos per E-Mail
--   stechuhr.session_token  SHA-256 (hex) des vorgelegten Session-Tokens
--   stechuhr.audit_system   'on' nur beim Schreiben/Prüfen der mandantenlosen Audit-Kette

CREATE FUNCTION stechuhr_current_user() RETURNS uuid
    LANGUAGE sql STABLE PARALLEL SAFE
    AS $$ SELECT NULLIF(current_setting('stechuhr.user_id', true), '')::uuid $$;

-- Zeitstempel einheitlich als RFC 3339 in UTC mit Mikrosekunden (auch Basis der Audit-Hashes).
CREATE FUNCTION stechuhr_rfc3339(timestamptz) RETURNS text
    LANGUAGE sql STABLE PARALLEL SAFE
    AS $$ SELECT to_char($1 AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.US"Z"') $$;

-- Eigene Person, Anmeldesuche, eigene Mitgliedschaften und deren Mandanten.
CREATE POLICY self ON app_user FOR SELECT USING (id = stechuhr_current_user());
CREATE POLICY self_update ON app_user FOR UPDATE
    USING (id = stechuhr_current_user()) WITH CHECK (id = stechuhr_current_user());
CREATE POLICY login_lookup ON app_user FOR SELECT
    USING (lower(email) = NULLIF(current_setting('stechuhr.login_email', true), ''));
CREATE POLICY self ON membership FOR SELECT USING (user_id = stechuhr_current_user());
CREATE POLICY member ON organization FOR SELECT USING (
    EXISTS (SELECT 1 FROM membership m
            WHERE m.organization_id = organization.id AND m.user_id = stechuhr_current_user()));

-- Zugangsdaten getrennt von den Stammdaten, sichtbar nur im eigenen Kontext.
CREATE TABLE user_credential (
    user_id             uuid PRIMARY KEY REFERENCES app_user (id),
    password_hash       text NOT NULL CHECK (password_hash LIKE '$argon2id$%' AND length(password_hash) <= 200),
    password_changed_at timestamptz NOT NULL DEFAULT now(),
    failed_logins       integer NOT NULL DEFAULT 0 CHECK (failed_logins >= 0),
    locked_until        timestamptz,
    -- ChaCha20-Poly1305 mit data_key aus secrets.toml, Kontext = user_id.
    totp_secret_enc     bytea CHECK (length(totp_secret_enc) BETWEEN 28 AND 128),
    totp_enabled_at     timestamptz,
    totp_last_step      bigint,
    updated_at          timestamptz NOT NULL DEFAULT now(),
    CHECK (totp_enabled_at IS NULL OR totp_secret_enc IS NOT NULL)
);
ALTER TABLE user_credential ENABLE ROW LEVEL SECURITY;
ALTER TABLE user_credential FORCE ROW LEVEL SECURITY;
CREATE POLICY self ON user_credential
    USING (user_id = stechuhr_current_user()) WITH CHECK (user_id = stechuhr_current_user());

-- Sessions: gespeichert wird nur der SHA-256 des Tokens (und des CSRF-Tokens).
CREATE TABLE user_session (
    id            uuid PRIMARY KEY,
    token_sha256  text NOT NULL UNIQUE CHECK (token_sha256 ~ '^[0-9a-f]{64}$'),
    csrf_sha256   text CHECK (csrf_sha256 ~ '^[0-9a-f]{64}$'),
    user_id       uuid NOT NULL REFERENCES app_user (id),
    kind          text NOT NULL CHECK (kind IN ('web', 'app')),
    created_at    timestamptz NOT NULL DEFAULT now(),
    last_seen_at  timestamptz NOT NULL DEFAULT now(),
    expires_at    timestamptz NOT NULL,
    idle_secs     integer NOT NULL CHECK (idle_secs > 0),
    client_ip     inet,
    user_agent    text CHECK (length(user_agent) <= 300),
    revoked_at    timestamptz,
    CHECK ((kind = 'web') = (csrf_sha256 IS NOT NULL))
);
CREATE INDEX user_session_user_idx ON user_session (user_id);
ALTER TABLE user_session ENABLE ROW LEVEL SECURITY;
ALTER TABLE user_session FORCE ROW LEVEL SECURITY;
CREATE POLICY own ON user_session
    USING (token_sha256 = NULLIF(current_setting('stechuhr.session_token', true), '')
           OR user_id = stechuhr_current_user())
    WITH CHECK (user_id = stechuhr_current_user());

-- Mandantenlose Audit-Kette (Anmeldungen): schreiben immer, lesen nur mit audit_system.
CREATE POLICY system_insert ON audit_log FOR INSERT WITH CHECK (organization_id IS NULL);
CREATE POLICY system_read ON audit_log FOR SELECT
    USING (organization_id IS NULL AND current_setting('stechuhr.audit_system', true) = 'on');

GRANT SELECT, INSERT, UPDATE ON user_credential, user_session TO stechuhr_app;
GRANT EXECUTE ON FUNCTION stechuhr_current_user(), stechuhr_rfc3339(timestamptz) TO stechuhr_app;
