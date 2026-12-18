# Compiler tests

## Bytecode snapshots

Each top-level program in [examples](../examples) and [bytecode fixtures](fixtures/bytecode)
has one [snapshot](snapshots) named after the source file. Keep imported dependencies
in subdirectories. Snapshots contain the raw Multicall4 V1 program as one line of
lowercase hexadecimal without a `0x` prefix, followed by a newline.

Prepare the [pinned fixtures](../README.md#prepare-pinned-fixtures) and run both suites
from the repository root with `cargo test --locked --test examples --test bytecode_snapshots`.
Tests only read snapshots. A mismatch reports both lengths, the first differing byte
offset and nearby expected and actual bytes.

For intentional changes, review the byte difference and the independent REVM behavior
checks before accepting new output. Use a compiler built from the intended revision
and list only the programs to update, without extensions.

```sh
python3 scripts/update-snapshots.py --compiler target/debug/mulc --bless signed_arithmetic
```

The command compiles all selected programs before writing any snapshots. Review
the changed files and rerun both suites after updating.

## Differential and compiler-input tests

Run the suite with `cargo test --test differential_fuzzing`. Filter on `programs::`, `effects::` or
`fuzz::` for one group. Use `cargo test --test differential_fuzzing harness::replay_regressions`
to replay retained inputs. The suite requires Python 3 and the same
[Multicall4V1 fixture](../README.md#prepare-pinned-fixtures) as the code generation tests. It uses local REVM only.

Each generated campaign starts with a fixed seed and 20 cases. Set
`MUL_FUZZ_SEED` to a decimal u64 and `MUL_FUZZ_CASES` to 1–4096 to vary the run.
For example, run `MUL_FUZZ_SEED=42 MUL_FUZZ_CASES=100 cargo test --test differential_fuzzing`.
Proptest gets up to 48 shrink iterations. On failure, the runner writes the
reduced concrete case, seed and campaign to `tests/regressions/`. The next
suite run replays every saved JSON case independently of generator changes.
Fixed cases live directly in the test sources.

## Grammar-driven campaigns

Run only the [grammar tests](differential_fuzzing.rs) with
`cargo test --locked --test differential_fuzzing grammar_fuzzing::`. To expand one campaign, use
`MUL_FUZZ_SEED=42 MUL_FUZZ_CASES=100 cargo test --locked --test differential_fuzzing grammar_fuzzing::generated_control_flow`.
The filter excludes replay. Run `cargo test --locked --test differential_fuzzing harness::replay_regressions`
to include saved cases from all campaigns. Grammar failure files start with `grammar-`.

The generator builds typed expression and statement trees. A separate Rust
interpreter evaluates the trees before rendering Mul. The result includes both
scalar bindings, the live record and its saved copy. Loops have bounded trip
counts and nested blocks have bounded depth. The random body has a 16-unit
size budget before campaign-specific steps are added. Each statement costs
one unit except an ABI round trip, which counts as four. A branch includes
its larger arm. Loops multiply the guard and body cost by the trip count.
This limits input complexity before compilation. Both execution paths must
still finish within the gas ceiling. Gas exhaustion always fails the test.
Shrinking recomputes the expected observations for each candidate.

The ABI campaigns generate nested records and arrays, feed independent
ethabi encodings through an echo call and check native Mul serialization,
canonical re-encoding and rejection of truncated or trailing input.
The campaigns share the differential harness's isolation and execution limits.

## Comparisons

The test crate includes compiler modules to give its reference adapter access
to the private emitter. The reference skips function expansion, builder
inlining, redundant-check elimination, ABI simplification, buffer simplification,
dead code elimination and the literal exit shortcut. Both paths share semantic
lowering and low-level emission optimizations. Independent Rust models supply
the expected results, including ethabi encoding and 256-bit arithmetic.

Both bytecodes run in fresh, identically initialized REVM databases. The harness
compares exact return or revert bytes, ordered calls with caller, target, value
and data, final balances, changed storage and ordered logs. The counter writes
and logs its updated value. A second fixture performs the same operations then
reverts. Transaction gas price is zero to isolate value transfers. Gas usage is
recorded separately in child diagnostics and excluded from equality. Each VM
run has a 25 million gas ceiling.

## Isolation

The differential and compiler analysis suites share two worker slots per build
directory. Each child has a six-second CPU budget on Unix. Workers have no
wall-clock deadline. Diagnostics include the exit reason, elapsed time and
CPU time where available.

Unix children also have core dump, open-file and file-size limits. Linux caps
address space at 512 MiB and stack at 8 MiB. macOS checks the inherited stack
and reports peak RSS above 256 MiB after exit. This RSS check cannot enforce
a hard memory ceiling.

CLI cases run in a temporary import root with synthetic dependencies and an
existing output sentinel. Invalid fixtures require ordinary diagnostics and
unchanged output. Arbitrary bytes and token streams may also be valid programs.
Only inputs with explicit expected results are executed. Deep valid fixtures
allow a resource diagnostic or the correct output. A panic, signal, resource
limit violation or VM halt fails the case.
