-- Copyright 2026 Ing. Wolfgang Preier
-- SPDX-License-Identifier: Apache-2.0
--
-- 0015: calendar view of the time entries (F-ZE-04).

ALTER TABLE organization
    -- Times drawn or dragged in the calendar move in steps of this many minutes. The exact entry stays possible.
    ADD COLUMN calendar_step smallint NOT NULL DEFAULT 15 CHECK (calendar_step IN (1, 5, 6, 10, 15, 30, 60));
