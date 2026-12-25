-- Copyright 2026 Ing. Wolfgang Preier
-- SPDX-License-Identifier: Apache-2.0
--
-- 0007: target hours, overtime and time account (F-TM-07). Balances are always calculated,
-- never stored. People without a schedule have no time account.

-- What the target hours are compared with: time entries or stamps.
ALTER TABLE organization
    ADD COLUMN time_account_source text NOT NULL DEFAULT 'entries'
        CHECK (time_account_source IN ('entries', 'clock'));

-- Agreed hours of a person from a day on, until the next schedule. The first one opens the time account.
CREATE TABLE work_schedule (
    organization_id uuid NOT NULL,
    id              uuid NOT NULL,
    user_id         uuid NOT NULL,
    valid_from      date NOT NULL CHECK (valid_from BETWEEN '2000-01-01' AND '2099-12-31'),
    -- Monday to Sunday
    minutes         smallint[] NOT NULL CHECK (
        array_ndims(minutes) = 1 AND array_length(minutes, 1) = 7 AND array_position(minutes, NULL) IS NULL
        AND 0 <= ALL (minutes) AND 1440 >= ALL (minutes)),
    created_at      timestamptz NOT NULL DEFAULT now(),
    -- Removed or replaced; kept for traceability.
    removed_at      timestamptz,
    PRIMARY KEY (organization_id, id),
    FOREIGN KEY (organization_id, user_id) REFERENCES membership (organization_id, user_id)
);
CREATE UNIQUE INDEX work_schedule_valid_uq ON work_schedule (organization_id, user_id, valid_from)
    WHERE removed_at IS NULL;

-- Manual bookings: opening balance, overtime paid out, corrections. Immutable; a mistake is
-- offset by a counter-booking.
CREATE TABLE time_account_booking (
    organization_id uuid NOT NULL,
    id              uuid NOT NULL,
    user_id         uuid NOT NULL,
    day             date NOT NULL CHECK (day BETWEEN '2000-01-01' AND '2099-12-31'),
    minutes         integer NOT NULL CHECK (minutes <> 0 AND minutes BETWEEN -600000 AND 600000),
    reason          text NOT NULL CHECK (length(reason) BETWEEN 3 AND 500),
    created_by      uuid NOT NULL,
    created_at      timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (organization_id, id),
    FOREIGN KEY (organization_id, user_id) REFERENCES membership (organization_id, user_id),
    FOREIGN KEY (organization_id, created_by) REFERENCES membership (organization_id, user_id)
);
CREATE INDEX time_account_booking_user_idx ON time_account_booking (organization_id, user_id, day);
CREATE TRIGGER time_account_booking_immutable BEFORE UPDATE OR DELETE ON time_account_booking
    FOR EACH ROW EXECUTE FUNCTION ppc_time_forbid_change();
CREATE TRIGGER time_account_booking_no_truncate BEFORE TRUNCATE ON time_account_booking
    FOR EACH STATEMENT EXECUTE FUNCTION ppc_time_forbid_change();

ALTER TABLE work_schedule ENABLE ROW LEVEL SECURITY;
ALTER TABLE work_schedule FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON work_schedule
    USING (organization_id = ppc_time_current_org()) WITH CHECK (organization_id = ppc_time_current_org());
ALTER TABLE time_account_booking ENABLE ROW LEVEL SECURITY;
ALTER TABLE time_account_booking FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON time_account_booking
    USING (organization_id = ppc_time_current_org()) WITH CHECK (organization_id = ppc_time_current_org());

GRANT SELECT, INSERT, UPDATE ON work_schedule TO ppc_time_app;
GRANT SELECT, INSERT ON time_account_booking TO ppc_time_app;
