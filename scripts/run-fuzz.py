"""Run all differential campaigns and retain a replayable report in a new directory."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import secrets
import shutil
import signal
import subprocess
import sys


ROOT = Path(__file__).resolve().parents[1]
CORPUS = ROOT / "tests/regressions"


def bounded(low, high):
    def parse(text):
        if text.isascii() and text.isdecimal() and low <= int(text) <= high:
            return int(text)
        raise argparse.ArgumentTypeError(f"expected a decimal integer from {low} to {high}")
    return parse


def regressions():
    return {path: hashlib.sha256(path.read_bytes()).digest()
            for path in CORPUS.glob("*.json") if not path.is_symlink() and path.is_file()}


def save(output, report):
    pending = output / "run.json.tmp"
    pending.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    pending.replace(output / "run.json")


def execute(output, report):
    env = os.environ.copy()
    env.pop("MUL_FUZZ_INPUT", None)
    env.update(MUL_FUZZ_SEED=report["seed"], MUL_FUZZ_CASES=str(report["cases"]),
               RUST_TEST_THREADS="2")
    with (output / "campaign.log").open("xb") as log:
        with subprocess.Popen(
            ["cargo", "test", "--locked", "--test", "differential_fuzzing"],
            cwd=ROOT, env=env, stdout=log, stderr=subprocess.STDOUT, start_new_session=True,
        ) as process:
            try:
                code = process.wait(timeout=report["timeout_seconds"])
            except (subprocess.TimeoutExpired, KeyboardInterrupt) as error:
                try:
                    os.killpg(process.pid, signal.SIGKILL)
                except ProcessLookupError:
                    pass
                report["exit_code"] = process.wait()
                report["status"] = "timed_out" if isinstance(error, subprocess.TimeoutExpired) else "cancelled"
                return
            report.update(exit_code=code, status="passed" if code == 0 else "failed")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", required=True, type=Path, help="new report directory")
    parser.add_argument("--seed", type=bounded(0, 2**64 - 1), default=secrets.randbits(64))
    parser.add_argument("--cases", type=bounded(1, 4096), default=256)
    parser.add_argument("--timeout-seconds", type=bounded(1, 3600), default=3600)
    args = parser.parse_args()
    output = args.output
    output.mkdir(parents=True, exist_ok=False)
    before = regressions()
    report = {"seed": str(args.seed), "cases": args.cases,
              "timeout_seconds": args.timeout_seconds, "status": "running"}
    save(output, report)
    print(f"Running {args.cases} cases per campaign with seed {args.seed}", flush=True)
    try:
        execute(output, report)
    except OSError as error:
        report.update(status="failed", error=str(error))
        raise
    finally:
        save(output, report)
        for path, digest in regressions().items():
            if before.get(path) != digest:
                destination = output / "regressions"
                destination.mkdir(exist_ok=True)
                shutil.copyfile(path, destination / path.name)
    print(f"Campaign {report['status']}. Report saved in {output}")
    return 0 if report["status"] == "passed" else 1


if __name__ == "__main__":
    try:
        sys.exit(main())
    except OSError as error:
        sys.exit(f"Campaign failed: {error}")
