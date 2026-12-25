-- Copyright 2026 Ing. Wolfgang Preier
-- SPDX-License-Identifier: Apache-2.0
--
-- 0010: submit, approve and lock months (F-TM-03, F-TM-04). While a month is submitted or approved, the
-- time entries, absences and stamps in it stay as they are. A month without a row is open.
CREATE TABLE timesheet (
    organization_id uuid NOT NULL,
    id              uuid NOT NULL,
    user_id         uuid NOT NULL,
    -- First day of the month.
    month           date NOT NULL CHECK (month BETWEEN '2000-01-01' AND '2099-12-31' AND extract(day FROM month) = 1),
    status          text NOT NULL CHECK (status IN ('submitted', 'approved', 'rejected', 'withdrawn', 'reopened')),
    submitted_by    uuid NOT NULL,
    submitted_at    timestamptz NOT NULL DEFAULT now(),
    -- The last decision: approved, rejected, withdrawn or reopened.
    decided_by      uuid,
    decided_at      timestamptz,
    decision_reason text CHECK (length(decision_reason) BETWEEN 3 AND 500),
    PRIMARY KEY (organization_id, id),
    FOREIGN KEY (organization_id, user_id) REFERENCES membership (organization_id, user_id),
    FOREIGN KEY (organization_id, submitted_by) REFERENCES membership (organization_id, user_id),
    FOREIGN KEY (organization_id, decided_by) REFERENCES membership (organization_id, user_id),
    CHECK ((status = 'submitted') = (decided_by IS NULL) AND (decided_by IS NULL) = (decided_at IS NULL)),
    CHECK (status NOT IN ('rejected', 'reopened') OR decision_reason IS NOT NULL)
);
-- Every submission is kept; at most one per month locks it.
CREATE UNIQUE INDEX timesheet_locked_uq ON timesheet (organization_id, user_id, month)
    WHERE status IN ('submitted', 'approved');
CREATE INDEX timesheet_user_month_idx ON timesheet (organization_id, user_id, month, submitted_at);

ALTER TABLE timesheet ENABLE ROW LEVEL SECURITY;
ALTER TABLE timesheet FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON timesheet USING (organization_id = ppc_time_current_org())
    WITH CHECK (organization_id = ppc_time_current_org());
GRANT SELECT, INSERT, UPDATE ON timesheet TO ppc_time_app;
