import argparse
from pathlib import Path
import subprocess
import tempfile


ROOT = Path(__file__).resolve().parents[1]
SOURCES = (ROOT / "examples", ROOT / "tests/fixtures/bytecode")
SNAPSHOTS = ROOT / "tests/snapshots"


def main():
    parser = argparse.ArgumentParser(description="Write explicitly selected Mul bytecode snapshots.")
    parser.add_argument("--bless", required=True, action="store_true")
    parser.add_argument("--compiler", type=Path, required=True)
    parser.add_argument("names", nargs="+", help="Program names without the .mul extension")
    args = parser.parse_args()
    compiler = args.compiler.resolve(strict=True)
    inputs = {}
    for root in SOURCES:
        for source in root.glob("*.mul"):
            if source.stem in inputs:
                parser.error(f"duplicate snapshot name {source.stem}")
            inputs[source.stem] = source
    unknown = set(args.names) - inputs.keys()
    if unknown:
        parser.error(f"unknown programs: {sorted(unknown)}")
    with tempfile.TemporaryDirectory() as directory:
        pending = {}
        for name in dict.fromkeys(args.names):
            source = inputs[name]
            out = Path(directory) / f"{name}.bin"
            subprocess.run([compiler, "--import-root", source.parent, source, out], check=True)
            code = out.read_bytes()
            if not code:
                raise ValueError(f"empty bytecode for {source}")
            pending[SNAPSHOTS / f"{name}.hex"] = code.hex() + "\n"
        for path, text in pending.items():
            path.write_text(text, encoding="ascii")
            print(path.relative_to(ROOT))


if __name__ == "__main__":
    main()
