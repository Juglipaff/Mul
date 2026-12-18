"""Black-box tests for scheduled differential runs and their replay artifacts."""

import json
import os
from pathlib import Path
import re
import shlex
import shutil
import subprocess
import sys
import tempfile
import time
import unittest


PROJECT = Path(__file__).resolve().parents[1]
RUNNER = "scripts/run-fuzz.py"
MAX_SEED = (1 << 64) - 1
REGRESSION = "grammar-functions-0123456789abcdef.json"
CARGO = r"""
import json
import os
from pathlib import Path
import subprocess
import sys
import time

root = Path(os.environ["TEST_ROOT"])
out = Path(os.environ["TEST_OUTPUT"])
evidence = out / "run.json"
record = {
    "args": sys.argv[1:],
    "seed": os.getenv("MUL_FUZZ_SEED"),
    "cases": os.getenv("MUL_FUZZ_CASES"),
    "input": os.getenv("MUL_FUZZ_INPUT"),
    "fixtures": os.getenv("MUL_MULTICALL4_ROOT"),
    "threads": os.getenv("RUST_TEST_THREADS"),
    "before": json.loads(evidence.read_text()) if evidence.exists() else None,
}
with (root / "calls").open("a") as stream:
    print(json.dumps(record), file=stream)
print("campaign stdout marker", flush=True)
print("campaign stderr marker", file=sys.stderr, flush=True)
mode = os.getenv("TEST_MODE")
if mode in ("failure", "timeout"):
    case = {"campaign": "grammar-functions", "seed": int(record["seed"]),
            "case": {"source": "halt 7;", "imports": {}, "calls": [], "value": 0,
                     "revert": False, "payload": "00" * 31 + "07"}}
    path = root / "tests/regressions" / os.environ["TEST_REGRESSION"]
    path.write_text(json.dumps(case))
if mode == "timeout":
    child = subprocess.Popen([sys.executable, "-c",
        "import pathlib,time;time.sleep(3);pathlib.Path('escaped').touch()"],
        cwd=root, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    (root / "child-started").touch()
    time.sleep(15)
code = int(os.environ["TEST_EXIT"])
if code:
    print("error: campaign failed", file=sys.stderr)
else:
    print("test result: ok. 44 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out")
sys.exit(code)
"""


def load_workflow(path):
    try:
        import yaml
    except ImportError:
        parser = "require 'yaml'; require 'json'; puts JSON.generate(YAML.safe_load(STDIN.read))"
        raw = subprocess.check_output(["ruby", "-e", parser], input=path.read_bytes())
        return json.loads(raw)
    return yaml.safe_load(path.read_text())


def triggers(workflow):
    return next(workflow[k] for k in ("on", True, "true") if k in workflow)


class Workflow(unittest.TestCase):
    def setUp(self):
        self.workflows = {p.name: load_workflow(p)
                          for p in (PROJECT / ".github/workflows").glob("*.y*ml")}
        self.release = self.workflows["release-please.yml"]
        self.ci = self.workflows["ci.yml"]
        self.workflow = self.workflows["fuzz.yml"]
        self.job, self.index = self.unique_command("fuzz.yml", RUNNER)
        self.steps = self.job["steps"]
        self.step = self.steps[self.index]
        self.args = shlex.split(self.step["run"].replace(chr(92) + chr(10), " "))

    def unique_command(self, filename, command):
        matches = [(name, job, index) for name, workflow in self.workflows.items()
                   for job in workflow["jobs"].values()
                   for index, step in enumerate(job.get("steps", []))
                   if command in step.get("run", "")]
        self.assertEqual([name for name, _, _ in matches], [filename], command)
        return matches[0][1:]

    def main_updates_release_pr_for_root_crate(self):
        events = triggers(self.release)
        self.assertEqual(set(events), {"push", "workflow_dispatch"})
        self.assertEqual(events["push"], {"branches": ["main"]})
        job = self.release["jobs"]["release-please"]
        self.assertEqual(job["if"], "github.ref == 'refs/heads/main'")
        self.assertEqual(job["permissions"]["pull-requests"], "write")
        self.assertEqual(job["permissions"]["contents"], "write")
        action, = [s for s in job["steps"]
                   if s.get("uses", "").startswith("googleapis/release-please-action@")]
        options = action["with"]
        self.assertEqual(options["target-branch"], "main")
        for field in ("release_created", "tag_name"):
            self.assertEqual(job["outputs"][field], "${{ steps." + action["id"] + ".outputs." + field + " }}")
        config = json.loads((PROJECT / options["config-file"]).read_text())
        manifest = json.loads((PROJECT / options["manifest-file"]).read_text())
        self.assertEqual(config["release-type"], "rust")
        self.assertEqual(config["packages"]["."]["package-name"], "mulc")
        self.assertFalse(config["packages"]["."]["include-component-in-tag"])
        self.assertTrue(config["packages"]["."]["include-v-in-tag"])
        package = (PROJECT / "Cargo.toml").read_text().split("[package]", 1)[1].split("[", 1)[0]
        self.assertEqual(manifest["."], re.search(r'(?m)^version\s*=\s*"([^"]+)"', package)[1])

    def pull_requests_run_full_suite_without_release_workloads(self):
        events = triggers(self.ci)
        self.assertEqual(set(events), {"pull_request", "workflow_dispatch", "workflow_call"})
        self.assertFalse(events["pull_request"])
        self.assertFalse(events["workflow_dispatch"])
        job, index = self.unique_command("ci.yml", "cargo test --locked --no-fail-fast")
        self.assertNotIn("if", job)
        self.assertNotIn("if", job["steps"][index])
        bench, position = self.unique_command("ci.yml", "cargo bench")
        self.assertIs(bench, job)
        self.assertGreater(position, index)
        step = bench["steps"][position]
        self.assertEqual(step["if"], "inputs.release_tag != ''")
        self.assertIn("cargo bench --locked --bench performance", step["run"])
        self.assertFalse(step.get("continue-on-error", False))

    def only_created_releases_validate_and_fuzz_the_same_tag(self):
        for filename in ("ci.yml", "fuzz.yml"):
            path = "./.github/workflows/" + filename
            callers = [(name, job) for name, workflow in self.workflows.items()
                       for job in workflow["jobs"].values() if job.get("uses") == path]
            self.assertEqual([name for name, _ in callers], ["release-please.yml"])
            caller = callers[0][1]
            self.assertEqual(caller["needs"], "release-please")
            self.assertEqual(caller["if"], "needs.release-please.outputs.release_created == 'true'")
            self.assertEqual(caller["with"]["release_tag"], "${{ needs.release-please.outputs.tag_name }}")
            target = self.workflows[filename]
            tag = triggers(target)["workflow_call"]["inputs"]["release_tag"]
            self.assertTrue(tag["required"])
            self.assertEqual(tag["type"], "string")
            for job in target["jobs"].values():
                checkout, = [s for s in job["steps"] if s.get("uses", "").startswith("actions/checkout@")]
                self.assertEqual(checkout["with"]["ref"], "${{ inputs.release_tag }}")
                self.assertFalse(job.get("continue-on-error", False))

    def publishing_requires_both_release_checks(self):
        job, index = self.unique_command("release-please.yml", "gh release upload")
        self.assertEqual(job["if"], "needs.release-please.outputs.release_created == 'true'")
        self.assertEqual(set(job["needs"]), {"release-please", "validate", "fuzz"})
        self.assertEqual(job["env"]["TAG"], "${{ needs.release-please.outputs.tag_name }}")
        prior = job["steps"][:index]
        checkout, = [s for s in prior if s.get("uses", "").startswith("actions/checkout@")]
        self.assertEqual(checkout["with"]["ref"], "${{ env.TAG }}")
        commands = "\n".join(s.get("run", "") for s in prior)
        self.assertIn("Cargo.toml", commands)
        self.assertIn("cargo build --locked --release --bin mulc", commands)
        self.assertIn('"$TAG"', job["steps"][index]["run"])

    def extended_fuzzing_has_no_periodic_or_direct_trigger(self):
        self.assertEqual(set(triggers(self.workflow)), {"workflow_call"})
        self.assertFalse(self.job.get("continue-on-error", False))
        self.assertFalse(self.step.get("continue-on-error", False))
        self.assertNotIn("if", self.step)
        self.assertNotIn("if", self.job)
        self.assertEqual(self.args[:2], ["python3", RUNNER])
        self.assertNotIn("--seed", self.args)
        self.assertNotIn("||", self.args)
        self.assertNotIn(";", self.args)

    def release_job_bounds_runtime_and_parallelism(self):
        concurrency = self.job.get("concurrency", self.workflow.get("concurrency"))
        self.assertTrue(concurrency)
        group = concurrency if isinstance(concurrency, str) else concurrency["group"]
        self.assertTrue(group)
        self.assertNotRegex(group, r"github\.(run_id|run_number|run_attempt)")
        if isinstance(concurrency, dict):
            self.assertFalse(concurrency.get("cancel-in-progress", False))
        minutes = self.job["timeout-minutes"]
        self.assertIn(minutes, range(1, 121))
        seconds = int(self.args[self.args.index("--timeout-seconds") + 1])
        self.assertIn(seconds, range(1, 3601))
        self.assertGreater(minutes * 60, seconds, "Leave time to publish timeout evidence")
        if "--cases" in self.args:
            self.assertIn(int(self.args[self.args.index("--cases") + 1]), range(21, 4097))

    def release_job_prepares_fixtures_before_fuzzing(self):
        before = self.steps[:self.index]
        actions = [s.get("uses", "").split("@")[0] for s in before]
        self.assertIn("actions/checkout", actions)
        setup = [s for s in before if "scripts/setup-fixtures.py" in s.get("run", "")]
        self.assertTrue(setup)
        self.assertLess(actions.index("actions/checkout"), before.index(setup[0]))
        commands = "\n".join(s.get("run", "") for s in before)
        self.assertIn("MUL_MULTICALL4_ROOT", commands)
        self.assertIn("GITHUB_ENV", commands)
        self.assertFalse(setup[0].get("continue-on-error", False))

    def release_job_retains_reports_even_after_failure(self):
        output = self.args[self.args.index("--output") + 1].rstrip("/")
        self.assertNotIn(output, ("", ".", "/", "*"))
        uploads = [s for s in self.steps[self.index + 1:]
                   if s.get("uses", "").startswith("actions/upload-artifact@")]
        self.assertTrue(uploads)
        for step in uploads:
            paths = step["with"]["path"].splitlines()
            if output not in [p.strip().rstrip("/") for p in paths]:
                continue
            condition = re.sub(r"[\s${}]", "", str(step.get("if", "")))
            self.assertIn(condition, ("always()", "!cancelled()"))
            self.assertFalse(step.get("continue-on-error", False))
            self.assertEqual(step["with"].get("if-no-files-found"), "error")
            return
        self.fail("No upload covers the campaign output directory")


class Campaign(unittest.TestCase):
    def setUp(self):
        source = PROJECT / RUNNER
        self.assertTrue(source.is_file(), f"Missing campaign entry point {source}")
        temp = tempfile.TemporaryDirectory(prefix="Mul fuzz ")
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name).resolve()
        shutil.copytree(PROJECT / "scripts", self.root / "scripts")
        self.corpus = self.root / "tests/regressions"
        self.corpus.mkdir(parents=True)
        self.previous = self.corpus / "previous.json"
        self.previous.write_text('{"campaign":"prior","seed":1,"case":{}}')
        self.bin = self.root / "bin"
        self.bin.mkdir()
        cargo = self.bin / "cargo"
        cargo.write_text("#!/usr/bin/env python3\n" + CARGO)
        cargo.chmod(0o755)
        (self.bin / "python3").symlink_to(sys.executable)
        self.fixtures = self.root / "fixture root"
        self.fixtures.mkdir()
        self.output = self.root / "campaign artifacts"

    def invoke(self, *args, code=0, mode="", extra=None):
        env = {
            "PATH": str(self.bin), "HOME": str(self.root),
            "TEST_ROOT": str(self.root), "TEST_OUTPUT": str(self.output),
            "TEST_REGRESSION": REGRESSION, "TEST_EXIT": str(code), "TEST_MODE": mode,
            "MUL_MULTICALL4_ROOT": str(self.fixtures),
        }
        env.update(extra or {})
        return subprocess.run(
            [sys.executable, RUNNER, "--output", str(self.output), *map(str, args)],
            env=env, cwd=self.root, text=True, capture_output=True, timeout=12,
        )

    def calls(self):
        path = self.root / "calls"
        return [json.loads(line) for line in path.read_text().splitlines()] if path.exists() else []

    def report(self, status):
        data = json.loads((self.output / "run.json").read_text())
        self.assertEqual(data["status"], status)
        self.assertIn(int(data["seed"]), range(MAX_SEED + 1))
        self.assertIn(data["cases"], range(1, 4097))
        self.assertIn(data["timeout_seconds"], range(1, 3601))
        return data

    def finished(self, result, status="passed"):
        self.assertEqual(result.returncode == 0, status == "passed", result.stdout + result.stderr)
        self.assertNotIn("Traceback (most recent call last)", result.stderr)
        data = self.report(status)
        log = (self.output / "campaign.log").read_text()
        self.assertIn("campaign stdout marker", log)
        self.assertIn("campaign stderr marker", log)
        call = self.calls()[-1]
        self.assertEqual(call["seed"], str(data["seed"]))
        self.assertEqual(call["cases"], str(data["cases"]))
        self.assertEqual(call["fixtures"], str(self.fixtures))
        args = call["args"]
        self.assertEqual(args[0], "test")
        self.assertIn("--locked", args)
        self.assertEqual(args[args.index("--test") + 1], "differential_fuzzing")
        self.assertEqual(args.count("--test"), 1)
        self.assertNotIn("--no-run", args)
        self.assertNotIn("--doc", args)
        self.assertNotIn("--workspace", args)
        cargo_args = args[1:args.index("--")] if "--" in args else args[1:]
        cargo_args.remove("--test")
        cargo_args.remove("differential_fuzzing")
        self.assertTrue(all(arg.startswith("-") for arg in cargo_args), cargo_args)
        flags = args[args.index("--") + 1:] if "--" in args else []
        threads = call["threads"]
        if "--test-threads" in flags:
            index = flags.index("--test-threads")
            threads = flags[index + 1]
            del flags[index:index + 2]
        for flag in flags:
            if flag.startswith("--test-threads="):
                threads = flag.split("=")[1]
            else:
                self.assertIn(flag, ("--nocapture", "--no-capture", "--show-output"))
        self.assertIn(int(threads), range(1, 5))
        self.assertEqual(self.previous.read_text(), '{"campaign":"prior","seed":1,"case":{}}')
        return data

    def defaults_extend_normal_campaigns_and_rotate_seeds(self):
        first = self.finished(self.invoke())
        self.assertGreater(first["cases"], 20)
        self.output = self.root / "second"
        second = self.finished(self.invoke())
        self.assertEqual(first["cases"], second["cases"])
        self.assertNotEqual(first["seed"], second["seed"])
        self.assertEqual(len(self.calls()), 2)

    def seed_and_budget_recorded_before_cargo_starts(self):
        data = self.finished(self.invoke())
        before = self.calls()[0]["before"]
        self.assertIsNotNone(before, "A cancelled job must leave replay information")
        self.assertEqual(before["status"], "running")
        for key in ("seed", "cases", "timeout_seconds"):
            self.assertEqual(before[key], data[key])

    def replay_uses_same_seed_and_case_count(self):
        first = self.finished(self.invoke("--cases", 128, code=101, mode="failure"), "failed")
        self.output = self.root / "replay"
        second = self.finished(self.invoke("--seed", first["seed"], "--cases", first["cases"],
                                           "--timeout-seconds", first["timeout_seconds"]))
        for key in ("seed", "cases", "timeout_seconds"):
            self.assertEqual(first[key], second[key])
        self.assertEqual(len(self.calls()), 2)

    def round_trip(self, seed, cases, seconds):
        data = self.finished(self.invoke("--seed", seed, "--cases", cases,
                                         "--timeout-seconds", seconds))
        self.assertEqual(len(self.calls()), 1)
        self.assertEqual(str(data["seed"]), str(seed))
        self.assertEqual(data["cases"], int(cases))
        self.assertEqual(data["timeout_seconds"], int(seconds))

    def lower_bounds_are_valid(self):
        self.round_trip(0, 1, 1)

    def upper_bounds_are_valid(self):
        self.round_trip(MAX_SEED, 4096, 3600)

    def reject(self, option, value):
        result = self.invoke(option, value)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(option[2:].split("-")[0], result.stderr.lower())
        self.assertNotIn("Traceback", result.stderr)
        self.assertEqual(self.calls(), [])

    def invalid_arguments_never_launch_cargo(self):
        for field, values in [
            ("--seed", ["", "-1", "0x10", "1.2", MAX_SEED + 1]),
            ("--cases", [0, -1, 4097, "many"]),
            ("--timeout-seconds", [0, -1, 3601, "nan"]),
        ]:
            for value in values:
                with self.subTest(field=field, value=value):
                    self.reject(field, value)

    def inherited_worker_input_cannot_replace_generated_cases(self):
        result = self.invoke("--seed", 31, "--cases", 57, extra={
            "MUL_FUZZ_SEED": "99", "MUL_FUZZ_CASES": "1", "RUST_TEST_THREADS": "128",
            "MUL_FUZZ_INPUT": str(self.previous),
        })
        data = self.finished(result)
        self.assertEqual((int(data["seed"]), data["cases"]), (31, 57))
        self.assertIsNone(self.calls()[0]["input"])

    def unsuccessful(self, code, seed):
        data = self.finished(self.invoke("--seed", seed, code=code), "failed")
        self.assertEqual(str(data["seed"]), str(seed))
        self.assertEqual(data["exit_code"], int(code))
        self.assertEqual(len(self.calls()), 1)

    def compiler_failure_is_reported_without_a_counterexample(self):
        self.unsuccessful(101, 42)
        self.assertIn("error: campaign failed", (self.output / "campaign.log").read_text())
        self.assertFalse((self.output / "regressions" / REGRESSION).exists())

    def retained(self, data):
        path = self.output / "regressions" / REGRESSION
        self.assertTrue(path.is_file() and not path.is_symlink())
        case = json.loads(path.read_bytes())
        self.assertEqual(case, json.loads((self.corpus / REGRESSION).read_bytes()))
        self.assertEqual(case["campaign"], "grammar-functions")
        self.assertEqual(case["seed"], int(data["seed"]))
        self.assertEqual(case["case"]["source"], "halt 7;")

    def minimized_failures_survive_unsuccessful_runs(self):
        self.retained(self.finished(self.invoke(code=101, mode="failure"), "failed"))

    def replaced_regression_is_retained_even_if_name_already_existed(self):
        (self.corpus / REGRESSION).write_text('{"campaign":"grammar-functions","seed":1,"case":{}}')
        self.retained(self.finished(self.invoke("--seed", 2, code=101, mode="failure"), "failed"))

    def timeout_stops_descendants_and_retains_partial_evidence(self):
        started = time.monotonic()
        result = self.invoke("--timeout-seconds", 1, mode="timeout")
        self.assertLess(time.monotonic() - started, 8)
        self.assertTrue((self.root / "child-started").exists())
        self.retained(self.finished(result, "timed_out"))
        time.sleep(3.2)
        self.assertFalse((self.root / "escaped").exists(), "Worker survived campaign timeout")

    def missing_cargo_produces_actionable_failure(self):
        (self.bin / "cargo").unlink()
        result = self.invoke("--seed", 19)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("cargo", result.stderr.lower())
        self.assertNotIn("Traceback", result.stderr)
        self.assertEqual(self.calls(), [])

    def previous_run_evidence_cannot_be_overwritten(self):
        self.finished(self.invoke(code=101, mode="failure"), "failed")

        def evidence():
            return {p.relative_to(self.output): p.read_bytes()
                    for p in self.output.rglob("*") if p.is_file()}

        before = evidence()
        result = self.invoke("--seed", 57)
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(evidence(), before)
        self.assertEqual(len(self.calls()), 1)


if __name__ == "__main__":
    name, *args = sys.argv[1:]
    case = (Workflow if hasattr(Workflow, name) else Campaign)(name)
    method = getattr(case, name)
    setattr(case, name, lambda: method(*args))
    result = unittest.TextTestRunner().run(unittest.TestSuite([case]))
    sys.exit(0 if result.wasSuccessful() else 1)
