"""Receipt comparison tests with deliberately fabricated test-only records."""

import importlib.util
import json
from pathlib import Path
import tempfile
import unittest


SPEC = importlib.util.spec_from_file_location(
    "verify", Path(__file__).resolve().parents[2] / "tools/verify.py"
)
verify = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(verify)


class ReceiptTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.files = []
        for lane, stages in verify.LANES.items():
            root = Path(self.temp.name) / lane
            results = {}
            for stage, invocation in stages.items():
                relative = f"{stage}/output.log"
                log = root / relative
                log.parent.mkdir(parents=True)
                log.write_text("Test-only receipt fixture.\n")
                artifacts = {relative: verify.digest(log)}
                if stage in {"coverage", "linux-authority-coverage"}:
                    coverage = log.with_name("coverage.json")
                    coverage.write_text("{}\n")
                    artifacts[f"{stage}/coverage.json"] = verify.digest(coverage)
                if stage == "inventory":
                    boms = {}
                    for name in ("python.cdx.json", "scheduled-api.cdx.json"):
                        bom = log.with_name(name)
                        bom.write_text("{}\n")
                        boms[name] = verify.digest(bom)
                        artifacts[f"inventory/{name}"] = boms[name]
                    inventory = log.with_name("inventory.json")
                    inventory.write_text(json.dumps({"sboms": boms}))
                    artifacts["inventory/inventory.json"] = verify.digest(inventory)
                results[stage] = {
                    "command": invocation,
                    "exit": 0,
                    "artifacts": artifacts,
                }
            file = root / "receipt.json"
            file.write_text(
                json.dumps(
                    {
                        "lane": lane,
                        "version": 1,
                        "revision": "candidate",
                        "tree": "tree",
                        "dirty": False,
                        "host": "Darwin",
                        "results": results,
                    }
                )
            )
            self.files.append(file)

    def test_complete_candidate_matches(self):
        verify.compare(self.files, "candidate", "tree")

    def test_skipped_native_stage_blocks(self):
        receipt = self.files[1]
        data = json.loads(receipt.read_text())
        del data["results"]["swift-bindings"]
        receipt.write_text(json.dumps(data))
        with self.assertRaisesRegex(
            verify.Blocked, "native: missing or unexpected stage"
        ):
            verify.compare(self.files, "candidate", "tree")

    def test_mutated_artifact_blocks(self):
        file = self.files[0].parent / "coverage/coverage.json"
        file.write_text("changed\n")
        with self.assertRaisesRegex(
            verify.Blocked, "core/coverage: evidence artifact changed"
        ):
            verify.compare(self.files, "candidate", "tree")

    def test_stale_revision_blocks(self):
        with self.assertRaisesRegex(
            verify.Blocked, "receipt does not match the clean candidate"
        ):
            verify.compare(self.files, "different", "tree")
