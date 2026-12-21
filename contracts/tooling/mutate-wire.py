"""Create invalid changes for the wire compatibility checks."""

import json
from pathlib import Path
import sys


def main():
    base, adverse = map(Path, sys.argv[1:])
    source = adverse / "protobuf/scheduled/v1/common.proto"
    proto = source.read_text()
    field = "  reserved 11 to 15;"
    if proto.count(field) != 1:
        raise SystemExit("Reserved-tag test anchor changed")
    source.write_text(proto.replace(field, field + "\n  string prohibited = 11;"))

    spec = json.loads((base / "openapi/v1.json").read_text())
    spec["components"]["schemas"]["PlanPatch"]["properties"]["mode"]["enum"].remove("reply")
    (adverse / "openapi.json").write_text(json.dumps(spec))


if __name__ == "__main__":
    main()
