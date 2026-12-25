-- Copyright 2026 Ing. Wolfgang Preier
-- SPDX-License-Identifier: Apache-2.0
--
-- 0011: hourly rates and cost rates (F-PR-03). Amounts are always calculated from the rate that is valid
-- on the day of an entry, never stored; `time_entry.rate_cents` and `currency` from 0001 stay unused.

-- All rates and amounts of a tenant are in one currency, always with two decimals.
ALTER TABLE organization
    ADD COLUMN currency text NOT NULL DEFAULT 'EUR'
        CHECK (currency IN ('EUR', 'CHF', 'CZK', 'DKK', 'GBP', 'HUF', 'NOK', 'PLN', 'RON', 'SEK', 'USD'));

-- A rate applies from a day on until the next one of the same kind for the same subject.
CREATE TABLE rate (
    organization_id uuid NOT NULL REFERENCES organization (id),
    id              uuid NOT NULL,
    -- hourly: what customers are charged; cost: what an hour costs the organisation
    kind            text NOT NULL CHECK (kind IN ('hourly', 'cost')),
    scope           text NOT NULL CHECK (scope IN ('organization', 'person', 'project', 'task')),
    user_id         uuid,
    project_id      uuid,
    task_id         uuid,
    subject_id      uuid NOT NULL GENERATED ALWAYS AS (coalesce(user_id, project_id, task_id, organization_id)) STORED,
    valid_from      date NOT NULL CHECK (valid_from BETWEEN '2000-01-01' AND '2099-12-31'),
    -- Per hour; NULL: no rate of its own from this day on, the next general one applies.
    cents           integer CHECK (cents BETWEEN 0 AND 99999999),
    created_by      uuid NOT NULL,
    created_at      timestamptz NOT NULL DEFAULT now(),
    -- Removed or replaced; kept for traceability.
    removed_at      timestamptz,
    PRIMARY KEY (organization_id, id),
    FOREIGN KEY (organization_id, user_id) REFERENCES membership (organization_id, user_id),
    FOREIGN KEY (organization_id, project_id) REFERENCES project (organization_id, id),
    FOREIGN KEY (organization_id, task_id) REFERENCES task (organization_id, id),
    FOREIGN KEY (organization_id, created_by) REFERENCES membership (organization_id, user_id),
    CHECK ((scope = 'person') = (user_id IS NOT NULL) AND (scope = 'project') = (project_id IS NOT NULL)
           AND (scope = 'task') = (task_id IS NOT NULL)),
    CHECK (kind = 'hourly' OR scope IN ('organization', 'person'))
);
CREATE UNIQUE INDEX rate_valid_uq ON rate (organization_id, kind, scope, subject_id, valid_from)
    WHERE removed_at IS NULL;

ALTER TABLE rate ENABLE ROW LEVEL SECURITY;
ALTER TABLE rate FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON rate USING (organization_id = ppc_time_current_org())
    WITH CHECK (organization_id = ppc_time_current_org());
GRANT SELECT, INSERT, UPDATE ON rate TO ppc_time_app;
