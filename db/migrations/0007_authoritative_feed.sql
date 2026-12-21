BEGIN;
SET LOCAL ROLE scheduled_schema_owner;

ALTER TABLE scheduled_tenants.personal_record DROP CONSTRAINT personal_record_title_check;
ALTER TABLE scheduled_tenants.personal_record ADD CHECK (char_length(body) BETWEEN 1 AND 4096);
ALTER TABLE scheduled_tenants.personal_record ADD COLUMN subject_note uuid, ADD COLUMN subject_version bigint;
ALTER TABLE scheduled_tenants.personal_record ADD CHECK (
    (subject_note IS NULL AND subject_version IS NULL) OR (subject_note IS NOT NULL AND subject_version IS NOT NULL AND subject_version > 0)
);
ALTER TABLE scheduled_tenants.personal_record ADD FOREIGN KEY (installation_id, workspace_id, principal_id, subject_note)
    REFERENCES scheduled_tenants.personal_record (installation_id, workspace_id, principal_id, id);

CREATE TABLE scheduled_tenants.viewer_stream (
    installation_id uuid NOT NULL, workspace_id uuid NOT NULL, principal_id uuid NOT NULL,
    sequence bigint NOT NULL CHECK (sequence BETWEEN 1 AND 9007199254740991),
    PRIMARY KEY (installation_id, workspace_id, principal_id),
    FOREIGN KEY (installation_id, workspace_id, principal_id)
        REFERENCES scheduled_tenants.membership (installation_id, workspace_id, principal_id)
);

CREATE TABLE scheduled_tenants.feed_event (
    installation_id uuid NOT NULL, workspace_id uuid NOT NULL, principal_id uuid NOT NULL,
    sequence bigint NOT NULL CHECK (sequence > 0), id uuid NOT NULL, resource uuid NOT NULL,
    version bigint NOT NULL CHECK (version > 0), kind text NOT NULL CHECK (kind = 'note.changed.v1'),
    PRIMARY KEY (installation_id, workspace_id, principal_id, sequence),
    UNIQUE (installation_id, workspace_id, principal_id, id),
    FOREIGN KEY (installation_id, workspace_id, principal_id)
        REFERENCES scheduled_tenants.viewer_stream (installation_id, workspace_id, principal_id)
);

CREATE TABLE scheduled_tenants.feed_cursor (
    installation_id uuid NOT NULL, workspace_id uuid NOT NULL, principal_id uuid NOT NULL,
    device_id uuid NOT NULL, token uuid NOT NULL, sequence bigint NOT NULL CHECK (sequence >= 0),
    membership_epoch bigint NOT NULL CHECK (membership_epoch > 0), device_epoch bigint NOT NULL CHECK (device_epoch > 0),
    expires_at timestamptz NOT NULL,
    PRIMARY KEY (installation_id, workspace_id, principal_id, device_id, token),
    FOREIGN KEY (installation_id, workspace_id, principal_id)
        REFERENCES scheduled_tenants.membership (installation_id, workspace_id, principal_id)
);

CREATE TABLE scheduled_tenants.note_command (
    installation_id uuid NOT NULL, workspace_id uuid NOT NULL, principal_id uuid NOT NULL,
    device_id uuid NOT NULL, key text NOT NULL CHECK (char_length(key) BETWEEN 1 AND 256),
    request_digest bytea NOT NULL CHECK (octet_length(request_digest) = 32),
    operation uuid NOT NULL, resource uuid NOT NULL, version bigint NOT NULL CHECK (version > 0),
    cursor uuid NOT NULL,
    PRIMARY KEY (installation_id, workspace_id, principal_id, device_id, key),
    FOREIGN KEY (installation_id, workspace_id, principal_id, operation)
        REFERENCES scheduled_tenants.feed_event (installation_id, workspace_id, principal_id, id)
);

CREATE TABLE scheduled_tenants.domain_outbox (
    installation_id uuid NOT NULL, workspace_id uuid NOT NULL, principal_id uuid NOT NULL,
    event_id uuid NOT NULL, recorded_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (installation_id, workspace_id, principal_id, event_id),
    FOREIGN KEY (installation_id, workspace_id, principal_id, event_id)
        REFERENCES scheduled_tenants.feed_event (installation_id, workspace_id, principal_id, id)
);

CREATE TABLE scheduled_tenants.domain_audit (
    installation_id uuid NOT NULL, workspace_id uuid NOT NULL, principal_id uuid NOT NULL,
    event_id uuid NOT NULL, device_id uuid NOT NULL, membership_epoch bigint NOT NULL CHECK (membership_epoch > 0),
    recorded_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (installation_id, workspace_id, principal_id, event_id),
    FOREIGN KEY (installation_id, workspace_id, principal_id, event_id)
        REFERENCES scheduled_tenants.feed_event (installation_id, workspace_id, principal_id, id)
);

CREATE FUNCTION scheduled_tenants.viewer_scope(installation uuid, workspace uuid, principal uuid)
RETURNS boolean LANGUAGE sql STABLE STRICT SET search_path = pg_catalog AS $$
    SELECT scheduled_tenants.active_actor(installation, workspace, principal)
       AND current_setting('scheduled.role', true) <> 'guest'
$$;
REVOKE ALL ON FUNCTION scheduled_tenants.viewer_scope(uuid, uuid, uuid) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION scheduled_tenants.viewer_scope(uuid, uuid, uuid) TO scheduled_application;

DO $$
DECLARE relation text;
BEGIN
    FOREACH relation IN ARRAY ARRAY['viewer_stream', 'feed_event', 'feed_cursor', 'note_command', 'domain_outbox', 'domain_audit'] LOOP
        EXECUTE format('ALTER TABLE scheduled_tenants.%I ENABLE ROW LEVEL SECURITY', relation);
        EXECUTE format('ALTER TABLE scheduled_tenants.%I FORCE ROW LEVEL SECURITY', relation);
        EXECUTE format('CREATE POLICY scoped_read ON scheduled_tenants.%I FOR SELECT TO scheduled_application
            USING (scheduled_tenants.viewer_scope(installation_id, workspace_id, principal_id))', relation);
        EXECUTE format('CREATE POLICY scoped_append ON scheduled_tenants.%I FOR INSERT TO scheduled_application
            WITH CHECK (scheduled_tenants.viewer_scope(installation_id, workspace_id, principal_id)
                AND (current_setting(''scheduled.purpose'', true) = ''manual_write'' OR %L = ''feed_cursor''))', relation, relation);
        EXECUTE format('GRANT SELECT, INSERT ON scheduled_tenants.%I TO scheduled_application', relation);
    END LOOP;
END;
$$;
CREATE POLICY stream_increment ON scheduled_tenants.viewer_stream FOR UPDATE TO scheduled_application
    USING (scheduled_tenants.viewer_scope(installation_id, workspace_id, principal_id))
    WITH CHECK (scheduled_tenants.viewer_scope(installation_id, workspace_id, principal_id)
        AND current_setting('scheduled.purpose', true) = 'manual_write');
GRANT UPDATE (sequence) ON scheduled_tenants.viewer_stream TO scheduled_application;
CREATE POLICY cursor_device ON scheduled_tenants.feed_cursor AS RESTRICTIVE TO scheduled_application
    USING (device_id = scheduled_tenants.current_device()
       AND membership_epoch = NULLIF(current_setting('scheduled.membership_epoch', true), '')::bigint
       AND device_epoch = NULLIF(current_setting('scheduled.device_epoch', true), '')::bigint)
    WITH CHECK (device_id = scheduled_tenants.current_device()
       AND membership_epoch = NULLIF(current_setting('scheduled.membership_epoch', true), '')::bigint
       AND device_epoch = NULLIF(current_setting('scheduled.device_epoch', true), '')::bigint);
CREATE POLICY command_device ON scheduled_tenants.note_command AS RESTRICTIVE TO scheduled_application
    USING (device_id = scheduled_tenants.current_device()) WITH CHECK (device_id = scheduled_tenants.current_device());

COMMIT;
