BEGIN;
SET LOCAL ROLE scheduled_schema_owner;

ALTER TABLE scheduled_tenants.personal_record RENAME COLUMN title TO body;
ALTER TABLE scheduled_tenants.personal_record ADD COLUMN version bigint NOT NULL
    DEFAULT 1 CHECK (version BETWEEN 1 AND 9007199254740991);

CREATE TABLE scheduled_tenants.note_share (
    installation_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    id uuid NOT NULL,
    source_owner uuid NOT NULL,
    source_note uuid NOT NULL,
    source_version bigint NOT NULL CHECK (source_version > 0),
    source_epoch bigint NOT NULL CHECK (source_epoch > 0),
    grantee uuid NOT NULL,
    grantee_epoch bigint NOT NULL CHECK (grantee_epoch > 0),
    purpose text NOT NULL CHECK (purpose = 'manual_read'),
    excerpt text NOT NULL CHECK (char_length(excerpt) BETWEEN 1 AND 4096),
    expires_at timestamptz NOT NULL,
    revoked_at timestamptz,
    PRIMARY KEY (installation_id, workspace_id, id),
    FOREIGN KEY (installation_id, workspace_id, source_owner, source_note)
        REFERENCES scheduled_tenants.personal_record (installation_id, workspace_id, principal_id, id),
    FOREIGN KEY (installation_id, workspace_id, grantee)
        REFERENCES scheduled_tenants.membership (installation_id, workspace_id, principal_id)
);
CREATE INDEX note_share_by_grantee
    ON scheduled_tenants.note_share (installation_id, workspace_id, grantee);

ALTER TABLE scheduled_tenants.note_share ENABLE ROW LEVEL SECURITY;
ALTER TABLE scheduled_tenants.note_share FORCE ROW LEVEL SECURITY;

CREATE POLICY share_metadata_reader ON scheduled_tenants.note_share FOR SELECT TO scheduled_identity_reader USING (true);
CREATE POLICY share_source_reader ON scheduled_tenants.personal_record FOR SELECT TO scheduled_identity_reader USING (true);
GRANT SELECT (installation_id, workspace_id, id, principal_id, version)
    ON scheduled_tenants.personal_record TO scheduled_identity_reader;
GRANT SELECT (installation_id, workspace_id, id, source_owner, source_note, source_version, source_epoch,
              grantee, grantee_epoch, purpose, expires_at, revoked_at)
    ON scheduled_tenants.note_share TO scheduled_identity_reader;

GRANT CREATE ON SCHEMA scheduled_tenants TO scheduled_identity_reader;
CREATE FUNCTION scheduled_tenants.note_share_current(installation uuid, workspace uuid, share_id uuid)
RETURNS boolean LANGUAGE sql STABLE STRICT SECURITY DEFINER
SET search_path = pg_catalog
AS $$
    SELECT EXISTS (
        SELECT FROM scheduled_tenants.note_share AS share
        JOIN scheduled_tenants.personal_record AS source
          ON (source.installation_id, source.workspace_id, source.principal_id, source.id, source.version)
           = (share.installation_id, share.workspace_id, share.source_owner, share.source_note, share.source_version)
        JOIN scheduled_tenants.membership AS sender
          ON (sender.installation_id, sender.workspace_id, sender.principal_id, sender.epoch)
           = (share.installation_id, share.workspace_id, share.source_owner, share.source_epoch)
        WHERE share.installation_id = installation
          AND share.workspace_id = workspace
          AND share.id = share_id
          AND installation = NULLIF(current_setting('scheduled.installation', true), '')::uuid
          AND workspace = NULLIF(current_setting('scheduled.workspace', true), '')::uuid
          AND share.grantee = NULLIF(current_setting('scheduled.principal', true), '')::uuid
          AND share.grantee_epoch = NULLIF(current_setting('scheduled.membership_epoch', true), '')::bigint
          AND share.purpose = current_setting('scheduled.purpose', true)
          AND share.revoked_at IS NULL
          AND share.expires_at > statement_timestamp()
          AND sender.active
    )
$$;
REVOKE ALL ON FUNCTION scheduled_tenants.note_share_current(uuid, uuid, uuid) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION scheduled_tenants.note_share_current(uuid, uuid, uuid) TO scheduled_application;
ALTER FUNCTION scheduled_tenants.note_share_current(uuid, uuid, uuid) OWNER TO scheduled_identity_reader;
REVOKE CREATE ON SCHEMA scheduled_tenants FROM scheduled_identity_reader;

ALTER POLICY personal_record_read ON scheduled_tenants.personal_record
    USING (
        scheduled_tenants.active_actor(installation_id, workspace_id, principal_id)
        AND EXISTS (SELECT FROM scheduled_tenants.membership
                    WHERE (installation_id, workspace_id, principal_id)
                        = (personal_record.installation_id, personal_record.workspace_id, personal_record.principal_id)
                      AND role <> 'guest')
    );
ALTER POLICY personal_record_insert ON scheduled_tenants.personal_record
    WITH CHECK (
        scheduled_tenants.active_actor(installation_id, workspace_id, principal_id)
        AND current_setting('scheduled.purpose', true) = 'manual_write'
        AND EXISTS (SELECT FROM scheduled_tenants.membership
                    WHERE (installation_id, workspace_id, principal_id)
                        = (personal_record.installation_id, personal_record.workspace_id, personal_record.principal_id)
                      AND role <> 'guest')
    );

CREATE POLICY note_share_visible ON scheduled_tenants.note_share FOR SELECT TO scheduled_application
    USING (scheduled_tenants.active_actor(installation_id, workspace_id, grantee)
       AND scheduled_tenants.note_share_current(installation_id, workspace_id, id));
GRANT SELECT (installation_id, workspace_id, id, source_owner, source_version, excerpt)
    ON scheduled_tenants.note_share TO scheduled_application;

COMMIT;
