# M16 differential and compiler-input tests

Run the suite with `cargo test --test m16`. Filter on `programs::`, `effects::` or
`fuzz::` for one group. Use `cargo test --test m16 harness::replay_regressions`
to replay retained inputs. The suite requires Python 3 and the same
[Multicall4V1 fixture](../../README.md#prepare-pinned-fixtures) as the code generation tests. It uses local REVM only.

Each generated campaign starts with a fixed seed and 20 cases. Set
`MUL_M16_SEED` to a decimal u64 and `MUL_M16_CASES` to 1–4096 to vary the run.
For example, run `MUL_M16_SEED=42 MUL_M16_CASES=100 cargo test --test m16`.
Proptest gets up to 48 shrink iterations. On failure, the runner writes the
reduced concrete case, seed and campaign to `tests/m16/regressions/`. The next
suite run replays every saved JSON case independently of generator changes.
Fixed cases live directly in the test sources.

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

Each generated case runs in a child process with a 10-second timeout. Unix
children have CPU, core dump, open-file and file-size limits. Linux also caps
address space at 512 MiB and stack at 8 MiB. macOS checks the inherited stack
and reports peak RSS above 256 MiB after exit. This RSS check cannot enforce
a hard memory ceiling. Other platforms use the timeout only.

CLI cases run in a temporary import root with synthetic dependencies and an
existing output sentinel. Invalid fixtures require ordinary diagnostics and
unchanged output. Arbitrary bytes and token streams may also be valid programs.
Only inputs with explicit expected results are executed. Deep valid fixtures
allow a resource diagnostic or the correct output. A panic, signal, timeout,
or VM halt fails the case.
