-- Copyright 2026 Ing. Wolfgang Preier
-- SPDX-License-Identifier: Apache-2.0
--
-- One-time conversion of a database from up to 0.2.4 ("PPC-Stechuhr") to the names of PPC-Time.
-- Run by `ppc-time-ctl migrate` in one transaction, before pending migrations. The result must be
-- identical to a new installation (checked by tests/database.rs). No business data is touched.
-- Database and roles were renamed before by deploy/rename-from-stechuhr.
DO $$
BEGIN
    -- 0001. Policies and triggers refer to functions by OID, so renaming keeps them working.
    ALTER FUNCTION stechuhr_current_org() RENAME TO ppc_time_current_org;
    ALTER FUNCTION stechuhr_forbid_change() RENAME TO ppc_time_forbid_change;
    CREATE OR REPLACE FUNCTION ppc_time_current_org() RETURNS uuid
        LANGUAGE sql STABLE PARALLEL SAFE
        AS $f$ SELECT NULLIF(current_setting('ppc_time.org_id', true), '')::uuid $f$;
    CREATE OR REPLACE FUNCTION ppc_time_forbid_change() RETURNS trigger
        LANGUAGE plpgsql
        AS $f$
BEGIN
    RAISE EXCEPTION 'Table % is immutable (% not allowed)', TG_TABLE_NAME, TG_OP
        USING ERRCODE = 'insufficient_privilege';
END
$f$;

    -- 0002
    IF to_regclass('public.user_session') IS NOT NULL THEN
        ALTER FUNCTION stechuhr_current_user() RENAME TO ppc_time_current_user;
        ALTER FUNCTION stechuhr_rfc3339(timestamptz) RENAME TO ppc_time_rfc3339;
        CREATE OR REPLACE FUNCTION ppc_time_current_user() RETURNS uuid
            LANGUAGE sql STABLE PARALLEL SAFE
            AS $f$ SELECT NULLIF(current_setting('ppc_time.user_id', true), '')::uuid $f$;
        ALTER POLICY login_lookup ON app_user
            USING (lower(email) = NULLIF(current_setting('ppc_time.login_email', true), ''));
        ALTER POLICY own ON user_session
            USING (token_sha256 = NULLIF(current_setting('ppc_time.session_token', true), '')
                   OR user_id = ppc_time_current_user());
        ALTER POLICY system_read ON audit_log
            USING (organization_id IS NULL AND current_setting('ppc_time.audit_system', true) = 'on');
    END IF;

    -- 0003
    IF to_regclass('public.invitation') IS NOT NULL THEN
        ALTER POLICY by_token ON invitation
            USING (token_sha256 = NULLIF(current_setting('ppc_time.invite_token', true), ''));
    END IF;
END
$$;
