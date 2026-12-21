BEGIN;
SET LOCAL ROLE scheduled_schema_owner;

CREATE TABLE scheduled_tenants.pairing_ticket (
    installation_id uuid NOT NULL,
    digest bytea NOT NULL CHECK (octet_length(digest) = 32),
    principal_id uuid NOT NULL,
    expires_at timestamptz NOT NULL,
    PRIMARY KEY (installation_id, digest),
    FOREIGN KEY (installation_id, principal_id)
        REFERENCES scheduled_tenants.principal (installation_id, id)
);
ALTER TABLE scheduled_tenants.pairing_ticket ENABLE ROW LEVEL SECURITY;
ALTER TABLE scheduled_tenants.pairing_ticket FORCE ROW LEVEL SECURITY;

CREATE POLICY enrollment_tickets ON scheduled_tenants.pairing_ticket TO scheduled_enrollment
    USING (installation_id = NULLIF(current_setting('scheduled.installation', true), '')::uuid)
    WITH CHECK (installation_id = NULLIF(current_setting('scheduled.installation', true), '')::uuid);
CREATE POLICY enrollment_memberships ON scheduled_tenants.membership FOR SELECT TO scheduled_enrollment
    USING (installation_id = NULLIF(current_setting('scheduled.installation', true), '')::uuid);
CREATE POLICY enrollment_devices ON scheduled_tenants.device FOR INSERT TO scheduled_enrollment
    WITH CHECK (installation_id = NULLIF(current_setting('scheduled.installation', true), '')::uuid);
CREATE POLICY peer_memberships ON scheduled_tenants.membership FOR SELECT TO scheduled_identity_reader USING (true);
CREATE POLICY peer_devices ON scheduled_tenants.device FOR SELECT TO scheduled_identity_reader USING (true);

GRANT SELECT ON scheduled_tenants.membership TO scheduled_enrollment;
GRANT SELECT, INSERT, DELETE ON scheduled_tenants.pairing_ticket TO scheduled_enrollment;
GRANT INSERT ON scheduled_tenants.device TO scheduled_enrollment;
GRANT SELECT ON scheduled_tenants.membership, scheduled_tenants.device TO scheduled_identity_reader;

CREATE FUNCTION scheduled_tenants.resolve_peer(installation uuid, cert_digest bytea)
RETURNS TABLE (device_id uuid, principal_id uuid, device_epoch bigint, expires_epoch bigint,
               workspace_id uuid, membership_epoch bigint, membership_role text)
LANGUAGE sql STABLE STRICT SECURITY DEFINER
SET search_path = pg_catalog
AS $$
    SELECT device.id, device.principal_id, device.epoch,
           floor(extract(epoch FROM device.expires_at))::bigint,
           membership.workspace_id, membership.epoch, membership.role
    FROM scheduled_tenants.device AS device
    JOIN scheduled_tenants.membership AS membership
      ON membership.installation_id = device.installation_id
     AND membership.principal_id = device.principal_id
    WHERE device.installation_id = installation
      AND device.fingerprint = cert_digest
      AND device.revoked_at IS NULL
      AND device.expires_at > statement_timestamp()
      AND membership.active
    ORDER BY membership.workspace_id
    LIMIT 101
$$;
REVOKE ALL ON FUNCTION scheduled_tenants.resolve_peer(uuid, bytea) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION scheduled_tenants.resolve_peer(uuid, bytea) TO scheduled_application;
ALTER FUNCTION scheduled_tenants.resolve_peer(uuid, bytea) OWNER TO scheduled_identity_reader;
REVOKE CREATE ON SCHEMA scheduled_tenants FROM scheduled_identity_reader;

COMMIT;
