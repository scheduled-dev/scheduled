BEGIN;

CREATE ROLE scheduled_schema_owner NOLOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE NOBYPASSRLS;
CREATE ROLE scheduled_migrator NOLOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE NOINHERIT NOBYPASSRLS;
CREATE ROLE scheduled_identity_reader NOLOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE NOBYPASSRLS;
CREATE ROLE scheduled_audit_pruner NOLOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE NOBYPASSRLS;
GRANT scheduled_schema_owner TO scheduled_migrator;
GRANT scheduled_identity_reader TO scheduled_schema_owner WITH INHERIT FALSE;

CREATE SCHEMA scheduled_tenants AUTHORIZATION scheduled_schema_owner;
REVOKE ALL ON SCHEMA scheduled_tenants FROM PUBLIC;
GRANT USAGE ON SCHEMA scheduled_tenants TO scheduled_application;
GRANT USAGE, CREATE ON SCHEMA scheduled_tenants TO scheduled_identity_reader;
GRANT USAGE ON SCHEMA scheduled_tenants TO scheduled_enrollment;
GRANT USAGE ON SCHEMA scheduled_tenants TO scheduled_audit_pruner;

COMMIT;
