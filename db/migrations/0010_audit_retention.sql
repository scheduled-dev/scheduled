BEGIN;
SET LOCAL ROLE scheduled_schema_owner;

CREATE INDEX domain_audit_retention ON scheduled_tenants.domain_audit (recorded_at, event_id);
CREATE POLICY domain_audit_pruner_read ON scheduled_tenants.domain_audit
    FOR SELECT TO scheduled_audit_pruner
    USING (recorded_at <= statement_timestamp() - INTERVAL '180 days');
CREATE POLICY domain_audit_pruner_delete ON scheduled_tenants.domain_audit
    FOR DELETE TO scheduled_audit_pruner
    USING (recorded_at <= statement_timestamp() - INTERVAL '180 days');
GRANT SELECT, DELETE ON scheduled_tenants.domain_audit TO scheduled_audit_pruner;

CREATE FUNCTION scheduled_tenants.expire_note_audit(max_rows integer)
RETURNS bigint LANGUAGE sql SET search_path = pg_catalog AS $$
    WITH expired AS MATERIALIZED (
        SELECT installation_id, workspace_id, principal_id, event_id
        FROM scheduled_tenants.domain_audit
        WHERE recorded_at <= statement_timestamp() - INTERVAL '180 days'
        ORDER BY recorded_at, event_id
        LIMIT least(greatest(coalesce(max_rows, 0), 0), 1000)
    ), removed AS (
        DELETE FROM scheduled_tenants.domain_audit AS audit USING expired
        WHERE (audit.installation_id, audit.workspace_id, audit.principal_id, audit.event_id)
            = (expired.installation_id, expired.workspace_id, expired.principal_id, expired.event_id)
        RETURNING 1
    )
    SELECT count(*) FROM removed
$$;
REVOKE ALL ON FUNCTION scheduled_tenants.expire_note_audit(integer) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION scheduled_tenants.expire_note_audit(integer) TO scheduled_audit_pruner;

COMMIT;
