"""Generate the initial command-result and problem types from OpenAPI."""

import argparse
import json
from pathlib import Path
import re


ROOT = Path(__file__).resolve().parents[2]
NAMES = ("CommandResult", "Problem")
TYPES = {
    "string": ("String", "str", "String"),
    "integer": ("i64", "int", "Int64"),
    "boolean": ("bool", "bool", "Bool"),
}
OUTPUTS = (
    "crates/support/scheduled-contracts/src/gateway.rs",
    "python/packages/scheduled_contracts/gateway.py",
    "apps/macos/Packages/ScheduledCoreBindings/Sources/ScheduledCoreBindings/Gateway.swift",
)


def snake(name):
    return re.sub(r"(?<!^)(?=[A-Z])", "_", name).lower()


def upper(name):
    return "".join(word.capitalize() for word in name.split("_"))


def generate(schemas):
    rust = ["// Generated from contracts/openapi/v1.json.", "use serde::{Deserialize, Serialize};"]
    python = ["# Generated from contracts/openapi/v1.json.", "from typing import Literal, NotRequired, TypedDict"]
    swift = ["// Generated from contracts/openapi/v1.json.", "import Foundation"]
    for name in NAMES:
        schema = schemas[name]
        if schema["additionalProperties"] is not False:
            raise ValueError(f"{name} must be a closed object")
        rust_fields, python_fields, swift_fields = [], [], []
        for field, spec in schema["properties"].items():
            rust_name = "r#type" if field == "type" else snake(field)
            swift_name = "`type`" if field == "type" else field
            if "enum" in spec:
                variant = name + upper(field)
                rust_type, python_type, swift_type = variant, f"Literal[{', '.join(map(repr, spec['enum']))}]", variant
                rust += ["", "#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]",
                         '#[serde(rename_all = "snake_case")]', f"pub enum {variant} {{"]
                rust += [f"    {upper(value)}," for value in spec["enum"]] + ["}"]
                swift += ["", f"public enum {variant}: String, Codable, Sendable {{"]
                swift += [f'    case {value} = "{value}"' for value in spec["enum"]] + ["}"]
            else:
                rust_type, python_type, swift_type = TYPES[spec["type"]]
            if field not in schema["required"]:
                rust_fields.append('    #[serde(skip_serializing_if = "Option::is_none")]')
                rust_type, python_type, swift_type = f"Option<{rust_type}>", f"NotRequired[{python_type}]", f"{swift_type}?"
            rust_fields.append(f"    pub {rust_name}: {rust_type},")
            python_fields.append(f"    {field}: {python_type}")
            swift_fields.append(f"    public let {swift_name}: {swift_type}")
        rust += ["", "#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]",
                 '#[serde(rename_all = "camelCase", deny_unknown_fields)]', f"pub struct {name} {{", *rust_fields, "}"]
        python += ["", "", f"class {name}(TypedDict):", *python_fields]
        swift += ["", f"public struct {name}: Codable, Equatable, Sendable {{", *swift_fields, "}"]
    return ("\n".join(lines) + "\n" for lines in (rust, python, swift))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, default=ROOT)
    args = parser.parse_args()
    spec = json.loads((ROOT / "contracts/openapi/v1.json").read_text())
    for path, content in zip(OUTPUTS, generate(spec["components"]["schemas"]), strict=True):
        destination = args.output / path
        destination.parent.mkdir(parents=True, exist_ok=True)
        destination.write_text(content)


if __name__ == "__main__":
    main()
