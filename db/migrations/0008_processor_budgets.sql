BEGIN;
SET LOCAL ROLE scheduled_schema_owner;

CREATE TABLE scheduled_tenants.processing_budget (
    installation_id uuid NOT NULL, workspace_id uuid NOT NULL, id uuid NOT NULL,
    principal_id uuid,
    unit text NOT NULL CHECK (unit IN ('nano_usd','speech_seconds','jev_calls','jev_tokens','model_tokens','embedding_tokens','storage_bytes','account_slots','workflow_steps')),
    period_start timestamptz NOT NULL, period_end timestamptz NOT NULL CHECK (period_end > period_start),
    limit_units bigint NOT NULL CHECK (limit_units >= 0),
    live_headroom bigint NOT NULL CHECK (live_headroom BETWEEN 0 AND limit_units),
    reserved bigint NOT NULL DEFAULT 0 CHECK (reserved >= 0),
    settled bigint NOT NULL DEFAULT 0 CHECK (settled >= 0),
    version bigint NOT NULL DEFAULT 1 CHECK (version BETWEEN 1 AND 9007199254740991),
    PRIMARY KEY (installation_id, workspace_id, id),
    FOREIGN KEY (installation_id, workspace_id) REFERENCES scheduled_tenants.workspace (installation_id, id),
    FOREIGN KEY (installation_id, workspace_id, principal_id) REFERENCES scheduled_tenants.membership (installation_id, workspace_id, principal_id),
    CHECK (reserved <= limit_units - settled)
);
CREATE INDEX processing_budget_scope ON scheduled_tenants.processing_budget
    (installation_id, workspace_id, unit, principal_id, period_start, period_end);

CREATE TABLE scheduled_tenants.budget_reservation (
    installation_id uuid NOT NULL, workspace_id uuid NOT NULL, principal_id uuid NOT NULL, id uuid NOT NULL,
    digest bytea NOT NULL CHECK (octet_length(digest) = 32),
    state text NOT NULL CHECK (state IN ('reserved','unknown','cancelled','settled')),
    cancel_requested boolean NOT NULL DEFAULT false,
    PRIMARY KEY (installation_id, workspace_id, principal_id, id),
    FOREIGN KEY (installation_id, workspace_id, principal_id) REFERENCES scheduled_tenants.membership (installation_id, workspace_id, principal_id)
);

CREATE TABLE scheduled_tenants.budget_allocation (
    installation_id uuid NOT NULL, workspace_id uuid NOT NULL, principal_id uuid NOT NULL,
    reservation_id uuid NOT NULL, budget_id uuid NOT NULL, amount bigint NOT NULL CHECK (amount > 0),
    PRIMARY KEY (installation_id, workspace_id, principal_id, reservation_id, budget_id),
    FOREIGN KEY (installation_id, workspace_id, principal_id, reservation_id)
        REFERENCES scheduled_tenants.budget_reservation (installation_id, workspace_id, principal_id, id),
    FOREIGN KEY (installation_id, workspace_id, budget_id)
        REFERENCES scheduled_tenants.processing_budget (installation_id, workspace_id, id)
);

ALTER TABLE scheduled_tenants.processing_budget ENABLE ROW LEVEL SECURITY;
ALTER TABLE scheduled_tenants.processing_budget FORCE ROW LEVEL SECURITY;
ALTER TABLE scheduled_tenants.budget_reservation ENABLE ROW LEVEL SECURITY;
ALTER TABLE scheduled_tenants.budget_reservation FORCE ROW LEVEL SECURITY;
ALTER TABLE scheduled_tenants.budget_allocation ENABLE ROW LEVEL SECURITY;
ALTER TABLE scheduled_tenants.budget_allocation FORCE ROW LEVEL SECURITY;

CREATE POLICY budget_read ON scheduled_tenants.processing_budget FOR SELECT TO scheduled_application
    USING (scheduled_tenants.viewer_scope(installation_id, workspace_id, scheduled_tenants.current_principal())
       AND (principal_id IS NULL OR principal_id = scheduled_tenants.current_principal()));
CREATE POLICY budget_adjust ON scheduled_tenants.processing_budget FOR UPDATE TO scheduled_application
    USING (scheduled_tenants.viewer_scope(installation_id, workspace_id, scheduled_tenants.current_principal())
       AND (principal_id IS NULL OR principal_id = scheduled_tenants.current_principal()))
    WITH CHECK (scheduled_tenants.viewer_scope(installation_id, workspace_id, scheduled_tenants.current_principal())
       AND (principal_id IS NULL OR principal_id = scheduled_tenants.current_principal())
       AND current_setting('scheduled.purpose', true) = 'manual_write');
CREATE POLICY reservation_scope ON scheduled_tenants.budget_reservation TO scheduled_application
    USING (scheduled_tenants.viewer_scope(installation_id, workspace_id, principal_id))
    WITH CHECK (scheduled_tenants.viewer_scope(installation_id, workspace_id, principal_id)
            AND current_setting('scheduled.purpose', true) = 'manual_write');
CREATE POLICY allocation_scope ON scheduled_tenants.budget_allocation TO scheduled_application
    USING (scheduled_tenants.viewer_scope(installation_id, workspace_id, principal_id))
    WITH CHECK (scheduled_tenants.viewer_scope(installation_id, workspace_id, principal_id)
            AND current_setting('scheduled.purpose', true) = 'manual_write');

GRANT SELECT ON scheduled_tenants.processing_budget TO scheduled_application;
GRANT UPDATE (reserved, settled, version) ON scheduled_tenants.processing_budget TO scheduled_application;
GRANT SELECT, INSERT ON scheduled_tenants.budget_reservation, scheduled_tenants.budget_allocation TO scheduled_application;
GRANT UPDATE (state, cancel_requested) ON scheduled_tenants.budget_reservation TO scheduled_application;

COMMIT;
