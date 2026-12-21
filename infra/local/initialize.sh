#!/bin/sh
set -eu

SCHEDULED_INIT_APPLICATION_PASSWORD=$(cat /run/secrets/application_password)
export SCHEDULED_INIT_APPLICATION_PASSWORD
SCHEDULED_INIT_ENROLLMENT_PASSWORD=$(cat /run/secrets/enrollment_password)
export SCHEDULED_INIT_ENROLLMENT_PASSWORD
psql --username "$POSTGRES_USER" --dbname "$POSTGRES_DB" --no-psqlrc --set ON_ERROR_STOP=1 <<'SQL'
\getenv application_password SCHEDULED_INIT_APPLICATION_PASSWORD
CREATE ROLE scheduled_application LOGIN PASSWORD :'application_password'
  NOSUPERUSER NOCREATEDB NOCREATEROLE NOINHERIT NOREPLICATION NOBYPASSRLS;
\getenv enrollment_password SCHEDULED_INIT_ENROLLMENT_PASSWORD
CREATE ROLE scheduled_enrollment LOGIN PASSWORD :'enrollment_password'
  NOSUPERUSER NOCREATEDB NOCREATEROLE NOINHERIT NOREPLICATION NOBYPASSRLS;
REVOKE ALL ON SCHEMA public FROM PUBLIC;
CREATE SCHEMA scheduled_runtime;
CREATE TABLE scheduled_runtime.bootstrap (revision integer PRIMARY KEY CHECK (revision = 1));
INSERT INTO scheduled_runtime.bootstrap VALUES (1);
GRANT USAGE ON SCHEMA scheduled_runtime TO scheduled_application;
GRANT SELECT ON scheduled_runtime.bootstrap TO scheduled_application;
SQL
unset SCHEDULED_INIT_APPLICATION_PASSWORD
unset SCHEDULED_INIT_ENROLLMENT_PASSWORD
