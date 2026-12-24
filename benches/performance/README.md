# Performance baseline

Run from Mul after [preparing the pinned fixtures](../../README.md#prepare-pinned-fixtures) and exporting `MUL_MULTICALL4_ROOT`. The benchmark uses Cargo, Node.js, the Solidity 0.8.36 bundle, Multicall4 sources and OpenZeppelin Contracts. All execution stays inside local REVM. No RPC, signing key, network deployment, Anvil process, or prebuilt contract artifact is needed.

```sh
cargo bench --bench performance > performance.json
MUL_BENCH_FILTER=swap cargo bench --bench performance
MUL_BENCH_FILTER=array cargo bench --bench performance
```

The optional filter matches a case-sensitive substring of the case name. An empty selection fails. The table and largest transaction gas deltas go to stderr. Stdout gets one JSON report after all selected cases succeed. If using a shell wrapper that rewrites Cargo output, invoke Cargo directly or through `rtk proxy cargo`.

## Performance cliffs

Run the property tests and the reproducible benchmark with the same pinned fixtures.

```sh
cargo test --locked --release --test performance_cliffs
cargo bench --locked --bench performance_cliffs > cliffs.json
MUL_BENCH_FILTER=projection/edit_rows MUL_CLIFF_SEED=94 cargo bench --locked --bench performance_cliffs > replay.json
```

The benchmark uses seeds 17 and 94 by default. To replay a property failure, use the reported sweep name and seed (0 through 65535). Each seed selects input data, an additional size within the sweep range and a combination of local bindings and helper calls. The series also cover branch inversion, named guards, result temporaries and workload-specific rewrites. Runtime series keep both Mul and handwritten programs fixed while varying transaction values or contract replies. Generated series vary program structure or embedded data.

Each comparison checks outputs, reverts and observable effects on Prague and Cancun. Only Cancun supplies gas figures. The report scores execution gas and total transaction gas independently.

* `handwritten` means a Mul form exceeded 3× its matched handwritten V1 gas.
* `equivalent` means a Mul form exceeded 3× the fastest equivalent Mul form at that size. A standalone control with a separate handwritten baseline has its own budget and stays outside the dispatch comparison.
* `jump` flags a greater than 3× gas increase between neighboring sizes up to a doubling (including zero to one) when V1 stays within 3×. It also flags rising gas when the Mul to V1 ratio more than triples between samples.
* `acceleration` checks four sizes in a doubling sequence. Each positive gas increment must exceed 3× the previous increment twice in succession, while the matched reference does not show the same pattern. This can reveal repeated copying even when a large fixed cost hides the difference in totals.

Growth checks stop at invalid samples and changes between success and revert. Growth findings are diagnostic signals. Inspect the raw series before attributing a jump to the compiler.

Stdout receives JSON with the requested sizes, measured forms, gas, bytecode sizes and hashes, step counts, copy traffic and peak frame sizes. Each series lists `invalid` comparisons separately from `findings`. Invalid measurements never count as cheap programs. The benchmark exits unsuccessfully after printing the report if either list contains entries. Multiple findings can refer to one program.

## Comparison

Each input runs three times, once per implementation.

* **Mul** uses the public lexer, parser, semantic analyzer and typed emitter. ABI imports come from this run's fixture compilation.
* **Handwritten V1** uses independent bytecode recipes in `hand.rs` and `runtime_hand.rs`. The assembler emits V1 instructions directly and patches absolute jump destinations. It never calls Mul.
* **Solidity** calls one method of the shared Runner contract. Its public interface returns the same ABI-wrapped bytes as Multicall4V1. The native method dispatch and argument decoding are included.

The benchmark compiles both executors and local chain fixtures together with solc 0.8.36, Cancun, optimizer enabled, 200 runs. Both executor deployments use the same sender and nonce in separate snapshots. That gives downstream calls the same sender address and the same initial token balances. Each measured transaction starts from a fresh clone with a cold access set. The gas limit is 100 million for measurement headroom. This does not establish block inclusion on any particular chain.

Each case checks success or revert, complete canonical outer output against an independent expected value, and direct call count. The suite compares ordered downstream callers, targets, ETH values and calldata, emitted logs, changed storage slots and nonzero balances of touched accounts across all three runs. A wrong answer, unexpected revert, halt, or effect mismatch stops the run. The role of a balance query is the same whether Solidity used STATICCALL or V1 used CALL. Forwarded gas and call opcode are excluded from the equality check.

## Reading the results

| Field | Meaning |
|---|---|
| tx_gas | Net gas charged by REVM, including intrinsic gas and after refunds |
| execution_gas | Gross execution gas, calculated as tx_gas + refund − 21,000 − calldata_gas |
| calldata_gas | Cancun call transaction input cost, 4 per zero byte and 16 per nonzero byte |
| calldata_bytes | Entire transaction input, including selector, ABI headers and padding |
| program.bytes | Raw V1 payload length before ABI wrapping, absent for native Solidity |
| program.static_opcodes | Encoded V1 opcode histogram counting each instruction once and skipping inline PUSH contents |
| program.push_payload_bytes | Inline data carried by all V1 PUSH instructions |
| steps | Dynamic EVM instructions across all frames, including downstream contracts |
| peak_frame_bytes | Largest individual EVM frame memory observed at instruction boundaries |
| deployment | Shared executor deployment gas, initcode including constructor arguments, runtime size and hash |
| vs_hand, vs_solidity | Mul minus reference in absolute units, with ratios calculated as Mul divided by reference |
| mul_pairs, hand_pairs, solidity_pairs | Signed differences within each implementation when both cases are selected. `relative_to` names the control. |
| rankings | Descending absolute differences by metric and reference |

The native method and interpreter both reside in deployed code. Their shared deployment costs are reported separately from per-call costs. For a private executor used N times, add deployment gas divided by N to the average call cost. Fixture deployment, minting, compilation, host timing and JSON output are outside the transaction measurement. Gas and byte counts are deterministic for a fixed checkout and environment. No timing averages or gas regression thresholds are applied.

## Workloads and limits

* Empty return, identity, affine arithmetic, checked division and division by zero establish fixed and scalar costs. Matched affine variants expose locals, a function call, constant folding, a bytes round trip and unused functions.
* Loops, per-iteration function calls, recursion and Fibonacci use 0, 1, 4, 16 and 32 iterations. Handwritten V1 uses a loop for recursive summation. Solidity uses recursion for that case.
* Byte concatenation, array growth, indexed writes and literal arrays return digests so all elements affect the result. Indexed writes and literals specialize the initial array length to the case. Compare against the matching literal to estimate construction costs.
* Hashing, slicing and ABI tuple encoding use 0, 1, 31, 32, 33, 256, 1,024 and 4,096 input bytes. Mul and V1 carry input bytes in the program. Solidity receives them as calldata. The middle-slice V1 offsets are specialized to the input size.
* Repeated reads, transfers, a balance-dependent transfer and rollback use the OpenZeppelin-backed token fixture. V2 quotes feed swaps. V3 uses the original exact-input tuple. The local router exercises settlement and calldata, with fixture pricing.
* Dynamic batches use 1, 2, 4 and 8 orders. The handwritten recipe specializes tuple offsets to each batch size. All implementations read the current balance once per order and submit one batch.

## Runtime record comparisons

Use `MUL_BENCH_FILTER=decode/records/` to include both subjects and controls. Standalone costs live in `cases`. For incremental execution gas, read `mul_pairs["decode/records/validate/6/65"].delta.execution_gas`. The last two components are record count and maximum memo width in bytes.

* `decode/records` and `decode/packet` obtain runtime data through the identity precompile. Packets have two dynamic tails, an order array and a note. Compare validation with raw forwarding and re-encoding with validation. First, middle and last reads use matched scalar controls that validate the whole input and compute the selected value arithmetically. Mutation increments every amount and re-encodes the result. Its delta includes materialization, updates and encoding. `decode/reject` covers malformed offsets, dirty padding, truncation and trailing data.
* `pack` varies count, memo width, slice start, per-record trimming and amount seed through successive low bytes of the transaction value. Return, revert, digest and Book submission have prebuilt controls. The catalog includes stored and helper results, conditional insertion, fixed versus runtime widths, and Book rejection at the first, middle and last order. For construction and finalization, Mul executes three paths of one program with identical output. Compare `construct` with `literal` and `finalize` with `construct`. The standalone `return` case excludes path selection.
* `ragged` rotates a table of uneven memo sizes at runtime. Suffixes give row count and rotation. Return and digest each have a prebuilt control.

## Growth, mutation and retained memory

* `growth/<form>/<output>/<iterations>/<width>/<period>` appends an order and its memo every period, saving the array halfway through. Compare `length` with `return` for serialization cost. Helper, continue and post-insert edit cases use direct construction as the control. Echo variants call the identity precompile only for selected rows. Compare `echo_edited` with `echo` to keep the call trace identical.
* `records/<action>/<count>/<width>/<argument>` reads a canonical identity reply. Length and field iteration use validation controls. A single edit at the first, middle or last index uses a round trip as its control. Compare `repeat` with zero rounds at the same width for repeated writes with a retained snapshot. Compare `pop` with `slice` for removal, accumulation and refill.
* `scratch/<action>/<iterations>/<width>/<snapshot>` hashes temporary buffers while retaining two current rows, a snapshot and a separately modified record. The hash control keeps the initial records. Compare peak frame bytes across iteration counts at fixed width. The mutation delta includes the difference in serialized output.

Use `MUL_BENCH_FILTER=growth/` to include both output modes. The `growth_serialization` report subtracts length from return for each matching input. Each growth case includes `hand_runtime`, a V1 loop shared across counts, widths, periods and output modes for the same echo policy. It builds the memo stream and derives row metadata during output. Its delta includes that computation. The specialized `hand` length path sums runtime memo lengths and preserves echo calls without constructing rows. Its delta also includes construction. Mul and Solidity build records in both modes.

The original handwritten growth and scratch programs specialize iteration counts, selected indices and memo lengths. They unroll the work and carry the pool in the program. Solidity sizes the growth array from the selection period. The same reference implementations serve equivalent construction variants. Compare absolute costs alongside paired differences, especially for the scalar and fully serialized outputs.

Handwritten V1 specializes row counts, offsets, padding sizes and selected layout to each fixture. Its decoder checks the expected shape and canonical padding, and its encoder writes directly into the final buffer, so construction and finalization are fused. Solidity checks canonical input by decoding, encoding again and comparing hashes. Mul carries selectable frames in its program while Solidity receives selected input in calldata. Compare execution and transaction gas separately. Equivalent Mul source variants can share a single reference implementation.

Use paired deltas and scaling curves to prioritize follow-up work. A large gap on a large workload alone does not identify its cause. Handwritten recipes target the defined inputs and fixture return shapes. They are comparison baselines, not general-purpose production programs.
