BEGIN;

CREATE ROLE scheduled_schema_owner NOLOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE NOBYPASSRLS;
CREATE ROLE scheduled_migrator NOLOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE NOINHERIT NOBYPASSRLS;
GRANT scheduled_schema_owner TO scheduled_migrator;

CREATE SCHEMA scheduled_tenants AUTHORIZATION scheduled_schema_owner;
REVOKE ALL ON SCHEMA scheduled_tenants FROM PUBLIC;
GRANT USAGE ON SCHEMA scheduled_tenants TO scheduled_application;

COMMIT;
