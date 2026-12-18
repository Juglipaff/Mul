"""Exercise the fixture setup CLI in a disposable checkout with a loopback registry."""

import base64
from concurrent.futures import ThreadPoolExecutor
import gzip
import hashlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import io
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tarfile
import tempfile
import threading
import unittest


PROJECT = Path(__file__).resolve().parents[1]
SOURCE = "src/Multicall4V1.sol"
INTERFACE = "src/IMulticall4V1.sol"
TOKEN = "token/ERC20/ERC20.sol"
PERMIT = "token/ERC20/extensions/ERC20Permit.sol"
OZ = "lib/openzeppelin-contracts/contracts/"
COMPILER = "soljson-v0.8.36+commit.8a079791.js"
RUNTIME = "out/Multicall4V1.sol/Multicall4V1.json"
PACKAGES = ("multicall4", "openzeppelin", "solc")
REQUIRED = (SOURCE, INTERFACE, OZ + TOKEN, OZ + PERMIT, COMPILER, RUNTIME)

SOLJSON = b"""
exports.cwrap = () => () => {
    if (process.env.FIXTURE_MODE === 'error') {
        return JSON.stringify({errors: [{severity: 'error', formattedMessage: 'sample compile failure'}]});
    }
    const object = process.env.FIXTURE_MODE === 'invalid' ? 'xyz' : '6000';
    const evm = {deployedBytecode: {object}};
    return JSON.stringify({contracts: {'src/Multicall4V1.sol': {Multicall4V1: {evm}}}});
};
"""


def archive(files):
    stream = io.BytesIO()
    with tarfile.open(fileobj=stream, mode="w") as tar:
        for name, data in files.items():
            entry = tarfile.TarInfo("package/" + name)
            entry.size = len(data)
            tar.addfile(entry, io.BytesIO(data))
    return gzip.compress(stream.getvalue(), mtime=0)


def contents(root):
    def entry(path):
        if path.is_symlink():
            return ("link", os.readlink(path))
        return path.read_bytes() if path.is_file() else None

    return {p.relative_to(root): entry(p) for p in root.rglob("*")}


def mutate(path, offset, mask):
    data = bytearray(path.read_bytes())
    data[offset % len(data)] ^= mask
    path.write_bytes(data)


class Registry(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        state = self.server.state
        name = self.path.lstrip("/")
        state.requests.append(name)
        if name not in state.responses:
            self.send_error(404)
            return
        if state.gate and name == PACKAGES[0]:
            try:
                state.gate.wait(timeout=2)
            except threading.BrokenBarrierError:
                pass
        data = state.responses[name]
        self.send_response(200)
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data[:state.cuts.get(name)])


class Setup(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory(prefix="Mul fixtures ")
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name).resolve()
        for relative in ("scripts/setup-fixtures.py", "scripts/build-runtime.cjs",
                         "tests/common/solidity.cjs"):
            target = self.root / relative
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(PROJECT / relative, target)
        self.cache = self.root / "target/mul-fixtures"
        self.lock = self.root / "scripts/fixtures.lock.json"
        self.files = {
            "multicall4": {SOURCE: b'import "./IMulticall4V1.sol";', INTERFACE: b"interface I {}"},
            "openzeppelin": {TOKEN: b"contract ERC20 {}", PERMIT: b"contract ERC20Permit {}"},
            "solc": {"soljson.js": SOLJSON},
        }
        self.requests = []
        self.cuts = {}
        self.gate = None
        server = ThreadingHTTPServer(("127.0.0.1", 0), Registry)
        server.state = self
        thread = threading.Thread(target=server.serve_forever, args=(0.02,), daemon=True)
        thread.start()
        self.addCleanup(server.server_close)
        self.addCleanup(thread.join)
        self.addCleanup(server.shutdown)
        self.url = f"http://127.0.0.1:{server.server_port}/"
        self.packages = {name: archive(files) for name, files in self.files.items()}
        self.pin()

    def pin(self):
        self.responses = self.packages.copy()
        self.spec = {
            name: {"url": self.url + name,
                   "sha512": base64.b64encode(hashlib.sha512(data).digest()).decode()}
            for name, data in self.packages.items()
        }
        self.lock.write_text(json.dumps(self.spec))

    def invoke(self, offline=False, mode="", node=True):
        cmd = [sys.executable, "-I", "scripts/setup-fixtures.py"]
        if offline:
            cmd.append("--offline")
        env = {"PATH": os.environ["PATH"] if node else str(self.root / "no-tools"),
               "HOME": str(self.root), "NO_PROXY": "*", "FIXTURE_MODE": mode,
               "TMPDIR": str(self.root)}
        return subprocess.run(cmd, cwd=self.root, env=env, capture_output=True,
                              text=True, timeout=30)

    def success(self, result):
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(len(result.stdout.splitlines()), 1, result.stdout)
        output = Path(result.stdout.strip())
        self.assertEqual(output.parent, self.cache)
        self.assertTrue(output.is_dir() and not output.is_symlink())
        for relative in REQUIRED:
            self.assertTrue((output / relative).is_file(), relative)
        runtime = json.loads((output / RUNTIME).read_bytes())
        self.assertEqual(runtime["deployedBytecode"]["object"], "0x6000")
        for name in (SOURCE, INTERFACE):
            self.assertEqual((output / name).read_bytes(), self.files["multicall4"][name])
        for name in (TOKEN, PERMIT):
            self.assertEqual((output / OZ / name).read_bytes(), self.files["openzeppelin"][name])
        self.assertEqual((output / COMPILER).read_bytes(), SOLJSON)
        return output

    def failure(self, result, diagnostic):
        self.assertNotEqual(result.returncode, 0, result.stdout)
        self.assertEqual(result.stdout, "")
        self.assertRegex(result.stderr, "(?i)" + diagnostic)
        self.assertNotIn("Traceback (most recent call last)", result.stderr)

    def cached(self, name):
        matches = [p for p in self.cache.glob("*.tgz") if p.read_bytes() == self.packages[name]]
        self.assertEqual(len(matches), 1)
        return matches[0]

    def clean_cache(self, *outputs):
        entries = list(self.cache.iterdir()) if self.cache.exists() else []
        archives = [p for p in entries if p.suffix == ".tgz"]
        self.assertCountEqual([p for p in entries if p not in archives], outputs)
        for path in archives:
            self.assertIn(path.read_bytes(), self.packages.values())

    def warm(self):
        output = self.success(self.invoke())
        self.assertCountEqual(self.requests, PACKAGES)
        self.clean_cache(output)
        self.requests.clear()
        return output

    def cold_offline_cache(self):
        result = self.invoke(offline=True)
        self.assertEqual(self.requests, [])
        self.clean_cache()
        self.failure(result, "missing|cache")
        self.assertIn("--offline", result.stderr)

    def repair(self, package, change):
        output = self.warm()
        original = contents(self.cache)
        change(self.cached(package))
        damaged = contents(self.cache)
        result = self.invoke(offline=True)
        self.assertEqual(self.requests, [])
        self.assertEqual(contents(self.cache), damaged)
        self.failure(result, "missing|corrupt|digest")
        self.assertIn(package, result.stderr)
        self.assertEqual(self.success(self.invoke()), output)
        self.assertEqual(self.requests, [package])
        self.assertEqual(contents(self.cache), original)
        self.requests.clear()
        self.assertEqual(self.success(self.invoke(offline=True)), output)
        self.assertEqual(self.requests, [])

    def missing_cached_package(self):
        self.repair("openzeppelin", lambda path: path.unlink())

    def corrupt_cached_package(self):
        self.repair("solc", lambda path: path.write_bytes(b""))

    def cache_mutation(self, package, offset, mask):
        self.repair(PACKAGES[package], lambda path: mutate(path, offset, mask))

    def rejected_download(self, name, diagnostic):
        result = self.invoke()
        self.assertIn(name, self.requests)
        self.clean_cache()
        self.assertNotIn(self.packages[name], [p.read_bytes() for p in self.cache.glob("*.tgz")])
        self.responses = self.packages.copy()
        self.cuts.clear()
        self.requests.clear()
        output = self.success(self.invoke())
        self.assertIn(name, self.requests)
        self.clean_cache(output)
        self.failure(result, diagnostic)

    def wrong_download_digest(self):
        self.responses["solc"] = archive({"soljson.js": b"unexpected compiler"})
        self.rejected_download("solc", "sha-?512|digest")

    def unavailable_package(self):
        del self.responses["openzeppelin"]
        self.rejected_download("openzeppelin", "404|not found")

    def interrupted_download(self):
        self.partial_download(2, 1)

    def partial_download(self, package, cut):
        name = PACKAGES[package]
        self.cuts[name] = cut % len(self.packages[name])
        self.rejected_download(name, "incomplete|truncated|interrupted|short read|download failed")

    def invalid_lock_digest(self):
        self.spec["multicall4"]["sha512"] = "not a digest!"
        self.lock.write_text(json.dumps(self.spec))
        result = self.invoke()
        self.assertEqual(self.requests, [])
        self.clean_cache()
        self.failure(result, "sha-?512|digest|base64")

    def invalid_package(self, data):
        self.packages["openzeppelin"] = data
        self.pin()
        for offline in (False, True):
            result = self.invoke(offline=offline)
            self.clean_cache()
            self.failure(result, "archive|gzip|tar|header|compressed")

    def invalid_gzip(self):
        self.invalid_package(b"not gzip")

    def invalid_tar(self):
        self.invalid_package(gzip.compress(b"not a tar archive"))

    def missing(self, package, member, expected):
        del self.files[package][member]
        self.packages[package] = archive(self.files[package])
        self.pin()
        result = self.invoke()
        self.clean_cache()
        self.failure(result, "missing|required")
        self.assertIn(expected, result.stderr)

    def missing_interpreter(self):
        self.missing("multicall4", SOURCE, SOURCE)

    def missing_interface(self):
        self.missing("multicall4", INTERFACE, INTERFACE)

    def missing_token(self):
        self.missing("openzeppelin", TOKEN, OZ + TOKEN)

    def missing_permit(self):
        self.missing("openzeppelin", PERMIT, OZ + PERMIT)

    def missing_compiler(self):
        self.missing("solc", "soljson.js", COMPILER)

    def missing_node(self):
        result = self.invoke(node=False)
        self.assertEqual(self.requests, [])
        self.clean_cache()
        self.failure(result, "node")

    def failed_build(self, mode, diagnostic):
        result = self.invoke(mode=mode)
        self.clean_cache()
        self.failure(result, diagnostic)
        self.requests.clear()
        self.clean_cache(self.success(self.invoke(offline=True)))
        self.assertEqual(self.requests, [])

    def compiler_diagnostic(self):
        self.failed_build("error", "sample compile failure")

    def invalid_runtime(self):
        self.failed_build("invalid", "runtime|bytecode")

    def modified(self, change):
        output = self.warm()
        change(output)
        damaged = contents(self.cache)
        for offline in (True, False):
            result = self.invoke(offline=offline)
            self.assertEqual(self.requests, [])
            self.assertEqual(contents(self.cache), damaged)
            self.failure(result, "modified|symlink|invalid fixture")
            self.assertIn(str(output), result.stderr)

    def edited_source(self):
        self.modified(lambda root: (root / SOURCE).write_bytes(b"changed"))

    def removed_runtime(self):
        self.modified(lambda root: (root / RUNTIME).unlink())

    def unexpected_file(self):
        self.modified(lambda root: (root / "extra.sol").write_bytes(b"extra"))

    def tree_mutation(self, file, offset, mask):
        self.modified(lambda root: mutate(root / REQUIRED[file], offset, mask))

    def linked_source(self):
        target = self.root / "copy.sol"
        target.write_bytes(self.files["multicall4"][SOURCE])

        def link(root):
            (root / SOURCE).unlink()
            (root / SOURCE).symlink_to(target)

        self.modified(link)
        self.assertEqual(target.read_bytes(), self.files["multicall4"][SOURCE])

    def linked_output(self):
        moved = self.root / "copy"

        def link(root):
            root.rename(moved)
            root.symlink_to(moved, target_is_directory=True)

        self.modified(link)
        self.assertEqual((moved / SOURCE).read_bytes(), self.files["multicall4"][SOURCE])

    def parallel(self, modes, offline=False):
        start = threading.Barrier(len(modes))
        if not offline:
            self.gate = threading.Barrier(len(modes))

        def worker(mode):
            start.wait(timeout=15)
            return self.invoke(offline=offline, mode=mode)

        with ThreadPoolExecutor(max_workers=len(modes)) as pool:
            results = list(pool.map(worker, modes))
        self.gate = None
        return results

    def concurrent_initial_setup(self):
        results = self.parallel([""] * 4)
        outputs = [self.success(result) for result in results]
        self.assertEqual(len(set(outputs)), 1)
        self.clean_cache(outputs[0])
        self.requests.clear()
        self.assertEqual(self.success(self.invoke(offline=True)), outputs[0])
        self.assertEqual(self.requests, [])

    def concurrent_offline_rebuild(self):
        output = self.warm()
        original = contents(self.cache)
        for result in self.parallel([""] * 4, offline=True):
            self.assertEqual(self.success(result), output)
        self.assertEqual(contents(self.cache), original)
        self.assertEqual(self.requests, [])

    def concurrent_success_and_failure(self):
        good, bad = self.parallel(["", "error"])
        output = self.success(good)
        self.failure(bad, "sample compile failure")
        self.clean_cache(output)
        self.assertEqual(self.success(self.invoke(offline=True)), output)

    def changed_package_preserves_previous_output(self):
        original = self.warm()
        before = contents(original)
        self.files["multicall4"][SOURCE] += b"\ncontract Updated {}"
        self.packages["multicall4"] = archive(self.files["multicall4"])
        self.pin()
        result = self.invoke(offline=True)
        self.failure(result, "missing|cache")
        self.assertEqual(self.requests, [])
        updated = self.success(self.invoke())
        self.assertNotEqual(updated, original)
        self.assertEqual(self.requests, ["multicall4"])
        self.assertEqual(contents(original), before)
        self.assertEqual(self.success(self.invoke(offline=True)), updated)


if __name__ == "__main__":
    name = sys.argv[1]
    args = [int(arg) for arg in sys.argv[2:]]
    case = Setup(name)
    method = getattr(case, name)
    setattr(case, name, lambda: method(*args))
    result = unittest.TextTestRunner().run(unittest.TestSuite([case]))
    sys.exit(0 if result.wasSuccessful() else 1)
