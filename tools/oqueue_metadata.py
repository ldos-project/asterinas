#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0

"""Combine proc-macro OQueue records from one or more build directories."""

import argparse
import json
import re
from copy import deepcopy
from pathlib import Path


def module_name(record):
    source = record.get("source_abs")
    if not source:
        return ""
    try:
        path = Path(source).relative_to(Path(record["manifest_dir"]) / "src")
    except ValueError:
        return ""
    parts = list(path.parts)
    if parts[-1] in ("lib.rs", "main.rs", "mod.rs"):
        parts.pop()
    else:
        parts[-1] = Path(parts[-1]).stem
    return "::".join(parts)


def qualified(record, name):
    module = module_name(record)
    suffix = record["data"].get("module_suffix")
    return "::".join(filter(None, (record["crate"], module, suffix, name)))


def merge(left, right, where):
    for key, value in right.items():
        if value in (None, "", {}):
            continue
        if key not in left or left[key] in (None, "", {}):
            left[key] = deepcopy(value)
        elif isinstance(left[key], dict) and isinstance(value, dict):
            merge(left[key], value, f"{where}.{key}")
        elif left[key] != value:
            raise ValueError(
                f"conflicting metadata at {where}.{key}: {left[key]!r} versus {value!r}"
            )


def normalize_record(record):
    kind = record["kind"]
    data = record["data"]
    name = record["name"]
    if kind == "type":
        block = {
            key: value
            for key, value in data.items()
            if key not in ("shape", "module_suffix")
        }
        block.update(data.get("shape", {}))
        projection = block.get("default_projection")
        if projection and projection != "self" and not projection.startswith("::"):
            block["default_projection"] = qualified(record, projection)
        return "types", qualified(record, name), block
    if kind == "projection":
        return "types", qualified(record, name), data.get("shape", {})
    if kind == "oqueue":
        return "oqueues", name, data
    if kind == "method_oqueue":
        module = module_name(record).replace("::", ".")
        name = ".".join(filter(None, (record["crate"], module, name)))
        # Older build records contain a token-printed generated type path.
        path = re.sub(r"\s*::\s*", "::", data["type"])
        return "oqueues", name, {**data, "type": qualified(record, path)}
    raise ValueError(f"unknown OQueue record kind: {kind}")


def collect(paths, expected_crates):
    records = []
    for root in paths:
        if not root.is_dir():
            raise ValueError(f"metadata directory is missing: {root}")
        files = sorted(root.rglob("*.oqueue.json"))
        if not files:
            raise ValueError(f"metadata directory has no OQueue records: {root}")
        for path in files:
            record = json.loads(path.read_text())
            if record.get("version") != 1:
                raise ValueError(f"unsupported OQueue record in {path}")
            crate = record.get("crate")
            if (
                not isinstance(crate, str)
                or not crate
                or not all(char.isalnum() or char == "_" for char in crate)
            ):
                raise ValueError(f"invalid crate name in {path}: {crate!r}")
            records.append(record)

    present = {record["crate"] for record in records}
    for crate in expected_crates:
        if crate not in present:
            raise ValueError(f"missing OQueue metadata for crate {crate}")

    output = {"oqueues": {}, "types": {}}
    by_crate = {}
    for record in records:
        crate_output = by_crate.setdefault(
            record["crate"], {"oqueues": {}, "types": {}}
        )
        section, name, payload = normalize_record(record)
        for destination in (output, crate_output):
            merge(destination[section].setdefault(name, {}), payload, name)
    return output, by_crate


def write_json(path, value):
    path.parent.mkdir(parents=True, exist_ok=True)
    json.dump(value, path.open("w"), indent=2)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directories", nargs="+", type=Path)
    parser.add_argument("--output", required=True, type=Path)
    parser.add_argument("--per-crate-dir", required=True, type=Path)
    parser.add_argument("--expect-crate", action="append", default=[])
    args = parser.parse_args()
    try:
        combined, crates = collect(args.directories, args.expect_crate)
    except (ValueError, OSError, json.JSONDecodeError) as error:
        parser.error(str(error))
    write_json(args.output, combined)
    for crate, value in crates.items():
        write_json(args.per_crate_dir / f"{crate}.json", value)


if __name__ == "__main__":
    main()
