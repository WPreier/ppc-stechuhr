-- Copyright 2026 Ing. Wolfgang Preier
-- SPDX-License-Identifier: Apache-2.0
--
-- 0002: sign-in (password, TOTP, sessions) and access outside a tenant.
--
-- Context variables per transaction (always with set_config(..., true), so only until the transaction ends):
--   ppc_time.org_id         tenant (0001)
--   ppc_time.user_id        signed-in person: own row, own memberships, own sessions
--   ppc_time.login_email    only during sign-in: search for the account by email
--   ppc_time.session_token  SHA-256 (hex) of the presented session token
--   ppc_time.audit_system   'on' only while writing/checking the audit chain without a tenant

CREATE FUNCTION ppc_time_current_user() RETURNS uuid
    LANGUAGE sql STABLE PARALLEL SAFE
    AS $$ SELECT NULLIF(current_setting('ppc_time.user_id', true), '')::uuid $$;

-- Timestamps uniformly as RFC 3339 in UTC with microseconds (also the basis of the audit hashes).
CREATE FUNCTION ppc_time_rfc3339(timestamptz) RETURNS text
    LANGUAGE sql STABLE PARALLEL SAFE
    AS $$ SELECT to_char($1 AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.US"Z"') $$;

-- Own person, sign-in search, own memberships and their tenants.
CREATE POLICY self ON app_user FOR SELECT USING (id = ppc_time_current_user());
CREATE POLICY self_update ON app_user FOR UPDATE
    USING (id = ppc_time_current_user()) WITH CHECK (id = ppc_time_current_user());
CREATE POLICY login_lookup ON app_user FOR SELECT
    USING (lower(email) = NULLIF(current_setting('ppc_time.login_email', true), ''));
CREATE POLICY self ON membership FOR SELECT USING (user_id = ppc_time_current_user());
CREATE POLICY member ON organization FOR SELECT USING (
    EXISTS (SELECT 1 FROM membership m
            WHERE m.organization_id = organization.id AND m.user_id = ppc_time_current_user()));

-- Credentials separate from the master data, visible only in the person's own context.
CREATE TABLE user_credential (
    user_id             uuid PRIMARY KEY REFERENCES app_user (id),
    password_hash       text NOT NULL CHECK (password_hash LIKE '$argon2id$%' AND length(password_hash) <= 200),
    password_changed_at timestamptz NOT NULL DEFAULT now(),
    failed_logins       integer NOT NULL DEFAULT 0 CHECK (failed_logins >= 0),
    locked_until        timestamptz,
    -- ChaCha20-Poly1305 with data_key from secrets.toml, context = user_id.
    totp_secret_enc     bytea CHECK (length(totp_secret_enc) BETWEEN 28 AND 128),
    totp_enabled_at     timestamptz,
    totp_last_step      bigint,
    updated_at          timestamptz NOT NULL DEFAULT now(),
    CHECK (totp_enabled_at IS NULL OR totp_secret_enc IS NOT NULL)
);
ALTER TABLE user_credential ENABLE ROW LEVEL SECURITY;
ALTER TABLE user_credential FORCE ROW LEVEL SECURITY;
CREATE POLICY self ON user_credential
    USING (user_id = ppc_time_current_user()) WITH CHECK (user_id = ppc_time_current_user());

-- Sessions: only the SHA-256 of the token (and of the CSRF token) is stored.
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
    USING (token_sha256 = NULLIF(current_setting('ppc_time.session_token', true), '')
           OR user_id = ppc_time_current_user())
    WITH CHECK (user_id = ppc_time_current_user());

-- Audit chain without a tenant (sign-ins): always writable, readable only with audit_system.
CREATE POLICY system_insert ON audit_log FOR INSERT WITH CHECK (organization_id IS NULL);
CREATE POLICY system_read ON audit_log FOR SELECT
    USING (organization_id IS NULL AND current_setting('ppc_time.audit_system', true) = 'on');

GRANT SELECT, INSERT, UPDATE ON user_credential, user_session TO ppc_time_app;
GRANT EXECUTE ON FUNCTION ppc_time_current_user(), ppc_time_rfc3339(timestamptz) TO ppc_time_app;
