BEGIN;
SET LOCAL ROLE scheduled_schema_owner;

CREATE TABLE scheduled_tenants.processing_obligation (
    installation_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    id uuid NOT NULL,
    principal_id uuid NOT NULL,
    device_id uuid NOT NULL,
    membership_epoch bigint NOT NULL CHECK (membership_epoch > 0),
    device_epoch bigint NOT NULL CHECK (device_epoch > 0),
    state text NOT NULL CHECK (state IN ('pending', 'accepted', 'stranded')),
    result_ref uuid,
    PRIMARY KEY (installation_id, workspace_id, id),
    FOREIGN KEY (installation_id, workspace_id, principal_id)
        REFERENCES scheduled_tenants.membership (installation_id, workspace_id, principal_id),
    FOREIGN KEY (installation_id, device_id)
        REFERENCES scheduled_tenants.device (installation_id, id),
    CHECK ((state = 'accepted') = (result_ref IS NOT NULL))
);

CREATE INDEX obligation_device_pending ON scheduled_tenants.processing_obligation (installation_id, device_id)
    WHERE state = 'pending';
CREATE INDEX obligation_member_pending ON scheduled_tenants.processing_obligation (installation_id, workspace_id, principal_id)
    WHERE state = 'pending';
ALTER TABLE scheduled_tenants.processing_obligation ENABLE ROW LEVEL SECURITY;
ALTER TABLE scheduled_tenants.processing_obligation FORCE ROW LEVEL SECURITY;

CREATE POLICY obligation_read ON scheduled_tenants.processing_obligation FOR SELECT TO scheduled_application
    USING (scheduled_tenants.active_actor(installation_id, workspace_id, principal_id)
       AND device_id = scheduled_tenants.current_device());
CREATE POLICY obligation_start ON scheduled_tenants.processing_obligation FOR INSERT TO scheduled_application
    WITH CHECK (scheduled_tenants.active_actor(installation_id, workspace_id, principal_id)
       AND device_id = scheduled_tenants.current_device()
       AND membership_epoch = NULLIF(current_setting('scheduled.membership_epoch', true), '')::bigint
       AND device_epoch = NULLIF(current_setting('scheduled.device_epoch', true), '')::bigint
       AND current_setting('scheduled.role', true) <> 'guest' AND state = 'pending');
CREATE POLICY obligation_finish ON scheduled_tenants.processing_obligation FOR UPDATE TO scheduled_application
    USING (scheduled_tenants.active_actor(installation_id, workspace_id, principal_id)
       AND device_id = scheduled_tenants.current_device()
       AND membership_epoch = NULLIF(current_setting('scheduled.membership_epoch', true), '')::bigint
       AND device_epoch = NULLIF(current_setting('scheduled.device_epoch', true), '')::bigint
       AND state = 'pending')
    WITH CHECK (scheduled_tenants.active_actor(installation_id, workspace_id, principal_id)
       AND device_id = scheduled_tenants.current_device()
       AND membership_epoch = NULLIF(current_setting('scheduled.membership_epoch', true), '')::bigint
       AND device_epoch = NULLIF(current_setting('scheduled.device_epoch', true), '')::bigint
       AND state = 'accepted');
CREATE POLICY operator_obligations ON scheduled_tenants.processing_obligation FOR SELECT TO scheduled_enrollment
    USING (installation_id = NULLIF(current_setting('scheduled.installation', true), '')::uuid);
CREATE POLICY operator_strand_obligations ON scheduled_tenants.processing_obligation FOR UPDATE TO scheduled_enrollment
    USING (installation_id = NULLIF(current_setting('scheduled.installation', true), '')::uuid AND state = 'pending')
    WITH CHECK (installation_id = NULLIF(current_setting('scheduled.installation', true), '')::uuid AND state = 'stranded');

CREATE POLICY operator_device_read ON scheduled_tenants.device FOR SELECT TO scheduled_enrollment
    USING (installation_id = NULLIF(current_setting('scheduled.installation', true), '')::uuid);
CREATE POLICY operator_device_revoke ON scheduled_tenants.device FOR UPDATE TO scheduled_enrollment
    USING (installation_id = NULLIF(current_setting('scheduled.installation', true), '')::uuid AND revoked_at IS NULL)
    WITH CHECK (installation_id = NULLIF(current_setting('scheduled.installation', true), '')::uuid AND revoked_at IS NOT NULL);
CREATE POLICY operator_membership_revoke ON scheduled_tenants.membership FOR UPDATE TO scheduled_enrollment
    USING (installation_id = NULLIF(current_setting('scheduled.installation', true), '')::uuid AND active)
    WITH CHECK (installation_id = NULLIF(current_setting('scheduled.installation', true), '')::uuid AND NOT active);

GRANT SELECT, INSERT ON scheduled_tenants.processing_obligation TO scheduled_application;
GRANT UPDATE (state, result_ref) ON scheduled_tenants.processing_obligation TO scheduled_application;
GRANT SELECT (installation_id, id, epoch, revoked_at), UPDATE (epoch, revoked_at)
    ON scheduled_tenants.device TO scheduled_enrollment;
GRANT UPDATE (epoch, active) ON scheduled_tenants.membership TO scheduled_enrollment;
GRANT SELECT (installation_id, workspace_id, principal_id, device_id, id, state), UPDATE (state)
    ON scheduled_tenants.processing_obligation TO scheduled_enrollment;

COMMIT;
