"""Create private credentials and settings for one disposable deployment."""

import os
from pathlib import Path
import secrets
import stat
import sys


def write(path, value):
    descriptor = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW, 0o600)
    with os.fdopen(descriptor, "w") as stream:
        stream.write(value + "\n")


def main():
    profile, binaries = map(Path, sys.argv[1:])
    base = Path.home() / ".config/scheduled-dev/test"
    if not profile.is_absolute() or profile.parent != base or profile.is_symlink():
        raise SystemExit("Use a fresh directory under the Scheduled test profile")
    for directory in (base.parent, base, profile):
        info = directory.lstat()
        if not stat.S_ISDIR(info.st_mode) or info.st_uid != os.getuid() or info.st_mode & 0o077:
            raise SystemExit("Scheduled fixture profiles must be private directories")
    for value in (str(profile), str(binaries)):
        if any(character in value for character in ("\n", "\r", "\"", "$", "\\")):
            raise SystemExit("Unsupported fixture path")

    application_password = secrets.token_hex(24)
    enrollment_password = secrets.token_hex(24)
    write(profile / "database_password", secrets.token_hex(24))
    write(profile / "application_password", application_password)
    write(profile / "enrollment_password", enrollment_password)
    write(profile / "note_encryption_key", secrets.token_hex(32))
    write(profile / "application_url", f"postgresql://scheduled_application:{application_password}@database/scheduled?sslmode=disable")
    write(profile / "enrollment_url", f"postgresql://scheduled_enrollment:{enrollment_password}@database/scheduled?sslmode=disable")
    settings = {
        "SCHEDULED_ENVIRONMENT": "test",
        "SCHEDULED_EXTERNAL_EGRESS_ENABLED": "false",
        "SCHEDULED_SYNC_ENABLED": "false",
        "SCHEDULED_MODEL_ENABLED": "false",
        "SCHEDULED_JEV_ENABLED": "false",
        "SCHEDULED_VOICE_ENABLED": "false",
        "SCHEDULED_TEMPORAL_ADDRESS": "temporal:7233",
        "SCHEDULED_FIXTURE_BIN_DIR": f'"{binaries}"',
        "SCHEDULED_FIXTURE_DATABASE_PASSWORD_FILE": f'"{profile / "database_password"}"',
        "SCHEDULED_FIXTURE_APPLICATION_PASSWORD_FILE": f'"{profile / "application_password"}"',
        "SCHEDULED_FIXTURE_APPLICATION_URL_FILE": f'"{profile / "application_url"}"',
        "SCHEDULED_FIXTURE_ENROLLMENT_PASSWORD_FILE": f'"{profile / "enrollment_password"}"',
        "SCHEDULED_FIXTURE_ENROLLMENT_URL_FILE": f'"{profile / "enrollment_url"}"',
        "SCHEDULED_FIXTURE_NOTE_KEY_FILE": f'"{profile / "note_encryption_key"}"',
    }
    write(profile / "env", "\n".join(f"{key}={value}" for key, value in settings.items()))


if __name__ == "__main__":
    main()
