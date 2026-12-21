BEGIN;
SET LOCAL ROLE scheduled_schema_owner;

CREATE TABLE scheduled_tenants.workspace (
    installation_id uuid NOT NULL,
    id uuid NOT NULL,
    display_name text NOT NULL CHECK (char_length(display_name) BETWEEN 1 AND 200),
    PRIMARY KEY (installation_id, id)
);

CREATE TABLE scheduled_tenants.work_item (
    installation_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    id uuid NOT NULL,
    title text NOT NULL CHECK (char_length(title) BETWEEN 1 AND 200),
    revision bigint NOT NULL CHECK (revision > 0),
    PRIMARY KEY (installation_id, workspace_id, id),
    FOREIGN KEY (installation_id, workspace_id)
        REFERENCES scheduled_tenants.workspace (installation_id, id)
);

CREATE TABLE scheduled_tenants.work_note (
    installation_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    id uuid NOT NULL,
    work_item_id uuid NOT NULL,
    body text NOT NULL CHECK (char_length(body) BETWEEN 1 AND 4096),
    PRIMARY KEY (installation_id, workspace_id, id),
    FOREIGN KEY (installation_id, workspace_id, work_item_id)
        REFERENCES scheduled_tenants.work_item (installation_id, workspace_id, id)
);
CREATE INDEX work_note_by_item
    ON scheduled_tenants.work_note (installation_id, workspace_id, work_item_id);

CREATE FUNCTION scheduled_tenants.visible_workspace(installation uuid, workspace uuid)
RETURNS boolean LANGUAGE sql STABLE STRICT PARALLEL SAFE
SET search_path = pg_catalog
AS $$
    SELECT installation = NULLIF(current_setting('scheduled.installation', true), '')::uuid
       AND workspace = NULLIF(current_setting('scheduled.workspace', true), '')::uuid
       AND current_setting('scheduled.purpose', true) IN ('manual_read', 'manual_write')
$$;
REVOKE ALL ON FUNCTION scheduled_tenants.visible_workspace(uuid, uuid) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION scheduled_tenants.visible_workspace(uuid, uuid) TO scheduled_application;

ALTER TABLE scheduled_tenants.workspace ENABLE ROW LEVEL SECURITY;
ALTER TABLE scheduled_tenants.workspace FORCE ROW LEVEL SECURITY;
ALTER TABLE scheduled_tenants.work_item ENABLE ROW LEVEL SECURITY;
ALTER TABLE scheduled_tenants.work_item FORCE ROW LEVEL SECURITY;
ALTER TABLE scheduled_tenants.work_note ENABLE ROW LEVEL SECURITY;
ALTER TABLE scheduled_tenants.work_note FORCE ROW LEVEL SECURITY;

CREATE POLICY workspace_read ON scheduled_tenants.workspace FOR SELECT TO scheduled_application
    USING (scheduled_tenants.visible_workspace(installation_id, id));
CREATE POLICY work_item_read ON scheduled_tenants.work_item FOR SELECT TO scheduled_application
    USING (scheduled_tenants.visible_workspace(installation_id, workspace_id));
CREATE POLICY work_note_read ON scheduled_tenants.work_note FOR SELECT TO scheduled_application
    USING (scheduled_tenants.visible_workspace(installation_id, workspace_id));
CREATE POLICY work_item_insert ON scheduled_tenants.work_item FOR INSERT TO scheduled_application
    WITH CHECK (
        scheduled_tenants.visible_workspace(installation_id, workspace_id)
        AND current_setting('scheduled.purpose', true) = 'manual_write'
    );
CREATE POLICY work_note_insert ON scheduled_tenants.work_note FOR INSERT TO scheduled_application
    WITH CHECK (
        scheduled_tenants.visible_workspace(installation_id, workspace_id)
        AND current_setting('scheduled.purpose', true) = 'manual_write'
    );

GRANT SELECT ON scheduled_tenants.workspace TO scheduled_application;
GRANT SELECT, INSERT ON scheduled_tenants.work_item, scheduled_tenants.work_note TO scheduled_application;

COMMIT;
