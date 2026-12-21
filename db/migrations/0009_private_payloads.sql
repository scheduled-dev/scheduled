BEGIN;
SET LOCAL ROLE scheduled_schema_owner;

-- Require an explicit conversion for any database holding predecessor payloads.
ALTER TABLE scheduled_tenants.personal_record NO FORCE ROW LEVEL SECURITY;
ALTER TABLE scheduled_tenants.note_share NO FORCE ROW LEVEL SECURITY;
DO $$
BEGIN
    IF EXISTS (SELECT FROM scheduled_tenants.personal_record)
       OR EXISTS (SELECT FROM scheduled_tenants.note_share) THEN
        RAISE EXCEPTION 'Existing note payloads require conversion before this upgrade';
    END IF;
END
$$;
ALTER TABLE scheduled_tenants.personal_record FORCE ROW LEVEL SECURITY;
ALTER TABLE scheduled_tenants.note_share FORCE ROW LEVEL SECURITY;

ALTER TABLE scheduled_tenants.personal_record DROP COLUMN body;
ALTER TABLE scheduled_tenants.personal_record ADD COLUMN ciphertext bytea NOT NULL
    CHECK (octet_length(ciphertext) BETWEEN 29 AND 16412);
ALTER TABLE scheduled_tenants.note_share DROP COLUMN excerpt;
ALTER TABLE scheduled_tenants.note_share ADD COLUMN ciphertext bytea NOT NULL
    CHECK (octet_length(ciphertext) BETWEEN 29 AND 16412);
GRANT SELECT (source_note, ciphertext) ON scheduled_tenants.note_share TO scheduled_application;

CREATE TABLE scheduled_tenants.note_key (
    installation_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    principal_id uuid NOT NULL,
    note_id uuid NOT NULL,
    wrapped bytea NOT NULL CHECK (octet_length(wrapped) = 60),
    PRIMARY KEY (installation_id, workspace_id, principal_id, note_id),
    FOREIGN KEY (installation_id, workspace_id, principal_id, note_id)
        REFERENCES scheduled_tenants.personal_record (installation_id, workspace_id, principal_id, id)
);

ALTER TABLE scheduled_tenants.note_key ENABLE ROW LEVEL SECURITY;
ALTER TABLE scheduled_tenants.note_key FORCE ROW LEVEL SECURITY;
CREATE POLICY note_key_read ON scheduled_tenants.note_key FOR SELECT TO scheduled_application
    USING (
        scheduled_tenants.viewer_scope(installation_id, workspace_id, principal_id)
        OR EXISTS (SELECT FROM scheduled_tenants.note_share AS share
                   WHERE (share.installation_id, share.workspace_id, share.source_owner, share.source_note)
                       = (note_key.installation_id, note_key.workspace_id, note_key.principal_id, note_key.note_id))
    );
CREATE POLICY note_key_insert ON scheduled_tenants.note_key FOR INSERT TO scheduled_application
    WITH CHECK (scheduled_tenants.viewer_scope(installation_id, workspace_id, principal_id)
        AND current_setting('scheduled.purpose', true) = 'manual_write');
CREATE POLICY note_key_erase ON scheduled_tenants.note_key FOR DELETE TO scheduled_application
    USING (scheduled_tenants.viewer_scope(installation_id, workspace_id, principal_id)
        AND current_setting('scheduled.purpose', true) = 'manual_write');
GRANT SELECT, INSERT, DELETE ON scheduled_tenants.note_key TO scheduled_application;

COMMIT;
