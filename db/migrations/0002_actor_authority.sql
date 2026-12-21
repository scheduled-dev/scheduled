BEGIN;
SET LOCAL ROLE scheduled_schema_owner;

CREATE TABLE scheduled_tenants.principal (
    installation_id uuid NOT NULL,
    id uuid NOT NULL,
    display_name text NOT NULL CHECK (char_length(display_name) BETWEEN 1 AND 200),
    PRIMARY KEY (installation_id, id)
);

CREATE TABLE scheduled_tenants.membership (
    installation_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    principal_id uuid NOT NULL,
    role text NOT NULL CHECK (role IN ('owner', 'administrator', 'member', 'guest')),
    epoch bigint NOT NULL CHECK (epoch > 0),
    active boolean NOT NULL,
    PRIMARY KEY (installation_id, workspace_id, principal_id),
    FOREIGN KEY (installation_id, workspace_id)
        REFERENCES scheduled_tenants.workspace (installation_id, id),
    FOREIGN KEY (installation_id, principal_id)
        REFERENCES scheduled_tenants.principal (installation_id, id)
);

CREATE TABLE scheduled_tenants.device (
    installation_id uuid NOT NULL,
    id uuid NOT NULL,
    principal_id uuid NOT NULL,
    epoch bigint NOT NULL CHECK (epoch > 0),
    fingerprint bytea NOT NULL CHECK (octet_length(fingerprint) = 32),
    enrolled_at timestamptz NOT NULL,
    expires_at timestamptz NOT NULL CHECK (expires_at > enrolled_at),
    revoked_at timestamptz,
    PRIMARY KEY (installation_id, id),
    UNIQUE (installation_id, fingerprint),
    FOREIGN KEY (installation_id, principal_id)
        REFERENCES scheduled_tenants.principal (installation_id, id)
);

CREATE TABLE scheduled_tenants.personal_record (
    installation_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    principal_id uuid NOT NULL,
    id uuid NOT NULL,
    title text NOT NULL CHECK (char_length(title) BETWEEN 1 AND 200),
    PRIMARY KEY (installation_id, workspace_id, principal_id, id),
    FOREIGN KEY (installation_id, workspace_id, principal_id)
        REFERENCES scheduled_tenants.membership (installation_id, workspace_id, principal_id)
);

CREATE FUNCTION scheduled_tenants.current_principal() RETURNS uuid
LANGUAGE sql STABLE PARALLEL SAFE SET search_path = pg_catalog AS $$
    SELECT NULLIF(current_setting('scheduled.principal', true), '')::uuid
$$;
CREATE FUNCTION scheduled_tenants.current_device() RETURNS uuid
LANGUAGE sql STABLE PARALLEL SAFE SET search_path = pg_catalog AS $$
    SELECT NULLIF(current_setting('scheduled.device', true), '')::uuid
$$;
REVOKE ALL ON FUNCTION scheduled_tenants.current_principal(), scheduled_tenants.current_device() FROM PUBLIC;
GRANT EXECUTE ON FUNCTION scheduled_tenants.current_principal(), scheduled_tenants.current_device() TO scheduled_application;

ALTER TABLE scheduled_tenants.principal ENABLE ROW LEVEL SECURITY;
ALTER TABLE scheduled_tenants.principal FORCE ROW LEVEL SECURITY;
ALTER TABLE scheduled_tenants.membership ENABLE ROW LEVEL SECURITY;
ALTER TABLE scheduled_tenants.membership FORCE ROW LEVEL SECURITY;
ALTER TABLE scheduled_tenants.device ENABLE ROW LEVEL SECURITY;
ALTER TABLE scheduled_tenants.device FORCE ROW LEVEL SECURITY;
ALTER TABLE scheduled_tenants.personal_record ENABLE ROW LEVEL SECURITY;
ALTER TABLE scheduled_tenants.personal_record FORCE ROW LEVEL SECURITY;

CREATE POLICY membership_read ON scheduled_tenants.membership FOR SELECT TO scheduled_application
    USING (
        scheduled_tenants.visible_workspace(installation_id, workspace_id)
        AND principal_id = scheduled_tenants.current_principal()
    );
CREATE POLICY device_read ON scheduled_tenants.device FOR SELECT TO scheduled_application
    USING (
        installation_id = NULLIF(current_setting('scheduled.installation', true), '')::uuid
        AND id = scheduled_tenants.current_device()
        AND principal_id = scheduled_tenants.current_principal()
    );

CREATE FUNCTION scheduled_tenants.active_actor(installation uuid, workspace uuid, principal uuid)
RETURNS boolean LANGUAGE sql STABLE STRICT
SET search_path = pg_catalog
AS $$
    SELECT EXISTS (
        SELECT FROM scheduled_tenants.membership AS membership
        JOIN scheduled_tenants.device AS device
          ON device.installation_id = membership.installation_id
         AND device.principal_id = membership.principal_id
        WHERE membership.installation_id = installation
          AND membership.workspace_id = workspace
          AND membership.principal_id = principal
          AND membership.active
          AND membership.epoch = NULLIF(current_setting('scheduled.membership_epoch', true), '')::bigint
          AND device.id = scheduled_tenants.current_device()
          AND device.epoch = NULLIF(current_setting('scheduled.device_epoch', true), '')::bigint
          AND device.revoked_at IS NULL
          AND device.expires_at > statement_timestamp()
    )
$$;
REVOKE ALL ON FUNCTION scheduled_tenants.active_actor(uuid, uuid, uuid) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION scheduled_tenants.active_actor(uuid, uuid, uuid) TO scheduled_application;

CREATE POLICY personal_record_read ON scheduled_tenants.personal_record FOR SELECT TO scheduled_application
    USING (scheduled_tenants.active_actor(installation_id, workspace_id, principal_id));
CREATE POLICY personal_record_insert ON scheduled_tenants.personal_record FOR INSERT TO scheduled_application
    WITH CHECK (
        scheduled_tenants.active_actor(installation_id, workspace_id, principal_id)
        AND current_setting('scheduled.purpose', true) = 'manual_write'
    );

GRANT SELECT ON scheduled_tenants.membership, scheduled_tenants.device TO scheduled_application;
GRANT SELECT, INSERT ON scheduled_tenants.personal_record TO scheduled_application;

COMMIT;
