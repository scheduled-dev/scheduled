BEGIN;
SET LOCAL ROLE scheduled_schema_owner;

CREATE TABLE scheduled_tenants.processor_route (
    installation_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    id uuid NOT NULL,
    provider text NOT NULL CHECK (provider IN ('ollama', 'jev', 'deepgram', 'synthetic')),
    region text NOT NULL CHECK (char_length(region) BETWEEN 1 AND 80),
    purpose text NOT NULL CHECK (char_length(purpose) BETWEEN 1 AND 80),
    data_class text NOT NULL CHECK (data_class IN ('mail', 'calendar', 'contacts', 'speech')),
    terms_digest bytea NOT NULL CHECK (octet_length(terms_digest) = 32),
    agreement_revision text NOT NULL CHECK (char_length(agreement_revision) BETWEEN 1 AND 120),
    retention_seconds integer NOT NULL CHECK (retention_seconds >= 0),
    sensitive boolean NOT NULL,
    no_training boolean NOT NULL CHECK (no_training),
    active boolean NOT NULL,
    qualified_until timestamptz NOT NULL,
    PRIMARY KEY (installation_id, workspace_id, id),
    FOREIGN KEY (installation_id, workspace_id) REFERENCES scheduled_tenants.workspace (installation_id, id),
    CHECK (NOT sensitive OR retention_seconds = 0)
);

CREATE TABLE scheduled_tenants.processor_source_scope (
    installation_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    principal_id uuid NOT NULL,
    source_id uuid NOT NULL,
    route_id uuid NOT NULL,
    scope_epoch bigint NOT NULL CHECK (scope_epoch > 0),
    expires_at timestamptz NOT NULL,
    active boolean NOT NULL,
    PRIMARY KEY (installation_id, workspace_id, principal_id, source_id, route_id),
    FOREIGN KEY (installation_id, workspace_id, principal_id)
        REFERENCES scheduled_tenants.membership (installation_id, workspace_id, principal_id),
    FOREIGN KEY (installation_id, workspace_id, route_id)
        REFERENCES scheduled_tenants.processor_route (installation_id, workspace_id, id)
);

CREATE TABLE scheduled_tenants.processor_consent (
    installation_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    principal_id uuid NOT NULL,
    route_id uuid NOT NULL,
    version bigint NOT NULL CHECK (version BETWEEN 1 AND 9007199254740991),
    allowed boolean NOT NULL,
    terms_digest bytea NOT NULL CHECK (octet_length(terms_digest) = 32),
    expires_at timestamptz NOT NULL,
    PRIMARY KEY (installation_id, workspace_id, principal_id, route_id, version),
    FOREIGN KEY (installation_id, workspace_id, principal_id)
        REFERENCES scheduled_tenants.membership (installation_id, workspace_id, principal_id),
    FOREIGN KEY (installation_id, workspace_id, route_id)
        REFERENCES scheduled_tenants.processor_route (installation_id, workspace_id, id)
);

CREATE TABLE scheduled_tenants.processor_consent_audit (
    installation_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    principal_id uuid NOT NULL,
    route_id uuid NOT NULL,
    version bigint NOT NULL,
    device_id uuid NOT NULL,
    membership_epoch bigint NOT NULL CHECK (membership_epoch > 0),
    recorded_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (installation_id, workspace_id, principal_id, route_id, version),
    FOREIGN KEY (installation_id, workspace_id, principal_id, route_id, version)
        REFERENCES scheduled_tenants.processor_consent (installation_id, workspace_id, principal_id, route_id, version),
    FOREIGN KEY (installation_id, device_id) REFERENCES scheduled_tenants.device (installation_id, id)
);

ALTER TABLE scheduled_tenants.processor_route ENABLE ROW LEVEL SECURITY;
ALTER TABLE scheduled_tenants.processor_route FORCE ROW LEVEL SECURITY;
ALTER TABLE scheduled_tenants.processor_source_scope ENABLE ROW LEVEL SECURITY;
ALTER TABLE scheduled_tenants.processor_source_scope FORCE ROW LEVEL SECURITY;
ALTER TABLE scheduled_tenants.processor_consent ENABLE ROW LEVEL SECURITY;
ALTER TABLE scheduled_tenants.processor_consent FORCE ROW LEVEL SECURITY;
ALTER TABLE scheduled_tenants.processor_consent_audit ENABLE ROW LEVEL SECURITY;
ALTER TABLE scheduled_tenants.processor_consent_audit FORCE ROW LEVEL SECURITY;

CREATE POLICY processor_route_read ON scheduled_tenants.processor_route FOR SELECT TO scheduled_application
    USING (scheduled_tenants.active_actor(installation_id, workspace_id, scheduled_tenants.current_principal())
       AND current_setting('scheduled.role', true) <> 'guest');
CREATE POLICY processor_source_read ON scheduled_tenants.processor_source_scope FOR SELECT TO scheduled_application
    USING (scheduled_tenants.active_actor(installation_id, workspace_id, principal_id)
       AND current_setting('scheduled.role', true) <> 'guest');
CREATE POLICY processor_consent_read ON scheduled_tenants.processor_consent FOR SELECT TO scheduled_application
    USING (scheduled_tenants.active_actor(installation_id, workspace_id, principal_id));
CREATE POLICY processor_consent_write ON scheduled_tenants.processor_consent FOR INSERT TO scheduled_application
    WITH CHECK (scheduled_tenants.active_actor(installation_id, workspace_id, principal_id)
            AND current_setting('scheduled.purpose', true) = 'manual_write'
            AND current_setting('scheduled.role', true) <> 'guest');
CREATE POLICY processor_audit_read ON scheduled_tenants.processor_consent_audit FOR SELECT TO scheduled_application
    USING (scheduled_tenants.active_actor(installation_id, workspace_id, principal_id));
CREATE POLICY processor_audit_write ON scheduled_tenants.processor_consent_audit FOR INSERT TO scheduled_application
    WITH CHECK (scheduled_tenants.active_actor(installation_id, workspace_id, principal_id)
            AND device_id = scheduled_tenants.current_device()
            AND membership_epoch = NULLIF(current_setting('scheduled.membership_epoch', true), '')::bigint
            AND current_setting('scheduled.purpose', true) = 'manual_write'
            AND current_setting('scheduled.role', true) <> 'guest');

GRANT SELECT ON scheduled_tenants.processor_route, scheduled_tenants.processor_source_scope TO scheduled_application;
GRANT SELECT, INSERT ON scheduled_tenants.processor_consent, scheduled_tenants.processor_consent_audit TO scheduled_application;

COMMIT;
