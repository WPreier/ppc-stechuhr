-- Copyright 2026 Ing. Wolfgang Preier
-- SPDX-License-Identifier: Apache-2.0
--
-- 0004: overview across tenants for `ppc-time-ctl org list` and `user list`.
--
-- Additional context variable per transaction (see 0002):
--   ppc_time.operations     'on' only while ppc-time-ctl reads the overview
--
-- Read-only and only for the owner role, which runs this migration: the service role
-- gains nothing, even if it sets the variable.
CREATE POLICY operations ON organization FOR SELECT TO CURRENT_USER
    USING (current_setting('ppc_time.operations', true) = 'on');
CREATE POLICY operations ON app_user FOR SELECT TO CURRENT_USER
    USING (current_setting('ppc_time.operations', true) = 'on');
CREATE POLICY operations ON membership FOR SELECT TO CURRENT_USER
    USING (current_setting('ppc_time.operations', true) = 'on');
