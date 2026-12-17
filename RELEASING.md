# Releasing Mul

This procedure covers a versioned source release of `mulc` for users of the private repository. [Mul CI](.github/workflows/ci.yml) checks a candidate. Tagging, publishing a repository release, distributing binaries, publishing to a registry and deploying contracts are separate decisions. Only the private source release is covered here.

## 1. Select the candidate

- Choose a version and record the previous known-good tag and commit. For the first release, identify a tested fallback commit or state that no fallback exists.
- Prepare the version in [Cargo.toml](Cargo.toml) and the `mulc` package entry in [Cargo.lock](Cargo.lock). Review lockfile changes. The tag is `v` followed by the exact package version, for example `v0.1.0`.
- Describe compatibility changes to Mul syntax, compiler flags, Rust APIs, emitted bytecode, ABI handling and runtime requirements. Explain whether existing programs need recompilation. Route confidential fixes through [security triage](SECURITY.md).
- Review the candidate on `main`. Record the full commit SHA. Check that the source distributed to users includes the lockfiles, setup scripts, examples, snapshots and intended documentation. Local-only Markdown files will be absent from a tag.
- Confirm the proposed tag is unused locally and on the release remote. Never reuse a tag that has already been distributed.

## 2. Check the exact commit

Use a clean checkout of the recorded commit. Match the tool versions in [CI](.github/workflows/ci.yml). Run the following from the checkout root in Bash. The temporary directory keeps the installed CLI and reports outside the source tree.

```bash
set -euo pipefail
evidence="$(mktemp -d)"
echo "$evidence"
git rev-parse HEAD > "$evidence/commit.txt"
rustc -Vv > "$evidence/toolchain.txt"
cargo -V >> "$evidence/toolchain.txt"
node --version >> "$evidence/toolchain.txt"
python3 --version >> "$evidence/toolchain.txt"
anvil --version >> "$evidence/toolchain.txt"

cargo install --locked --path . --root "$evidence/install"
compiler="$evidence/install/bin/mulc"
"$compiler" --help
"$compiler" examples/answer.mul "$evidence/answer.bin"
python3 - "$evidence/answer.bin" <<'PY'
from pathlib import Path
import sys
expected = bytes.fromhex(Path("tests/m20_1/snapshots/answer.hex").read_text())
if Path(sys.argv[1]).read_bytes() != expected:
    raise SystemExit("Installed CLI output differs from answer.hex")
PY

MUL_MULTICALL4_ROOT="$(python3 scripts/setup-fixtures.py)"
export MUL_MULTICALL4_ROOT
offline="$(python3 scripts/setup-fixtures.py --offline)"
test -n "$MUL_MULTICALL4_ROOT"
test "$offline" = "$MUL_MULTICALL4_ROOT"
basename "$MUL_MULTICALL4_ROOT" > "$evidence/fixtures.txt"
cargo test --locked --no-fail-fast 2>&1 | tee "$evidence/tests.log"
cargo bench --locked --bench m13 > "$evidence/m13.json"
```

Offline setup reuses the downloaded archives. It covers Solidity fixtures only. See [local setup](README.md#local-tests) for prerequisites.

### Review the evidence

- Match the recorded SHA to a successful **Mul CI** run on `main` or a manual run on that commit. A pull request run may cover a different merge commit. Tag pushes do not trigger this workflow.
- Require successful setup, installed CLI output matching the snapshot, the full test suite and the complete benchmark run. Investigate skipped tests, new warnings and flaky results. Review any generated [M16 regression cases](tests/m16/README.md) for sensitive data.
- Compare the M13 case names with the [workload manifest](tests/m14_1/m13.txt). Compare gas, bytecode size and peak memory against the previous release under the same fixture and tool versions. Explain material changes in the notes. For a first release, retain the report as a reference.
- Review [example snapshots](tests/m20_1/snapshots/) against independent behavior checks. Explain intentional changes. A snapshot refresh alone cannot establish correctness.
- Stop on a failed gate, unexplained output change or unresolved release-blocking security report. If the candidate changes, repeat the checks for the new SHA.

## 3. Tag and publish privately

After release approval, create an annotated tag targeting the recorded SHA explicitly. Sign it when a signing identity is configured. Push only that tag to the intended private remote. Confirm the remote tag resolves to the reviewed commit before publishing the repository release.

Create the release from the existing tag. Keep repository visibility and access unchanged. Include the following in its notes.

| Field | Include |
| --- | --- |
| Identity | Version, full SHA, previous release and comparison link when available |
| Compatibility | Target interpreter, tool versions, breaking changes and migration steps |
| Installation | Check out this tag, then run `cargo install --locked --path .` |
| Evidence | CI run, test outcome, fixture fingerprint and benchmark summary |
| Security | Cleared advisory details, affected versions, mitigations and recompilation guidance |
| Recovery | Known limitations and last known-good version or fallback instructions |

Keep raw logs and benchmark reports in restricted storage. Review before sharing them because reports can include source text and local paths. Exclude build directories, caches, credentials and generated binaries from a source release.

## 4. Confirm delivery and handle regressions

From a fresh checkout of the published tag, confirm its commit and package version. Follow the documented installation and compile the quick-start example. Confirm the binary matches the tagged snapshot. Record the release URL, tag, SHA and evidence location.

If a defect escapes, pause distribution and mark the affected release in its notes. Notify users which versions and outputs are affected. For security issues, follow [SECURITY.md](SECURITY.md) before disclosing details. Direct users to a known-good revision if one exists, or advise suspending affected workflows. Reinstalling the compiler leaves previously generated bytecode unchanged. Identify stored programs that need rebuilding and check their behavior before reuse.

Release a correction under a new version and tag. Preserve the original tag and evidence so users can identify affected builds. Link the old and corrected release notes and record the regression test that prevents recurrence.
