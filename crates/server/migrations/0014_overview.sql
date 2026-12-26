-- Copyright 2026 Ing. Wolfgang Preier
-- SPDX-License-Identifier: Apache-2.0
--
-- 0014: overview of who is present and of the hours of the week (F-BE-05).

ALTER TABLE organization
    -- What says that someone is present: stamps, a running timer or either of them.
    ADD COLUMN presence_source text NOT NULL DEFAULT 'both' CHECK (presence_source IN ('both', 'clock', 'timer')),
    -- Members see who is present, on a break or away right now, without times or hours.
    ADD COLUMN presence_public boolean NOT NULL DEFAULT false;
