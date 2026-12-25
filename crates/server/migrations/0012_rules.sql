-- Copyright 2026 Ing. Wolfgang Preier
-- SPDX-License-Identifier: Apache-2.0
--
-- 0012: rules per organisation: working week, rest days, public holidays, absences, time account,
-- approval, record, rights of managers and accounting. The defaults are what applied before.

-- Which public holidays apply, one by one. Changing the type instead of adding a column: an UPDATE would
-- not reach any row here because of row-level security.
ALTER TABLE organization DROP CONSTRAINT IF EXISTS organization_public_holidays_check;
ALTER TABLE organization ALTER COLUMN public_holidays DROP DEFAULT;
ALTER TABLE organization ALTER COLUMN public_holidays TYPE text[] USING CASE public_holidays WHEN 'AT' THEN
    ARRAY['new_year', 'epiphany', 'easter_monday', 'labour_day', 'ascension', 'whit_monday', 'corpus_christi',
          'assumption', 'national_day', 'all_saints', 'immaculate_conception', 'christmas', 'st_stephen']
    ELSE '{}'::text[] END;
ALTER TABLE organization RENAME COLUMN public_holidays TO holidays;
ALTER TABLE organization
    ALTER COLUMN holidays SET DEFAULT
        ARRAY['new_year', 'epiphany', 'easter_monday', 'labour_day', 'ascension', 'whit_monday', 'corpus_christi',
              'assumption', 'national_day', 'all_saints', 'immaculate_conception', 'christmas', 'st_stephen'],
    ADD CHECK (array_position(holidays, NULL) IS NULL AND holidays <@
        ARRAY['new_year', 'epiphany', 'good_friday', 'easter_monday', 'labour_day', 'ascension', 'whit_monday',
              'corpus_christi', 'assumption', 'national_day', 'all_saints', 'immaculate_conception', 'christmas',
              'st_stephen']);

ALTER TABLE organization
    -- Usual minutes from Monday to Sunday: suggestion for target hours, and the working days of everyone without them.
    ADD COLUMN work_week smallint[] NOT NULL DEFAULT '{480,480,480,480,480,0,0}' CHECK (
        array_ndims(work_week) = 1 AND array_length(work_week, 1) = 7 AND array_position(work_week, NULL) IS NULL
        AND 0 <= ALL (work_week) AND 1440 >= ALL (work_week)),
    -- When a day usually begins, in minutes after midnight.
    ADD COLUMN day_start smallint NOT NULL DEFAULT 480 CHECK (day_start BETWEEN 0 AND 1439),
    -- Weekdays of the weekly rest, 1 is Monday (§§ 3 and 4 ARG), and when it begins on the day before; 24: not before midnight.
    ADD COLUMN rest_days smallint[] NOT NULL DEFAULT '{7}' CHECK (
        array_position(rest_days, NULL) IS NULL AND rest_days <@ '{1,2,3,4,5,6,7}'::smallint[]),
    ADD COLUMN rest_start_hour smallint NOT NULL DEFAULT 13 CHECK (rest_start_hour BETWEEN 0 AND 24),

    -- Whether colleagues see why someone is away. That someone is away, they always see.
    ADD COLUMN absence_kinds_public boolean NOT NULL DEFAULT false,
    ADD COLUMN absence_approval boolean NOT NULL DEFAULT true,
    ADD COLUMN sick_approval boolean NOT NULL DEFAULT false,
    ADD COLUMN absence_half_days boolean NOT NULL DEFAULT true,
    ADD COLUMN leave_overdraw boolean NOT NULL DEFAULT true,
    -- Leave lapses this many years after the end of its leave year (§ 4 (5) UrlG); NULL: never.
    ADD COLUMN leave_carry_years smallint CHECK (leave_carry_years BETWEEN 0 AND 10),
    -- Longer sickness gives leave back (§ 5 UrlG), in calendar days.
    ADD COLUMN leave_sick_days smallint NOT NULL DEFAULT 3 CHECK (leave_sick_days BETWEEN 0 AND 30),

    ADD COLUMN account_counts_today boolean NOT NULL DEFAULT false,

    -- § 9 (4) and § 11 (1) AZG
    ADD COLUMN max_average_hours smallint NOT NULL DEFAULT 48 CHECK (max_average_hours BETWEEN 30 AND 60),
    ADD COLUMN break_after_hours smallint NOT NULL DEFAULT 6 CHECK (break_after_hours BETWEEN 1 AND 12),
    ADD COLUMN min_break_part_minutes smallint NOT NULL DEFAULT 10 CHECK (min_break_part_minutes BETWEEN 1 AND 30),

    ADD COLUMN lock_on_submit boolean NOT NULL DEFAULT true,
    ADD COLUMN record_signatures boolean NOT NULL DEFAULT true,
    ADD COLUMN record_absence_kinds boolean NOT NULL DEFAULT true,

    -- What these roles may do beyond what is fixed for them (crates/server/src/rbac.rs).
    ADD COLUMN manager_rights text[] NOT NULL DEFAULT '{correct_team,decide_team,manage_projects}',
    ADD COLUMN accountant_rights text[] NOT NULL DEFAULT '{view_amounts}',
    ADD CHECK (array_position(manager_rights || accountant_rights, NULL) IS NULL
        AND manager_rights || accountant_rights <@
            '{correct_team,decide_team,decide_own,manage_projects,manage_hours,view_amounts,manage_rates}'::text[]);

-- Days off that come back every year, from the year of `day` up to `last_year`.
ALTER TABLE company_holiday
    ADD COLUMN yearly boolean NOT NULL DEFAULT false,
    ADD COLUMN last_year smallint CHECK (last_year BETWEEN 2000 AND 2099);
