-- Copyright 2026 Ing. Wolfgang Preier
-- SPDX-License-Identifier: Apache-2.0
--
-- 0006: e-mail through M-Con (F-TM-01, F-TM-13, F-ZE-06): outbox, password reset, timer reminder.
--
-- Additional context variables per transaction (see 0002):
--   ppc_time.mail_worker    'on' only while the service works on the outbox
--   ppc_time.reset_token    SHA-256 (hex) of the presented password reset token

-- Hours after which a running timer triggers a reminder; NULL switches it off.
-- Nothing is sent as long as M-Con is not configured.
ALTER TABLE organization
    ADD COLUMN timer_reminder_hours smallint DEFAULT 10 CHECK (timer_reminder_hours BETWEEN 1 AND 24);

CREATE TABLE mail_outbox (
    id              uuid PRIMARY KEY,
    organization_id uuid REFERENCES organization (id),
    kind            text NOT NULL CHECK (kind IN ('invitation', 'password_reset', 'timer_reminder')),
    -- invitation, password_reset or time_entry
    reference_id    uuid NOT NULL,
    -- Request body for M-Con, ChaCha20-Poly1305 with data_key, context = id. It contains the address
    -- and possibly a token, so it is removed as soon as it is no longer needed.
    body_enc        bytea,
    status          text NOT NULL DEFAULT 'queued'
                    CHECK (status IN ('queued', 'accepted', 'sent', 'blocked', 'failed')),
    attempts        integer NOT NULL DEFAULT 0,
    next_attempt_at timestamptz NOT NULL DEFAULT now(),
    expires_at      timestamptz NOT NULL,
    mcon_id         text CHECK (length(mcon_id) BETWEEN 1 AND 100),
    last_error      text CHECK (length(last_error) <= 300),
    created_at      timestamptz NOT NULL DEFAULT now(),
    updated_at      timestamptz NOT NULL DEFAULT now(),
    CHECK ((status = 'queued') = (body_enc IS NOT NULL)),
    CHECK ((kind = 'password_reset') = (organization_id IS NULL))
);
-- One message per occasion: a timer is only reminded of once.
CREATE UNIQUE INDEX mail_outbox_reference_uq ON mail_outbox (kind, reference_id);
CREATE INDEX mail_outbox_queued_idx ON mail_outbox (next_attempt_at) WHERE status = 'queued';
CREATE INDEX mail_outbox_mcon_idx ON mail_outbox (mcon_id);
ALTER TABLE mail_outbox ENABLE ROW LEVEL SECURITY;
ALTER TABLE mail_outbox FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON mail_outbox
    USING (organization_id = ppc_time_current_org()) WITH CHECK (organization_id = ppc_time_current_org());
CREATE POLICY reset_insert ON mail_outbox FOR INSERT WITH CHECK (kind = 'password_reset');
CREATE POLICY worker ON mail_outbox
    USING (current_setting('ppc_time.mail_worker', true) = 'on')
    WITH CHECK (current_setting('ppc_time.mail_worker', true) = 'on');
-- The worker looks for running timers tenant by tenant; for this it only has to know the tenants.
CREATE POLICY mail_worker ON organization FOR SELECT
    USING (current_setting('ppc_time.mail_worker', true) = 'on');

-- Only the SHA-256 of the token is stored.
CREATE TABLE password_reset (
    id           uuid PRIMARY KEY,
    user_id      uuid NOT NULL REFERENCES app_user (id),
    token_sha256 text NOT NULL UNIQUE CHECK (token_sha256 ~ '^[0-9a-f]{64}$'),
    created_at   timestamptz NOT NULL DEFAULT now(),
    expires_at   timestamptz NOT NULL,
    used_at      timestamptz
);
CREATE INDEX password_reset_user_idx ON password_reset (user_id);
ALTER TABLE password_reset ENABLE ROW LEVEL SECURITY;
ALTER TABLE password_reset FORCE ROW LEVEL SECURITY;
CREATE POLICY self ON password_reset
    USING (user_id = ppc_time_current_user()) WITH CHECK (user_id = ppc_time_current_user());
CREATE POLICY by_token ON password_reset FOR SELECT
    USING (token_sha256 = NULLIF(current_setting('ppc_time.reset_token', true), ''));

GRANT SELECT, INSERT, UPDATE, DELETE ON mail_outbox, password_reset TO ppc_time_app;
