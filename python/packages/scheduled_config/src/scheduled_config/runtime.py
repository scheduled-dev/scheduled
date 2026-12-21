"""Resolve one Scheduled process configuration without logging values."""

from collections.abc import Callable, Mapping
import json
import os
from pathlib import Path
import re
import stat
from types import MappingProxyType
from urllib.parse import urlsplit


ENVIRONMENTS = ("development", "test", "staging", "production")
SERVICES = ("api", "connectors", "workflows", "intelligence", "ops", "test")
PREFIX = "SCHEDULED_"
KEY = re.compile(r"[A-Z][A-Z0-9_]*\Z")
BOUNDS = re.compile(r"\b(\d+)\.\.(\d+)\b")
MAX_VALUE_BYTES = 1_048_576
VersionedSecret = Callable[[str], str]


class ConfigError(ValueError):
    def __init__(self, name: str, reason: str):
        super().__init__(f"{name}: {reason}")


class Configuration:
    def __init__(self, owner: str, environment: str, values: dict):
        self.owner = owner
        self.environment = environment
        self._values = MappingProxyType(values.copy())

    def __getitem__(self, name: str):
        return self._values[name]

    def __repr__(self):
        return f"Configuration(owner={self.owner!r}, environment={self.environment!r})"


def protected_file(path: str, root: Path, name: str) -> str:
    try:
        if root.is_symlink():
            raise ConfigError(name, "profile directory cannot be a symlink")
        root = root.resolve(strict=True)
        target = root / path
        parent = target.parent.resolve(strict=True)
        if not parent.is_relative_to(root):
            raise ConfigError(name, "file is outside the selected profile")
        for directory in (parent, *parent.parents):
            info = directory.stat()
            if info.st_uid != os.geteuid() or info.st_mode & 0o077:
                raise ConfigError(name, "file directory must be private")
            if directory == root:
                break
        fd = os.open(parent / target.name, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
        with os.fdopen(fd, "rb") as stream:
            info = os.fstat(stream.fileno())
            if (
                not stat.S_ISREG(info.st_mode)
                or info.st_uid != os.geteuid()
                or info.st_mode & 0o077
            ):
                raise ConfigError(name, "file must be a private regular file")
            raw = stream.read(MAX_VALUE_BYTES + 1)
        if len(raw) > MAX_VALUE_BYTES:
            raise ConfigError(name, "file is too large")
        return raw.decode("utf-8").removesuffix("\n")
    except (OSError, UnicodeError, RuntimeError):
        raise ConfigError(name, "protected file is unreadable") from None


def dotenv(file: Path) -> dict[str, str]:
    data = protected_file(file.name, file.parent, "profile")
    values = {}
    for number, line in enumerate(data.splitlines(), 1):
        if not line.strip() or line.lstrip().startswith("#"):
            continue
        name, separator, value = line.partition("=")
        if not separator or not KEY.fullmatch(name) or name in values:
            raise ConfigError(
                "profile", f"invalid or duplicate setting at line {number}"
            )
        if value.startswith('"'):
            try:
                value = json.loads(value)
            except json.JSONDecodeError:
                raise ConfigError(name, "invalid quoted value") from None
        elif value.startswith("'"):
            if not value.endswith("'") or len(value) < 2:
                raise ConfigError(name, "invalid quoted value")
            value = value[1:-1]
        if not isinstance(value, str):
            raise ConfigError(name, "invalid setting")
        values[name] = value
    return values


def typed(row: dict, raw: str | None):
    name, kind = row["name"], row["type"]
    if raw is None:
        default = row["default"]
        return tuple(default) if kind == "array" and default is not None else default
    if not raw or "\0" in raw or len(raw) > MAX_VALUE_BYTES:
        raise ConfigError(name, "empty or invalid value")
    if kind == "boolean":
        if raw not in ("true", "false"):
            raise ConfigError(name, "expected true or false")
        return raw == "true"
    if kind == "integer":
        if not re.fullmatch(r"(?:0|[1-9][0-9]{0,18})", raw):
            raise ConfigError(name, "expected a nonnegative decimal integer")
        value = int(raw)
        limits = BOUNDS.search(row["description"])
        positive = name in (
            "SCHEDULED_TRUST_EPOCH",
            "SCHEDULED_GRPC_DEADLINE_MS",
            "SCHEDULED_OLLAMA_CONCURRENCY",
            "SCHEDULED_MAX_LIVE_JOBS",
        ) or bool(re.search(r"\bpositive\b", row["description"]))
        lower, upper = (
            map(int, limits.groups()) if limits else (int(positive), 2**63 - 1)
        )
        if not lower <= value <= upper:
            raise ConfigError(name, f"expected {lower} through {upper}")
        return value
    if kind == "array":
        try:
            value = json.loads(raw)
        except (ValueError, RecursionError):
            raise ConfigError(name, "expected a JSON array") from None
        if not isinstance(value, list) or not all(
            isinstance(item, str) and item for item in value
        ):
            raise ConfigError(name, "expected an array of nonempty strings")
        return tuple(value)
    return raw


def selected(
    row: dict,
    env: Mapping[str, str],
    root: Path,
    local: bool,
    reference: str | None,
    manager: VersionedSecret | None,
):
    name = row["name"]
    file_key = row["file_key"] or f"{name}_FILE"
    keys = [key for key in (name, file_key, reference) if key and key in env]
    if len(keys) > 1:
        raise ConfigError(name, "multiple sources")
    if not keys:
        return typed(row, None)
    key = keys[0]
    if key == reference:
        if manager is None or not env[key]:
            raise ConfigError(name, "versioned secret resolver unavailable")
        try:
            return typed(row, manager(env[key]))
        except Exception:
            raise ConfigError(name, "managed secret resolution failed") from None
    if key == file_key:
        return typed(row, protected_file(env[key], root, name))
    if row["type"] == "secret" and not local:
        raise ConfigError(
            name, "secret requires a protected file or versioned reference"
        )
    return typed(row, env[key])


def should_require(row: dict, owner: str, values: dict) -> bool:
    needs = row["required_when"]
    if needs.isupper():
        return values.get(PREFIX + needs, False)
    return {
        "all servers": owner not in ("ops", "test"),
        "trusted control plane": owner == "api",
        "authorized Stalwart sync": values.get("SCHEDULED_SYNC_ENABLED", False),
        "Temporal processing": owner == "workflows",
        "persistent private objects": values.get("SCHEDULED_DRAFTS_ENABLED", False),
        "each enabled processor": any(
            values.get(PREFIX + feature, False)
            for feature in ("MODEL_ENABLED", "JEV_ENABLED", "VOICE_ENABLED")
        ),
        "registered OAuth where required": False,
        "store provisioning": False,
        "local enrollment": False,
        "synthetic topology": False,
        "isolated test profile": owner == "test",
    }[needs]


def exact_https(name: str, raw: str):
    try:
        url = urlsplit(raw)
        valid = (
            url.scheme == "https"
            and url.hostname
            and not url.username
            and not url.password
            and not url.query
            and not url.fragment
            and url.path in ("", "/")
            and "*" not in raw
        )
        if url.port is not None and not 1 <= url.port <= 65535:
            valid = False
    except ValueError:
        valid = False
    if not valid:
        raise ConfigError(name, "expected an exact HTTPS origin")


def resolve(
    owner: str,
    env: Mapping[str, str],
    root: Path,
    registry: dict,
    manager: VersionedSecret | None = None,
) -> Configuration:
    if owner not in SERVICES:
        raise ConfigError("owner", "unknown runtime")
    rows = registry["settings"]
    references = registry["managed_keys"]
    known = {
        key
        for row in rows
        for key in (row["name"], row["file_key"] or row["name"] + "_FILE")
    }
    known.update(references.values())
    if any(
        (key.startswith(PREFIX) and key not in known)
        or any(
            key.startswith(old[:-1]) if old.endswith("*") else key == old
            for old in registry["obsolete"]
        )
        for key in env
    ):
        raise ConfigError("environment", "unknown or obsolete setting")
    environment_row = next(
        row for row in rows if row["name"] == "SCHEDULED_ENVIRONMENT"
    )
    environment = selected(environment_row, env, root, False, None, None)
    if environment not in ENVIRONMENTS:
        raise ConfigError("SCHEDULED_ENVIRONMENT", "select an environment explicitly")
    local = environment in ("development", "test")
    egress_row = next(
        row for row in rows if row["name"] == "SCHEDULED_EXTERNAL_EGRESS_ENABLED"
    )
    egress = selected(egress_row, env, root, local, None, None)
    scoped = [
        row for row in rows if owner in row["owners"] or "platform" in row["owners"]
    ]
    values = {}
    for row in scoped:
        name = row["name"]
        if environment not in row["environments"]:
            if any(
                key in env
                for key in (name, name + "_FILE", row["file_key"], references.get(name))
            ):
                raise ConfigError(name, "setting is unavailable in this environment")
            continue
        values[name] = selected(
            row, env, root, local and not egress, references.get(name), manager
        )
    for row in scoped:
        name = row["name"]
        if (
            name in values
            and should_require(row, owner, values)
            and values[name] is None
        ):
            raise ConfigError(name, "required setting is missing")
    for flag in ("SYNC", "WRITES", "MODEL", "JEV", "STT", "OTEL"):
        if not egress and values.get(f"SCHEDULED_{flag}_ENABLED"):
            raise ConfigError(
                f"SCHEDULED_{flag}_ENABLED", "external egress is disabled"
            )
    level = values["SCHEDULED_LOG_LEVEL"]
    if level not in ("info", "warn", "error") and not (
        local and not egress and level == "debug"
    ):
        raise ConfigError(
            "SCHEDULED_LOG_LEVEL", "invalid log level for this environment"
        )
    if (
        values.get("SCHEDULED_OLLAMA_MODEL", "deepseek-v4.1-flash:1214")
        != "deepseek-v4.1-flash:1214"
    ):
        raise ConfigError(
            "SCHEDULED_OLLAMA_MODEL", "model is outside the approved catalog"
        )
    if (
        values.get("SCHEDULED_OLLAMA_CHAT_URL", "https://ollama.com/api/chat")
        != "https://ollama.com/api/chat"
    ):
        raise ConfigError(
            "SCHEDULED_OLLAMA_CHAT_URL", "endpoint is outside the approved catalog"
        )
    if values.get("SCHEDULED_MAX_LIVE_JOBS", 1) > values.get(
        "SCHEDULED_OLLAMA_CONCURRENCY", 3
    ):
        raise ConfigError(
            "SCHEDULED_MAX_LIVE_JOBS",
            "live capacity exceeds the configured concurrency",
        )
    for name in ("SCHEDULED_PUBLIC_ORIGIN", "SCHEDULED_OBJECT_ENDPOINT"):
        if values.get(name):
            exact_https(name, values[name])
    origins = values.get("SCHEDULED_STALWART_ORIGINS", ())
    if not origins and owner == "connectors" and values["SCHEDULED_SYNC_ENABLED"]:
        raise ConfigError(
            "SCHEDULED_STALWART_ORIGINS",
            "approved origins are required for synchronization",
        )
    for origin in origins:
        exact_https("SCHEDULED_STALWART_ORIGINS", origin)
    for name, exact in {
        "SCHEDULED_AUDIO_FRAME_MS": 20,
        "SCHEDULED_VOICE_SAMPLE_HZ": 16000,
        "SCHEDULED_VOICE_LEASE_S": 10,
        "SCHEDULED_VOICE_HEARTBEAT_S": 3,
        "SCHEDULED_UPLOAD_PART_BYTES": 8388608,
        "SCHEDULED_STT_KEEPALIVE_S": 3,
    }.items():
        if values.get(name, exact) != exact:
            raise ConfigError(name, "value changes a fixed protocol limit")
    return Configuration(owner, environment, values)
