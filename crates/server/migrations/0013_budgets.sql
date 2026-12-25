-- Copyright 2026 Ing. Wolfgang Preier
-- SPDX-License-Identifier: Apache-2.0
--
-- 0013: budgets per project in hours, as an amount or both (F-PR-04). What is used up is always calculated.

ALTER TABLE organization
    -- Warn when this share of a budget is used up, in percent; NULL: only when all of it is.
    ADD COLUMN budget_warn_percent smallint DEFAULT 80 CHECK (budget_warn_percent BETWEEN 1 AND 99),
    -- Only billable time uses up a budget in hours.
    ADD COLUMN budget_billable_only boolean NOT NULL DEFAULT false,
    -- Members see the budgets in hours and how much of them everyone together has used.
    ADD COLUMN budgets_public boolean NOT NULL DEFAULT false,
    -- Tell whoever manages projects by email. Nothing is sent as long as M-Con is not configured.
    ADD COLUMN budget_mail boolean NOT NULL DEFAULT true;

CREATE TABLE project_budget (
    organization_id uuid NOT NULL REFERENCES organization (id),
    project_id      uuid NOT NULL,
    -- NULL: no budget of this kind.
    minutes         integer CHECK (minutes BETWEEN 1 AND 599999),
    cents           bigint CHECK (cents BETWEEN 1 AND 99999999999),
    -- Whether the budget is there once or anew every calendar month or year.
    period          text NOT NULL DEFAULT 'total' CHECK (period IN ('total', 'month', 'year')),
    -- Entries before this day do not count.
    starts_on       date CHECK (starts_on BETWEEN '2000-01-01' AND '2099-12-31'),
    updated_at      timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (organization_id, project_id),
    FOREIGN KEY (organization_id, project_id) REFERENCES project (organization_id, id)
);

-- Which emails about budgets are done. A changed budget and a new period are new occasions.
CREATE TABLE budget_notice (
    organization_id uuid NOT NULL REFERENCES organization (id),
    project_id      uuid NOT NULL,
    measure         text NOT NULL CHECK (measure IN ('hours', 'amount')),
    -- Seconds or cents
    budget          bigint NOT NULL,
    percent         smallint NOT NULL,
    -- First day that counts; '-infinity' if all do.
    since           date NOT NULL,
    created_at      timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (organization_id, project_id, measure, budget, percent, since),
    FOREIGN KEY (organization_id, project_id) REFERENCES project (organization_id, id)
);

ALTER TABLE project_budget ENABLE ROW LEVEL SECURITY;
ALTER TABLE project_budget FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON project_budget USING (organization_id = ppc_time_current_org())
    WITH CHECK (organization_id = ppc_time_current_org());
ALTER TABLE budget_notice ENABLE ROW LEVEL SECURITY;
ALTER TABLE budget_notice FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON budget_notice USING (organization_id = ppc_time_current_org())
    WITH CHECK (organization_id = ppc_time_current_org());
GRANT SELECT, INSERT, UPDATE ON project_budget TO ppc_time_app;
GRANT SELECT, INSERT ON budget_notice TO ppc_time_app;

ALTER TABLE mail_outbox DROP CONSTRAINT mail_outbox_kind_check;
ALTER TABLE mail_outbox
    ADD CONSTRAINT mail_outbox_kind_check CHECK (kind IN ('invitation', 'password_reset', 'timer_reminder', 'budget'));
