-- Copyright 2026 Ing. Wolfgang Preier
-- SPDX-License-Identifier: Apache-2.0
--
-- 0005: mandatory fields of time entries per tenant (F-ZE-10). The service checks them when an
-- entry is completed or changed; existing entries stay as they are.
ALTER TABLE organization
    ADD COLUMN require_project     boolean NOT NULL DEFAULT false,
    ADD COLUMN require_task        boolean NOT NULL DEFAULT false,
    ADD COLUMN require_description boolean NOT NULL DEFAULT false;
