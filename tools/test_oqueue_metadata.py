#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0

"""Tests for the OQueue metadata collector."""

import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

from oqueue_metadata import collect, yaml_lines


class CollectorTests(unittest.TestCase):
    def setUp(self):
        self.directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.directory.cleanup)
        self.root = Path(self.directory.name)
        self.records = self.root / "records"
        self.records.mkdir()

    def record(self, crate, kind, name, data, source="src/message.rs", number=0):
        directory = self.records / crate
        directory.mkdir(exist_ok=True)
        manifest = self.root / crate
        source_path = manifest / source
        source_path.parent.mkdir(parents=True, exist_ok=True)
        source_path.touch()
        record = {
            "version": 1,
            "crate": crate,
            "manifest_dir": str(manifest),
            "source_abs": str(source_path),
            "kind": kind,
            "name": name,
            "data": data,
        }
        (directory / f"{number}.oqueue.json").write_text(json.dumps(record))

    def test_combines_types_and_crates(self):
        self.record(
            "ostd",
            "type",
            "Message",
            {
                "docs": "A message",
                "fields": {"address": {"type": "Vaddr"}},
            },
        )
        self.record(
            "ostd",
            "type",
            "Message",
            {
                "default_projection": "MessageDefaultProjection",
                "shape": {"fields": {"address": {"type": "Vaddr"}}},
            },
            number=1,
        )
        self.record(
            "aster_core",
            "oqueue",
            "mm.fault",
            {
                "type": "Message",
                "docs": "Faults",
                "visibility": "public",
            },
        )
        other = self.root / "other-build"
        other.mkdir()
        (self.records / "aster_core").rename(other / "aster_core")
        combined, crates = collect([self.records, other], ["ostd", "aster_core"])
        self.assertEqual(
            combined["types"]["ostd::message::Message"]["fields"]["address"]["type"],
            "Vaddr",
        )
        self.assertEqual(combined["oqueues"]["mm.fault"]["docs"], "Faults")
        self.assertEqual(set(crates), {"ostd", "aster_core"})

    def test_preserves_rust_syntax(self):
        rust_type = '[u8; "left  ::  right".len()]'
        alias = 'Tagged<{\n    "left  ::  right".len()\n}>'
        self.record(
            "ostd",
            "type",
            "Message",
            {"alias": alias, "fields": {"payload": {"type": rust_type}}},
        )
        self.record("ostd", "oqueue", "mm.fault", {"type": rust_type}, number=1)
        self.record(
            "ostd",
            "method_oqueue",
            "vm.fault.call",
            {"type": "events :: FaultCall"},
            number=2,
        )
        combined, _ = collect([self.records], [])
        message = combined["types"]["ostd::message::Message"]
        self.assertEqual(message["fields"]["payload"]["type"], rust_type)
        self.assertEqual(combined["oqueues"]["mm.fault"]["type"], rust_type)
        self.assertEqual(
            combined["oqueues"]["ostd.message.vm.fault.call"]["type"],
            "ostd::message::events::FaultCall",
        )
        self.assertEqual(
            list(yaml_lines({"alias": alias})), ['"alias": ' + json.dumps(alias)]
        )

    def test_missing_directory_and_crate(self):
        with self.assertRaisesRegex(ValueError, "directory is missing"):
            collect([self.root / "absent"], [])
        with self.assertRaisesRegex(ValueError, "no OQueue records"):
            collect([self.records], [])
        self.record("ostd", "type", "Message", {})
        with self.assertRaisesRegex(
            ValueError, "missing OQueue metadata for crate aster_core"
        ):
            collect([self.records], ["aster_core"])

    def test_invalid_crate_name_leaves_outputs_untouched(self):
        self.record("ostd", "type", "Message", {})
        path = self.records / "ostd" / "0.oqueue.json"
        record = json.loads(path.read_text())
        record["crate"] = "../outside"
        path.write_text(json.dumps(record))
        combined = self.root / "combined.yaml"
        per_crate = self.root / "crates"
        result = subprocess.run(
            [
                sys.executable, str(Path(__file__).with_name("oqueue_metadata.py")),
                str(self.records), "--output", str(combined),
                "--per-crate-dir", str(per_crate),
            ],
            capture_output=True, text=True,
        )
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("invalid crate name", result.stderr)
        self.assertFalse(combined.exists())
        self.assertFalse(per_crate.exists())
        self.assertFalse((self.root / "outside.yaml").exists())

    def test_combined_records_do_not_modify_per_crate_records(self):
        self.record("ostd", "oqueue", "mm.fault", {"details": {"first": 1}})
        self.record("aster_core", "oqueue", "mm.fault", {"details": {"second": 2}})
        combined, crates = collect([self.records], [])
        self.assertEqual(
            combined["oqueues"]["mm.fault"]["details"], {"first": 1, "second": 2}
        )
        self.assertEqual(
            crates["ostd"]["oqueues"]["mm.fault"]["details"], {"first": 1}
        )
        self.assertEqual(
            crates["aster_core"]["oqueues"]["mm.fault"]["details"], {"second": 2}
        )

    def test_conflicting_queue_names_across_crates_fail(self):
        self.record("ostd", "oqueue", "mm.fault", {"type": "First"})
        self.record("aster_core", "oqueue", "mm.fault", {"type": "Second"})
        with self.assertRaisesRegex(ValueError, "conflicting metadata"):
            collect([self.records], [])

    def test_conflicting_records_fail(self):
        self.record("ostd", "type", "Message", {"docs": "First"})
        self.record("ostd", "type", "Message", {"docs": "Second"}, number=1)
        with self.assertRaisesRegex(ValueError, "conflicting metadata"):
            collect([self.records], [])


if __name__ == "__main__":
    unittest.main()
