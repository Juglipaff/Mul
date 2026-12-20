"""Check release benchmark coverage and measurements against reviewed inventories."""

import json
from pathlib import Path
import sys


FIXTURES = Path(__file__).resolve().parents[1] / "tests" / "fixtures"
METRICS = (
    "tx_gas", "execution_gas", "refund", "calldata_bytes", "calldata_gas",
    "zero_bytes", "steps", "peak_frame_bytes", "direct_calls", "all_calls",
    "root_mcopy_bytes", "storage_changes", "logs",
)


def unique_object(items):
    result = {}
    for key, value in items:
        if key in result:
            raise ValueError(f"duplicate JSON key {key!r}")
        result[key] = value
    return result


def inventory(filename):
    lines = (FIXTURES / filename).read_text().splitlines()[1:]
    names = {line.split()[0] for line in lines if line.strip()}
    if not names or len(names) != len(lines):
        raise ValueError(f"empty or duplicate entries in {filename}")
    return names


def measurements(values, fields, path):
    if not isinstance(values, dict):
        raise ValueError(f"missing or invalid measurements at {path}")
    for field in fields:
        value = values.get(field)
        if type(value) is not int or value < 0:
            raise ValueError(f"{path}.{field} must be a nonnegative integer")


def collection(report, section, count_key, filename, roles):
    expected = inventory(filename)
    rows = report.get(section)
    if not isinstance(rows, dict):
        raise ValueError(f"{section} must be an object")
    if rows.keys() != expected:
        missing = sorted(expected - rows.keys())
        extra = sorted(rows.keys() - expected)
        raise ValueError(f"{section} missing {len(missing)} {missing[:5]}, unexpected {len(extra)} {extra[:5]}")
    count = report.get(count_key)
    if type(count) is not int or count != len(rows):
        raise ValueError(f"expected {count_key} to equal {len(rows)}, got {count!r}")
    for name, row in rows.items():
        if not isinstance(row, dict):
            raise ValueError(f"invalid row at {section}.{name}")
        runtime = name.startswith(("growth/", "layout/", "runtime_frame/"))
        required = roles + ("hand_runtime",) if runtime else roles
        for role in required:
            path = f"{section}.{name}.{role}"
            values = row.get(role)
            measurements(values, METRICS, path)
            if role != "solidity":
                measurements(values, ("copied_bytes", "dup_count"), path)
                measurements(values.get("program"), ("bytes", "instructions", "push_payload_bytes"),
                             f"{path}.program")
        for reference in ("hand", "hand_runtime") if runtime else ("hand",):
            for metric in ("execution_gas", "tx_gas"):
                cost = row[roles[0]][metric]
                baseline = row[reference][metric]
                if cost > 3 * baseline:
                    raise ValueError(f"{section}.{name}.{metric} costs {cost}, exceeds 3 × {reference} ({baseline})")
    return count


def main(path):
    report = json.loads(path.read_text(), object_pairs_hook=unique_object)
    if not isinstance(report, dict) or report.get("filter") != "":
        raise ValueError("release requires a complete, unfiltered report")
    cases = collection(report, "cases", "count", "performance_reference.txt",
                       ("mul", "hand", "solidity"))
    pairs = collection(report, "comparisons", "comparison_count", "benchmark_comparisons.txt",
                       ("candidate", "control", "hand", "solidity"))
    print(f"Validated {cases} standard cases and {pairs} paired comparisons")


if __name__ == "__main__":
    try:
        main(Path(sys.argv[1]))
    except (OSError, ValueError) as error:
        sys.exit(f"Invalid benchmark report: {error}")
