# Mul

Mul compiles typed programs into bytecode for [Multicall4V1](https://github.com/Juglipaff/multicall4). A program can read balances, call contracts, decode replies, branch on results and revert a whole batch. The `mulc` CLI writes a binary file. Execution happens when a Multicall4V1 interpreter receives that file's contents.

[Language reference](LANGUAGE.md) · [Examples](examples/) · [Local tests](#local-tests) · [Benchmarks](benches/performance/README.md) · [Report a security issue](SECURITY.md)

## Install and compile

Use a recent stable Rust toolchain with Cargo and Rust 2024 support. Run these commands from the Mul checkout. Compiling programs requires only the Rust toolchain and the dependencies in `Cargo.lock`.

```sh
cargo install --locked --path .
mulc --help
mulc examples/answer.mul answer.bin
```

If your shell cannot find `mulc`, add Cargo's binary directory (usually `$HOME/.cargo/bin`) to `PATH`. To work directly from the checkout without installing, run:

```sh
cargo run --locked -- examples/answer.mul answer.bin
```

[answer.mul](examples/answer.mul) contains `halt 42;`. Compiling it produces a 51-byte V1 program. Executing it returns 42 as a 32-byte big-endian integer. To inspect the compiled bytes, compare `od -An -v -tx1 answer.bin` with the [hex snapshot](tests/snapshots/answer.hex).

## CLI

```text
mulc [OPTIONS] <INPUT> <OUTPUT>
```

Supply one UTF-8 source file and a binary destination in an existing directory. Relative command-line paths start at the working directory. Each import resolves from the file containing it. Use `--` before positional paths that start with a dash.

```sh
mulc --import-root examples examples/checked_add.mul checked_add.bin
mulc --import-root examples --max-source-files 4 --max-source-bytes 65536 \
  examples/transfer.mul transfer.bin
```

| Option | Effect |
| --- | --- |
| `--import-root DIR` | Confines the entry file and all imported sources and ABIs to regular files under DIR. The destination remains independent. |
| `--max-source-bytes N` | Caps total input bytes, including the entry and imported files. Defaults to 16 MiB with an import root. |
| `--max-source-files N` | Caps total input files, including the entry. Defaults to 1,024 with an import root. |
| `-h`, `--help` | Prints usage and exits. |

Without an import root, parent-directory imports can leave the entry directory and both input budgets default to unlimited. Each budget can be set independently. For untrusted input, choose a dedicated source directory, set an import root and control the output path separately. These options do not bound CPU time or process memory.

Exit status is **0** on success, **1** on compilation or file errors and **2** on invalid arguments. Diagnostics go to stderr. The compiler rejects destinations that alias inputs and stages output in the destination directory. A failed compilation leaves an existing binary in place. Check the exit status before using it.

## Write a program

[checked_add.mul](examples/checked_add.mul) imports [a math module](examples/lib/math.mul) and checks unsigned addition near the 256-bit limit.

```mul
import math from "lib/math.mul";

uint maximum = ~0;
halt math.safeAdd(maximum - 10, callvalue());
```

The module exports `safeAdd`. A call value of 10 wei yields the largest unsigned word. A value of 11 wei wraps the sum and the helper reverts with `"add"`. Plain integer addition wraps, so the helper checks the result explicitly.

[transfer.mul](examples/transfer.mul) imports a [JSON ABI array](examples/abi/ERC20.json). Use the function's input signature to select an overload. Calling `.encode` produces the selector and arguments. The separate `call` operation returns a success flag and reply bytes. Check the flag before decoding a reply.

## Execute and interpret results

1. Read the binary file as bytes. Pass those bytes as the sole argument to `multicall(bytes)` on Multicall4V1. Let your ABI client add the outer selector, offset, length and padding. The file itself contains raw V1 instructions.
2. For a read-only simulation, use `eth_call` with the desired sender and value. `caller()` sees the immediate caller, `self()` sees the interpreter and `callvalue()` reads the attached wei. A transaction transfers real value and can change contract state.
3. On success, decode the outer Solidity `bytes` result once. Interpret the payload using the Mul type passed to `halt`. On failure, inspect the revert data directly. A failed inner `call` returns `false` and its data to Mul. The program chooses whether to continue or revert.

| Program exit | Payload in hex |
| --- | --- |
| `halt;` | Empty |
| `halt true;` | `01` |
| `halt "Mul";` | `030000004d756c` |
| `revert "stop";` | `0400000073746f70` |

Mul `bytes` carry a four-byte little-endian length on exit. For `halt (uint256).encode(42);`, remove the Mul length prefix before ABI-decoding the enclosed word. See [value encoding](LANGUAGE.md#22-serialized-value-width) and [ABI methods](LANGUAGE.md#74-methods-on-abi-receivers).

## Example guide

The examples use `callvalue()` as a numeric input. Test them locally. In particular, [transfer](examples/transfer.mul) and [atomic](examples/atomic.mul) use fixture addresses for an echo contract, a counter and a reverting contract. Those addresses have no guaranteed behavior on another network.

| Example | Expected behavior |
| --- | --- |
| [empty](examples/empty.mul), [answer](examples/answer.mul), [hello](examples/hello.mul), [rejected](examples/rejected.mul) | Empty success, integer 42, UTF-8 greeting and explicit revert |
| [value](examples/value.mul), [sender](examples/sender.mul), [chain_id](examples/chain_id.mul) | Return the attached wei, immediate caller and chain ID respectively |
| [affine](examples/affine.mul) | Compute `3 * value + 7` with 256-bit arithmetic |
| [fibonacci](examples/fibonacci.mul), [factorial](examples/factorial.mul) | Iterate for inputs 0–30 or recurse for 0–20 respectively. Larger inputs revert with `"range"`. |
| [hash_suffix](examples/hash_suffix.mul) | Hash the last `value % 33` bytes of the 32-byte input word |
| [checked_add](examples/checked_add.mul) | Import checked arithmetic and revert on overflow |
| [orders](examples/orders.mul) | ABI-encode up to eight orders with variable-length memos |
| [transfer](examples/transfer.mul) | Send ERC-20 transfer calldata to the echo fixture with zero forwarded wei and return the echoed bytes |
| [atomic](examples/atomic.mul) | Split an even payment between two counter calls. An odd payment reverts and rolls back the first call. |

## Rust API

Use `mulc::compile` for self-contained UTF-8 source. It returns bytecode in memory and has no filesystem import resolver. Use `compile_to_file` for a source tree or `SourcePolicy::compile_to_file` to apply the CLI input restrictions.

```rust
use std::path::Path;

fn main() -> anyhow::Result<()> {
    let program = mulc::compile("halt 42;")?;
    assert!(!program.is_empty());

    let policy = mulc::SourcePolicy {
        import_root: Some("examples".into()),
        ..Default::default()
    };
    policy.compile_to_file(Path::new("examples/checked_add.mul"), Path::new("checked_add.bin"))
}
```

## Local tests

For a compiler-only smoke test, run `cargo test --locked --test cli`. For the full suite, use Linux or macOS with Python 3.9+ (including `resource`), Node.js and Foundry's `anvil` on `PATH`. Allow loopback connections for local chain tests. No account, RPC provider, sibling checkout or global Solidity compiler is required.

### Prepare pinned fixtures

Run from the Mul checkout in the same shell you will use for Cargo.

```sh
MUL_MULTICALL4_ROOT="$(python3 scripts/setup-fixtures.py)" && export MUL_MULTICALL4_ROOT
```

Continue only if setup succeeds. The [setup script](scripts/setup-fixtures.py) prints the absolute fixture path on stdout and sends progress to stderr. It downloads Multicall4 1.0.1, OpenZeppelin Contracts 5.6.1 and solc-js 0.8.36 from the npm registry. It checks each archive against the SHA-512 digest in [fixtures.lock.json](scripts/fixtures.lock.json) before extracting the required files. No package installation scripts run.

The runtime builder compiles the interpreter for Prague with optimization disabled. Local chain tests and benchmarks compile their own Cancun fixtures with optimization enabled. Generated files and cached archives stay under `target/mul-fixtures/`. Repeated setup reuses the archives and checks the existing fixture tree against the newly built contents. A different dependency set or runtime produces a separate directory.

After the initial download, use `python3 scripts/setup-fixtures.py --offline` to rebuild from cached archives. This option covers Solidity fixtures only. Cargo still needs its own dependencies. A missing or corrupt archive requires an online setup run.

### Use an existing checkout

To test local Multicall4 edits, set `MUL_MULTICALL4_ROOT` to the absolute checkout path instead. Unset it to use the default sibling directory `../multicall4` relative to Mul. Explicit paths take precedence even when incomplete. The setup script always creates an isolated tree and leaves your checkout alone.

| Consumer | Required files |
| --- | --- |
| REVM execution tests | `out/Multicall4V1.sol/Multicall4V1.json` with nonempty `deployedBytecode.object` |
| Solidity fixture compilation | `soljson-v0.8.36+commit.8a079791.js`, `src/Multicall4V1.sol` and `lib/openzeppelin-contracts/contracts/` |
| Local chain tests | Solidity fixtures and `anvil` on `PATH` |

### Run tests and benchmarks

```sh
cargo test --locked --test examples
cargo test --locked --no-fail-fast
cargo bench --locked --bench performance > performance.json
```

The [example tests](tests/examples.rs) compare CLI and library output with [bytecode snapshots](tests/snapshots/), then check behavior against independent expectations. The [differential tests](tests/README.md) support seeded replay. The [benchmark](benches/performance/README.md) compares Mul, handwritten V1 and Solidity in local REVM and writes a JSON report to stdout.

## Continuous integration

[Mul CI](.github/workflows/ci.yml) runs on pull requests and manual dispatch. It installs the CLI, checks the quick-start snapshot, reproduces fixtures offline and runs the full test suite, including gas regression checks.

Pushes to `main` run [Release Please](.github/workflows/release-please.yml). It collects releasable changes in a release PR. A maintainer can approve the [workflow runs for automated PRs](https://docs.github.com/en/actions/how-tos/write-workflows/choose-when-workflows-run/trigger-a-workflow) in the PR merge box.

Merging the release PR creates a version tag and GitHub Release. CI checks out that tag and runs the full suite, benchmark comparisons and [extended differential fuzzing](.github/workflows/fuzz.yml). The workflow attaches the Linux x86-64 CLI archive to the release only after all checks pass.
