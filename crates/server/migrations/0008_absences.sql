-- Copyright 2026 Ing. Wolfgang Preier
-- SPDX-License-Identifier: Apache-2.0
--
-- 0008: time off and public holidays (F-TM-05, F-TM-06). Statutory holidays are calculated
-- (crates/server/src/leave.rs); days of leave and what is left of them are never stored.

-- Statutory public holidays that apply to the organisation.
ALTER TABLE organization
    ADD COLUMN public_holidays text NOT NULL DEFAULT 'AT' CHECK (public_holidays IN ('AT', 'none'));

-- Further days off for the whole organisation, e.g. company holidays.
CREATE TABLE company_holiday (
    organization_id uuid NOT NULL REFERENCES organization (id),
    id              uuid NOT NULL,
    day             date NOT NULL CHECK (day BETWEEN '2000-01-01' AND '2099-12-31'),
    name            text NOT NULL CHECK (length(name) BETWEEN 1 AND 100),
    half_day        boolean NOT NULL DEFAULT false,
    created_at      timestamptz NOT NULL DEFAULT now(),
    -- Removed; kept for traceability.
    removed_at      timestamptz,
    PRIMARY KEY (organization_id, id)
);
CREATE UNIQUE INDEX company_holiday_day_uq ON company_holiday (organization_id, day) WHERE removed_at IS NULL;

CREATE TABLE absence (
    organization_id uuid NOT NULL,
    id              uuid NOT NULL,
    user_id         uuid NOT NULL,
    kind            text NOT NULL CHECK (kind IN ('vacation', 'sick', 'time_in_lieu', 'special')),
    status          text NOT NULL CHECK (status IN ('requested', 'approved', 'rejected', 'cancelled')),
    from_day        date NOT NULL CHECK (from_day BETWEEN '2000-01-01' AND '2099-12-31'),
    to_day          date NOT NULL CHECK (to_day BETWEEN from_day AND '2099-12-31' AND to_day - from_day < 366),
    half_day        boolean NOT NULL DEFAULT false,
    note            text CHECK (length(note) BETWEEN 1 AND 500),
    created_by      uuid NOT NULL,
    created_at      timestamptz NOT NULL DEFAULT now(),
    -- The last decision: approved, rejected or cancelled.
    decided_by      uuid,
    decided_at      timestamptz,
    decision_reason text CHECK (length(decision_reason) BETWEEN 3 AND 500),
    PRIMARY KEY (organization_id, id),
    FOREIGN KEY (organization_id, user_id) REFERENCES membership (organization_id, user_id),
    FOREIGN KEY (organization_id, created_by) REFERENCES membership (organization_id, user_id),
    FOREIGN KEY (organization_id, decided_by) REFERENCES membership (organization_id, user_id),
    CHECK (NOT half_day OR from_day = to_day),
    -- No place for a diagnosis (docs/COMPLIANCE.md).
    CHECK (kind <> 'sick' OR note IS NULL)
);
CREATE INDEX absence_user_idx ON absence (organization_id, user_id, from_day);

-- Leave per year, counted in half days. A leave year begins on `valid_from` and on every
-- anniversary, until the next entitlement.
CREATE TABLE leave_entitlement (
    organization_id uuid NOT NULL,
    id              uuid NOT NULL,
    user_id         uuid NOT NULL,
    valid_from      date NOT NULL CHECK (valid_from BETWEEN '2000-01-01' AND '2099-12-31'),
    half_days       integer NOT NULL CHECK (half_days BETWEEN 0 AND 200),
    created_at      timestamptz NOT NULL DEFAULT now(),
    removed_at      timestamptz,
    PRIMARY KEY (organization_id, id),
    FOREIGN KEY (organization_id, user_id) REFERENCES membership (organization_id, user_id)
);
CREATE UNIQUE INDEX leave_entitlement_valid_uq ON leave_entitlement (organization_id, user_id, valid_from)
    WHERE removed_at IS NULL;

-- Leave brought along, paid out, lapsed or corrected. Immutable like the bookings of the time account.
CREATE TABLE leave_booking (
    organization_id uuid NOT NULL,
    id              uuid NOT NULL,
    user_id         uuid NOT NULL,
    day             date NOT NULL CHECK (day BETWEEN '2000-01-01' AND '2099-12-31'),
    half_days       integer NOT NULL CHECK (half_days <> 0 AND half_days BETWEEN -1000 AND 1000),
    reason          text NOT NULL CHECK (length(reason) BETWEEN 3 AND 500),
    created_by      uuid NOT NULL,
    created_at      timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (organization_id, id),
    FOREIGN KEY (organization_id, user_id) REFERENCES membership (organization_id, user_id),
    FOREIGN KEY (organization_id, created_by) REFERENCES membership (organization_id, user_id)
);
CREATE INDEX leave_booking_user_idx ON leave_booking (organization_id, user_id, day);
CREATE TRIGGER leave_booking_immutable BEFORE UPDATE OR DELETE ON leave_booking
    FOR EACH ROW EXECUTE FUNCTION ppc_time_forbid_change();
CREATE TRIGGER leave_booking_no_truncate BEFORE TRUNCATE ON leave_booking
    FOR EACH STATEMENT EXECUTE FUNCTION ppc_time_forbid_change();

DO $$
DECLARE t text;
BEGIN
    FOREACH t IN ARRAY ARRAY['company_holiday', 'absence', 'leave_entitlement', 'leave_booking'] LOOP
        EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY', t);
        EXECUTE format('ALTER TABLE %I FORCE ROW LEVEL SECURITY', t);
        EXECUTE format('CREATE POLICY tenant ON %I USING (organization_id = ppc_time_current_org())
                        WITH CHECK (organization_id = ppc_time_current_org())', t);
    END LOOP;
END $$;

GRANT SELECT, INSERT, UPDATE ON company_holiday, absence, leave_entitlement TO ppc_time_app;
GRANT SELECT, INSERT ON leave_booking TO ppc_time_app;
