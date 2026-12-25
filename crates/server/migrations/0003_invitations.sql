-- Copyright 2026 Ing. Wolfgang Preier
-- SPDX-License-Identifier: Apache-2.0
--
-- 0003: invitations to a tenant.
--
-- Additional context variable per transaction (see 0002):
--   ppc_time.invite_token   SHA-256 (hex) of the presented invitation token

-- Only the SHA-256 of the token is stored.
CREATE TABLE invitation (
    organization_id  uuid NOT NULL REFERENCES organization (id),
    id               uuid NOT NULL,
    email            text NOT NULL CHECK (length(email) BETWEEN 3 AND 254 AND position('@' in email) > 1
                                          AND email = lower(email)),
    role             text NOT NULL CHECK (role IN ('owner', 'admin', 'manager', 'member', 'accountant', 'kiosk')),
    token_sha256     text NOT NULL UNIQUE CHECK (token_sha256 ~ '^[0-9a-f]{64}$'),
    invited_by       uuid NOT NULL,
    created_at       timestamptz NOT NULL DEFAULT now(),
    expires_at       timestamptz NOT NULL,
    accepted_at      timestamptz,
    accepted_user_id uuid REFERENCES app_user (id),
    revoked_at       timestamptz,
    PRIMARY KEY (organization_id, id),
    FOREIGN KEY (organization_id, invited_by) REFERENCES membership (organization_id, user_id),
    CHECK ((accepted_at IS NULL) = (accepted_user_id IS NULL)),
    CHECK (accepted_at IS NULL OR revoked_at IS NULL)
);
-- At most one open invitation per email and tenant.
CREATE UNIQUE INDEX invitation_open_uq ON invitation (organization_id, email)
    WHERE accepted_at IS NULL AND revoked_at IS NULL;

ALTER TABLE invitation ENABLE ROW LEVEL SECURITY;
ALTER TABLE invitation FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON invitation
    USING (organization_id = ppc_time_current_org()) WITH CHECK (organization_id = ppc_time_current_org());
-- Whoever knows the token may read exactly this invitation (before sign-in).
CREATE POLICY by_token ON invitation FOR SELECT
    USING (token_sha256 = NULLIF(current_setting('ppc_time.invite_token', true), ''));

GRANT SELECT, INSERT, UPDATE ON invitation TO ppc_time_app;
