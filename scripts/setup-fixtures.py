"""Prepare a private Multicall4 fixture tree and print its absolute path."""

import argparse
import base64
import binascii
import hashlib
from http.client import IncompleteRead
import io
import json
import os
from pathlib import Path, PurePosixPath
import shutil
import subprocess
import sys
import tarfile
import tempfile
from urllib.request import urlopen

HERE = Path(__file__).resolve().parent
CACHE = HERE.parent / "target" / "mul-fixtures"
SOLJSON = "soljson-v0.8.36+commit.8a079791.js"
OZ = Path("lib/openzeppelin-contracts/contracts")
RUNTIME = Path("out/Multicall4V1.sol/Multicall4V1.json")


def archive(spec, offline):
    url = spec["url"]
    try:
        digest = base64.b64decode(spec["sha512"], validate=True)
    except (binascii.Error, ValueError, TypeError) as error:
        raise SystemExit(f"Invalid SHA-512 digest for {url} in fixtures.lock.json: {error}") from None
    if len(digest) != hashlib.sha512().digest_size:
        raise SystemExit(f"Invalid SHA-512 digest length for {url} in fixtures.lock.json")
    cached = CACHE / (digest.hex() + ".tgz")
    if cached.is_file():
        data = cached.read_bytes()
        if hashlib.sha512(data).digest() == digest:
            return data
    if offline:
        raise SystemExit(f"Missing or corrupt cached archive for {url}. Run without --offline.")
    print(f"Fetching {url}", file=sys.stderr)
    try:
        with urlopen(url, timeout=60) as response:
            data = response.read()
    except IncompleteRead:
        raise SystemExit(f"Incomplete download from {url}. Retry fixture setup.") from None
    if hashlib.sha512(data).digest() != digest:
        raise SystemExit(f"SHA-512 mismatch for {url}")
    with tempfile.TemporaryDirectory(dir=CACHE) as work:
        staged = Path(work) / cached.name
        staged.write_bytes(data)
        staged.replace(cached)
    return data


def destination(package, name):
    path = PurePosixPath(name)
    if ".." in path.parts or not path.is_relative_to("package"):
        return None
    relative = path.relative_to("package")
    if package == "solc" and relative == PurePosixPath("soljson.js"):
        return Path(SOLJSON)
    if package == "multicall4" and str(relative) in ("src/Multicall4V1.sol", "src/IMulticall4V1.sol"):
        return Path(relative)
    if package == "openzeppelin" and relative.suffix == ".sol":
        return OZ / relative
    return None


def prepare(root, offline):
    packages = json.loads((HERE / "fixtures.lock.json").read_text())
    for name, spec in packages.items():
        data = archive(spec, offline)
        with tarfile.open(fileobj=io.BytesIO(data), mode="r:gz") as files:
            for member in files:
                target = destination(name, member.name)
                if target is None or not member.isfile():
                    continue
                path = root / target
                path.parent.mkdir(parents=True, exist_ok=True)
                with path.open("xb") as stream:
                    shutil.copyfileobj(files.extractfile(member), stream)
    for path in [SOLJSON, "src/Multicall4V1.sol", "src/IMulticall4V1.sol",
                 OZ / "token/ERC20/ERC20.sol", OZ / "token/ERC20/extensions/ERC20Permit.sol"]:
        if not (root / path).is_file():
            raise SystemExit(f"Missing required fixture file: {path}")
    result = subprocess.run(
        ["node", HERE / "build-runtime.cjs"], check=True, stdout=subprocess.PIPE,
        env={**os.environ, "MUL_MULTICALL4_ROOT": str(root)},
    )
    (root / RUNTIME).parent.mkdir(parents=True)
    (root / RUNTIME).write_bytes(result.stdout)


def fingerprint(root):
    if root.is_symlink() or not root.is_dir():
        raise SystemExit(f"Invalid fixture directory: {root}")
    digest = hashlib.sha256()
    for file in sorted(root.rglob("*")):
        if file.is_symlink():
            raise SystemExit(f"Unexpected fixture symlink: {file}")
        if file.is_file():
            digest.update(file.relative_to(root).as_posix().encode() + b"\0")
            digest.update(hashlib.sha256(file.read_bytes()).digest())
    return digest.hexdigest()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--offline", action="store_true", help="use only verified cached archives")
    args = parser.parse_args()
    if not shutil.which("node"):
        raise SystemExit("Node.js is required to compile the Multicall4V1 fixture")
    CACHE.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=CACHE) as work:
        root = Path(work) / "multicall4"
        prepare(root, args.offline)
        output = CACHE / fingerprint(root)
        if output.exists():
            if fingerprint(output) != output.name:
                raise SystemExit(f"Modified fixture cache at {output}. Move it aside and rerun setup.")
        else:
            root.rename(output)
        print(output)


if __name__ == "__main__":
    try:
        main()
    except (OSError, tarfile.TarError, subprocess.CalledProcessError) as error:
        raise SystemExit(f"Fixture setup failed: {error}") from error
