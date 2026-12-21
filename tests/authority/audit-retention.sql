BEGIN;

INSERT INTO scheduled_tenants.viewer_stream VALUES
 ('00000000-0000-0000-0000-000000000001', '00000000-0000-0000-0000-000000000001', '00000000-0000-0000-0000-000000000022', 2);
INSERT INTO scheduled_tenants.feed_event VALUES
 ('00000000-0000-0000-0000-000000000001', '00000000-0000-0000-0000-000000000001', '00000000-0000-0000-0000-000000000022', 1, '00000000-0000-0000-0000-000000000095', '00000000-0000-0000-0000-000000000001', 1, 'note.changed.v1'),
 ('00000000-0000-0000-0000-000000000001', '00000000-0000-0000-0000-000000000001', '00000000-0000-0000-0000-000000000022', 2, '00000000-0000-0000-0000-000000000096', '00000000-0000-0000-0000-000000000001', 1, 'note.changed.v1');
INSERT INTO scheduled_tenants.domain_audit
SELECT installation_id, workspace_id, principal_id, id, principal_id, 3,
       statement_timestamp() - CASE sequence WHEN 1 THEN INTERVAL '181 days' ELSE INTERVAL '179 days' END
FROM scheduled_tenants.feed_event;

SET LOCAL ROLE scheduled_audit_pruner;
DO $$
BEGIN
    IF (SELECT count(*) FROM scheduled_tenants.domain_audit) <> 1
       OR scheduled_tenants.expire_note_audit(0) <> 0
       OR scheduled_tenants.expire_note_audit(1) <> 1
       OR scheduled_tenants.expire_note_audit(1) <> 0 THEN
        RAISE EXCEPTION 'Audit retention boundary or retry failed';
    END IF;
END
$$;
RESET ROLE;
DO $$
BEGIN
    IF NOT EXISTS (SELECT FROM scheduled_tenants.domain_audit
                   WHERE event_id='00000000-0000-0000-0000-000000000096')
       OR (SELECT count(*) FROM scheduled_tenants.feed_event) <> 2 THEN
        RAISE EXCEPTION 'Audit trimming removed current metadata or feed history';
    END IF;
END
$$;

ROLLBACK;
