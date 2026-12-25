-- Copyright 2026 Ing. Wolfgang Preier
-- SPDX-License-Identifier: Apache-2.0
--
-- 0009: warnings according to AZG and ARG (F-TM-14). Warnings are always calculated, never stored.
-- The defaults are the statutory limits; collective or works agreements may allow others.
ALTER TABLE organization
    ADD COLUMN labour_rules text NOT NULL DEFAULT 'AT' CHECK (labour_rules IN ('AT', 'none')),
    -- § 9 (1) AZG
    ADD COLUMN max_daily_hours smallint NOT NULL DEFAULT 12 CHECK (max_daily_hours BETWEEN 8 AND 24),
    ADD COLUMN max_weekly_hours smallint NOT NULL DEFAULT 60 CHECK (max_weekly_hours BETWEEN 40 AND 84),
    -- § 9 (4) AZG: period in which the average must not exceed 48 hours
    ADD COLUMN average_weeks smallint NOT NULL DEFAULT 17 CHECK (average_weeks IN (17, 26, 52)),
    -- § 11 AZG; NULL if breaks need not be recorded, § 26 (5) AZG
    ADD COLUMN min_break_minutes smallint DEFAULT 30 CHECK (min_break_minutes BETWEEN 15 AND 60),
    -- § 12 (1) AZG
    ADD COLUMN min_daily_rest_hours smallint NOT NULL DEFAULT 11 CHECK (min_daily_rest_hours BETWEEN 8 AND 24),
    -- §§ 3 to 5 ARG
    ADD COLUMN min_weekly_rest_hours smallint NOT NULL DEFAULT 36 CHECK (min_weekly_rest_hours BETWEEN 24 AND 48),
    -- Work on Sundays and public holidays, §§ 3 and 7 ARG
    ADD COLUMN warn_days_off boolean NOT NULL DEFAULT true;

-- Off for people the acts do not apply to, e.g. executives (§ 1 (2) AZG).
ALTER TABLE membership ADD COLUMN labour_rules boolean NOT NULL DEFAULT true;
