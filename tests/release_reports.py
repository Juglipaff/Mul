"""Exercise release report acceptance through the benchmark step in CI."""

import copy
import json
import os
from pathlib import Path
import random
import subprocess
import sys
import tempfile
import unittest

from fuzz_campaigns import PROJECT, load_workflow


SECTIONS = ("cases", "comparisons")
COUNTS = ("count", "comparison_count")
ROLES = (("mul", "hand", "solidity"), ("candidate", "control", "hand", "solidity"))
METRICS = ("tx_gas", "execution_gas", "calldata_bytes", "calldata_gas", "steps",
           "peak_frame_bytes", "refund", "direct_calls", "zero_bytes", "all_calls")
MISSING = object()
INVALID = (MISSING, None, False, -1, 0.5, "123", [])
STUB = """
cargo() {
    printf '%s\\n' "$*" >> "$RUNNER_TEMP/invocations"
    cat "$RUNNER_TEMP/input"
    return "$BENCH_STATUS"
}
"""


def inventory(filename):
    lines = (PROJECT / "tests/fixtures" / filename).read_text().splitlines()
    return [line.split()[0] for line in lines[1:]]


class ReleaseReport(unittest.TestCase):
    def setUp(self):
        workflow = load_workflow(PROJECT / ".github/workflows/ci.yml")
        step, = [s for job in workflow["jobs"].values() for s in job.get("steps", [])
                 if "cargo bench" in s.get("run", "")]
        self.assertEqual(step["if"], "inputs.release_tag != ''")
        self.assertFalse(step.get("continue-on-error", False))
        self.script = STUB + step["run"]
        data = json.load(sys.stdin)
        self.assertCountEqual(data["cases"], inventory("performance_reference.txt"))
        self.assertEqual(len(set(data["cases"])), 472)
        self.assertEqual(len(set(data["comparisons"])), 597)
        self.assertEqual(len(data["comparisons"]), 597)
        self.report = data["standard"]
        self.report["filter"] = ""
        for section, count, sample in zip(SECTIONS, COUNTS,
                                          (self.report["cases"]["affine"], data["paired"])):
            self.assertIsInstance(sample, dict)
            rows = dict.fromkeys(data[section], sample)
            for name in rows:
                if name.startswith(("growth/", "runtime_frame/", "layout/")):
                    rows[name] = dict(sample, hand_runtime=sample["hand"])
                    if section == "comparisons":
                        rows[name]["vs_hand_runtime"] = sample["vs_hand"]
            self.report[section] = rows
            self.report[count] = len(rows)

    def expect(self, report, accepted=False, status=0):
        payload = report if isinstance(report, str) else json.dumps(report, separators=(",", ":"))
        with tempfile.TemporaryDirectory(prefix="release report ") as directory:
            root = Path(directory)
            (root / "input").write_text(payload)
            result = subprocess.run(
                ["bash", "--noprofile", "--norc", "-eo", "pipefail", "-c", self.script],
                cwd=PROJECT, capture_output=True, text=True,
                env=dict(os.environ, RUNNER_TEMP=directory, BENCH_STATUS=str(status)),
            )
            self.assertEqual((root / "invocations").read_text().splitlines(),
                             ["bench --locked --bench performance"])
            self.assertNotIn(result.returncode, (126, 127), result.stderr)
            self.assertGreaterEqual(result.returncode, 0, result.stderr)
            self.assertEqual(result.returncode == 0, accepted, result.stdout + result.stderr)

    def accepts_complete_catalog(self):
        self.expect(self.report, accepted=True)

    def enforces_exact_gas_ceiling(self):
        for section, roles in zip(SECTIONS, ROLES):
            for reference in ("hand", "hand_runtime"):
                rows = self.report[section]
                name = next(key for key, row in rows.items() if reference in row)
                for metric in ("execution_gas", "tx_gas"):
                    with self.subTest(section=section, reference=reference, metric=metric):
                        sample = {key: copy.deepcopy(value) for key, value in rows[name].items()}
                        sample[reference][metric] = 100_001
                        for other in {"hand", "hand_runtime"} - {reference}:
                            if other in sample:
                                sample[other][metric] = 200_002
                        report = dict(self.report, **{section: {**rows, name: sample}})
                        sample[roles[0]][metric] = 300_003
                        self.expect(report, accepted=True)
                        sample[roles[0]][metric] += 1
                        self.expect(report)

    def rejects_historical_catalog(self):
        names = inventory("benchmark_baseline.txt")
        self.assertEqual(len(names), 88)
        old = {name: self.report["cases"][name] for name in names}
        self.expect(dict(self.report, cases=old, count=len(old)))

    def rejects_incomplete_or_filtered_runs(self):
        self.expect(dict(self.report, filter="affine"))
        self.expect(dict(self.report, cases={}, count=0, comparisons={}, comparison_count=0))
        for section, count in zip(SECTIONS, COUNTS):
            with self.subTest(section=section):
                self.expect(dict(self.report, **{section: {}, count: 0}))

    def requires_both_collections_and_exact_counts(self):
        for section, count in zip(SECTIONS, COUNTS):
            size = self.report[count]
            for key, values in [(section, (MISSING, None, [])),
                                (count, (MISSING, None, True, str(size), float(size), size-1, size+1))]:
                for value in values:
                    with self.subTest(key=key, value=value):
                        report = self.report.copy()
                        if value is MISSING:
                            del report[key]
                        else:
                            report[key] = value
                        self.expect(report)

    def rejects_inventory_drift_even_with_matching_counts(self):
        for section, count in zip(SECTIONS, COUNTS):
            for change in ("missing", "extra", "renamed"):
                with self.subTest(section=section, change=change):
                    rows = self.report[section].copy()
                    name = next(iter(rows))
                    if change != "missing":
                        rows[name + "/unexpected"] = rows[name]
                    if change != "extra":
                        del rows[name]
                    self.expect(dict(self.report, **{section: rows, count: len(rows)}))

    def requires_every_implementation(self):
        for section, roles in zip(SECTIONS, ROLES):
            rows = self.report[section]
            for role in (*roles, "hand_runtime"):
                with self.subTest(section=section, role=role):
                    name = next(key for key, row in rows.items() if role in row)
                    row = rows[name].copy()
                    del row[role]
                    self.expect(dict(self.report, **{section: {**rows, name: row}}))

    def rejects_malformed_measurements(self):
        for section in range(2):
            for index, metric in enumerate(METRICS):
                with self.subTest(section=section, metric=metric):
                    self.corrupt_measurement(section, index, index, index, index % len(INVALID))

    def propagates_runner_and_json_failures(self):
        self.expect(self.report, status=17)
        for payload in ("", "{", "null", "[]", "{}", "{}{}"):
            with self.subTest(payload=payload):
                self.expect(payload)

    def permuted_inventory(self, seed, section, index):
        rng = random.Random(seed)
        for key in SECTIONS:
            items = list(self.report[key].items())
            rng.shuffle(items)
            self.report[key] = dict(items)
        self.expect(self.report, accepted=True)
        rows = self.report[SECTIONS[section]]
        name = list(rows)[index % len(rows)]
        rows[f"{name}/unexpected-{seed}"] = rows.pop(name)
        self.expect(self.report)

    def corrupt_measurement(self, section, index, role, metric, corruption):
        rows = self.report[SECTIONS[section]]
        name = list(rows)[index % len(rows)]
        row = rows[name] = copy.deepcopy(rows[name])
        label = ROLES[section][role % len(ROLES[section])]
        key, value = METRICS[metric], INVALID[corruption]
        if value is MISSING:
            del row[label][key]
        else:
            row[label][key] = value
        self.expect(self.report)


if __name__ == "__main__":
    scenario, *arguments = sys.argv[1:]
    case = ReleaseReport(scenario)
    method = getattr(case, scenario)
    setattr(case, scenario, lambda: method(*map(int, arguments)))
    result = unittest.TextTestRunner().run(unittest.TestSuite([case]))
    sys.exit(0 if result.wasSuccessful() else 1)
