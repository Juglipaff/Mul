# Handwritten Multicall4 V1 vs Mul

24 December 2026 UTC · [Method](benches/performance/README.md) · [Catalog](#catalog-changes) · [Performance sweeps](#performance-sweeps) · [Development](#generality) · [Held-out replay](#held-out-replay) · [Independent assessment](#independent-assessment)

**All 1,833 repository workloads passed both 3× gas limits.** This includes 1,069 catalog workloads, 507 development variants and 257 previously held-out variants. All 328 alternate comparisons against reusable V1 programs also passed. Those comparisons reuse catalog inputs.

**All 39 performance sweeps passed.** Across 6,393 comparisons, no program exceeded 3× its matched handwritten V1 cost or exhausted the 20,000,000 gas limit. The largest Mul transaction used 18,177,189 gas. All 4,889 release tests passed, including 55 [performance tests](tests/performance_cliffs.rs).

The [independent assessment](#independent-assessment) records 633 comparisons from 22 December. The current runs include the two [promoted bounds checks](#snapshot) from that assessment.

| Highest ratio | Workload | V1 gas | Mul gas | Mul / V1 |
| --- | --- | ---: | ---: | ---: |
| Catalog · execution | `pack/variable/8/0` | 169,016 | 505,326 | 2.990× |
| Catalog · transaction | `decode/packet/forward/0/0` | 29,344 | 87,314 | 2.976× |
| Runtime V1 · execution | `growth/echo/length/64/129/1` | 2,995,452 | 2,624,455 | 0.876× |
| Runtime V1 · transaction | `growth/echo/length/64/129/1` | 3,046,856 | 2,675,183 | 0.878× |
| Development candidate · execution | `reduction/temporary/2/0/11` | 31,618 | 85,812 | 2.714× |
| Development candidate · transaction | `reduction/temporary/2/0/11` | 55,554 | 115,596 | 2.081× |
| Development control · execution | `reduction/ascending/2/0/11` | 31,618 | 85,812 | 2.714× |
| Development control · transaction | `staged/EarlyExit/9/65/3/5/native` | 906,438 | 1,983,445 | 2.188× |
| Held-out candidate · execution | `reduction/helper/3/0/29` | 34,182 | 88,330 | 2.584× |
| Held-out candidate · transaction | `reduction/helper/3/0/29` | 58,294 | 118,150 | 2.027× |
| Held-out control · execution | `reduction/helper/3/0/29` | 34,182 | 93,090 | 2.723× |
| Held-out control · transaction | `staged/Helper/11/97/11/13/native` | 1,087,410 | 2,389,948 | 2.198× |

## Catalog changes

Compared with 22 December, gas figures changed for 28 catalog workloads, 53 development workloads and 13 held-out workloads. The other 1,739 workloads and all 328 alternate comparisons retained their previous gas figures. All 28 changed catalog programs used less gas on both metrics.

Packing changed on both sides of the comparison. The handwritten program now calculates several offsets together. Across the 86 changed candidate and control rows in the two packing tables, Mul used less transaction gas in 28, the same in 30 and more in 28. The largest increase was 16,928 gas for three-row batches. The largest saving was 3,366,556 gas for an eleven-row nested batch returned as a hash.

| Workload group | Cases | Above 3× | Prior peak exec | Current peak exec | Prior peak tx | Current peak tx |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| [Hashing](#hashing) | 54 | 0 | 1.398× | 1.398× | 1.096× | 1.096× |
| [Arithmetic and control flow](#arithmetic-and-control-flow) | 195 | 0 | 2.511× | 2.511× | 2.224× | 2.224× |
| [Calls and responses](#calls-and-responses) | 120 | 0 | 2.611× | 2.574× | 2.297× | 2.297× |
| [ABI and byte buffers](#abi-and-byte-buffers) | 490 | 0 | 2.990× | 2.990× | 2.976× | 2.976× |
| [Arrays and memory](#arrays-and-memory) | 210 | 0 | 2.974× | 2.974× | 2.608× | 2.608× |

Some decoding workloads send known bytes to the identity precompile at `0x04`. Mul can validate those bytes at compile time. It still calls the precompile and checks success. [Contract reply measurements](#contract-replies) separate these cases from replies that need runtime validation.

| Mul vs earlier Mul measurements | Lower | Equal | Higher |
| --- | ---: | ---: | ---: |
| Execution gas vs [standard reference](tests/fixtures/performance_reference.txt) | 436 | 36 | 0 |
| Transaction gas vs standard reference | 436 | 36 | 0 |
| Program size vs [original baseline](tests/fixtures/benchmark_baseline.txt) | 87 | 1 | 0 |
| Peak frame memory vs original baseline | 87 | 1 | 0 |

The standard reference covers 472 workloads and the original baseline covers 88. The [catalog validator](scripts/validate-benchmarks.py) checks 472 standard cases and 597 paired comparisons.

## Reading the tables

**Below 1× means Mul uses less gas.** Limits use exact counts. Peaks show three decimal places and individual rows show two. The execution and transaction peaks can come from different programs.

| Comparison | Mul lower | Equal | Mul higher |
| --- | ---: | ---: | ---: |
| Catalog · execution | 413 | 34 | 622 |
| Catalog · transaction | 381 | 32 | 656 |
| Runtime V1 · execution | 328 | 0 | 0 |
| Runtime V1 · transaction | 328 | 0 | 0 |
| Development candidate · execution | 242 | 18 | 247 |
| Development candidate · transaction | 235 | 14 | 258 |
| Development control · execution | 272 | 37 | 198 |
| Development control · transaction | 280 | 33 | 194 |
| Held-out candidate · execution | 132 | 2 | 123 |
| Held-out candidate · transaction | 126 | 0 | 131 |
| Held-out control · execution | 144 | 15 | 98 |
| Held-out control · transaction | 153 | 12 | 92 |

**Exec** excludes transaction base and calldata costs and adds back refunds. **Tx** includes base gas, calldata and refunds. Gas comes from fresh local REVM snapshots under Cancun. The Solidity fixtures use 0.8.36 with 200 optimizer runs. Behavior checks also run under Prague.

The catalog compares each Mul program with its default handwritten V1 reference. For the 597 paired cases it shows the Mul candidate’s standalone cost. Some V1 programs specialize counts, lengths or layouts. The runtime comparison repeats 328 cases against reusable V1 programs. These counts give each workload equal weight.

The [generality suite](benches/performance/generality.rs) measures a candidate and an equivalent control. Both have to satisfy each gas limit against matched handwritten code. For staged workloads the candidate includes dispatch and the control runs standalone. They have separate V1 references. Other pairs share a reference. Limits apply to whole programs before subtracting any stage costs.

- [Hashing](#hashing) (54)
- [Arithmetic and control flow](#arithmetic-and-control-flow) (195)
- [Calls and responses](#calls-and-responses) (120)
- [ABI and byte buffers](#abi-and-byte-buffers) (490)
- [Arrays and memory](#arrays-and-memory) (210)
- [Runtime V1](#runtime-v1) (328 alternate comparisons)
- [Development](#generality) (507)
- [Held-out replay](#held-out-replay) (257)
- [Performance sweeps](#performance-sweeps) (39 sweeps, 6,393 comparisons)
- [Independent assessment](#independent-assessment) (22 December, separate probes)

## Hashing

`hashBlob/N` embeds N bytes in each program. The runtime workloads select a prefix from a 512-byte pool using the transaction value. `digest/wrap` returns a length-prefixed digest like `hashBlob`. `digest/hash_only` returns a raw word. `chunks` joins two slices and `nested` slices twice. Invalid inputs measure reverts.

| Benchmark | V1 exec | Mul exec | Mul / V1 | V1 tx | Mul tx | Mul / V1 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `digest/chunks/0/0` | 24,857 | 18,081 | 0.73× | 56,181 | 48,981 | 0.87× |
| `digest/chunks/1/0` | 24,909 | 18,087 | 0.73× | 56,233 | 48,987 | 0.87× |
| `digest/chunks/1/1` | 24,909 | 18,087 | 0.73× | 56,233 | 48,987 | 0.87× |
| `digest/chunks/31/0` | 24,909 | 18,087 | 0.73× | 56,233 | 48,987 | 0.87× |
| `digest/chunks/31/15` | 24,912 | 18,087 | 0.73× | 56,236 | 48,987 | 0.87× |
| `digest/chunks/31/31` | 24,909 | 18,087 | 0.73× | 56,233 | 48,987 | 0.87× |
| `digest/chunks/32/0` | 24,909 | 18,087 | 0.73× | 56,233 | 48,987 | 0.87× |
| `digest/chunks/32/16` | 24,912 | 18,087 | 0.73× | 56,236 | 48,987 | 0.87× |
| `digest/chunks/32/32` | 24,909 | 18,087 | 0.73× | 56,233 | 48,987 | 0.87× |
| `digest/chunks/33/0` | 24,961 | 18,093 | 0.72× | 56,285 | 48,993 | 0.87× |
| `digest/chunks/33/16` | 24,961 | 18,093 | 0.72× | 56,285 | 48,993 | 0.87× |
| `digest/chunks/33/33` | 24,961 | 18,093 | 0.72× | 56,285 | 48,993 | 0.87× |
| `digest/chunks/128/0` | 24,985 | 18,105 | 0.72× | 56,309 | 49,005 | 0.87× |
| `digest/chunks/128/64` | 25,065 | 18,105 | 0.72× | 56,389 | 49,005 | 0.87× |
| `digest/chunks/128/128` | 24,985 | 18,105 | 0.72× | 56,309 | 49,005 | 0.87× |
| `digest/chunks/256/0` | 25,034 | 18,129 | 0.72× | 56,358 | 49,029 | 0.87× |
| `digest/chunks/256/128` | 25,114 | 18,129 | 0.72× | 56,438 | 49,029 | 0.87× |
| `digest/chunks/256/256` | 25,034 | 18,129 | 0.72× | 56,358 | 49,029 | 0.87× |
| `digest/chunks/512/0` | 25,131 | 18,177 | 0.72× | 56,455 | 49,077 | 0.87× |
| `digest/chunks/512/256` | 25,211 | 18,177 | 0.72× | 56,535 | 49,077 | 0.87× |
| `digest/chunks/512/512` | 25,131 | 18,177 | 0.72× | 56,455 | 49,077 | 0.87× |
| `digest/hash_only/0` | 8,320 | 11,630 | 1.40× | 38,432 | 42,130 | 1.10× |
| `digest/hash_only/1` | 8,326 | 11,636 | 1.40× | 38,438 | 42,136 | 1.10× |
| `digest/hash_only/31` | 8,326 | 11,636 | 1.40× | 38,438 | 42,136 | 1.10× |
| `digest/hash_only/32` | 8,326 | 11,636 | 1.40× | 38,438 | 42,136 | 1.10× |
| `digest/hash_only/33` | 8,332 | 11,642 | 1.40× | 38,444 | 42,142 | 1.10× |
| `digest/hash_only/128` | 8,344 | 11,654 | 1.40× | 38,456 | 42,154 | 1.10× |
| `digest/hash_only/256` | 8,368 | 11,678 | 1.40× | 38,480 | 42,178 | 1.10× |
| `digest/hash_only/512` | 8,416 | 11,726 | 1.39× | 38,528 | 42,226 | 1.10× |
| `digest/nested/0` | 10,521 | 9,702 | 0.92× | 40,869 | 39,954 | 0.98× |
| `digest/nested/1` | 10,527 | 9,708 | 0.92× | 40,875 | 39,960 | 0.98× |
| `digest/nested/31` | 10,527 | 9,708 | 0.92× | 40,875 | 39,960 | 0.98× |
| `digest/nested/32` | 10,527 | 9,708 | 0.92× | 40,875 | 39,960 | 0.98× |
| `digest/nested/33` | 10,533 | 9,714 | 0.92× | 40,881 | 39,966 | 0.98× |
| `digest/nested/128` | 10,545 | 9,726 | 0.92× | 40,893 | 39,978 | 0.98× |
| `digest/nested/505` | 10,617 | 9,798 | 0.92× | 40,965 | 40,050 | 0.98× |
| `digest/nested/506` | 6,464 | 6,464 | 1.00× | 36,812 | 36,716 | 1.00× |
| `digest/nested/513` | 6,464 | 6,464 | 1.00× | 36,812 | 36,716 | 1.00× |
| `digest/wrap/0` | 8,727 | 11,646 | 1.33× | 38,863 | 42,158 | 1.08× |
| `digest/wrap/1` | 8,733 | 11,652 | 1.33× | 38,869 | 42,164 | 1.08× |
| `digest/wrap/31` | 8,733 | 11,652 | 1.33× | 38,869 | 42,164 | 1.08× |
| `digest/wrap/32` | 8,733 | 11,652 | 1.33× | 38,869 | 42,164 | 1.08× |
| `digest/wrap/33` | 8,739 | 11,658 | 1.33× | 38,875 | 42,170 | 1.08× |
| `digest/wrap/128` | 8,751 | 11,670 | 1.33× | 38,887 | 42,182 | 1.08× |
| `digest/wrap/256` | 8,775 | 11,694 | 1.33× | 38,911 | 42,206 | 1.08× |
| `digest/wrap/512` | 8,823 | 11,742 | 1.33× | 38,959 | 42,254 | 1.08× |
| `hashBlob/0` | 4,435 | 2,082 | 0.47× | 26,119 | 24,114 | 0.92× |
| `hashBlob/1` | 4,404 | 2,082 | 0.47× | 26,136 | 24,114 | 0.92× |
| `hashBlob/31` | 4,447 | 2,082 | 0.47× | 26,667 | 24,126 | 0.90× |
| `hashBlob/32` | 4,447 | 2,082 | 0.47× | 26,679 | 24,126 | 0.90× |
| `hashBlob/33` | 4,416 | 2,082 | 0.47× | 26,660 | 24,126 | 0.90× |
| `hashBlob/256` | 4,532 | 2,082 | 0.46× | 30,348 | 24,126 | 0.79× |
| `hashBlob/1024` | 4,823 | 2,082 | 0.43× | 42,891 | 24,126 | 0.56× |
| `hashBlob/4096` | 6,010 | 2,082 | 0.35× | 93,086 | 24,126 | 0.26× |

## Arithmetic and control flow

| Benchmark | V1 exec | Mul exec | Mul / V1 | V1 tx | Mul tx | Mul / V1 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `affine` | 6,296 | 6,296 | 1.00× | 28,144 | 28,144 | 1.00× |
| `affine_folded` | 6,296 | 6,296 | 1.00× | 28,144 | 28,144 | 1.00× |
| `affine_function` | 6,296 | 6,296 | 1.00× | 28,144 | 28,144 | 1.00× |
| `affine_guarded` | 6,296 | 6,296 | 1.00× | 28,144 | 28,144 | 1.00× |
| `affine_locals` | 6,296 | 6,296 | 1.00× | 28,144 | 28,144 | 1.00× |
| `checked_input/discarded/0` | 49,591 | 76,844 | 1.55× | 73,851 | 106,828 | 1.45× |
| `checked_input/discarded/1` | 46,164 | 53,617 | 1.16× | 70,424 | 83,601 | 1.19× |
| `checked_input/discarded/2` | 49,591 | 76,844 | 1.55× | 73,851 | 106,828 | 1.45× |
| `checked_input/discarded/20` | 49,591 | 76,844 | 1.55× | 73,851 | 106,828 | 1.45× |
| `checked_input/discarded/31` | 49,591 | 76,844 | 1.55× | 73,851 | 106,828 | 1.45× |
| `checked_input/discarded/32` | 54,543 | 95,375 | 1.75× | 78,803 | 125,359 | 1.59× |
| `checked_input/discarded/33` | 49,591 | 76,844 | 1.55× | 73,851 | 106,828 | 1.45× |
| `checked_input/discarded/34` | 49,591 | 64,151 | 1.29× | 73,851 | 94,135 | 1.27× |
| `checked_input/revalidated/0` | 49,591 | 115,652 | 2.33× | 73,851 | 149,416 | 2.02× |
| `checked_input/revalidated/1` | 46,164 | 53,629 | 1.16× | 70,424 | 87,393 | 1.24× |
| `checked_input/revalidated/2` | 49,591 | 115,652 | 2.33× | 73,851 | 149,416 | 2.02× |
| `checked_input/revalidated/20` | 49,591 | 115,652 | 2.33× | 73,851 | 149,416 | 2.02× |
| `checked_input/revalidated/31` | 49,591 | 115,652 | 2.33× | 73,851 | 149,416 | 2.02× |
| `checked_input/revalidated/32` | 54,543 | 136,948 | 2.51× | 78,803 | 170,712 | 2.17× |
| `checked_input/revalidated/33` | 49,591 | 115,652 | 2.33× | 73,851 | 149,416 | 2.02× |
| `checked_input/revalidated/34` | 49,591 | 81,102 | 1.64× | 73,851 | 114,866 | 1.56× |
| `checked_input/staged/0` | 49,591 | 76,844 | 1.55× | 73,851 | 107,300 | 1.45× |
| `checked_input/staged/1` | 46,164 | 53,617 | 1.16× | 70,424 | 84,073 | 1.19× |
| `checked_input/staged/2` | 49,591 | 76,844 | 1.55× | 73,851 | 107,300 | 1.45× |
| `checked_input/staged/20` | 49,591 | 76,844 | 1.55× | 73,851 | 107,300 | 1.45× |
| `checked_input/staged/31` | 49,591 | 76,844 | 1.55× | 73,851 | 107,300 | 1.45× |
| `checked_input/staged/32` | 54,543 | 100,290 | 1.84× | 78,803 | 130,746 | 1.66× |
| `checked_input/staged/33` | 49,591 | 76,844 | 1.55× | 73,851 | 107,300 | 1.45× |
| `checked_input/staged/34` | 49,591 | 64,151 | 1.29× | 73,851 | 94,607 | 1.28× |
| `discard/branch/0` | 2,704 | 2,704 | 1.00× | 24,224 | 24,224 | 1.00× |
| `discard/branch/1` | 2,704 | 2,704 | 1.00× | 24,224 | 24,224 | 1.00× |
| `discard/branch/16` | 2,704 | 2,704 | 1.00× | 24,224 | 24,224 | 1.00× |
| `discard/branch/42` | 2,704 | 2,704 | 1.00× | 24,224 | 24,224 | 1.00× |
| `discard/branch/64` | 2,704 | 2,704 | 1.00× | 24,224 | 24,224 | 1.00× |
| `discard/counted/0` | 2,704 | 2,704 | 1.00× | 24,224 | 24,224 | 1.00× |
| `discard/counted/1` | 2,704 | 2,704 | 1.00× | 24,224 | 24,224 | 1.00× |
| `discard/counted/16` | 2,704 | 2,704 | 1.00× | 24,224 | 24,224 | 1.00× |
| `discard/counted/42` | 2,704 | 2,704 | 1.00× | 24,224 | 24,224 | 1.00× |
| `discard/counted/64` | 2,704 | 2,704 | 1.00× | 24,224 | 24,224 | 1.00× |
| `divide` | 8,459 | 8,315 | 0.98× | 30,507 | 30,387 | 1.00× |
| `divide_zero` | 6,588 | 6,473 | 0.98× | 28,636 | 28,545 | 1.00× |
| `empty` | 1,624 | 1,624 | 1.00× | 23,120 | 23,120 | 1.00× |
| `fibonacci/0` | 7,608 | 16,558 | 2.18× | 30,572 | 41,506 | 1.36× |
| `fibonacci/1` | 20,275 | 31,031 | 1.53× | 43,239 | 55,979 | 1.29× |
| `fibonacci/4` | 58,276 | 73,973 | 1.27× | 81,240 | 98,921 | 1.22× |
| `fibonacci/16` | 210,280 | 245,741 | 1.17× | 233,244 | 270,689 | 1.16× |
| `fibonacci/32` | 412,952 | 474,765 | 1.15× | 435,916 | 499,713 | 1.15× |
| `half` | 46,476 | 68,997 | 1.48× | 70,132 | 95,593 | 1.36× |
| `helper/dynamic/10/1/0` | 44,614 | 79,515 | 1.78× | 77,150 | 115,487 | 1.50× |
| `helper/dynamic/10/1/65` | 44,614 | 79,653 | 1.79× | 77,150 | 115,625 | 1.50× |
| `helper/dynamic/10/1/512` | 44,614 | 79,734 | 1.79× | 77,150 | 115,706 | 1.50× |
| `helper/dynamic/10/2/0` | 79,514 | 117,075 | 1.47× | 112,782 | 155,031 | 1.37× |
| `helper/dynamic/10/2/65` | 79,514 | 117,213 | 1.47× | 112,782 | 155,169 | 1.38× |
| `helper/dynamic/10/2/512` | 79,514 | 117,294 | 1.48× | 112,782 | 155,250 | 1.38× |
| `helper/dynamic/10/4/0` | 149,314 | 206,337 | 1.38× | 184,046 | 249,441 | 1.36× |
| `helper/dynamic/10/4/65` | 149,314 | 206,475 | 1.38× | 184,046 | 249,579 | 1.36× |
| `helper/dynamic/10/4/512` | 149,314 | 206,556 | 1.38× | 184,046 | 249,660 | 1.36× |
| `helper/dynamic/11/1/0` | 47,178 | 83,271 | 1.77× | 79,914 | 119,467 | 1.49× |
| `helper/dynamic/11/1/65` | 47,178 | 83,409 | 1.77× | 79,914 | 119,605 | 1.50× |
| `helper/dynamic/11/1/512` | 47,178 | 83,490 | 1.77× | 79,914 | 119,686 | 1.50× |
| `helper/dynamic/11/2/0` | 84,642 | 134,015 | 1.58× | 118,110 | 173,163 | 1.47× |
| `helper/dynamic/11/2/65` | 84,642 | 134,153 | 1.58× | 118,110 | 173,301 | 1.47× |
| `helper/dynamic/11/2/512` | 84,642 | 134,234 | 1.59× | 118,110 | 173,382 | 1.47× |
| `helper/dynamic/11/4/0` | 159,570 | 226,075 | 1.42× | 194,374 | 270,255 | 1.39× |
| `helper/dynamic/11/4/65` | 159,570 | 226,213 | 1.42× | 194,374 | 270,393 | 1.39× |
| `helper/dynamic/11/4/512` | 159,570 | 226,294 | 1.42× | 194,374 | 270,474 | 1.39× |
| `helper/dynamic/12/1/0` | 49,742 | 87,027 | 1.75× | 82,550 | 123,447 | 1.50× |
| `helper/dynamic/12/1/65` | 49,742 | 87,165 | 1.75× | 82,550 | 123,585 | 1.50× |
| `helper/dynamic/12/1/512` | 49,742 | 87,246 | 1.75× | 82,550 | 123,666 | 1.50× |
| `helper/dynamic/12/2/0` | 89,770 | 215,719 | 2.40× | 123,310 | 259,543 | 2.10× |
| `helper/dynamic/12/2/65` | 89,770 | 215,857 | 2.40× | 123,310 | 259,681 | 2.11× |
| `helper/dynamic/12/2/512` | 89,770 | 215,938 | 2.41× | 123,310 | 259,762 | 2.11× |
| `helper/dynamic/12/4/0` | 169,826 | 373,951 | 2.20× | 204,830 | 423,039 | 2.07× |
| `helper/dynamic/12/4/65` | 169,826 | 374,089 | 2.20× | 204,830 | 423,177 | 2.07× |
| `helper/dynamic/12/4/512` | 169,826 | 374,170 | 2.20× | 204,830 | 423,258 | 2.07× |
| `helper/dynamic/21/1/0` | 72,818 | 130,259 | 1.79× | 106,914 | 169,183 | 1.58× |
| `helper/dynamic/21/1/65` | 72,818 | 130,397 | 1.79× | 106,914 | 169,321 | 1.58× |
| `helper/dynamic/21/1/512` | 72,818 | 130,478 | 1.79× | 106,914 | 169,402 | 1.58× |
| `helper/dynamic/21/2/0` | 135,922 | 283,327 | 2.08× | 170,622 | 328,911 | 1.93× |
| `helper/dynamic/21/2/65` | 135,922 | 283,465 | 2.09× | 170,622 | 329,049 | 1.93× |
| `helper/dynamic/21/2/512` | 135,922 | 283,546 | 2.09× | 170,622 | 329,130 | 1.93× |
| `helper/dynamic/21/4/0` | 262,130 | 509,167 | 1.94× | 298,294 | 560,015 | 1.88× |
| `helper/dynamic/21/4/65` | 262,130 | 509,305 | 1.94× | 298,294 | 560,153 | 1.88× |
| `helper/dynamic/21/4/512` | 262,130 | 509,386 | 1.94× | 298,294 | 560,234 | 1.88× |
| `helper/dynamic/22/1/0` | 75,382 | 163,689 | 2.17× | 109,550 | 206,033 | 1.88× |
| `helper/dynamic/22/1/65` | 75,382 | 163,827 | 2.17× | 109,550 | 206,171 | 1.88× |
| `helper/dynamic/22/1/512` | 75,382 | 163,908 | 2.17× | 109,550 | 206,252 | 1.88× |
| `helper/dynamic/22/2/0` | 141,050 | 290,839 | 2.06× | 175,950 | 336,519 | 1.91× |
| `helper/dynamic/22/2/65` | 141,050 | 290,977 | 2.06× | 175,950 | 336,657 | 1.91× |
| `helper/dynamic/22/2/512` | 141,050 | 291,058 | 2.06× | 175,950 | 336,738 | 1.91× |
| `helper/dynamic/22/4/0` | 272,386 | 524,191 | 1.92× | 308,750 | 575,263 | 1.86× |
| `helper/dynamic/22/4/65` | 272,386 | 524,329 | 1.92× | 308,750 | 575,401 | 1.86× |
| `helper/dynamic/22/4/512` | 272,386 | 524,410 | 1.93× | 308,750 | 575,482 | 1.86× |
| `helper/scalar/11/1` | 37,714 | 6,296 | 0.17× | 62,626 | 28,144 | 0.45× |
| `helper/scalar/11/2` | 65,976 | 6,296 | 0.10× | 91,384 | 28,144 | 0.31× |
| `helper/scalar/11/4` | 122,500 | 6,296 | 0.05× | 148,960 | 28,144 | 0.19× |
| `helper/scalar/12/1` | 39,477 | 6,296 | 0.16× | 64,553 | 28,144 | 0.44× |
| `helper/scalar/12/2` | 69,502 | 6,296 | 0.09× | 95,074 | 28,144 | 0.30× |
| `helper/scalar/12/4` | 129,552 | 6,296 | 0.05× | 156,176 | 28,144 | 0.18× |
| `helper/scalar/13/1` | 41,240 | 6,296 | 0.15× | 66,480 | 28,144 | 0.42× |
| `helper/scalar/13/2` | 73,028 | 6,296 | 0.09× | 98,764 | 28,144 | 0.28× |
| `helper/scalar/13/4` | 136,604 | 6,296 | 0.05× | 163,392 | 28,144 | 0.17× |
| `helper/scalar/19/1` | 51,818 | 6,296 | 0.12× | 78,170 | 28,144 | 0.36× |
| `helper/scalar/19/2` | 94,184 | 6,296 | 0.07× | 121,032 | 28,144 | 0.23× |
| `helper/scalar/19/4` | 178,916 | 6,296 | 0.04× | 206,816 | 28,144 | 0.14× |
| `helper/scalar/20/1` | 53,581 | 6,296 | 0.12× | 80,097 | 28,144 | 0.35× |
| `helper/scalar/20/2` | 97,710 | 6,296 | 0.06× | 124,722 | 28,144 | 0.23× |
| `helper/scalar/20/4` | 185,968 | 6,296 | 0.03× | 214,160 | 28,144 | 0.13× |
| `helper/scalar/21/1` | 55,344 | 6,296 | 0.11× | 82,024 | 28,144 | 0.34× |
| `helper/scalar/21/2` | 101,236 | 6,296 | 0.06× | 128,540 | 28,144 | 0.22× |
| `helper/scalar/21/4` | 193,020 | 6,296 | 0.03× | 221,376 | 28,144 | 0.13× |
| `identity` | 2,704 | 2,704 | 1.00× | 24,224 | 24,224 | 1.00× |
| `recursive/0` | 7,174 | 11,111 | 1.55× | 29,786 | 34,671 | 1.16× |
| `recursive/1` | 18,745 | 21,439 | 1.14× | 41,357 | 44,999 | 1.09× |
| `recursive/4` | 53,458 | 52,423 | 0.98× | 76,070 | 75,983 | 1.00× |
| `recursive/16` | 192,310 | 176,359 | 0.92× | 214,922 | 199,919 | 0.93× |
| `recursive/32` | 377,446 | 341,607 | 0.91× | 400,058 | 365,167 | 0.91× |
| `reduction/live_rotation/0/1` | 19,747 | 38,912 | 1.97× | 44,147 | 67,692 | 1.53× |
| `reduction/live_rotation/0/129` | 19,747 | 38,912 | 1.97× | 44,147 | 67,692 | 1.53× |
| `reduction/live_rotation/1/1` | 33,580 | 69,852 | 2.08× | 57,980 | 98,632 | 1.70× |
| `reduction/live_rotation/1/129` | 33,580 | 69,852 | 2.08× | 57,980 | 98,632 | 1.70× |
| `reduction/live_rotation/16/1` | 239,035 | 533,952 | 2.23× | 263,435 | 562,732 | 2.14× |
| `reduction/live_rotation/16/129` | 239,035 | 533,952 | 2.23× | 263,435 | 562,732 | 2.14× |
| `reduction/live_rotation/65/1` | 910,188 | 2,050,012 | 2.25× | 934,588 | 2,078,792 | 2.22× |
| `reduction/live_rotation/65/129` | 910,188 | 2,050,012 | 2.25× | 934,588 | 2,078,792 | 2.22× |
| `reduction/recursive/0` | 7,174 | 11,111 | 1.55× | 29,786 | 34,671 | 1.16× |
| `reduction/recursive/1` | 18,745 | 21,439 | 1.14× | 41,357 | 44,999 | 1.09× |
| `reduction/recursive/16` | 192,310 | 176,359 | 0.92× | 214,922 | 199,919 | 0.93× |
| `reduction/recursive/64` | 747,718 | 672,103 | 0.90× | 770,330 | 695,663 | 0.90× |
| `reduction/rotation/0` | 7,608 | 11,958 | 1.57× | 30,572 | 36,446 | 1.19× |
| `reduction/rotation/1` | 20,275 | 28,159 | 1.39× | 43,239 | 52,647 | 1.22× |
| `reduction/rotation/16` | 210,280 | 271,174 | 1.29× | 233,244 | 295,662 | 1.27× |
| `reduction/rotation/64` | 818,296 | 1,048,822 | 1.28× | 841,260 | 1,073,310 | 1.28× |
| `reduction/squares/0` | 12,001 | 17,466 | 1.46× | 35,873 | 46,998 | 1.31× |
| `reduction/squares/1` | 34,611 | 61,546 | 1.78× | 58,483 | 91,078 | 1.56× |
| `reduction/squares/16` | 372,471 | 61,546 | 0.17× | 396,343 | 91,078 | 0.23× |
| `reduction/squares/64` | 1,453,623 | 61,546 | 0.04× | 1,477,495 | 91,078 | 0.06× |
| `scalar_path/cast/0` | 6,296 | 6,296 | 1.00× | 28,144 | 28,144 | 1.00× |
| `scalar_path/cast/1` | 6,296 | 6,296 | 1.00× | 28,144 | 28,144 | 1.00× |
| `scalar_path/cast/17` | 6,296 | 6,296 | 1.00× | 28,144 | 28,144 | 1.00× |
| `scalar_path/cast/65535` | 6,296 | 6,296 | 1.00× | 28,144 | 28,144 | 1.00× |
| `scalar_path/reassign/0` | 6,296 | 6,296 | 1.00× | 28,144 | 28,144 | 1.00× |
| `scalar_path/reassign/1` | 6,296 | 6,296 | 1.00× | 28,144 | 28,144 | 1.00× |
| `scalar_path/reassign/17` | 6,296 | 6,296 | 1.00× | 28,144 | 28,144 | 1.00× |
| `scalar_path/reassign/65535` | 6,296 | 6,296 | 1.00× | 28,144 | 28,144 | 1.00× |
| `scalar_path/single_use/0` | 6,296 | 6,296 | 1.00× | 28,144 | 28,144 | 1.00× |
| `scalar_path/single_use/1` | 6,296 | 6,296 | 1.00× | 28,144 | 28,144 | 1.00× |
| `scalar_path/single_use/17` | 6,296 | 6,296 | 1.00× | 28,144 | 28,144 | 1.00× |
| `scalar_path/single_use/65535` | 6,296 | 6,296 | 1.00× | 28,144 | 28,144 | 1.00× |
| `sum_calls/0` | 7,174 | 16,592 | 2.31× | 29,786 | 41,400 | 1.39× |
| `sum_calls/1` | 18,745 | 31,005 | 1.65× | 41,357 | 55,813 | 1.35× |
| `sum_calls/4` | 53,458 | 59,895 | 1.12× | 76,070 | 84,703 | 1.11× |
| `sum_calls/16` | 192,310 | 175,455 | 0.91× | 214,922 | 200,263 | 0.93× |
| `sum_calls/32` | 377,446 | 329,535 | 0.87× | 400,058 | 354,343 | 0.89× |
| `sum/0` | 7,174 | 16,592 | 2.31× | 29,786 | 41,400 | 1.39× |
| `sum/1` | 18,745 | 31,005 | 1.65× | 41,357 | 55,813 | 1.35× |
| `sum/4` | 53,458 | 59,895 | 1.12× | 76,070 | 84,703 | 1.11× |
| `sum/16` | 192,310 | 175,455 | 0.91× | 214,922 | 200,263 | 0.93× |
| `sum/32` | 377,446 | 329,535 | 0.87× | 400,058 | 354,343 | 0.89× |
| `transfer_cost/constants/1/0` | 11,359 | 19,337 | 1.70× | 33,651 | 43,641 | 1.30× |
| `transfer_cost/constants/1/1` | 11,359 | 20,067 | 1.77× | 33,651 | 44,371 | 1.32× |
| `transfer_cost/constants/1/17` | 11,359 | 20,067 | 1.77× | 33,651 | 44,371 | 1.32× |
| `transfer_cost/constants/1/65535` | 11,359 | 20,067 | 1.77× | 33,651 | 44,371 | 1.32× |
| `transfer_cost/constants/4/0` | 11,359 | 19,337 | 1.70× | 33,651 | 43,641 | 1.30× |
| `transfer_cost/constants/4/1` | 11,359 | 20,067 | 1.77× | 33,651 | 44,371 | 1.32× |
| `transfer_cost/constants/4/17` | 11,359 | 20,067 | 1.77× | 33,651 | 44,371 | 1.32× |
| `transfer_cost/constants/4/65535` | 11,359 | 20,067 | 1.77× | 33,651 | 44,371 | 1.32× |
| `transfer_cost/constants/16/0` | 11,359 | 19,337 | 1.70× | 33,651 | 43,641 | 1.30× |
| `transfer_cost/constants/16/1` | 11,359 | 20,067 | 1.77× | 33,651 | 44,371 | 1.32× |
| `transfer_cost/constants/16/17` | 11,359 | 20,067 | 1.77× | 33,651 | 44,371 | 1.32× |
| `transfer_cost/constants/16/65535` | 11,359 | 20,067 | 1.77× | 33,651 | 44,371 | 1.32× |
| `transfer_cost/join/1/0` | 6,339 | 4,467 | 0.70× | 28,187 | 26,151 | 0.93× |
| `transfer_cost/join/1/1` | 6,339 | 4,467 | 0.70× | 28,187 | 26,151 | 0.93× |
| `transfer_cost/join/1/17` | 6,339 | 4,467 | 0.70× | 28,187 | 26,151 | 0.93× |
| `transfer_cost/join/1/65535` | 6,339 | 4,467 | 0.70× | 28,187 | 26,151 | 0.93× |
| `transfer_cost/join/4/0` | 6,339 | 4,467 | 0.70× | 28,187 | 26,151 | 0.93× |
| `transfer_cost/join/4/1` | 6,339 | 4,467 | 0.70× | 28,187 | 26,151 | 0.93× |
| `transfer_cost/join/4/17` | 6,339 | 4,467 | 0.70× | 28,187 | 26,151 | 0.93× |
| `transfer_cost/join/4/65535` | 6,339 | 4,467 | 0.70× | 28,187 | 26,151 | 0.93× |
| `transfer_cost/join/16/0` | 6,339 | 4,467 | 0.70× | 28,187 | 26,151 | 0.93× |
| `transfer_cost/join/16/1` | 6,339 | 4,467 | 0.70× | 28,187 | 26,151 | 0.93× |
| `transfer_cost/join/16/17` | 6,339 | 4,467 | 0.70× | 28,187 | 26,151 | 0.93× |
| `transfer_cost/join/16/65535` | 6,339 | 4,467 | 0.70× | 28,187 | 26,151 | 0.93× |
| `unused/1` | 6,296 | 6,296 | 1.00× | 28,144 | 28,144 | 1.00× |
| `unused/4` | 6,296 | 6,296 | 1.00× | 28,144 | 28,144 | 1.00× |
| `unused/16` | 6,296 | 6,296 | 1.00× | 28,144 | 28,144 | 1.00× |
| `validation/join/1/1` | 10,285 | 23,336 | 2.27× | 32,497 | 48,648 | 1.50× |
| `validation/join/1/2` | 10,285 | 22,606 | 2.20× | 32,497 | 47,918 | 1.47× |
| `validation/join/1/17` | 10,285 | 23,336 | 2.27× | 32,497 | 48,648 | 1.50× |
| `validation/join/4/1` | 10,285 | 23,747 | 2.31× | 32,497 | 49,083 | 1.51× |
| `validation/join/4/2` | 10,285 | 23,017 | 2.24× | 32,497 | 48,353 | 1.49× |
| `validation/join/4/17` | 10,285 | 23,747 | 2.31× | 32,497 | 49,083 | 1.51× |
| `validation/join/16/1` | 10,285 | 23,747 | 2.31× | 32,497 | 49,083 | 1.51× |
| `validation/join/16/2` | 10,285 | 23,017 | 2.24× | 32,497 | 48,353 | 1.49× |
| `validation/join/16/17` | 10,285 | 23,747 | 2.31× | 32,497 | 49,083 | 1.51× |

## Calls and responses

| Benchmark | V1 exec | Mul exec | Mul / V1 | V1 tx | Mul tx | Mul / V1 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `batch/1` | 111,856 | 190,073 | 1.70× | 135,944 | 222,913 | 1.64× |
| `batch/2` | 121,528 | 217,362 | 1.79× | 147,228 | 250,202 | 1.70× |
| `batch/4` | 140,872 | 271,943 | 1.93× | 169,808 | 304,783 | 1.79× |
| `batch/8` | 179,562 | 381,107 | 2.12× | 214,934 | 413,947 | 1.93× |
| `reads/1` | 27,537 | 49,409 | 1.79× | 50,989 | 75,901 | 1.49× |
| `reads/2` | 43,357 | 74,537 | 1.72× | 66,809 | 101,029 | 1.51× |
| `reads/4` | 74,997 | 124,793 | 1.66× | 98,449 | 151,285 | 1.54× |
| `reads/8` | 138,277 | 225,305 | 1.63× | 161,729 | 251,797 | 1.56× |
| `reads/16` | 264,837 | 426,329 | 1.61× | 288,289 | 452,821 | 1.57× |
| `response/boolean/0` | 16,405 | 22,157 | 1.35× | 39,817 | 46,953 | 1.18× |
| `response/boolean/1` | 16,405 | 22,157 | 1.35× | 39,817 | 46,953 | 1.18× |
| `response/boolean/2` | 14,273 | 17,978 | 1.26× | 37,685 | 42,774 | 1.14× |
| `response/forward/halt/0` | 70,732 | 179,364 | 2.54× | 104,680 | 226,908 | 2.17× |
| `response/forward/halt/1` | 70,750 | 179,382 | 2.54× | 104,698 | 226,926 | 2.17× |
| `response/forward/halt/31` | 70,805 | 179,524 | 2.54× | 104,753 | 227,068 | 2.17× |
| `response/forward/halt/32` | 70,805 | 179,484 | 2.53× | 104,753 | 227,028 | 2.17× |
| `response/forward/halt/33` | 70,823 | 179,502 | 2.53× | 104,771 | 227,046 | 2.17× |
| `response/forward/halt/128` | 70,906 | 179,723 | 2.53× | 104,854 | 227,267 | 2.17× |
| `response/forward/halt/256` | 71,040 | 179,884 | 2.53× | 104,988 | 227,428 | 2.17× |
| `response/forward/halt/512` | 71,311 | 180,208 | 2.53× | 105,259 | 227,752 | 2.16× |
| `response/forward/revert/0` | 70,349 | 178,978 | 2.54× | 104,297 | 226,522 | 2.17× |
| `response/forward/revert/1` | 70,364 | 178,996 | 2.54× | 104,312 | 226,540 | 2.17× |
| `response/forward/revert/31` | 70,407 | 179,122 | 2.54× | 104,355 | 226,666 | 2.17× |
| `response/forward/revert/32` | 70,407 | 179,082 | 2.54× | 104,355 | 226,626 | 2.17× |
| `response/forward/revert/33` | 70,422 | 179,100 | 2.54× | 104,370 | 226,644 | 2.17× |
| `response/forward/revert/128` | 70,462 | 179,275 | 2.54× | 104,410 | 226,819 | 2.17× |
| `response/forward/revert/256` | 70,534 | 179,373 | 2.54× | 104,482 | 226,917 | 2.17× |
| `response/forward/revert/512` | 70,679 | 179,569 | 2.54× | 104,627 | 227,113 | 2.17× |
| `response/metadata/0` | 41,148 | 102,054 | 2.48× | 74,460 | 142,958 | 1.92× |
| `response/metadata/1` | 41,157 | 102,066 | 2.48× | 74,469 | 142,970 | 1.92× |
| `response/metadata/31` | 41,157 | 102,066 | 2.48× | 74,469 | 142,970 | 1.92× |
| `response/metadata/32` | 41,157 | 102,066 | 2.48× | 74,469 | 142,970 | 1.92× |
| `response/metadata/33` | 41,209 | 102,078 | 2.48× | 74,521 | 142,982 | 1.92× |
| `response/metadata/128` | 41,193 | 102,106 | 2.48× | 74,505 | 143,010 | 1.92× |
| `response/metadata/256` | 41,242 | 102,166 | 2.48× | 74,554 | 143,070 | 1.92× |
| `response/metadata/512` | 41,339 | 102,288 | 2.47× | 74,651 | 143,192 | 1.92× |
| `response/probe/abi/false/0/0` | 49,059 | 114,913 | 2.34× | 75,075 | 148,893 | 1.98× |
| `response/probe/abi/false/0/128` | 49,163 | 115,057 | 2.34× | 75,179 | 149,037 | 1.98× |
| `response/probe/abi/false/31/0` | 49,105 | 114,959 | 2.34× | 75,133 | 148,951 | 1.98× |
| `response/probe/abi/false/31/128` | 49,169 | 115,063 | 2.34× | 75,197 | 149,055 | 1.98× |
| `response/probe/abi/false/32/0` | 57,121 | 130,073 | 2.28× | 83,149 | 164,065 | 1.97× |
| `response/probe/abi/false/32/128` | 57,183 | 130,175 | 2.28× | 83,211 | 164,167 | 1.97× |
| `response/probe/abi/false/33/0` | 49,111 | 114,965 | 2.34× | 75,139 | 148,957 | 1.98× |
| `response/probe/abi/false/33/128` | 49,175 | 115,069 | 2.34× | 75,203 | 149,061 | 1.98× |
| `response/probe/abi/false/512/0` | 49,321 | 115,175 | 2.34× | 75,373 | 149,167 | 1.98× |
| `response/probe/abi/false/512/128` | 49,413 | 115,307 | 2.33× | 75,465 | 149,299 | 1.98× |
| `response/probe/abi/true/0/0` | 49,059 | 114,913 | 2.34× | 75,075 | 148,893 | 1.98× |
| `response/probe/abi/true/0/128` | 49,163 | 115,057 | 2.34× | 75,179 | 149,037 | 1.98× |
| `response/probe/abi/true/31/0` | 49,105 | 114,959 | 2.34× | 75,133 | 148,951 | 1.98× |
| `response/probe/abi/true/31/128` | 49,169 | 115,063 | 2.34× | 75,197 | 149,055 | 1.98× |
| `response/probe/abi/true/32/0` | 57,121 | 130,073 | 2.28× | 83,149 | 164,065 | 1.97× |
| `response/probe/abi/true/32/128` | 57,183 | 130,175 | 2.28× | 83,211 | 164,167 | 1.97× |
| `response/probe/abi/true/33/0` | 49,111 | 114,965 | 2.34× | 75,139 | 148,957 | 1.98× |
| `response/probe/abi/true/33/128` | 49,175 | 115,069 | 2.34× | 75,203 | 149,061 | 1.98× |
| `response/probe/abi/true/512/0` | 49,321 | 115,175 | 2.34× | 75,373 | 149,167 | 1.98× |
| `response/probe/abi/true/512/128` | 49,413 | 115,307 | 2.33× | 75,465 | 149,299 | 1.98× |
| `response/probe/length/false/0/0` | 48,990 | 126,109 | 2.57× | 74,054 | 159,549 | 2.15× |
| `response/probe/length/false/0/128` | 49,095 | 126,254 | 2.57× | 74,159 | 159,694 | 2.15× |
| `response/probe/length/false/31/0` | 49,039 | 126,118 | 2.57× | 74,115 | 159,570 | 2.15× |
| `response/probe/length/false/31/128` | 49,101 | 126,263 | 2.57× | 74,177 | 159,715 | 2.15× |
| `response/probe/length/false/32/0` | 49,039 | 126,118 | 2.57× | 74,115 | 159,570 | 2.15× |
| `response/probe/length/false/32/128` | 49,101 | 126,263 | 2.57× | 74,177 | 159,715 | 2.15× |
| `response/probe/length/false/33/0` | 49,045 | 126,127 | 2.57× | 74,121 | 159,579 | 2.15× |
| `response/probe/length/false/33/128` | 49,107 | 126,272 | 2.57× | 74,183 | 159,724 | 2.15× |
| `response/probe/length/false/512/0` | 49,256 | 126,337 | 2.56× | 74,356 | 159,789 | 2.15× |
| `response/probe/length/false/512/128` | 49,348 | 126,469 | 2.56× | 74,448 | 159,921 | 2.15× |
| `response/probe/length/true/0/0` | 48,990 | 126,109 | 2.57× | 74,054 | 159,549 | 2.15× |
| `response/probe/length/true/0/128` | 49,095 | 126,254 | 2.57× | 74,159 | 159,694 | 2.15× |
| `response/probe/length/true/31/0` | 49,039 | 126,118 | 2.57× | 74,115 | 159,570 | 2.15× |
| `response/probe/length/true/31/128` | 49,101 | 126,263 | 2.57× | 74,177 | 159,715 | 2.15× |
| `response/probe/length/true/32/0` | 49,039 | 126,118 | 2.57× | 74,115 | 159,570 | 2.15× |
| `response/probe/length/true/32/128` | 49,101 | 126,263 | 2.57× | 74,177 | 159,715 | 2.15× |
| `response/probe/length/true/33/0` | 49,045 | 126,127 | 2.57× | 74,121 | 159,579 | 2.15× |
| `response/probe/length/true/33/128` | 49,107 | 126,272 | 2.57× | 74,183 | 159,724 | 2.15× |
| `response/probe/length/true/512/0` | 49,256 | 126,337 | 2.56× | 74,356 | 159,789 | 2.15× |
| `response/probe/length/true/512/128` | 49,348 | 126,469 | 2.56× | 74,448 | 159,921 | 2.15× |
| `response/probe/status/false/0/0` | 48,990 | 126,109 | 2.57× | 74,054 | 159,549 | 2.15× |
| `response/probe/status/false/0/128` | 49,095 | 126,254 | 2.57× | 74,159 | 159,694 | 2.15× |
| `response/probe/status/false/31/0` | 49,039 | 126,118 | 2.57× | 74,115 | 159,570 | 2.15× |
| `response/probe/status/false/31/128` | 49,101 | 126,263 | 2.57× | 74,177 | 159,715 | 2.15× |
| `response/probe/status/false/32/0` | 49,039 | 126,118 | 2.57× | 74,115 | 159,570 | 2.15× |
| `response/probe/status/false/32/128` | 49,101 | 126,263 | 2.57× | 74,177 | 159,715 | 2.15× |
| `response/probe/status/false/33/0` | 49,045 | 126,127 | 2.57× | 74,121 | 159,579 | 2.15× |
| `response/probe/status/false/33/128` | 49,107 | 126,272 | 2.57× | 74,183 | 159,724 | 2.15× |
| `response/probe/status/false/512/0` | 49,256 | 126,337 | 2.56× | 74,356 | 159,789 | 2.15× |
| `response/probe/status/false/512/128` | 49,348 | 126,469 | 2.56× | 74,448 | 159,921 | 2.15× |
| `response/probe/status/true/0/0` | 48,990 | 126,109 | 2.57× | 74,054 | 159,549 | 2.15× |
| `response/probe/status/true/0/128` | 49,095 | 126,254 | 2.57× | 74,159 | 159,694 | 2.15× |
| `response/probe/status/true/31/0` | 49,039 | 126,118 | 2.57× | 74,115 | 159,570 | 2.15× |
| `response/probe/status/true/31/128` | 49,101 | 126,263 | 2.57× | 74,177 | 159,715 | 2.15× |
| `response/probe/status/true/32/0` | 49,039 | 126,118 | 2.57× | 74,115 | 159,570 | 2.15× |
| `response/probe/status/true/32/128` | 49,101 | 126,263 | 2.57× | 74,177 | 159,715 | 2.15× |
| `response/probe/status/true/33/0` | 49,045 | 126,127 | 2.57× | 74,121 | 159,579 | 2.15× |
| `response/probe/status/true/33/128` | 49,107 | 126,272 | 2.57× | 74,183 | 159,724 | 2.15× |
| `response/probe/status/true/512/0` | 49,256 | 126,337 | 2.56× | 74,356 | 159,789 | 2.15× |
| `response/probe/status/true/512/128` | 49,348 | 126,469 | 2.56× | 74,448 | 159,921 | 2.15× |
| `response/probe/word/false/0/0` | 49,059 | 114,913 | 2.34× | 74,663 | 148,481 | 1.99× |
| `response/probe/word/false/0/128` | 49,163 | 115,057 | 2.34× | 74,767 | 148,625 | 1.99× |
| `response/probe/word/false/31/0` | 49,105 | 114,959 | 2.34× | 74,721 | 148,539 | 1.99× |
| `response/probe/word/false/31/128` | 49,169 | 115,063 | 2.34× | 74,785 | 148,643 | 1.99× |
| `response/probe/word/false/32/0` | 53,032 | 125,984 | 2.38× | 78,648 | 159,564 | 2.03× |
| `response/probe/word/false/32/128` | 53,094 | 126,086 | 2.37× | 78,710 | 159,666 | 2.03× |
| `response/probe/word/false/33/0` | 49,111 | 114,965 | 2.34× | 74,727 | 148,545 | 1.99× |
| `response/probe/word/false/33/128` | 49,175 | 115,069 | 2.34× | 74,791 | 148,649 | 1.99× |
| `response/probe/word/false/512/0` | 49,321 | 115,175 | 2.34× | 74,961 | 148,755 | 1.98× |
| `response/probe/word/false/512/128` | 49,413 | 115,307 | 2.33× | 75,053 | 148,887 | 1.98× |
| `response/probe/word/true/0/0` | 49,059 | 114,913 | 2.34× | 74,663 | 148,481 | 1.99× |
| `response/probe/word/true/0/128` | 49,163 | 115,057 | 2.34× | 74,767 | 148,625 | 1.99× |
| `response/probe/word/true/31/0` | 49,105 | 114,959 | 2.34× | 74,721 | 148,539 | 1.99× |
| `response/probe/word/true/31/128` | 49,169 | 115,063 | 2.34× | 74,785 | 148,643 | 1.99× |
| `response/probe/word/true/32/0` | 53,032 | 125,984 | 2.38× | 78,648 | 159,564 | 2.03× |
| `response/probe/word/true/32/128` | 53,094 | 126,086 | 2.37× | 78,710 | 159,666 | 2.03× |
| `response/probe/word/true/33/0` | 49,111 | 114,965 | 2.34× | 74,727 | 148,545 | 1.99× |
| `response/probe/word/true/33/128` | 49,175 | 115,069 | 2.34× | 74,791 | 148,649 | 1.99× |
| `response/probe/word/true/512/0` | 49,321 | 115,175 | 2.34× | 74,961 | 148,755 | 1.98× |
| `response/probe/word/true/512/128` | 49,413 | 115,307 | 2.33× | 75,053 | 148,887 | 1.98× |
| `rollback` | 39,780 | 45,872 | 1.15× | 62,268 | 69,672 | 1.12× |
| `swap_v2` | 152,241 | 339,741 | 2.23× | 159,545 | 366,405 | 2.30× |
| `swap_v3` | 137,426 | 162,592 | 1.18× | 142,778 | 171,804 | 1.20× |
| `transfer` | 40,162 | 51,442 | 1.28× | 62,662 | 75,842 | 1.21× |

## ABI and byte buffers

| Benchmark | V1 exec | Mul exec | Mul / V1 | V1 tx | Mul tx | Mul / V1 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `decode/packet/control_first/1/33` | 66,989 | 16,276 | 0.24× | 98,997 | 94,496 | 0.95× |
| `decode/packet/control_first/6/0` | 146,409 | 16,531 | 0.11× | 190,665 | 94,751 | 0.50× |
| `decode/packet/control_first/6/65` | 191,183 | 16,715 | 0.09× | 246,259 | 94,935 | 0.39× |
| `decode/packet/control_first/12/129` | 340,331 | 17,357 | 0.05× | 428,023 | 95,577 | 0.22× |
| `decode/packet/control_last/6/0` | 146,409 | 16,531 | 0.11× | 190,665 | 94,751 | 0.50× |
| `decode/packet/control_last/6/65` | 191,183 | 16,715 | 0.09× | 246,259 | 94,935 | 0.39× |
| `decode/packet/control_last/12/129` | 340,331 | 17,357 | 0.05× | 428,023 | 95,577 | 0.22× |
| `decode/packet/control_middle/6/0` | 146,409 | 16,531 | 0.11× | 190,665 | 94,751 | 0.50× |
| `decode/packet/control_middle/6/65` | 191,183 | 16,715 | 0.09× | 246,259 | 94,935 | 0.39× |
| `decode/packet/control_middle/12/129` | 340,331 | 17,357 | 0.05× | 428,023 | 95,577 | 0.22× |
| `decode/packet/first/1/33` | 82,949 | 37,234 | 0.45× | 116,521 | 125,554 | 1.08× |
| `decode/packet/first/6/0` | 162,370 | 37,490 | 0.23× | 208,190 | 125,810 | 0.60× |
| `decode/packet/first/6/65` | 207,143 | 37,674 | 0.18× | 263,783 | 125,994 | 0.48× |
| `decode/packet/first/12/129` | 356,292 | 38,318 | 0.11× | 445,420 | 126,638 | 0.28× |
| `decode/packet/forward/0/0` | 6,280 | 11,050 | 1.76× | 29,344 | 87,314 | 2.98× |
| `decode/packet/forward/1/33` | 6,528 | 11,285 | 1.73× | 31,920 | 87,549 | 2.74× |
| `decode/packet/forward/6/0` | 7,116 | 11,873 | 1.67× | 35,820 | 88,137 | 2.46× |
| `decode/packet/forward/6/65` | 7,546 | 12,303 | 1.63× | 42,442 | 88,567 | 2.09× |
| `decode/packet/forward/12/129` | 9,098 | 13,855 | 1.52× | 60,238 | 90,119 | 1.50× |
| `decode/packet/last/6/0` | 162,370 | 37,490 | 0.23× | 208,190 | 125,810 | 0.60× |
| `decode/packet/last/6/65` | 207,143 | 37,674 | 0.18× | 263,783 | 125,994 | 0.48× |
| `decode/packet/last/12/129` | 356,292 | 38,318 | 0.11× | 445,420 | 126,638 | 0.28× |
| `decode/packet/middle/6/0` | 162,370 | 37,490 | 0.23× | 208,190 | 125,810 | 0.60× |
| `decode/packet/middle/6/65` | 207,143 | 37,674 | 0.18× | 263,783 | 125,994 | 0.48× |
| `decode/packet/middle/12/129` | 356,292 | 38,318 | 0.11× | 445,420 | 126,638 | 0.28× |
| `decode/packet/mutate/0/0` | 30,672 | 11,050 | 0.36× | 56,580 | 97,846 | 1.73× |
| `decode/packet/mutate/1/33` | 67,326 | 15,526 | 0.23× | 99,442 | 102,322 | 1.03× |
| `decode/packet/mutate/6/0` | 173,505 | 37,322 | 0.22× | 220,649 | 124,118 | 0.56× |
| `decode/packet/mutate/6/65` | 218,525 | 37,753 | 0.17× | 276,477 | 124,549 | 0.45× |
| `decode/packet/mutate/12/129` | 400,293 | 64,762 | 0.16× | 493,961 | 151,558 | 0.31× |
| `decode/packet/reencode/0/0` | 30,672 | 11,050 | 0.36× | 56,580 | 87,314 | 1.54× |
| `decode/packet/reencode/1/33` | 62,041 | 11,285 | 0.18× | 93,709 | 87,549 | 0.93× |
| `decode/packet/reencode/6/0` | 141,795 | 11,873 | 0.08× | 185,711 | 88,137 | 0.47× |
| `decode/packet/reencode/6/65` | 186,815 | 12,303 | 0.07× | 241,551 | 88,567 | 0.37× |
| `decode/packet/reencode/12/129` | 336,873 | 13,855 | 0.04× | 424,097 | 90,119 | 0.21× |
| `decode/packet/validate/0/0` | 30,672 | 11,050 | 0.36× | 56,580 | 87,314 | 1.54× |
| `decode/packet/validate/1/33` | 62,041 | 11,285 | 0.18× | 93,709 | 87,549 | 0.93× |
| `decode/packet/validate/6/0` | 141,795 | 11,873 | 0.08× | 185,711 | 88,137 | 0.47× |
| `decode/packet/validate/6/65` | 186,815 | 12,303 | 0.07× | 241,551 | 88,567 | 0.37× |
| `decode/packet/validate/12/129` | 336,873 | 13,855 | 0.04× | 424,097 | 90,119 | 0.21× |
| `decode/records/control_first/1/33` | 48,580 | 16,216 | 0.33× | 77,388 | 88,284 | 1.14× |
| `decode/records/control_first/6/0` | 134,394 | 16,495 | 0.12× | 176,794 | 88,563 | 0.50× |
| `decode/records/control_first/6/65` | 172,760 | 16,641 | 0.10× | 224,252 | 88,709 | 0.40× |
| `decode/records/control_first/12/129` | 321,883 | 17,258 | 0.05× | 404,839 | 89,326 | 0.22× |
| `decode/records/control_last/6/0` | 134,394 | 16,495 | 0.12× | 176,794 | 88,563 | 0.50× |
| `decode/records/control_last/6/65` | 172,760 | 16,641 | 0.10× | 224,252 | 88,709 | 0.40× |
| `decode/records/control_last/12/129` | 321,883 | 17,258 | 0.05× | 404,839 | 89,326 | 0.22× |
| `decode/records/control_middle/6/0` | 134,394 | 16,495 | 0.12× | 176,794 | 88,563 | 0.50× |
| `decode/records/control_middle/6/65` | 172,760 | 16,641 | 0.10× | 224,252 | 88,709 | 0.40× |
| `decode/records/control_middle/12/129` | 321,883 | 17,258 | 0.05× | 404,839 | 89,326 | 0.22× |
| `decode/records/first/1/33` | 64,540 | 37,173 | 0.58× | 94,912 | 119,221 | 1.26× |
| `decode/records/first/6/0` | 150,354 | 37,453 | 0.25× | 194,318 | 119,501 | 0.61× |
| `decode/records/first/6/65` | 188,721 | 37,600 | 0.20× | 241,649 | 119,648 | 0.50× |
| `decode/records/first/12/129` | 337,843 | 38,218 | 0.11× | 422,363 | 120,266 | 0.28× |
| `decode/records/forward/0/0` | 6,198 | 10,968 | 1.77× | 28,830 | 81,080 | 2.81× |
| `decode/records/forward/1/33` | 6,390 | 11,147 | 1.74× | 30,698 | 81,259 | 2.65× |
| `decode/records/forward/6/0` | 7,031 | 11,788 | 1.68× | 35,279 | 81,900 | 2.32× |
| `decode/records/forward/6/65` | 7,373 | 12,130 | 1.65× | 40,673 | 82,242 | 2.02× |
| `decode/records/forward/12/129` | 8,853 | 13,610 | 1.54× | 57,373 | 83,722 | 1.46× |
| `decode/records/last/6/0` | 150,354 | 37,453 | 0.25× | 194,318 | 119,501 | 0.61× |
| `decode/records/last/6/65` | 188,721 | 37,600 | 0.20× | 241,649 | 119,648 | 0.50× |
| `decode/records/last/12/129` | 337,843 | 38,218 | 0.11× | 422,363 | 120,266 | 0.28× |
| `decode/records/middle/6/0` | 150,354 | 37,453 | 0.25× | 194,318 | 119,501 | 0.61× |
| `decode/records/middle/6/65` | 188,721 | 37,600 | 0.20× | 241,649 | 119,648 | 0.50× |
| `decode/records/middle/12/129` | 337,843 | 38,218 | 0.11× | 422,363 | 120,266 | 0.28× |
| `decode/records/mutate/0/0` | 18,611 | 10,968 | 0.59× | 42,747 | 91,612 | 2.14× |
| `decode/records/mutate/1/33` | 48,839 | 15,388 | 0.32× | 77,883 | 96,032 | 1.23× |
| `decode/records/mutate/6/0` | 161,441 | 37,237 | 0.23× | 206,705 | 117,881 | 0.57× |
| `decode/records/mutate/6/65` | 200,003 | 37,580 | 0.19× | 254,243 | 118,224 | 0.47× |
| `decode/records/mutate/12/129` | 381,699 | 64,516 | 0.17× | 470,759 | 145,160 | 0.31× |
| `decode/records/reencode/0/0` | 18,611 | 10,968 | 0.59× | 42,747 | 81,080 | 1.90× |
| `decode/records/reencode/1/33` | 43,554 | 11,147 | 0.26× | 72,022 | 81,259 | 1.13× |
| `decode/records/reencode/6/0` | 129,731 | 11,788 | 0.09× | 171,791 | 81,900 | 0.48× |
| `decode/records/reencode/6/65` | 168,293 | 12,130 | 0.07× | 219,317 | 82,242 | 0.37× |
| `decode/records/reencode/12/129` | 318,279 | 13,610 | 0.04× | 400,895 | 83,722 | 0.21× |
| `decode/records/validate/0/0` | 18,611 | 10,968 | 0.59× | 42,747 | 81,080 | 1.90× |
| `decode/records/validate/1/33` | 43,554 | 11,147 | 0.26× | 72,022 | 81,259 | 1.13× |
| `decode/records/validate/6/0` | 129,731 | 11,788 | 0.09× | 171,791 | 81,900 | 0.48× |
| `decode/records/validate/6/65` | 168,293 | 12,130 | 0.07× | 219,317 | 82,242 | 0.37× |
| `decode/records/validate/12/129` | 318,279 | 13,610 | 0.04× | 400,895 | 83,722 | 0.21× |
| `decode/reject/offset/project` | 96,793 | 15,679 | 0.16× | 140,097 | 77,387 | 0.55× |
| `decode/reject/offset/reencode` | 96,793 | 15,226 | 0.16× | 138,193 | 74,154 | 0.54× |
| `decode/reject/offset/validate` | 96,793 | 15,226 | 0.16× | 138,193 | 74,154 | 0.54× |
| `decode/reject/padding/project` | 117,551 | 19,484 | 0.17× | 160,867 | 81,192 | 0.50× |
| `decode/reject/padding/reencode` | 117,551 | 19,031 | 0.16× | 158,963 | 77,959 | 0.49× |
| `decode/reject/padding/validate` | 117,551 | 19,031 | 0.16× | 158,963 | 77,959 | 0.49× |
| `decode/reject/trailing/project` | 9,486 | 11,886 | 1.25× | 52,930 | 73,594 | 1.39× |
| `decode/reject/trailing/reencode` | 9,486 | 11,433 | 1.21× | 51,026 | 70,361 | 1.38× |
| `decode/reject/trailing/validate` | 9,486 | 11,433 | 1.21× | 51,026 | 70,361 | 1.38× |
| `decode/reject/truncated/project` | 9,474 | 8,069 | 0.85× | 52,790 | 69,777 | 1.32× |
| `decode/reject/truncated/reencode` | 9,474 | 7,616 | 0.80× | 50,886 | 66,544 | 1.31× |
| `decode/reject/truncated/validate` | 9,474 | 7,616 | 0.80× | 50,886 | 66,544 | 1.31× |
| `layout/decode/dynamic/field_first/0` | 189,283 | 75,337 | 0.40× | 237,427 | 202,025 | 0.85× |
| `layout/decode/dynamic/field_first/1` | 65,569 | 75,034 | 1.14× | 95,881 | 201,722 | 2.10× |
| `layout/decode/dynamic/field_first/31` | 222,401 | 75,427 | 0.34× | 276,501 | 202,115 | 0.73× |
| `layout/decode/dynamic/field_first/32` | 190,551 | 75,427 | 0.40× | 241,575 | 202,115 | 0.84× |
| `layout/decode/dynamic/field_first/33` | 222,466 | 75,501 | 0.34× | 277,326 | 202,189 | 0.73× |
| `layout/decode/dynamic/field_first/65` | 340,236 | 75,950 | 0.22× | 417,388 | 202,638 | 0.49× |
| `layout/decode/dynamic/field_first/129` | 222,752 | 75,720 | 0.34× | 285,352 | 202,408 | 0.71× |
| `layout/decode/dynamic/field_last/0` | 190,475 | 75,337 | 0.40× | 238,819 | 202,109 | 0.85× |
| `layout/decode/dynamic/field_last/1` | 65,569 | 75,034 | 1.14× | 95,881 | 201,806 | 2.10× |
| `layout/decode/dynamic/field_last/31` | 222,386 | 75,411 | 0.34× | 276,486 | 202,183 | 0.73× |
| `layout/decode/dynamic/field_last/32` | 190,536 | 75,411 | 0.40× | 241,560 | 202,183 | 0.84× |
| `layout/decode/dynamic/field_last/33` | 222,447 | 75,486 | 0.34× | 277,307 | 202,258 | 0.73× |
| `layout/decode/dynamic/field_last/65` | 340,199 | 75,918 | 0.22× | 417,351 | 202,690 | 0.49× |
| `layout/decode/dynamic/field_last/129` | 222,631 | 75,657 | 0.34× | 285,231 | 202,429 | 0.71× |
| `layout/decode/dynamic/first/0` | 203,814 | 48,946 | 0.24× | 253,310 | 160,926 | 0.64× |
| `layout/decode/dynamic/first/1` | 78,908 | 48,643 | 0.62× | 110,384 | 160,623 | 1.46× |
| `layout/decode/dynamic/first/31` | 235,725 | 49,020 | 0.21× | 291,105 | 161,000 | 0.55× |
| `layout/decode/dynamic/first/32` | 203,875 | 49,020 | 0.24× | 256,051 | 161,000 | 0.63× |
| `layout/decode/dynamic/first/33` | 235,786 | 49,095 | 0.21× | 291,926 | 161,075 | 0.55× |
| `layout/decode/dynamic/first/65` | 353,538 | 49,526 | 0.14× | 431,842 | 161,506 | 0.37× |
| `layout/decode/dynamic/first/129` | 235,970 | 49,266 | 0.21× | 299,862 | 161,246 | 0.54× |
| `layout/decode/dynamic/iterate/0` | 221,585 | 23,172 | 0.10× | 271,293 | 119,872 | 0.44× |
| `layout/decode/dynamic/iterate/1` | 65,911 | 22,871 | 0.35× | 96,059 | 119,571 | 1.24× |
| `layout/decode/dynamic/iterate/31` | 253,496 | 23,246 | 0.09× | 309,076 | 119,946 | 0.39× |
| `layout/decode/dynamic/iterate/32` | 221,646 | 23,246 | 0.10× | 274,034 | 119,946 | 0.44× |
| `layout/decode/dynamic/iterate/33` | 253,557 | 23,321 | 0.09× | 309,909 | 120,021 | 0.39× |
| `layout/decode/dynamic/iterate/65` | 394,385 | 23,751 | 0.06× | 474,189 | 120,451 | 0.25× |
| `layout/decode/dynamic/iterate/129` | 253,741 | 23,491 | 0.09× | 317,857 | 120,191 | 0.38× |
| `layout/decode/dynamic/last/0` | 203,814 | 48,946 | 0.24× | 253,310 | 160,926 | 0.64× |
| `layout/decode/dynamic/last/1` | 78,908 | 48,643 | 0.62× | 110,384 | 160,623 | 1.46× |
| `layout/decode/dynamic/last/31` | 235,725 | 49,020 | 0.21× | 291,105 | 161,000 | 0.55× |
| `layout/decode/dynamic/last/32` | 203,875 | 49,020 | 0.24× | 256,051 | 161,000 | 0.63× |
| `layout/decode/dynamic/last/33` | 235,786 | 49,095 | 0.21× | 291,926 | 161,075 | 0.55× |
| `layout/decode/dynamic/last/65` | 353,538 | 49,526 | 0.14× | 431,842 | 161,506 | 0.37× |
| `layout/decode/dynamic/last/129` | 235,970 | 49,266 | 0.21× | 299,862 | 161,246 | 0.54× |
| `layout/decode/dynamic/middle/0` | 203,814 | 48,946 | 0.24× | 253,310 | 160,926 | 0.64× |
| `layout/decode/dynamic/middle/1` | 78,908 | 48,643 | 0.62× | 110,384 | 160,623 | 1.46× |
| `layout/decode/dynamic/middle/31` | 235,725 | 49,020 | 0.21× | 291,105 | 161,000 | 0.55× |
| `layout/decode/dynamic/middle/32` | 203,875 | 49,020 | 0.24× | 256,051 | 161,000 | 0.63× |
| `layout/decode/dynamic/middle/33` | 235,786 | 49,095 | 0.21× | 291,926 | 161,075 | 0.55× |
| `layout/decode/dynamic/middle/65` | 353,538 | 49,526 | 0.14× | 431,842 | 161,506 | 0.37× |
| `layout/decode/dynamic/middle/129` | 235,970 | 49,266 | 0.21× | 299,862 | 161,246 | 0.54× |
| `layout/decode/dynamic/reencode/0` | 183,272 | 23,362 | 0.13× | 230,864 | 118,762 | 0.51× |
| `layout/decode/dynamic/reencode/1` | 57,937 | 22,632 | 0.39× | 87,509 | 118,032 | 1.35× |
| `layout/decode/dynamic/reencode/31` | 215,264 | 23,517 | 0.11× | 268,740 | 118,917 | 0.44× |
| `layout/decode/dynamic/reencode/32` | 183,414 | 23,517 | 0.13× | 233,686 | 118,917 | 0.51× |
| `layout/decode/dynamic/reencode/33` | 215,408 | 23,674 | 0.11× | 269,644 | 119,074 | 0.44× |
| `layout/decode/dynamic/reencode/65` | 333,760 | 24,704 | 0.07× | 410,160 | 120,104 | 0.29× |
| `layout/decode/dynamic/reencode/129` | 215,844 | 24,097 | 0.11× | 277,832 | 119,497 | 0.43× |
| `layout/decode/dynamic/validate/0` | 183,272 | 23,362 | 0.13× | 230,864 | 118,762 | 0.51× |
| `layout/decode/dynamic/validate/1` | 57,937 | 22,632 | 0.39× | 87,509 | 118,032 | 1.35× |
| `layout/decode/dynamic/validate/31` | 215,264 | 23,517 | 0.11× | 268,740 | 118,917 | 0.44× |
| `layout/decode/dynamic/validate/32` | 183,414 | 23,517 | 0.13× | 233,686 | 118,917 | 0.51× |
| `layout/decode/dynamic/validate/33` | 215,408 | 23,674 | 0.11× | 269,644 | 119,074 | 0.44× |
| `layout/decode/dynamic/validate/65` | 333,760 | 24,704 | 0.07× | 410,160 | 120,104 | 0.29× |
| `layout/decode/dynamic/validate/129` | 215,844 | 24,097 | 0.11× | 277,832 | 119,497 | 0.43× |
| `layout/decode/fixed/field_first/0` | 185,278 | 63,906 | 0.34× | 232,858 | 157,538 | 0.68× |
| `layout/decode/fixed/field_first/31` | 218,396 | 63,970 | 0.29× | 271,932 | 157,602 | 0.58× |
| `layout/decode/fixed/field_first/32` | 186,546 | 63,970 | 0.34× | 236,878 | 157,602 | 0.67× |
| `layout/decode/fixed/field_first/33` | 218,460 | 64,031 | 0.29× | 272,744 | 157,663 | 0.58× |
| `layout/decode/fixed/field_first/129` | 218,747 | 64,263 | 0.29× | 280,807 | 157,895 | 0.56× |
| `layout/decode/fixed/field_last/0` | 186,470 | 63,906 | 0.34× | 234,122 | 157,598 | 0.67× |
| `layout/decode/fixed/field_last/31` | 218,381 | 63,954 | 0.29× | 271,917 | 157,646 | 0.58× |
| `layout/decode/fixed/field_last/32` | 186,531 | 63,954 | 0.34× | 236,863 | 157,646 | 0.67× |
| `layout/decode/fixed/field_last/33` | 218,442 | 64,016 | 0.29× | 272,726 | 157,708 | 0.58× |
| `layout/decode/fixed/field_last/129` | 218,626 | 64,200 | 0.29× | 280,686 | 157,892 | 0.56× |
| `layout/decode/fixed/first/0` | 199,809 | 37,515 | 0.19× | 248,613 | 120,623 | 0.49× |
| `layout/decode/fixed/first/31` | 231,720 | 37,563 | 0.16× | 286,408 | 120,671 | 0.42× |
| `layout/decode/fixed/first/32` | 199,870 | 37,563 | 0.19× | 251,354 | 120,671 | 0.48× |
| `layout/decode/fixed/first/33` | 231,781 | 37,625 | 0.16× | 287,217 | 120,733 | 0.42× |
| `layout/decode/fixed/first/129` | 231,965 | 37,809 | 0.16× | 295,177 | 120,917 | 0.41× |
| `layout/decode/fixed/iterate/0` | 217,580 | 11,741 | 0.05× | 266,724 | 83,813 | 0.31× |
| `layout/decode/fixed/iterate/31` | 249,491 | 11,789 | 0.05× | 304,391 | 83,861 | 0.28× |
| `layout/decode/fixed/iterate/32` | 217,641 | 11,789 | 0.05× | 269,465 | 83,861 | 0.31× |
| `layout/decode/fixed/iterate/33` | 249,552 | 11,851 | 0.05× | 305,212 | 83,923 | 0.27× |
| `layout/decode/fixed/iterate/129` | 249,736 | 12,034 | 0.05× | 313,160 | 84,106 | 0.27× |
| `layout/decode/fixed/last/0` | 199,809 | 37,515 | 0.19× | 248,613 | 120,623 | 0.49× |
| `layout/decode/fixed/last/31` | 231,720 | 37,563 | 0.16× | 286,408 | 120,671 | 0.42× |
| `layout/decode/fixed/last/32` | 199,870 | 37,563 | 0.19× | 251,354 | 120,671 | 0.48× |
| `layout/decode/fixed/last/33` | 231,781 | 37,625 | 0.16× | 287,217 | 120,733 | 0.42× |
| `layout/decode/fixed/last/129` | 231,965 | 37,809 | 0.16× | 295,177 | 120,917 | 0.41× |
| `layout/decode/fixed/middle/0` | 199,809 | 37,515 | 0.19× | 248,613 | 120,623 | 0.49× |
| `layout/decode/fixed/middle/31` | 231,720 | 37,563 | 0.16× | 286,408 | 120,671 | 0.42× |
| `layout/decode/fixed/middle/32` | 199,870 | 37,563 | 0.19× | 251,354 | 120,671 | 0.48× |
| `layout/decode/fixed/middle/33` | 231,781 | 37,625 | 0.16× | 287,217 | 120,733 | 0.42× |
| `layout/decode/fixed/middle/129` | 231,965 | 37,809 | 0.16× | 295,177 | 120,917 | 0.41× |
| `layout/decode/fixed/reencode/0` | 179,250 | 11,915 | 0.07× | 226,150 | 83,087 | 0.37× |
| `layout/decode/fixed/reencode/31` | 211,243 | 12,044 | 0.06× | 264,027 | 83,216 | 0.32× |
| `layout/decode/fixed/reencode/32` | 179,393 | 12,044 | 0.07× | 228,973 | 83,216 | 0.36× |
| `layout/decode/fixed/reencode/33` | 211,386 | 12,188 | 0.06× | 264,918 | 83,360 | 0.31× |
| `layout/decode/fixed/reencode/129` | 211,822 | 12,623 | 0.06× | 273,130 | 83,795 | 0.31× |
| `layout/decode/fixed/validate/0` | 179,250 | 11,915 | 0.07× | 226,150 | 83,087 | 0.37× |
| `layout/decode/fixed/validate/31` | 211,243 | 12,044 | 0.06× | 264,027 | 83,216 | 0.32× |
| `layout/decode/fixed/validate/32` | 179,393 | 12,044 | 0.07× | 228,973 | 83,216 | 0.36× |
| `layout/decode/fixed/validate/33` | 211,386 | 12,188 | 0.06× | 264,918 | 83,360 | 0.31× |
| `layout/decode/fixed/validate/129` | 211,822 | 12,623 | 0.06× | 273,130 | 83,795 | 0.31× |
| `layout/decode/nested/field_first/0` | 205,304 | 75,386 | 0.37× | 255,936 | 206,078 | 0.81× |
| `layout/decode/nested/field_first/1` | 81,589 | 75,082 | 0.92× | 114,389 | 205,774 | 1.80× |
| `layout/decode/nested/field_first/31` | 238,422 | 75,476 | 0.32× | 294,998 | 206,168 | 0.70× |
| `layout/decode/nested/field_first/32` | 206,572 | 75,476 | 0.37× | 259,956 | 206,168 | 0.79× |
| `layout/decode/nested/field_first/33` | 238,487 | 75,550 | 0.32× | 295,835 | 206,242 | 0.70× |
| `layout/decode/nested/field_first/65` | 356,258 | 75,999 | 0.21× | 435,898 | 206,691 | 0.47× |
| `layout/decode/nested/field_first/129` | 238,774 | 75,770 | 0.32× | 303,886 | 206,462 | 0.68× |
| `layout/decode/nested/field_last/0` | 206,496 | 75,386 | 0.37× | 257,200 | 206,162 | 0.80× |
| `layout/decode/nested/field_last/1` | 81,589 | 75,082 | 0.92× | 114,389 | 205,858 | 1.80× |
| `layout/decode/nested/field_last/31` | 238,407 | 75,460 | 0.32× | 294,983 | 206,236 | 0.70× |
| `layout/decode/nested/field_last/32` | 206,557 | 75,460 | 0.37× | 259,941 | 206,236 | 0.79× |
| `layout/decode/nested/field_last/33` | 238,468 | 75,535 | 0.32× | 295,816 | 206,311 | 0.70× |
| `layout/decode/nested/field_last/65` | 356,220 | 75,968 | 0.21× | 435,860 | 206,744 | 0.47× |
| `layout/decode/nested/field_last/129` | 238,652 | 75,707 | 0.32× | 303,764 | 206,483 | 0.68× |
| `layout/decode/nested/first/0` | 219,835 | 48,995 | 0.22× | 271,703 | 164,979 | 0.61× |
| `layout/decode/nested/first/1` | 94,928 | 48,692 | 0.51× | 128,904 | 164,676 | 1.28× |
| `layout/decode/nested/first/31` | 251,746 | 49,069 | 0.19× | 309,486 | 165,053 | 0.53× |
| `layout/decode/nested/first/32` | 219,896 | 49,069 | 0.22× | 274,444 | 165,053 | 0.60× |
| `layout/decode/nested/first/33` | 251,807 | 49,144 | 0.20× | 310,319 | 165,128 | 0.53× |
| `layout/decode/nested/first/65` | 369,560 | 49,576 | 0.13× | 450,364 | 165,560 | 0.37× |
| `layout/decode/nested/first/129` | 251,992 | 49,315 | 0.20× | 318,268 | 165,299 | 0.52× |
| `layout/decode/nested/iterate/0` | 237,606 | 23,221 | 0.10× | 289,674 | 123,757 | 0.43× |
| `layout/decode/nested/iterate/1` | 81,931 | 22,919 | 0.28× | 114,475 | 123,455 | 1.08× |
| `layout/decode/nested/iterate/31` | 269,517 | 23,295 | 0.09× | 327,469 | 123,831 | 0.38× |
| `layout/decode/nested/iterate/32` | 237,667 | 23,295 | 0.10× | 292,403 | 123,831 | 0.42× |
| `layout/decode/nested/iterate/33` | 269,578 | 23,370 | 0.09× | 328,290 | 123,906 | 0.38× |
| `layout/decode/nested/iterate/65` | 410,407 | 23,801 | 0.06× | 492,571 | 124,337 | 0.25× |
| `layout/decode/nested/iterate/129` | 269,763 | 23,541 | 0.09× | 336,239 | 124,077 | 0.37× |
| `layout/decode/nested/last/0` | 219,835 | 48,995 | 0.22× | 271,703 | 164,979 | 0.61× |
| `layout/decode/nested/last/1` | 94,928 | 48,692 | 0.51× | 128,904 | 164,676 | 1.28× |
| `layout/decode/nested/last/31` | 251,746 | 49,069 | 0.19× | 309,486 | 165,053 | 0.53× |
| `layout/decode/nested/last/32` | 219,896 | 49,069 | 0.22× | 274,444 | 165,053 | 0.60× |
| `layout/decode/nested/last/33` | 251,807 | 49,144 | 0.20× | 310,319 | 165,128 | 0.53× |
| `layout/decode/nested/last/65` | 369,560 | 49,576 | 0.13× | 450,364 | 165,560 | 0.37× |
| `layout/decode/nested/last/129` | 251,992 | 49,315 | 0.20× | 318,268 | 165,299 | 0.52× |
| `layout/decode/nested/middle/0` | 219,835 | 48,995 | 0.22× | 271,703 | 164,979 | 0.61× |
| `layout/decode/nested/middle/1` | 94,928 | 48,692 | 0.51× | 128,904 | 164,676 | 1.28× |
| `layout/decode/nested/middle/31` | 251,746 | 49,069 | 0.19× | 309,486 | 165,053 | 0.53× |
| `layout/decode/nested/middle/32` | 219,896 | 49,069 | 0.22× | 274,444 | 165,053 | 0.60× |
| `layout/decode/nested/middle/33` | 251,807 | 49,144 | 0.20× | 310,319 | 165,128 | 0.53× |
| `layout/decode/nested/middle/65` | 369,560 | 49,576 | 0.13× | 450,364 | 165,560 | 0.37× |
| `layout/decode/nested/middle/129` | 251,992 | 49,315 | 0.20× | 318,268 | 165,299 | 0.52× |
| `layout/decode/nested/reencode/0` | 199,358 | 23,476 | 0.12× | 249,310 | 122,712 | 0.49× |
| `layout/decode/nested/reencode/1` | 74,020 | 22,742 | 0.31× | 106,080 | 121,978 | 1.15× |
| `layout/decode/nested/reencode/31` | 231,351 | 23,632 | 0.10× | 287,175 | 122,868 | 0.43× |
| `layout/decode/nested/reencode/32` | 199,501 | 23,632 | 0.12× | 252,133 | 122,868 | 0.49× |
| `layout/decode/nested/reencode/33` | 231,496 | 23,789 | 0.10× | 288,092 | 123,025 | 0.43× |
| `layout/decode/nested/reencode/65` | 349,852 | 24,824 | 0.07× | 428,740 | 124,060 | 0.29× |
| `layout/decode/nested/reencode/129` | 231,934 | 24,214 | 0.10× | 296,294 | 123,450 | 0.42× |
| `layout/decode/nested/validate/0` | 199,358 | 23,476 | 0.12× | 249,310 | 122,712 | 0.49× |
| `layout/decode/nested/validate/1` | 74,020 | 22,742 | 0.31× | 106,080 | 121,978 | 1.15× |
| `layout/decode/nested/validate/31` | 231,351 | 23,632 | 0.10× | 287,175 | 122,868 | 0.43× |
| `layout/decode/nested/validate/32` | 199,501 | 23,632 | 0.12× | 252,133 | 122,868 | 0.49× |
| `layout/decode/nested/validate/33` | 231,496 | 23,789 | 0.10× | 288,092 | 123,025 | 0.43× |
| `layout/decode/nested/validate/65` | 349,852 | 24,824 | 0.07× | 428,740 | 124,060 | 0.29× |
| `layout/decode/nested/validate/129` | 231,934 | 24,214 | 0.10× | 296,294 | 123,450 | 0.42× |
| `layout/invalid/dynamic/canonical` | 247,002 | 67,740 | 0.27× | 303,554 | 170,832 | 0.56× |
| `layout/invalid/dynamic/left_padding` | 215,142 | 41,263 | 0.19× | 271,706 | 144,355 | 0.53× |
| `layout/invalid/dynamic/narrow` | 200,786 | 45,068 | 0.22× | 257,350 | 148,160 | 0.58× |
| `layout/invalid/dynamic/right_padding` | 225,505 | 37,458 | 0.17× | 282,069 | 140,550 | 0.50× |
| `layout/invalid/dynamic/row_alias` | 190,391 | 29,848 | 0.16× | 246,943 | 132,940 | 0.54× |
| `layout/invalid/dynamic/tail_alias` | 204,779 | 33,653 | 0.16× | 261,331 | 136,745 | 0.52× |
| `layout/invalid/dynamic/trailing` | 20,910 | 22,250 | 1.06× | 77,542 | 125,342 | 1.62× |
| `layout/invalid/dynamic/truncated` | 20,885 | 26,031 | 1.25× | 77,225 | 129,123 | 1.67× |
| `layout/invalid/fixed/canonical` | 242,997 | 67,727 | 0.28× | 298,985 | 169,723 | 0.57× |
| `layout/invalid/fixed/left_padding` | 211,137 | 41,251 | 0.20× | 267,137 | 143,247 | 0.54× |
| `layout/invalid/fixed/narrow` | 196,781 | 45,056 | 0.23× | 252,781 | 147,052 | 0.58× |
| `layout/invalid/fixed/right_padding` | 221,500 | 37,446 | 0.17× | 277,500 | 139,442 | 0.50× |
| `layout/invalid/fixed/row_alias` | 186,386 | 29,836 | 0.16× | 242,374 | 131,832 | 0.54× |
| `layout/invalid/fixed/tail_alias` | 200,774 | 33,641 | 0.17× | 256,762 | 135,637 | 0.53× |
| `layout/invalid/fixed/trailing` | 20,897 | 22,238 | 1.06× | 77,013 | 124,234 | 1.61× |
| `layout/invalid/fixed/truncated` | 20,873 | 26,019 | 1.25× | 76,649 | 128,015 | 1.67× |
| `layout/invalid/nested/canonical` | 263,023 | 71,594 | 0.27× | 322,075 | 189,406 | 0.59× |
| `layout/invalid/nested/group_alias` | 38,005 | 29,897 | 0.79× | 97,057 | 147,709 | 1.52× |
| `layout/invalid/nested/left_padding` | 231,163 | 45,117 | 0.20× | 290,227 | 162,929 | 0.56× |
| `layout/invalid/nested/narrow` | 216,807 | 48,922 | 0.23× | 275,871 | 166,734 | 0.60× |
| `layout/invalid/nested/right_padding` | 241,526 | 41,312 | 0.17× | 300,590 | 159,124 | 0.53× |
| `layout/invalid/nested/row_alias` | 206,412 | 33,702 | 0.16× | 265,464 | 151,514 | 0.57× |
| `layout/invalid/nested/tail_alias` | 220,800 | 37,507 | 0.17× | 279,852 | 155,319 | 0.56× |
| `layout/invalid/nested/trailing` | 20,959 | 22,299 | 1.06× | 80,139 | 140,111 | 1.75× |
| `layout/invalid/nested/truncated` | 20,934 | 26,080 | 1.25× | 79,762 | 143,892 | 1.80× |
| `layout/pack/call/0/0/0` | 12,888 | 20,798 | 1.61× | 40,136 | 79,022 | 1.97× |
| `layout/pack/call/1/31/32` | 23,130 | 60,396 | 2.61× | 52,254 | 118,620 | 2.27× |
| `layout/pack/call/8/0/0` | 81,154 | 229,297 | 2.83× | 121,834 | 287,521 | 2.36× |
| `layout/pack/call/8/0/33` | 81,709 | 229,854 | 2.81× | 122,285 | 288,078 | 2.36× |
| `layout/pack/call/8/33/0` | 94,907 | 279,335 | 2.94× | 137,543 | 337,559 | 2.45× |
| `layout/pack/call/8/33/33` | 95,467 | 279,896 | 2.93× | 138,199 | 338,120 | 2.45× |
| `layout/pack/call/24/65/129` | 265,855 | 650,347 | 2.45× | 338,771 | 708,571 | 2.09× |
| `layout/pack/filtered/0/0/0` | 9,655 | 6,786 | 0.70× | 36,211 | 59,362 | 1.64× |
| `layout/pack/filtered/1/31/32` | 30,096 | 45,899 | 1.53× | 61,480 | 98,475 | 1.60× |
| `layout/pack/filtered/8/0/0` | 159,608 | 218,337 | 1.37× | 221,792 | 270,913 | 1.22× |
| `layout/pack/filtered/8/0/33` | 160,115 | 218,846 | 1.37× | 222,183 | 271,422 | 1.22× |
| `layout/pack/filtered/8/33/0` | 173,265 | 268,279 | 1.55× | 239,549 | 320,855 | 1.34× |
| `layout/pack/filtered/8/33/33` | 173,777 | 268,792 | 1.55× | 240,029 | 321,368 | 1.34× |
| `layout/pack/filtered/24/65/129` | 506,674 | 637,707 | 1.26× | 650,650 | 690,283 | 1.06× |
| `layout/pack/hash/0/0/0` | 11,568 | 8,308 | 0.72× | 38,312 | 60,272 | 1.57× |
| `layout/pack/hash/1/31/32` | 21,672 | 47,727 | 2.20× | 50,280 | 99,691 | 1.98× |
| `layout/pack/hash/8/0/0` | 78,931 | 210,666 | 2.67× | 119,095 | 262,630 | 2.21× |
| `layout/pack/hash/8/0/33` | 79,350 | 211,085 | 2.66× | 119,538 | 263,049 | 2.20× |
| `layout/pack/hash/8/33/0` | 92,409 | 260,425 | 2.82× | 134,657 | 312,389 | 2.32× |
| `layout/pack/hash/8/33/33` | 92,828 | 260,845 | 2.81× | 135,044 | 312,809 | 2.32× |
| `layout/pack/hash/24/65/129` | 257,652 | 625,694 | 2.43× | 330,052 | 677,658 | 2.05× |
| `layout/pack/helper/0/0/0` | 9,655 | 6,786 | 0.70× | 36,211 | 59,362 | 1.64× |
| `layout/pack/helper/1/31/32` | 19,843 | 45,899 | 2.31× | 48,391 | 98,475 | 2.03× |
| `layout/pack/helper/8/0/0` | 77,584 | 218,337 | 2.81× | 117,688 | 270,913 | 2.30× |
| `layout/pack/helper/8/0/33` | 78,091 | 218,846 | 2.80× | 118,091 | 271,422 | 2.30× |
| `layout/pack/helper/8/33/0` | 91,241 | 268,279 | 2.94× | 133,301 | 320,855 | 2.41× |
| `layout/pack/helper/8/33/33` | 91,753 | 268,792 | 2.93× | 133,909 | 321,368 | 2.40× |
| `layout/pack/helper/24/65/129` | 260,602 | 637,707 | 2.45× | 332,942 | 690,283 | 2.07× |
| `layout/pack/return/0/0/0` | 9,655 | 6,786 | 0.70× | 36,211 | 59,362 | 1.64× |
| `layout/pack/return/1/31/32` | 19,843 | 45,899 | 2.31× | 48,391 | 98,475 | 2.03× |
| `layout/pack/return/8/0/0` | 77,584 | 218,337 | 2.81× | 117,688 | 270,913 | 2.30× |
| `layout/pack/return/8/0/33` | 78,091 | 218,846 | 2.80× | 118,091 | 271,422 | 2.30× |
| `layout/pack/return/8/33/0` | 91,241 | 268,279 | 2.94× | 133,301 | 320,855 | 2.41× |
| `layout/pack/return/8/33/33` | 91,753 | 268,792 | 2.93× | 133,909 | 321,368 | 2.40× |
| `layout/pack/return/24/65/129` | 260,602 | 637,707 | 2.45× | 332,942 | 690,283 | 2.07× |
| `layout/pack/reuse/0/0/0` | 14,221 | 6,786 | 0.48× | 41,457 | 59,362 | 1.43× |
| `layout/pack/reuse/1/31/32` | 24,410 | 45,899 | 1.88× | 53,510 | 98,475 | 1.84× |
| `layout/pack/reuse/8/0/0` | 82,151 | 218,337 | 2.66× | 122,807 | 270,913 | 2.21× |
| `layout/pack/reuse/8/0/33` | 82,659 | 218,846 | 2.65× | 123,339 | 271,422 | 2.20× |
| `layout/pack/reuse/8/33/0` | 95,809 | 268,279 | 2.80× | 138,549 | 320,855 | 2.32× |
| `layout/pack/reuse/8/33/33` | 96,321 | 268,792 | 2.79× | 139,029 | 321,368 | 2.31× |
| `layout/pack/reuse/24/65/129` | 265,176 | 637,707 | 2.40× | 338,068 | 690,283 | 2.04× |
| `layout/pack/revert/0/0/0` | 9,242 | 6,373 | 0.69× | 35,798 | 58,949 | 1.65× |
| `layout/pack/revert/1/31/32` | 19,292 | 45,347 | 2.35× | 47,840 | 97,923 | 2.05× |
| `layout/pack/revert/8/0/0` | 76,268 | 217,011 | 2.85× | 116,372 | 269,587 | 2.32× |
| `layout/pack/revert/8/0/33` | 76,638 | 217,382 | 2.84× | 116,638 | 269,958 | 2.31× |
| `layout/pack/revert/8/33/0` | 89,649 | 266,675 | 2.97× | 131,709 | 319,251 | 2.42× |
| `layout/pack/revert/8/33/33` | 90,020 | 267,046 | 2.97× | 132,176 | 319,622 | 2.42× |
| `layout/pack/revert/24/65/129` | 253,301 | 630,353 | 2.49× | 325,641 | 682,929 | 2.10× |
| `layout/pack/snapshot/1/31/32` | 24,120 | 48,702 | 2.02× | 53,140 | 103,386 | 1.95× |
| `layout/pack/snapshot/8/0/0` | 83,032 | 237,231 | 2.86× | 123,608 | 291,915 | 2.36× |
| `layout/pack/snapshot/8/0/33` | 83,762 | 237,965 | 2.84× | 124,362 | 292,649 | 2.35× |
| `layout/pack/snapshot/8/33/0` | 97,141 | 287,629 | 2.96× | 139,801 | 342,313 | 2.45× |
| `layout/pack/snapshot/8/33/33` | 97,890 | 288,381 | 2.95× | 140,518 | 343,065 | 2.44× |
| `layout/pack/snapshot/24/65/129` | 277,860 | 668,483 | 2.41× | 350,672 | 723,167 | 2.06× |
| `middle/0` | 3,678 | 2,061 | 0.56× | 25,350 | 23,581 | 0.93× |
| `middle/1` | 3,641 | 2,061 | 0.57× | 25,349 | 23,581 | 0.93× |
| `middle/31` | 3,687 | 2,061 | 0.56× | 25,919 | 23,901 | 0.92× |
| `middle/32` | 3,687 | 2,061 | 0.56× | 25,931 | 23,913 | 0.92× |
| `middle/33` | 3,650 | 2,061 | 0.56× | 25,906 | 23,913 | 0.92× |
| `middle/256` | 3,852 | 2,146 | 0.56× | 29,680 | 25,714 | 0.87× |
| `middle/1024` | 4,262 | 2,404 | 0.56× | 42,354 | 32,140 | 0.76× |
| `middle/4096` | 6,045 | 3,486 | 0.58× | 93,145 | 57,726 | 0.62× |
| `pack/branch/0/0` | 4,045 | 7,307 | 1.81× | 30,177 | 58,751 | 1.95× |
| `pack/branch/1/0` | 4,045 | 7,307 | 1.81× | 30,177 | 58,751 | 1.95× |
| `pack/branch/4/32` | 45,460 | 120,867 | 2.66× | 76,356 | 172,311 | 2.26× |
| `pack/branch/8/65` | 109,233 | 280,814 | 2.57× | 148,009 | 332,258 | 2.24× |
| `pack/branch/8/129` | 109,830 | 280,909 | 2.56× | 148,502 | 332,353 | 2.24× |
| `pack/branch/16/65` | 214,007 | 501,282 | 2.34× | 265,275 | 552,726 | 2.08× |
| `pack/construct/0/0` | 4,045 | 7,324 | 1.81× | 30,177 | 72,244 | 2.39× |
| `pack/construct/1/0` | 24,776 | 50,359 | 2.03× | 53,348 | 116,675 | 2.19× |
| `pack/construct/4/32` | 86,793 | 242,272 | 2.79× | 122,581 | 313,480 | 2.56× |
| `pack/construct/8/65` | 172,548 | 419,534 | 2.43× | 218,808 | 498,122 | 2.28× |
| `pack/construct/8/129` | 173,275 | 419,657 | 2.42× | 219,419 | 501,749 | 2.29× |
| `pack/construct/16/65` | 340,634 | 773,622 | 2.27× | 406,846 | 864,578 | 2.13× |
| `pack/continue/0/0` | 4,045 | 7,307 | 1.81× | 30,177 | 58,751 | 1.95× |
| `pack/continue/1/0` | 4,045 | 7,307 | 1.81× | 30,177 | 58,751 | 1.95× |
| `pack/continue/4/32` | 45,460 | 120,867 | 2.66× | 76,356 | 172,311 | 2.26× |
| `pack/continue/8/65` | 109,233 | 280,814 | 2.57× | 148,009 | 332,258 | 2.24× |
| `pack/continue/8/129` | 109,830 | 280,909 | 2.56× | 148,502 | 332,353 | 2.24× |
| `pack/continue/16/65` | 214,007 | 501,282 | 2.34× | 265,275 | 552,726 | 2.08× |
| `pack/finalize/0/0` | 4,045 | 7,324 | 1.81× | 30,177 | 72,244 | 2.39× |
| `pack/finalize/1/0` | 24,776 | 55,751 | 2.25× | 53,348 | 122,067 | 2.29× |
| `pack/finalize/4/32` | 86,793 | 244,805 | 2.82× | 122,581 | 316,013 | 2.58× |
| `pack/finalize/8/65` | 172,548 | 421,977 | 2.45× | 218,808 | 500,565 | 2.29× |
| `pack/finalize/8/129` | 173,275 | 422,082 | 2.44× | 219,419 | 504,174 | 2.30× |
| `pack/finalize/16/65` | 340,634 | 775,909 | 2.28× | 406,846 | 866,865 | 2.13× |
| `pack/fixed/8/0` | 169,016 | 317,156 | 1.88× | 214,528 | 345,612 | 1.61× |
| `pack/fixed/8/1` | 172,604 | 317,660 | 1.84× | 219,400 | 346,268 | 1.58× |
| `pack/fixed/8/20` | 172,604 | 317,660 | 1.84× | 218,760 | 346,496 | 1.58× |
| `pack/fixed/8/31` | 172,604 | 317,660 | 1.84× | 218,376 | 346,628 | 1.59× |
| `pack/fixed/8/32` | 169,476 | 317,660 | 1.87× | 215,024 | 346,640 | 1.61× |
| `pack/fixed/8/33` | 173,066 | 318,166 | 1.84× | 219,850 | 347,286 | 1.58× |
| `pack/fixed/8/63` | 173,066 | 318,166 | 1.84× | 218,826 | 347,646 | 1.59× |
| `pack/fixed/8/64` | 169,938 | 318,166 | 1.87× | 215,474 | 347,658 | 1.61× |
| `pack/fixed/8/65` | 173,529 | 318,354 | 1.83× | 220,325 | 347,986 | 1.58× |
| `pack/fixed/8/129` | 174,551 | 318,737 | 1.83× | 221,347 | 349,417 | 1.58× |
| `pack/hash/0/0` | 5,964 | 7,079 | 1.19× | 32,156 | 49,099 | 1.53× |
| `pack/hash/1/0` | 26,605 | 63,102 | 2.37× | 55,237 | 105,122 | 1.90× |
| `pack/hash/4/32` | 88,438 | 224,610 | 2.54× | 124,414 | 266,630 | 2.14× |
| `pack/hash/8/65` | 173,879 | 401,461 | 2.31× | 220,199 | 443,481 | 2.01× |
| `pack/hash/8/129` | 174,584 | 401,498 | 2.30× | 220,788 | 443,518 | 2.01× |
| `pack/hash/16/65` | 341,354 | 754,768 | 2.21× | 407,754 | 796,788 | 1.95× |
| `pack/helper/0/0` | 4,045 | 5,552 | 1.37× | 30,177 | 49,772 | 1.65× |
| `pack/helper/1/0` | 24,776 | 41,692 | 1.68× | 53,348 | 85,912 | 1.61× |
| `pack/helper/4/32` | 86,793 | 230,743 | 2.66× | 122,581 | 274,963 | 2.24× |
| `pack/helper/8/65` | 172,548 | 407,912 | 2.36× | 218,808 | 452,132 | 2.07× |
| `pack/helper/8/129` | 173,275 | 408,016 | 2.35× | 219,419 | 452,236 | 2.06× |
| `pack/helper/16/65` | 340,634 | 761,837 | 2.24× | 406,846 | 806,057 | 1.98× |
| `pack/literal/0/0` | 2,534 | 7,324 | 2.89× | 24,394 | 72,244 | 2.96× |
| `pack/literal/1/0` | 2,641 | 6,698 | 2.54× | 25,429 | 73,014 | 2.87× |
| `pack/literal/4/32` | 3,053 | 7,114 | 2.33× | 30,769 | 78,322 | 2.55× |
| `pack/literal/8/65` | 3,731 | 7,797 | 2.09× | 38,803 | 86,385 | 2.23× |
| `pack/literal/8/129` | 3,870 | 7,937 | 2.05× | 42,446 | 90,029 | 2.12× |
| `pack/literal/16/65` | 4,980 | 9,055 | 1.82× | 52,420 | 100,011 | 1.91× |
| `pack/pre_hash/0/0` | 4,453 | 9,579 | 2.15× | 26,501 | 34,755 | 1.31× |
| `pack/pre_hash/1/0` | 4,513 | 9,579 | 2.12× | 27,501 | 34,755 | 1.26× |
| `pack/pre_hash/4/32` | 4,743 | 9,579 | 2.02× | 32,659 | 34,755 | 1.06× |
| `pack/pre_hash/8/65` | 5,110 | 9,579 | 1.87× | 40,382 | 34,743 | 0.86× |
| `pack/pre_hash/8/129` | 5,183 | 9,579 | 1.85× | 43,959 | 34,755 | 0.79× |
| `pack/pre_hash/16/65` | 5,753 | 9,579 | 1.67× | 53,393 | 34,755 | 0.65× |
| `pack/pre_return/0/0` | 2,534 | 2,103 | 0.83× | 24,394 | 23,951 | 0.98× |
| `pack/pre_return/1/0` | 2,641 | 2,210 | 0.84× | 25,429 | 24,986 | 0.98× |
| `pack/pre_return/4/32` | 3,053 | 2,622 | 0.86× | 30,769 | 30,326 | 0.99× |
| `pack/pre_return/8/65` | 3,731 | 3,300 | 0.88× | 38,803 | 38,360 | 0.99× |
| `pack/pre_return/8/129` | 3,870 | 3,439 | 0.89× | 42,446 | 42,003 | 0.99× |
| `pack/pre_return/16/65` | 4,980 | 4,549 | 0.91× | 52,420 | 51,977 | 0.99× |
| `pack/pre_revert/0/0` | 2,122 | 1,691 | 0.80× | 23,982 | 23,539 | 0.98× |
| `pack/pre_revert/1/0` | 2,152 | 1,721 | 0.80× | 24,940 | 24,497 | 0.98× |
| `pack/pre_revert/4/32` | 2,268 | 1,837 | 0.81× | 29,984 | 29,541 | 0.99× |
| `pack/pre_revert/8/65` | 2,453 | 2,022 | 0.82× | 37,525 | 37,082 | 0.99× |
| `pack/pre_revert/8/129` | 2,491 | 2,060 | 0.83× | 41,067 | 40,624 | 0.99× |
| `pack/pre_revert/16/65` | 2,783 | 2,352 | 0.85× | 50,223 | 49,780 | 0.99× |
| `pack/pre_submit/0/0` | 52,201 | 92,744 | 1.78× | 74,993 | 122,528 | 1.63× |
| `pack/pre_submit/1/0` | 97,549 | 138,092 | 1.42× | 121,293 | 168,816 | 1.39× |
| `pack/pre_submit/4/32` | 102,269 | 142,813 | 1.40× | 130,929 | 178,429 | 1.36× |
| `pack/pre_submit/8/65` | 108,653 | 149,198 | 1.37× | 144,669 | 192,170 | 1.33× |
| `pack/pre_submit/8/129` | 108,764 | 149,310 | 1.37× | 148,284 | 195,786 | 1.32× |
| `pack/pre_submit/16/65` | 121,290 | 161,837 | 1.33× | 169,674 | 217,177 | 1.28× |
| `pack/pre_submit/bad/1` | 31,607 | 76,448 | 2.42× | 67,611 | 119,408 | 1.77× |
| `pack/pre_submit/bad/4` | 78,287 | 123,128 | 1.57× | 114,291 | 166,088 | 1.45× |
| `pack/pre_submit/bad/8` | 82,127 | 126,968 | 1.55× | 118,131 | 169,928 | 1.44× |
| `pack/reject/bad/1` | 244,774 | 501,497 | 2.05× | 299,662 | 545,321 | 1.82× |
| `pack/reject/bad/4` | 291,454 | 548,177 | 1.88× | 346,342 | 592,001 | 1.71× |
| `pack/reject/bad/8` | 295,294 | 552,017 | 1.87× | 350,182 | 595,841 | 1.70× |
| `pack/return/0/0` | 4,045 | 5,552 | 1.37× | 30,177 | 49,772 | 1.65× |
| `pack/return/1/0` | 24,776 | 41,692 | 1.68× | 53,348 | 85,912 | 1.61× |
| `pack/return/4/32` | 86,793 | 230,743 | 2.66× | 122,581 | 274,963 | 2.24× |
| `pack/return/8/65` | 172,548 | 407,912 | 2.36× | 218,808 | 452,132 | 2.07× |
| `pack/return/8/129` | 173,275 | 408,016 | 2.35× | 219,419 | 452,236 | 2.06× |
| `pack/return/16/65` | 340,634 | 761,837 | 2.24× | 406,846 | 806,057 | 1.98× |
| `pack/revert/0/0` | 3,632 | 5,139 | 1.41× | 29,764 | 49,359 | 1.66× |
| `pack/revert/1/0` | 24,284 | 41,202 | 1.70× | 52,856 | 85,422 | 1.62× |
| `pack/revert/4/32` | 86,002 | 229,948 | 2.67× | 121,790 | 274,168 | 2.25× |
| `pack/revert/8/65` | 171,262 | 406,617 | 2.37× | 217,522 | 450,837 | 2.07× |
| `pack/revert/8/129` | 171,891 | 406,619 | 2.37× | 218,035 | 450,839 | 2.07× |
| `pack/revert/16/65` | 338,424 | 759,611 | 2.24× | 404,636 | 803,831 | 1.99× |
| `pack/stored_submit/0/0` | 53,712 | 57,591 | 1.07× | 80,696 | 100,675 | 1.25× |
| `pack/stored_submit/1/0` | 119,641 | 189,476 | 1.58× | 149,065 | 232,560 | 1.56× |
| `pack/stored_submit/4/32` | 185,964 | 326,473 | 1.76× | 222,732 | 369,557 | 1.66× |
| `pack/stored_submit/8/65` | 277,422 | 509,341 | 1.84× | 324,534 | 552,425 | 1.70× |
| `pack/stored_submit/8/129` | 278,165 | 509,416 | 1.83× | 325,161 | 552,500 | 1.70× |
| `pack/stored_submit/16/65` | 456,891 | 874,642 | 1.91× | 524,083 | 917,726 | 1.75× |
| `pack/stored/0/0` | 4,045 | 5,552 | 1.37× | 30,177 | 49,772 | 1.65× |
| `pack/stored/1/0` | 24,776 | 41,692 | 1.68× | 53,348 | 85,912 | 1.61× |
| `pack/stored/4/32` | 86,793 | 230,743 | 2.66× | 122,581 | 274,963 | 2.24× |
| `pack/stored/8/65` | 172,548 | 407,912 | 2.36× | 218,808 | 452,132 | 2.07× |
| `pack/stored/8/129` | 173,275 | 408,016 | 2.35× | 219,419 | 452,236 | 2.06× |
| `pack/stored/16/65` | 340,634 | 761,837 | 2.24× | 406,846 | 806,057 | 1.98× |
| `pack/submit/0/0` | 53,712 | 57,591 | 1.07× | 80,696 | 100,675 | 1.25× |
| `pack/submit/1/0` | 119,641 | 189,476 | 1.58× | 149,065 | 232,560 | 1.56× |
| `pack/submit/4/32` | 185,964 | 326,473 | 1.76× | 222,732 | 369,557 | 1.66× |
| `pack/submit/8/65` | 277,422 | 509,341 | 1.84× | 324,534 | 552,425 | 1.70× |
| `pack/submit/8/129` | 278,165 | 509,416 | 1.83× | 325,161 | 552,500 | 1.70× |
| `pack/submit/16/65` | 456,891 | 874,642 | 1.91× | 524,083 | 917,726 | 1.75× |
| `pack/variable/8/0` | 169,016 | 505,326 | 2.99× | 214,528 | 551,622 | 2.57× |
| `pack/variable/8/1` | 172,604 | 505,575 | 2.93× | 219,400 | 551,871 | 2.52× |
| `pack/variable/8/20` | 172,604 | 505,575 | 2.93× | 218,760 | 551,871 | 2.52× |
| `pack/variable/8/31` | 172,604 | 505,575 | 2.93× | 218,376 | 551,871 | 2.53× |
| `pack/variable/8/32` | 169,476 | 505,551 | 2.98× | 215,024 | 551,847 | 2.57× |
| `pack/variable/8/33` | 173,066 | 506,082 | 2.92× | 219,850 | 552,378 | 2.51× |
| `pack/variable/8/63` | 173,066 | 506,082 | 2.92× | 218,826 | 552,378 | 2.52× |
| `pack/variable/8/64` | 169,938 | 506,058 | 2.98× | 215,474 | 552,354 | 2.56× |
| `pack/variable/8/65` | 173,529 | 506,591 | 2.92× | 220,325 | 552,887 | 2.51× |
| `pack/variable/8/129` | 174,551 | 506,976 | 2.90× | 221,347 | 553,272 | 2.50× |
| `pair/0` | 4,396 | 3,580 | 0.81× | 26,360 | 25,404 | 0.96× |
| `pair/1` | 4,458 | 3,602 | 0.81× | 26,586 | 25,578 | 0.96× |
| `pair/31` | 4,458 | 3,602 | 0.81× | 26,946 | 25,938 | 0.96× |
| `pair/32` | 4,458 | 3,602 | 0.81× | 26,958 | 25,950 | 0.96× |
| `pair/33` | 4,479 | 3,623 | 0.81× | 27,119 | 26,111 | 0.96× |
| `pair/256` | 4,607 | 3,751 | 0.81× | 30,715 | 29,719 | 0.97× |
| `pair/1024` | 5,134 | 4,278 | 0.83× | 43,494 | 42,498 | 0.98× |
| `pair/4096` | 7,444 | 6,588 | 0.89× | 94,812 | 93,816 | 0.99× |
| `ragged/hash/0/0` | 8,095 | 5,060 | 0.63× | 38,631 | 39,620 | 1.03× |
| `ragged/hash/6/0` | 113,971 | 243,099 | 2.13× | 155,407 | 277,659 | 1.79× |
| `ragged/hash/6/1` | 113,971 | 243,099 | 2.13× | 155,407 | 277,659 | 1.79× |
| `ragged/hash/7/3` | 131,644 | 279,298 | 2.12× | 174,852 | 313,858 | 1.79× |
| `ragged/pre_hash/0/0` | 4,444 | 9,579 | 2.16× | 26,444 | 34,755 | 1.31× |
| `ragged/pre_hash/6/0` | 4,881 | 9,579 | 1.96× | 35,365 | 34,755 | 0.98× |
| `ragged/pre_hash/6/1` | 4,881 | 9,579 | 1.96× | 35,377 | 34,755 | 0.98× |
| `ragged/pre_hash/7/3` | 4,954 | 9,579 | 1.93× | 36,674 | 34,755 | 0.95× |
| `ragged/pre_return/0/0` | 2,531 | 6,071 | 2.40× | 24,343 | 28,283 | 1.16× |
| `ragged/pre_return/6/0` | 3,318 | 6,858 | 2.07× | 33,602 | 37,542 | 1.12× |
| `ragged/pre_return/6/1` | 3,318 | 6,858 | 2.07× | 33,614 | 37,554 | 1.12× |
| `ragged/pre_return/7/3` | 3,453 | 6,993 | 2.03× | 34,973 | 38,913 | 1.11× |
| `ragged/return/0/0` | 6,182 | 5,099 | 0.82× | 36,658 | 40,123 | 1.09× |
| `ragged/return/6/0` | 112,418 | 250,556 | 2.23× | 153,794 | 285,580 | 1.86× |
| `ragged/return/6/1` | 112,462 | 250,556 | 2.23× | 153,838 | 285,580 | 1.86× |
| `ragged/return/7/3` | 130,155 | 286,819 | 2.20× | 173,303 | 321,843 | 1.86× |
| `runtime_frame/0/0/1` | 3,870 | 5,552 | 1.43× | 30,094 | 54,100 | 1.80× |
| `runtime_frame/1/0/1` | 10,439 | 29,261 | 2.80× | 37,575 | 77,809 | 2.07× |
| `runtime_frame/4/0/1` | 30,151 | 73,467 | 2.44× | 59,943 | 122,015 | 2.04× |
| `runtime_frame/4/1/1` | 62,671 | 179,834 | 2.87× | 95,955 | 228,382 | 2.38× |
| `runtime_frame/4/31/1` | 62,671 | 179,834 | 2.87× | 95,443 | 228,382 | 2.39× |
| `runtime_frame/4/32/1` | 61,107 | 179,822 | 2.94× | 93,703 | 228,370 | 2.44× |
| `runtime_frame/4/33/1` | 62,876 | 180,083 | 2.86× | 96,184 | 228,631 | 2.38× |
| `runtime_frame/4/65/1` | 63,125 | 180,333 | 2.86× | 96,421 | 228,881 | 2.37× |
| `runtime_frame/4/65/9` | 63,125 | 180,333 | 2.86× | 96,421 | 228,881 | 2.37× |
| `runtime_frame/8/0/1` | 56,442 | 121,827 | 2.16× | 89,942 | 170,375 | 1.89× |
| `runtime_frame/8/65/9` | 122,407 | 305,768 | 2.50× | 162,775 | 354,316 | 2.18× |
| `runtime_frame/8/129/9` | 123,104 | 306,149 | 2.49× | 163,400 | 354,697 | 2.17× |

## Arrays and memory

| Benchmark | V1 exec | Mul exec | Mul / V1 | V1 tx | Mul tx | Mul / V1 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `append_words/0` | 15,169 | 39,258 | 2.59× | 38,041 | 65,182 | 1.71× |
| `append_words/1` | 24,739 | 48,828 | 1.97× | 47,611 | 74,752 | 1.57× |
| `append_words/4` | 53,449 | 77,538 | 1.45× | 76,321 | 103,462 | 1.36× |
| `append_words/16` | 168,290 | 192,379 | 1.14× | 191,162 | 218,303 | 1.14× |
| `append_words/32` | 321,413 | 345,502 | 1.07× | 344,285 | 371,426 | 1.08× |
| `array_literal/1` | 27,982 | 2,104 | 0.08× | 51,322 | 24,136 | 0.47× |
| `array_literal/4` | 56,692 | 2,104 | 0.04× | 80,032 | 24,124 | 0.30× |
| `array_literal/16` | 171,534 | 2,104 | 0.01× | 194,874 | 24,136 | 0.12× |
| `array_literal/32` | 324,656 | 2,104 | 0.01× | 347,996 | 24,136 | 0.07× |
| `array_update/1` | 27,982 | 35,532 | 1.27× | 51,322 | 60,152 | 1.17× |
| `array_update/4` | 56,692 | 64,243 | 1.13× | 80,032 | 88,863 | 1.11× |
| `array_update/16` | 171,534 | 179,084 | 1.04× | 194,874 | 203,716 | 1.05× |
| `array_update/32` | 324,656 | 332,207 | 1.02× | 347,996 | 356,839 | 1.03× |
| `grow/0` | 18,412 | 19,432 | 1.06× | 41,752 | 43,312 | 1.04× |
| `grow/1` | 27,982 | 29,002 | 1.04× | 51,322 | 52,882 | 1.03× |
| `grow/4` | 56,692 | 57,713 | 1.02× | 80,032 | 81,593 | 1.02× |
| `grow/16` | 171,534 | 172,554 | 1.01× | 194,874 | 196,434 | 1.01× |
| `grow/32` | 324,656 | 325,677 | 1.00× | 347,996 | 349,557 | 1.00× |
| `growth_control/element/0` | 56,790 | 64,349 | 1.13× | 87,146 | 94,521 | 1.08× |
| `growth_control/element/31` | 56,852 | 64,367 | 1.13× | 87,208 | 94,539 | 1.08× |
| `growth_control/element/32` | 56,852 | 64,367 | 1.13× | 87,208 | 94,539 | 1.08× |
| `growth_control/element/33` | 56,855 | 64,370 | 1.13× | 87,211 | 94,542 | 1.08× |
| `growth_control/element/65` | 56,877 | 64,389 | 1.13× | 87,233 | 94,561 | 1.08× |
| `growth_control/helper_echo/0/1` | 144,495 | 14,969 | 0.10× | 191,203 | 60,993 | 0.32× |
| `growth_control/helper_echo/0/4` | 144,495 | 14,969 | 0.10× | 191,203 | 60,993 | 0.32× |
| `growth_control/helper_echo/8/1` | 1,035,311 | 828,788 | 0.80× | 1,082,019 | 874,812 | 0.81× |
| `growth_control/helper_echo/8/4` | 373,793 | 334,993 | 0.90× | 420,501 | 381,017 | 0.91× |
| `growth_control/helper_echo/16/1` | 1,916,953 | 1,486,901 | 0.78× | 1,963,661 | 1,532,925 | 0.78× |
| `growth_control/helper_echo/16/4` | 594,091 | 499,302 | 0.84× | 640,799 | 545,326 | 0.85× |
| `growth_control/helper_echo/32/1` | 3,680,930 | 2,803,767 | 0.76× | 3,727,638 | 2,849,791 | 0.76× |
| `growth_control/helper_echo/32/4` | 1,034,593 | 828,307 | 0.80× | 1,081,301 | 874,331 | 0.81× |
| `growth_control/helper_echo/64/1` | 7,208,812 | 5,438,097 | 0.75× | 7,255,520 | 5,484,121 | 0.76× |
| `growth_control/helper_echo/64/4` | 1,916,019 | 1,486,311 | 0.78× | 1,962,727 | 1,532,335 | 0.78× |
| `growth_control/memo/0` | 52,748 | 64,294 | 1.22× | 82,224 | 94,090 | 1.14× |
| `growth_control/memo/31` | 52,766 | 64,312 | 1.22× | 82,242 | 94,108 | 1.14× |
| `growth_control/memo/32` | 52,810 | 64,312 | 1.22× | 82,286 | 94,108 | 1.14× |
| `growth_control/memo/33` | 52,813 | 64,315 | 1.22× | 82,289 | 94,111 | 1.14× |
| `growth_control/memo/65` | 52,874 | 64,334 | 1.22× | 82,350 | 94,130 | 1.14× |
| `growth/continue/length/0/0/1` | 3,614 | 10,482 | 2.90× | 29,406 | 58,950 | 2.00× |
| `growth/continue/length/8/0/1` | 105,000 | 292,270 | 2.78× | 140,820 | 340,738 | 2.42× |
| `growth/continue/length/8/33/255` | 3,614 | 10,482 | 2.90× | 29,406 | 58,950 | 2.00× |
| `growth/continue/length/16/65/2` | 105,000 | 292,270 | 2.78× | 140,820 | 340,738 | 2.42× |
| `growth/continue/length/32/129/1` | 408,768 | 1,042,846 | 2.55× | 474,252 | 1,091,314 | 2.30× |
| `growth/continue/length/64/65/8` | 105,000 | 292,270 | 2.78× | 140,820 | 340,738 | 2.42× |
| `growth/continue/length/64/129/1` | 813,792 | 2,043,614 | 2.51× | 918,956 | 2,092,082 | 2.28× |
| `growth/continue/return/0/0/1` | 4,744 | 10,883 | 2.29× | 30,584 | 59,351 | 1.94× |
| `growth/continue/return/8/0/1` | 171,131 | 503,082 | 2.94× | 213,591 | 551,550 | 2.58× |
| `growth/continue/return/8/33/255` | 4,744 | 10,883 | 2.29× | 30,584 | 59,351 | 1.94× |
| `growth/continue/return/16/65/2` | 181,916 | 524,388 | 2.88× | 225,468 | 572,856 | 2.54× |
| `growth/continue/return/32/129/1` | 712,807 | 1,831,361 | 2.57× | 808,935 | 1,879,829 | 2.32× |
| `growth/continue/return/64/65/8` | 182,123 | 524,476 | 2.88× | 225,675 | 572,944 | 2.54× |
| `growth/continue/return/64/129/1` | 1,421,701 | 3,575,208 | 2.51× | 1,587,845 | 3,623,676 | 2.28× |
| `growth/direct/length/0/0/1` | 3,614 | 10,482 | 2.90× | 29,406 | 58,950 | 2.00× |
| `growth/direct/length/8/0/1` | 105,000 | 292,270 | 2.78× | 140,820 | 340,738 | 2.42× |
| `growth/direct/length/8/33/255` | 3,614 | 10,482 | 2.90× | 29,406 | 58,950 | 2.00× |
| `growth/direct/length/16/65/2` | 105,000 | 292,270 | 2.78× | 140,820 | 340,738 | 2.42× |
| `growth/direct/length/32/129/1` | 408,768 | 1,042,846 | 2.55× | 474,252 | 1,091,314 | 2.30× |
| `growth/direct/length/64/65/8` | 105,000 | 292,270 | 2.78× | 140,820 | 340,738 | 2.42× |
| `growth/direct/length/64/129/1` | 813,792 | 2,043,614 | 2.51× | 918,956 | 2,092,082 | 2.28× |
| `growth/direct/return/0/0/1` | 4,744 | 10,883 | 2.29× | 30,584 | 59,351 | 1.94× |
| `growth/direct/return/8/0/1` | 171,131 | 503,082 | 2.94× | 213,591 | 551,550 | 2.58× |
| `growth/direct/return/8/33/255` | 4,744 | 10,883 | 2.29× | 30,584 | 59,351 | 1.94× |
| `growth/direct/return/16/65/2` | 181,916 | 524,388 | 2.88× | 225,468 | 572,856 | 2.54× |
| `growth/direct/return/32/129/1` | 712,807 | 1,831,361 | 2.57× | 808,935 | 1,879,829 | 2.32× |
| `growth/direct/return/64/65/8` | 182,123 | 524,476 | 2.88× | 225,675 | 572,944 | 2.54× |
| `growth/direct/return/64/129/1` | 1,421,701 | 3,575,208 | 2.51× | 1,587,845 | 3,623,676 | 2.28× |
| `growth/echo_edited/length/0/0/1` | 3,614 | 10,482 | 2.90× | 29,406 | 61,210 | 2.08× |
| `growth/echo_edited/length/8/0/1` | 152,600 | 364,686 | 2.39× | 194,756 | 415,414 | 2.13× |
| `growth/echo_edited/length/8/33/255` | 3,614 | 10,482 | 2.90× | 29,406 | 61,210 | 2.08× |
| `growth/echo_edited/length/16/65/2` | 161,404 | 364,794 | 2.26× | 204,616 | 415,522 | 2.03× |
| `growth/echo_edited/length/32/129/1` | 634,736 | 1,333,294 | 2.10× | 730,044 | 1,384,022 | 1.90× |
| `growth/echo_edited/length/64/65/8` | 161,440 | 364,830 | 2.26× | 204,652 | 415,558 | 2.03× |
| `growth/echo_edited/length/64/129/1` | 1,265,673 | 2,624,455 | 2.07× | 1,430,485 | 2,675,183 | 1.87× |
| `growth/echo_edited/return/0/0/1` | 4,744 | 10,883 | 2.29× | 30,584 | 61,611 | 2.01× |
| `growth/echo_edited/return/8/0/1` | 196,555 | 584,466 | 2.97× | 243,559 | 635,194 | 2.61× |
| `growth/echo_edited/return/8/33/255` | 4,744 | 10,883 | 2.29× | 30,584 | 61,611 | 2.01× |
| `growth/echo_edited/return/16/65/2` | 207,412 | 606,044 | 2.92× | 255,604 | 656,772 | 2.57× |
| `growth/echo_edited/return/32/129/1` | 814,915 | 2,158,389 | 2.65× | 929,603 | 2,209,117 | 2.38× |
| `growth/echo_edited/return/64/65/8` | 207,643 | 606,276 | 2.92× | 255,835 | 657,004 | 2.57× |
| `growth/echo_edited/return/64/129/1` | 1,625,871 | 4,229,218 | 2.60× | 1,829,135 | 4,279,946 | 2.34× |
| `growth/echo/length/0/0/1` | 3,614 | 10,482 | 2.90× | 29,406 | 61,210 | 2.08× |
| `growth/echo/length/8/0/1` | 152,600 | 364,686 | 2.39× | 194,756 | 415,414 | 2.13× |
| `growth/echo/length/8/33/255` | 3,614 | 10,482 | 2.90× | 29,406 | 61,210 | 2.08× |
| `growth/echo/length/16/65/2` | 161,404 | 364,794 | 2.26× | 204,616 | 415,522 | 2.03× |
| `growth/echo/length/32/129/1` | 634,736 | 1,333,294 | 2.10× | 730,044 | 1,384,022 | 1.90× |
| `growth/echo/length/64/65/8` | 161,440 | 364,830 | 2.26× | 204,652 | 415,558 | 2.03× |
| `growth/echo/length/64/129/1` | 1,265,673 | 2,624,455 | 2.07× | 1,430,485 | 2,675,183 | 1.87× |
| `growth/echo/return/0/0/1` | 4,744 | 10,883 | 2.29× | 30,584 | 61,611 | 2.01× |
| `growth/echo/return/8/0/1` | 196,555 | 584,466 | 2.97× | 243,559 | 635,194 | 2.61× |
| `growth/echo/return/8/33/255` | 4,744 | 10,883 | 2.29× | 30,584 | 61,611 | 2.01× |
| `growth/echo/return/16/65/2` | 207,412 | 606,044 | 2.92× | 255,604 | 656,772 | 2.57× |
| `growth/echo/return/32/129/1` | 814,915 | 2,158,389 | 2.65× | 929,603 | 2,209,117 | 2.38× |
| `growth/echo/return/64/65/8` | 207,643 | 606,276 | 2.92× | 255,835 | 657,004 | 2.57× |
| `growth/echo/return/64/129/1` | 1,625,871 | 4,229,218 | 2.60× | 1,829,135 | 4,279,946 | 2.34× |
| `growth/edited/length/0/0/1` | 3,614 | 10,482 | 2.90× | 29,406 | 58,950 | 2.00× |
| `growth/edited/length/8/0/1` | 105,000 | 292,270 | 2.78× | 140,820 | 340,738 | 2.42× |
| `growth/edited/length/8/33/255` | 3,614 | 10,482 | 2.90× | 29,406 | 58,950 | 2.00× |
| `growth/edited/length/16/65/2` | 105,000 | 292,270 | 2.78× | 140,820 | 340,738 | 2.42× |
| `growth/edited/length/32/129/1` | 408,768 | 1,042,846 | 2.55× | 474,252 | 1,091,314 | 2.30× |
| `growth/edited/length/64/65/8` | 105,000 | 292,270 | 2.78× | 140,820 | 340,738 | 2.42× |
| `growth/edited/length/64/129/1` | 813,792 | 2,043,614 | 2.51× | 918,956 | 2,092,082 | 2.28× |
| `growth/edited/return/0/0/1` | 4,744 | 10,883 | 2.29× | 30,584 | 59,351 | 1.94× |
| `growth/edited/return/8/0/1` | 171,131 | 503,082 | 2.94× | 213,591 | 551,550 | 2.58× |
| `growth/edited/return/8/33/255` | 4,744 | 10,883 | 2.29× | 30,584 | 59,351 | 1.94× |
| `growth/edited/return/16/65/2` | 181,916 | 524,388 | 2.88× | 225,468 | 572,856 | 2.54× |
| `growth/edited/return/32/129/1` | 712,807 | 1,831,361 | 2.57× | 808,935 | 1,879,829 | 2.32× |
| `growth/edited/return/64/65/8` | 182,123 | 524,476 | 2.88× | 225,675 | 572,944 | 2.54× |
| `growth/edited/return/64/129/1` | 1,421,701 | 3,575,208 | 2.51× | 1,587,845 | 3,623,676 | 2.28× |
| `growth/helper/length/0/0/1` | 3,614 | 10,482 | 2.90× | 29,406 | 58,950 | 2.00× |
| `growth/helper/length/8/0/1` | 105,000 | 292,270 | 2.78× | 140,820 | 340,738 | 2.42× |
| `growth/helper/length/8/33/255` | 3,614 | 10,482 | 2.90× | 29,406 | 58,950 | 2.00× |
| `growth/helper/length/16/65/2` | 105,000 | 292,270 | 2.78× | 140,820 | 340,738 | 2.42× |
| `growth/helper/length/32/129/1` | 408,768 | 1,042,846 | 2.55× | 474,252 | 1,091,314 | 2.30× |
| `growth/helper/length/64/65/8` | 105,000 | 292,270 | 2.78× | 140,820 | 340,738 | 2.42× |
| `growth/helper/length/64/129/1` | 813,792 | 2,043,614 | 2.51× | 918,956 | 2,092,082 | 2.28× |
| `growth/helper/return/0/0/1` | 4,744 | 10,883 | 2.29× | 30,584 | 59,351 | 1.94× |
| `growth/helper/return/8/0/1` | 171,131 | 503,082 | 2.94× | 213,591 | 551,550 | 2.58× |
| `growth/helper/return/8/33/255` | 4,744 | 10,883 | 2.29× | 30,584 | 59,351 | 1.94× |
| `growth/helper/return/16/65/2` | 181,916 | 524,388 | 2.88× | 225,468 | 572,856 | 2.54× |
| `growth/helper/return/32/129/1` | 712,807 | 1,831,361 | 2.57× | 808,935 | 1,879,829 | 2.32× |
| `growth/helper/return/64/65/8` | 182,123 | 524,476 | 2.88× | 225,675 | 572,944 | 2.54× |
| `growth/helper/return/64/129/1` | 1,421,701 | 3,575,208 | 2.51× | 1,587,845 | 3,623,676 | 2.28× |
| `lifetime/1/1` | 8,903 | 20,788 | 2.33× | 30,915 | 44,456 | 1.44× |
| `lifetime/1/3` | 22,415 | 39,026 | 1.74× | 45,051 | 64,010 | 1.42× |
| `lifetime/1/8` | 56,195 | 96,407 | 1.72× | 80,595 | 125,875 | 1.56× |
| `lifetime/8/1` | 56,195 | 134,076 | 2.39× | 80,595 | 165,584 | 2.05× |
| `lifetime/8/3` | 164,291 | 378,890 | 2.31× | 194,067 | 427,394 | 2.20× |
| `lifetime/8/8` | 434,531 | 1,002,711 | 2.31× | 477,939 | 1,095,651 | 2.29× |
| `lifetime/32/1` | 218,339 | 522,492 | 2.39× | 250,867 | 580,752 | 2.31× |
| `lifetime/32/3` | 650,723 | 1,544,138 | 2.37× | 705,011 | 1,672,898 | 2.37× |
| `lifetime/32/8` | 1,731,683 | 4,110,039 | 2.37× | 1,840,371 | 4,420,707 | 2.40× |
| `records/iterate/0/0/0` | 18,972 | 4,631 | 0.24× | 43,248 | 27,623 | 0.64× |
| `records/iterate/1/33/28` | 48,924 | 4,704 | 0.10× | 77,520 | 29,112 | 0.38× |
| `records/iterate/8/0/44` | 207,530 | 5,117 | 0.02× | 257,818 | 35,557 | 0.14× |
| `records/iterate/8/129/824` | 258,834 | 5,461 | 0.02× | 327,342 | 48,941 | 0.15× |
| `records/iterate/12/65/522` | 378,486 | 5,597 | 0.01× | 457,494 | 47,545 | 0.10× |
| `records/length/0/0/0` | 19,773 | 4,631 | 0.23× | 43,957 | 27,623 | 0.63× |
| `records/length/1/33/1` | 44,597 | 4,704 | 0.11× | 72,853 | 29,112 | 0.40× |
| `records/length/8/0/8` | 167,307 | 5,117 | 0.03× | 215,455 | 35,557 | 0.17× |
| `records/length/8/129/8` | 218,611 | 5,461 | 0.02× | 284,979 | 48,929 | 0.17× |
| `records/length/12/65/12` | 317,751 | 5,597 | 0.02× | 393,531 | 47,533 | 0.12× |
| `records/mutate/8/0/0` | 170,975 | 38,369 | 0.22× | 219,359 | 71,585 | 0.33× |
| `records/mutate/8/0/4` | 170,975 | 38,369 | 0.22× | 219,359 | 71,585 | 0.33× |
| `records/mutate/8/0/7` | 170,975 | 38,369 | 0.22× | 219,359 | 71,585 | 0.33× |
| `records/mutate/8/129/0` | 222,751 | 39,188 | 0.18× | 289,483 | 85,432 | 0.30× |
| `records/mutate/8/129/4` | 222,751 | 39,188 | 0.18× | 289,483 | 85,432 | 0.30× |
| `records/mutate/8/129/7` | 222,751 | 39,188 | 0.18× | 289,483 | 85,432 | 0.30× |
| `records/pop/48/33/0` | 1,512,993 | 2,797,214 | 1.85× | 1,760,889 | 2,913,078 | 1.65× |
| `records/pop/48/33/1` | 1,512,289 | 2,852,758 | 1.89× | 1,759,961 | 2,968,622 | 1.69× |
| `records/pop/48/33/8` | 1,506,955 | 2,969,460 | 1.97× | 1,753,059 | 3,085,324 | 1.76× |
| `records/pop/48/33/16` | 1,500,777 | 3,102,825 | 2.07× | 1,745,089 | 3,218,689 | 1.84× |
| `records/pop/48/33/32` | 1,490,024 | 3,369,688 | 2.26× | 1,730,952 | 3,485,552 | 2.01× |
| `records/pop/48/33/48` | 1,477,915 | 3,632,394 | 2.46× | 1,715,387 | 3,748,258 | 2.19× |
| `records/repeat/8/0/0` | 199,587 | 305,973 | 1.53× | 251,307 | 367,209 | 1.46× |
| `records/repeat/8/0/8` | 241,867 | 522,981 | 2.16× | 297,863 | 584,217 | 1.96× |
| `records/repeat/8/0/32` | 368,707 | 672,826 | 1.82× | 437,567 | 734,062 | 1.68× |
| `records/repeat/8/0/64` | 537,827 | 672,826 | 1.25× | 623,839 | 734,062 | 1.18× |
| `records/repeat/8/129/0` | 271,898 | 507,794 | 1.87× | 343,886 | 582,058 | 1.69× |
| `records/repeat/8/129/8` | 314,218 | 724,804 | 2.31× | 390,482 | 799,068 | 2.05× |
| `records/repeat/8/129/32` | 441,058 | 874,649 | 1.98× | 530,186 | 948,913 | 1.79× |
| `records/repeat/8/129/64` | 610,178 | 874,649 | 1.43× | 716,458 | 948,913 | 1.32× |
| `records/roundtrip/8/0/0` | 166,777 | 5,389 | 0.03× | 214,749 | 35,677 | 0.17× |
| `records/roundtrip/8/0/4` | 166,777 | 5,389 | 0.03× | 214,749 | 35,677 | 0.17× |
| `records/roundtrip/8/0/7` | 166,777 | 5,389 | 0.03× | 214,749 | 35,677 | 0.17× |
| `records/roundtrip/8/129/0` | 218,553 | 6,206 | 0.03× | 284,873 | 49,522 | 0.17× |
| `records/roundtrip/8/129/4` | 218,553 | 6,206 | 0.03× | 284,873 | 49,522 | 0.17× |
| `records/roundtrip/8/129/7` | 218,553 | 6,206 | 0.03× | 284,873 | 49,522 | 0.17× |
| `records/slice/48/33/0` | 1,512,993 | 2,797,214 | 1.85× | 1,760,889 | 2,913,078 | 1.65× |
| `records/slice/48/33/1` | 1,512,289 | 2,852,758 | 1.89× | 1,759,961 | 2,968,622 | 1.69× |
| `records/slice/48/33/8` | 1,506,955 | 2,969,460 | 1.97× | 1,753,059 | 3,085,324 | 1.76× |
| `records/slice/48/33/16` | 1,500,777 | 3,102,825 | 2.07× | 1,745,089 | 3,218,689 | 1.84× |
| `records/slice/48/33/32` | 1,490,024 | 3,369,688 | 2.26× | 1,730,952 | 3,485,552 | 2.01× |
| `records/slice/48/33/48` | 1,477,915 | 3,632,394 | 2.46× | 1,715,387 | 3,748,258 | 2.19× |
| `records/validate_iterate/0/0/0` | 19,572 | 5,231 | 0.27× | 43,720 | 28,095 | 0.64× |
| `records/validate_iterate/1/33/28` | 44,396 | 5,304 | 0.12× | 72,616 | 29,572 | 0.41× |
| `records/validate_iterate/8/0/44` | 167,106 | 5,717 | 0.03× | 215,090 | 36,017 | 0.17× |
| `records/validate_iterate/8/129/824` | 218,410 | 6,061 | 0.03× | 284,742 | 49,389 | 0.17× |
| `records/validate_iterate/12/65/522` | 317,550 | 6,197 | 0.02× | 393,294 | 47,993 | 0.12× |
| `records/validate_length/0/0/0` | 19,572 | 5,231 | 0.27× | 43,720 | 28,095 | 0.64× |
| `records/validate_length/1/33/1` | 44,396 | 5,304 | 0.12× | 72,616 | 29,572 | 0.41× |
| `records/validate_length/8/0/8` | 167,106 | 5,717 | 0.03× | 215,090 | 36,017 | 0.17× |
| `records/validate_length/8/129/8` | 218,410 | 6,061 | 0.03× | 284,742 | 49,389 | 0.17× |
| `records/validate_length/12/65/12` | 317,550 | 6,197 | 0.02× | 393,294 | 47,993 | 0.12× |
| `retention/continue/8/0/3` | 102,476 | 264,706 | 2.58× | 138,816 | 311,674 | 2.25× |
| `retention/continue/8/129/8` | 119,146 | 265,291 | 2.23× | 159,654 | 312,259 | 1.96× |
| `retention/continue/8/256/7` | 120,084 | 265,857 | 2.21× | 163,060 | 312,825 | 1.92× |
| `retention/continue/40/0/3` | 397,334 | 553,010 | 1.39× | 464,014 | 599,978 | 1.29× |
| `retention/continue/40/33/39` | 448,323 | 553,555 | 1.23× | 520,463 | 600,523 | 1.15× |
| `retention/continue/40/33/41` | 443,638 | 545,480 | 1.23× | 515,282 | 592,448 | 1.15× |
| `retention/continue/40/129/8` | 455,003 | 554,484 | 1.22× | 529,431 | 601,452 | 1.14× |
| `retention/continue/40/256/7` | 458,251 | 555,709 | 1.21× | 535,623 | 602,677 | 1.13× |
| `retention/continue/104/256/7` | 1,138,094 | 1,135,482 | 1.00× | 1,284,546 | 1,182,450 | 0.92× |
| `scratch/hash/0/0/0` | 20,907 | 12,658 | 0.61× | 48,803 | 46,666 | 0.96× |
| `scratch/hash/8/0/3` | 49,243 | 110,596 | 2.25× | 80,539 | 144,604 | 1.80× |
| `scratch/hash/8/129/3` | 59,083 | 110,836 | 1.88× | 93,751 | 144,844 | 1.54× |
| `scratch/hash/8/256/3` | 59,343 | 110,980 | 1.87× | 96,635 | 144,988 | 1.50× |
| `scratch/hash/32/33/24` | 169,005 | 327,208 | 1.94× | 213,625 | 361,216 | 1.69× |
| `scratch/hash/40/0/3` | 157,435 | 398,900 | 2.53× | 201,659 | 432,908 | 2.15× |
| `scratch/hash/40/129/3` | 206,763 | 400,100 | 1.94× | 257,303 | 434,108 | 1.69× |
| `scratch/hash/40/256/3` | 207,887 | 400,820 | 1.93× | 261,819 | 434,828 | 1.66× |
| `scratch/hash/104/256/3` | 504,975 | 980,500 | 1.94× | 592,187 | 1,014,508 | 1.71× |
| `scratch/mutate/0/0/0` | 20,907 | 12,658 | 0.61× | 48,803 | 59,626 | 1.22× |
| `scratch/mutate/8/0/3` | 102,476 | 264,706 | 2.58× | 138,816 | 311,674 | 2.25× |
| `scratch/mutate/8/129/3` | 118,967 | 265,309 | 2.23× | 159,475 | 312,277 | 1.96× |
| `scratch/mutate/8/256/3` | 119,830 | 265,711 | 2.22× | 162,806 | 312,679 | 1.92× |
| `scratch/mutate/32/33/24` | 365,761 | 481,383 | 1.32× | 429,469 | 528,351 | 1.23× |
| `scratch/mutate/40/0/3` | 397,334 | 553,010 | 1.39× | 464,014 | 599,978 | 1.29× |
| `scratch/mutate/40/129/3` | 454,809 | 554,526 | 1.22× | 529,237 | 601,494 | 1.14× |
| `scratch/mutate/40/256/3` | 458,014 | 555,575 | 1.21× | 535,386 | 602,543 | 1.13× |
| `scratch/mutate/104/256/3` | 1,137,856 | 1,135,351 | 1.00× | 1,284,308 | 1,182,319 | 0.92× |

## Runtime V1

Both V1 columns use the reusable handwritten program. Mul measurements match the main catalog.

| Benchmark | V1 exec | Mul exec | Mul / V1 | V1 tx | Mul tx | Mul / V1 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `growth/continue/length/0/0/1` | 63,395 | 10,482 | 0.17× | 114,023 | 58,950 | 0.52× |
| `growth/continue/length/8/0/1` | 384,550 | 292,270 | 0.76× | 435,178 | 340,738 | 0.78× |
| `growth/continue/length/8/33/255` | 63,395 | 10,482 | 0.17× | 114,023 | 58,950 | 0.52× |
| `growth/continue/length/16/65/2` | 385,017 | 292,270 | 0.76× | 435,645 | 340,738 | 0.78× |
| `growth/continue/length/32/129/1` | 1,351,030 | 1,042,846 | 0.77× | 1,401,658 | 1,091,314 | 0.78× |
| `growth/continue/length/64/65/8` | 385,072 | 292,270 | 0.76× | 435,700 | 340,738 | 0.78× |
| `growth/continue/length/64/129/1` | 2,638,506 | 2,043,614 | 0.77× | 2,689,134 | 2,092,082 | 0.78× |
| `growth/continue/return/0/0/1` | 150,480 | 10,883 | 0.07× | 201,108 | 59,351 | 0.30× |
| `growth/continue/return/8/0/1` | 1,124,122 | 503,082 | 0.45× | 1,174,750 | 551,550 | 0.47× |
| `growth/continue/return/8/33/255` | 150,480 | 10,883 | 0.07× | 201,108 | 59,351 | 0.30× |
| `growth/continue/return/16/65/2` | 1,125,752 | 524,388 | 0.47× | 1,176,380 | 572,856 | 0.49× |
| `growth/continue/return/32/129/1` | 4,028,085 | 1,831,361 | 0.45× | 4,078,713 | 1,879,829 | 0.46× |
| `growth/continue/return/64/65/8` | 1,125,847 | 524,476 | 0.47× | 1,176,475 | 572,944 | 0.49× |
| `growth/continue/return/64/129/1` | 7,898,305 | 3,575,208 | 0.45× | 7,948,933 | 3,623,676 | 0.46× |
| `growth/direct/length/0/0/1` | 63,395 | 10,482 | 0.17× | 114,023 | 58,950 | 0.52× |
| `growth/direct/length/8/0/1` | 384,550 | 292,270 | 0.76× | 435,178 | 340,738 | 0.78× |
| `growth/direct/length/8/33/255` | 63,395 | 10,482 | 0.17× | 114,023 | 58,950 | 0.52× |
| `growth/direct/length/16/65/2` | 385,017 | 292,270 | 0.76× | 435,645 | 340,738 | 0.78× |
| `growth/direct/length/32/129/1` | 1,351,030 | 1,042,846 | 0.77× | 1,401,658 | 1,091,314 | 0.78× |
| `growth/direct/length/64/65/8` | 385,072 | 292,270 | 0.76× | 435,700 | 340,738 | 0.78× |
| `growth/direct/length/64/129/1` | 2,638,506 | 2,043,614 | 0.77× | 2,689,134 | 2,092,082 | 0.78× |
| `growth/direct/return/0/0/1` | 150,480 | 10,883 | 0.07× | 201,108 | 59,351 | 0.30× |
| `growth/direct/return/8/0/1` | 1,124,122 | 503,082 | 0.45× | 1,174,750 | 551,550 | 0.47× |
| `growth/direct/return/8/33/255` | 150,480 | 10,883 | 0.07× | 201,108 | 59,351 | 0.30× |
| `growth/direct/return/16/65/2` | 1,125,752 | 524,388 | 0.47× | 1,176,380 | 572,856 | 0.49× |
| `growth/direct/return/32/129/1` | 4,028,085 | 1,831,361 | 0.45× | 4,078,713 | 1,879,829 | 0.46× |
| `growth/direct/return/64/65/8` | 1,125,847 | 524,476 | 0.47× | 1,176,475 | 572,944 | 0.49× |
| `growth/direct/return/64/129/1` | 7,898,305 | 3,575,208 | 0.45× | 7,948,933 | 3,623,676 | 0.46× |
| `growth/echo_edited/length/0/0/1` | 63,395 | 10,482 | 0.17× | 114,799 | 61,210 | 0.53× |
| `growth/echo_edited/length/8/0/1` | 429,046 | 364,686 | 0.85× | 480,450 | 415,414 | 0.86× |
| `growth/echo_edited/length/8/33/255` | 63,395 | 10,482 | 0.17× | 114,799 | 61,210 | 0.53× |
| `growth/echo_edited/length/16/65/2` | 429,585 | 364,794 | 0.85× | 480,989 | 415,522 | 0.86× |
| `growth/echo_edited/length/32/129/1` | 1,529,506 | 1,333,294 | 0.87× | 1,580,910 | 1,384,022 | 0.88× |
| `growth/echo_edited/length/64/65/8` | 429,664 | 364,830 | 0.85× | 481,068 | 415,558 | 0.86× |
| `growth/echo_edited/length/64/129/1` | 2,995,452 | 2,624,455 | 0.88× | 3,046,856 | 2,675,183 | 0.88× |
| `growth/echo_edited/return/0/0/1` | 150,480 | 10,883 | 0.07× | 201,884 | 61,611 | 0.31× |
| `growth/echo_edited/return/8/0/1` | 1,168,618 | 584,466 | 0.50× | 1,220,022 | 635,194 | 0.52× |
| `growth/echo_edited/return/8/33/255` | 150,480 | 10,883 | 0.07× | 201,884 | 61,611 | 0.31× |
| `growth/echo_edited/return/16/65/2` | 1,170,320 | 606,044 | 0.52× | 1,221,724 | 656,772 | 0.54× |
| `growth/echo_edited/return/32/129/1` | 4,206,561 | 2,158,389 | 0.51× | 4,257,965 | 2,209,117 | 0.52× |
| `growth/echo_edited/return/64/65/8` | 1,170,439 | 606,276 | 0.52× | 1,221,843 | 657,004 | 0.54× |
| `growth/echo_edited/return/64/129/1` | 8,255,251 | 4,229,218 | 0.51× | 8,306,655 | 4,279,946 | 0.52× |
| `growth/echo/length/0/0/1` | 63,395 | 10,482 | 0.17× | 114,799 | 61,210 | 0.53× |
| `growth/echo/length/8/0/1` | 429,046 | 364,686 | 0.85× | 480,450 | 415,414 | 0.86× |
| `growth/echo/length/8/33/255` | 63,395 | 10,482 | 0.17× | 114,799 | 61,210 | 0.53× |
| `growth/echo/length/16/65/2` | 429,585 | 364,794 | 0.85× | 480,989 | 415,522 | 0.86× |
| `growth/echo/length/32/129/1` | 1,529,506 | 1,333,294 | 0.87× | 1,580,910 | 1,384,022 | 0.88× |
| `growth/echo/length/64/65/8` | 429,664 | 364,830 | 0.85× | 481,068 | 415,558 | 0.86× |
| `growth/echo/length/64/129/1` | 2,995,452 | 2,624,455 | 0.88× | 3,046,856 | 2,675,183 | 0.88× |
| `growth/echo/return/0/0/1` | 150,480 | 10,883 | 0.07× | 201,884 | 61,611 | 0.31× |
| `growth/echo/return/8/0/1` | 1,168,618 | 584,466 | 0.50× | 1,220,022 | 635,194 | 0.52× |
| `growth/echo/return/8/33/255` | 150,480 | 10,883 | 0.07× | 201,884 | 61,611 | 0.31× |
| `growth/echo/return/16/65/2` | 1,170,320 | 606,044 | 0.52× | 1,221,724 | 656,772 | 0.54× |
| `growth/echo/return/32/129/1` | 4,206,561 | 2,158,389 | 0.51× | 4,257,965 | 2,209,117 | 0.52× |
| `growth/echo/return/64/65/8` | 1,170,439 | 606,276 | 0.52× | 1,221,843 | 657,004 | 0.54× |
| `growth/echo/return/64/129/1` | 8,255,251 | 4,229,218 | 0.51× | 8,306,655 | 4,279,946 | 0.52× |
| `growth/edited/length/0/0/1` | 63,395 | 10,482 | 0.17× | 114,023 | 58,950 | 0.52× |
| `growth/edited/length/8/0/1` | 384,550 | 292,270 | 0.76× | 435,178 | 340,738 | 0.78× |
| `growth/edited/length/8/33/255` | 63,395 | 10,482 | 0.17× | 114,023 | 58,950 | 0.52× |
| `growth/edited/length/16/65/2` | 385,017 | 292,270 | 0.76× | 435,645 | 340,738 | 0.78× |
| `growth/edited/length/32/129/1` | 1,351,030 | 1,042,846 | 0.77× | 1,401,658 | 1,091,314 | 0.78× |
| `growth/edited/length/64/65/8` | 385,072 | 292,270 | 0.76× | 435,700 | 340,738 | 0.78× |
| `growth/edited/length/64/129/1` | 2,638,506 | 2,043,614 | 0.77× | 2,689,134 | 2,092,082 | 0.78× |
| `growth/edited/return/0/0/1` | 150,480 | 10,883 | 0.07× | 201,108 | 59,351 | 0.30× |
| `growth/edited/return/8/0/1` | 1,124,122 | 503,082 | 0.45× | 1,174,750 | 551,550 | 0.47× |
| `growth/edited/return/8/33/255` | 150,480 | 10,883 | 0.07× | 201,108 | 59,351 | 0.30× |
| `growth/edited/return/16/65/2` | 1,125,752 | 524,388 | 0.47× | 1,176,380 | 572,856 | 0.49× |
| `growth/edited/return/32/129/1` | 4,028,085 | 1,831,361 | 0.45× | 4,078,713 | 1,879,829 | 0.46× |
| `growth/edited/return/64/65/8` | 1,125,847 | 524,476 | 0.47× | 1,176,475 | 572,944 | 0.49× |
| `growth/edited/return/64/129/1` | 7,898,305 | 3,575,208 | 0.45× | 7,948,933 | 3,623,676 | 0.46× |
| `growth/helper/length/0/0/1` | 63,395 | 10,482 | 0.17× | 114,023 | 58,950 | 0.52× |
| `growth/helper/length/8/0/1` | 384,550 | 292,270 | 0.76× | 435,178 | 340,738 | 0.78× |
| `growth/helper/length/8/33/255` | 63,395 | 10,482 | 0.17× | 114,023 | 58,950 | 0.52× |
| `growth/helper/length/16/65/2` | 385,017 | 292,270 | 0.76× | 435,645 | 340,738 | 0.78× |
| `growth/helper/length/32/129/1` | 1,351,030 | 1,042,846 | 0.77× | 1,401,658 | 1,091,314 | 0.78× |
| `growth/helper/length/64/65/8` | 385,072 | 292,270 | 0.76× | 435,700 | 340,738 | 0.78× |
| `growth/helper/length/64/129/1` | 2,638,506 | 2,043,614 | 0.77× | 2,689,134 | 2,092,082 | 0.78× |
| `growth/helper/return/0/0/1` | 150,480 | 10,883 | 0.07× | 201,108 | 59,351 | 0.30× |
| `growth/helper/return/8/0/1` | 1,124,122 | 503,082 | 0.45× | 1,174,750 | 551,550 | 0.47× |
| `growth/helper/return/8/33/255` | 150,480 | 10,883 | 0.07× | 201,108 | 59,351 | 0.30× |
| `growth/helper/return/16/65/2` | 1,125,752 | 524,388 | 0.47× | 1,176,380 | 572,856 | 0.49× |
| `growth/helper/return/32/129/1` | 4,028,085 | 1,831,361 | 0.45× | 4,078,713 | 1,879,829 | 0.46× |
| `growth/helper/return/64/65/8` | 1,125,847 | 524,476 | 0.47× | 1,176,475 | 572,944 | 0.49× |
| `growth/helper/return/64/129/1` | 7,898,305 | 3,575,208 | 0.45× | 7,948,933 | 3,623,676 | 0.46× |
| `layout/decode/dynamic/field_first/0` | 1,286,890 | 75,337 | 0.06× | 1,422,002 | 202,025 | 0.14× |
| `layout/decode/dynamic/field_first/1` | 381,240 | 75,034 | 0.20× | 516,352 | 201,722 | 0.39× |
| `layout/decode/dynamic/field_first/31` | 1,292,475 | 75,427 | 0.06× | 1,427,587 | 202,115 | 0.14× |
| `layout/decode/dynamic/field_first/32` | 1,297,980 | 75,427 | 0.06× | 1,433,092 | 202,115 | 0.14× |
| `layout/decode/dynamic/field_first/33` | 1,303,550 | 75,501 | 0.06× | 1,438,662 | 202,189 | 0.14× |
| `layout/decode/dynamic/field_first/65` | 2,020,153 | 75,950 | 0.04× | 2,155,265 | 202,638 | 0.09× |
| `layout/decode/dynamic/field_first/129` | 1,309,343 | 75,720 | 0.06× | 1,444,455 | 202,408 | 0.14× |
| `layout/decode/dynamic/field_last/0` | 1,293,370 | 75,337 | 0.06× | 1,429,118 | 202,109 | 0.14× |
| `layout/decode/dynamic/field_last/1` | 387,717 | 75,034 | 0.19× | 523,465 | 201,806 | 0.39× |
| `layout/decode/dynamic/field_last/31` | 1,298,936 | 75,411 | 0.06× | 1,434,684 | 202,183 | 0.14× |
| `layout/decode/dynamic/field_last/32` | 1,304,441 | 75,411 | 0.06× | 1,440,189 | 202,183 | 0.14× |
| `layout/decode/dynamic/field_last/33` | 1,310,008 | 75,486 | 0.06× | 1,445,756 | 202,258 | 0.14× |
| `layout/decode/dynamic/field_last/65` | 2,026,592 | 75,918 | 0.04× | 2,162,340 | 202,690 | 0.09× |
| `layout/decode/dynamic/field_last/129` | 1,315,698 | 75,657 | 0.06× | 1,451,446 | 202,429 | 0.14× |
| `layout/decode/dynamic/first/0` | 1,252,572 | 48,946 | 0.04× | 1,384,824 | 160,926 | 0.12× |
| `layout/decode/dynamic/first/1` | 346,919 | 48,643 | 0.14× | 479,171 | 160,623 | 0.34× |
| `layout/decode/dynamic/first/31` | 1,258,138 | 49,020 | 0.04× | 1,390,390 | 161,000 | 0.12× |
| `layout/decode/dynamic/first/32` | 1,263,643 | 49,020 | 0.04× | 1,395,895 | 161,000 | 0.12× |
| `layout/decode/dynamic/first/33` | 1,269,210 | 49,095 | 0.04× | 1,401,462 | 161,075 | 0.11× |
| `layout/decode/dynamic/first/65` | 1,985,794 | 49,526 | 0.02× | 2,118,046 | 161,506 | 0.08× |
| `layout/decode/dynamic/first/129` | 1,274,900 | 49,266 | 0.04× | 1,407,152 | 161,246 | 0.11× |
| `layout/decode/dynamic/iterate/0` | 1,341,112 | 23,172 | 0.02× | 1,473,520 | 119,872 | 0.08× |
| `layout/decode/dynamic/iterate/1` | 349,939 | 22,871 | 0.07× | 482,347 | 119,571 | 0.25× |
| `layout/decode/dynamic/iterate/31` | 1,346,678 | 23,246 | 0.02× | 1,479,086 | 119,946 | 0.08× |
| `layout/decode/dynamic/iterate/32` | 1,352,183 | 23,246 | 0.02× | 1,484,591 | 119,946 | 0.08× |
| `layout/decode/dynamic/iterate/33` | 1,357,750 | 23,321 | 0.02× | 1,490,158 | 120,021 | 0.08× |
| `layout/decode/dynamic/iterate/65` | 2,138,474 | 23,751 | 0.01× | 2,270,882 | 120,451 | 0.05× |
| `layout/decode/dynamic/iterate/129` | 1,363,440 | 23,491 | 0.02× | 1,495,848 | 120,191 | 0.08× |
| `layout/decode/dynamic/last/0` | 1,252,572 | 48,946 | 0.04× | 1,384,824 | 160,926 | 0.12× |
| `layout/decode/dynamic/last/1` | 346,919 | 48,643 | 0.14× | 479,171 | 160,623 | 0.34× |
| `layout/decode/dynamic/last/31` | 1,258,138 | 49,020 | 0.04× | 1,390,390 | 161,000 | 0.12× |
| `layout/decode/dynamic/last/32` | 1,263,643 | 49,020 | 0.04× | 1,395,895 | 161,000 | 0.12× |
| `layout/decode/dynamic/last/33` | 1,269,210 | 49,095 | 0.04× | 1,401,462 | 161,075 | 0.11× |
| `layout/decode/dynamic/last/65` | 1,985,794 | 49,526 | 0.02× | 2,118,046 | 161,506 | 0.08× |
| `layout/decode/dynamic/last/129` | 1,274,900 | 49,266 | 0.04× | 1,407,152 | 161,246 | 0.11× |
| `layout/decode/dynamic/middle/0` | 1,252,572 | 48,946 | 0.04× | 1,384,824 | 160,926 | 0.12× |
| `layout/decode/dynamic/middle/1` | 346,919 | 48,643 | 0.14× | 479,171 | 160,623 | 0.34× |
| `layout/decode/dynamic/middle/31` | 1,258,138 | 49,020 | 0.04× | 1,390,390 | 161,000 | 0.12× |
| `layout/decode/dynamic/middle/32` | 1,263,643 | 49,020 | 0.04× | 1,395,895 | 161,000 | 0.12× |
| `layout/decode/dynamic/middle/33` | 1,269,210 | 49,095 | 0.04× | 1,401,462 | 161,075 | 0.11× |
| `layout/decode/dynamic/middle/65` | 1,985,794 | 49,526 | 0.02× | 2,118,046 | 161,506 | 0.08× |
| `layout/decode/dynamic/middle/129` | 1,274,900 | 49,266 | 0.04× | 1,407,152 | 161,246 | 0.11× |
| `layout/decode/dynamic/reencode/0` | 1,219,508 | 23,362 | 0.02× | 1,351,952 | 118,762 | 0.09× |
| `layout/decode/dynamic/reencode/1` | 345,733 | 22,632 | 0.07× | 478,177 | 118,032 | 0.25× |
| `layout/decode/dynamic/reencode/31` | 1,225,193 | 23,517 | 0.02× | 1,357,637 | 118,917 | 0.09× |
| `layout/decode/dynamic/reencode/32` | 1,230,698 | 23,517 | 0.02× | 1,363,142 | 118,917 | 0.09× |
| `layout/decode/dynamic/reencode/33` | 1,236,384 | 23,674 | 0.02× | 1,368,828 | 119,074 | 0.09× |
| `layout/decode/dynamic/reencode/65` | 1,929,479 | 24,704 | 0.01× | 2,061,923 | 120,104 | 0.06× |
| `layout/decode/dynamic/reencode/129` | 1,242,443 | 24,097 | 0.02× | 1,374,887 | 119,497 | 0.09× |
| `layout/decode/dynamic/validate/0` | 1,219,508 | 23,362 | 0.02× | 1,351,952 | 118,762 | 0.09× |
| `layout/decode/dynamic/validate/1` | 345,733 | 22,632 | 0.07× | 478,177 | 118,032 | 0.25× |
| `layout/decode/dynamic/validate/31` | 1,225,193 | 23,517 | 0.02× | 1,357,637 | 118,917 | 0.09× |
| `layout/decode/dynamic/validate/32` | 1,230,698 | 23,517 | 0.02× | 1,363,142 | 118,917 | 0.09× |
| `layout/decode/dynamic/validate/33` | 1,236,384 | 23,674 | 0.02× | 1,368,828 | 119,074 | 0.09× |
| `layout/decode/dynamic/validate/65` | 1,929,479 | 24,704 | 0.01× | 2,061,923 | 120,104 | 0.06× |
| `layout/decode/dynamic/validate/129` | 1,242,443 | 24,097 | 0.02× | 1,374,887 | 119,497 | 0.09× |
| `layout/decode/fixed/field_first/0` | 1,286,077 | 63,906 | 0.05× | 1,396,657 | 157,538 | 0.11× |
| `layout/decode/fixed/field_first/31` | 1,291,662 | 63,970 | 0.05× | 1,402,242 | 157,602 | 0.11× |
| `layout/decode/fixed/field_first/32` | 1,297,167 | 63,970 | 0.05× | 1,407,747 | 157,602 | 0.11× |
| `layout/decode/fixed/field_first/33` | 1,302,736 | 64,031 | 0.05× | 1,413,316 | 157,663 | 0.11× |
| `layout/decode/fixed/field_first/129` | 1,308,530 | 64,263 | 0.05× | 1,419,110 | 157,895 | 0.11× |
| `layout/decode/fixed/field_last/0` | 1,292,557 | 63,906 | 0.05× | 1,403,773 | 157,598 | 0.11× |
| `layout/decode/fixed/field_last/31` | 1,298,123 | 63,954 | 0.05× | 1,409,339 | 157,646 | 0.11× |
| `layout/decode/fixed/field_last/32` | 1,303,628 | 63,954 | 0.05× | 1,414,844 | 157,646 | 0.11× |
| `layout/decode/fixed/field_last/33` | 1,309,195 | 64,016 | 0.05× | 1,420,411 | 157,708 | 0.11× |
| `layout/decode/fixed/field_last/129` | 1,314,885 | 64,200 | 0.05× | 1,426,101 | 157,892 | 0.11× |
| `layout/decode/fixed/first/0` | 1,251,759 | 37,515 | 0.03× | 1,359,339 | 120,623 | 0.09× |
| `layout/decode/fixed/first/31` | 1,257,325 | 37,563 | 0.03× | 1,364,905 | 120,671 | 0.09× |
| `layout/decode/fixed/first/32` | 1,262,830 | 37,563 | 0.03× | 1,370,410 | 120,671 | 0.09× |
| `layout/decode/fixed/first/33` | 1,268,397 | 37,625 | 0.03× | 1,375,977 | 120,733 | 0.09× |
| `layout/decode/fixed/first/129` | 1,274,087 | 37,809 | 0.03× | 1,381,667 | 120,917 | 0.09× |
| `layout/decode/fixed/iterate/0` | 1,340,299 | 11,741 | 0.01× | 1,448,023 | 83,813 | 0.06× |
| `layout/decode/fixed/iterate/31` | 1,345,865 | 11,789 | 0.01× | 1,453,589 | 83,861 | 0.06× |
| `layout/decode/fixed/iterate/32` | 1,351,370 | 11,789 | 0.01× | 1,459,094 | 83,861 | 0.06× |
| `layout/decode/fixed/iterate/33` | 1,356,937 | 11,851 | 0.01× | 1,464,661 | 83,923 | 0.06× |
| `layout/decode/fixed/iterate/129` | 1,362,627 | 12,034 | 0.01× | 1,470,351 | 84,106 | 0.06× |
| `layout/decode/fixed/last/0` | 1,251,759 | 37,515 | 0.03× | 1,359,339 | 120,623 | 0.09× |
| `layout/decode/fixed/last/31` | 1,257,325 | 37,563 | 0.03× | 1,364,905 | 120,671 | 0.09× |
| `layout/decode/fixed/last/32` | 1,262,830 | 37,563 | 0.03× | 1,370,410 | 120,671 | 0.09× |
| `layout/decode/fixed/last/33` | 1,268,397 | 37,625 | 0.03× | 1,375,977 | 120,733 | 0.09× |
| `layout/decode/fixed/last/129` | 1,274,087 | 37,809 | 0.03× | 1,381,667 | 120,917 | 0.09× |
| `layout/decode/fixed/middle/0` | 1,251,759 | 37,515 | 0.03× | 1,359,339 | 120,623 | 0.09× |
| `layout/decode/fixed/middle/31` | 1,257,325 | 37,563 | 0.03× | 1,364,905 | 120,671 | 0.09× |
| `layout/decode/fixed/middle/32` | 1,262,830 | 37,563 | 0.03× | 1,370,410 | 120,671 | 0.09× |
| `layout/decode/fixed/middle/33` | 1,268,397 | 37,625 | 0.03× | 1,375,977 | 120,733 | 0.09× |
| `layout/decode/fixed/middle/129` | 1,274,087 | 37,809 | 0.03× | 1,381,667 | 120,917 | 0.09× |
| `layout/decode/fixed/reencode/0` | 1,218,671 | 11,915 | 0.01× | 1,326,559 | 83,087 | 0.06× |
| `layout/decode/fixed/reencode/31` | 1,224,356 | 12,044 | 0.01× | 1,332,244 | 83,216 | 0.06× |
| `layout/decode/fixed/reencode/32` | 1,229,861 | 12,044 | 0.01× | 1,337,749 | 83,216 | 0.06× |
| `layout/decode/fixed/reencode/33` | 1,235,547 | 12,188 | 0.01× | 1,343,435 | 83,360 | 0.06× |
| `layout/decode/fixed/reencode/129` | 1,241,604 | 12,623 | 0.01× | 1,349,492 | 83,795 | 0.06× |
| `layout/decode/fixed/validate/0` | 1,218,671 | 11,915 | 0.01× | 1,326,559 | 83,087 | 0.06× |
| `layout/decode/fixed/validate/31` | 1,224,356 | 12,044 | 0.01× | 1,332,244 | 83,216 | 0.06× |
| `layout/decode/fixed/validate/32` | 1,229,861 | 12,044 | 0.01× | 1,337,749 | 83,216 | 0.06× |
| `layout/decode/fixed/validate/33` | 1,235,547 | 12,188 | 0.01× | 1,343,435 | 83,360 | 0.06× |
| `layout/decode/fixed/validate/129` | 1,241,604 | 12,623 | 0.01× | 1,349,492 | 83,795 | 0.06× |
| `layout/decode/nested/field_first/0` | 1,302,911 | 75,386 | 0.06× | 1,443,823 | 206,078 | 0.14× |
| `layout/decode/nested/field_first/1` | 397,261 | 75,082 | 0.19× | 538,173 | 205,774 | 0.38× |
| `layout/decode/nested/field_first/31` | 1,308,496 | 75,476 | 0.06× | 1,449,408 | 206,168 | 0.14× |
| `layout/decode/nested/field_first/32` | 1,314,001 | 75,476 | 0.06× | 1,454,913 | 206,168 | 0.14× |
| `layout/decode/nested/field_first/33` | 1,319,571 | 75,550 | 0.06× | 1,460,483 | 206,242 | 0.14× |
| `layout/decode/nested/field_first/65` | 2,036,175 | 75,999 | 0.04× | 2,177,087 | 206,691 | 0.09× |
| `layout/decode/nested/field_first/129` | 1,325,365 | 75,770 | 0.06× | 1,466,277 | 206,462 | 0.14× |
| `layout/decode/nested/field_last/0` | 1,309,391 | 75,386 | 0.06× | 1,450,939 | 206,162 | 0.14× |
| `layout/decode/nested/field_last/1` | 403,738 | 75,082 | 0.19× | 545,286 | 205,858 | 0.38× |
| `layout/decode/nested/field_last/31` | 1,314,958 | 75,460 | 0.06× | 1,456,506 | 206,236 | 0.14× |
| `layout/decode/nested/field_last/32` | 1,320,463 | 75,460 | 0.06× | 1,462,011 | 206,236 | 0.14× |
| `layout/decode/nested/field_last/33` | 1,326,029 | 75,535 | 0.06× | 1,467,577 | 206,311 | 0.14× |
| `layout/decode/nested/field_last/65` | 2,042,614 | 75,968 | 0.04× | 2,184,162 | 206,744 | 0.09× |
| `layout/decode/nested/field_last/129` | 1,331,720 | 75,707 | 0.06× | 1,473,268 | 206,483 | 0.14× |
| `layout/decode/nested/first/0` | 1,268,593 | 48,995 | 0.04× | 1,406,517 | 164,979 | 0.12× |
| `layout/decode/nested/first/1` | 362,940 | 48,692 | 0.13× | 500,864 | 164,676 | 0.33× |
| `layout/decode/nested/first/31` | 1,274,160 | 49,069 | 0.04× | 1,412,084 | 165,053 | 0.12× |
| `layout/decode/nested/first/32` | 1,279,665 | 49,069 | 0.04× | 1,417,589 | 165,053 | 0.12× |
| `layout/decode/nested/first/33` | 1,285,231 | 49,144 | 0.04× | 1,423,155 | 165,128 | 0.12× |
| `layout/decode/nested/first/65` | 2,001,816 | 49,576 | 0.02× | 2,139,740 | 165,560 | 0.08× |
| `layout/decode/nested/first/129` | 1,290,922 | 49,315 | 0.04× | 1,428,846 | 165,299 | 0.12× |
| `layout/decode/nested/iterate/0` | 1,357,133 | 23,221 | 0.02× | 1,495,189 | 123,757 | 0.08× |
| `layout/decode/nested/iterate/1` | 365,960 | 22,919 | 0.06× | 504,016 | 123,455 | 0.24× |
| `layout/decode/nested/iterate/31` | 1,362,700 | 23,295 | 0.02× | 1,500,756 | 123,831 | 0.08× |
| `layout/decode/nested/iterate/32` | 1,368,205 | 23,295 | 0.02× | 1,506,261 | 123,831 | 0.08× |
| `layout/decode/nested/iterate/33` | 1,373,771 | 23,370 | 0.02× | 1,511,827 | 123,906 | 0.08× |
| `layout/decode/nested/iterate/65` | 2,154,496 | 23,801 | 0.01× | 2,292,552 | 124,337 | 0.05× |
| `layout/decode/nested/iterate/129` | 1,379,462 | 23,541 | 0.02× | 1,517,518 | 124,077 | 0.08× |
| `layout/decode/nested/last/0` | 1,268,593 | 48,995 | 0.04× | 1,406,517 | 164,979 | 0.12× |
| `layout/decode/nested/last/1` | 362,940 | 48,692 | 0.13× | 500,864 | 164,676 | 0.33× |
| `layout/decode/nested/last/31` | 1,274,160 | 49,069 | 0.04× | 1,412,084 | 165,053 | 0.12× |
| `layout/decode/nested/last/32` | 1,279,665 | 49,069 | 0.04× | 1,417,589 | 165,053 | 0.12× |
| `layout/decode/nested/last/33` | 1,285,231 | 49,144 | 0.04× | 1,423,155 | 165,128 | 0.12× |
| `layout/decode/nested/last/65` | 2,001,816 | 49,576 | 0.02× | 2,139,740 | 165,560 | 0.08× |
| `layout/decode/nested/last/129` | 1,290,922 | 49,315 | 0.04× | 1,428,846 | 165,299 | 0.12× |
| `layout/decode/nested/middle/0` | 1,268,593 | 48,995 | 0.04× | 1,406,517 | 164,979 | 0.12× |
| `layout/decode/nested/middle/1` | 362,940 | 48,692 | 0.13× | 500,864 | 164,676 | 0.33× |
| `layout/decode/nested/middle/31` | 1,274,160 | 49,069 | 0.04× | 1,412,084 | 165,053 | 0.12× |
| `layout/decode/nested/middle/32` | 1,279,665 | 49,069 | 0.04× | 1,417,589 | 165,053 | 0.12× |
| `layout/decode/nested/middle/33` | 1,285,231 | 49,144 | 0.04× | 1,423,155 | 165,128 | 0.12× |
| `layout/decode/nested/middle/65` | 2,001,816 | 49,576 | 0.02× | 2,139,740 | 165,560 | 0.08× |
| `layout/decode/nested/middle/129` | 1,290,922 | 49,315 | 0.04× | 1,428,846 | 165,299 | 0.12× |
| `layout/decode/nested/reencode/0` | 1,235,624 | 23,476 | 0.02× | 1,373,844 | 122,712 | 0.09× |
| `layout/decode/nested/reencode/1` | 361,842 | 22,742 | 0.06× | 500,062 | 121,978 | 0.24× |
| `layout/decode/nested/reencode/31` | 1,241,310 | 23,632 | 0.02× | 1,379,530 | 122,868 | 0.09× |
| `layout/decode/nested/reencode/32` | 1,246,815 | 23,632 | 0.02× | 1,385,035 | 122,868 | 0.09× |
| `layout/decode/nested/reencode/33` | 1,252,502 | 23,789 | 0.02× | 1,390,722 | 123,025 | 0.09× |
| `layout/decode/nested/reencode/65` | 1,945,606 | 24,824 | 0.01× | 2,083,826 | 124,060 | 0.06× |
| `layout/decode/nested/reencode/129` | 1,258,564 | 24,214 | 0.02× | 1,396,784 | 123,450 | 0.09× |
| `layout/decode/nested/validate/0` | 1,235,624 | 23,476 | 0.02× | 1,373,844 | 122,712 | 0.09× |
| `layout/decode/nested/validate/1` | 361,842 | 22,742 | 0.06× | 500,062 | 121,978 | 0.24× |
| `layout/decode/nested/validate/31` | 1,241,310 | 23,632 | 0.02× | 1,379,530 | 122,868 | 0.09× |
| `layout/decode/nested/validate/32` | 1,246,815 | 23,632 | 0.02× | 1,385,035 | 122,868 | 0.09× |
| `layout/decode/nested/validate/33` | 1,252,502 | 23,789 | 0.02× | 1,390,722 | 123,025 | 0.09× |
| `layout/decode/nested/validate/65` | 1,945,606 | 24,824 | 0.01× | 2,083,826 | 124,060 | 0.06× |
| `layout/decode/nested/validate/129` | 1,258,564 | 24,214 | 0.02× | 1,396,784 | 123,450 | 0.09× |
| `layout/invalid/dynamic/canonical` | 1,263,991 | 67,740 | 0.05× | 1,402,703 | 170,832 | 0.12× |
| `layout/invalid/dynamic/left_padding` | 1,164,124 | 41,263 | 0.04× | 1,302,836 | 144,355 | 0.11× |
| `layout/invalid/dynamic/narrow` | 1,064,441 | 45,068 | 0.04× | 1,203,153 | 148,160 | 0.12× |
| `layout/invalid/dynamic/right_padding` | 1,255,684 | 37,458 | 0.03× | 1,394,396 | 140,550 | 0.10× |
| `layout/invalid/dynamic/row_alias` | 1,074,703 | 29,848 | 0.03× | 1,213,415 | 132,940 | 0.11× |
| `layout/invalid/dynamic/tail_alias` | 1,190,196 | 33,653 | 0.03× | 1,328,908 | 136,745 | 0.10× |
| `layout/invalid/dynamic/trailing` | 1,294,498 | 22,250 | 0.02× | 1,433,210 | 125,342 | 0.09× |
| `layout/invalid/dynamic/truncated` | 1,249,994 | 26,031 | 0.02× | 1,388,706 | 129,123 | 0.09× |
| `layout/invalid/fixed/canonical` | 1,263,178 | 67,727 | 0.05× | 1,400,886 | 169,723 | 0.12× |
| `layout/invalid/fixed/left_padding` | 1,163,311 | 41,251 | 0.04× | 1,301,019 | 143,247 | 0.11× |
| `layout/invalid/fixed/narrow` | 1,063,628 | 45,056 | 0.04× | 1,201,336 | 147,052 | 0.12× |
| `layout/invalid/fixed/right_padding` | 1,254,871 | 37,446 | 0.03× | 1,392,579 | 139,442 | 0.10× |
| `layout/invalid/fixed/row_alias` | 1,073,890 | 29,836 | 0.03× | 1,211,598 | 131,832 | 0.11× |
| `layout/invalid/fixed/tail_alias` | 1,189,383 | 33,641 | 0.03× | 1,327,091 | 135,637 | 0.10× |
| `layout/invalid/fixed/trailing` | 1,293,685 | 22,238 | 0.02× | 1,431,393 | 124,234 | 0.09× |
| `layout/invalid/fixed/truncated` | 1,249,181 | 26,019 | 0.02× | 1,386,889 | 128,015 | 0.09× |
| `layout/invalid/nested/canonical` | 1,280,012 | 71,594 | 0.06× | 1,436,524 | 189,406 | 0.13× |
| `layout/invalid/nested/group_alias` | 89,142 | 29,897 | 0.34× | 245,654 | 147,709 | 0.60× |
| `layout/invalid/nested/left_padding` | 1,180,145 | 45,117 | 0.04× | 1,336,657 | 162,929 | 0.12× |
| `layout/invalid/nested/narrow` | 1,080,462 | 48,922 | 0.05× | 1,236,974 | 166,734 | 0.13× |
| `layout/invalid/nested/right_padding` | 1,271,705 | 41,312 | 0.03× | 1,428,217 | 159,124 | 0.11× |
| `layout/invalid/nested/row_alias` | 1,090,724 | 33,702 | 0.03× | 1,247,236 | 151,514 | 0.12× |
| `layout/invalid/nested/tail_alias` | 1,206,217 | 37,507 | 0.03× | 1,362,729 | 155,319 | 0.11× |
| `layout/invalid/nested/trailing` | 1,316,025 | 22,299 | 0.02× | 1,472,537 | 140,111 | 0.10× |
| `layout/invalid/nested/truncated` | 1,271,520 | 26,080 | 0.02× | 1,428,032 | 143,892 | 0.10× |
| `layout/pack/call/0/0/0` | 81,780 | 20,798 | 0.25× | 127,916 | 79,022 | 0.62× |
| `layout/pack/call/1/31/32` | 213,466 | 60,396 | 0.28× | 259,602 | 118,620 | 0.46× |
| `layout/pack/call/8/0/0` | 1,134,505 | 229,297 | 0.20× | 1,180,641 | 287,521 | 0.24× |
| `layout/pack/call/8/0/33` | 1,135,062 | 229,854 | 0.20× | 1,181,198 | 288,078 | 0.24× |
| `layout/pack/call/8/33/0` | 1,135,645 | 279,335 | 0.25× | 1,181,781 | 337,559 | 0.29× |
| `layout/pack/call/8/33/33` | 1,136,205 | 279,896 | 0.25× | 1,182,341 | 338,120 | 0.29× |
| `layout/pack/call/24/65/129` | 3,252,303 | 650,347 | 0.20× | 3,298,439 | 708,571 | 0.21× |
| `layout/pack/filtered/0/0/0` | 76,206 | 6,786 | 0.09× | 122,766 | 59,362 | 0.48× |
| `layout/pack/filtered/1/31/32` | 238,272 | 45,899 | 0.19× | 284,832 | 98,475 | 0.35× |
| `layout/pack/filtered/8/0/0` | 1,372,067 | 218,337 | 0.16× | 1,418,627 | 270,913 | 0.19× |
| `layout/pack/filtered/8/0/33` | 1,372,576 | 218,846 | 0.16× | 1,419,136 | 271,422 | 0.19× |
| `layout/pack/filtered/8/33/0` | 1,373,111 | 268,279 | 0.20× | 1,419,671 | 320,855 | 0.23× |
| `layout/pack/filtered/8/33/33` | 1,373,623 | 268,792 | 0.20× | 1,420,183 | 321,368 | 0.23× |
| `layout/pack/filtered/24/65/129` | 3,975,129 | 637,707 | 0.16× | 4,021,689 | 690,283 | 0.17× |
| `layout/pack/hash/0/0/0` | 64,501 | 8,308 | 0.13× | 108,669 | 60,272 | 0.55× |
| `layout/pack/hash/1/31/32` | 196,047 | 47,727 | 0.24× | 240,215 | 99,691 | 0.42× |
| `layout/pack/hash/8/0/0` | 1,116,319 | 210,666 | 0.19× | 1,160,487 | 262,630 | 0.23× |
| `layout/pack/hash/8/0/33` | 1,116,738 | 211,085 | 0.19× | 1,160,906 | 263,049 | 0.23× |
| `layout/pack/hash/8/33/0` | 1,117,181 | 260,425 | 0.23× | 1,161,349 | 312,389 | 0.27× |
| `layout/pack/hash/8/33/33` | 1,117,601 | 260,845 | 0.23× | 1,161,769 | 312,809 | 0.27× |
| `layout/pack/hash/24/65/129` | 3,228,115 | 625,694 | 0.19× | 3,272,283 | 677,658 | 0.21× |
| `layout/pack/helper/0/0/0` | 76,206 | 6,786 | 0.09× | 121,566 | 59,362 | 0.49× |
| `layout/pack/helper/1/31/32` | 207,838 | 45,899 | 0.22× | 253,198 | 98,475 | 0.39× |
| `layout/pack/helper/8/0/0` | 1,128,595 | 218,337 | 0.19× | 1,173,955 | 270,913 | 0.23× |
| `layout/pack/helper/8/0/33` | 1,129,104 | 218,846 | 0.19× | 1,174,464 | 271,422 | 0.23× |
| `layout/pack/helper/8/33/0` | 1,129,639 | 268,279 | 0.24× | 1,174,999 | 320,855 | 0.27× |
| `layout/pack/helper/8/33/33` | 1,130,151 | 268,792 | 0.24× | 1,175,511 | 321,368 | 0.27× |
| `layout/pack/helper/24/65/129` | 3,244,713 | 637,707 | 0.20× | 3,290,073 | 690,283 | 0.21× |
| `layout/pack/return/0/0/0` | 76,206 | 6,786 | 0.09× | 121,566 | 59,362 | 0.49× |
| `layout/pack/return/1/31/32` | 207,838 | 45,899 | 0.22× | 253,198 | 98,475 | 0.39× |
| `layout/pack/return/8/0/0` | 1,128,595 | 218,337 | 0.19× | 1,173,955 | 270,913 | 0.23× |
| `layout/pack/return/8/0/33` | 1,129,104 | 218,846 | 0.19× | 1,174,464 | 271,422 | 0.23× |
| `layout/pack/return/8/33/0` | 1,129,639 | 268,279 | 0.24× | 1,174,999 | 320,855 | 0.27× |
| `layout/pack/return/8/33/33` | 1,130,151 | 268,792 | 0.24× | 1,175,511 | 321,368 | 0.27× |
| `layout/pack/return/24/65/129` | 3,244,713 | 637,707 | 0.20× | 3,290,073 | 690,283 | 0.21× |
| `layout/pack/reuse/0/0/0` | 80,295 | 6,786 | 0.08× | 126,067 | 59,362 | 0.47× |
| `layout/pack/reuse/1/31/32` | 211,927 | 45,899 | 0.22× | 257,699 | 98,475 | 0.38× |
| `layout/pack/reuse/8/0/0` | 1,132,684 | 218,337 | 0.19× | 1,178,456 | 270,913 | 0.23× |
| `layout/pack/reuse/8/0/33` | 1,133,193 | 218,846 | 0.19× | 1,178,965 | 271,422 | 0.23× |
| `layout/pack/reuse/8/33/0` | 1,133,728 | 268,279 | 0.24× | 1,179,500 | 320,855 | 0.27× |
| `layout/pack/reuse/8/33/33` | 1,134,240 | 268,792 | 0.24× | 1,180,012 | 321,368 | 0.27× |
| `layout/pack/reuse/24/65/129` | 3,248,802 | 637,707 | 0.20× | 3,294,574 | 690,283 | 0.21× |
| `layout/pack/revert/0/0/0` | 75,790 | 6,373 | 0.08× | 121,150 | 58,949 | 0.49× |
| `layout/pack/revert/1/31/32` | 207,282 | 45,347 | 0.22× | 252,642 | 97,923 | 0.39× |
| `layout/pack/revert/8/0/0` | 1,127,271 | 217,011 | 0.19× | 1,172,631 | 269,587 | 0.23× |
| `layout/pack/revert/8/0/33` | 1,127,642 | 217,382 | 0.19× | 1,173,002 | 269,958 | 0.23× |
| `layout/pack/revert/8/33/0` | 1,128,037 | 266,675 | 0.24× | 1,173,397 | 319,251 | 0.27× |
| `layout/pack/revert/8/33/33` | 1,128,408 | 267,046 | 0.24× | 1,173,768 | 319,622 | 0.27× |
| `layout/pack/revert/24/65/129` | 3,237,379 | 630,353 | 0.19× | 3,282,739 | 682,929 | 0.21× |
| `layout/pack/snapshot/1/31/32` | 247,108 | 48,702 | 0.20× | 295,968 | 103,386 | 0.35× |
| `layout/pack/snapshot/8/0/0` | 1,169,042 | 237,231 | 0.20× | 1,217,902 | 291,915 | 0.24× |
| `layout/pack/snapshot/8/0/33` | 1,169,774 | 237,965 | 0.20× | 1,218,634 | 292,649 | 0.24× |
| `layout/pack/snapshot/8/33/0` | 1,170,539 | 287,629 | 0.25× | 1,219,399 | 342,313 | 0.28× |
| `layout/pack/snapshot/8/33/33` | 1,171,289 | 288,381 | 0.25× | 1,220,149 | 343,065 | 0.28× |
| `layout/pack/snapshot/24/65/129` | 3,296,999 | 668,483 | 0.20× | 3,345,859 | 723,167 | 0.22× |
| `runtime_frame/0/0/1` | 81,245 | 5,552 | 0.07× | 120,885 | 54,100 | 0.45× |
| `runtime_frame/1/0/1` | 148,365 | 29,261 | 0.20× | 188,005 | 77,809 | 0.41× |
| `runtime_frame/4/0/1` | 349,858 | 73,467 | 0.21× | 389,498 | 122,015 | 0.31× |
| `runtime_frame/4/1/1` | 350,118 | 179,834 | 0.51× | 389,758 | 228,382 | 0.59× |
| `runtime_frame/4/31/1` | 350,118 | 179,834 | 0.51× | 389,758 | 228,382 | 0.59× |
| `runtime_frame/4/32/1` | 350,106 | 179,822 | 0.51× | 389,746 | 228,370 | 0.59× |
| `runtime_frame/4/33/1` | 350,367 | 180,083 | 0.51× | 390,007 | 228,631 | 0.59× |
| `runtime_frame/4/65/1` | 350,457 | 180,333 | 0.51× | 390,097 | 228,881 | 0.59× |
| `runtime_frame/4/65/9` | 350,457 | 180,333 | 0.51× | 390,097 | 228,881 | 0.59× |
| `runtime_frame/8/0/1` | 618,523 | 121,827 | 0.20× | 658,163 | 170,375 | 0.26× |
| `runtime_frame/8/65/9` | 619,738 | 305,768 | 0.49× | 659,378 | 354,316 | 0.54× |
| `runtime_frame/8/129/9` | 620,118 | 306,149 | 0.49× | 659,758 | 354,697 | 0.54× |

## Generality

The development set covers 507 workloads across 19 families. Its 40 staged cases use separate dispatch and standalone references. Reproduce it with `MUL_GENERALITY_SET=development cargo bench --locked --bench generality`.

| Family | Workloads | Above 3× | Peak exec across both programs | Peak tx across both programs |
| --- | ---: | ---: | ---: | ---: |
| [Addition](#addition) | 13 | 0 | 1.939× | 1.332× |
| [Array reduction](#array-reduction) | 6 | 0 | 1.000× | 1.020× |
| [Consecutive](#consecutive) | 24 | 0 | 1.120× | 1.118× |
| [Cyclic](#cyclic) | 20 | 0 | 1.708× | 1.442× |
| [Deferred](#deferred) | 36 | 0 | 1.940× | 1.812× |
| [Digest](#digest) | 36 | 0 | 1.952× | 1.306× |
| [Dispatch](#dispatch) | 22 | 0 | 1.980× | 1.325× |
| [Growth](#growth) | 11 | 0 | 1.722× | 1.508× |
| [Input bits](#input-bits) | 16 | 0 | 1.628× | 1.441× |
| [Opaque](#opaque) | 36 | 0 | 2.522× | 1.812× |
| [Packing](#packing) | 54 | 0 | 1.460× | 1.433× |
| [Projection](#projection) | 100 | 0 | 2.532× | 1.814× |
| [Ragged](#ragged) | 10 | 0 | 1.287× | 1.286× |
| [Recursion](#recursion) | 12 | 0 | 2.253× | 1.684× |
| [Reduction](#reduction) | 12 | 0 | 2.714× | 2.081× |
| [Scalar bytes](#scalar-bytes) | 32 | 0 | 1.009× | 1.001× |
| [Scratch](#scratch) | 5 | 0 | 1.475× | 1.317× |
| [Snapshot](#snapshot) | 22 | 0 | 1.920× | 1.308× |
| [Staged](#staged) | 40 | 0 | 2.225× | 2.188× |

### Addition

| Benchmark | Mul program | V1 exec | Mul exec | Mul / V1 | V1 tx | Mul tx | Mul / V1 |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `addition/checked/7/0` | Candidate | 8,283 | 8,447 | 1.02× | 31,915 | 32,487 | 1.02× |
| `addition/checked/7/0` | Control | 8,283 | 13,331 | 1.61× | 31,915 | 38,347 | 1.20× |
| `addition/checked/7/1` | Candidate | 25,612 | 28,866 | 1.13× | 49,244 | 52,906 | 1.07× |
| `addition/checked/7/1` | Control | 25,612 | 30,669 | 1.20× | 49,244 | 55,685 | 1.13× |
| `addition/checked/7/2` | Candidate | 25,612 | 28,866 | 1.13× | 49,244 | 52,906 | 1.07× |
| `addition/checked/7/2` | Control | 25,612 | 30,669 | 1.20× | 49,244 | 55,685 | 1.13× |
| `addition/checked/7/3` | Candidate | 12,289 | 23,823 | 1.94× | 35,921 | 47,863 | 1.33× |
| `addition/checked/7/3` | Control | 12,289 | 16,946 | 1.38× | 35,921 | 41,962 | 1.17× |
| `addition/commuted/11/27/9` | Candidate | 8,094 | 6,296 | 0.78× | 30,234 | 28,144 | 0.93× |
| `addition/commuted/11/27/9` | Control | 8,094 | 8,094 | 1.00× | 30,234 | 30,234 | 1.00× |
| `addition/commuted/24/27/9` | Candidate | 8,094 | 6,296 | 0.78× | 30,234 | 28,144 | 0.93× |
| `addition/commuted/24/27/9` | Control | 8,094 | 8,094 | 1.00× | 30,234 | 30,234 | 1.00× |
| `addition/commuted/3/27/9` | Candidate | 8,094 | 4,533 | 0.56× | 30,234 | 26,217 | 0.87× |
| `addition/commuted/3/27/9` | Control | 8,094 | 8,094 | 1.00× | 30,234 | 30,234 | 1.00× |
| `addition/reassigned/11/27/9` | Candidate | 8,094 | 6,296 | 0.78× | 30,234 | 28,144 | 0.93× |
| `addition/reassigned/11/27/9` | Control | 8,094 | 8,094 | 1.00× | 30,234 | 30,234 | 1.00× |
| `addition/reassigned/24/27/9` | Candidate | 8,094 | 6,296 | 0.78× | 30,234 | 28,144 | 0.93× |
| `addition/reassigned/24/27/9` | Control | 8,094 | 8,094 | 1.00× | 30,234 | 30,234 | 1.00× |
| `addition/reassigned/3/27/9` | Candidate | 8,094 | 6,296 | 0.78× | 30,234 | 28,144 | 0.93× |
| `addition/reassigned/3/27/9` | Control | 8,094 | 8,094 | 1.00× | 30,234 | 30,234 | 1.00× |
| `addition/temporary/11/27/9` | Candidate | 8,094 | 6,296 | 0.78× | 30,234 | 28,144 | 0.93× |
| `addition/temporary/11/27/9` | Control | 8,094 | 8,094 | 1.00× | 30,234 | 30,234 | 1.00× |
| `addition/temporary/24/27/9` | Candidate | 8,094 | 6,296 | 0.78× | 30,234 | 28,144 | 0.93× |
| `addition/temporary/24/27/9` | Control | 8,094 | 8,094 | 1.00× | 30,234 | 30,234 | 1.00× |
| `addition/temporary/3/27/9` | Candidate | 8,094 | 4,533 | 0.56× | 30,234 | 26,217 | 0.87× |
| `addition/temporary/3/27/9` | Control | 8,094 | 8,094 | 1.00× | 30,234 | 30,234 | 1.00× |

### Array reduction

| Benchmark | Mul program | V1 exec | Mul exec | Mul / V1 | V1 tx | Mul tx | Mul / V1 |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `array_reduction/3/0/Amount/false/false` | Candidate | 9,449 | 9,451 | 1.00× | 33,505 | 34,187 | 1.02× |
| `array_reduction/3/0/Amount/false/false` | Control | 9,449 | 9,451 | 1.00× | 33,505 | 34,187 | 1.02× |
| `array_reduction/3/3/Width/false/true` | Candidate | 41,274 | 31,255 | 0.76× | 68,310 | 61,647 | 0.90× |
| `array_reduction/3/3/Width/false/true` | Control | 41,274 | 31,255 | 0.76× | 68,310 | 61,647 | 0.90× |
| `array_reduction/5/2/Width/false/false` | Candidate | 20,987 | 17,501 | 0.83× | 46,039 | 42,989 | 0.93× |
| `array_reduction/5/2/Width/false/false` | Control | 20,987 | 17,501 | 0.83× | 46,039 | 42,989 | 0.93× |
| `array_reduction/5/5/Amount/false/false` | Candidate | 50,109 | 33,768 | 0.67× | 75,421 | 60,160 | 0.80× |
| `array_reduction/5/5/Amount/false/false` | Control | 50,109 | 33,768 | 0.67× | 75,421 | 60,160 | 0.80× |
| `array_reduction/5/6/Amount/false/false` | Candidate | 49,737 | 28,787 | 0.58× | 75,049 | 55,179 | 0.74× |
| `array_reduction/5/6/Amount/false/false` | Control | 49,737 | 28,787 | 0.58× | 75,049 | 55,179 | 0.74× |
| `array_reduction/7/3/Amount/true/false` | Candidate | 64,819 | 44,462 | 0.69× | 99,467 | 86,022 | 0.86× |
| `array_reduction/7/3/Amount/true/false` | Control | 64,819 | 44,462 | 0.69× | 99,467 | 86,022 | 0.86× |

### Consecutive

| Benchmark | Mul program | V1 exec | Mul exec | Mul / V1 | V1 tx | Mul tx | Mul / V1 |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `consecutive/step1/extrafalse/rotatefalse/17/65/9` | Candidate | 1,513,766 | 1,679,795 | 1.11× | 1,556,518 | 1,726,451 | 1.11× |
| `consecutive/step1/extrafalse/rotatefalse/17/65/9` | Control | 1,513,766 | 588,100 | 0.39× | 1,556,518 | 636,648 | 0.41× |
| `consecutive/step1/extrafalse/rotatefalse/7/0/9` | Candidate | 678,130 | 759,630 | 1.12× | 720,882 | 806,286 | 1.12× |
| `consecutive/step1/extrafalse/rotatefalse/7/0/9` | Control | 678,130 | 109,736 | 0.16× | 720,882 | 158,284 | 0.22× |
| `consecutive/step1/extrafalse/rotatefalse/8/32/9` | Candidate | 761,857 | 851,891 | 1.12× | 804,609 | 898,547 | 1.12× |
| `consecutive/step1/extrafalse/rotatefalse/8/32/9` | Control | 761,857 | 304,733 | 0.40× | 804,609 | 353,281 | 0.44× |
| `consecutive/step1/extrafalse/rotatefalse/9/33/9` | Candidate | 845,744 | 944,329 | 1.12× | 888,496 | 990,985 | 1.12× |
| `consecutive/step1/extrafalse/rotatefalse/9/33/9` | Control | 845,744 | 336,559 | 0.40× | 888,496 | 385,107 | 0.43× |
| `consecutive/step1/extratrue/rotatefalse/17/65/9` | Candidate | 1,552,577 | 1,718,758 | 1.11× | 1,595,657 | 1,765,566 | 1.11× |
| `consecutive/step1/extratrue/rotatefalse/17/65/9` | Control | 1,552,577 | 1,504,172 | 0.97× | 1,595,657 | 1,558,412 | 0.98× |
| `consecutive/step1/extratrue/rotatefalse/7/0/9` | Candidate | 694,087 | 775,630 | 1.12× | 737,167 | 822,438 | 1.12× |
| `consecutive/step1/extratrue/rotatefalse/7/0/9` | Control | 694,087 | 687,349 | 0.99× | 737,167 | 741,589 | 1.01× |
| `consecutive/step1/extratrue/rotatefalse/8/32/9` | Candidate | 780,098 | 870,183 | 1.12× | 823,178 | 916,991 | 1.11× |
| `consecutive/step1/extratrue/rotatefalse/8/32/9` | Control | 780,098 | 769,261 | 0.99× | 823,178 | 823,501 | 1.00× |
| `consecutive/step1/extratrue/rotatefalse/9/33/9` | Candidate | 866,269 | 964,916 | 1.11× | 909,349 | 1,011,724 | 1.11× |
| `consecutive/step1/extratrue/rotatefalse/9/33/9` | Control | 866,269 | 851,334 | 0.98× | 909,349 | 905,574 | 1.00× |
| `consecutive/step2/extrafalse/rotatefalse/17/65/9` | Candidate | 1,544,899 | 1,679,795 | 1.09× | 1,587,815 | 1,726,451 | 1.09× |
| `consecutive/step2/extrafalse/rotatefalse/17/65/9` | Control | 1,544,899 | 1,496,453 | 0.97× | 1,587,815 | 1,550,365 | 0.98× |
| `consecutive/step2/extrafalse/rotatefalse/7/0/9` | Candidate | 690,973 | 759,630 | 1.10× | 733,889 | 806,286 | 1.10× |
| `consecutive/step2/extrafalse/rotatefalse/7/0/9` | Control | 690,973 | 684,194 | 0.99× | 733,889 | 738,106 | 1.01× |
| `consecutive/step2/extrafalse/rotatefalse/8/32/9` | Candidate | 776,529 | 851,891 | 1.10× | 819,445 | 898,547 | 1.10× |
| `consecutive/step2/extrafalse/rotatefalse/8/32/9` | Control | 776,529 | 765,652 | 0.99× | 819,445 | 819,564 | 1.00× |
| `consecutive/step2/extrafalse/rotatefalse/9/33/9` | Candidate | 862,245 | 944,329 | 1.10× | 905,161 | 990,985 | 1.09× |
| `consecutive/step2/extrafalse/rotatefalse/9/33/9` | Control | 862,245 | 847,269 | 0.98× | 905,161 | 901,181 | 1.00× |
| `consecutive/step2/extratrue/rotatefalse/17/65/9` | Candidate | 1,583,710 | 1,718,758 | 1.09× | 1,627,082 | 1,765,566 | 1.09× |
| `consecutive/step2/extratrue/rotatefalse/17/65/9` | Control | 1,583,710 | 1,535,265 | 0.97× | 1,627,082 | 1,589,833 | 0.98× |
| `consecutive/step2/extratrue/rotatefalse/7/0/9` | Candidate | 706,930 | 775,630 | 1.10× | 750,302 | 822,438 | 1.10× |
| `consecutive/step2/extratrue/rotatefalse/7/0/9` | Control | 706,930 | 700,152 | 0.99× | 750,302 | 754,720 | 1.01× |
| `consecutive/step2/extratrue/rotatefalse/8/32/9` | Candidate | 794,770 | 870,183 | 1.09× | 838,142 | 916,991 | 1.09× |
| `consecutive/step2/extratrue/rotatefalse/8/32/9` | Control | 794,770 | 783,893 | 0.99× | 838,142 | 838,461 | 1.00× |
| `consecutive/step2/extratrue/rotatefalse/9/33/9` | Candidate | 882,770 | 964,916 | 1.09× | 926,142 | 1,011,724 | 1.09× |
| `consecutive/step2/extratrue/rotatefalse/9/33/9` | Control | 882,770 | 867,795 | 0.98× | 926,142 | 922,363 | 1.00× |
| `consecutive/step5/extrafalse/rotatefalse/17/65/9` | Candidate | 1,544,899 | 1,679,795 | 1.09× | 1,587,815 | 1,726,451 | 1.09× |
| `consecutive/step5/extrafalse/rotatefalse/17/65/9` | Control | 1,544,899 | 1,496,453 | 0.97× | 1,587,815 | 1,550,365 | 0.98× |
| `consecutive/step5/extrafalse/rotatefalse/7/0/9` | Candidate | 690,973 | 759,630 | 1.10× | 733,889 | 806,286 | 1.10× |
| `consecutive/step5/extrafalse/rotatefalse/7/0/9` | Control | 690,973 | 684,194 | 0.99× | 733,889 | 738,106 | 1.01× |
| `consecutive/step5/extrafalse/rotatefalse/8/32/9` | Candidate | 776,529 | 851,891 | 1.10× | 819,445 | 898,547 | 1.10× |
| `consecutive/step5/extrafalse/rotatefalse/8/32/9` | Control | 776,529 | 765,652 | 0.99× | 819,445 | 819,564 | 1.00× |
| `consecutive/step5/extrafalse/rotatefalse/9/33/9` | Candidate | 862,245 | 944,329 | 1.10× | 905,161 | 990,985 | 1.09× |
| `consecutive/step5/extrafalse/rotatefalse/9/33/9` | Control | 862,245 | 847,269 | 0.98× | 905,161 | 901,181 | 1.00× |
| `consecutive/step5/extratrue/rotatefalse/17/65/9` | Candidate | 1,583,710 | 1,718,758 | 1.09× | 1,627,082 | 1,765,566 | 1.09× |
| `consecutive/step5/extratrue/rotatefalse/17/65/9` | Control | 1,583,710 | 1,535,265 | 0.97× | 1,627,082 | 1,589,833 | 0.98× |
| `consecutive/step5/extratrue/rotatefalse/7/0/9` | Candidate | 706,930 | 775,630 | 1.10× | 750,302 | 822,438 | 1.10× |
| `consecutive/step5/extratrue/rotatefalse/7/0/9` | Control | 706,930 | 700,152 | 0.99× | 750,302 | 754,720 | 1.01× |
| `consecutive/step5/extratrue/rotatefalse/8/32/9` | Candidate | 794,770 | 870,183 | 1.09× | 838,142 | 916,991 | 1.09× |
| `consecutive/step5/extratrue/rotatefalse/8/32/9` | Control | 794,770 | 783,893 | 0.99× | 838,142 | 838,461 | 1.00× |
| `consecutive/step5/extratrue/rotatefalse/9/33/9` | Candidate | 882,770 | 964,916 | 1.09× | 926,142 | 1,011,724 | 1.09× |
| `consecutive/step5/extratrue/rotatefalse/9/33/9` | Control | 882,770 | 867,795 | 0.98× | 926,142 | 922,363 | 1.00× |

### Cyclic

| Benchmark | Mul program | V1 exec | Mul exec | Mul / V1 | V1 tx | Mul tx | Mul / V1 |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `cyclic/2/2/1/false/false` | Candidate | 13,787 | 23,543 | 1.71× | 36,879 | 49,127 | 1.33× |
| `cyclic/2/2/1/false/false` | Control | 13,787 | 23,543 | 1.71× | 36,879 | 49,127 | 1.33× |
| `cyclic/2/2/1/true/true` | Candidate | 36,746 | 55,838 | 1.52× | 62,070 | 84,710 | 1.36× |
| `cyclic/2/2/1/true/true` | Control | 36,746 | 55,838 | 1.52× | 62,070 | 84,710 | 1.36× |
| `cyclic/2/2/2/false/false` | Candidate | 21,955 | 32,783 | 1.49× | 45,787 | 59,143 | 1.29× |
| `cyclic/2/2/2/false/false` | Control | 21,955 | 32,783 | 1.49× | 45,787 | 59,143 | 1.29× |
| `cyclic/2/2/2/true/true` | Candidate | 60,432 | 91,071 | 1.51× | 87,872 | 122,967 | 1.40× |
| `cyclic/2/2/2/true/true` | Control | 60,432 | 91,071 | 1.51× | 87,872 | 122,967 | 1.40× |
| `cyclic/2/2/5/false/false` | Candidate | 46,099 | 60,503 | 1.31× | 72,047 | 89,191 | 1.24× |
| `cyclic/2/2/5/false/false` | Control | 46,099 | 60,503 | 1.31× | 72,047 | 89,191 | 1.24× |
| `cyclic/2/2/5/true/true` | Candidate | 107,564 | 161,537 | 1.50× | 139,540 | 199,621 | 1.43× |
| `cyclic/2/2/5/true/true` | Control | 107,564 | 161,537 | 1.50× | 139,540 | 199,621 | 1.43× |
| `cyclic/3/3/2/false/false` | Candidate | 22,937 | 32,943 | 1.44× | 47,061 | 60,083 | 1.28× |
| `cyclic/3/3/2/false/false` | Control | 22,937 | 32,943 | 1.44× | 47,061 | 60,083 | 1.28× |
| `cyclic/3/3/2/true/true` | Candidate | 61,454 | 91,230 | 1.48× | 89,350 | 123,930 | 1.39× |
| `cyclic/3/3/2/true/true` | Control | 61,454 | 91,230 | 1.48× | 89,350 | 123,930 | 1.39× |
| `cyclic/3/3/3/false/false` | Candidate | 30,985 | 42,183 | 1.36× | 55,861 | 70,111 | 1.26× |
| `cyclic/3/3/3/false/false` | Control | 30,985 | 42,183 | 1.36× | 55,861 | 70,111 | 1.26× |
| `cyclic/3/3/3/true/true` | Candidate | 61,454 | 91,230 | 1.48× | 89,350 | 123,930 | 1.39× |
| `cyclic/3/3/3/true/true` | Control | 61,454 | 91,230 | 1.48× | 89,350 | 123,930 | 1.39× |
| `cyclic/3/3/7/false/false` | Candidate | 63,177 | 79,143 | 1.25× | 90,909 | 110,187 | 1.21× |
| `cyclic/3/3/7/false/false` | Control | 63,177 | 79,143 | 1.25× | 90,909 | 110,187 | 1.21× |
| `cyclic/3/3/7/true/true` | Candidate | 132,152 | 196,929 | 1.49× | 166,680 | 238,969 | 1.43× |
| `cyclic/3/3/7/true/true` | Control | 132,152 | 196,929 | 1.49× | 166,680 | 238,969 | 1.43× |
| `cyclic/3/4/4/false/true` | Candidate | 91,673 | 132,782 | 1.45× | 124,025 | 171,670 | 1.38× |
| `cyclic/3/4/4/false/true` | Control | 91,673 | 132,782 | 1.45× | 124,025 | 171,670 | 1.38× |
| `cyclic/5/0/3/true/true` | Candidate | 8,742 | 8,139 | 0.93× | 37,258 | 42,483 | 1.14× |
| `cyclic/5/0/3/true/true` | Control | 8,742 | 8,139 | 0.93× | 37,258 | 42,483 | 1.14× |
| `cyclic/5/5/11/false/false` | Candidate | 97,255 | 116,425 | 1.20× | 128,547 | 152,325 | 1.18× |
| `cyclic/5/5/11/false/false` | Control | 97,255 | 116,425 | 1.20× | 128,547 | 152,325 | 1.18× |
| `cyclic/5/5/11/true/true` | Candidate | 204,736 | 302,951 | 1.48× | 246,820 | 355,823 | 1.44× |
| `cyclic/5/5/11/true/true` | Control | 204,736 | 302,951 | 1.48× | 246,820 | 355,823 | 1.44× |
| `cyclic/5/5/4/false/false` | Candidate | 40,919 | 51,745 | 1.26× | 67,155 | 82,129 | 1.22× |
| `cyclic/5/5/4/false/false` | Control | 40,919 | 51,745 | 1.26× | 67,155 | 82,129 | 1.22× |
| `cyclic/5/5/4/true/true` | Candidate | 86,906 | 126,786 | 1.46× | 117,726 | 164,282 | 1.40× |
| `cyclic/5/5/4/true/true` | Control | 86,906 | 126,786 | 1.46× | 117,726 | 164,282 | 1.40× |
| `cyclic/5/5/5/false/false` | Candidate | 48,967 | 60,985 | 1.25× | 75,979 | 92,169 | 1.21× |
| `cyclic/5/5/5/false/false` | Control | 48,967 | 60,985 | 1.25× | 75,979 | 92,169 | 1.21× |
| `cyclic/5/5/5/true/true` | Candidate | 110,472 | 162,019 | 1.47× | 143,468 | 202,539 | 1.41× |
| `cyclic/5/5/5/true/true` | Control | 110,472 | 162,019 | 1.47× | 143,468 | 202,539 | 1.41× |

### Deferred

| Benchmark | Mul program | V1 exec | Mul exec | Mul / V1 | V1 tx | Mul tx | Mul / V1 |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `deferred/1/false/None/` | Candidate | 48,848 | 46,549 | 0.95× | 73,764 | 71,777 | 0.97× |
| `deferred/1/false/None/` | Control | 48,848 | 46,549 | 0.95× | 73,764 | 71,789 | 0.97× |
| `deferred/1/false/None/00000000000000000000000000000000000000000000000000000000000000` | Candidate | 48,900 | 46,601 | 0.95× | 73,828 | 71,829 | 0.97× |
| `deferred/1/false/None/00000000000000000000000000000000000000000000000000000000000000` | Control | 48,900 | 46,601 | 0.95× | 73,828 | 71,841 | 0.97× |
| `deferred/1/false/None/0000000000000000000000000000000000000000000000000000000000000000` | Candidate | 56,316 | 54,869 | 0.97× | 81,244 | 80,097 | 0.99× |
| `deferred/1/false/None/0000000000000000000000000000000000000000000000000000000000000000` | Control | 56,316 | 55,257 | 0.98× | 81,244 | 80,497 | 0.99× |
| `deferred/1/false/None/000000000000000000000000000000000000000000000000000000000000000000` | Candidate | 48,909 | 46,610 | 0.95× | 73,837 | 71,838 | 0.97× |
| `deferred/1/false/None/000000000000000000000000000000000000000000000000000000000000000000` | Control | 48,909 | 46,610 | 0.95× | 73,837 | 71,850 | 0.97× |
| `deferred/1/false/None/0000000000000000000000000000000000000000000000000000000000000001` | Candidate | 56,316 | 54,869 | 0.97× | 81,244 | 80,097 | 0.99× |
| `deferred/1/false/None/0000000000000000000000000000000000000000000000000000000000000001` | Control | 56,316 | 55,257 | 0.98× | 81,244 | 80,497 | 0.99× |
| `deferred/1/false/None/0000000000000000000000000000000000000000000000000000000000000002` | Candidate | 52,989 | 50,690 | 0.96× | 77,917 | 75,918 | 0.97× |
| `deferred/1/false/None/0000000000000000000000000000000000000000000000000000000000000002` | Control | 52,989 | 50,690 | 0.96× | 77,917 | 75,930 | 0.97× |
| `deferred/1/false/Some(0)/` | Candidate | 42,906 | 43,270 | 1.01× | 67,822 | 68,498 | 1.01× |
| `deferred/1/false/Some(0)/` | Control | 42,906 | 43,270 | 1.01× | 67,822 | 68,510 | 1.01× |
| `deferred/1/false/Some(0)/00000000000000000000000000000000000000000000000000000000000000` | Candidate | 42,958 | 43,322 | 1.01× | 67,886 | 68,550 | 1.01× |
| `deferred/1/false/Some(0)/00000000000000000000000000000000000000000000000000000000000000` | Control | 42,958 | 43,322 | 1.01× | 67,886 | 68,562 | 1.01× |
| `deferred/1/false/Some(0)/0000000000000000000000000000000000000000000000000000000000000000` | Candidate | 42,958 | 43,322 | 1.01× | 67,886 | 68,550 | 1.01× |
| `deferred/1/false/Some(0)/0000000000000000000000000000000000000000000000000000000000000000` | Control | 42,958 | 43,322 | 1.01× | 67,886 | 68,562 | 1.01× |
| `deferred/1/false/Some(0)/000000000000000000000000000000000000000000000000000000000000000000` | Candidate | 42,967 | 43,331 | 1.01× | 67,895 | 68,559 | 1.01× |
| `deferred/1/false/Some(0)/000000000000000000000000000000000000000000000000000000000000000000` | Control | 42,967 | 43,331 | 1.01× | 67,895 | 68,571 | 1.01× |
| `deferred/1/false/Some(0)/0000000000000000000000000000000000000000000000000000000000000001` | Candidate | 42,958 | 43,322 | 1.01× | 67,886 | 68,550 | 1.01× |
| `deferred/1/false/Some(0)/0000000000000000000000000000000000000000000000000000000000000001` | Control | 42,958 | 43,322 | 1.01× | 67,886 | 68,562 | 1.01× |
| `deferred/1/false/Some(0)/0000000000000000000000000000000000000000000000000000000000000002` | Candidate | 42,958 | 43,322 | 1.01× | 67,886 | 68,550 | 1.01× |
| `deferred/1/false/Some(0)/0000000000000000000000000000000000000000000000000000000000000002` | Control | 42,958 | 43,322 | 1.01× | 67,886 | 68,562 | 1.01× |
| `deferred/1/false/Some(1)/` | Candidate | 44,815 | 40,644 | 0.91× | 69,731 | 65,872 | 0.94× |
| `deferred/1/false/Some(1)/` | Control | 44,815 | 40,644 | 0.91× | 69,731 | 65,884 | 0.94× |
| `deferred/1/false/Some(1)/00000000000000000000000000000000000000000000000000000000000000` | Candidate | 44,867 | 40,696 | 0.91× | 69,795 | 65,924 | 0.94× |
| `deferred/1/false/Some(1)/00000000000000000000000000000000000000000000000000000000000000` | Control | 44,867 | 40,696 | 0.91× | 69,795 | 65,936 | 0.94× |
| `deferred/1/false/Some(1)/0000000000000000000000000000000000000000000000000000000000000000` | Candidate | 44,867 | 40,696 | 0.91× | 69,795 | 65,924 | 0.94× |
| `deferred/1/false/Some(1)/0000000000000000000000000000000000000000000000000000000000000000` | Control | 44,867 | 40,696 | 0.91× | 69,795 | 65,936 | 0.94× |
| `deferred/1/false/Some(1)/000000000000000000000000000000000000000000000000000000000000000000` | Candidate | 44,876 | 40,705 | 0.91× | 69,804 | 65,933 | 0.94× |
| `deferred/1/false/Some(1)/000000000000000000000000000000000000000000000000000000000000000000` | Control | 44,876 | 40,705 | 0.91× | 69,804 | 65,945 | 0.94× |
| `deferred/1/false/Some(1)/0000000000000000000000000000000000000000000000000000000000000001` | Candidate | 44,867 | 40,696 | 0.91× | 69,795 | 65,924 | 0.94× |
| `deferred/1/false/Some(1)/0000000000000000000000000000000000000000000000000000000000000001` | Control | 44,867 | 40,696 | 0.91× | 69,795 | 65,936 | 0.94× |
| `deferred/1/false/Some(1)/0000000000000000000000000000000000000000000000000000000000000002` | Candidate | 44,867 | 40,696 | 0.91× | 69,795 | 65,924 | 0.94× |
| `deferred/1/false/Some(1)/0000000000000000000000000000000000000000000000000000000000000002` | Control | 44,867 | 40,696 | 0.91× | 69,795 | 65,936 | 0.94× |
| `deferred/2/true/None/` | Candidate | 84,974 | 149,228 | 1.76× | 111,106 | 184,848 | 1.66× |
| `deferred/2/true/None/` | Control | 84,974 | 82,748 | 0.97× | 111,106 | 109,016 | 0.98× |
| `deferred/2/true/None/00000000000000000000000000000000000000000000000000000000000000` | Candidate | 85,026 | 149,281 | 1.76× | 111,170 | 184,901 | 1.66× |
| `deferred/2/true/None/00000000000000000000000000000000000000000000000000000000000000` | Control | 85,026 | 82,800 | 0.97× | 111,170 | 109,068 | 0.98× |
| `deferred/2/true/None/0000000000000000000000000000000000000000000000000000000000000000` | Candidate | 92,442 | 179,306 | 1.94× | 118,586 | 214,926 | 1.81× |
| `deferred/2/true/None/0000000000000000000000000000000000000000000000000000000000000000` | Control | 92,442 | 91,456 | 0.99× | 118,586 | 117,724 | 0.99× |
| `deferred/2/true/None/000000000000000000000000000000000000000000000000000000000000000000` | Candidate | 85,038 | 149,290 | 1.76× | 111,182 | 184,910 | 1.66× |
| `deferred/2/true/None/000000000000000000000000000000000000000000000000000000000000000000` | Control | 85,038 | 82,809 | 0.97× | 111,182 | 109,077 | 0.98× |
| `deferred/2/true/None/0000000000000000000000000000000000000000000000000000000000000001` | Candidate | 92,442 | 179,306 | 1.94× | 118,586 | 214,926 | 1.81× |
| `deferred/2/true/None/0000000000000000000000000000000000000000000000000000000000000001` | Control | 92,442 | 91,456 | 0.99× | 118,586 | 117,724 | 0.99× |
| `deferred/2/true/None/0000000000000000000000000000000000000000000000000000000000000002` | Candidate | 89,115 | 165,753 | 1.86× | 115,259 | 201,373 | 1.75× |
| `deferred/2/true/None/0000000000000000000000000000000000000000000000000000000000000002` | Control | 89,115 | 86,889 | 0.98× | 115,259 | 113,157 | 0.98× |
| `deferred/2/true/Some(0)/` | Candidate | 77,163 | 128,724 | 1.67× | 103,295 | 164,344 | 1.59× |
| `deferred/2/true/Some(0)/` | Control | 77,163 | 77,560 | 1.01× | 103,295 | 103,828 | 1.01× |
| `deferred/2/true/Some(0)/00000000000000000000000000000000000000000000000000000000000000` | Candidate | 77,215 | 128,777 | 1.67× | 103,359 | 164,397 | 1.59× |
| `deferred/2/true/Some(0)/00000000000000000000000000000000000000000000000000000000000000` | Control | 77,215 | 77,612 | 1.01× | 103,359 | 103,880 | 1.01× |
| `deferred/2/true/Some(0)/0000000000000000000000000000000000000000000000000000000000000000` | Candidate | 77,215 | 128,777 | 1.67× | 103,359 | 164,397 | 1.59× |
| `deferred/2/true/Some(0)/0000000000000000000000000000000000000000000000000000000000000000` | Control | 77,215 | 77,612 | 1.01× | 103,359 | 103,880 | 1.01× |
| `deferred/2/true/Some(0)/000000000000000000000000000000000000000000000000000000000000000000` | Candidate | 77,227 | 128,786 | 1.67× | 103,371 | 164,406 | 1.59× |
| `deferred/2/true/Some(0)/000000000000000000000000000000000000000000000000000000000000000000` | Control | 77,227 | 77,621 | 1.01× | 103,371 | 103,889 | 1.01× |
| `deferred/2/true/Some(0)/0000000000000000000000000000000000000000000000000000000000000001` | Candidate | 77,215 | 128,777 | 1.67× | 103,359 | 164,397 | 1.59× |
| `deferred/2/true/Some(0)/0000000000000000000000000000000000000000000000000000000000000001` | Control | 77,215 | 77,612 | 1.01× | 103,359 | 103,880 | 1.01× |
| `deferred/2/true/Some(0)/0000000000000000000000000000000000000000000000000000000000000002` | Candidate | 77,215 | 128,777 | 1.67× | 103,359 | 164,397 | 1.59× |
| `deferred/2/true/Some(0)/0000000000000000000000000000000000000000000000000000000000000002` | Control | 77,215 | 77,612 | 1.01× | 103,359 | 103,880 | 1.01× |
| `deferred/2/true/Some(2)/` | Candidate | 80,981 | 135,954 | 1.68× | 107,113 | 171,574 | 1.60× |
| `deferred/2/true/Some(2)/` | Control | 80,981 | 74,934 | 0.93× | 107,113 | 101,202 | 0.94× |
| `deferred/2/true/Some(2)/00000000000000000000000000000000000000000000000000000000000000` | Candidate | 81,033 | 136,007 | 1.68× | 107,177 | 171,627 | 1.60× |
| `deferred/2/true/Some(2)/00000000000000000000000000000000000000000000000000000000000000` | Control | 81,033 | 74,986 | 0.93× | 107,177 | 101,254 | 0.94× |
| `deferred/2/true/Some(2)/0000000000000000000000000000000000000000000000000000000000000000` | Candidate | 81,033 | 136,007 | 1.68× | 107,177 | 171,627 | 1.60× |
| `deferred/2/true/Some(2)/0000000000000000000000000000000000000000000000000000000000000000` | Control | 81,033 | 74,986 | 0.93× | 107,177 | 101,254 | 0.94× |
| `deferred/2/true/Some(2)/000000000000000000000000000000000000000000000000000000000000000000` | Candidate | 81,045 | 136,016 | 1.68× | 107,189 | 171,636 | 1.60× |
| `deferred/2/true/Some(2)/000000000000000000000000000000000000000000000000000000000000000000` | Control | 81,045 | 74,995 | 0.93× | 107,189 | 101,263 | 0.94× |
| `deferred/2/true/Some(2)/0000000000000000000000000000000000000000000000000000000000000001` | Candidate | 81,033 | 136,007 | 1.68× | 107,177 | 171,627 | 1.60× |
| `deferred/2/true/Some(2)/0000000000000000000000000000000000000000000000000000000000000001` | Control | 81,033 | 74,986 | 0.93× | 107,177 | 101,254 | 0.94× |
| `deferred/2/true/Some(2)/0000000000000000000000000000000000000000000000000000000000000002` | Candidate | 81,033 | 136,007 | 1.68× | 107,177 | 171,627 | 1.60× |
| `deferred/2/true/Some(2)/0000000000000000000000000000000000000000000000000000000000000002` | Control | 81,033 | 74,986 | 0.93× | 107,177 | 101,254 | 0.94× |

### Digest

| Benchmark | Mul program | V1 exec | Mul exec | Mul / V1 | V1 tx | Mul tx | Mul / V1 |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `digest/inner_bounds/7/0/0/31` | Candidate | 11,883 | 11,064 | 0.93× | 37,239 | 36,452 | 0.98× |
| `digest/inner_bounds/7/0/0/31` | Control | 11,883 | 19,220 | 1.62× | 37,239 | 46,728 | 1.25× |
| `digest/inner_bounds/7/135/7/31` | Candidate | 11,883 | 11,064 | 0.93× | 37,239 | 36,452 | 0.98× |
| `digest/inner_bounds/7/135/7/31` | Control | 11,883 | 19,220 | 1.62× | 37,239 | 46,728 | 1.25× |
| `digest/inner_bounds/7/136/68/31` | Candidate | 11,883 | 11,064 | 0.93× | 37,239 | 36,452 | 0.98× |
| `digest/inner_bounds/7/136/68/31` | Control | 11,883 | 19,220 | 1.62× | 37,239 | 46,728 | 1.25× |
| `digest/inner_bounds/7/137/136/31` | Candidate | 11,883 | 11,064 | 0.93× | 37,239 | 36,452 | 0.98× |
| `digest/inner_bounds/7/137/136/31` | Control | 11,883 | 19,220 | 1.62× | 37,239 | 46,728 | 1.25× |
| `digest/inner_bounds/7/185/86/31` | Candidate | 11,883 | 11,064 | 0.93× | 37,239 | 36,452 | 0.98× |
| `digest/inner_bounds/7/185/86/31` | Control | 11,883 | 19,220 | 1.62× | 37,239 | 46,728 | 1.25× |
| `digest/inner_bounds/7/186/1/31` | Candidate | 8,662 | 7,861 | 0.91× | 34,018 | 33,249 | 0.98× |
| `digest/inner_bounds/7/186/1/31` | Control | 8,662 | 16,909 | 1.95× | 34,018 | 44,417 | 1.31× |
| `digest/inner_bounds/7/31/1/31` | Candidate | 11,883 | 11,064 | 0.93× | 37,239 | 36,452 | 0.98× |
| `digest/inner_bounds/7/31/1/31` | Control | 11,883 | 19,220 | 1.62× | 37,239 | 46,728 | 1.25× |
| `digest/inner_bounds/7/32/32/31` | Candidate | 11,883 | 11,064 | 0.93× | 37,239 | 36,452 | 0.98× |
| `digest/inner_bounds/7/32/32/31` | Control | 11,883 | 19,220 | 1.62× | 37,239 | 46,728 | 1.25× |
| `digest/inner_bounds/7/33/34/31` | Candidate | 11,883 | 11,064 | 0.93× | 37,239 | 36,452 | 0.98× |
| `digest/inner_bounds/7/33/34/31` | Control | 11,883 | 19,220 | 1.62× | 37,239 | 46,728 | 1.25× |
| `digest/nested/7/0/0/31` | Candidate | 12,684 | 11,916 | 0.94× | 38,076 | 37,188 | 0.98× |
| `digest/nested/7/0/0/31` | Control | 12,684 | 11,916 | 0.94× | 38,076 | 37,188 | 0.98× |
| `digest/nested/7/135/7/31` | Candidate | 12,714 | 11,946 | 0.94× | 38,106 | 37,218 | 0.98× |
| `digest/nested/7/135/7/31` | Control | 12,714 | 11,946 | 0.94× | 38,106 | 37,218 | 0.98× |
| `digest/nested/7/136/68/31` | Candidate | 12,714 | 11,946 | 0.94× | 38,106 | 37,218 | 0.98× |
| `digest/nested/7/136/68/31` | Control | 12,714 | 11,946 | 0.94× | 38,106 | 37,218 | 0.98× |
| `digest/nested/7/137/136/31` | Candidate | 12,714 | 11,946 | 0.94× | 38,106 | 37,218 | 0.98× |
| `digest/nested/7/137/136/31` | Control | 12,714 | 11,946 | 0.94× | 38,106 | 37,218 | 0.98× |
| `digest/nested/7/185/86/31` | Candidate | 12,720 | 11,952 | 0.94× | 38,112 | 37,224 | 0.98× |
| `digest/nested/7/185/86/31` | Control | 12,720 | 11,952 | 0.94× | 38,112 | 37,224 | 0.98× |
| `digest/nested/7/186/1/31` | Candidate | 8,662 | 8,739 | 1.01× | 34,054 | 34,011 | 1.00× |
| `digest/nested/7/186/1/31` | Control | 8,662 | 8,739 | 1.01× | 34,054 | 34,011 | 1.00× |
| `digest/nested/7/31/1/31` | Candidate | 12,690 | 11,922 | 0.94× | 38,082 | 37,194 | 0.98× |
| `digest/nested/7/31/1/31` | Control | 12,690 | 11,922 | 0.94× | 38,082 | 37,194 | 0.98× |
| `digest/nested/7/32/32/31` | Candidate | 12,690 | 11,922 | 0.94× | 38,082 | 37,194 | 0.98× |
| `digest/nested/7/32/32/31` | Control | 12,690 | 11,922 | 0.94× | 38,082 | 37,194 | 0.98× |
| `digest/nested/7/33/34/31` | Candidate | 12,696 | 11,928 | 0.94× | 38,088 | 37,200 | 0.98× |
| `digest/nested/7/33/34/31` | Control | 12,696 | 11,928 | 0.94× | 38,088 | 37,200 | 0.98× |
| `digest/reuse/7/0/0/31` | Candidate | 14,341 | 16,491 | 1.15× | 39,921 | 42,127 | 1.06× |
| `digest/reuse/7/0/0/31` | Control | 14,341 | 16,491 | 1.15× | 39,921 | 42,127 | 1.06× |
| `digest/reuse/7/135/7/31` | Candidate | 14,371 | 16,521 | 1.15× | 39,951 | 42,157 | 1.06× |
| `digest/reuse/7/135/7/31` | Control | 14,371 | 16,521 | 1.15× | 39,951 | 42,157 | 1.06× |
| `digest/reuse/7/136/68/31` | Candidate | 14,371 | 16,521 | 1.15× | 39,951 | 42,157 | 1.06× |
| `digest/reuse/7/136/68/31` | Control | 14,371 | 16,521 | 1.15× | 39,951 | 42,157 | 1.06× |
| `digest/reuse/7/137/136/31` | Candidate | 14,371 | 16,521 | 1.15× | 39,951 | 42,157 | 1.06× |
| `digest/reuse/7/137/136/31` | Control | 14,371 | 16,521 | 1.15× | 39,951 | 42,157 | 1.06× |
| `digest/reuse/7/185/86/31` | Candidate | 14,377 | 16,527 | 1.15× | 39,957 | 42,163 | 1.06× |
| `digest/reuse/7/185/86/31` | Control | 14,377 | 16,527 | 1.15× | 39,957 | 42,163 | 1.06× |
| `digest/reuse/7/186/1/31` | Candidate | 8,662 | 8,739 | 1.01× | 34,242 | 34,375 | 1.00× |
| `digest/reuse/7/186/1/31` | Control | 8,662 | 8,739 | 1.01× | 34,242 | 34,375 | 1.00× |
| `digest/reuse/7/31/1/31` | Candidate | 14,347 | 16,497 | 1.15× | 39,927 | 42,133 | 1.06× |
| `digest/reuse/7/31/1/31` | Control | 14,347 | 16,497 | 1.15× | 39,927 | 42,133 | 1.06× |
| `digest/reuse/7/32/32/31` | Candidate | 14,347 | 16,497 | 1.15× | 39,927 | 42,133 | 1.06× |
| `digest/reuse/7/32/32/31` | Control | 14,347 | 16,497 | 1.15× | 39,927 | 42,133 | 1.06× |
| `digest/reuse/7/33/34/31` | Candidate | 14,353 | 16,503 | 1.15× | 39,933 | 42,139 | 1.06× |
| `digest/reuse/7/33/34/31` | Control | 14,353 | 16,503 | 1.15× | 39,933 | 42,139 | 1.06× |
| `digest/split/7/0/0/31` | Candidate | 22,006 | 21,187 | 0.96× | 48,090 | 47,035 | 0.98× |
| `digest/split/7/0/0/31` | Control | 22,006 | 21,187 | 0.96× | 48,090 | 47,035 | 0.98× |
| `digest/split/7/135/7/31` | Candidate | 22,036 | 21,217 | 0.96× | 48,120 | 47,065 | 0.98× |
| `digest/split/7/135/7/31` | Control | 22,036 | 21,217 | 0.96× | 48,120 | 47,065 | 0.98× |
| `digest/split/7/136/68/31` | Candidate | 22,036 | 21,217 | 0.96× | 48,120 | 47,065 | 0.98× |
| `digest/split/7/136/68/31` | Control | 22,036 | 21,217 | 0.96× | 48,120 | 47,065 | 0.98× |
| `digest/split/7/137/136/31` | Candidate | 22,036 | 21,217 | 0.96× | 48,120 | 47,065 | 0.98× |
| `digest/split/7/137/136/31` | Control | 22,036 | 21,217 | 0.96× | 48,120 | 47,065 | 0.98× |
| `digest/split/7/185/86/31` | Candidate | 22,042 | 21,223 | 0.96× | 48,126 | 47,071 | 0.98× |
| `digest/split/7/185/86/31` | Control | 22,042 | 21,223 | 0.96× | 48,126 | 47,071 | 0.98× |
| `digest/split/7/186/1/31` | Candidate | 8,662 | 8,662 | 1.00× | 34,746 | 34,510 | 0.99× |
| `digest/split/7/186/1/31` | Control | 8,662 | 8,662 | 1.00× | 34,746 | 34,510 | 0.99× |
| `digest/split/7/31/1/31` | Candidate | 22,012 | 21,193 | 0.96× | 48,096 | 47,041 | 0.98× |
| `digest/split/7/31/1/31` | Control | 22,012 | 21,193 | 0.96× | 48,096 | 47,041 | 0.98× |
| `digest/split/7/32/32/31` | Candidate | 22,012 | 21,193 | 0.96× | 48,096 | 47,041 | 0.98× |
| `digest/split/7/32/32/31` | Control | 22,012 | 21,193 | 0.96× | 48,096 | 47,041 | 0.98× |
| `digest/split/7/33/34/31` | Candidate | 17,987 | 17,987 | 1.00× | 44,071 | 43,835 | 0.99× |
| `digest/split/7/33/34/31` | Control | 17,987 | 17,987 | 1.00× | 44,071 | 43,835 | 0.99× |

### Dispatch

| Benchmark | Mul program | V1 exec | Mul exec | Mul / V1 | V1 tx | Mul tx | Mul / V1 |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `dispatch/010203/0/255/0` | Candidate | 29,125 | 45,933 | 1.58× | 58,761 | 74,177 | 1.26× |
| `dispatch/010203/0/255/0` | Control | 29,125 | 41,687 | 1.43× | 58,761 | 69,807 | 1.19× |
| `dispatch/010203/0/255/1` | Candidate | 29,112 | 45,591 | 1.57× | 58,748 | 73,835 | 1.26× |
| `dispatch/010203/0/255/1` | Control | 29,112 | 41,345 | 1.42× | 58,748 | 69,465 | 1.18× |
| `dispatch/010203/0/255/127` | Candidate | 29,125 | 45,933 | 1.58× | 58,761 | 74,177 | 1.26× |
| `dispatch/010203/0/255/127` | Control | 29,125 | 41,687 | 1.43× | 58,761 | 69,807 | 1.19× |
| `dispatch/010203/0/255/15` | Candidate | 29,125 | 45,933 | 1.58× | 58,761 | 74,177 | 1.26× |
| `dispatch/010203/0/255/15` | Control | 29,125 | 41,687 | 1.43× | 58,761 | 69,807 | 1.19× |
| `dispatch/010203/0/255/2` | Candidate | 23,090 | 37,489 | 1.62× | 52,726 | 65,733 | 1.25× |
| `dispatch/010203/0/255/2` | Control | 23,090 | 37,726 | 1.63× | 52,726 | 65,846 | 1.25× |
| `dispatch/010203/0/255/255` | Candidate | 29,125 | 45,933 | 1.58× | 58,761 | 74,177 | 1.26× |
| `dispatch/010203/0/255/255` | Control | 29,125 | 41,687 | 1.43× | 58,761 | 69,807 | 1.19× |
| `dispatch/010203/0/255/3` | Candidate | 17,010 | 28,963 | 1.70× | 46,646 | 57,207 | 1.23× |
| `dispatch/010203/0/255/3` | Control | 17,010 | 33,683 | 1.98× | 46,646 | 61,803 | 1.32× |
| `dispatch/010203/0/255/4` | Candidate | 29,125 | 45,933 | 1.58× | 58,761 | 74,177 | 1.26× |
| `dispatch/010203/0/255/4` | Control | 29,125 | 41,687 | 1.43× | 58,761 | 69,807 | 1.19× |
| `dispatch/010203/0/255/5` | Candidate | 29,125 | 45,933 | 1.58× | 58,761 | 74,177 | 1.26× |
| `dispatch/010203/0/255/5` | Control | 29,125 | 41,687 | 1.43× | 58,761 | 69,807 | 1.19× |
| `dispatch/010203/0/255/7` | Candidate | 29,125 | 45,933 | 1.58× | 58,761 | 74,177 | 1.26× |
| `dispatch/010203/0/255/7` | Control | 29,125 | 41,687 | 1.43× | 58,761 | 69,807 | 1.19× |
| `dispatch/010203/0/255/9` | Candidate | 29,125 | 45,933 | 1.58× | 58,761 | 74,177 | 1.26× |
| `dispatch/010203/0/255/9` | Control | 29,125 | 41,687 | 1.43× | 58,761 | 69,807 | 1.19× |
| `dispatch/09010501/3/15/0` | Candidate | 44,841 | 54,422 | 1.21× | 77,629 | 84,246 | 1.09× |
| `dispatch/09010501/3/15/0` | Control | 44,841 | 45,693 | 1.02× | 77,629 | 75,077 | 0.97× |
| `dispatch/09010501/3/15/1` | Candidate | 19,428 | 28,969 | 1.49× | 52,216 | 58,793 | 1.13× |
| `dispatch/09010501/3/15/1` | Control | 19,428 | 33,689 | 1.73× | 52,216 | 63,073 | 1.21× |
| `dispatch/09010501/3/15/127` | Candidate | 44,841 | 54,422 | 1.21× | 77,629 | 84,246 | 1.09× |
| `dispatch/09010501/3/15/127` | Control | 44,841 | 45,693 | 1.02× | 77,629 | 75,077 | 0.97× |
| `dispatch/09010501/3/15/15` | Candidate | 44,841 | 54,422 | 1.21× | 77,629 | 84,246 | 1.09× |
| `dispatch/09010501/3/15/15` | Control | 44,841 | 45,693 | 1.02× | 77,629 | 75,077 | 0.97× |
| `dispatch/09010501/3/15/2` | Candidate | 44,841 | 54,422 | 1.21× | 77,629 | 84,246 | 1.09× |
| `dispatch/09010501/3/15/2` | Control | 44,841 | 45,693 | 1.02× | 77,629 | 75,077 | 0.97× |
| `dispatch/09010501/3/15/255` | Candidate | 44,841 | 54,422 | 1.21× | 77,629 | 84,246 | 1.09× |
| `dispatch/09010501/3/15/255` | Control | 44,841 | 45,693 | 1.02× | 77,629 | 75,077 | 0.97× |
| `dispatch/09010501/3/15/3` | Candidate | 44,841 | 54,422 | 1.21× | 77,629 | 84,246 | 1.09× |
| `dispatch/09010501/3/15/3` | Control | 44,841 | 45,693 | 1.02× | 77,629 | 75,077 | 0.97× |
| `dispatch/09010501/3/15/4` | Candidate | 44,841 | 54,422 | 1.21× | 77,629 | 84,246 | 1.09× |
| `dispatch/09010501/3/15/4` | Control | 44,841 | 45,693 | 1.02× | 77,629 | 75,077 | 0.97× |
| `dispatch/09010501/3/15/5` | Candidate | 27,908 | 37,452 | 1.34× | 60,696 | 67,276 | 1.11× |
| `dispatch/09010501/3/15/5` | Control | 27,908 | 37,689 | 1.35× | 60,696 | 67,073 | 1.11× |
| `dispatch/09010501/3/15/7` | Candidate | 44,841 | 54,422 | 1.21× | 77,629 | 84,246 | 1.09× |
| `dispatch/09010501/3/15/7` | Control | 44,841 | 45,693 | 1.02× | 77,629 | 75,077 | 0.97× |
| `dispatch/09010501/3/15/9` | Candidate | 44,828 | 54,080 | 1.21× | 77,616 | 83,904 | 1.08× |
| `dispatch/09010501/3/15/9` | Control | 44,828 | 45,351 | 1.01× | 77,616 | 74,735 | 0.96× |

### Growth

| Benchmark | Mul program | V1 exec | Mul exec | Mul / V1 | V1 tx | Mul tx | Mul / V1 |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `growth/Lengths/17/5/2/32/local` | Candidate | 183,345 | 205,558 | 1.12× | 213,309 | 235,854 | 1.11× |
| `growth/Lengths/17/5/2/32/local` | Control | 183,345 | 205,558 | 1.12× | 213,309 | 235,854 | 1.11× |
| `growth/Rows/0/2/0/32/local` | Candidate | 2,061 | 2,061 | 1.00× | 23,581 | 23,581 | 1.00× |
| `growth/Rows/0/2/0/32/local` | Control | 2,061 | 2,061 | 1.00× | 23,581 | 23,581 | 1.00× |
| `growth/Rows/9/2/0/33/local` | Candidate | 16,741 | 15,177 | 0.91× | 41,673 | 40,061 | 0.96× |
| `growth/Rows/9/2/0/33/local` | Control | 16,741 | 15,177 | 0.91× | 41,673 | 40,061 | 0.96× |
| `growth/Saved/15/3/1/31/local` | Candidate | 394,898 | 414,845 | 1.05× | 431,326 | 453,481 | 1.05× |
| `growth/Saved/15/3/1/31/local` | Control | 394,898 | 414,845 | 1.05× | 431,326 | 453,481 | 1.05× |
| `growth/Stream/8/1/0/65/local` | Candidate | 978,248 | 989,526 | 1.01× | 1,019,904 | 1,032,326 | 1.01× |
| `growth/Stream/8/1/0/65/local` | Control | 978,248 | 989,526 | 1.01× | 1,019,904 | 1,032,326 | 1.01× |
| `growth/Stream/9/3/1/33/reply-0-true` | Candidate | 491,404 | 660,241 | 1.34× | 535,872 | 713,409 | 1.33× |
| `growth/Stream/9/3/1/33/reply-0-true` | Control | 491,404 | 660,241 | 1.34× | 535,872 | 713,409 | 1.33× |
| `growth/Stream/9/3/1/33/reply-1-true` | Candidate | 491,486 | 660,240 | 1.34× | 535,954 | 713,408 | 1.33× |
| `growth/Stream/9/3/1/33/reply-1-true` | Control | 491,486 | 660,240 | 1.34× | 535,954 | 713,408 | 1.33× |
| `growth/Stream/9/3/1/33/reply-31-true` | Candidate | 491,834 | 660,709 | 1.34× | 536,302 | 713,877 | 1.33× |
| `growth/Stream/9/3/1/33/reply-31-true` | Control | 491,834 | 660,709 | 1.34× | 536,302 | 713,877 | 1.33× |
| `growth/Stream/9/3/1/33/reply-32-true` | Candidate | 491,874 | 660,792 | 1.34× | 536,342 | 713,960 | 1.33× |
| `growth/Stream/9/3/1/33/reply-32-true` | Control | 491,874 | 660,792 | 1.34× | 536,342 | 713,960 | 1.33× |
| `growth/Stream/9/3/1/33/reply-33-true` | Candidate | 491,956 | 660,751 | 1.34× | 536,424 | 713,919 | 1.33× |
| `growth/Stream/9/3/1/33/reply-33-true` | Control | 491,956 | 660,751 | 1.34× | 536,424 | 713,919 | 1.33× |
| `growth/Stream/9/3/1/33/reply-5-false` | Candidate | 64,722 | 111,454 | 1.72× | 109,190 | 164,622 | 1.51× |
| `growth/Stream/9/3/1/33/reply-5-false` | Control | 64,722 | 111,454 | 1.72× | 109,190 | 164,622 | 1.51× |

### Input bits

| Benchmark | Mul program | V1 exec | Mul exec | Mul / V1 | V1 tx | Mul tx | Mul / V1 |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `input_bits/commute/12/3/16045704239680537959` | Candidate | 37,541 | 56,227 | 1.50× | 61,629 | 82,803 | 1.34× |
| `input_bits/commute/12/3/16045704239680537959` | Control | 37,541 | 35,888 | 0.96× | 61,629 | 59,764 | 0.97× |
| `input_bits/commute/16/0/16045704239680537959` | Candidate | 35,132 | 56,227 | 1.60× | 59,056 | 82,791 | 1.40× |
| `input_bits/commute/16/0/16045704239680537959` | Control | 35,132 | 35,888 | 1.02× | 59,056 | 59,752 | 1.01× |
| `input_bits/commute/3/1/16045704239680537959` | Candidate | 37,541 | 56,227 | 1.50× | 61,581 | 82,755 | 1.34× |
| `input_bits/commute/3/1/16045704239680537959` | Control | 37,541 | 35,888 | 0.96× | 61,581 | 59,716 | 0.97× |
| `input_bits/commute/8/0/16045704239680537959` | Candidate | 35,132 | 56,227 | 1.60× | 59,008 | 82,743 | 1.40× |
| `input_bits/commute/8/0/16045704239680537959` | Control | 35,132 | 35,888 | 1.02× | 59,008 | 59,704 | 1.01× |
| `input_bits/mask_first/12/3/16045704239680537959` | Candidate | 37,541 | 56,227 | 1.50× | 61,629 | 82,827 | 1.34× |
| `input_bits/mask_first/12/3/16045704239680537959` | Control | 37,541 | 35,888 | 0.96× | 61,629 | 59,764 | 0.97× |
| `input_bits/mask_first/16/0/16045704239680537959` | Candidate | 35,132 | 56,227 | 1.60× | 59,056 | 82,791 | 1.40× |
| `input_bits/mask_first/16/0/16045704239680537959` | Control | 35,132 | 35,888 | 1.02× | 59,056 | 59,752 | 1.01× |
| `input_bits/mask_first/3/1/16045704239680537959` | Candidate | 37,541 | 56,227 | 1.50× | 61,581 | 82,767 | 1.34× |
| `input_bits/mask_first/3/1/16045704239680537959` | Control | 37,541 | 35,888 | 0.96× | 61,581 | 59,716 | 0.97× |
| `input_bits/mask_first/8/0/16045704239680537959` | Candidate | 35,132 | 56,227 | 1.60× | 59,008 | 82,743 | 1.40× |
| `input_bits/mask_first/8/0/16045704239680537959` | Control | 35,132 | 35,888 | 1.02× | 59,008 | 59,704 | 1.01× |
| `input_bits/mixed_words/12/3/16045704239680537959` | Candidate | 42,167 | 64,741 | 1.54× | 66,631 | 92,281 | 1.38× |
| `input_bits/mixed_words/12/3/16045704239680537959` | Control | 42,167 | 43,072 | 1.02× | 66,631 | 67,756 | 1.02× |
| `input_bits/mixed_words/16/0/16045704239680537959` | Candidate | 39,758 | 64,741 | 1.63× | 64,058 | 92,269 | 1.44× |
| `input_bits/mixed_words/16/0/16045704239680537959` | Control | 39,758 | 43,072 | 1.08× | 64,058 | 67,744 | 1.06× |
| `input_bits/mixed_words/3/1/16045704239680537959` | Candidate | 42,167 | 64,741 | 1.54× | 66,583 | 92,233 | 1.39× |
| `input_bits/mixed_words/3/1/16045704239680537959` | Control | 42,167 | 43,072 | 1.02× | 66,583 | 67,708 | 1.02× |
| `input_bits/mixed_words/8/0/16045704239680537959` | Candidate | 39,758 | 64,741 | 1.63× | 64,010 | 92,221 | 1.44× |
| `input_bits/mixed_words/8/0/16045704239680537959` | Control | 39,758 | 43,072 | 1.08× | 64,010 | 67,696 | 1.06× |
| `input_bits/reverse/12/3/16045704239680537959` | Candidate | 37,541 | 51,507 | 1.37× | 61,629 | 77,519 | 1.26× |
| `input_bits/reverse/12/3/16045704239680537959` | Control | 37,541 | 35,888 | 0.96× | 61,629 | 59,764 | 0.97× |
| `input_bits/reverse/16/0/16045704239680537959` | Candidate | 35,132 | 51,507 | 1.47× | 59,056 | 77,507 | 1.31× |
| `input_bits/reverse/16/0/16045704239680537959` | Control | 35,132 | 35,888 | 1.02× | 59,056 | 59,752 | 1.01× |
| `input_bits/reverse/3/1/16045704239680537959` | Candidate | 37,541 | 51,507 | 1.37× | 61,581 | 77,471 | 1.26× |
| `input_bits/reverse/3/1/16045704239680537959` | Control | 37,541 | 35,888 | 0.96× | 61,581 | 59,716 | 0.97× |
| `input_bits/reverse/8/0/16045704239680537959` | Candidate | 35,132 | 35,644 | 1.01× | 59,008 | 60,856 | 1.03× |
| `input_bits/reverse/8/0/16045704239680537959` | Control | 35,132 | 35,888 | 1.02× | 59,008 | 59,704 | 1.01× |

### Opaque

| Benchmark | Mul program | V1 exec | Mul exec | Mul / V1 | V1 tx | Mul tx | Mul / V1 |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `opaque/contract/List/3/edit` | Candidate | 405,132 | 373,851 | 0.92× | 450,384 | 420,427 | 0.93× |
| `opaque/contract/List/3/edit` | Control | 405,132 | 373,851 | 0.92× | 450,384 | 420,427 | 0.93× |
| `opaque/contract/List/3/encode` | Candidate | 361,776 | 329,547 | 0.91× | 403,596 | 372,027 | 0.92× |
| `opaque/contract/List/3/encode` | Control | 361,776 | 329,547 | 0.91× | 403,596 | 372,027 | 0.92× |
| `opaque/contract/List/3/forward` | Candidate | 21,503 | 54,235 | 2.52× | 45,463 | 82,375 | 1.81× |
| `opaque/contract/List/3/forward` | Control | 21,503 | 54,235 | 2.52× | 45,463 | 82,375 | 1.81× |
| `opaque/contract/List/3/iterate` | Candidate | 387,985 | 348,885 | 0.90× | 430,325 | 390,181 | 0.91× |
| `opaque/contract/List/3/iterate` | Control | 387,985 | 348,885 | 0.90× | 430,325 | 390,181 | 0.91× |
| `opaque/contract/List/3/memo` | Candidate | 413,482 | 368,692 | 0.89× | 459,550 | 414,988 | 0.90× |
| `opaque/contract/List/3/memo` | Control | 413,482 | 368,692 | 0.89× | 459,550 | 414,988 | 0.90× |
| `opaque/contract/List/3/project` | Candidate | 382,405 | 339,869 | 0.89× | 425,701 | 383,093 | 0.90× |
| `opaque/contract/List/3/project` | Control | 382,405 | 339,869 | 0.89× | 425,701 | 383,093 | 0.90× |
| `opaque/contract/List/3/two_reads` | Candidate | 399,787 | 363,082 | 0.91× | 444,535 | 408,086 | 0.92× |
| `opaque/contract/List/3/two_reads` | Control | 399,787 | 363,082 | 0.91× | 444,535 | 408,086 | 0.92× |
| `opaque/contract/List/3/validate` | Candidate | 361,776 | 329,547 | 0.91× | 403,596 | 372,027 | 0.92× |
| `opaque/contract/List/3/validate` | Control | 361,776 | 329,547 | 0.91× | 403,596 | 372,027 | 0.92× |
| `opaque/contract/List/5/edit` | Candidate | 589,749 | 511,676 | 0.87× | 635,001 | 558,252 | 0.88× |
| `opaque/contract/List/5/edit` | Control | 589,749 | 511,676 | 0.87× | 635,001 | 558,252 | 0.88× |
| `opaque/contract/List/5/encode` | Candidate | 546,393 | 467,373 | 0.86× | 588,213 | 509,853 | 0.87× |
| `opaque/contract/List/5/encode` | Control | 546,393 | 467,373 | 0.86× | 588,213 | 509,853 | 0.87× |
| `opaque/contract/List/5/forward` | Candidate | 21,926 | 54,659 | 2.49× | 45,886 | 82,799 | 1.80× |
| `opaque/contract/List/5/forward` | Control | 21,926 | 54,659 | 2.49× | 45,886 | 82,799 | 1.80× |
| `opaque/contract/List/5/iterate` | Candidate | 592,045 | 514,559 | 0.87× | 634,385 | 555,855 | 0.88× |
| `opaque/contract/List/5/iterate` | Control | 592,045 | 514,559 | 0.87× | 634,385 | 555,855 | 0.88× |
| `opaque/contract/List/5/memo` | Candidate | 597,905 | 506,323 | 0.85× | 643,973 | 552,619 | 0.86× |
| `opaque/contract/List/5/memo` | Control | 597,905 | 506,323 | 0.85× | 643,973 | 552,619 | 0.86× |
| `opaque/contract/List/5/project` | Candidate | 566,781 | 477,452 | 0.84× | 610,077 | 520,676 | 0.85× |
| `opaque/contract/List/5/project` | Control | 566,781 | 477,452 | 0.84× | 610,077 | 520,676 | 0.85× |
| `opaque/contract/List/5/two_reads` | Candidate | 584,163 | 500,665 | 0.86× | 628,911 | 545,669 | 0.87× |
| `opaque/contract/List/5/two_reads` | Control | 584,163 | 500,665 | 0.86× | 628,911 | 545,669 | 0.87× |
| `opaque/contract/List/5/validate` | Candidate | 546,393 | 467,373 | 0.86× | 588,213 | 509,853 | 0.87× |
| `opaque/contract/List/5/validate` | Control | 546,393 | 467,373 | 0.86× | 588,213 | 509,853 | 0.87× |
| `opaque/failed/List/3/encode` | Candidate | 7,849 | 19,203 | 2.45× | 49,669 | 61,683 | 1.24× |
| `opaque/failed/List/3/encode` | Control | 7,849 | 19,203 | 2.45× | 49,669 | 61,683 | 1.24× |
| `opaque/failed/List/3/project` | Candidate | 7,615 | 18,978 | 2.49× | 50,911 | 62,202 | 1.22× |
| `opaque/failed/List/3/project` | Control | 7,615 | 18,978 | 2.49× | 50,911 | 62,202 | 1.22× |
| `opaque/failed/List/5/encode` | Candidate | 8,034 | 19,389 | 2.41× | 49,854 | 61,869 | 1.24× |
| `opaque/failed/List/5/encode` | Control | 8,034 | 19,389 | 2.41× | 49,854 | 61,869 | 1.24× |
| `opaque/failed/List/5/project` | Candidate | 7,615 | 18,978 | 2.49× | 50,911 | 62,202 | 1.22× |
| `opaque/failed/List/5/project` | Control | 7,615 | 18,978 | 2.49× | 50,911 | 62,202 | 1.22× |
| `opaque/identity/List/3/edit` | Candidate | 103,136 | 44,191 | 0.43× | 141,536 | 73,747 | 0.52× |
| `opaque/identity/List/3/edit` | Control | 103,136 | 44,191 | 0.43× | 141,536 | 73,747 | 0.52× |
| `opaque/identity/List/3/encode` | Candidate | 87,252 | 4,690 | 0.05× | 121,888 | 30,566 | 0.25× |
| `opaque/identity/List/3/encode` | Control | 87,252 | 4,690 | 0.05× | 121,888 | 30,566 | 0.25× |
| `opaque/identity/List/3/forward` | Candidate | 11,383 | 4,237 | 0.37× | 37,675 | 29,565 | 0.78× |
| `opaque/identity/List/3/forward` | Control | 11,383 | 4,237 | 0.37× | 37,675 | 29,565 | 0.78× |
| `opaque/identity/List/3/iterate` | Candidate | 102,765 | 4,819 | 0.05× | 138,345 | 30,847 | 0.22× |
| `opaque/identity/List/3/iterate` | Control | 102,765 | 4,819 | 0.05× | 138,345 | 30,847 | 0.22× |
| `opaque/identity/List/3/memo` | Candidate | 96,186 | 54,093 | 0.56× | 132,330 | 84,253 | 0.64× |
| `opaque/identity/List/3/memo` | Control | 96,186 | 54,093 | 0.56× | 132,330 | 84,253 | 0.64× |
| `opaque/identity/List/3/project` | Candidate | 94,587 | 27,687 | 0.29× | 130,411 | 55,667 | 0.43× |
| `opaque/identity/List/3/project` | Control | 94,587 | 27,687 | 0.29× | 130,411 | 55,667 | 0.43× |
| `opaque/identity/List/3/two_reads` | Candidate | 98,343 | 51,116 | 0.52× | 134,807 | 80,852 | 0.60× |
| `opaque/identity/List/3/two_reads` | Control | 98,343 | 51,116 | 0.52× | 134,807 | 80,852 | 0.60× |
| `opaque/identity/List/3/validate` | Candidate | 87,252 | 4,690 | 0.05× | 121,888 | 30,566 | 0.25× |
| `opaque/identity/List/3/validate` | Control | 87,252 | 4,690 | 0.05× | 121,888 | 30,566 | 0.25× |
| `opaque/identity/List/5/edit` | Candidate | 156,863 | 44,614 | 0.28× | 207,303 | 78,226 | 0.38× |
| `opaque/identity/List/5/edit` | Control | 156,863 | 44,614 | 0.28× | 207,303 | 78,226 | 0.38× |
| `opaque/identity/List/5/encode` | Candidate | 137,174 | 5,111 | 0.04× | 181,250 | 35,043 | 0.19× |
| `opaque/identity/List/5/encode` | Control | 137,174 | 5,111 | 0.04× | 181,250 | 35,043 | 0.19× |
| `opaque/identity/List/5/forward` | Candidate | 11,803 | 4,657 | 0.39× | 42,127 | 34,041 | 0.81× |
| `opaque/identity/List/5/forward` | Control | 11,803 | 4,657 | 0.39× | 42,127 | 34,041 | 0.81× |
| `opaque/identity/List/5/iterate` | Candidate | 162,706 | 5,001 | 0.03× | 208,282 | 35,097 | 0.17× |
| `opaque/identity/List/5/iterate` | Control | 162,706 | 5,001 | 0.03× | 208,282 | 35,097 | 0.17× |
| `opaque/identity/List/5/memo` | Candidate | 149,777 | 54,323 | 0.36× | 196,809 | 88,539 | 0.45× |
| `opaque/identity/List/5/memo` | Control | 149,777 | 54,323 | 0.36× | 196,809 | 88,539 | 0.45× |
| `opaque/identity/List/5/project` | Candidate | 148,077 | 27,870 | 0.19× | 194,165 | 59,906 | 0.31× |
| `opaque/identity/List/5/project` | Control | 148,077 | 27,870 | 0.19× | 194,165 | 59,906 | 0.31× |
| `opaque/identity/List/5/two_reads` | Candidate | 151,833 | 51,299 | 0.34× | 199,221 | 85,091 | 0.43× |
| `opaque/identity/List/5/two_reads` | Control | 151,833 | 51,299 | 0.34× | 199,221 | 85,091 | 0.43× |
| `opaque/identity/List/5/validate` | Candidate | 137,174 | 5,111 | 0.04× | 181,250 | 35,043 | 0.19× |
| `opaque/identity/List/5/validate` | Control | 137,174 | 5,111 | 0.04× | 181,250 | 35,043 | 0.19× |

### Packing

| Benchmark | Mul program | V1 exec | Mul exec | Mul / V1 | V1 tx | Mul tx | Mul / V1 |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `packing/tails1/id0/nestedfalse/separatefalse/remotefalse/Echo/3/33/63` | Candidate | 329,138 | 398,183 | 1.21× | 373,774 | 451,411 | 1.21× |
| `packing/tails1/id0/nestedfalse/separatefalse/remotefalse/Echo/3/33/63` | Control | 329,138 | 335,821 | 1.02× | 373,774 | 387,577 | 1.04× |
| `packing/tails1/id0/nestedfalse/separatefalse/remotefalse/Hash/3/33/63` | Candidate | 315,979 | 349,724 | 1.11× | 357,691 | 395,800 | 1.11× |
| `packing/tails1/id0/nestedfalse/separatefalse/remotefalse/Hash/3/33/63` | Control | 315,979 | 287,362 | 0.91× | 357,691 | 332,094 | 0.93× |
| `packing/tails1/id0/nestedfalse/separatefalse/remotefalse/Return/3/33/63` | Candidate | 324,492 | 335,930 | 1.04× | 367,112 | 381,322 | 1.04× |
| `packing/tails1/id0/nestedfalse/separatefalse/remotefalse/Return/3/33/63` | Control | 324,492 | 267,412 | 0.82× | 367,112 | 313,592 | 0.85× |
| `packing/tails1/id0/nestedfalse/separatefalse/remotefalse/Revert/3/33/63` | Candidate | 323,793 | 335,231 | 1.04× | 366,413 | 380,623 | 1.04× |
| `packing/tails1/id0/nestedfalse/separatefalse/remotefalse/Revert/3/33/63` | Control | 323,793 | 266,716 | 0.82× | 366,413 | 312,896 | 0.85× |
| `packing/tails1/id0/nestedfalse/separatefalse/remotefalse/Saved/3/33/63` | Candidate | 328,581 | 366,632 | 1.12× | 371,613 | 414,512 | 1.12× |
| `packing/tails1/id0/nestedfalse/separatefalse/remotefalse/Saved/3/33/63` | Control | 328,581 | 304,269 | 0.93× | 371,613 | 350,677 | 0.94× |
| `packing/tails1/id0/nestedfalse/separatefalse/remotefalse/Snapshot/3/33/63` | Candidate | 654,509 | 528,133 | 0.81× | 699,965 | 595,473 | 0.85× |
| `packing/tails1/id0/nestedfalse/separatefalse/remotefalse/Snapshot/3/33/63` | Control | 654,509 | 476,943 | 0.73× | 699,965 | 542,715 | 0.78× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/15/0/0` | Candidate | 1,281,784 | 1,741,959 | 1.36× | 1,327,240 | 1,794,055 | 1.35× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/15/0/0` | Control | 1,281,784 | 466,402 | 0.36× | 1,327,240 | 518,978 | 0.39× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/15/31/32` | Candidate | 1,283,801 | 1,743,979 | 1.36× | 1,329,257 | 1,796,075 | 1.35× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/15/31/32` | Control | 1,283,801 | 545,133 | 0.42× | 1,329,257 | 597,709 | 0.45× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/15/32/33` | Candidate | 1,283,756 | 1,743,934 | 1.36× | 1,329,212 | 1,796,030 | 1.35× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/15/32/33` | Control | 1,283,756 | 545,133 | 0.42× | 1,329,212 | 597,709 | 0.45× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/15/33/31` | Candidate | 1,284,729 | 1,744,909 | 1.36× | 1,330,185 | 1,797,005 | 1.35× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/15/33/31` | Control | 1,284,729 | 546,106 | 0.43× | 1,330,185 | 598,682 | 0.45× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/16/0/0` | Candidate | 1,359,304 | 1,848,323 | 1.36× | 1,404,760 | 1,900,419 | 1.35× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/16/0/0` | Control | 1,359,304 | 367,088 | 0.27× | 1,404,760 | 419,664 | 0.30× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/16/31/32` | Candidate | 1,361,465 | 1,850,487 | 1.36× | 1,406,921 | 1,902,583 | 1.35× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/16/31/32` | Control | 1,361,465 | 449,939 | 0.33× | 1,406,921 | 502,515 | 0.36× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/16/32/33` | Candidate | 1,361,417 | 1,850,439 | 1.36× | 1,406,873 | 1,902,535 | 1.35× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/16/32/33` | Control | 1,361,417 | 449,939 | 0.33× | 1,406,873 | 502,515 | 0.36× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/16/33/31` | Candidate | 1,362,465 | 1,851,488 | 1.36× | 1,407,921 | 1,903,584 | 1.35× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/16/33/31` | Control | 1,362,465 | 450,987 | 0.33× | 1,407,921 | 503,563 | 0.36× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/17/0/0` | Candidate | 1,436,826 | 1,954,689 | 1.36× | 1,482,282 | 2,006,785 | 1.35× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/17/0/0` | Control | 1,436,826 | 519,423 | 0.36× | 1,482,282 | 571,999 | 0.39× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/17/31/32` | Candidate | 1,439,132 | 1,956,998 | 1.36× | 1,484,588 | 2,009,094 | 1.35× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/17/31/32` | Control | 1,439,132 | 606,396 | 0.42× | 1,484,588 | 658,972 | 0.44× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/17/32/33` | Candidate | 1,439,081 | 1,956,947 | 1.36× | 1,484,537 | 2,009,043 | 1.35× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/17/32/33` | Control | 1,439,081 | 606,396 | 0.42× | 1,484,537 | 658,972 | 0.44× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/17/33/31` | Candidate | 1,440,204 | 1,958,071 | 1.36× | 1,485,660 | 2,010,167 | 1.35× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/17/33/31` | Control | 1,440,204 | 607,519 | 0.42× | 1,485,660 | 660,095 | 0.44× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/7/0/0` | Candidate | 661,683 | 891,109 | 1.35× | 707,139 | 943,205 | 1.33× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/7/0/0` | Control | 661,683 | 254,388 | 0.38× | 707,139 | 306,964 | 0.43× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/7/31/32` | Candidate | 662,592 | 892,020 | 1.35× | 708,048 | 944,116 | 1.33× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/7/31/32` | Control | 662,592 | 300,194 | 0.45× | 708,048 | 352,770 | 0.50× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/7/32/33` | Candidate | 662,571 | 891,999 | 1.35× | 708,027 | 944,095 | 1.33× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/7/32/33` | Control | 662,571 | 300,194 | 0.45× | 708,027 | 352,770 | 0.50× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/7/33/31` | Candidate | 662,973 | 892,401 | 1.35× | 708,429 | 944,497 | 1.33× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/7/33/31` | Control | 662,973 | 300,596 | 0.45× | 708,429 | 353,172 | 0.50× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/8/0/0` | Candidate | 739,189 | 997,459 | 1.35× | 784,645 | 1,049,555 | 1.34× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/8/0/0` | Control | 739,189 | 218,337 | 0.30× | 784,645 | 270,913 | 0.35× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/8/31/32` | Candidate | 740,234 | 998,505 | 1.35× | 785,690 | 1,050,601 | 1.34× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/8/31/32` | Control | 740,234 | 268,255 | 0.36× | 785,690 | 320,831 | 0.41× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/8/32/33` | Candidate | 740,210 | 998,481 | 1.35× | 785,666 | 1,050,577 | 1.34× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/8/32/33` | Control | 740,210 | 268,255 | 0.36× | 785,666 | 320,831 | 0.41× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/8/33/31` | Candidate | 740,680 | 998,952 | 1.35× | 786,136 | 1,051,048 | 1.34× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/8/33/31` | Control | 740,680 | 268,725 | 0.36× | 786,136 | 321,301 | 0.41× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/9/0/0` | Candidate | 816,697 | 1,103,811 | 1.35× | 862,153 | 1,155,907 | 1.34× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/9/0/0` | Control | 816,697 | 307,381 | 0.38× | 862,153 | 359,957 | 0.42× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/9/31/32` | Candidate | 817,878 | 1,104,993 | 1.35× | 863,334 | 1,157,089 | 1.34× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/9/31/32` | Control | 817,878 | 361,412 | 0.44× | 863,334 | 413,988 | 0.48× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/9/32/33` | Candidate | 817,851 | 1,104,966 | 1.35× | 863,307 | 1,157,062 | 1.34× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/9/32/33` | Control | 817,851 | 361,412 | 0.44× | 863,307 | 413,988 | 0.48× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/9/33/31` | Candidate | 818,391 | 1,105,507 | 1.35× | 863,847 | 1,157,603 | 1.34× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/9/33/31` | Control | 818,391 | 361,952 | 0.44× | 863,847 | 414,528 | 0.48× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotetrue/Echo/4/0/7` | Candidate | 656,210 | 655,398 | 1.00× | 709,170 | 720,466 | 1.02× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotetrue/Echo/4/0/7` | Control | 656,210 | 578,876 | 0.88× | 709,170 | 642,672 | 0.91× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotetrue/Echo/4/252/7` | Candidate | 657,952 | 656,744 | 1.00× | 710,912 | 721,812 | 1.02× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotetrue/Echo/4/252/7` | Control | 657,952 | 580,222 | 0.88× | 710,912 | 644,018 | 0.91× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotetrue/Echo/4/253/7` | Candidate | 543,722 | 487,818 | 0.90× | 596,682 | 552,886 | 0.93× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotetrue/Echo/4/253/7` | Control | 543,722 | 420,100 | 0.77× | 596,682 | 483,896 | 0.81× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotetrue/Echo/4/31/7` | Candidate | 656,496 | 655,713 | 1.00× | 709,456 | 720,781 | 1.02× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotetrue/Echo/4/31/7` | Control | 656,496 | 579,192 | 0.88× | 709,456 | 642,988 | 0.91× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotetrue/Echo/4/32/7` | Candidate | 656,484 | 655,701 | 1.00× | 709,444 | 720,769 | 1.02× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotetrue/Echo/4/32/7` | Control | 656,484 | 579,180 | 0.88× | 709,444 | 642,976 | 0.91× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotetrue/Echo/4/33/7` | Candidate | 656,771 | 656,018 | 1.00× | 709,731 | 721,086 | 1.02× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotetrue/Echo/4/33/7` | Control | 656,771 | 579,496 | 0.88× | 709,731 | 643,292 | 0.91× |
| `packing/tails2/id2/nestedfalse/separatetrue/remotefalse/Echo/3/33/63` | Candidate | 359,126 | 524,168 | 1.46× | 410,470 | 588,180 | 1.43× |
| `packing/tails2/id2/nestedfalse/separatetrue/remotefalse/Echo/3/33/63` | Control | 359,126 | 456,191 | 1.27× | 410,470 | 518,931 | 1.26× |
| `packing/tails2/id2/nestedfalse/separatetrue/remotefalse/Hash/3/33/63` | Candidate | 345,738 | 475,380 | 1.37× | 394,158 | 532,264 | 1.35× |
| `packing/tails2/id2/nestedfalse/separatetrue/remotefalse/Hash/3/33/63` | Control | 345,738 | 407,403 | 1.18× | 394,158 | 463,015 | 1.17× |
| `packing/tails2/id2/nestedfalse/separatetrue/remotefalse/Return/3/33/63` | Candidate | 352,299 | 477,476 | 1.36× | 401,839 | 534,820 | 1.33× |
| `packing/tails2/id2/nestedfalse/separatetrue/remotefalse/Return/3/33/63` | Control | 352,299 | 409,499 | 1.16× | 401,839 | 465,559 | 1.16× |
| `packing/tails2/id2/nestedfalse/separatetrue/remotefalse/Revert/3/33/63` | Candidate | 351,374 | 476,545 | 1.36× | 400,914 | 533,889 | 1.33× |
| `packing/tails2/id2/nestedfalse/separatetrue/remotefalse/Revert/3/33/63` | Control | 351,374 | 408,569 | 1.16× | 400,914 | 464,629 | 1.16× |
| `packing/tails2/id2/nestedfalse/separatetrue/remotefalse/Saved/3/33/63` | Candidate | 356,388 | 492,434 | 1.38× | 406,468 | 551,122 | 1.36× |
| `packing/tails2/id2/nestedfalse/separatetrue/remotefalse/Saved/3/33/63` | Control | 356,388 | 424,457 | 1.19× | 406,468 | 481,873 | 1.19× |
| `packing/tails2/id2/nestedfalse/separatetrue/remotefalse/Snapshot/3/33/63` | Candidate | 1,018,780 | 687,235 | 0.67× | 1,073,412 | 768,411 | 0.72× |
| `packing/tails2/id2/nestedfalse/separatetrue/remotefalse/Snapshot/3/33/63` | Control | 1,018,780 | 636,044 | 0.62× | 1,073,412 | 715,596 | 0.67× |
| `packing/tails3/id1/nestedtrue/separatetrue/remotefalse/Echo/3/33/63` | Candidate | 417,222 | 523,577 | 1.25× | 470,510 | 589,229 | 1.25× |
| `packing/tails3/id1/nestedtrue/separatetrue/remotefalse/Echo/3/33/63` | Control | 417,222 | 523,577 | 1.25× | 470,510 | 589,229 | 1.25× |
| `packing/tails3/id1/nestedtrue/separatetrue/remotefalse/Hash/3/33/63` | Candidate | 403,534 | 474,351 | 1.18× | 453,898 | 532,875 | 1.17× |
| `packing/tails3/id1/nestedtrue/separatetrue/remotefalse/Hash/3/33/63` | Control | 403,534 | 474,351 | 1.18× | 453,898 | 532,875 | 1.17× |
| `packing/tails3/id1/nestedtrue/separatetrue/remotefalse/Return/3/33/63` | Candidate | 410,287 | 476,719 | 1.16× | 461,771 | 535,691 | 1.16× |
| `packing/tails3/id1/nestedtrue/separatetrue/remotefalse/Return/3/33/63` | Control | 410,287 | 476,719 | 1.16× | 461,771 | 535,691 | 1.16× |
| `packing/tails3/id1/nestedtrue/separatetrue/remotefalse/Revert/3/33/63` | Candidate | 409,061 | 475,488 | 1.16× | 460,545 | 534,460 | 1.16× |
| `packing/tails3/id1/nestedtrue/separatetrue/remotefalse/Revert/3/33/63` | Control | 409,061 | 475,488 | 1.16× | 460,545 | 534,460 | 1.16× |
| `packing/tails3/id1/nestedtrue/separatetrue/remotefalse/Saved/3/33/63` | Candidate | 414,376 | 491,600 | 1.19× | 466,400 | 551,928 | 1.18× |
| `packing/tails3/id1/nestedtrue/separatetrue/remotefalse/Saved/3/33/63` | Control | 414,376 | 491,600 | 1.19× | 466,400 | 551,928 | 1.18× |
| `packing/tails3/id1/nestedtrue/separatetrue/remotefalse/Snapshot/3/33/63` | Candidate | 1,425,737 | 1,389,103 | 0.97× | 1,486,409 | 1,489,379 | 1.00× |
| `packing/tails3/id1/nestedtrue/separatetrue/remotefalse/Snapshot/3/33/63` | Control | 1,425,737 | 1,337,911 | 0.94× | 1,486,409 | 1,436,679 | 0.97× |
| `packing/tails4/id3/nestedfalse/separatetrue/remotefalse/Echo/3/33/63` | Candidate | 476,410 | 605,224 | 1.27× | 531,270 | 673,820 | 1.27× |
| `packing/tails4/id3/nestedfalse/separatetrue/remotefalse/Echo/3/33/63` | Control | 476,410 | 605,224 | 1.27× | 531,270 | 673,820 | 1.27× |
| `packing/tails4/id3/nestedfalse/separatetrue/remotefalse/Hash/3/33/63` | Candidate | 462,687 | 555,946 | 1.20× | 514,623 | 617,542 | 1.20× |
| `packing/tails4/id3/nestedfalse/separatetrue/remotefalse/Hash/3/33/63` | Control | 462,687 | 555,946 | 1.20× | 514,623 | 617,542 | 1.20× |
| `packing/tails4/id3/nestedfalse/separatetrue/remotefalse/Return/3/33/63` | Candidate | 469,463 | 558,458 | 1.19× | 522,519 | 620,502 | 1.19× |
| `packing/tails4/id3/nestedfalse/separatetrue/remotefalse/Return/3/33/63` | Control | 469,463 | 558,458 | 1.19× | 522,519 | 620,502 | 1.19× |
| `packing/tails4/id3/nestedfalse/separatetrue/remotefalse/Revert/3/33/63` | Candidate | 468,203 | 557,191 | 1.19× | 521,259 | 619,235 | 1.19× |
| `packing/tails4/id3/nestedfalse/separatetrue/remotefalse/Revert/3/33/63` | Control | 468,203 | 557,191 | 1.19× | 521,259 | 619,235 | 1.19× |
| `packing/tails4/id3/nestedfalse/separatetrue/remotefalse/Saved/3/33/63` | Candidate | 473,552 | 573,219 | 1.21× | 527,148 | 636,619 | 1.21× |
| `packing/tails4/id3/nestedfalse/separatetrue/remotefalse/Saved/3/33/63` | Control | 473,552 | 573,219 | 1.21× | 527,148 | 636,619 | 1.21× |
| `packing/tails4/id3/nestedfalse/separatetrue/remotefalse/Snapshot/3/33/63` | Candidate | 1,728,200 | 1,209,211 | 0.70× | 1,792,904 | 1,308,703 | 0.73× |
| `packing/tails4/id3/nestedfalse/separatetrue/remotefalse/Snapshot/3/33/63` | Control | 1,728,200 | 1,158,020 | 0.67× | 1,792,904 | 1,256,016 | 0.70× |

### Projection

| Benchmark | Mul program | V1 exec | Mul exec | Mul / V1 | V1 tx | Mul tx | Mul / V1 |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `projection/contract/Fixed/2/edit` | Candidate | 317,392 | 297,936 | 0.94× | 361,396 | 343,328 | 0.95× |
| `projection/contract/Fixed/2/edit` | Control | 317,392 | 297,936 | 0.94× | 361,396 | 343,328 | 0.95× |
| `projection/contract/Fixed/2/encode` | Candidate | 267,559 | 253,633 | 0.95× | 307,519 | 295,033 | 0.96× |
| `projection/contract/Fixed/2/encode` | Control | 267,559 | 253,633 | 0.95× | 307,519 | 295,033 | 0.96× |
| `projection/contract/Fixed/2/forward` | Candidate | 21,365 | 54,096 | 2.53× | 45,325 | 82,236 | 1.81× |
| `projection/contract/Fixed/2/forward` | Control | 21,365 | 54,096 | 2.53× | 45,325 | 82,236 | 1.81× |
| `projection/contract/Fixed/2/iterate` | Candidate | 284,004 | 259,045 | 0.91× | 324,484 | 299,121 | 0.92× |
| `projection/contract/Fixed/2/iterate` | Control | 284,004 | 259,045 | 0.91× | 324,484 | 299,121 | 0.92× |
| `projection/contract/Fixed/2/memo` | Candidate | 319,343 | 292,857 | 0.92× | 363,551 | 338,085 | 0.93× |
| `projection/contract/Fixed/2/memo` | Control | 319,343 | 292,857 | 0.92× | 363,551 | 338,085 | 0.93× |
| `projection/contract/Fixed/2/project` | Candidate | 294,743 | 270,517 | 0.92× | 336,791 | 313,297 | 0.93× |
| `projection/contract/Fixed/2/project` | Control | 294,743 | 270,517 | 0.92× | 336,791 | 313,297 | 0.93× |
| `projection/contract/Fixed/2/two_reads` | Candidate | 312,125 | 287,246 | 0.92× | 355,625 | 331,182 | 0.93× |
| `projection/contract/Fixed/2/two_reads` | Control | 312,125 | 287,246 | 0.92× | 355,625 | 331,182 | 0.93× |
| `projection/contract/Fixed/2/validate` | Candidate | 267,559 | 253,633 | 0.95× | 307,519 | 295,033 | 0.96× |
| `projection/contract/Fixed/2/validate` | Control | 267,559 | 253,633 | 0.95× | 307,519 | 295,033 | 0.96× |
| `projection/contract/Groups/3/edit` | Candidate | 566,104 | 530,853 | 0.94× | 619,060 | 594,361 | 0.96× |
| `projection/contract/Groups/3/edit` | Control | 566,104 | 530,853 | 0.94× | 619,060 | 594,361 | 0.96× |
| `projection/contract/Groups/3/encode` | Candidate | 503,322 | 455,493 | 0.90× | 551,542 | 511,669 | 0.93× |
| `projection/contract/Groups/3/encode` | Control | 503,322 | 455,493 | 0.90× | 551,542 | 511,669 | 0.93× |
| `projection/contract/Groups/3/forward` | Candidate | 21,700 | 54,432 | 2.51× | 45,660 | 82,572 | 1.81× |
| `projection/contract/Groups/3/forward` | Control | 21,700 | 54,432 | 2.51× | 45,660 | 82,572 | 1.81× |
| `projection/contract/Groups/3/iterate` | Candidate | 561,812 | 496,273 | 0.88× | 612,064 | 554,529 | 0.91× |
| `projection/contract/Groups/3/iterate` | Control | 561,812 | 496,273 | 0.88× | 612,064 | 554,529 | 0.91× |
| `projection/contract/Groups/3/memo` | Candidate | 567,882 | 525,597 | 0.93× | 621,042 | 588,941 | 0.95× |
| `projection/contract/Groups/3/memo` | Control | 567,882 | 525,597 | 0.93× | 621,042 | 588,941 | 0.95× |
| `projection/contract/Groups/3/project` | Candidate | 543,266 | 503,241 | 0.93× | 594,266 | 564,137 | 0.95× |
| `projection/contract/Groups/3/project` | Control | 543,266 | 503,241 | 0.93× | 594,266 | 564,137 | 0.95× |
| `projection/contract/Groups/3/two_reads` | Candidate | 560,648 | 519,971 | 0.93× | 613,100 | 581,895 | 0.95× |
| `projection/contract/Groups/3/two_reads` | Control | 560,648 | 519,971 | 0.93× | 613,100 | 581,895 | 0.95× |
| `projection/contract/Groups/3/validate` | Candidate | 503,322 | 455,493 | 0.90× | 551,542 | 511,669 | 0.93× |
| `projection/contract/Groups/3/validate` | Control | 503,322 | 455,493 | 0.90× | 551,542 | 511,669 | 0.93× |
| `projection/failed/Fixed/2/encode` | Candidate | 7,788 | 19,143 | 2.46× | 47,748 | 60,543 | 1.27× |
| `projection/failed/Fixed/2/encode` | Control | 7,788 | 19,143 | 2.46× | 47,748 | 60,543 | 1.27× |
| `projection/failed/Fixed/2/project` | Candidate | 7,615 | 18,985 | 2.49× | 49,663 | 61,765 | 1.24× |
| `projection/failed/Fixed/2/project` | Control | 7,615 | 18,985 | 2.49× | 49,663 | 61,765 | 1.24× |
| `projection/failed/Groups/3/encode` | Candidate | 7,935 | 19,315 | 2.43× | 56,155 | 75,491 | 1.34× |
| `projection/failed/Groups/3/encode` | Control | 7,935 | 19,315 | 2.43× | 56,155 | 75,491 | 1.34× |
| `projection/failed/Groups/3/project` | Candidate | 7,615 | 19,034 | 2.50× | 58,615 | 79,930 | 1.36× |
| `projection/failed/Groups/3/project` | Control | 7,615 | 19,034 | 2.50× | 58,615 | 79,930 | 1.36× |
| `projection/identity/Fixed/2/edit` | Candidate | 80,623 | 44,053 | 0.55× | 114,431 | 72,921 | 0.64× |
| `projection/identity/Fixed/2/edit` | Control | 80,623 | 44,053 | 0.55× | 114,431 | 72,921 | 0.64× |
| `projection/identity/Fixed/2/encode` | Candidate | 64,739 | 4,551 | 0.07× | 96,147 | 29,727 | 0.31× |
| `projection/identity/Fixed/2/encode` | Control | 64,739 | 4,551 | 0.07× | 96,147 | 29,727 | 0.31× |
| `projection/identity/Fixed/2/forward` | Candidate | 11,244 | 4,098 | 0.36× | 36,836 | 28,726 | 0.78× |
| `projection/identity/Fixed/2/forward` | Control | 11,244 | 4,098 | 0.36× | 36,836 | 28,726 | 0.78× |
| `projection/identity/Fixed/2/iterate` | Candidate | 75,203 | 4,758 | 0.06× | 107,283 | 30,086 | 0.28× |
| `projection/identity/Fixed/2/iterate` | Control | 75,203 | 4,758 | 0.06× | 107,283 | 30,086 | 0.28× |
| `projection/identity/Fixed/2/memo` | Candidate | 73,754 | 54,032 | 0.73× | 106,234 | 83,480 | 0.79× |
| `projection/identity/Fixed/2/memo` | Control | 73,754 | 54,032 | 0.73× | 106,234 | 83,480 | 0.79× |
| `projection/identity/Fixed/2/project` | Candidate | 72,153 | 27,627 | 0.38× | 104,337 | 54,919 | 0.53× |
| `projection/identity/Fixed/2/project` | Control | 72,153 | 27,627 | 0.38× | 104,337 | 54,919 | 0.53× |
| `projection/identity/Fixed/2/two_reads` | Candidate | 75,909 | 51,055 | 0.67× | 108,473 | 80,091 | 0.74× |
| `projection/identity/Fixed/2/two_reads` | Control | 75,909 | 51,055 | 0.67× | 108,473 | 80,091 | 0.74× |
| `projection/identity/Fixed/2/validate` | Candidate | 64,739 | 4,551 | 0.07× | 96,147 | 29,727 | 0.31× |
| `projection/identity/Fixed/2/validate` | Control | 64,739 | 4,551 | 0.07× | 96,147 | 29,727 | 0.31× |
| `projection/identity/Groups/3/edit` | Candidate | 112,933 | 44,388 | 0.39× | 154,653 | 76,052 | 0.49× |
| `projection/identity/Groups/3/edit` | Control | 112,933 | 44,388 | 0.39× | 154,653 | 76,052 | 0.49× |
| `projection/identity/Groups/3/encode` | Candidate | 97,049 | 4,885 | 0.05× | 134,969 | 32,833 | 0.24× |
| `projection/identity/Groups/3/encode` | Control | 97,049 | 4,885 | 0.05× | 134,969 | 32,833 | 0.24× |
| `projection/identity/Groups/3/forward` | Candidate | 11,578 | 4,432 | 0.38× | 39,918 | 31,832 | 0.80× |
| `projection/identity/Groups/3/forward` | Control | 11,578 | 4,432 | 0.38× | 39,918 | 31,832 | 0.80× |
| `projection/identity/Groups/3/iterate` | Candidate | 112,452 | 4,904 | 0.04× | 151,340 | 33,004 | 0.22× |
| `projection/identity/Groups/3/iterate` | Control | 112,452 | 4,904 | 0.04× | 151,340 | 33,004 | 0.22× |
| `projection/identity/Groups/3/memo` | Candidate | 105,891 | 54,194 | 0.51× | 145,319 | 86,438 | 0.59× |
| `projection/identity/Groups/3/memo` | Control | 105,891 | 54,194 | 0.51× | 145,319 | 86,438 | 0.59× |
| `projection/identity/Groups/3/project` | Candidate | 104,274 | 27,772 | 0.27× | 143,394 | 57,860 | 0.40× |
| `projection/identity/Groups/3/project` | Control | 104,274 | 27,772 | 0.27× | 143,394 | 57,860 | 0.40× |
| `projection/identity/Groups/3/two_reads` | Candidate | 108,030 | 51,201 | 0.47× | 147,802 | 83,033 | 0.56× |
| `projection/identity/Groups/3/two_reads` | Control | 108,030 | 51,201 | 0.47× | 147,802 | 83,033 | 0.56× |
| `projection/identity/Groups/3/validate` | Candidate | 97,049 | 4,885 | 0.05× | 134,969 | 32,833 | 0.24× |
| `projection/identity/Groups/3/validate` | Control | 97,049 | 4,885 | 0.05× | 134,969 | 32,833 | 0.24× |
| `projection/invalid/Fixed/2/0/encode` | Candidate | 189,345 | 119,520 | 0.63× | 229,305 | 160,920 | 0.70× |
| `projection/invalid/Fixed/2/0/encode` | Control | 189,345 | 119,520 | 0.63× | 229,305 | 160,920 | 0.70× |
| `projection/invalid/Fixed/2/0/project` | Candidate | 198,773 | 119,532 | 0.60× | 240,821 | 162,312 | 0.67× |
| `projection/invalid/Fixed/2/0/project` | Control | 198,773 | 119,532 | 0.60× | 240,821 | 162,312 | 0.67× |
| `projection/invalid/Fixed/2/1/encode` | Candidate | 185,256 | 115,431 | 0.62× | 225,216 | 156,831 | 0.70× |
| `projection/invalid/Fixed/2/1/encode` | Control | 185,256 | 115,431 | 0.62× | 225,216 | 156,831 | 0.70× |
| `projection/invalid/Fixed/2/1/project` | Candidate | 194,684 | 115,443 | 0.59× | 236,732 | 158,223 | 0.67× |
| `projection/invalid/Fixed/2/1/project` | Control | 194,684 | 115,443 | 0.59× | 236,732 | 158,223 | 0.67× |
| `projection/invalid/Fixed/2/2/encode` | Candidate | 255,220 | 154,121 | 0.60× | 295,180 | 195,521 | 0.66× |
| `projection/invalid/Fixed/2/2/encode` | Control | 255,220 | 154,121 | 0.60× | 295,180 | 195,521 | 0.66× |
| `projection/invalid/Fixed/2/2/project` | Candidate | 264,648 | 154,133 | 0.58× | 306,696 | 196,913 | 0.64× |
| `projection/invalid/Fixed/2/2/project` | Control | 264,648 | 154,133 | 0.58× | 306,696 | 196,913 | 0.64× |
| `projection/invalid/Fixed/2/3/encode` | Candidate | 213,166 | 139,637 | 0.66× | 253,126 | 181,037 | 0.72× |
| `projection/invalid/Fixed/2/3/encode` | Control | 213,166 | 139,637 | 0.66× | 253,126 | 181,037 | 0.72× |
| `projection/invalid/Fixed/2/3/project` | Candidate | 222,594 | 139,649 | 0.63× | 264,642 | 182,429 | 0.69× |
| `projection/invalid/Fixed/2/3/project` | Control | 222,594 | 139,649 | 0.63× | 264,642 | 182,429 | 0.69× |
| `projection/invalid/Fixed/2/4/encode` | Candidate | 166,917 | 154,109 | 0.92× | 206,877 | 195,509 | 0.95× |
| `projection/invalid/Fixed/2/4/encode` | Control | 166,917 | 154,109 | 0.92× | 206,877 | 195,509 | 0.95× |
| `projection/invalid/Fixed/2/4/project` | Candidate | 176,345 | 154,121 | 0.87× | 218,393 | 196,901 | 0.90× |
| `projection/invalid/Fixed/2/4/project` | Control | 176,345 | 154,121 | 0.87× | 218,393 | 196,901 | 0.90× |
| `projection/invalid/Fixed/2/5/encode` | Candidate | 238,426 | 139,637 | 0.59× | 278,386 | 181,037 | 0.65× |
| `projection/invalid/Fixed/2/5/encode` | Control | 238,426 | 139,637 | 0.59× | 278,386 | 181,037 | 0.65× |
| `projection/invalid/Fixed/2/5/project` | Candidate | 247,854 | 139,649 | 0.56× | 289,902 | 182,429 | 0.63× |
| `projection/invalid/Fixed/2/5/project` | Control | 247,854 | 139,649 | 0.56× | 289,902 | 182,429 | 0.63× |
| `projection/invalid/Fixed/2/6/encode` | Candidate | 23,609 | 50,724 | 2.15× | 63,569 | 92,124 | 1.45× |
| `projection/invalid/Fixed/2/6/encode` | Control | 23,609 | 50,724 | 2.15× | 63,569 | 92,124 | 1.45× |
| `projection/invalid/Fixed/2/6/project` | Candidate | 23,609 | 50,736 | 2.15× | 65,657 | 93,516 | 1.42× |
| `projection/invalid/Fixed/2/6/project` | Control | 23,609 | 50,736 | 2.15× | 65,657 | 93,516 | 1.42× |
| `projection/invalid/Fixed/2/7/encode` | Candidate | 19,391 | 40,478 | 2.09× | 59,351 | 81,878 | 1.38× |
| `projection/invalid/Fixed/2/7/encode` | Control | 19,391 | 40,478 | 2.09× | 59,351 | 81,878 | 1.38× |
| `projection/invalid/Fixed/2/7/project` | Candidate | 19,391 | 40,491 | 2.09× | 61,439 | 83,271 | 1.36× |
| `projection/invalid/Fixed/2/7/project` | Control | 19,391 | 40,491 | 2.09× | 61,439 | 83,271 | 1.36× |
| `projection/invalid/Groups/3/0/encode` | Candidate | 412,930 | 360,436 | 0.87× | 461,150 | 416,612 | 0.90× |
| `projection/invalid/Groups/3/0/encode` | Control | 412,930 | 360,436 | 0.87× | 461,150 | 416,612 | 0.90× |
| `projection/invalid/Groups/3/0/project` | Candidate | 435,307 | 360,473 | 0.83× | 486,307 | 421,369 | 0.87× |
| `projection/invalid/Groups/3/0/project` | Control | 435,307 | 360,473 | 0.83× | 486,307 | 421,369 | 0.87× |
| `projection/invalid/Groups/3/1/encode` | Candidate | 408,841 | 356,347 | 0.87× | 457,061 | 412,523 | 0.90× |
| `projection/invalid/Groups/3/1/encode` | Control | 408,841 | 356,347 | 0.87× | 457,061 | 412,523 | 0.90× |
| `projection/invalid/Groups/3/1/project` | Candidate | 431,218 | 356,384 | 0.83× | 482,218 | 417,280 | 0.87× |
| `projection/invalid/Groups/3/1/project` | Control | 431,218 | 356,384 | 0.83× | 482,218 | 417,280 | 0.87× |
| `projection/invalid/Groups/3/2/encode` | Candidate | 490,793 | 437,162 | 0.89× | 539,013 | 493,338 | 0.92× |
| `projection/invalid/Groups/3/2/encode` | Control | 490,793 | 437,162 | 0.89× | 539,013 | 493,338 | 0.92× |
| `projection/invalid/Groups/3/2/project` | Candidate | 513,170 | 437,200 | 0.85× | 564,170 | 498,096 | 0.88× |
| `projection/invalid/Groups/3/2/project` | Control | 513,170 | 437,200 | 0.85× | 564,170 | 498,096 | 0.88× |
| `projection/invalid/Groups/3/3/encode` | Candidate | 436,751 | 385,768 | 0.88× | 484,971 | 441,944 | 0.91× |
| `projection/invalid/Groups/3/3/encode` | Control | 436,751 | 385,768 | 0.88× | 484,971 | 441,944 | 0.91× |
| `projection/invalid/Groups/3/3/project` | Candidate | 459,128 | 385,805 | 0.84× | 510,128 | 446,701 | 0.88× |
| `projection/invalid/Groups/3/3/project` | Control | 459,128 | 385,805 | 0.84× | 510,128 | 446,701 | 0.88× |
| `projection/invalid/Groups/3/4/encode` | Candidate | 390,502 | 380,955 | 0.98× | 438,722 | 437,131 | 1.00× |
| `projection/invalid/Groups/3/4/encode` | Control | 390,502 | 380,955 | 0.98× | 438,722 | 437,131 | 1.00× |
| `projection/invalid/Groups/3/4/project` | Candidate | 412,879 | 380,992 | 0.92× | 463,879 | 441,888 | 0.95× |
| `projection/invalid/Groups/3/4/project` | Control | 412,879 | 380,992 | 0.92× | 463,879 | 441,888 | 0.95× |
| `projection/invalid/Groups/3/5/encode` | Candidate | 462,011 | 401,822 | 0.87× | 510,231 | 457,998 | 0.90× |
| `projection/invalid/Groups/3/5/encode` | Control | 462,011 | 401,822 | 0.87× | 510,231 | 457,998 | 0.90× |
| `projection/invalid/Groups/3/5/project` | Candidate | 484,388 | 401,859 | 0.83× | 535,388 | 462,755 | 0.86× |
| `projection/invalid/Groups/3/5/project` | Control | 484,388 | 401,859 | 0.83× | 535,388 | 462,755 | 0.86× |
| `projection/invalid/Groups/3/6/encode` | Candidate | 23,756 | 50,955 | 2.14× | 71,976 | 107,131 | 1.49× |
| `projection/invalid/Groups/3/6/encode` | Control | 23,756 | 50,955 | 2.14× | 71,976 | 107,131 | 1.49× |
| `projection/invalid/Groups/3/6/project` | Candidate | 23,756 | 50,992 | 2.15× | 74,756 | 111,888 | 1.50× |
| `projection/invalid/Groups/3/6/project` | Control | 23,756 | 50,992 | 2.15× | 74,756 | 111,888 | 1.50× |
| `projection/invalid/Groups/3/7/encode` | Candidate | 19,391 | 40,503 | 2.09× | 67,611 | 96,679 | 1.43× |
| `projection/invalid/Groups/3/7/encode` | Control | 19,391 | 40,503 | 2.09× | 67,611 | 96,679 | 1.43× |
| `projection/invalid/Groups/3/7/project` | Candidate | 19,391 | 40,540 | 2.09× | 70,391 | 101,436 | 1.44× |
| `projection/invalid/Groups/3/7/project` | Control | 19,391 | 40,540 | 2.09× | 70,391 | 101,436 | 1.44× |
| `projection/invalid/List/3/0/encode` | Candidate | 283,484 | 122,663 | 0.43× | 325,304 | 165,143 | 0.51× |
| `projection/invalid/List/3/0/encode` | Control | 283,484 | 122,663 | 0.43× | 325,304 | 165,143 | 0.51× |
| `projection/invalid/List/3/0/project` | Candidate | 292,912 | 122,669 | 0.42× | 336,208 | 165,893 | 0.49× |
| `projection/invalid/List/3/0/project` | Control | 292,912 | 122,669 | 0.42× | 336,208 | 165,893 | 0.49× |
| `projection/invalid/List/3/1/encode` | Candidate | 279,395 | 126,656 | 0.45× | 321,215 | 169,136 | 0.53× |
| `projection/invalid/List/3/1/encode` | Control | 279,395 | 126,656 | 0.45× | 321,215 | 169,136 | 0.53× |
| `projection/invalid/List/3/1/project` | Candidate | 288,823 | 126,662 | 0.44× | 332,119 | 169,886 | 0.51× |
| `projection/invalid/List/3/1/project` | Control | 288,823 | 126,662 | 0.44× | 332,119 | 169,886 | 0.51× |
| `projection/invalid/List/3/2/encode` | Candidate | 349,359 | 161,257 | 0.46× | 391,179 | 203,737 | 0.52× |
| `projection/invalid/List/3/2/encode` | Control | 349,359 | 161,257 | 0.46× | 391,179 | 203,737 | 0.52× |
| `projection/invalid/List/3/2/project` | Candidate | 358,787 | 161,263 | 0.45× | 402,083 | 204,487 | 0.51× |
| `projection/invalid/List/3/2/project` | Control | 358,787 | 161,263 | 0.45× | 402,083 | 204,487 | 0.51× |
| `projection/invalid/List/3/3/encode` | Candidate | 307,305 | 60,789 | 0.20× | 349,125 | 103,269 | 0.30× |
| `projection/invalid/List/3/3/encode` | Control | 307,305 | 60,789 | 0.20× | 349,125 | 103,269 | 0.30× |
| `projection/invalid/List/3/3/project` | Candidate | 316,733 | 60,796 | 0.19× | 360,029 | 104,020 | 0.29× |
| `projection/invalid/List/3/3/project` | Control | 316,733 | 60,796 | 0.19× | 360,029 | 104,020 | 0.29× |
| `projection/invalid/List/3/4/encode` | Candidate | 261,056 | 126,656 | 0.49× | 302,876 | 169,136 | 0.56× |
| `projection/invalid/List/3/4/encode` | Control | 261,056 | 126,656 | 0.49× | 302,876 | 169,136 | 0.56× |
| `projection/invalid/List/3/4/project` | Candidate | 270,484 | 126,662 | 0.47× | 313,780 | 169,886 | 0.54× |
| `projection/invalid/List/3/4/project` | Control | 270,484 | 126,662 | 0.47× | 313,780 | 169,886 | 0.54× |
| `projection/invalid/List/3/5/encode` | Candidate | 332,565 | 146,773 | 0.44× | 374,385 | 189,253 | 0.51× |
| `projection/invalid/List/3/5/encode` | Control | 332,565 | 146,773 | 0.44× | 374,385 | 189,253 | 0.51× |
| `projection/invalid/List/3/5/project` | Candidate | 341,993 | 146,779 | 0.43× | 385,289 | 190,003 | 0.49× |
| `projection/invalid/List/3/5/project` | Control | 341,993 | 146,779 | 0.43× | 385,289 | 190,003 | 0.49× |
| `projection/invalid/List/3/6/encode` | Candidate | 23,670 | 50,843 | 2.15× | 65,490 | 93,323 | 1.42× |
| `projection/invalid/List/3/6/encode` | Control | 23,670 | 50,843 | 2.15× | 65,490 | 93,323 | 1.42× |
| `projection/invalid/List/3/6/project` | Candidate | 23,670 | 50,850 | 2.15× | 66,966 | 94,074 | 1.40× |
| `projection/invalid/List/3/6/project` | Control | 23,670 | 50,850 | 2.15× | 66,966 | 94,074 | 1.40× |
| `projection/invalid/List/3/7/encode` | Candidate | 19,391 | 40,478 | 2.09× | 61,211 | 82,958 | 1.36× |
| `projection/invalid/List/3/7/encode` | Control | 19,391 | 40,478 | 2.09× | 61,211 | 82,958 | 1.36× |
| `projection/invalid/List/3/7/project` | Candidate | 19,391 | 40,484 | 2.09× | 62,687 | 83,708 | 1.34× |
| `projection/invalid/List/3/7/project` | Control | 19,391 | 40,484 | 2.09× | 62,687 | 83,708 | 1.34× |
| `projection/invalid/List/5/0/encode` | Candidate | 467,859 | 122,848 | 0.26× | 509,679 | 165,328 | 0.32× |
| `projection/invalid/List/5/0/encode` | Control | 467,859 | 122,848 | 0.26× | 509,679 | 165,328 | 0.32× |
| `projection/invalid/List/5/0/project` | Candidate | 477,287 | 122,855 | 0.26× | 520,583 | 166,079 | 0.32× |
| `projection/invalid/List/5/0/project` | Control | 477,287 | 122,855 | 0.26× | 520,583 | 166,079 | 0.32× |
| `projection/invalid/List/5/1/encode` | Candidate | 463,770 | 126,841 | 0.27× | 505,590 | 169,321 | 0.33× |
| `projection/invalid/List/5/1/encode` | Control | 463,770 | 126,841 | 0.27× | 505,590 | 169,321 | 0.33× |
| `projection/invalid/List/5/1/project` | Candidate | 473,198 | 126,848 | 0.27× | 516,494 | 170,072 | 0.33× |
| `projection/invalid/List/5/1/project` | Control | 473,198 | 126,848 | 0.27× | 516,494 | 170,072 | 0.33× |
| `projection/invalid/List/5/2/encode` | Candidate | 533,734 | 161,443 | 0.30× | 575,554 | 203,923 | 0.35× |
| `projection/invalid/List/5/2/encode` | Control | 533,734 | 161,443 | 0.30× | 575,554 | 203,923 | 0.35× |
| `projection/invalid/List/5/2/project` | Candidate | 543,162 | 161,449 | 0.30× | 586,458 | 204,673 | 0.35× |
| `projection/invalid/List/5/2/project` | Control | 543,162 | 161,449 | 0.30× | 586,458 | 204,673 | 0.35× |
| `projection/invalid/List/5/3/encode` | Candidate | 491,680 | 60,975 | 0.12× | 533,500 | 103,455 | 0.19× |
| `projection/invalid/List/5/3/encode` | Control | 491,680 | 60,975 | 0.12× | 533,500 | 103,455 | 0.19× |
| `projection/invalid/List/5/3/project` | Candidate | 501,108 | 60,981 | 0.12× | 544,404 | 104,205 | 0.19× |
| `projection/invalid/List/5/3/project` | Control | 501,108 | 60,981 | 0.12× | 544,404 | 104,205 | 0.19× |
| `projection/invalid/List/5/4/encode` | Candidate | 445,431 | 126,841 | 0.28× | 487,251 | 169,321 | 0.35× |
| `projection/invalid/List/5/4/encode` | Control | 445,431 | 126,841 | 0.28× | 487,251 | 169,321 | 0.35× |
| `projection/invalid/List/5/4/project` | Candidate | 454,859 | 126,848 | 0.28× | 498,155 | 170,072 | 0.34× |
| `projection/invalid/List/5/4/project` | Control | 454,859 | 126,848 | 0.28× | 498,155 | 170,072 | 0.34× |
| `projection/invalid/List/5/5/encode` | Candidate | 516,940 | 146,958 | 0.28× | 558,760 | 189,438 | 0.34× |
| `projection/invalid/List/5/5/encode` | Control | 516,940 | 146,958 | 0.28× | 558,760 | 189,438 | 0.34× |
| `projection/invalid/List/5/5/project` | Candidate | 526,368 | 146,965 | 0.28× | 569,664 | 190,189 | 0.33× |
| `projection/invalid/List/5/5/project` | Control | 526,368 | 146,965 | 0.28× | 569,664 | 190,189 | 0.33× |
| `projection/invalid/List/5/6/encode` | Candidate | 23,855 | 51,029 | 2.14× | 65,675 | 93,509 | 1.42× |
| `projection/invalid/List/5/6/encode` | Control | 23,855 | 51,029 | 2.14× | 65,675 | 93,509 | 1.42× |
| `projection/invalid/List/5/6/project` | Candidate | 23,855 | 51,035 | 2.14× | 67,151 | 94,259 | 1.40× |
| `projection/invalid/List/5/6/project` | Control | 23,855 | 51,035 | 2.14× | 67,151 | 94,259 | 1.40× |
| `projection/invalid/List/5/7/encode` | Candidate | 19,391 | 40,478 | 2.09× | 61,211 | 82,958 | 1.36× |
| `projection/invalid/List/5/7/encode` | Control | 19,391 | 40,478 | 2.09× | 61,211 | 82,958 | 1.36× |
| `projection/invalid/List/5/7/project` | Candidate | 19,391 | 40,484 | 2.09× | 62,687 | 83,708 | 1.34× |
| `projection/invalid/List/5/7/project` | Control | 19,391 | 40,484 | 2.09× | 62,687 | 83,708 | 1.34× |

### Ragged

| Benchmark | Mul program | V1 exec | Mul exec | Mul / V1 | V1 tx | Mul tx | Mul / V1 |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `ragged/table1/step1/reorderedfalse/remotefalse/shortfalse/Hash/2/2` | Candidate | 282,486 | 265,434 | 0.94× | 321,938 | 309,266 | 0.96× |
| `ragged/table1/step1/reorderedfalse/remotefalse/shortfalse/Hash/2/2` | Control | 282,486 | 98,171 | 0.35× | 321,938 | 125,807 | 0.39× |
| `ragged/table1/step1/reorderedfalse/remotefalse/shortfalse/Return/2/2` | Candidate | 290,921 | 251,518 | 0.86× | 331,153 | 294,666 | 0.89× |
| `ragged/table1/step1/reorderedfalse/remotefalse/shortfalse/Return/2/2` | Control | 290,921 | 105,362 | 0.36× | 331,153 | 133,590 | 0.40× |
| `ragged/table17/step1/reorderedfalse/remotefalse/shortfalse/Hash/18/2` | Candidate | 1,885,586 | 1,274,287 | 0.68× | 1,933,686 | 1,347,771 | 0.70× |
| `ragged/table17/step1/reorderedfalse/remotefalse/shortfalse/Hash/18/2` | Control | 1,885,586 | 677,571 | 0.36× | 1,933,686 | 720,079 | 0.37× |
| `ragged/table17/step1/reorderedfalse/remotefalse/shortfalse/Return/18/2` | Candidate | 1,894,991 | 1,261,401 | 0.67× | 1,943,999 | 1,334,073 | 0.69× |
| `ragged/table17/step1/reorderedfalse/remotefalse/shortfalse/Return/18/2` | Control | 1,894,991 | 685,760 | 0.36× | 1,943,999 | 728,860 | 0.37× |
| `ragged/table3/step1/reorderedfalse/remotefalse/shortfalse/Hash/4/2` | Candidate | 482,944 | 391,657 | 0.81× | 522,956 | 438,029 | 0.84× |
| `ragged/table3/step1/reorderedfalse/remotefalse/shortfalse/Hash/4/2` | Control | 482,944 | 170,558 | 0.35× | 522,956 | 199,642 | 0.38× |
| `ragged/table3/step1/reorderedfalse/remotefalse/shortfalse/Return/4/2` | Candidate | 491,486 | 377,852 | 0.77× | 532,406 | 423,540 | 0.80× |
| `ragged/table3/step1/reorderedfalse/remotefalse/shortfalse/Return/4/2` | Control | 491,486 | 177,857 | 0.36× | 532,406 | 207,533 | 0.39× |
| `ragged/table5/step3/reorderedfalse/remotetrue/shortfalse/Hash/6/2` | Candidate | 710,320 | 914,322 | 1.29× | 753,452 | 968,958 | 1.29× |
| `ragged/table5/step3/reorderedfalse/remotetrue/shortfalse/Hash/6/2` | Control | 710,320 | 914,322 | 1.29× | 753,452 | 968,958 | 1.29× |
| `ragged/table5/step3/reorderedfalse/remotetrue/shortfalse/Return/6/2` | Candidate | 718,964 | 900,620 | 1.25× | 763,004 | 954,560 | 1.25× |
| `ragged/table5/step3/reorderedfalse/remotetrue/shortfalse/Return/6/2` | Control | 718,964 | 900,620 | 1.25× | 763,004 | 954,560 | 1.25× |
| `ragged/table7/step2/reorderedtrue/remotefalse/shortfalse/Hash/8/2` | Candidate | 898,360 | 643,897 | 0.72× | 941,116 | 698,505 | 0.74× |
| `ragged/table7/step2/reorderedtrue/remotefalse/shortfalse/Hash/8/2` | Control | 898,360 | 638,666 | 0.71× | 941,116 | 693,306 | 0.74× |
| `ragged/table7/step2/reorderedtrue/remotefalse/shortfalse/Return/8/2` | Candidate | 907,132 | 630,329 | 0.69× | 950,796 | 684,253 | 0.72× |
| `ragged/table7/step2/reorderedtrue/remotefalse/shortfalse/Return/8/2` | Control | 907,132 | 627,195 | 0.69× | 950,796 | 680,707 | 0.72× |

### Recursion

| Benchmark | Mul program | V1 exec | Mul exec | Mul / V1 | V1 tx | Mul tx | Mul / V1 |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `recursion/accumulator/0/17` | Candidate | 7,174 | 12,361 | 1.72× | 29,798 | 36,557 | 1.23× |
| `recursion/accumulator/0/17` | Control | 7,174 | 16,164 | 2.25× | 29,798 | 41,208 | 1.38× |
| `recursion/accumulator/1/17` | Candidate | 19,310 | 27,361 | 1.42× | 41,934 | 51,557 | 1.23× |
| `recursion/accumulator/1/17` | Control | 19,310 | 37,071 | 1.92× | 41,934 | 62,115 | 1.48× |
| `recursion/accumulator/19/17` | Candidate | 237,758 | 297,361 | 1.25× | 260,382 | 321,557 | 1.23× |
| `recursion/accumulator/19/17` | Control | 237,758 | 413,397 | 1.74× | 260,382 | 438,441 | 1.68× |
| `recursion/accumulator/7/17` | Candidate | 92,126 | 117,361 | 1.27× | 114,750 | 141,557 | 1.23× |
| `recursion/accumulator/7/17` | Control | 92,126 | 162,513 | 1.76× | 114,750 | 187,557 | 1.63× |
| `recursion/helper/0/17` | Candidate | 7,174 | 11,111 | 1.55× | 29,798 | 34,683 | 1.16× |
| `recursion/helper/0/17` | Control | 7,174 | 16,164 | 2.25× | 29,798 | 41,208 | 1.38× |
| `recursion/helper/1/17` | Candidate | 19,310 | 21,439 | 1.11× | 41,934 | 45,011 | 1.07× |
| `recursion/helper/1/17` | Control | 19,310 | 37,071 | 1.92× | 41,934 | 62,115 | 1.48× |
| `recursion/helper/19/17` | Candidate | 237,758 | 207,343 | 0.87× | 260,382 | 230,915 | 0.89× |
| `recursion/helper/19/17` | Control | 237,758 | 413,397 | 1.74× | 260,382 | 438,441 | 1.68× |
| `recursion/helper/7/17` | Candidate | 92,126 | 83,407 | 0.91× | 114,750 | 106,979 | 0.93× |
| `recursion/helper/7/17` | Control | 92,126 | 162,513 | 1.76× | 114,750 | 187,557 | 1.63× |
| `recursion/inverted/0/17` | Candidate | 7,174 | 13,273 | 1.85× | 29,798 | 37,125 | 1.25× |
| `recursion/inverted/0/17` | Control | 7,174 | 16,164 | 2.25× | 29,798 | 41,208 | 1.38× |
| `recursion/inverted/1/17` | Candidate | 19,310 | 25,720 | 1.33× | 41,934 | 49,572 | 1.18× |
| `recursion/inverted/1/17` | Control | 19,310 | 37,071 | 1.92× | 41,934 | 62,115 | 1.48× |
| `recursion/inverted/19/17` | Candidate | 237,758 | 249,766 | 1.05× | 260,382 | 273,618 | 1.05× |
| `recursion/inverted/19/17` | Control | 237,758 | 413,397 | 1.74× | 260,382 | 438,441 | 1.68× |
| `recursion/inverted/7/17` | Candidate | 92,126 | 100,402 | 1.09× | 114,750 | 124,254 | 1.08× |
| `recursion/inverted/7/17` | Control | 92,126 | 162,513 | 1.76× | 114,750 | 187,557 | 1.63× |

### Reduction

| Benchmark | Mul program | V1 exec | Mul exec | Mul / V1 | V1 tx | Mul tx | Mul / V1 |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `reduction/ascending/2/0/11` | Candidate | 31,618 | 81,092 | 2.56× | 55,554 | 110,416 | 1.99× |
| `reduction/ascending/2/0/11` | Control | 31,618 | 85,812 | 2.71× | 55,554 | 115,596 | 2.08× |
| `reduction/ascending/2/1/11` | Candidate | 31,618 | 81,092 | 2.56× | 55,554 | 110,416 | 1.99× |
| `reduction/ascending/2/1/11` | Control | 31,618 | 85,812 | 2.71× | 55,554 | 115,596 | 2.08× |
| `reduction/ascending/2/17/11` | Candidate | 31,618 | 81,092 | 2.56× | 55,554 | 110,416 | 1.99× |
| `reduction/ascending/2/17/11` | Control | 31,618 | 85,812 | 2.71× | 55,554 | 115,596 | 2.08× |
| `reduction/ascending/2/64/11` | Candidate | 31,618 | 81,092 | 2.56× | 55,554 | 110,416 | 1.99× |
| `reduction/ascending/2/64/11` | Control | 31,618 | 85,812 | 2.71× | 55,554 | 115,596 | 2.08× |
| `reduction/reverse/2/0/11` | Candidate | 31,618 | 85,772 | 2.71× | 55,554 | 115,556 | 2.08× |
| `reduction/reverse/2/0/11` | Control | 31,618 | 85,812 | 2.71× | 55,554 | 115,596 | 2.08× |
| `reduction/reverse/2/1/11` | Candidate | 31,618 | 85,772 | 2.71× | 55,554 | 115,556 | 2.08× |
| `reduction/reverse/2/1/11` | Control | 31,618 | 85,812 | 2.71× | 55,554 | 115,596 | 2.08× |
| `reduction/reverse/2/17/11` | Candidate | 31,618 | 85,772 | 2.71× | 55,554 | 115,556 | 2.08× |
| `reduction/reverse/2/17/11` | Control | 31,618 | 85,812 | 2.71× | 55,554 | 115,596 | 2.08× |
| `reduction/reverse/2/64/11` | Candidate | 31,618 | 85,772 | 2.71× | 55,554 | 115,556 | 2.08× |
| `reduction/reverse/2/64/11` | Control | 31,618 | 85,812 | 2.71× | 55,554 | 115,596 | 2.08× |
| `reduction/temporary/2/0/11` | Candidate | 31,618 | 85,812 | 2.71× | 55,554 | 115,596 | 2.08× |
| `reduction/temporary/2/0/11` | Control | 31,618 | 85,812 | 2.71× | 55,554 | 115,596 | 2.08× |
| `reduction/temporary/2/1/11` | Candidate | 31,618 | 85,812 | 2.71× | 55,554 | 115,596 | 2.08× |
| `reduction/temporary/2/1/11` | Control | 31,618 | 85,812 | 2.71× | 55,554 | 115,596 | 2.08× |
| `reduction/temporary/2/17/11` | Candidate | 31,618 | 85,812 | 2.71× | 55,554 | 115,596 | 2.08× |
| `reduction/temporary/2/17/11` | Control | 31,618 | 85,812 | 2.71× | 55,554 | 115,596 | 2.08× |
| `reduction/temporary/2/64/11` | Candidate | 31,618 | 85,812 | 2.71× | 55,554 | 115,596 | 2.08× |
| `reduction/temporary/2/64/11` | Control | 31,618 | 85,812 | 2.71× | 55,554 | 115,596 | 2.08× |

### Scalar bytes

| Benchmark | Mul program | V1 exec | Mul exec | Mul / V1 | V1 tx | Mul tx | Mul / V1 |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `scalar_bytes/checked/0/0/5036` | Candidate | 12,681 | 12,732 | 1.00× | 35,365 | 35,416 | 1.00× |
| `scalar_bytes/checked/0/0/5036` | Control | 12,681 | 12,732 | 1.00× | 35,365 | 35,416 | 1.00× |
| `scalar_bytes/checked/0/32/5036` | Candidate | 14,435 | 14,486 | 1.00× | 37,119 | 37,170 | 1.00× |
| `scalar_bytes/checked/0/32/5036` | Control | 14,435 | 14,486 | 1.00× | 37,119 | 37,170 | 1.00× |
| `scalar_bytes/checked/17/47/5036` | Candidate | 8,662 | 1,288 | 0.15× | 31,346 | 22,784 | 0.73× |
| `scalar_bytes/checked/17/47/5036` | Control | 8,662 | 1,288 | 0.15× | 31,346 | 22,784 | 0.73× |
| `scalar_bytes/checked/17/48/5036` | Candidate | 8,662 | 1,288 | 0.15× | 31,346 | 22,784 | 0.73× |
| `scalar_bytes/checked/17/48/5036` | Control | 8,662 | 1,288 | 0.15× | 31,346 | 22,784 | 0.73× |
| `scalar_bytes/checked/3/31/5036` | Candidate | 12,681 | 12,732 | 1.00× | 35,365 | 35,416 | 1.00× |
| `scalar_bytes/checked/3/31/5036` | Control | 12,681 | 12,732 | 1.00× | 35,365 | 35,416 | 1.00× |
| `scalar_bytes/checked/5/32/5036` | Candidate | 14,435 | 14,486 | 1.00× | 37,119 | 37,170 | 1.00× |
| `scalar_bytes/checked/5/32/5036` | Control | 14,435 | 14,486 | 1.00× | 37,119 | 37,170 | 1.00× |
| `scalar_bytes/checked/7/33/5036` | Candidate | 8,662 | 1,288 | 0.15× | 31,346 | 22,784 | 0.73× |
| `scalar_bytes/checked/7/33/5036` | Control | 8,662 | 1,288 | 0.15× | 31,346 | 22,784 | 0.73× |
| `scalar_bytes/flag/0/1/7` | Candidate | 22,160 | 21,584 | 0.97× | 45,444 | 44,796 | 0.99× |
| `scalar_bytes/flag/0/1/7` | Control | 22,160 | 21,584 | 0.97× | 45,444 | 44,796 | 0.99× |
| `scalar_bytes/flag/0/6/7` | Candidate | 22,160 | 21,584 | 0.97× | 45,444 | 44,796 | 0.99× |
| `scalar_bytes/flag/0/6/7` | Control | 22,160 | 21,584 | 0.97× | 45,444 | 44,796 | 0.99× |
| `scalar_bytes/flag/1/5/7` | Candidate | 22,160 | 16,052 | 0.72× | 45,444 | 38,924 | 0.86× |
| `scalar_bytes/flag/1/5/7` | Control | 22,160 | 16,052 | 0.72× | 45,444 | 38,924 | 0.86× |
| `scalar_bytes/flag/2/5/7` | Candidate | 8,662 | 8,739 | 1.01× | 31,946 | 31,599 | 0.99× |
| `scalar_bytes/flag/2/5/7` | Control | 8,662 | 8,739 | 1.01× | 31,946 | 31,599 | 0.99× |
| `scalar_bytes/long/0/0/5036` | Candidate | 19,928 | 17,132 | 0.86× | 43,704 | 40,684 | 0.93× |
| `scalar_bytes/long/0/0/5036` | Control | 19,928 | 17,132 | 0.86× | 43,704 | 40,684 | 0.93× |
| `scalar_bytes/long/0/32/5036` | Candidate | 19,989 | 17,193 | 0.86× | 43,765 | 40,745 | 0.93× |
| `scalar_bytes/long/0/32/5036` | Control | 19,989 | 17,193 | 0.86× | 43,765 | 40,745 | 0.93× |
| `scalar_bytes/long/17/47/5036` | Candidate | 20,035 | 17,196 | 0.86× | 43,811 | 40,748 | 0.93× |
| `scalar_bytes/long/17/47/5036` | Control | 20,035 | 17,196 | 0.86× | 43,811 | 40,748 | 0.93× |
| `scalar_bytes/long/17/48/5036` | Candidate | 20,035 | 17,196 | 0.86× | 43,811 | 40,748 | 0.93× |
| `scalar_bytes/long/17/48/5036` | Control | 20,035 | 17,196 | 0.86× | 43,811 | 40,748 | 0.93× |
| `scalar_bytes/long/3/31/5036` | Candidate | 19,989 | 17,150 | 0.86× | 43,765 | 40,702 | 0.93× |
| `scalar_bytes/long/3/31/5036` | Control | 19,989 | 17,150 | 0.86× | 43,765 | 40,702 | 0.93× |
| `scalar_bytes/long/5/32/5036` | Candidate | 19,989 | 17,193 | 0.86× | 43,765 | 40,745 | 0.93× |
| `scalar_bytes/long/5/32/5036` | Control | 19,989 | 17,193 | 0.86× | 43,765 | 40,745 | 0.93× |
| `scalar_bytes/long/7/33/5036` | Candidate | 19,992 | 17,196 | 0.86× | 43,768 | 40,748 | 0.93× |
| `scalar_bytes/long/7/33/5036` | Control | 19,992 | 17,196 | 0.86× | 43,768 | 40,748 | 0.93× |
| `scalar_bytes/runtime/0/0/5036` | Candidate | 22,288 | 19,880 | 0.89× | 45,512 | 42,892 | 0.94× |
| `scalar_bytes/runtime/0/0/5036` | Control | 22,288 | 19,880 | 0.89× | 45,512 | 42,892 | 0.94× |
| `scalar_bytes/runtime/0/32/5036` | Candidate | 22,349 | 19,941 | 0.89× | 45,573 | 42,953 | 0.94× |
| `scalar_bytes/runtime/0/32/5036` | Control | 22,349 | 19,941 | 0.89× | 45,573 | 42,953 | 0.94× |
| `scalar_bytes/runtime/17/47/5036` | Candidate | 22,352 | 19,944 | 0.89× | 45,576 | 42,956 | 0.94× |
| `scalar_bytes/runtime/17/47/5036` | Control | 22,352 | 19,944 | 0.89× | 45,576 | 42,956 | 0.94× |
| `scalar_bytes/runtime/17/48/5036` | Candidate | 8,662 | 8,739 | 1.01× | 31,886 | 31,751 | 1.00× |
| `scalar_bytes/runtime/17/48/5036` | Control | 8,662 | 8,739 | 1.01× | 31,886 | 31,751 | 1.00× |
| `scalar_bytes/runtime/3/31/5036` | Candidate | 22,349 | 19,941 | 0.89× | 45,573 | 42,953 | 0.94× |
| `scalar_bytes/runtime/3/31/5036` | Control | 22,349 | 19,941 | 0.89× | 45,573 | 42,953 | 0.94× |
| `scalar_bytes/runtime/5/32/5036` | Candidate | 22,349 | 19,941 | 0.89× | 45,573 | 42,953 | 0.94× |
| `scalar_bytes/runtime/5/32/5036` | Control | 22,349 | 19,941 | 0.89× | 45,573 | 42,953 | 0.94× |
| `scalar_bytes/runtime/7/33/5036` | Candidate | 22,352 | 19,944 | 0.89× | 45,576 | 42,956 | 0.94× |
| `scalar_bytes/runtime/7/33/5036` | Control | 22,352 | 19,944 | 0.89× | 45,576 | 42,956 | 0.94× |
| `scalar_bytes/short/0/0/5036` | Candidate | 19,882 | 17,083 | 0.86× | 42,990 | 39,967 | 0.93× |
| `scalar_bytes/short/0/0/5036` | Control | 19,882 | 17,083 | 0.86× | 42,990 | 39,967 | 0.93× |
| `scalar_bytes/short/0/32/5036` | Candidate | 19,943 | 17,144 | 0.86× | 43,051 | 40,028 | 0.93× |
| `scalar_bytes/short/0/32/5036` | Control | 19,943 | 17,144 | 0.86× | 43,051 | 40,028 | 0.93× |
| `scalar_bytes/short/17/47/5036` | Candidate | 8,662 | 8,739 | 1.01× | 31,770 | 31,623 | 1.00× |
| `scalar_bytes/short/17/47/5036` | Control | 8,662 | 8,739 | 1.01× | 31,770 | 31,623 | 1.00× |
| `scalar_bytes/short/17/48/5036` | Candidate | 8,662 | 8,739 | 1.01× | 31,770 | 31,623 | 1.00× |
| `scalar_bytes/short/17/48/5036` | Control | 8,662 | 8,739 | 1.01× | 31,770 | 31,623 | 1.00× |
| `scalar_bytes/short/3/31/5036` | Candidate | 19,943 | 17,144 | 0.86× | 43,051 | 40,028 | 0.93× |
| `scalar_bytes/short/3/31/5036` | Control | 19,943 | 17,144 | 0.86× | 43,051 | 40,028 | 0.93× |
| `scalar_bytes/short/5/32/5036` | Candidate | 19,943 | 17,144 | 0.86× | 43,051 | 40,028 | 0.93× |
| `scalar_bytes/short/5/32/5036` | Control | 19,943 | 17,144 | 0.86× | 43,051 | 40,028 | 0.93× |
| `scalar_bytes/short/7/33/5036` | Candidate | 8,662 | 8,739 | 1.01× | 31,770 | 31,623 | 1.00× |
| `scalar_bytes/short/7/33/5036` | Control | 8,662 | 8,739 | 1.01× | 31,770 | 31,623 | 1.00× |

### Scratch

| Benchmark | Mul program | V1 exec | Mul exec | Mul / V1 | V1 tx | Mul tx | Mul / V1 |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `scratch/Digest/2/0/0/31/19` | Candidate | 2,061 | 2,061 | 1.00× | 23,581 | 23,581 | 1.00× |
| `scratch/Digest/2/0/0/31/19` | Control | 2,061 | 2,061 | 1.00× | 23,581 | 23,581 | 1.00× |
| `scratch/Digest/2/8/8/33/68` | Candidate | 46,011 | 67,856 | 1.47× | 74,839 | 98,532 | 1.32× |
| `scratch/Digest/2/8/8/33/68` | Control | 46,011 | 67,856 | 1.47× | 74,839 | 98,532 | 1.32× |
| `scratch/WithCopy/3/12/8/31/86` | Candidate | 272,544 | 225,293 | 0.83× | 320,608 | 268,973 | 0.84× |
| `scratch/WithCopy/3/12/8/31/86` | Control | 272,544 | 225,293 | 0.83× | 320,608 | 268,973 | 0.84× |
| `scratch/WithCopy/3/8/1/66/34` | Candidate | 8,873 | 8,873 | 1.00× | 42,993 | 41,369 | 0.96× |
| `scratch/WithCopy/3/8/1/66/34` | Control | 8,873 | 8,873 | 1.00× | 42,993 | 41,369 | 0.96× |
| `scratch/WithCopy/5/13/13/32/120` | Candidate | 412,800 | 335,605 | 0.81× | 473,744 | 389,545 | 0.82× |
| `scratch/WithCopy/5/13/13/32/120` | Control | 412,800 | 335,605 | 0.81× | 473,744 | 389,545 | 0.82× |

### Snapshot

Run `MUL_BENCH_FILTER=snapshot/ cargo bench --locked --bench generality` to reproduce all 22 development workloads. The [integration tests](tests/optimization_generality.rs) check behavior on Prague and enforce both 3× gas limits on Cancun for the candidate and control.

The six-element cases cross four constant indices with two output orders and two ways of reading `callvalue()`. Index 5 returns the last valid update. Indices 6, 7 and 255 must revert with empty data. All 12 invalid cases match the immediate handwritten revert exactly. The `input_helper` suffix moves the value read into a function. The control performs the update inline.

The two `ordered` rows reuse the same programs. Both must make one external call. At input 0 the earlier explicit revert returns the framed message `first`. At input 1 the bounds check returns empty revert data.

| Benchmark | Mul program | V1 exec | Mul exec | Mul / V1 | V1 tx | Mul tx | Mul / V1 |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `snapshot/2/2/3/false/true` | Candidate | 8,739 | 8,739 | 1.00× | 34,447 | 34,047 | 0.99× |
| `snapshot/2/2/3/false/true` | Control | 8,739 | 8,739 | 1.00× | 34,447 | 34,047 | 0.99× |
| `snapshot/3/0/3/false/false` | Candidate | 18,343 | 14,279 | 0.78× | 42,371 | 37,931 | 0.90× |
| `snapshot/3/0/3/false/false` | Control | 18,343 | 14,279 | 0.78× | 42,371 | 37,931 | 0.90× |
| `snapshot/3/1/5/false/true` | Candidate | 41,849 | 36,655 | 0.88× | 67,793 | 62,187 | 0.92× |
| `snapshot/3/1/5/false/true` | Control | 41,849 | 36,655 | 0.88× | 67,793 | 62,187 | 0.92× |
| `snapshot/5/4/7/false/true` | Candidate | 42,747 | 36,734 | 0.86× | 69,455 | 63,018 | 0.91× |
| `snapshot/5/4/7/false/true` | Control | 42,747 | 36,734 | 0.86× | 69,455 | 63,018 | 0.91× |
| `snapshot/6/255/22/false/false` | Candidate | 1,288 | 1,288 | 1.00× | 22,784 | 22,784 | 1.00× |
| `snapshot/6/255/22/false/false` | Control | 1,288 | 1,288 | 1.00× | 22,784 | 22,784 | 1.00× |
| `snapshot/6/255/22/false/false/input_helper` | Candidate | 1,288 | 1,288 | 1.00× | 22,784 | 22,784 | 1.00× |
| `snapshot/6/255/22/false/false/input_helper` | Control | 1,288 | 1,288 | 1.00× | 22,784 | 22,784 | 1.00× |
| `snapshot/6/255/22/true/false` | Candidate | 1,288 | 1,288 | 1.00× | 22,784 | 22,784 | 1.00× |
| `snapshot/6/255/22/true/false` | Control | 1,288 | 1,288 | 1.00× | 22,784 | 22,784 | 1.00× |
| `snapshot/6/255/22/true/false/input_helper` | Candidate | 1,288 | 1,288 | 1.00× | 22,784 | 22,784 | 1.00× |
| `snapshot/6/255/22/true/false/input_helper` | Control | 1,288 | 1,288 | 1.00× | 22,784 | 22,784 | 1.00× |
| `snapshot/6/5/22/false/false` | Candidate | 17,525 | 12,174 | 0.69× | 42,341 | 36,590 | 0.86× |
| `snapshot/6/5/22/false/false` | Control | 17,525 | 12,174 | 0.69× | 42,341 | 36,590 | 0.86× |
| `snapshot/6/5/22/false/false/input_helper` | Candidate | 17,525 | 12,174 | 0.69× | 42,341 | 36,590 | 0.86× |
| `snapshot/6/5/22/false/false/input_helper` | Control | 17,525 | 12,174 | 0.69× | 42,341 | 36,590 | 0.86× |
| `snapshot/6/5/22/true/false` | Candidate | 17,605 | 12,254 | 0.70× | 42,421 | 36,670 | 0.86× |
| `snapshot/6/5/22/true/false` | Control | 17,605 | 12,254 | 0.70× | 42,421 | 36,670 | 0.86× |
| `snapshot/6/5/22/true/false/input_helper` | Candidate | 17,605 | 12,254 | 0.70× | 42,421 | 36,670 | 0.86× |
| `snapshot/6/5/22/true/false/input_helper` | Control | 17,605 | 12,254 | 0.70× | 42,421 | 36,670 | 0.86× |
| `snapshot/6/6/22/false/false` | Candidate | 1,288 | 1,288 | 1.00× | 22,784 | 22,784 | 1.00× |
| `snapshot/6/6/22/false/false` | Control | 1,288 | 1,288 | 1.00× | 22,784 | 22,784 | 1.00× |
| `snapshot/6/6/22/false/false/input_helper` | Candidate | 1,288 | 1,288 | 1.00× | 22,784 | 22,784 | 1.00× |
| `snapshot/6/6/22/false/false/input_helper` | Control | 1,288 | 1,288 | 1.00× | 22,784 | 22,784 | 1.00× |
| `snapshot/6/6/22/true/false` | Candidate | 1,288 | 1,288 | 1.00× | 22,784 | 22,784 | 1.00× |
| `snapshot/6/6/22/true/false` | Control | 1,288 | 1,288 | 1.00× | 22,784 | 22,784 | 1.00× |
| `snapshot/6/6/22/true/false/input_helper` | Candidate | 1,288 | 1,288 | 1.00× | 22,784 | 22,784 | 1.00× |
| `snapshot/6/6/22/true/false/input_helper` | Control | 1,288 | 1,288 | 1.00× | 22,784 | 22,784 | 1.00× |
| `snapshot/6/7/22/false/false` | Candidate | 1,288 | 1,288 | 1.00× | 22,784 | 22,784 | 1.00× |
| `snapshot/6/7/22/false/false` | Control | 1,288 | 1,288 | 1.00× | 22,784 | 22,784 | 1.00× |
| `snapshot/6/7/22/false/false/input_helper` | Candidate | 1,288 | 1,288 | 1.00× | 22,784 | 22,784 | 1.00× |
| `snapshot/6/7/22/false/false/input_helper` | Control | 1,288 | 1,288 | 1.00× | 22,784 | 22,784 | 1.00× |
| `snapshot/6/7/22/true/false` | Candidate | 1,288 | 1,288 | 1.00× | 22,784 | 22,784 | 1.00× |
| `snapshot/6/7/22/true/false` | Control | 1,288 | 1,288 | 1.00× | 22,784 | 22,784 | 1.00× |
| `snapshot/6/7/22/true/false/input_helper` | Candidate | 1,288 | 1,288 | 1.00× | 22,784 | 22,784 | 1.00× |
| `snapshot/6/7/22/true/false/input_helper` | Control | 1,288 | 1,288 | 1.00× | 22,784 | 22,784 | 1.00× |
| `snapshot/ordered/bounds` | Candidate | 8,974 | 16,742 | 1.87× | 31,462 | 40,674 | 1.29× |
| `snapshot/ordered/bounds` | Control | 8,974 | 16,742 | 1.87× | 31,462 | 40,674 | 1.29× |
| `snapshot/ordered/prior` | Candidate | 8,961 | 17,204 | 1.92× | 31,449 | 41,136 | 1.31× |
| `snapshot/ordered/prior` | Control | 8,961 | 17,204 | 1.92× | 31,449 | 41,136 | 1.31× |

### Staged

| Benchmark | Mul program | V1 exec | Mul exec | Mul / V1 | V1 tx | Mul tx | Mul / V1 |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `staged/EarlyExit/0/0/3/5/construct` | Candidate | 42,469 | 7,324 | 0.17× | 93,385 | 71,712 | 0.77× |
| `staged/EarlyExit/0/0/3/5/construct` | Control | 27,014 | 48,592 | 1.80× | 59,970 | 85,416 | 1.42× |
| `staged/EarlyExit/0/0/3/5/finalize` | Candidate | 105,413 | 7,324 | 0.07× | 156,329 | 71,712 | 0.46× |
| `staged/EarlyExit/0/0/3/5/finalize` | Control | 89,971 | 5,552 | 0.06× | 132,859 | 49,252 | 0.37× |
| `staged/EarlyExit/0/0/3/5/literal` | Candidate | 11,245 | 7,324 | 0.65× | 62,161 | 71,712 | 1.15× |
| `staged/EarlyExit/0/0/3/5/literal` | Control | 2,103 | 2,103 | 1.00× | 23,903 | 23,903 | 1.00× |
| `staged/EarlyExit/0/0/3/5/native` | Candidate | 66,889 | 89,410 | 1.34× | 117,805 | 153,798 | 1.31× |
| `staged/EarlyExit/0/0/3/5/native` | Control | 55,453 | 82,552 | 1.49× | 94,253 | 135,660 | 1.44× |
| `staged/EarlyExit/1/31/3/5/construct` | Candidate | 85,364 | 50,359 | 0.59× | 137,292 | 116,179 | 0.85× |
| `staged/EarlyExit/1/31/3/5/construct` | Control | 69,909 | 105,457 | 1.51× | 103,877 | 143,293 | 1.38× |
| `staged/EarlyExit/1/31/3/5/finalize` | Candidate | 210,093 | 79,363 | 0.38× | 262,021 | 145,183 | 0.55× |
| `staged/EarlyExit/1/31/3/5/finalize` | Control | 194,651 | 65,304 | 0.34× | 237,539 | 109,004 | 0.46× |
| `staged/EarlyExit/1/31/3/5/literal` | Candidate | 11,352 | 6,698 | 0.59× | 63,280 | 72,518 | 1.15× |
| `staged/EarlyExit/1/31/3/5/literal` | Control | 2,210 | 2,210 | 1.00× | 25,022 | 25,022 | 1.00× |
| `staged/EarlyExit/1/31/3/5/native` | Candidate | 157,103 | 161,404 | 1.03× | 209,031 | 227,224 | 1.09× |
| `staged/EarlyExit/1/31/3/5/native` | Control | 145,667 | 307,011 | 2.11× | 184,467 | 360,119 | 1.95× |
| `staged/EarlyExit/7/32/3/5/construct` | Candidate | 342,754 | 365,480 | 1.07× | 399,998 | 436,628 | 1.09× |
| `staged/EarlyExit/7/32/3/5/construct` | Control | 327,299 | 446,425 | 1.36× | 366,595 | 489,589 | 1.34× |
| `staged/EarlyExit/7/32/3/5/finalize` | Candidate | 837,954 | 368,023 | 0.44× | 895,198 | 439,171 | 0.49× |
| `staged/EarlyExit/7/32/3/5/finalize` | Control | 822,512 | 353,961 | 0.43× | 865,400 | 397,661 | 0.46× |
| `staged/EarlyExit/7/32/3/5/literal` | Candidate | 12,010 | 7,361 | 0.61× | 69,254 | 78,509 | 1.13× |
| `staged/EarlyExit/7/32/3/5/literal` | Control | 2,867 | 2,867 | 1.00× | 31,019 | 31,019 | 1.00× |
| `staged/EarlyExit/7/32/3/5/native` | Candidate | 698,350 | 578,547 | 0.83× | 755,594 | 649,695 | 0.86× |
| `staged/EarlyExit/7/32/3/5/native` | Control | 686,914 | 1,524,122 | 2.22× | 725,714 | 1,577,230 | 2.17× |
| `staged/EarlyExit/8/33/3/5/construct` | Candidate | 385,656 | 408,354 | 1.06× | 443,996 | 480,586 | 1.08× |
| `staged/EarlyExit/8/33/3/5/construct` | Control | 370,201 | 503,256 | 1.36× | 410,581 | 547,504 | 1.33× |
| `staged/EarlyExit/8/33/3/5/finalize` | Candidate | 942,598 | 410,882 | 0.44× | 1,000,938 | 483,114 | 0.48× |
| `staged/EarlyExit/8/33/3/5/finalize` | Control | 927,156 | 396,819 | 0.43× | 970,044 | 440,519 | 0.45× |
| `staged/EarlyExit/8/33/3/5/literal` | Candidate | 12,123 | 7,474 | 0.62× | 70,463 | 79,706 | 1.13× |
| `staged/EarlyExit/8/33/3/5/literal` | Control | 2,980 | 2,980 | 1.00× | 32,216 | 32,216 | 1.00× |
| `staged/EarlyExit/8/33/3/5/native` | Candidate | 788,605 | 648,091 | 0.82× | 846,945 | 720,323 | 0.85× |
| `staged/EarlyExit/8/33/3/5/native` | Control | 777,169 | 1,727,039 | 2.22× | 815,969 | 1,780,147 | 2.18× |
| `staged/EarlyExit/9/65/3/5/construct` | Candidate | 428,700 | 451,633 | 1.05× | 491,028 | 527,865 | 1.08× |
| `staged/EarlyExit/9/65/3/5/construct` | Control | 413,245 | 560,228 | 1.36× | 457,625 | 608,476 | 1.33× |
| `staged/EarlyExit/9/65/3/5/finalize` | Candidate | 1,047,631 | 454,128 | 0.43× | 1,109,959 | 530,360 | 0.48× |
| `staged/EarlyExit/9/65/3/5/finalize` | Control | 1,032,189 | 440,064 | 0.43× | 1,075,077 | 483,764 | 0.45× |
| `staged/EarlyExit/9/65/3/5/literal` | Candidate | 12,374 | 7,727 | 0.62× | 74,702 | 83,959 | 1.12× |
| `staged/EarlyExit/9/65/3/5/literal` | Control | 3,231 | 3,231 | 1.00× | 36,467 | 36,467 | 1.00× |
| `staged/EarlyExit/9/65/3/5/native` | Candidate | 879,074 | 718,007 | 0.82× | 941,402 | 794,239 | 0.84× |
| `staged/EarlyExit/9/65/3/5/native` | Control | 867,638 | 1,930,337 | 2.22× | 906,438 | 1,983,445 | 2.19× |
| `staged/Shifted/0/0/3/5/construct` | Candidate | 42,469 | 7,324 | 0.17× | 93,385 | 71,712 | 0.77× |
| `staged/Shifted/0/0/3/5/construct` | Control | 27,014 | 48,592 | 1.80× | 59,970 | 85,416 | 1.42× |
| `staged/Shifted/0/0/3/5/finalize` | Candidate | 101,407 | 7,324 | 0.07× | 152,323 | 71,712 | 0.47× |
| `staged/Shifted/0/0/3/5/finalize` | Control | 89,971 | 5,552 | 0.06× | 132,859 | 49,252 | 0.37× |
| `staged/Shifted/0/0/3/5/literal` | Candidate | 11,245 | 7,324 | 0.65× | 62,161 | 71,712 | 1.15× |
| `staged/Shifted/0/0/3/5/literal` | Control | 2,103 | 2,103 | 1.00× | 23,903 | 23,903 | 1.00× |
| `staged/Shifted/0/0/3/5/native` | Candidate | 70,895 | 89,410 | 1.26× | 121,811 | 153,798 | 1.26× |
| `staged/Shifted/0/0/3/5/native` | Control | 55,453 | 82,552 | 1.49× | 94,253 | 135,660 | 1.44× |
| `staged/Shifted/1/31/3/5/construct` | Candidate | 85,364 | 50,359 | 0.59× | 137,292 | 116,179 | 0.85× |
| `staged/Shifted/1/31/3/5/construct` | Control | 69,909 | 105,457 | 1.51× | 103,877 | 143,293 | 1.38× |
| `staged/Shifted/1/31/3/5/finalize` | Candidate | 206,087 | 79,363 | 0.39× | 258,015 | 145,183 | 0.56× |
| `staged/Shifted/1/31/3/5/finalize` | Control | 194,651 | 65,304 | 0.34× | 237,539 | 109,004 | 0.46× |
| `staged/Shifted/1/31/3/5/literal` | Candidate | 11,352 | 6,698 | 0.59× | 63,280 | 72,518 | 1.15× |
| `staged/Shifted/1/31/3/5/literal` | Control | 2,210 | 2,210 | 1.00× | 25,022 | 25,022 | 1.00× |
| `staged/Shifted/1/31/3/5/native` | Candidate | 161,109 | 161,404 | 1.00× | 213,037 | 227,224 | 1.07× |
| `staged/Shifted/1/31/3/5/native` | Control | 145,667 | 307,011 | 2.11× | 184,467 | 360,119 | 1.95× |
| `staged/Shifted/7/32/3/5/construct` | Candidate | 342,754 | 365,480 | 1.07× | 399,998 | 436,628 | 1.09× |
| `staged/Shifted/7/32/3/5/construct` | Control | 327,299 | 446,425 | 1.36× | 366,595 | 489,589 | 1.34× |
| `staged/Shifted/7/32/3/5/finalize` | Candidate | 833,948 | 368,023 | 0.44× | 891,192 | 439,171 | 0.49× |
| `staged/Shifted/7/32/3/5/finalize` | Control | 822,512 | 353,961 | 0.43× | 865,400 | 397,661 | 0.46× |
| `staged/Shifted/7/32/3/5/literal` | Candidate | 12,010 | 7,361 | 0.61× | 69,254 | 78,509 | 1.13× |
| `staged/Shifted/7/32/3/5/literal` | Control | 2,867 | 2,867 | 1.00× | 31,019 | 31,019 | 1.00× |
| `staged/Shifted/7/32/3/5/native` | Candidate | 702,356 | 578,547 | 0.82× | 759,600 | 649,695 | 0.86× |
| `staged/Shifted/7/32/3/5/native` | Control | 686,914 | 1,524,122 | 2.22× | 725,714 | 1,577,230 | 2.17× |
| `staged/Shifted/8/33/3/5/construct` | Candidate | 385,656 | 408,354 | 1.06× | 443,996 | 480,586 | 1.08× |
| `staged/Shifted/8/33/3/5/construct` | Control | 370,201 | 503,256 | 1.36× | 410,581 | 547,504 | 1.33× |
| `staged/Shifted/8/33/3/5/finalize` | Candidate | 938,592 | 410,882 | 0.44× | 996,932 | 483,114 | 0.48× |
| `staged/Shifted/8/33/3/5/finalize` | Control | 927,156 | 396,819 | 0.43× | 970,044 | 440,519 | 0.45× |
| `staged/Shifted/8/33/3/5/literal` | Candidate | 12,123 | 7,474 | 0.62× | 70,463 | 79,706 | 1.13× |
| `staged/Shifted/8/33/3/5/literal` | Control | 2,980 | 2,980 | 1.00× | 32,216 | 32,216 | 1.00× |
| `staged/Shifted/8/33/3/5/native` | Candidate | 792,611 | 648,091 | 0.82× | 850,951 | 720,323 | 0.85× |
| `staged/Shifted/8/33/3/5/native` | Control | 777,169 | 1,727,039 | 2.22× | 815,969 | 1,780,147 | 2.18× |
| `staged/Shifted/9/65/3/5/construct` | Candidate | 428,700 | 451,633 | 1.05× | 491,028 | 527,865 | 1.08× |
| `staged/Shifted/9/65/3/5/construct` | Control | 413,245 | 560,228 | 1.36× | 457,625 | 608,476 | 1.33× |
| `staged/Shifted/9/65/3/5/finalize` | Candidate | 1,043,625 | 454,128 | 0.44× | 1,105,953 | 530,360 | 0.48× |
| `staged/Shifted/9/65/3/5/finalize` | Control | 1,032,189 | 440,064 | 0.43× | 1,075,077 | 483,764 | 0.45× |
| `staged/Shifted/9/65/3/5/literal` | Candidate | 12,374 | 7,727 | 0.62× | 74,702 | 83,959 | 1.12× |
| `staged/Shifted/9/65/3/5/literal` | Control | 3,231 | 3,231 | 1.00× | 36,467 | 36,467 | 1.00× |
| `staged/Shifted/9/65/3/5/native` | Candidate | 883,080 | 718,007 | 0.81× | 945,408 | 794,239 | 0.84× |
| `staged/Shifted/9/65/3/5/native` | Control | 867,638 | 1,930,337 | 2.22× | 906,438 | 1,983,445 | 2.19× |

## Held-out replay

The first run exceeded 3× in **43 of 257 workloads**. Counting each program and metric separately gives 134 overages. Those results informed compiler changes, so this set now measures regression coverage. Rerun it with `MUL_GENERALITY_SET=held_out cargo bench --locked --bench generality`. It includes 24 staged cases.

| Family | Cases | Above 3× first run | Above 3× replay | First exec peak | Replay exec peak | First tx peak | Replay tx peak |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Array reduction | 3 | 3 | 0 | 23.066× | 0.640× | 17.589× | 0.885× |
| Projection | 84 | 32 | 0 | 20.796× | 2.524× | 16.020× | 1.812× |
| Recursion | 8 | 8 | 0 | 9.186× | 2.266× | 7.049× | 1.684× |

The other 16 families met the limit on both runs. Each peak includes both Mul programs in that family.

| Family | Workloads | Above 3× | Peak exec across both programs | Peak tx across both programs |
| --- | ---: | ---: | ---: | ---: |
| [Replay Addition](#replay-addition) | 6 | 0 | 1.000× | 1.000× |
| [Replay Array reduction](#replay-array-reduction) | 3 | 0 | 0.640× | 0.885× |
| [Replay Consecutive](#replay-consecutive) | 4 | 0 | 1.043× | 1.047× |
| [Replay Cyclic](#replay-cyclic) | 3 | 0 | 1.471× | 1.440× |
| [Replay Deferred](#replay-deferred) | 18 | 0 | 1.776× | 1.709× |
| [Replay Digest](#replay-digest) | 18 | 0 | 1.873× | 1.374× |
| [Replay Dispatch](#replay-dispatch) | 22 | 0 | 1.650× | 1.194× |
| [Replay Growth](#replay-growth) | 3 | 0 | 1.328× | 1.323× |
| [Replay Input bits](#replay-input-bits) | 8 | 0 | 1.600× | 1.402× |
| [Replay Opaque](#replay-opaque) | 18 | 0 | 2.493× | 1.799× |
| [Replay Packing](#replay-packing) | 6 | 0 | 1.157× | 1.159× |
| [Replay Projection](#replay-projection) | 84 | 0 | 2.524× | 1.812× |
| [Replay Ragged](#replay-ragged) | 4 | 0 | 1.279× | 1.281× |
| [Replay Recursion](#replay-recursion) | 8 | 0 | 2.266× | 1.684× |
| [Replay Reduction](#replay-reduction) | 8 | 0 | 2.723× | 2.116× |
| [Replay Scalar bytes](#replay-scalar-bytes) | 14 | 0 | 1.009× | 1.002× |
| [Replay Scratch](#replay-scratch) | 3 | 0 | 1.473× | 1.308× |
| [Replay Snapshot](#replay-snapshot) | 3 | 0 | 1.000× | 0.988× |
| [Replay Staged](#replay-staged) | 24 | 0 | 2.229× | 2.198× |

### Replay Addition

| Benchmark | Mul program | V1 exec | Mul exec | Mul / V1 | V1 tx | Mul tx | Mul / V1 |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `addition/helper/11/1/53` | Candidate | 8,094 | 6,331 | 0.78× | 30,234 | 28,179 | 0.93× |
| `addition/helper/11/1/53` | Control | 8,094 | 8,094 | 1.00× | 30,234 | 30,234 | 1.00× |
| `addition/helper/24/1/53` | Candidate | 8,094 | 6,296 | 0.78× | 30,234 | 28,144 | 0.93× |
| `addition/helper/24/1/53` | Control | 8,094 | 8,094 | 1.00× | 30,234 | 30,234 | 1.00× |
| `addition/helper/3/1/53` | Candidate | 8,094 | 6,331 | 0.78× | 30,234 | 28,179 | 0.93× |
| `addition/helper/3/1/53` | Control | 8,094 | 8,094 | 1.00× | 30,234 | 30,234 | 1.00× |
| `addition/mixed/11/1/53` | Candidate | 8,094 | 6,331 | 0.78× | 30,234 | 28,179 | 0.93× |
| `addition/mixed/11/1/53` | Control | 8,094 | 8,094 | 1.00× | 30,234 | 30,234 | 1.00× |
| `addition/mixed/24/1/53` | Candidate | 8,094 | 6,296 | 0.78× | 30,234 | 28,144 | 0.93× |
| `addition/mixed/24/1/53` | Control | 8,094 | 8,094 | 1.00× | 30,234 | 30,234 | 1.00× |
| `addition/mixed/3/1/53` | Candidate | 8,094 | 6,331 | 0.78× | 30,234 | 28,179 | 0.93× |
| `addition/mixed/3/1/53` | Control | 8,094 | 8,094 | 1.00× | 30,234 | 30,234 | 1.00× |

### Replay Array reduction

| Benchmark | Mul program | V1 exec | Mul exec | Mul / V1 | V1 tx | Mul tx | Mul / V1 |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `array_reduction/7/7/Both/true/true` | Candidate | 109,735 | 70,231 | 0.64× | 146,759 | 129,927 | 0.89× |
| `array_reduction/7/7/Both/true/true` | Control | 109,735 | 70,231 | 0.64× | 146,759 | 129,927 | 0.89× |
| `array_reduction/7/8/Both/true/true` | Candidate | 103,915 | 36,837 | 0.35× | 140,939 | 96,533 | 0.68× |
| `array_reduction/7/8/Both/true/true` | Control | 103,915 | 36,837 | 0.35× | 140,939 | 96,533 | 0.68× |
| `array_reduction/9/4/Both/false/false` | Candidate | 49,029 | 29,743 | 0.61× | 78,305 | 59,703 | 0.76× |
| `array_reduction/9/4/Both/false/false` | Control | 49,029 | 29,743 | 0.61× | 78,305 | 59,703 | 0.76× |

### Replay Consecutive

| Benchmark | Mul program | V1 exec | Mul exec | Mul / V1 | V1 tx | Mul tx | Mul / V1 |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `consecutive/step3/extrafalse/rotatetrue/11/31/5` | Candidate | 1,031,922 | 1,076,273 | 1.04× | 1,074,838 | 1,125,457 | 1.05× |
| `consecutive/step3/extrafalse/rotatetrue/11/31/5` | Control | 1,031,922 | 1,008,749 | 0.98× | 1,074,838 | 1,062,661 | 0.99× |
| `consecutive/step3/extratrue/rotatetrue/13/63/1` | Candidate | 1,232,665 | 1,282,757 | 1.04× | 1,276,037 | 1,332,573 | 1.04× |
| `consecutive/step3/extratrue/rotatetrue/13/63/1` | Control | 1,232,665 | 1,200,775 | 0.97× | 1,276,037 | 1,255,343 | 0.98× |
| `consecutive/step7/extrafalse/rotatetrue/11/31/5` | Candidate | 1,031,922 | 1,076,273 | 1.04× | 1,074,838 | 1,125,457 | 1.05× |
| `consecutive/step7/extrafalse/rotatetrue/11/31/5` | Control | 1,031,922 | 1,008,749 | 0.98× | 1,074,838 | 1,062,661 | 0.99× |
| `consecutive/step7/extratrue/rotatetrue/13/63/1` | Candidate | 1,232,665 | 1,282,757 | 1.04× | 1,276,037 | 1,332,573 | 1.04× |
| `consecutive/step7/extratrue/rotatetrue/13/63/1` | Control | 1,232,665 | 1,200,775 | 0.97× | 1,276,037 | 1,255,343 | 0.98× |

### Replay Cyclic

| Benchmark | Mul program | V1 exec | Mul exec | Mul / V1 | V1 tx | Mul tx | Mul / V1 |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `cyclic/17/17/16/false/true` | Candidate | 404,629 | 586,833 | 1.45× | 468,649 | 673,769 | 1.44× |
| `cyclic/17/17/16/false/true` | Control | 404,629 | 586,833 | 1.45× | 468,649 | 673,769 | 1.44× |
| `cyclic/17/17/18/true/false` | Candidate | 116,666 | 127,681 | 1.09× | 152,894 | 173,813 | 1.14× |
| `cyclic/17/17/18/true/false` | Control | 116,666 | 127,681 | 1.09× | 152,894 | 173,813 | 1.14× |
| `cyclic/7/5/13/true/true` | Candidate | 230,191 | 338,510 | 1.47× | 275,163 | 396,142 | 1.44× |
| `cyclic/7/5/13/true/true` | Control | 230,191 | 338,510 | 1.47× | 275,163 | 396,142 | 1.44× |

### Replay Deferred

| Benchmark | Mul program | V1 exec | Mul exec | Mul / V1 | V1 tx | Mul tx | Mul / V1 |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `deferred/3/true/None/` | Candidate | 121,103 | 198,324 | 1.64× | 148,311 | 236,196 | 1.59× |
| `deferred/3/true/None/` | Control | 121,103 | 118,947 | 0.98× | 148,311 | 146,115 | 0.99× |
| `deferred/3/true/None/00000000000000000000000000000000000000000000000000000000000000` | Candidate | 121,155 | 198,376 | 1.64× | 148,375 | 236,248 | 1.59× |
| `deferred/3/true/None/00000000000000000000000000000000000000000000000000000000000000` | Control | 121,155 | 118,999 | 0.98× | 148,375 | 146,167 | 0.99× |
| `deferred/3/true/None/0000000000000000000000000000000000000000000000000000000000000000` | Candidate | 128,568 | 228,401 | 1.78× | 155,788 | 266,273 | 1.71× |
| `deferred/3/true/None/0000000000000000000000000000000000000000000000000000000000000000` | Control | 128,568 | 127,655 | 0.99× | 155,788 | 154,823 | 0.99× |
| `deferred/3/true/None/000000000000000000000000000000000000000000000000000000000000000000` | Candidate | 121,164 | 198,385 | 1.64× | 148,384 | 236,257 | 1.59× |
| `deferred/3/true/None/000000000000000000000000000000000000000000000000000000000000000000` | Control | 121,164 | 119,008 | 0.98× | 148,384 | 146,176 | 0.99× |
| `deferred/3/true/None/0000000000000000000000000000000000000000000000000000000000000001` | Candidate | 128,568 | 228,401 | 1.78× | 155,788 | 266,273 | 1.71× |
| `deferred/3/true/None/0000000000000000000000000000000000000000000000000000000000000001` | Control | 128,568 | 127,655 | 0.99× | 155,788 | 154,823 | 0.99× |
| `deferred/3/true/None/0000000000000000000000000000000000000000000000000000000000000002` | Candidate | 125,244 | 214,848 | 1.72× | 152,464 | 252,720 | 1.66× |
| `deferred/3/true/None/0000000000000000000000000000000000000000000000000000000000000002` | Control | 125,244 | 123,088 | 0.98× | 152,464 | 150,256 | 0.99× |
| `deferred/3/true/Some(0)/` | Candidate | 111,383 | 174,205 | 1.56× | 138,591 | 212,077 | 1.53× |
| `deferred/3/true/Some(0)/` | Control | 111,383 | 111,850 | 1.00× | 138,591 | 139,018 | 1.00× |
| `deferred/3/true/Some(0)/00000000000000000000000000000000000000000000000000000000000000` | Candidate | 111,435 | 174,257 | 1.56× | 138,655 | 212,129 | 1.53× |
| `deferred/3/true/Some(0)/00000000000000000000000000000000000000000000000000000000000000` | Control | 111,435 | 111,902 | 1.00× | 138,655 | 139,070 | 1.00× |
| `deferred/3/true/Some(0)/0000000000000000000000000000000000000000000000000000000000000000` | Candidate | 111,435 | 174,257 | 1.56× | 138,655 | 212,129 | 1.53× |
| `deferred/3/true/Some(0)/0000000000000000000000000000000000000000000000000000000000000000` | Control | 111,435 | 111,902 | 1.00× | 138,655 | 139,070 | 1.00× |
| `deferred/3/true/Some(0)/000000000000000000000000000000000000000000000000000000000000000000` | Candidate | 111,444 | 174,266 | 1.56× | 138,664 | 212,138 | 1.53× |
| `deferred/3/true/Some(0)/000000000000000000000000000000000000000000000000000000000000000000` | Control | 111,444 | 111,911 | 1.00× | 138,664 | 139,079 | 1.00× |
| `deferred/3/true/Some(0)/0000000000000000000000000000000000000000000000000000000000000001` | Candidate | 111,435 | 174,257 | 1.56× | 138,655 | 212,129 | 1.53× |
| `deferred/3/true/Some(0)/0000000000000000000000000000000000000000000000000000000000000001` | Control | 111,435 | 111,902 | 1.00× | 138,655 | 139,070 | 1.00× |
| `deferred/3/true/Some(0)/0000000000000000000000000000000000000000000000000000000000000002` | Candidate | 111,435 | 174,257 | 1.56× | 138,655 | 212,129 | 1.53× |
| `deferred/3/true/Some(0)/0000000000000000000000000000000000000000000000000000000000000002` | Control | 111,435 | 111,902 | 1.00× | 138,655 | 139,070 | 1.00× |
| `deferred/3/true/Some(3)/` | Candidate | 117,110 | 185,050 | 1.58× | 144,318 | 222,922 | 1.54× |
| `deferred/3/true/Some(3)/` | Control | 117,110 | 109,224 | 0.93× | 144,318 | 136,392 | 0.95× |
| `deferred/3/true/Some(3)/00000000000000000000000000000000000000000000000000000000000000` | Candidate | 117,162 | 185,102 | 1.58× | 144,382 | 222,974 | 1.54× |
| `deferred/3/true/Some(3)/00000000000000000000000000000000000000000000000000000000000000` | Control | 117,162 | 109,276 | 0.93× | 144,382 | 136,444 | 0.95× |
| `deferred/3/true/Some(3)/0000000000000000000000000000000000000000000000000000000000000000` | Candidate | 117,162 | 185,102 | 1.58× | 144,382 | 222,974 | 1.54× |
| `deferred/3/true/Some(3)/0000000000000000000000000000000000000000000000000000000000000000` | Control | 117,162 | 109,276 | 0.93× | 144,382 | 136,444 | 0.95× |
| `deferred/3/true/Some(3)/000000000000000000000000000000000000000000000000000000000000000000` | Candidate | 117,171 | 185,111 | 1.58× | 144,391 | 222,983 | 1.54× |
| `deferred/3/true/Some(3)/000000000000000000000000000000000000000000000000000000000000000000` | Control | 117,171 | 109,285 | 0.93× | 144,391 | 136,453 | 0.95× |
| `deferred/3/true/Some(3)/0000000000000000000000000000000000000000000000000000000000000001` | Candidate | 117,162 | 185,102 | 1.58× | 144,382 | 222,974 | 1.54× |
| `deferred/3/true/Some(3)/0000000000000000000000000000000000000000000000000000000000000001` | Control | 117,162 | 109,276 | 0.93× | 144,382 | 136,444 | 0.95× |
| `deferred/3/true/Some(3)/0000000000000000000000000000000000000000000000000000000000000002` | Candidate | 117,162 | 185,102 | 1.58× | 144,382 | 222,974 | 1.54× |
| `deferred/3/true/Some(3)/0000000000000000000000000000000000000000000000000000000000000002` | Control | 117,162 | 109,276 | 0.93× | 144,382 | 136,444 | 0.95× |

### Replay Digest

| Benchmark | Mul program | V1 exec | Mul exec | Mul / V1 | V1 tx | Mul tx | Mul / V1 |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `digest/framed/7/0/0/153` | Candidate | 13,090 | 11,931 | 0.91× | 38,646 | 37,227 | 0.96× |
| `digest/framed/7/0/0/153` | Control | 13,090 | 11,931 | 0.91× | 38,646 | 37,227 | 0.96× |
| `digest/framed/7/135/7/153` | Candidate | 13,120 | 11,961 | 0.91× | 38,676 | 37,257 | 0.96× |
| `digest/framed/7/135/7/153` | Control | 13,120 | 11,961 | 0.91× | 38,676 | 37,257 | 0.96× |
| `digest/framed/7/136/68/153` | Candidate | 13,120 | 11,961 | 0.91× | 38,676 | 37,257 | 0.96× |
| `digest/framed/7/136/68/153` | Control | 13,120 | 11,961 | 0.91× | 38,676 | 37,257 | 0.96× |
| `digest/framed/7/137/136/153` | Candidate | 13,120 | 11,961 | 0.91× | 38,676 | 37,257 | 0.96× |
| `digest/framed/7/137/136/153` | Control | 13,120 | 11,961 | 0.91× | 38,676 | 37,257 | 0.96× |
| `digest/framed/7/185/86/153` | Candidate | 13,126 | 11,967 | 0.91× | 38,682 | 37,263 | 0.96× |
| `digest/framed/7/185/86/153` | Control | 13,126 | 11,967 | 0.91× | 38,682 | 37,263 | 0.96× |
| `digest/framed/7/186/1/153` | Candidate | 8,662 | 8,739 | 1.01× | 34,218 | 34,035 | 0.99× |
| `digest/framed/7/186/1/153` | Control | 8,662 | 8,739 | 1.01× | 34,218 | 34,035 | 0.99× |
| `digest/framed/7/31/1/153` | Candidate | 13,096 | 11,937 | 0.91× | 38,652 | 37,233 | 0.96× |
| `digest/framed/7/31/1/153` | Control | 13,096 | 11,937 | 0.91× | 38,652 | 37,233 | 0.96× |
| `digest/framed/7/32/32/153` | Candidate | 13,096 | 11,937 | 0.91× | 38,652 | 37,233 | 0.96× |
| `digest/framed/7/32/32/153` | Control | 13,096 | 11,937 | 0.91× | 38,652 | 37,233 | 0.96× |
| `digest/framed/7/33/34/153` | Candidate | 13,102 | 11,943 | 0.91× | 38,658 | 37,239 | 0.96× |
| `digest/framed/7/33/34/153` | Control | 13,102 | 11,943 | 0.91× | 38,658 | 37,239 | 0.96× |
| `digest/three_parts/7/0/0/153` | Candidate | 22,006 | 36,896 | 1.68× | 48,102 | 63,788 | 1.33× |
| `digest/three_parts/7/0/0/153` | Control | 22,006 | 21,187 | 0.96× | 48,102 | 47,047 | 0.98× |
| `digest/three_parts/7/135/7/153` | Candidate | 22,036 | 36,926 | 1.68× | 48,132 | 63,818 | 1.33× |
| `digest/three_parts/7/135/7/153` | Control | 22,036 | 21,217 | 0.96× | 48,132 | 47,077 | 0.98× |
| `digest/three_parts/7/136/68/153` | Candidate | 22,036 | 36,926 | 1.68× | 48,132 | 63,818 | 1.33× |
| `digest/three_parts/7/136/68/153` | Control | 22,036 | 21,217 | 0.96× | 48,132 | 47,077 | 0.98× |
| `digest/three_parts/7/137/136/153` | Candidate | 22,036 | 36,926 | 1.68× | 48,132 | 63,818 | 1.33× |
| `digest/three_parts/7/137/136/153` | Control | 22,036 | 21,217 | 0.96× | 48,132 | 47,077 | 0.98× |
| `digest/three_parts/7/185/86/153` | Candidate | 22,042 | 36,932 | 1.68× | 48,138 | 63,824 | 1.33× |
| `digest/three_parts/7/185/86/153` | Control | 22,042 | 21,223 | 0.96× | 48,138 | 47,083 | 0.98× |
| `digest/three_parts/7/186/1/153` | Candidate | 8,662 | 8,662 | 1.00× | 34,758 | 35,554 | 1.02× |
| `digest/three_parts/7/186/1/153` | Control | 8,662 | 8,662 | 1.00× | 34,758 | 34,522 | 0.99× |
| `digest/three_parts/7/31/1/153` | Candidate | 22,012 | 36,902 | 1.68× | 48,108 | 63,794 | 1.33× |
| `digest/three_parts/7/31/1/153` | Control | 22,012 | 21,193 | 0.96× | 48,108 | 47,053 | 0.98× |
| `digest/three_parts/7/32/32/153` | Candidate | 22,012 | 36,902 | 1.68× | 48,108 | 63,794 | 1.33× |
| `digest/three_parts/7/32/32/153` | Control | 22,012 | 21,193 | 0.96× | 48,108 | 47,053 | 0.98× |
| `digest/three_parts/7/33/34/153` | Candidate | 17,987 | 33,696 | 1.87× | 44,083 | 60,588 | 1.37× |
| `digest/three_parts/7/33/34/153` | Control | 17,987 | 17,987 | 1.00× | 44,083 | 43,847 | 0.99× |

### Replay Dispatch

| Benchmark | Mul program | V1 exec | Mul exec | Mul / V1 | V1 tx | Mul tx | Mul / V1 |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `dispatch/04030201/1/7/0` | Candidate | 47,342 | 56,923 | 1.20× | 81,270 | 87,887 | 1.08× |
| `dispatch/04030201/1/7/0` | Control | 47,342 | 48,194 | 1.02× | 81,270 | 78,718 | 0.97× |
| `dispatch/04030201/1/7/1` | Candidate | 21,932 | 31,473 | 1.44× | 55,860 | 62,437 | 1.12× |
| `dispatch/04030201/1/7/1` | Control | 21,932 | 36,193 | 1.65× | 55,860 | 66,717 | 1.19× |
| `dispatch/04030201/1/7/127` | Candidate | 47,342 | 56,923 | 1.20× | 81,270 | 87,887 | 1.08× |
| `dispatch/04030201/1/7/127` | Control | 47,342 | 48,194 | 1.02× | 81,270 | 78,718 | 0.97× |
| `dispatch/04030201/1/7/15` | Candidate | 47,342 | 56,923 | 1.20× | 81,270 | 87,887 | 1.08× |
| `dispatch/04030201/1/7/15` | Control | 47,342 | 48,194 | 1.02× | 81,270 | 78,718 | 0.97× |
| `dispatch/04030201/1/7/2` | Candidate | 30,409 | 39,953 | 1.31× | 64,337 | 70,917 | 1.10× |
| `dispatch/04030201/1/7/2` | Control | 30,409 | 40,190 | 1.32× | 64,337 | 70,714 | 1.10× |
| `dispatch/04030201/1/7/255` | Candidate | 47,342 | 56,923 | 1.20× | 81,270 | 87,887 | 1.08× |
| `dispatch/04030201/1/7/255` | Control | 47,342 | 48,194 | 1.02× | 81,270 | 78,718 | 0.97× |
| `dispatch/04030201/1/7/3` | Candidate | 38,898 | 48,479 | 1.25× | 72,826 | 79,443 | 1.09× |
| `dispatch/04030201/1/7/3` | Control | 38,898 | 44,233 | 1.14× | 72,826 | 74,757 | 1.03× |
| `dispatch/04030201/1/7/4` | Candidate | 47,329 | 56,581 | 1.20× | 81,257 | 87,545 | 1.08× |
| `dispatch/04030201/1/7/4` | Control | 47,329 | 47,852 | 1.01× | 81,257 | 78,376 | 0.96× |
| `dispatch/04030201/1/7/5` | Candidate | 47,342 | 56,923 | 1.20× | 81,270 | 87,887 | 1.08× |
| `dispatch/04030201/1/7/5` | Control | 47,342 | 48,194 | 1.02× | 81,270 | 78,718 | 0.97× |
| `dispatch/04030201/1/7/7` | Candidate | 47,342 | 56,923 | 1.20× | 81,270 | 87,887 | 1.08× |
| `dispatch/04030201/1/7/7` | Control | 47,342 | 48,194 | 1.02× | 81,270 | 78,718 | 0.97× |
| `dispatch/04030201/1/7/9` | Candidate | 21,932 | 31,473 | 1.44× | 55,860 | 62,437 | 1.12× |
| `dispatch/04030201/1/7/9` | Control | 21,932 | 36,193 | 1.65× | 55,860 | 66,717 | 1.19× |
| `dispatch/7f0f00070f/11/127/0` | Candidate | 38,898 | 48,442 | 1.25× | 76,086 | 81,678 | 1.07× |
| `dispatch/7f0f00070f/11/127/0` | Control | 38,898 | 44,196 | 1.14× | 76,086 | 76,828 | 1.01× |
| `dispatch/7f0f00070f/11/127/1` | Candidate | 55,831 | 65,412 | 1.17× | 93,019 | 98,648 | 1.06× |
| `dispatch/7f0f00070f/11/127/1` | Control | 55,831 | 52,200 | 0.93× | 93,019 | 84,832 | 0.91× |
| `dispatch/7f0f00070f/11/127/127` | Candidate | 55,818 | 65,070 | 1.17× | 93,006 | 98,306 | 1.06× |
| `dispatch/7f0f00070f/11/127/127` | Control | 55,818 | 51,858 | 0.93× | 93,006 | 84,490 | 0.91× |
| `dispatch/7f0f00070f/11/127/15` | Candidate | 22,002 | 31,504 | 1.43× | 59,190 | 64,740 | 1.09× |
| `dispatch/7f0f00070f/11/127/15` | Control | 22,002 | 36,224 | 1.65× | 59,190 | 68,856 | 1.16× |
| `dispatch/7f0f00070f/11/127/2` | Candidate | 55,831 | 65,412 | 1.17× | 93,019 | 98,648 | 1.06× |
| `dispatch/7f0f00070f/11/127/2` | Control | 55,831 | 52,200 | 0.93× | 93,019 | 84,832 | 0.91× |
| `dispatch/7f0f00070f/11/127/255` | Candidate | 55,818 | 65,070 | 1.17× | 93,006 | 98,306 | 1.06× |
| `dispatch/7f0f00070f/11/127/255` | Control | 55,818 | 51,858 | 0.93× | 93,006 | 84,490 | 0.91× |
| `dispatch/7f0f00070f/11/127/3` | Candidate | 55,831 | 65,412 | 1.17× | 93,019 | 98,648 | 1.06× |
| `dispatch/7f0f00070f/11/127/3` | Control | 55,831 | 52,200 | 0.93× | 93,019 | 84,832 | 0.91× |
| `dispatch/7f0f00070f/11/127/4` | Candidate | 55,831 | 65,412 | 1.17× | 93,019 | 98,648 | 1.06× |
| `dispatch/7f0f00070f/11/127/4` | Control | 55,831 | 52,200 | 0.93× | 93,019 | 84,832 | 0.91× |
| `dispatch/7f0f00070f/11/127/5` | Candidate | 55,831 | 65,412 | 1.17× | 93,019 | 98,648 | 1.06× |
| `dispatch/7f0f00070f/11/127/5` | Control | 55,831 | 52,200 | 0.93× | 93,019 | 84,832 | 0.91× |
| `dispatch/7f0f00070f/11/127/7` | Candidate | 30,421 | 39,962 | 1.31× | 67,609 | 73,198 | 1.08× |
| `dispatch/7f0f00070f/11/127/7` | Control | 30,421 | 40,199 | 1.32× | 67,609 | 72,831 | 1.08× |
| `dispatch/7f0f00070f/11/127/9` | Candidate | 55,831 | 65,412 | 1.17× | 93,019 | 98,648 | 1.06× |
| `dispatch/7f0f00070f/11/127/9` | Control | 55,831 | 52,200 | 0.93× | 93,019 | 84,832 | 0.91× |

### Replay Growth

| Benchmark | Mul program | V1 exec | Mul exec | Mul / V1 | V1 tx | Mul tx | Mul / V1 |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `growth/Rows/13/3/2/65/local` | Candidate | 16,988 | 15,384 | 0.91× | 43,968 | 42,316 | 0.96× |
| `growth/Rows/13/3/2/65/local` | Control | 16,988 | 15,384 | 0.91× | 43,968 | 42,316 | 0.96× |
| `growth/TwoSnapshots/13/2/1/33/reply-17-true` | Candidate | 1,055,924 | 1,402,697 | 1.33× | 1,103,220 | 1,459,725 | 1.32× |
| `growth/TwoSnapshots/13/2/1/33/reply-17-true` | Control | 1,055,924 | 1,402,697 | 1.33× | 1,103,220 | 1,459,725 | 1.32× |
| `growth/TwoSnapshots/17/4/3/64/local` | Candidate | 602,534 | 647,865 | 1.08× | 647,978 | 697,497 | 1.08× |
| `growth/TwoSnapshots/17/4/3/64/local` | Control | 602,534 | 647,865 | 1.08× | 647,978 | 697,497 | 1.08× |

### Replay Input bits

| Benchmark | Mul program | V1 exec | Mul exec | Mul / V1 | V1 tx | Mul tx | Mul / V1 |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `input_bits/helper/12/3/18364758544493064720` | Candidate | 37,541 | 56,227 | 1.50× | 61,629 | 82,803 | 1.34× |
| `input_bits/helper/12/3/18364758544493064720` | Control | 37,541 | 35,888 | 0.96× | 61,629 | 59,764 | 0.97× |
| `input_bits/helper/16/0/18364758544493064720` | Candidate | 35,132 | 56,227 | 1.60× | 59,056 | 82,791 | 1.40× |
| `input_bits/helper/16/0/18364758544493064720` | Control | 35,132 | 35,888 | 1.02× | 59,056 | 59,752 | 1.01× |
| `input_bits/helper/3/1/18364758544493064720` | Candidate | 37,541 | 56,227 | 1.50× | 61,581 | 82,755 | 1.34× |
| `input_bits/helper/3/1/18364758544493064720` | Control | 37,541 | 35,888 | 0.96× | 61,581 | 59,716 | 0.97× |
| `input_bits/helper/8/0/18364758544493064720` | Candidate | 35,132 | 32,417 | 0.92× | 59,008 | 57,653 | 0.98× |
| `input_bits/helper/8/0/18364758544493064720` | Control | 35,132 | 35,888 | 1.02× | 59,008 | 59,704 | 1.01× |
| `input_bits/high_word/12/3/18364758544493064720` | Candidate | 42,167 | 62,397 | 1.48× | 66,631 | 89,641 | 1.35× |
| `input_bits/high_word/12/3/18364758544493064720` | Control | 42,167 | 43,072 | 1.02× | 66,631 | 67,756 | 1.02× |
| `input_bits/high_word/16/0/18364758544493064720` | Candidate | 39,758 | 62,397 | 1.57× | 64,058 | 89,629 | 1.40× |
| `input_bits/high_word/16/0/18364758544493064720` | Control | 39,758 | 43,072 | 1.08× | 64,058 | 67,744 | 1.06× |
| `input_bits/high_word/3/1/18364758544493064720` | Candidate | 42,167 | 62,397 | 1.48× | 66,583 | 89,593 | 1.35× |
| `input_bits/high_word/3/1/18364758544493064720` | Control | 42,167 | 43,072 | 1.02× | 66,583 | 67,708 | 1.02× |
| `input_bits/high_word/8/0/18364758544493064720` | Candidate | 39,758 | 62,397 | 1.57× | 64,010 | 89,581 | 1.40× |
| `input_bits/high_word/8/0/18364758544493064720` | Control | 39,758 | 43,072 | 1.08× | 64,010 | 67,696 | 1.06× |

### Replay Opaque

| Benchmark | Mul program | V1 exec | Mul exec | Mul / V1 | V1 tx | Mul tx | Mul / V1 |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `opaque/contract/List/7/edit` | Candidate | 761,741 | 649,393 | 0.85× | 807,605 | 695,981 | 0.86× |
| `opaque/contract/List/7/edit` | Control | 761,741 | 649,393 | 0.85× | 807,605 | 695,981 | 0.86× |
| `opaque/contract/List/7/encode` | Candidate | 711,908 | 605,089 | 0.85× | 753,728 | 647,569 | 0.86× |
| `opaque/contract/List/7/encode` | Control | 711,908 | 605,089 | 0.85× | 753,728 | 647,569 | 0.86× |
| `opaque/contract/List/7/forward` | Candidate | 22,241 | 54,975 | 2.47× | 46,201 | 83,115 | 1.80× |
| `opaque/contract/List/7/forward` | Control | 22,241 | 54,975 | 2.47× | 46,201 | 83,115 | 1.80× |
| `opaque/contract/List/7/iterate` | Candidate | 777,063 | 680,183 | 0.88× | 819,403 | 721,467 | 0.88× |
| `opaque/contract/List/7/iterate` | Control | 777,063 | 680,183 | 0.88× | 819,403 | 721,467 | 0.88× |
| `opaque/contract/List/7/memo` | Candidate | 763,192 | 643,811 | 0.84× | 809,260 | 690,107 | 0.85× |
| `opaque/contract/List/7/memo` | Control | 763,192 | 643,811 | 0.84× | 809,260 | 690,107 | 0.85× |
| `opaque/contract/List/7/project` | Candidate | 738,592 | 621,470 | 0.84× | 782,372 | 665,446 | 0.85× |
| `opaque/contract/List/7/project` | Control | 738,592 | 621,470 | 0.84× | 782,372 | 665,446 | 0.85× |
| `opaque/contract/List/7/two_reads` | Candidate | 755,974 | 638,200 | 0.84× | 801,334 | 683,204 | 0.85× |
| `opaque/contract/List/7/two_reads` | Control | 755,974 | 638,200 | 0.84× | 801,334 | 683,204 | 0.85× |
| `opaque/contract/List/7/validate` | Candidate | 711,908 | 605,089 | 0.85× | 753,728 | 647,569 | 0.86× |
| `opaque/contract/List/7/validate` | Control | 711,908 | 605,089 | 0.85× | 753,728 | 647,569 | 0.86× |
| `opaque/failed/List/7/encode` | Candidate | 8,169 | 19,524 | 2.39× | 49,989 | 62,004 | 1.24× |
| `opaque/failed/List/7/encode` | Control | 8,169 | 19,524 | 2.39× | 49,989 | 62,004 | 1.24× |
| `opaque/failed/List/7/project` | Candidate | 7,615 | 18,985 | 2.49× | 51,395 | 62,961 | 1.23× |
| `opaque/failed/List/7/project` | Control | 7,615 | 18,985 | 2.49× | 51,395 | 62,961 | 1.23× |
| `opaque/identity/List/7/edit` | Candidate | 204,113 | 44,928 | 0.22× | 263,909 | 80,476 | 0.30× |
| `opaque/identity/List/7/edit` | Control | 204,113 | 44,928 | 0.22× | 263,909 | 80,476 | 0.30× |
| `opaque/identity/List/7/encode` | Candidate | 180,619 | 5,425 | 0.03× | 231,415 | 37,281 | 0.16× |
| `opaque/identity/List/7/encode` | Control | 180,619 | 5,425 | 0.03× | 231,415 | 37,281 | 0.16× |
| `opaque/identity/List/7/forward` | Candidate | 12,116 | 4,970 | 0.41× | 44,388 | 36,278 | 0.82× |
| `opaque/identity/List/7/forward` | Control | 12,116 | 4,970 | 0.41× | 44,388 | 36,278 | 0.82× |
| `opaque/identity/List/7/iterate` | Candidate | 216,228 | 5,136 | 0.02× | 269,080 | 37,156 | 0.14× |
| `opaque/identity/List/7/iterate` | Control | 216,228 | 5,136 | 0.02× | 269,080 | 37,156 | 0.14× |
| `opaque/identity/List/7/memo` | Candidate | 196,746 | 54,411 | 0.28× | 251,418 | 90,539 | 0.36× |
| `opaque/identity/List/7/memo` | Control | 196,746 | 54,411 | 0.28× | 251,418 | 90,539 | 0.36× |
| `opaque/identity/List/7/project` | Candidate | 195,148 | 28,005 | 0.14× | 248,792 | 61,977 | 0.25× |
| `opaque/identity/List/7/project` | Control | 195,148 | 28,005 | 0.14× | 248,792 | 61,977 | 0.25× |
| `opaque/identity/List/7/two_reads` | Candidate | 198,904 | 51,434 | 0.26× | 254,240 | 87,150 | 0.34× |
| `opaque/identity/List/7/two_reads` | Control | 198,904 | 51,434 | 0.26× | 254,240 | 87,150 | 0.34× |
| `opaque/identity/List/7/validate` | Candidate | 180,619 | 5,425 | 0.03× | 231,415 | 37,281 | 0.16× |
| `opaque/identity/List/7/validate` | Control | 180,619 | 5,425 | 0.03× | 231,415 | 37,281 | 0.16× |

### Replay Packing

| Benchmark | Mul program | V1 exec | Mul exec | Mul / V1 | V1 tx | Mul tx | Mul / V1 |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `packing/tails4/id0/nestedtrue/separatetrue/remotefalse/Hash/11/65/9` | Candidate | 1,432,434 | 1,604,650 | 1.12× | 1,484,874 | 1,666,738 | 1.12× |
| `packing/tails4/id0/nestedtrue/separatetrue/remotefalse/Hash/11/65/9` | Control | 1,432,434 | 1,604,650 | 1.12× | 1,484,874 | 1,666,738 | 1.12× |
| `packing/tails4/id0/nestedtrue/separatetrue/remotefalse/Hash/5/65/9` | Candidate | 712,724 | 824,949 | 1.16× | 765,164 | 887,037 | 1.16× |
| `packing/tails4/id0/nestedtrue/separatetrue/remotefalse/Hash/5/65/9` | Control | 712,724 | 824,949 | 1.16× | 765,164 | 887,037 | 1.16× |
| `packing/tails4/id0/nestedtrue/separatetrue/remotefalse/Return/11/65/9` | Candidate | 1,441,172 | 1,609,380 | 1.12× | 1,494,732 | 1,671,916 | 1.12× |
| `packing/tails4/id0/nestedtrue/separatetrue/remotefalse/Return/11/65/9` | Control | 1,441,172 | 1,609,380 | 1.12× | 1,494,732 | 1,671,916 | 1.12× |
| `packing/tails4/id0/nestedtrue/separatetrue/remotefalse/Return/5/65/9` | Candidate | 719,954 | 827,920 | 1.15× | 773,514 | 890,456 | 1.15× |
| `packing/tails4/id0/nestedtrue/separatetrue/remotefalse/Return/5/65/9` | Control | 719,954 | 827,920 | 1.15× | 773,514 | 890,456 | 1.15× |
| `packing/tails4/id0/nestedtrue/separatetrue/remotefalse/Snapshot/11/65/9` | Candidate | 6,123,900 | 5,227,787 | 0.85× | 6,189,580 | 5,338,551 | 0.86× |
| `packing/tails4/id0/nestedtrue/separatetrue/remotefalse/Snapshot/11/65/9` | Control | 6,123,900 | 5,042,304 | 0.82× | 6,189,580 | 5,151,668 | 0.83× |
| `packing/tails4/id0/nestedtrue/separatetrue/remotefalse/Snapshot/5/65/9` | Candidate | 2,871,283 | 2,589,573 | 0.90× | 2,936,963 | 2,700,337 | 0.92× |
| `packing/tails4/id0/nestedtrue/separatetrue/remotefalse/Snapshot/5/65/9` | Control | 2,871,283 | 2,504,808 | 0.87× | 2,936,963 | 2,614,172 | 0.89× |

### Replay Projection

| Benchmark | Mul program | V1 exec | Mul exec | Mul / V1 | V1 tx | Mul tx | Mul / V1 |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `projection/contract/FixedGroups/3/edit` | Candidate | 538,510 | 530,134 | 0.98× | 589,122 | 593,618 | 1.01× |
| `projection/contract/FixedGroups/3/edit` | Control | 538,510 | 530,134 | 0.98× | 589,122 | 593,618 | 1.01× |
| `projection/contract/FixedGroups/3/encode` | Candidate | 482,205 | 454,774 | 0.94× | 528,565 | 510,938 | 0.97× |
| `projection/contract/FixedGroups/3/encode` | Control | 482,205 | 454,774 | 0.94× | 528,565 | 510,938 | 0.97× |
| `projection/contract/FixedGroups/3/forward` | Candidate | 21,559 | 54,291 | 2.52× | 45,519 | 82,431 | 1.81× |
| `projection/contract/FixedGroups/3/forward` | Control | 21,559 | 54,291 | 2.52× | 45,519 | 82,431 | 1.81× |
| `projection/contract/FixedGroups/3/iterate` | Candidate | 540,774 | 495,634 | 0.92× | 589,166 | 553,750 | 0.94× |
| `projection/contract/FixedGroups/3/iterate` | Control | 540,774 | 495,634 | 0.92× | 589,166 | 553,750 | 0.94× |
| `projection/contract/FixedGroups/3/memo` | Candidate | 546,829 | 524,943 | 0.96× | 598,129 | 588,147 | 0.98× |
| `projection/contract/FixedGroups/3/memo` | Control | 546,829 | 524,943 | 0.96× | 598,129 | 588,147 | 0.98× |
| `projection/contract/FixedGroups/3/project` | Candidate | 515,751 | 496,120 | 0.96× | 564,279 | 556,252 | 0.99× |
| `projection/contract/FixedGroups/3/project` | Control | 515,751 | 496,120 | 0.96× | 564,279 | 556,252 | 0.99× |
| `projection/contract/FixedGroups/3/two_reads` | Candidate | 533,133 | 519,333 | 0.97× | 583,113 | 581,245 | 1.00× |
| `projection/contract/FixedGroups/3/two_reads` | Control | 533,133 | 519,333 | 0.97× | 583,113 | 581,245 | 1.00× |
| `projection/contract/FixedGroups/3/validate` | Candidate | 482,205 | 454,774 | 0.94× | 528,565 | 510,938 | 0.97× |
| `projection/contract/FixedGroups/3/validate` | Control | 482,205 | 454,774 | 0.94× | 528,565 | 510,938 | 0.97× |
| `projection/contract/FixedRows/2/edit` | Candidate | 404,154 | 389,433 | 0.96× | 455,378 | 442,565 | 0.97× |
| `projection/contract/FixedRows/2/edit` | Control | 404,154 | 389,433 | 0.96× | 455,378 | 442,565 | 0.97× |
| `projection/contract/FixedRows/2/encode` | Candidate | 347,840 | 329,421 | 0.95× | 394,200 | 376,797 | 0.96× |
| `projection/contract/FixedRows/2/encode` | Control | 347,840 | 329,421 | 0.95× | 394,200 | 376,797 | 0.96× |
| `projection/contract/FixedRows/2/forward` | Candidate | 21,476 | 54,207 | 2.52× | 45,436 | 82,347 | 1.81× |
| `projection/contract/FixedRows/2/forward` | Control | 21,476 | 54,207 | 2.52× | 45,436 | 82,347 | 1.81× |
| `projection/contract/FixedRows/2/iterate` | Candidate | 383,666 | 355,692 | 0.93× | 432,058 | 403,932 | 0.93× |
| `projection/contract/FixedRows/2/iterate` | Control | 383,666 | 355,692 | 0.93× | 432,058 | 403,932 | 0.93× |
| `projection/contract/FixedRows/2/memo` | Candidate | 406,059 | 384,305 | 0.95× | 457,359 | 437,249 | 0.96× |
| `projection/contract/FixedRows/2/memo` | Control | 406,059 | 384,305 | 0.95× | 457,359 | 437,249 | 0.96× |
| `projection/contract/FixedRows/2/project` | Candidate | 381,443 | 361,949 | 0.95× | 430,583 | 412,445 | 0.96× |
| `projection/contract/FixedRows/2/project` | Control | 381,443 | 361,949 | 0.95× | 430,583 | 412,445 | 0.96× |
| `projection/contract/FixedRows/2/two_reads` | Candidate | 398,825 | 378,679 | 0.95× | 449,417 | 430,331 | 0.96× |
| `projection/contract/FixedRows/2/two_reads` | Control | 398,825 | 378,679 | 0.95× | 449,417 | 430,331 | 0.96× |
| `projection/contract/FixedRows/2/validate` | Candidate | 347,840 | 329,421 | 0.95× | 394,200 | 376,797 | 0.96× |
| `projection/contract/FixedRows/2/validate` | Control | 347,840 | 329,421 | 0.95× | 394,200 | 376,797 | 0.96× |
| `projection/failed/FixedGroups/3/encode` | Candidate | 7,873 | 19,253 | 2.45× | 54,233 | 75,417 | 1.39× |
| `projection/failed/FixedGroups/3/encode` | Control | 7,873 | 19,253 | 2.45× | 54,233 | 75,417 | 1.39× |
| `projection/failed/FixedGroups/3/project` | Candidate | 7,615 | 19,027 | 2.50× | 56,143 | 79,159 | 1.41× |
| `projection/failed/FixedGroups/3/project` | Control | 7,615 | 19,027 | 2.50× | 56,143 | 79,159 | 1.41× |
| `projection/failed/FixedRows/2/encode` | Candidate | 7,837 | 19,210 | 2.45× | 54,197 | 66,586 | 1.23× |
| `projection/failed/FixedRows/2/encode` | Control | 7,837 | 19,210 | 2.45× | 54,197 | 66,586 | 1.23× |
| `projection/failed/FixedRows/2/project` | Candidate | 7,615 | 19,015 | 2.50× | 56,755 | 69,511 | 1.22× |
| `projection/failed/FixedRows/2/project` | Control | 7,615 | 19,015 | 2.50× | 56,755 | 69,511 | 1.22× |
| `projection/identity/FixedGroups/3/edit` | Candidate | 108,800 | 44,247 | 0.41× | 147,828 | 73,735 | 0.50× |
| `projection/identity/FixedGroups/3/edit` | Control | 108,800 | 44,247 | 0.41× | 147,828 | 73,735 | 0.50× |
| `projection/identity/FixedGroups/3/encode` | Candidate | 92,916 | 4,745 | 0.05× | 128,144 | 30,529 | 0.24× |
| `projection/identity/FixedGroups/3/encode` | Control | 92,916 | 4,745 | 0.05× | 128,144 | 30,529 | 0.24× |
| `projection/identity/FixedGroups/3/forward` | Candidate | 11,438 | 4,292 | 0.38× | 37,638 | 29,528 | 0.78× |
| `projection/identity/FixedGroups/3/forward` | Control | 11,438 | 4,292 | 0.38× | 37,638 | 29,528 | 0.78× |
| `projection/identity/FixedGroups/3/iterate` | Candidate | 108,399 | 4,843 | 0.04× | 144,595 | 30,779 | 0.21× |
| `projection/identity/FixedGroups/3/iterate` | Control | 108,399 | 4,843 | 0.04× | 144,595 | 30,779 | 0.21× |
| `projection/identity/FixedGroups/3/memo` | Candidate | 101,819 | 54,118 | 0.53× | 138,683 | 84,210 | 0.61× |
| `projection/identity/FixedGroups/3/memo` | Control | 101,819 | 54,118 | 0.53× | 138,683 | 84,210 | 0.61× |
| `projection/identity/FixedGroups/3/project` | Candidate | 100,221 | 27,712 | 0.28× | 136,649 | 55,624 | 0.41× |
| `projection/identity/FixedGroups/3/project` | Control | 100,221 | 27,712 | 0.28× | 136,649 | 55,624 | 0.41× |
| `projection/identity/FixedGroups/3/two_reads` | Candidate | 103,977 | 51,140 | 0.49× | 141,185 | 80,808 | 0.57× |
| `projection/identity/FixedGroups/3/two_reads` | Control | 103,977 | 51,140 | 0.49× | 141,185 | 80,808 | 0.57× |
| `projection/identity/FixedGroups/3/validate` | Candidate | 92,916 | 4,745 | 0.05× | 128,144 | 30,529 | 0.24× |
| `projection/identity/FixedGroups/3/validate` | Control | 92,916 | 4,745 | 0.05× | 128,144 | 30,529 | 0.24× |
| `projection/identity/FixedRows/2/edit` | Candidate | 88,720 | 44,164 | 0.50× | 124,760 | 74,312 | 0.60× |
| `projection/identity/FixedRows/2/edit` | Control | 88,720 | 44,164 | 0.50× | 124,760 | 74,312 | 0.60× |
| `projection/identity/FixedRows/2/encode` | Candidate | 72,836 | 4,662 | 0.06× | 106,348 | 31,118 | 0.29× |
| `projection/identity/FixedRows/2/encode` | Control | 72,836 | 4,662 | 0.06× | 106,348 | 31,118 | 0.29× |
| `projection/identity/FixedRows/2/forward` | Candidate | 11,355 | 4,209 | 0.37× | 38,203 | 30,117 | 0.79× |
| `projection/identity/FixedRows/2/forward` | Control | 11,355 | 4,209 | 0.37× | 38,203 | 30,117 | 0.79× |
| `projection/identity/FixedRows/2/iterate` | Candidate | 83,237 | 4,807 | 0.06× | 117,421 | 31,415 | 0.27× |
| `projection/identity/FixedRows/2/iterate` | Control | 83,237 | 4,807 | 0.06× | 117,421 | 31,415 | 0.27× |
| `projection/identity/FixedRows/2/memo` | Candidate | 81,807 | 54,096 | 0.66× | 116,531 | 84,824 | 0.73× |
| `projection/identity/FixedRows/2/memo` | Control | 81,807 | 54,096 | 0.66× | 116,531 | 84,824 | 0.73× |
| `projection/identity/FixedRows/2/project` | Candidate | 80,187 | 27,675 | 0.35× | 114,475 | 56,247 | 0.49× |
| `projection/identity/FixedRows/2/project` | Control | 80,187 | 27,675 | 0.35× | 114,475 | 56,247 | 0.49× |
| `projection/identity/FixedRows/2/two_reads` | Candidate | 83,943 | 51,104 | 0.61× | 118,739 | 81,420 | 0.69× |
| `projection/identity/FixedRows/2/two_reads` | Control | 83,943 | 51,104 | 0.61× | 118,739 | 81,420 | 0.69× |
| `projection/identity/FixedRows/2/validate` | Candidate | 72,836 | 4,662 | 0.06× | 106,348 | 31,118 | 0.29× |
| `projection/identity/FixedRows/2/validate` | Control | 72,836 | 4,662 | 0.06× | 106,348 | 31,118 | 0.29× |
| `projection/invalid/FixedGroups/3/0/encode` | Candidate | 391,893 | 355,805 | 0.91× | 438,253 | 411,969 | 0.94× |
| `projection/invalid/FixedGroups/3/0/encode` | Control | 391,893 | 355,805 | 0.91× | 438,253 | 411,969 | 0.94× |
| `projection/invalid/FixedGroups/3/0/project` | Candidate | 414,270 | 355,836 | 0.86× | 462,798 | 415,968 | 0.90× |
| `projection/invalid/FixedGroups/3/0/project` | Control | 414,270 | 355,836 | 0.86× | 462,798 | 415,968 | 0.90× |
| `projection/invalid/FixedGroups/3/1/encode` | Candidate | 387,804 | 359,798 | 0.93× | 434,164 | 415,962 | 0.96× |
| `projection/invalid/FixedGroups/3/1/encode` | Control | 387,804 | 359,798 | 0.93× | 434,164 | 415,962 | 0.96× |
| `projection/invalid/FixedGroups/3/1/project` | Candidate | 410,181 | 359,829 | 0.88× | 458,709 | 419,961 | 0.92× |
| `projection/invalid/FixedGroups/3/1/project` | Control | 410,181 | 359,829 | 0.88× | 458,709 | 419,961 | 0.92× |
| `projection/invalid/FixedGroups/3/2/encode` | Candidate | 469,756 | 436,524 | 0.93× | 516,116 | 492,688 | 0.95× |
| `projection/invalid/FixedGroups/3/2/encode` | Control | 469,756 | 436,524 | 0.93× | 516,116 | 492,688 | 0.95× |
| `projection/invalid/FixedGroups/3/2/project` | Candidate | 492,133 | 436,555 | 0.89× | 540,661 | 496,687 | 0.92× |
| `projection/invalid/FixedGroups/3/2/project` | Control | 492,133 | 436,555 | 0.89× | 540,661 | 496,687 | 0.92× |
| `projection/invalid/FixedGroups/3/3/encode` | Candidate | 415,714 | 385,130 | 0.93× | 462,074 | 441,294 | 0.96× |
| `projection/invalid/FixedGroups/3/3/encode` | Control | 415,714 | 385,130 | 0.93× | 462,074 | 441,294 | 0.96× |
| `projection/invalid/FixedGroups/3/3/project` | Candidate | 438,091 | 385,161 | 0.88× | 486,619 | 445,293 | 0.92× |
| `projection/invalid/FixedGroups/3/3/project` | Control | 438,091 | 385,161 | 0.88× | 486,619 | 445,293 | 0.92× |
| `projection/invalid/FixedGroups/3/4/encode` | Candidate | 369,465 | 380,317 | 1.03× | 415,825 | 436,481 | 1.05× |
| `projection/invalid/FixedGroups/3/4/encode` | Control | 369,465 | 380,317 | 1.03× | 415,825 | 436,481 | 1.05× |
| `projection/invalid/FixedGroups/3/4/project` | Candidate | 391,842 | 380,348 | 0.97× | 440,370 | 440,480 | 1.00× |
| `projection/invalid/FixedGroups/3/4/project` | Control | 391,842 | 380,348 | 0.97× | 440,370 | 440,480 | 1.00× |
| `projection/invalid/FixedGroups/3/5/encode` | Candidate | 440,974 | 401,184 | 0.91× | 487,334 | 457,348 | 0.94× |
| `projection/invalid/FixedGroups/3/5/encode` | Control | 440,974 | 401,184 | 0.91× | 487,334 | 457,348 | 0.94× |
| `projection/invalid/FixedGroups/3/5/project` | Candidate | 463,351 | 401,215 | 0.87× | 511,879 | 461,347 | 0.90× |
| `projection/invalid/FixedGroups/3/5/project` | Control | 463,351 | 401,215 | 0.87× | 511,879 | 461,347 | 0.90× |
| `projection/invalid/FixedGroups/3/6/encode` | Candidate | 23,694 | 50,834 | 2.15× | 70,054 | 106,998 | 1.53× |
| `projection/invalid/FixedGroups/3/6/encode` | Control | 23,694 | 50,834 | 2.15× | 70,054 | 106,998 | 1.53× |
| `projection/invalid/FixedGroups/3/6/project` | Candidate | 23,694 | 50,865 | 2.15× | 72,222 | 110,997 | 1.54× |
| `projection/invalid/FixedGroups/3/6/project` | Control | 23,694 | 50,865 | 2.15× | 72,222 | 110,997 | 1.54× |
| `projection/invalid/FixedGroups/3/7/encode` | Candidate | 19,391 | 40,503 | 2.09× | 65,751 | 96,667 | 1.47× |
| `projection/invalid/FixedGroups/3/7/encode` | Control | 19,391 | 40,503 | 2.09× | 65,751 | 96,667 | 1.47× |
| `projection/invalid/FixedGroups/3/7/project` | Candidate | 19,391 | 40,533 | 2.09× | 67,919 | 100,665 | 1.48× |
| `projection/invalid/FixedGroups/3/7/project` | Control | 19,391 | 40,533 | 2.09× | 67,919 | 100,665 | 1.48× |
| `projection/invalid/FixedRows/2/0/encode` | Candidate | 257,575 | 234,492 | 0.91× | 303,935 | 281,868 | 0.93× |
| `projection/invalid/FixedRows/2/0/encode` | Control | 257,575 | 234,492 | 0.91× | 303,935 | 281,868 | 0.93× |
| `projection/invalid/FixedRows/2/0/project` | Candidate | 273,484 | 234,517 | 0.86× | 322,624 | 285,013 | 0.88× |
| `projection/invalid/FixedRows/2/0/project` | Control | 273,484 | 234,517 | 0.86× | 322,624 | 285,013 | 0.88× |
| `projection/invalid/FixedRows/2/1/encode` | Candidate | 253,486 | 230,403 | 0.91× | 299,846 | 277,779 | 0.93× |
| `projection/invalid/FixedRows/2/1/encode` | Control | 253,486 | 230,403 | 0.91× | 299,846 | 277,779 | 0.93× |
| `projection/invalid/FixedRows/2/1/project` | Candidate | 269,395 | 230,428 | 0.86× | 318,535 | 280,924 | 0.88× |
| `projection/invalid/FixedRows/2/1/project` | Control | 269,395 | 230,428 | 0.86× | 318,535 | 280,924 | 0.88× |
| `projection/invalid/FixedRows/2/2/encode` | Candidate | 335,439 | 311,218 | 0.93× | 381,799 | 358,594 | 0.94× |
| `projection/invalid/FixedRows/2/2/encode` | Control | 335,439 | 311,218 | 0.93× | 381,799 | 358,594 | 0.94× |
| `projection/invalid/FixedRows/2/2/project` | Candidate | 351,348 | 311,243 | 0.89× | 400,488 | 361,739 | 0.90× |
| `projection/invalid/FixedRows/2/2/project` | Control | 351,348 | 311,243 | 0.89× | 400,488 | 361,739 | 0.90× |
| `projection/invalid/FixedRows/2/3/encode` | Candidate | 281,396 | 259,824 | 0.92× | 327,756 | 307,200 | 0.94× |
| `projection/invalid/FixedRows/2/3/encode` | Control | 281,396 | 259,824 | 0.92× | 327,756 | 307,200 | 0.94× |
| `projection/invalid/FixedRows/2/3/project` | Candidate | 297,305 | 259,849 | 0.87× | 346,445 | 310,345 | 0.90× |
| `projection/invalid/FixedRows/2/3/project` | Control | 297,305 | 259,849 | 0.87× | 346,445 | 310,345 | 0.90× |
| `projection/invalid/FixedRows/2/4/encode` | Candidate | 235,147 | 255,011 | 1.08× | 281,507 | 302,387 | 1.07× |
| `projection/invalid/FixedRows/2/4/encode` | Control | 235,147 | 255,011 | 1.08× | 281,507 | 302,387 | 1.07× |
| `projection/invalid/FixedRows/2/4/project` | Candidate | 251,056 | 255,036 | 1.02× | 300,196 | 305,532 | 1.02× |
| `projection/invalid/FixedRows/2/4/project` | Control | 251,056 | 255,036 | 1.02× | 300,196 | 305,532 | 1.02× |
| `projection/invalid/FixedRows/2/5/encode` | Candidate | 306,656 | 275,878 | 0.90× | 353,016 | 323,254 | 0.92× |
| `projection/invalid/FixedRows/2/5/encode` | Control | 306,656 | 275,878 | 0.90× | 353,016 | 323,254 | 0.92× |
| `projection/invalid/FixedRows/2/5/project` | Candidate | 322,565 | 275,903 | 0.86× | 371,705 | 326,399 | 0.88× |
| `projection/invalid/FixedRows/2/5/project` | Control | 322,565 | 275,903 | 0.86× | 371,705 | 326,399 | 0.88× |
| `projection/invalid/FixedRows/2/6/encode` | Candidate | 23,658 | 50,850 | 2.15× | 70,018 | 98,226 | 1.40× |
| `projection/invalid/FixedRows/2/6/encode` | Control | 23,658 | 50,850 | 2.15× | 70,018 | 98,226 | 1.40× |
| `projection/invalid/FixedRows/2/6/project` | Candidate | 23,658 | 50,875 | 2.15× | 72,798 | 101,371 | 1.39× |
| `projection/invalid/FixedRows/2/6/project` | Control | 23,658 | 50,875 | 2.15× | 72,798 | 101,371 | 1.39× |
| `projection/invalid/FixedRows/2/7/encode` | Candidate | 19,391 | 40,497 | 2.09× | 65,751 | 87,873 | 1.34× |
| `projection/invalid/FixedRows/2/7/encode` | Control | 19,391 | 40,497 | 2.09× | 65,751 | 87,873 | 1.34× |
| `projection/invalid/FixedRows/2/7/project` | Candidate | 19,391 | 40,521 | 2.09× | 68,531 | 91,017 | 1.33× |
| `projection/invalid/FixedRows/2/7/project` | Control | 19,391 | 40,521 | 2.09× | 68,531 | 91,017 | 1.33× |
| `projection/invalid/List/7/0/encode` | Candidate | 633,193 | 126,977 | 0.20× | 675,013 | 169,457 | 0.25× |
| `projection/invalid/List/7/0/encode` | Control | 633,193 | 126,977 | 0.20× | 675,013 | 169,457 | 0.25× |
| `projection/invalid/List/7/0/project` | Candidate | 642,621 | 126,990 | 0.20× | 686,401 | 170,966 | 0.25× |
| `projection/invalid/List/7/0/project` | Control | 642,621 | 126,990 | 0.20× | 686,401 | 170,966 | 0.25× |
| `projection/invalid/List/7/1/encode` | Candidate | 629,104 | 122,888 | 0.20× | 670,924 | 165,368 | 0.25× |
| `projection/invalid/List/7/1/encode` | Control | 629,104 | 122,888 | 0.20× | 670,924 | 165,368 | 0.25× |
| `projection/invalid/List/7/1/project` | Candidate | 638,532 | 122,901 | 0.19× | 682,312 | 166,877 | 0.24× |
| `projection/invalid/List/7/1/project` | Control | 638,532 | 122,901 | 0.19× | 682,312 | 166,877 | 0.24× |
| `projection/invalid/List/7/2/encode` | Candidate | 699,068 | 161,579 | 0.23× | 740,888 | 204,059 | 0.28× |
| `projection/invalid/List/7/2/encode` | Control | 699,068 | 161,579 | 0.23× | 740,888 | 204,059 | 0.28× |
| `projection/invalid/List/7/2/project` | Candidate | 708,496 | 161,591 | 0.23× | 752,276 | 205,567 | 0.27× |
| `projection/invalid/List/7/2/project` | Control | 708,496 | 161,591 | 0.23× | 752,276 | 205,567 | 0.27× |
| `projection/invalid/List/7/3/encode` | Candidate | 657,014 | 61,111 | 0.09× | 698,834 | 103,591 | 0.15× |
| `projection/invalid/List/7/3/encode` | Control | 657,014 | 61,111 | 0.09× | 698,834 | 103,591 | 0.15× |
| `projection/invalid/List/7/3/project` | Candidate | 666,442 | 61,123 | 0.09× | 710,222 | 105,099 | 0.15× |
| `projection/invalid/List/7/3/project` | Control | 666,442 | 61,123 | 0.09× | 710,222 | 105,099 | 0.15× |
| `projection/invalid/List/7/4/encode` | Candidate | 610,765 | 122,888 | 0.20× | 652,585 | 165,368 | 0.25× |
| `projection/invalid/List/7/4/encode` | Control | 610,765 | 122,888 | 0.20× | 652,585 | 165,368 | 0.25× |
| `projection/invalid/List/7/4/project` | Candidate | 620,193 | 122,901 | 0.20× | 663,973 | 166,877 | 0.25× |
| `projection/invalid/List/7/4/project` | Control | 620,193 | 122,901 | 0.20× | 663,973 | 166,877 | 0.25× |
| `projection/invalid/List/7/5/encode` | Candidate | 682,274 | 147,094 | 0.22× | 724,094 | 189,574 | 0.26× |
| `projection/invalid/List/7/5/encode` | Control | 682,274 | 147,094 | 0.22× | 724,094 | 189,574 | 0.26× |
| `projection/invalid/List/7/5/project` | Candidate | 691,702 | 147,107 | 0.21× | 735,482 | 191,083 | 0.26× |
| `projection/invalid/List/7/5/project` | Control | 691,702 | 147,107 | 0.21× | 735,482 | 191,083 | 0.26× |
| `projection/invalid/List/7/6/encode` | Candidate | 23,991 | 51,165 | 2.13× | 65,811 | 93,645 | 1.42× |
| `projection/invalid/List/7/6/encode` | Control | 23,991 | 51,165 | 2.13× | 65,811 | 93,645 | 1.42× |
| `projection/invalid/List/7/6/project` | Candidate | 23,991 | 51,177 | 2.13× | 67,771 | 95,153 | 1.40× |
| `projection/invalid/List/7/6/project` | Control | 23,991 | 51,177 | 2.13× | 67,771 | 95,153 | 1.40× |
| `projection/invalid/List/7/7/encode` | Candidate | 19,391 | 40,478 | 2.09× | 61,211 | 82,958 | 1.36× |
| `projection/invalid/List/7/7/encode` | Control | 19,391 | 40,478 | 2.09× | 61,211 | 82,958 | 1.36× |
| `projection/invalid/List/7/7/project` | Candidate | 19,391 | 40,491 | 2.09× | 63,171 | 84,467 | 1.34× |
| `projection/invalid/List/7/7/project` | Control | 19,391 | 40,491 | 2.09× | 63,171 | 84,467 | 1.34× |

### Replay Ragged

| Benchmark | Mul program | V1 exec | Mul exec | Mul / V1 | V1 tx | Mul tx | Mul / V1 |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `ragged/table11/step7/reorderedtrue/remotefalse/shortfalse/Hash/9/17` | Candidate | 1,000,321 | 706,991 | 0.71× | 1,044,849 | 768,267 | 0.74× |
| `ragged/table11/step7/reorderedtrue/remotefalse/shortfalse/Hash/9/17` | Control | 1,000,321 | 701,760 | 0.70× | 1,044,849 | 763,196 | 0.73× |
| `ragged/table11/step7/reorderedtrue/remotefalse/shortfalse/Return/9/17` | Candidate | 1,009,137 | 693,480 | 0.69× | 1,054,573 | 754,072 | 0.72× |
| `ragged/table11/step7/reorderedtrue/remotefalse/shortfalse/Return/9/17` | Control | 1,009,137 | 690,346 | 0.68× | 1,054,573 | 750,526 | 0.71× |
| `ragged/table13/step3/reorderedtrue/remotetrue/shortfalse/Hash/7/1` | Candidate | 812,409 | 1,039,317 | 1.28× | 856,001 | 1,096,253 | 1.28× |
| `ragged/table13/step3/reorderedtrue/remotetrue/shortfalse/Hash/7/1` | Control | 812,409 | 1,039,317 | 1.28× | 856,001 | 1,096,253 | 1.28× |
| `ragged/table13/step3/reorderedtrue/remotetrue/shortfalse/Return/7/1` | Candidate | 821,109 | 1,025,675 | 1.25× | 865,609 | 1,081,915 | 1.25× |
| `ragged/table13/step3/reorderedtrue/remotetrue/shortfalse/Return/7/1` | Control | 821,109 | 1,025,675 | 1.25× | 865,609 | 1,081,915 | 1.25× |

### Replay Recursion

| Benchmark | Mul program | V1 exec | Mul exec | Mul / V1 | V1 tx | Mul tx | Mul / V1 |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `recursion/mutual/0/7` | Candidate | 7,174 | 12,874 | 1.79× | 29,798 | 37,914 | 1.27× |
| `recursion/mutual/0/7` | Control | 7,174 | 16,164 | 2.25× | 29,798 | 41,208 | 1.38× |
| `recursion/mutual/1/7` | Candidate | 19,310 | 23,202 | 1.20× | 41,934 | 48,242 | 1.15× |
| `recursion/mutual/1/7` | Control | 19,310 | 37,071 | 1.92× | 41,934 | 62,115 | 1.48× |
| `recursion/mutual/19/7` | Candidate | 237,758 | 209,106 | 0.88× | 260,382 | 234,146 | 0.90× |
| `recursion/mutual/19/7` | Control | 237,758 | 413,397 | 1.74× | 260,382 | 438,441 | 1.68× |
| `recursion/mutual/7/7` | Candidate | 92,126 | 85,170 | 0.92× | 114,750 | 110,210 | 0.96× |
| `recursion/mutual/7/7` | Control | 92,126 | 162,513 | 1.76× | 114,750 | 187,557 | 1.63× |
| `recursion/unwind/0/7` | Candidate | 7,174 | 16,259 | 2.27× | 29,962 | 41,007 | 1.37× |
| `recursion/unwind/0/7` | Control | 7,174 | 16,164 | 2.25× | 29,962 | 41,208 | 1.38× |
| `recursion/unwind/1/7` | Candidate | 21,139 | 34,416 | 1.63× | 43,927 | 59,164 | 1.35× |
| `recursion/unwind/1/7` | Control | 21,139 | 37,071 | 1.75× | 43,927 | 62,115 | 1.41× |
| `recursion/unwind/19/7` | Candidate | 272,509 | 361,242 | 1.33× | 295,297 | 385,990 | 1.31× |
| `recursion/unwind/19/7` | Control | 272,509 | 413,397 | 1.52× | 295,297 | 438,441 | 1.48× |
| `recursion/unwind/7/7` | Candidate | 104,929 | 143,358 | 1.37× | 127,717 | 168,106 | 1.32× |
| `recursion/unwind/7/7` | Control | 104,929 | 162,513 | 1.55× | 127,717 | 187,557 | 1.47× |

### Replay Reduction

| Benchmark | Mul program | V1 exec | Mul exec | Mul / V1 | V1 tx | Mul tx | Mul / V1 |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `reduction/helper/1/0/29` | Candidate | 19,096 | 46,986 | 2.46× | 42,012 | 73,714 | 1.75× |
| `reduction/helper/1/0/29` | Control | 19,096 | 51,706 | 2.71× | 42,012 | 79,022 | 1.88× |
| `reduction/helper/1/1/29` | Candidate | 19,096 | 46,986 | 2.46× | 42,012 | 73,714 | 1.75× |
| `reduction/helper/1/1/29` | Control | 19,096 | 51,706 | 2.71× | 42,012 | 79,022 | 1.88× |
| `reduction/helper/1/17/29` | Candidate | 19,096 | 46,986 | 2.46× | 42,012 | 73,714 | 1.75× |
| `reduction/helper/1/17/29` | Control | 19,096 | 51,706 | 2.71× | 42,012 | 79,022 | 1.88× |
| `reduction/helper/1/64/29` | Candidate | 19,096 | 46,986 | 2.46× | 42,012 | 73,714 | 1.75× |
| `reduction/helper/1/64/29` | Control | 19,096 | 51,706 | 2.71× | 42,012 | 79,022 | 1.88× |
| `reduction/helper/3/0/29` | Candidate | 34,182 | 88,330 | 2.58× | 58,294 | 118,150 | 2.03× |
| `reduction/helper/3/0/29` | Control | 34,182 | 93,090 | 2.72× | 58,294 | 123,370 | 2.12× |
| `reduction/helper/3/1/29` | Candidate | 34,182 | 88,330 | 2.58× | 58,294 | 118,150 | 2.03× |
| `reduction/helper/3/1/29` | Control | 34,182 | 93,090 | 2.72× | 58,294 | 123,370 | 2.12× |
| `reduction/helper/3/17/29` | Candidate | 34,182 | 88,330 | 2.58× | 58,294 | 118,150 | 2.03× |
| `reduction/helper/3/17/29` | Control | 34,182 | 93,090 | 2.72× | 58,294 | 123,370 | 2.12× |
| `reduction/helper/3/64/29` | Candidate | 34,182 | 88,330 | 2.58× | 58,294 | 118,150 | 2.03× |
| `reduction/helper/3/64/29` | Control | 34,182 | 93,090 | 2.72× | 58,294 | 123,370 | 2.12× |

### Replay Scalar bytes

| Benchmark | Mul program | V1 exec | Mul exec | Mul / V1 | V1 tx | Mul tx | Mul / V1 |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `scalar_bytes/checked_runtime/0/0/8474` | Candidate | 12,681 | 12,732 | 1.00× | 35,469 | 35,520 | 1.00× |
| `scalar_bytes/checked_runtime/0/0/8474` | Control | 12,681 | 12,732 | 1.00× | 35,469 | 35,520 | 1.00× |
| `scalar_bytes/checked_runtime/0/32/8474` | Candidate | 16,841 | 16,892 | 1.00× | 39,629 | 39,680 | 1.00× |
| `scalar_bytes/checked_runtime/0/32/8474` | Control | 16,841 | 16,892 | 1.00× | 39,629 | 39,680 | 1.00× |
| `scalar_bytes/checked_runtime/17/47/8474` | Candidate | 12,681 | 12,732 | 1.00× | 35,469 | 35,520 | 1.00× |
| `scalar_bytes/checked_runtime/17/47/8474` | Control | 12,681 | 12,732 | 1.00× | 35,469 | 35,520 | 1.00× |
| `scalar_bytes/checked_runtime/17/48/8474` | Candidate | 8,662 | 8,739 | 1.01× | 31,450 | 31,527 | 1.00× |
| `scalar_bytes/checked_runtime/17/48/8474` | Control | 8,662 | 8,739 | 1.01× | 31,450 | 31,527 | 1.00× |
| `scalar_bytes/checked_runtime/3/31/8474` | Candidate | 12,681 | 12,732 | 1.00× | 35,469 | 35,520 | 1.00× |
| `scalar_bytes/checked_runtime/3/31/8474` | Control | 12,681 | 12,732 | 1.00× | 35,469 | 35,520 | 1.00× |
| `scalar_bytes/checked_runtime/5/32/8474` | Candidate | 16,841 | 16,892 | 1.00× | 39,629 | 39,680 | 1.00× |
| `scalar_bytes/checked_runtime/5/32/8474` | Control | 16,841 | 16,892 | 1.00× | 39,629 | 39,680 | 1.00× |
| `scalar_bytes/checked_runtime/7/33/8474` | Candidate | 12,681 | 12,732 | 1.00× | 35,469 | 35,520 | 1.00× |
| `scalar_bytes/checked_runtime/7/33/8474` | Control | 12,681 | 12,732 | 1.00× | 35,469 | 35,520 | 1.00× |
| `scalar_bytes/segments/0/0/8474` | Candidate | 22,679 | 19,880 | 0.88× | 45,999 | 42,976 | 0.93× |
| `scalar_bytes/segments/0/0/8474` | Control | 22,679 | 19,880 | 0.88× | 45,999 | 42,976 | 0.93× |
| `scalar_bytes/segments/0/32/8474` | Candidate | 22,740 | 19,941 | 0.88× | 46,060 | 43,037 | 0.93× |
| `scalar_bytes/segments/0/32/8474` | Control | 22,740 | 19,941 | 0.88× | 46,060 | 43,037 | 0.93× |
| `scalar_bytes/segments/17/47/8474` | Candidate | 22,743 | 19,987 | 0.88× | 46,063 | 43,083 | 0.94× |
| `scalar_bytes/segments/17/47/8474` | Control | 22,743 | 19,987 | 0.88× | 46,063 | 43,083 | 0.94× |
| `scalar_bytes/segments/17/48/8474` | Candidate | 22,743 | 19,987 | 0.88× | 46,063 | 43,083 | 0.94× |
| `scalar_bytes/segments/17/48/8474` | Control | 22,743 | 19,987 | 0.88× | 46,063 | 43,083 | 0.94× |
| `scalar_bytes/segments/3/31/8474` | Candidate | 22,740 | 19,941 | 0.88× | 46,060 | 43,037 | 0.93× |
| `scalar_bytes/segments/3/31/8474` | Control | 22,740 | 19,941 | 0.88× | 46,060 | 43,037 | 0.93× |
| `scalar_bytes/segments/5/32/8474` | Candidate | 22,740 | 19,941 | 0.88× | 46,060 | 43,037 | 0.93× |
| `scalar_bytes/segments/5/32/8474` | Control | 22,740 | 19,941 | 0.88× | 46,060 | 43,037 | 0.93× |
| `scalar_bytes/segments/7/33/8474` | Candidate | 22,743 | 19,944 | 0.88× | 46,063 | 43,040 | 0.93× |
| `scalar_bytes/segments/7/33/8474` | Control | 22,743 | 19,944 | 0.88× | 46,063 | 43,040 | 0.93× |

### Replay Scratch

| Benchmark | Mul program | V1 exec | Mul exec | Mul / V1 | V1 tx | Mul tx | Mul / V1 |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `scratch/Digest/2/11/9/65/37` | Candidate | 51,671 | 76,131 | 1.47× | 86,007 | 112,539 | 1.31× |
| `scratch/Digest/2/11/9/65/37` | Control | 51,671 | 76,131 | 1.47× | 86,007 | 112,539 | 1.31× |
| `scratch/Reordered/17/19/18/0/50` | Candidate | 747,532 | 622,754 | 0.83× | 845,408 | 709,722 | 0.84× |
| `scratch/Reordered/17/19/18/0/50` | Control | 747,532 | 622,754 | 0.83× | 845,408 | 709,722 | 0.84× |
| `scratch/Reordered/7/9/9/1/114` | Candidate | 368,951 | 309,274 | 0.84× | 428,139 | 363,078 | 0.85× |
| `scratch/Reordered/7/9/9/1/114` | Control | 368,951 | 309,274 | 0.84× | 428,139 | 363,078 | 0.85× |

### Replay Snapshot

| Benchmark | Mul program | V1 exec | Mul exec | Mul / V1 | V1 tx | Mul tx | Mul / V1 |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `snapshot/5/2/19/true/true` | Candidate | 42,829 | 36,816 | 0.86× | 69,537 | 63,100 | 0.91× |
| `snapshot/5/2/19/true/true` | Control | 42,829 | 36,816 | 0.86× | 69,537 | 63,100 | 0.91× |
| `snapshot/5/7/4/true/true` | Candidate | 8,739 | 8,739 | 1.00× | 35,447 | 35,023 | 0.99× |
| `snapshot/5/7/4/true/true` | Control | 8,739 | 8,739 | 1.00× | 35,447 | 35,023 | 0.99× |
| `snapshot/7/6/17/true/false` | Candidate | 18,032 | 12,290 | 0.68× | 43,212 | 37,058 | 0.86× |
| `snapshot/7/6/17/true/false` | Control | 18,032 | 12,290 | 0.68× | 43,212 | 37,058 | 0.86× |

### Replay Staged

| Benchmark | Mul program | V1 exec | Mul exec | Mul / V1 | V1 tx | Mul tx | Mul / V1 |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `staged/Helper/11/97/11/13/construct` | Candidate | 514,681 | 537,659 | 1.04× | 582,221 | 619,091 | 1.06× |
| `staged/Helper/11/97/11/13/construct` | Control | 499,226 | 674,063 | 1.35× | 548,806 | 727,511 | 1.33× |
| `staged/Helper/11/97/11/13/finalize` | Candidate | 1,253,373 | 540,104 | 0.43× | 1,320,913 | 621,536 | 0.47× |
| `staged/Helper/11/97/11/13/finalize` | Control | 1,241,937 | 526,037 | 0.42× | 1,284,825 | 569,737 | 0.44× |
| `staged/Helper/11/97/11/13/literal` | Candidate | 12,771 | 8,126 | 0.64× | 80,311 | 89,558 | 1.12× |
| `staged/Helper/11/97/11/13/literal` | Control | 3,627 | 3,627 | 1.00× | 42,063 | 42,063 | 1.00× |
| `staged/Helper/11/97/11/13/native` | Candidate | 1,064,052 | 857,474 | 0.81× | 1,131,592 | 938,906 | 0.83× |
| `staged/Helper/11/97/11/13/native` | Control | 1,048,610 | 2,336,840 | 2.23× | 1,087,410 | 2,389,948 | 2.20× |
| `staged/Helper/3/1/11/13/construct` | Candidate | 171,112 | 193,845 | 1.13× | 223,884 | 260,509 | 1.16× |
| `staged/Helper/3/1/11/13/construct` | Control | 155,657 | 219,066 | 1.41× | 190,469 | 257,746 | 1.35× |
| `staged/Helper/3/1/11/13/finalize` | Candidate | 415,239 | 196,454 | 0.47× | 468,011 | 263,118 | 0.56× |
| `staged/Helper/3/1/11/13/finalize` | Control | 403,803 | 182,394 | 0.45× | 446,691 | 226,094 | 0.51× |
| `staged/Helper/3/1/11/13/literal` | Candidate | 11,524 | 6,872 | 0.60× | 64,296 | 73,536 | 1.14× |
| `staged/Helper/3/1/11/13/literal` | Control | 2,382 | 2,382 | 1.00× | 26,050 | 26,050 | 1.00× |
| `staged/Helper/3/1/11/13/native` | Candidate | 341,477 | 300,352 | 0.88× | 394,249 | 367,016 | 0.93× |
| `staged/Helper/3/1/11/13/native` | Control | 326,035 | 712,523 | 2.19× | 364,835 | 765,631 | 2.10× |
| `staged/Helper/5/64/11/13/construct` | Candidate | 257,020 | 279,922 | 1.09× | 314,136 | 350,930 | 1.12× |
| `staged/Helper/5/64/11/13/construct` | Control | 241,565 | 332,833 | 1.38× | 280,721 | 375,857 | 1.34× |
| `staged/Helper/5/64/11/13/finalize` | Candidate | 624,841 | 282,487 | 0.45× | 681,957 | 353,495 | 0.52× |
| `staged/Helper/5/64/11/13/finalize` | Control | 613,405 | 268,425 | 0.44× | 656,293 | 312,125 | 0.48× |
| `staged/Helper/5/64/11/13/literal` | Candidate | 11,854 | 7,203 | 0.61× | 68,970 | 78,211 | 1.13× |
| `staged/Helper/5/64/11/13/literal` | Control | 2,711 | 2,711 | 1.00× | 30,723 | 30,723 | 1.00× |
| `staged/Helper/5/64/11/13/native` | Candidate | 522,132 | 439,704 | 0.84× | 579,248 | 510,712 | 0.88× |
| `staged/Helper/5/64/11/13/native` | Control | 506,690 | 1,118,585 | 2.21× | 545,490 | 1,171,693 | 2.15× |
| `staged/Sparse/11/97/11/13/construct` | Candidate | 516,411 | 547,488 | 1.06× | 584,115 | 629,796 | 1.08× |
| `staged/Sparse/11/97/11/13/construct` | Control | 499,226 | 674,063 | 1.35× | 548,806 | 727,511 | 1.33× |
| `staged/Sparse/11/97/11/13/finalize` | Candidate | 1,259,109 | 549,933 | 0.44× | 1,326,813 | 632,241 | 0.48× |
| `staged/Sparse/11/97/11/13/finalize` | Control | 1,241,937 | 526,037 | 0.42× | 1,284,825 | 569,737 | 0.44× |
| `staged/Sparse/11/97/11/13/literal` | Candidate | 14,501 | 12,169 | 0.84× | 82,205 | 94,477 | 1.15× |
| `staged/Sparse/11/97/11/13/literal` | Control | 3,627 | 3,627 | 1.00× | 42,063 | 42,063 | 1.00× |
| `staged/Sparse/11/97/11/13/native` | Candidate | 1,061,776 | 859,346 | 0.81× | 1,129,480 | 941,654 | 0.83× |
| `staged/Sparse/11/97/11/13/native` | Control | 1,048,610 | 2,336,840 | 2.23× | 1,087,410 | 2,389,948 | 2.20× |
| `staged/Sparse/3/1/11/13/construct` | Candidate | 172,842 | 203,674 | 1.18× | 225,778 | 271,214 | 1.20× |
| `staged/Sparse/3/1/11/13/construct` | Control | 155,657 | 219,066 | 1.41× | 190,469 | 257,746 | 1.35× |
| `staged/Sparse/3/1/11/13/finalize` | Candidate | 420,975 | 206,283 | 0.49× | 473,911 | 273,823 | 0.58× |
| `staged/Sparse/3/1/11/13/finalize` | Control | 403,803 | 182,394 | 0.45× | 446,691 | 226,094 | 0.51× |
| `staged/Sparse/3/1/11/13/literal` | Candidate | 13,254 | 10,915 | 0.82× | 66,190 | 78,455 | 1.19× |
| `staged/Sparse/3/1/11/13/literal` | Control | 2,382 | 2,382 | 1.00× | 26,050 | 26,050 | 1.00× |
| `staged/Sparse/3/1/11/13/native` | Candidate | 339,201 | 302,224 | 0.89× | 392,137 | 369,764 | 0.94× |
| `staged/Sparse/3/1/11/13/native` | Control | 326,035 | 712,523 | 2.19× | 364,835 | 765,631 | 2.10× |
| `staged/Sparse/5/64/11/13/construct` | Candidate | 258,750 | 289,751 | 1.12× | 316,030 | 361,635 | 1.14× |
| `staged/Sparse/5/64/11/13/construct` | Control | 241,565 | 332,833 | 1.38× | 280,721 | 375,857 | 1.34× |
| `staged/Sparse/5/64/11/13/finalize` | Candidate | 630,577 | 292,316 | 0.46× | 687,857 | 364,200 | 0.53× |
| `staged/Sparse/5/64/11/13/finalize` | Control | 613,405 | 268,425 | 0.44× | 656,293 | 312,125 | 0.48× |
| `staged/Sparse/5/64/11/13/literal` | Candidate | 13,584 | 11,246 | 0.83× | 70,864 | 83,130 | 1.17× |
| `staged/Sparse/5/64/11/13/literal` | Control | 2,711 | 2,711 | 1.00× | 30,723 | 30,723 | 1.00× |
| `staged/Sparse/5/64/11/13/native` | Candidate | 519,856 | 441,576 | 0.85× | 577,136 | 513,460 | 0.89× |
| `staged/Sparse/5/64/11/13/native` | Control | 506,690 | 1,118,585 | 2.21× | 545,490 | 1,171,693 | 2.15× |

## Contract replies

| Set | Reply | Cases | Peak exec | Peak tx |
| --- | --- | ---: | ---: | ---: |
| Development | Known identity response | 32 | 0.733× | 0.808× |
| Development | Opaque contract response | 32 | 2.532× | 1.814× |
| Development | Malformed response | 64 | 2.149× | 1.497× |
| Development | Upstream revert | 8 | 2.500× | 1.364× |
| Held-out replay | Known identity response | 24 | 0.661× | 0.817× |
| Held-out replay | Opaque contract response | 24 | 2.524× | 1.812× |
| Held-out replay | Malformed response | 48 | 2.150× | 1.537× |
| Held-out replay | Upstream revert | 6 | 2.499× | 1.410× |

These rows are subsets of the two generality sets. Each peak uses the matching handwritten path. Contract and identity requests can differ in size, so subtracting their totals would mix validation, request and response costs.

## Performance sweeps

The [sweep suite](benches/performance/cliff_cases.rs) covers 19 families. Seeds 17 and 94 produced 744 input points and 6,393 measured Mul forms. Each form is compared with handwritten Multicall4 V1. Controls with separate programs use their own V1 reference. The sweeps reuse some catalog inputs, so their comparisons are counted separately.

| Check | Result |
| --- | ---: |
| Highest execution ratio against V1 | 2.723× |
| Highest transaction ratio against V1 | 2.116× |
| Highest ratio against the fastest equivalent Mul form | 2.443× |
| Invalid comparisons or exhausted gas limits | 0 |
| Abrupt jumps or accelerating growth flagged | 0 |

The [measurement code](benches/performance/cliff_metrics.rs) checks behavior on Prague and Cancun and uses Cancun for both gas ratios. Every program, including V1, must finish within 20,000,000 gas on each fork. A limit failure is reported separately even when both programs run out of gas. Ratios use exact costs. Results apply to the tested inputs and sizes.

### Snapshot and nested packing

For `snapshot/last_row` at seed 94 and size 16, binding the transaction value to a local previously used 8,231,457 execution gas against 23,001 for V1, or **357.87×**. The same form now uses **13,860 gas**, or **0.60×**. Its transaction costs 41,496 gas against 51,201 for V1.

Both Mul and handwritten V1 now fit the original nested packing inputs. The table uses transaction gas for the original Mul form. Earlier totals above 20 million came from diagnostic replays with extra headroom. The current runs enforce the original limit.

| Seed | Rows | Earlier V1 | Earlier Mul | Current V1 | Current Mul | Mul / V1 | Mul saving |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 17 | 64 | 17,682,430 | 28,837,433 | 8,460,325 | 9,159,424 | 1.08× | 68.2% |
| 17 | 128 | 35,274,638 | 57,548,913 | 16,813,670 | 18,154,504 | 1.08× | 68.5% |
| 94 | 128 | 26,208,570 | 25,031,694 | 13,336,923 | 14,098,121 | 1.06× | 43.7% |

The largest Mul transaction in any sweep came from `packing/four_tail_rows` at seed 17 and 128 rows. Its combined rewrite used 18,177,189 gas against 16,818,036 for V1, leaving 1,822,811 gas under the limit. The width sweep also checks padding boundaries and out-of-bounds reverts.

### Results by sweep

The V1 and Mul gas columns compare the same input at the highest Mul transaction cost in each sweep. Peak ratios use all forms and sizes, so they can come from different inputs. See [reproduction commands and scoring rules](benches/performance/README.md#performance-cliffs).

| Sweep | Forms | V1 tx | Highest Mul tx | Peak exec ratio | Peak tx ratio |
| --- | ---: | ---: | ---: | ---: | ---: |
| `addition/late_division_failure` | 77 | 35,921 | 47,863 | 1.939× | 1.332× |
| `addition/reassigned` | 98 | 30,234 | 30,234 | 1.000× | 1.000× |
| `addition/terms` | 112 | 30,234 | 30,234 | 1.000× | 1.000× |
| `array_reduction/removals` | 306 | 286,259 | 309,209 | 1.139× | 1.080× |
| `consecutive/rows` | 126 | 3,227,686 | 3,195,222 | 1.245× | 1.220× |
| `cyclic/writes` | 126 | 865,185 | 1,274,885 | 1.493× | 1.474× |
| `deferred/late_failure` | 72 | 181,584 | 279,472 | 2.040× | 1.798× |
| `deferred/later_calls` | 72 | 192,990 | 322,973 | 2.397× | 2.080× |
| `digest/bad_split` | 196 | 44,071 | 60,600 | 1.873× | 1.375× |
| `digest/shared_bytes` | 196 | 39,945 | 42,175 | 1.150× | 1.056× |
| `digest/split_bytes` | 224 | 48,114 | 63,824 | 1.677× | 1.327× |
| `dispatch/options` | 99 | 217,070 | 220,670 | 1.738× | 1.338× |
| `growth/call_replies` | 99 | 2,135,883 | 2,822,584 | 1.325× | 1.322× |
| `growth/saved_rows` | 288 | 14,775,326 | 14,808,376 | 1.074× | 1.066× |
| `input_bits/field_width` | 88 | 61,629 | 88,871 | 1.640× | 1.442× |
| `input_bits/high_word` | 88 | 66,631 | 97,905 | 1.657× | 1.470× |
| `opaque/decoded_rows` | 162 | 12,290,137 | 10,743,495 | 0.996× | 0.992× |
| `opaque/reencode_rows` | 162 | 11,051,470 | 8,988,074 | 1.082× | 1.069× |
| `packing/call_after_encode` | 99 | 2,102,677 | 2,381,392 | 1.514× | 1.466× |
| `packing/four_tail_rows` | 297 | 16,818,036 | 18,177,189 | 1.304× | 1.281× |
| `packing/four_tail_width` | 594 | 1,135,689 | 1,289,445 | 1.546× | 1.399× |
| `packing/hash_width` | 252 | 761,030 | 888,731 | 1.172× | 1.174× |
| `packing/nested_rows` | 162 | 16,813,670 | 18,160,256 | 1.291× | 1.266× |
| `projection/contract_rows` | 180 | 11,261,637 | 9,704,975 | 0.929× | 0.955× |
| `projection/edit_rows` | 180 | 11,285,949 | 9,735,877 | 0.941× | 0.967× |
| `projection/identity_rows` | 99 | 549,702 | 98,488 | 0.896× | 0.916× |
| `projection/invalid_tail` | 162 | 11,214,147 | 9,622,184 | 0.907× | 0.945× |
| `ragged/remote_rows` | 162 | 14,351,623 | 17,366,790 | 1.472× | 1.439× |
| `recursion/mutual` | 140 | 418,150 | 710,232 | 1.920× | 1.699× |
| `recursion/unwind` | 126 | 476,842 | 710,232 | 1.754× | 1.489× |
| `reduction/iterations` | 288 | 58,294 | 123,370 | 2.723× | 2.116× |
| `scalar_bytes/checked_width` | 168 | 39,629 | 39,680 | 1.009× | 1.002× |
| `scalar_bytes/window` | 192 | 46,082 | 43,058 | 0.878× | 0.935× |
| `scratch/iterations` | 126 | 800,388 | 598,981 | 0.869× | 0.881× |
| `scratch/retained_width` | 234 | 337,648 | 291,423 | 0.853× | 0.863× |
| `snapshot/last_row` | 88 | 51,237 | 41,532 | 0.814× | 0.927× |
| `snapshot/runtime_index` | 77 | 79,257 | 67,672 | 0.893× | 0.928× |
| `snapshot/static_failure` | 88 | 22,784 | 22,784 | 1.000× | 1.000× |
| `staged/dispatch_rows` | 88 | 1,846,624 | 843,318 | 0.517× | 0.626× |

## Independent assessment

**22 December 2026 · 633 of 633 comparisons passed.** This separate assessment predates the performance sweeps. Its figures are historical. All 151 starting forms, 482 rewrites and their matched controls met both 3× limits. The highest ratios including controls were 2.723× for execution and 2.196× for transaction gas. Behavior matched the expected results and handwritten V1 on Prague and Cancun. No comparison was excluded.

### Constant index outside the array

In `snapshot/6/7/22/false/false`, the program writes to index 7 of a six-element array. The [handwritten generator](benches/performance/array_variants.rs) emits an immediate empty revert. Mul can now prove that this access must fail and omit the pure setup. The original, its input-helper rewrite and their shared control each emit the same 14 bytes as V1.

| Mul form | Execution gas | Transaction gas | Code bytes | Peak frame bytes |
| --- | ---: | ---: | ---: | ---: |
| Original | 395,168 → 1,288 | 578,264 → 22,784 | 24,130 → 14 | 4,160 → 192 |
| Input helper | 395,168 → 1,288 | 578,264 → 22,784 | 24,130 → 14 | 4,160 → 192 |
| Shared control | 369,387 → 1,288 | 543,031 → 22,784 | 22,490 → 14 | 3,104 → 192 |

Both gas ratios fell to **1.00×**. The original and helper count as two comparisons, each with the same control. The table uses the corrected V1 reference for both runs. All other 631 independent results stayed identical. Runtime indices still require a check unless their range is proven.

### Results by source change

The first assessment found 78 overages in 303 rewrites. Two follow-up transformations found 112 in 178. Together they affected 77 starting inputs across 13 families. Normalizing branches resolved 178 of the 190 overages. Following local bindings in ABI operations and recursive arithmetic resolved the other 12. The table tracks those same 190 rewrites.

| Previously over budget | Rewrites | First peak exec | Current peak exec | First peak tx | Current peak tx |
| --- | ---: | ---: | ---: | ---: | ---: |
| Inverted, named or rotated branches | 178 | 103.522× | 2.722× | 43.534× | 2.116× |
| ABI field reads | 3 | 9.450× | 0.609× | 7.479× | 0.685× |
| ABI edits | 6 | 18.105× | 0.979× | 14.046× | 0.987× |
| Recursive arithmetic | 3 | 6.761× | 1.510× | 5.882× | 1.343× |

Each rewrite starts from the original program. Calls, value, fixture contracts, expected result or revert, control and handwritten reference stay fixed. The 482 rewrites use 307 distinct source texts. Eight starting inputs reused source text when the assessment was designed. With the bounds regression in the development set, nine now share source text. The two promoted comparisons appear in both reports. These selected cases measure sensitivity to source changes. They do not estimate how often arbitrary programs exceed the limits.

| Form | Cases | Above 3× | Peak exec | Peak tx | Same bytecode as original |
| --- | ---: | ---: | ---: | ---: | ---: |
| Original form | 151 | 0 | 2.722× | 2.116× | — |
| Matched control | 151 | 0 | 2.723× | 2.196× | — |
| Input helper | 151 | 0 | 2.722× | 2.116× | 151 |
| Inverted condition | 118 | 0 | 2.722× | 2.116× | 118 |
| Regrouped data flow | 35 | 0 | 1.512× | 1.699× | 14 |
| Named condition | 118 | 0 | 2.722× | 2.116× | 118 |
| Rotated loop | 60 | 0 | 2.722× | 2.116× | 60 |

**Input helper** moves each `callvalue()` read into a zero-argument function. **Inverted condition** negates a one-sided guard and moves its body into the other arm. **Regrouped data flow** changes recursive parameter order or arithmetic grouping, names an index and row contribution in a fold, or saves a projected row or field before use.

**Named condition** saves a guard in a fresh boolean before the branch. **Rotated loop** turns a leading exit check and the remaining body into a work branch with an exit in the other arm.

### Results by family

| Family | Starting inputs | Rewrites | Above 3× | Inputs affected | Peak exec | Peak tx |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Addition | 6 | 6 | 0 | 0 | 0.782× | 0.932× |
| Array reduction | 8 | 40 | 0 | 0 | 1.318× | 1.699× |
| Consecutive | 4 | 16 | 0 | 0 | 1.102× | 1.101× |
| Cyclic | 3 | 12 | 0 | 0 | 1.479× | 1.457× |
| Deferred | 4 | 12 | 0 | 0 | 1.685× | 1.646× |
| Digest | 10 | 10 | 0 | 0 | 1.674× | 1.324× |
| Dispatch | 4 | 12 | 0 | 0 | 1.245× | 1.057× |
| Growth | 3 | 12 | 0 | 0 | 1.339× | 1.330× |
| Input bits | 6 | 6 | 0 | 0 | 1.498× | 1.346× |
| Opaque | 10 | 32 | 0 | 0 | 0.881× | 0.890× |
| Packing | 9 | 36 | 0 | 0 | 1.791× | 1.769× |
| Projection | 42 | 153 | 0 | 0 | 1.016× | 1.019× |
| Ragged | 4 | 16 | 0 | 0 | 1.250× | 1.251× |
| Recursion | 6 | 24 | 0 | 0 | 1.512× | 1.385× |
| Reduction | 6 | 24 | 0 | 0 | 2.722× | 2.116× |
| Scalar bytes | 8 | 8 | 0 | 0 | 1.009× | 1.002× |
| Scratch | 3 | 12 | 0 | 0 | 1.475× | 1.311× |
| Snapshot | 3 | 3 | 0 | 0 | 1.000× | 1.000× |
| Staged | 12 | 48 | 0 | 0 | 1.102× | 1.175× |

Family peaks and overages cover rewrites only. Addition, digest, input bits, scalar bytes and snapshot only received the input-helper rewrite.

### Independent comparison details

The tables show 151 originals, 151 matched controls and 482 rewrites. Each comparison fails if either exact gas ratio exceeds 3× for either Mul role. The final columns show Mul code size, peak frame memory and the budget result for that row. For reply cases, `true` selects the identity precompile and `false` selects a contract.

<details>
<summary>Starting programs and matched controls (302 rows)</summary>

| Input | Form | V1 exec | Mul exec | Mul / V1 | V1 tx | Mul tx | Mul / V1 | Code bytes | Peak frame bytes | Above 3× |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `addition/mixed/12/13/77` | Original | 8,094 | 6,331 | 0.78× | 30,234 | 28,179 | 0.93× | 91 | 416 | No |
| `addition/mixed/12/13/77` | Control | 8,094 | 8,094 | 1.00× | 30,234 | 30,234 | 1.00× | 129 | 416 | No |
| `addition/mixed/2/13/77` | Original | 8,094 | 6,331 | 0.78× | 30,234 | 28,179 | 0.93× | 91 | 416 | No |
| `addition/mixed/2/13/77` | Control | 8,094 | 8,094 | 1.00× | 30,234 | 30,234 | 1.00× | 129 | 416 | No |
| `addition/mixed/23/13/77` | Original | 8,094 | 6,331 | 0.78× | 30,234 | 28,179 | 0.93× | 91 | 416 | No |
| `addition/mixed/23/13/77` | Control | 8,094 | 8,094 | 1.00× | 30,234 | 30,234 | 1.00× | 129 | 416 | No |
| `addition/reassigned/12/5/101` | Original | 8,094 | 6,331 | 0.78× | 30,234 | 28,179 | 0.93× | 91 | 416 | No |
| `addition/reassigned/12/5/101` | Control | 8,094 | 8,094 | 1.00× | 30,234 | 30,234 | 1.00× | 129 | 416 | No |
| `addition/reassigned/2/5/101` | Original | 8,094 | 6,331 | 0.78× | 30,234 | 28,179 | 0.93× | 91 | 416 | No |
| `addition/reassigned/2/5/101` | Control | 8,094 | 8,094 | 1.00× | 30,234 | 30,234 | 1.00× | 129 | 416 | No |
| `addition/reassigned/23/5/101` | Original | 8,094 | 6,296 | 0.78× | 30,234 | 28,144 | 0.93× | 91 | 416 | No |
| `addition/reassigned/23/5/101` | Control | 8,094 | 8,094 | 1.00× | 30,234 | 30,234 | 1.00× | 129 | 416 | No |
| `array_reduction/11/1/Both/false/false` | Original | 19,344 | 15,839 | 0.82× | 50,204 | 47,455 | 0.95× | 1,811 | 448 | No |
| `array_reduction/11/1/Both/false/false` | Control | 19,344 | 15,839 | 0.82× | 50,204 | 47,455 | 0.95× | 1,811 | 448 | No |
| `array_reduction/11/1/Both/true/true` | Original | 66,391 | 87,512 | 1.32× | 111,351 | 189,224 | 1.70× | 13,695 | 3,232 | No |
| `array_reduction/11/1/Both/true/true` | Control | 66,391 | 87,512 | 1.32× | 111,351 | 189,224 | 1.70× | 13,695 | 3,232 | No |
| `array_reduction/11/11/Both/false/false` | Original | 118,294 | 57,918 | 0.49× | 149,154 | 89,534 | 0.60× | 1,811 | 448 | No |
| `array_reduction/11/11/Both/false/false` | Control | 118,294 | 57,918 | 0.49× | 149,154 | 89,534 | 0.60× | 1,811 | 448 | No |
| `array_reduction/11/11/Both/true/true` | Original | 163,784 | 99,204 | 0.61× | 208,744 | 200,916 | 0.96× | 13,695 | 1,984 | No |
| `array_reduction/11/11/Both/true/true` | Control | 163,784 | 99,204 | 0.61× | 208,744 | 200,916 | 0.96× | 13,695 | 1,984 | No |
| `array_reduction/11/12/Both/false/false` | Original | 117,922 | 52,937 | 0.45× | 148,782 | 84,553 | 0.57× | 1,811 | 224 | No |
| `array_reduction/11/12/Both/false/false` | Control | 117,922 | 52,937 | 0.45× | 148,782 | 84,553 | 0.57× | 1,811 | 224 | No |
| `array_reduction/11/12/Both/true/true` | Original | 157,855 | 52,937 | 0.34× | 202,815 | 154,649 | 0.76× | 13,695 | 224 | No |
| `array_reduction/11/12/Both/true/true` | Control | 157,855 | 52,937 | 0.34× | 202,815 | 154,649 | 0.76× | 13,695 | 224 | No |
| `array_reduction/11/6/Both/false/false` | Original | 68,819 | 37,793 | 0.55× | 99,679 | 69,409 | 0.70× | 1,811 | 448 | No |
| `array_reduction/11/6/Both/false/false` | Control | 68,819 | 37,793 | 0.55× | 99,679 | 69,409 | 0.70× | 1,811 | 448 | No |
| `array_reduction/11/6/Both/true/true` | Original | 115,732 | 95,216 | 0.82× | 160,692 | 196,928 | 1.23× | 13,695 | 2,656 | No |
| `array_reduction/11/6/Both/true/true` | Control | 115,732 | 95,216 | 0.82× | 160,692 | 196,928 | 1.23× | 13,695 | 2,656 | No |
| `consecutive/step4/extrafalse/rotatefalse/6/62/17` | Original | 606,688 | 668,782 | 1.10× | 649,604 | 715,438 | 1.10× | 3,595 | 5,952 | No |
| `consecutive/step4/extrafalse/rotatefalse/6/62/17` | Control | 606,688 | 603,729 | 1.00× | 649,604 | 657,641 | 1.01× | 4,674 | 5,024 | No |
| `consecutive/step4/extratrue/rotatefalse/6/62/17` | Original | 620,367 | 682,498 | 1.10× | 663,739 | 729,306 | 1.10× | 3,638 | 6,688 | No |
| `consecutive/step4/extratrue/rotatefalse/6/62/17` | Control | 620,367 | 617,408 | 1.00× | 663,739 | 671,976 | 1.01× | 4,824 | 5,600 | No |
| `consecutive/step6/extrafalse/rotatetrue/14/43/13` | Original | 1,288,199 | 1,341,940 | 1.04× | 1,331,115 | 1,391,124 | 1.05× | 4,010 | 9,632 | No |
| `consecutive/step6/extrafalse/rotatetrue/14/43/13` | Control | 1,288,199 | 1,252,729 | 0.97× | 1,331,115 | 1,306,641 | 0.98× | 4,674 | 9,632 | No |
| `consecutive/step6/extratrue/rotatetrue/14/43/13` | Original | 1,320,143 | 1,373,885 | 1.04× | 1,363,515 | 1,423,701 | 1.04× | 4,160 | 10,976 | No |
| `consecutive/step6/extratrue/rotatetrue/14/43/13` | Control | 1,320,143 | 1,284,674 | 0.97× | 1,363,515 | 1,339,242 | 0.98× | 4,824 | 10,976 | No |
| `cyclic/6/6/15/false/false` | Original | 130,391 | 153,547 | 1.18× | 165,031 | 193,391 | 1.17× | 3,388 | 3,584 | No |
| `cyclic/6/6/15/false/false` | Control | 130,391 | 153,547 | 1.18× | 165,031 | 193,391 | 1.17× | 3,388 | 3,584 | No |
| `cyclic/8/6/19/true/true` | Original | 325,400 | 479,607 | 1.47× | 379,752 | 550,395 | 1.45× | 8,482 | 4,704 | No |
| `cyclic/8/6/19/true/true` | Control | 325,400 | 479,607 | 1.47× | 379,752 | 550,395 | 1.45× | 8,482 | 4,704 | No |
| `cyclic/8/7/17/false/true` | Original | 419,664 | 620,539 | 1.48× | 482,976 | 703,727 | 1.46× | 10,466 | 4,704 | No |
| `cyclic/8/7/17/false/true` | Control | 419,664 | 620,539 | 1.48× | 482,976 | 703,727 | 1.46× | 10,466 | 4,704 | No |
| `deferred/4/true/None/0000000000000000000000000000000000000000000000000000000000000001` | Original | 164,694 | 277,496 | 1.68× | 192,990 | 317,724 | 1.65× | 2,883 | 992 | No |
| `deferred/4/true/None/0000000000000000000000000000000000000000000000000000000000000001` | Control | 164,694 | 163,854 | 0.99× | 192,990 | 192,050 | 1.00× | 941 | 608 | No |
| `deferred/4/true/Some(0)/0000000000000000000000000000000000000000000000000000000000000001` | Original | 145,652 | 219,737 | 1.51× | 173,948 | 259,965 | 1.49× | 2,883 | 800 | No |
| `deferred/4/true/Some(0)/0000000000000000000000000000000000000000000000000000000000000001` | Control | 145,652 | 146,192 | 1.00× | 173,948 | 174,388 | 1.00× | 941 | 416 | No |
| `deferred/4/true/Some(2)/0000000000000000000000000000000000000000000000000000000000000001` | Original | 149,470 | 226,967 | 1.52× | 177,766 | 267,195 | 1.50× | 2,883 | 800 | No |
| `deferred/4/true/Some(2)/0000000000000000000000000000000000000000000000000000000000000001` | Control | 149,470 | 150,010 | 1.00× | 177,766 | 178,206 | 1.00× | 941 | 416 | No |
| `deferred/4/true/Some(4)/0000000000000000000000000000000000000000000000000000000000000001` | Original | 153,288 | 234,197 | 1.53× | 181,584 | 274,425 | 1.51× | 2,883 | 800 | No |
| `deferred/4/true/Some(4)/0000000000000000000000000000000000000000000000000000000000000001` | Control | 153,288 | 143,566 | 0.94× | 181,584 | 171,762 | 0.95× | 941 | 416 | No |
| `digest/nested/11/128/59/107` | Original | 12,708 | 11,897 | 0.94× | 38,100 | 37,121 | 0.97× | 329 | 608 | No |
| `digest/nested/11/128/59/107` | Control | 12,708 | 11,897 | 0.94× | 38,100 | 37,121 | 0.97× | 329 | 608 | No |
| `digest/nested/11/181/144/107` | Original | 12,720 | 11,909 | 0.94× | 38,112 | 37,133 | 0.97× | 329 | 608 | No |
| `digest/nested/11/181/144/107` | Control | 12,720 | 11,909 | 0.94× | 38,112 | 37,133 | 0.97× | 329 | 608 | No |
| `digest/nested/11/182/60/107` | Original | 8,662 | 8,739 | 1.01× | 34,054 | 33,963 | 1.00× | 329 | 224 | No |
| `digest/nested/11/182/60/107` | Control | 8,662 | 8,739 | 1.01× | 34,054 | 33,963 | 1.00× | 329 | 224 | No |
| `digest/nested/11/2/1/107` | Original | 12,690 | 11,879 | 0.94× | 38,082 | 37,103 | 0.97× | 329 | 608 | No |
| `digest/nested/11/2/1/107` | Control | 12,690 | 11,879 | 0.94× | 38,082 | 37,103 | 0.97× | 329 | 608 | No |
| `digest/nested/11/63/17/107` | Original | 12,696 | 11,885 | 0.94× | 38,088 | 37,109 | 0.97× | 329 | 608 | No |
| `digest/nested/11/63/17/107` | Control | 12,696 | 11,885 | 0.94× | 38,088 | 37,109 | 0.97× | 329 | 608 | No |
| `digest/three_parts/11/128/59/107` | Original | 22,030 | 36,877 | 1.67× | 48,114 | 63,709 | 1.32× | 634 | 608 | No |
| `digest/three_parts/11/128/59/107` | Control | 22,030 | 21,168 | 0.96× | 48,114 | 46,968 | 0.98× | 431 | 608 | No |
| `digest/three_parts/11/181/144/107` | Original | 22,042 | 36,889 | 1.67× | 48,126 | 63,721 | 1.32× | 634 | 608 | No |
| `digest/three_parts/11/181/144/107` | Control | 22,042 | 21,180 | 0.96× | 48,126 | 46,980 | 0.98× | 431 | 608 | No |
| `digest/three_parts/11/182/60/107` | Original | 8,662 | 8,662 | 1.00× | 34,746 | 35,494 | 1.02× | 634 | 224 | No |
| `digest/three_parts/11/182/60/107` | Control | 8,662 | 8,662 | 1.00× | 34,746 | 34,462 | 0.99× | 431 | 224 | No |
| `digest/three_parts/11/2/1/107` | Original | 22,012 | 36,859 | 1.67× | 48,096 | 63,691 | 1.32× | 634 | 608 | No |
| `digest/three_parts/11/2/1/107` | Control | 22,012 | 21,150 | 0.96× | 48,096 | 46,950 | 0.98× | 431 | 608 | No |
| `digest/three_parts/11/63/17/107` | Original | 22,018 | 36,865 | 1.67× | 48,102 | 63,697 | 1.32× | 634 | 608 | No |
| `digest/three_parts/11/63/17/107` | Control | 22,018 | 21,156 | 0.96× | 48,102 | 46,956 | 0.98× | 431 | 608 | No |
| `dispatch/0d08020d0f0c/6/31/13` | Original | 38,910 | 48,451 | 1.25× | 78,486 | 82,959 | 1.06× | 1,808 | 672 | No |
| `dispatch/0d08020d0f0c/6/31/13` | Control | 38,910 | 44,205 | 1.14× | 78,486 | 77,817 | 0.99× | 1,577 | 704 | No |
| `dispatch/0d08020d0f0c/6/31/2` | Original | 47,387 | 56,931 | 1.20× | 86,963 | 91,439 | 1.05× | 1,808 | 672 | No |
| `dispatch/0d08020d0f0c/6/31/2` | Control | 47,387 | 48,202 | 1.02× | 86,963 | 81,814 | 0.94× | 1,577 | 704 | No |
| `dispatch/0d08020d0f0c/6/31/27` | Original | 64,320 | 73,901 | 1.15× | 103,896 | 108,409 | 1.04× | 1,808 | 576 | No |
| `dispatch/0d08020d0f0c/6/31/27` | Control | 64,320 | 56,206 | 0.87× | 103,896 | 89,818 | 0.86× | 1,577 | 608 | No |
| `dispatch/0d08020d0f0c/6/31/8` | Original | 55,876 | 65,457 | 1.17× | 95,452 | 99,965 | 1.05× | 1,808 | 672 | No |
| `dispatch/0d08020d0f0c/6/31/8` | Control | 55,876 | 52,245 | 0.94× | 95,452 | 85,857 | 0.90× | 1,577 | 704 | No |
| `growth/Rows/12/5/3/29/local` | Original | 9,372 | 8,590 | 0.92× | 32,560 | 31,626 | 0.97× | 185 | 768 | No |
| `growth/Rows/12/5/3/29/local` | Control | 9,372 | 8,590 | 0.92× | 32,560 | 31,626 | 0.97× | 185 | 768 | No |
| `growth/Stream/21/6/1/51/reply-37-true` | Original | 617,914 | 827,532 | 1.34× | 662,382 | 880,700 | 1.33× | 4,774 | 3,648 | No |
| `growth/Stream/21/6/1/51/reply-37-true` | Control | 617,914 | 827,532 | 1.34× | 662,382 | 880,700 | 1.33× | 4,774 | 3,648 | No |
| `growth/TwoSnapshots/19/7/4/47/local` | Original | 486,482 | 531,814 | 1.09× | 531,926 | 581,446 | 1.09× | 4,286 | 2,624 | No |
| `growth/TwoSnapshots/19/7/4/47/local` | Control | 486,482 | 531,814 | 1.09× | 531,926 | 581,446 | 1.09× | 4,286 | 2,624 | No |
| `input_bits/helper/15/7/8192797898338113886` | Original | 37,541 | 56,227 | 1.50× | 61,629 | 82,803 | 1.34× | 932 | 704 | No |
| `input_bits/helper/15/7/8192797898338113886` | Control | 37,541 | 35,888 | 0.96× | 61,629 | 59,764 | 0.97× | 477 | 448 | No |
| `input_bits/helper/5/6/8192797898338113886` | Original | 37,541 | 56,227 | 1.50× | 61,581 | 82,755 | 1.34× | 932 | 704 | No |
| `input_bits/helper/5/6/8192797898338113886` | Control | 37,541 | 35,888 | 0.96× | 61,581 | 59,716 | 0.97× | 477 | 448 | No |
| `input_bits/helper/9/2/8192797898338113886` | Original | 37,541 | 56,227 | 1.50× | 61,629 | 82,803 | 1.34× | 932 | 704 | No |
| `input_bits/helper/9/2/8192797898338113886` | Control | 37,541 | 35,888 | 0.96× | 61,629 | 59,764 | 0.97× | 477 | 448 | No |
| `input_bits/high_word/15/7/8192797898338113886` | Original | 42,167 | 62,397 | 1.48× | 66,631 | 89,641 | 1.35× | 1,059 | 704 | No |
| `input_bits/high_word/15/7/8192797898338113886` | Control | 42,167 | 43,072 | 1.02× | 66,631 | 67,756 | 1.02× | 629 | 448 | No |
| `input_bits/high_word/5/6/8192797898338113886` | Original | 42,167 | 62,397 | 1.48× | 66,583 | 89,593 | 1.35× | 1,059 | 704 | No |
| `input_bits/high_word/5/6/8192797898338113886` | Control | 42,167 | 43,072 | 1.02× | 66,583 | 67,708 | 1.02× | 629 | 448 | No |
| `input_bits/high_word/9/2/8192797898338113886` | Original | 42,167 | 62,397 | 1.48× | 66,631 | 89,641 | 1.35× | 1,059 | 704 | No |
| `input_bits/high_word/9/2/8192797898338113886` | Control | 42,167 | 43,072 | 1.02× | 66,631 | 67,756 | 1.02× | 629 | 448 | No |
| `opaque/List/false/edit` | Original | 503,987 | 442,834 | 0.88× | 549,851 | 489,422 | 0.89× | 4,033 | 4,032 | No |
| `opaque/List/false/edit` | Control | 503,987 | 442,834 | 0.88× | 549,851 | 489,422 | 0.89× | 4,033 | 4,032 | No |
| `opaque/List/false/encode` | Original | 454,154 | 398,530 | 0.88× | 495,974 | 441,010 | 0.89× | 3,407 | 3,936 | No |
| `opaque/List/false/encode` | Control | 454,154 | 398,530 | 0.88× | 495,974 | 441,010 | 0.89× | 3,407 | 3,936 | No |
| `opaque/List/false/iterate` | Original | 490,045 | 431,753 | 0.88× | 532,385 | 473,037 | 0.89× | 3,174 | 2,048 | No |
| `opaque/List/false/iterate` | Control | 490,045 | 431,753 | 0.88× | 532,385 | 473,037 | 0.89× | 3,174 | 2,048 | No |
| `opaque/List/false/memo` | Original | 505,701 | 437,515 | 0.87× | 551,769 | 483,811 | 0.88× | 3,993 | 2,432 | No |
| `opaque/List/false/memo` | Control | 505,701 | 437,515 | 0.87× | 551,769 | 483,811 | 0.88× | 3,993 | 2,432 | No |
| `opaque/List/false/two_reads` | Original | 498,482 | 431,904 | 0.87× | 543,842 | 476,908 | 0.88× | 3,762 | 2,240 | No |
| `opaque/List/false/two_reads` | Control | 498,482 | 431,904 | 0.87× | 543,842 | 476,908 | 0.88× | 3,762 | 2,240 | No |
| `opaque/List/true/edit` | Original | 128,166 | 44,472 | 0.35× | 173,702 | 77,108 | 0.44× | 1,706 | 3,360 | No |
| `opaque/List/true/edit` | Control | 128,166 | 44,472 | 0.35× | 173,702 | 77,108 | 0.44× | 1,706 | 3,360 | No |
| `opaque/List/true/encode` | Original | 112,282 | 4,970 | 0.04× | 152,690 | 33,914 | 0.22× | 1,113 | 3,168 | No |
| `opaque/List/true/encode` | Control | 112,282 | 4,970 | 0.04× | 152,690 | 33,914 | 0.22× | 1,113 | 3,168 | No |
| `opaque/List/true/iterate` | Original | 132,766 | 4,940 | 0.04× | 174,402 | 34,048 | 0.20× | 1,150 | 1,440 | No |
| `opaque/List/true/iterate` | Control | 132,766 | 4,940 | 0.04× | 174,402 | 34,048 | 0.20× | 1,150 | 1,440 | No |
| `opaque/List/true/memo` | Original | 121,061 | 54,215 | 0.45× | 163,801 | 87,431 | 0.53× | 1,768 | 1,728 | No |
| `opaque/List/true/memo` | Control | 121,061 | 54,215 | 0.45× | 163,801 | 87,431 | 0.53× | 1,768 | 1,728 | No |
| `opaque/List/true/two_reads` | Original | 123,216 | 51,238 | 0.42× | 166,136 | 84,042 | 0.51× | 1,726 | 1,696 | No |
| `opaque/List/true/two_reads` | Control | 123,216 | 51,238 | 0.42× | 166,136 | 84,042 | 0.51× | 1,726 | 1,696 | No |
| `packing/tails2/id0/nestedtrue/separatefalse/remotefalse/Hash/6/47/22` | Original | 965,683 | 1,729,797 | 1.79× | 1,013,591 | 1,793,177 | 1.77× | 6,211 | 3,808 | No |
| `packing/tails2/id0/nestedtrue/separatefalse/remotefalse/Hash/6/47/22` | Control | 965,683 | 1,629,573 | 1.69× | 1,013,591 | 1,691,541 | 1.67× | 5,996 | 3,776 | No |
| `packing/tails2/id0/nestedtrue/separatefalse/remotefalse/Return/6/47/22` | Original | 974,710 | 1,716,762 | 1.76× | 1,023,526 | 1,779,330 | 1.74× | 6,103 | 8,160 | No |
| `packing/tails2/id0/nestedtrue/separatefalse/remotefalse/Return/6/47/22` | Control | 974,710 | 1,616,537 | 1.66× | 1,023,526 | 1,677,693 | 1.64× | 5,888 | 8,128 | No |
| `packing/tails2/id0/nestedtrue/separatefalse/remotefalse/Snapshot/6/47/22` | Original | 1,993,756 | 1,945,368 | 0.98× | 2,045,408 | 2,031,876 | 0.99× | 9,551 | 15,136 | No |
| `packing/tails2/id0/nestedtrue/separatefalse/remotefalse/Snapshot/6/47/22` | Control | 1,993,756 | 1,843,819 | 0.92× | 2,045,408 | 1,928,855 | 0.94× | 9,325 | 15,104 | No |
| `packing/tails3/id2/nestedfalse/separatetrue/remotefalse/Hash/6/47/22` | Original | 1,253,195 | 1,248,494 | 1.00× | 1,309,147 | 1,311,778 | 1.00× | 5,749 | 4,480 | No |
| `packing/tails3/id2/nestedfalse/separatetrue/remotefalse/Hash/6/47/22` | Control | 1,253,195 | 1,148,269 | 0.92× | 1,309,147 | 1,210,081 | 0.92× | 5,534 | 4,448 | No |
| `packing/tails3/id2/nestedfalse/separatetrue/remotefalse/Return/6/47/22` | Original | 1,262,366 | 1,235,364 | 0.98× | 1,319,098 | 1,297,964 | 0.98× | 5,641 | 9,600 | No |
| `packing/tails3/id2/nestedfalse/separatetrue/remotefalse/Return/6/47/22` | Control | 1,262,366 | 1,135,139 | 0.90× | 1,319,098 | 1,196,267 | 0.91× | 5,426 | 9,568 | No |
| `packing/tails3/id2/nestedfalse/separatetrue/remotefalse/Snapshot/6/47/22` | Original | 2,569,080 | 1,489,908 | 0.58× | 2,628,648 | 1,579,224 | 0.60× | 9,562 | 17,888 | No |
| `packing/tails3/id2/nestedfalse/separatetrue/remotefalse/Snapshot/6/47/22` | Control | 2,569,080 | 1,388,358 | 0.54× | 2,628,648 | 1,476,154 | 0.56× | 9,336 | 17,856 | No |
| `packing/tails4/id2/nestedtrue/separatetrue/remotefalse/Hash/6/47/22` | Original | 1,674,789 | 2,760,520 | 1.65× | 1,736,853 | 2,843,232 | 1.64× | 8,732 | 5,504 | No |
| `packing/tails4/id2/nestedtrue/separatetrue/remotefalse/Hash/6/47/22` | Control | 1,674,789 | 2,660,296 | 1.59× | 1,736,853 | 2,741,760 | 1.58× | 8,517 | 5,472 | No |
| `packing/tails4/id2/nestedtrue/separatetrue/remotefalse/Return/6/47/22` | Original | 1,684,331 | 2,748,006 | 1.63× | 1,747,303 | 2,830,034 | 1.62× | 8,624 | 12,544 | No |
| `packing/tails4/id2/nestedtrue/separatetrue/remotefalse/Return/6/47/22` | Control | 1,684,331 | 2,647,780 | 1.57× | 1,747,303 | 2,728,432 | 1.56× | 8,409 | 12,512 | No |
| `packing/tails4/id2/nestedtrue/separatetrue/remotefalse/Snapshot/6/47/22` | Original | 3,413,208 | 3,029,121 | 0.89× | 3,478,888 | 3,139,873 | 0.90× | 12,794 | 23,712 | No |
| `packing/tails4/id2/nestedtrue/separatetrue/remotefalse/Snapshot/6/47/22` | Control | 3,413,208 | 2,927,570 | 0.86× | 3,478,888 | 3,036,922 | 0.87× | 12,568 | 23,680 | No |
| `projection/FixedGroups/false/edit` | Original | 675,322 | 603,293 | 0.89× | 726,546 | 666,789 | 0.92× | 6,535 | 4,320 | No |
| `projection/FixedGroups/false/edit` | Control | 675,322 | 603,293 | 0.89× | 726,546 | 666,789 | 0.92× | 6,535 | 4,320 | No |
| `projection/FixedGroups/false/encode` | Original | 612,540 | 527,933 | 0.86× | 658,900 | 584,097 | 0.89× | 5,391 | 4,096 | No |
| `projection/FixedGroups/false/encode` | Control | 612,540 | 527,933 | 0.86× | 658,900 | 584,097 | 0.89× | 5,391 | 4,096 | No |
| `projection/FixedGroups/false/iterate` | Original | 687,288 | 583,284 | 0.85× | 735,680 | 641,400 | 0.87× | 5,627 | 2,304 | No |
| `projection/FixedGroups/false/iterate` | Control | 687,288 | 583,284 | 0.85× | 735,680 | 641,400 | 0.87× | 5,627 | 2,304 | No |
| `projection/FixedGroups/false/memo` | Original | 677,019 | 597,957 | 0.88× | 728,319 | 661,161 | 0.91× | 6,495 | 2,656 | No |
| `projection/FixedGroups/false/memo` | Control | 677,019 | 597,957 | 0.88× | 728,319 | 661,161 | 0.91× | 6,495 | 2,656 | No |
| `projection/FixedGroups/false/two_reads` | Original | 669,801 | 592,346 | 0.88× | 720,393 | 654,258 | 0.91× | 6,264 | 2,464 | No |
| `projection/FixedGroups/false/two_reads` | Control | 669,801 | 592,346 | 0.88× | 720,393 | 654,258 | 0.91× | 6,264 | 2,464 | No |
| `projection/FixedGroups/true/edit` | Original | 146,543 | 44,500 | 0.30× | 193,823 | 76,916 | 0.40× | 1,738 | 3,456 | No |
| `projection/FixedGroups/true/edit` | Control | 146,543 | 44,500 | 0.30× | 193,823 | 76,916 | 0.40× | 1,738 | 3,456 | No |
| `projection/FixedGroups/true/encode` | Original | 130,659 | 4,998 | 0.04× | 172,903 | 33,698 | 0.19× | 1,145 | 3,264 | No |
| `projection/FixedGroups/true/encode` | Control | 130,659 | 4,998 | 0.04× | 172,903 | 33,698 | 0.19× | 1,145 | 3,264 | No |
| `projection/FixedGroups/true/iterate` | Original | 151,127 | 4,953 | 0.03× | 194,611 | 33,817 | 0.17× | 1,182 | 1,472 | No |
| `projection/FixedGroups/true/iterate` | Control | 151,127 | 4,953 | 0.03× | 194,611 | 33,817 | 0.17× | 1,182 | 1,472 | No |
| `projection/FixedGroups/true/memo` | Original | 139,422 | 54,227 | 0.39× | 183,870 | 87,223 | 0.47× | 1,800 | 1,760 | No |
| `projection/FixedGroups/true/memo` | Control | 139,422 | 54,227 | 0.39× | 183,870 | 87,223 | 0.47× | 1,800 | 1,760 | No |
| `projection/FixedGroups/true/two_reads` | Original | 141,577 | 51,250 | 0.36× | 186,345 | 83,834 | 0.45× | 1,758 | 1,728 | No |
| `projection/FixedGroups/true/two_reads` | Control | 141,577 | 51,250 | 0.36× | 186,345 | 83,834 | 0.45× | 1,758 | 1,728 | No |
| `projection/FixedRows/false/edit` | Original | 397,677 | 389,433 | 0.98× | 448,289 | 442,553 | 0.99× | 4,991 | 3,072 | No |
| `projection/FixedRows/false/edit` | Control | 397,677 | 389,433 | 0.98× | 448,289 | 442,553 | 0.99× | 4,991 | 3,072 | No |
| `projection/FixedRows/false/encode` | Original | 347,840 | 329,421 | 0.95× | 394,200 | 376,797 | 0.96× | 4,083 | 2,912 | No |
| `projection/FixedRows/false/encode` | Control | 347,840 | 329,421 | 0.95× | 394,200 | 376,797 | 0.96× | 4,083 | 2,912 | No |
| `projection/FixedRows/false/iterate` | Original | 383,666 | 355,692 | 0.93× | 432,058 | 403,932 | 0.93× | 4,187 | 1,888 | No |
| `projection/FixedRows/false/iterate` | Control | 383,666 | 355,692 | 0.93× | 432,058 | 403,932 | 0.93× | 4,187 | 1,888 | No |
| `projection/FixedRows/false/memo` | Original | 406,028 | 384,274 | 0.95× | 457,328 | 437,218 | 0.96× | 4,951 | 2,112 | No |
| `projection/FixedRows/false/memo` | Control | 406,028 | 384,274 | 0.95× | 457,328 | 437,218 | 0.96× | 4,951 | 2,112 | No |
| `projection/FixedRows/false/two_reads` | Original | 392,348 | 378,679 | 0.97× | 442,328 | 430,331 | 0.97× | 4,720 | 1,984 | No |
| `projection/FixedRows/false/two_reads` | Control | 392,348 | 378,679 | 0.97× | 442,328 | 430,331 | 0.97× | 4,720 | 1,984 | No |
| `projection/FixedRows/true/edit` | Original | 88,720 | 44,164 | 0.50× | 124,688 | 74,216 | 0.60× | 1,354 | 2,304 | No |
| `projection/FixedRows/true/edit` | Control | 88,720 | 44,164 | 0.50× | 124,688 | 74,216 | 0.60× | 1,354 | 2,304 | No |
| `projection/FixedRows/true/encode` | Original | 72,836 | 4,662 | 0.06× | 106,276 | 31,034 | 0.29× | 761 | 2,112 | No |
| `projection/FixedRows/true/encode` | Control | 72,836 | 4,662 | 0.06× | 106,276 | 31,034 | 0.29× | 761 | 2,112 | No |
| `projection/FixedRows/true/iterate` | Original | 83,237 | 4,807 | 0.06× | 117,349 | 31,331 | 0.27× | 798 | 1,088 | No |
| `projection/FixedRows/true/iterate` | Control | 83,237 | 4,807 | 0.06× | 117,349 | 31,331 | 0.27× | 798 | 1,088 | No |
| `projection/FixedRows/true/memo` | Original | 81,770 | 54,066 | 0.66× | 116,422 | 84,722 | 0.73× | 1,416 | 1,312 | No |
| `projection/FixedRows/true/memo` | Control | 81,770 | 54,066 | 0.66× | 116,422 | 84,722 | 0.73× | 1,416 | 1,312 | No |
| `projection/FixedRows/true/two_reads` | Original | 83,943 | 51,104 | 0.61× | 118,667 | 81,336 | 0.69× | 1,374 | 1,344 | No |
| `projection/FixedRows/true/two_reads` | Control | 83,943 | 51,104 | 0.61× | 118,667 | 81,336 | 0.69× | 1,374 | 1,344 | No |
| `projection/Groups/false/edit` | Original | 689,963 | 604,013 | 0.88× | 742,435 | 667,509 | 0.90× | 6,541 | 4,800 | No |
| `projection/Groups/false/edit` | Control | 689,963 | 604,013 | 0.88× | 742,435 | 667,509 | 0.90× | 6,541 | 4,800 | No |
| `projection/Groups/false/encode` | Original | 633,658 | 528,652 | 0.83× | 681,878 | 584,828 | 0.86× | 5,397 | 4,576 | No |
| `projection/Groups/false/encode` | Control | 633,658 | 528,652 | 0.83× | 681,878 | 584,828 | 0.86× | 5,397 | 4,576 | No |
| `projection/Groups/false/iterate` | Original | 708,325 | 583,922 | 0.82× | 758,577 | 642,178 | 0.85× | 5,633 | 2,464 | No |
| `projection/Groups/false/iterate` | Control | 708,325 | 583,922 | 0.82× | 758,577 | 642,178 | 0.85× | 5,633 | 2,464 | No |
| `projection/Groups/false/memo` | Original | 698,087 | 598,627 | 0.86× | 751,247 | 661,971 | 0.88× | 6,501 | 2,944 | No |
| `projection/Groups/false/memo` | Control | 698,087 | 598,627 | 0.86× | 751,247 | 661,971 | 0.88× | 6,501 | 2,944 | No |
| `projection/Groups/false/two_reads` | Original | 684,361 | 592,985 | 0.87× | 736,201 | 654,909 | 0.89× | 6,270 | 2,624 | No |
| `projection/Groups/false/two_reads` | Control | 684,361 | 592,985 | 0.87× | 736,201 | 654,909 | 0.89× | 6,270 | 2,624 | No |
| `projection/Groups/true/edit` | Original | 150,677 | 44,642 | 0.30× | 200,721 | 79,258 | 0.39× | 1,898 | 3,936 | No |
| `projection/Groups/true/edit` | Control | 150,677 | 44,642 | 0.30× | 200,721 | 79,258 | 0.39× | 1,898 | 3,936 | No |
| `projection/Groups/true/encode` | Original | 134,793 | 5,139 | 0.04× | 179,673 | 36,051 | 0.20× | 1,305 | 3,744 | No |
| `projection/Groups/true/encode` | Control | 134,793 | 5,139 | 0.04× | 179,673 | 36,051 | 0.20× | 1,305 | 3,744 | No |
| `projection/Groups/true/iterate` | Original | 155,181 | 5,014 | 0.03× | 201,301 | 36,090 | 0.18× | 1,342 | 1,632 | No |
| `projection/Groups/true/iterate` | Control | 155,181 | 5,014 | 0.03× | 201,301 | 36,090 | 0.18× | 1,342 | 1,632 | No |
| `projection/Groups/true/memo` | Original | 143,556 | 54,320 | 0.38× | 190,768 | 89,540 | 0.47× | 1,960 | 2,048 | No |
| `projection/Groups/true/memo` | Control | 143,556 | 54,320 | 0.38× | 190,768 | 89,540 | 0.47× | 1,960 | 2,048 | No |
| `projection/Groups/true/two_reads` | Original | 145,631 | 51,311 | 0.35× | 193,035 | 86,107 | 0.45× | 1,918 | 1,888 | No |
| `projection/Groups/true/two_reads` | Control | 145,631 | 51,311 | 0.35× | 193,035 | 86,107 | 0.45× | 1,918 | 1,888 | No |
| `projection/broken/FixedGroups/0/two_reads` | Original | 544,460 | 432,842 | 0.79× | 595,052 | 494,754 | 0.83× | 6,264 | 2,240 | No |
| `projection/broken/FixedGroups/0/two_reads` | Control | 544,460 | 432,842 | 0.79× | 595,052 | 494,754 | 0.83× | 6,264 | 2,240 | No |
| `projection/broken/FixedGroups/3/two_reads` | Original | 568,281 | 458,174 | 0.81× | 618,873 | 520,086 | 0.84× | 6,264 | 2,240 | No |
| `projection/broken/FixedGroups/3/two_reads` | Control | 568,281 | 458,174 | 0.81× | 618,873 | 520,086 | 0.84× | 6,264 | 2,240 | No |
| `projection/broken/FixedGroups/4/two_reads` | Original | 522,032 | 453,361 | 0.87× | 572,624 | 515,273 | 0.90× | 6,264 | 2,240 | No |
| `projection/broken/FixedGroups/4/two_reads` | Control | 522,032 | 453,361 | 0.87× | 572,624 | 515,273 | 0.90× | 6,264 | 2,240 | No |
| `projection/broken/FixedRows/0/two_reads` | Original | 273,484 | 230,517 | 0.84× | 323,464 | 282,169 | 0.87× | 4,720 | 1,760 | No |
| `projection/broken/FixedRows/0/two_reads` | Control | 273,484 | 230,517 | 0.84× | 323,464 | 282,169 | 0.87× | 4,720 | 1,760 | No |
| `projection/broken/FixedRows/3/two_reads` | Original | 297,305 | 259,842 | 0.87× | 347,285 | 311,494 | 0.90× | 4,720 | 1,760 | No |
| `projection/broken/FixedRows/3/two_reads` | Control | 297,305 | 259,842 | 0.87× | 347,285 | 311,494 | 0.90× | 4,720 | 1,760 | No |
| `projection/broken/FixedRows/4/two_reads` | Original | 251,056 | 255,029 | 1.02× | 301,036 | 306,681 | 1.02× | 4,720 | 1,760 | No |
| `projection/broken/FixedRows/4/two_reads` | Control | 251,056 | 255,029 | 1.02× | 301,036 | 306,681 | 1.02× | 4,720 | 1,760 | No |
| `projection/broken/Groups/0/two_reads` | Original | 565,497 | 429,487 | 0.76× | 617,337 | 491,411 | 0.80× | 6,270 | 2,400 | No |
| `projection/broken/Groups/0/two_reads` | Control | 565,497 | 429,487 | 0.76× | 617,337 | 491,411 | 0.80× | 6,270 | 2,400 | No |
| `projection/broken/Groups/3/two_reads` | Original | 589,318 | 458,812 | 0.78× | 641,158 | 520,736 | 0.81× | 6,270 | 2,400 | No |
| `projection/broken/Groups/3/two_reads` | Control | 589,318 | 458,812 | 0.78× | 641,158 | 520,736 | 0.81× | 6,270 | 2,400 | No |
| `projection/broken/Groups/4/two_reads` | Original | 543,069 | 453,999 | 0.84× | 594,909 | 515,923 | 0.87× | 6,270 | 2,400 | No |
| `projection/broken/Groups/4/two_reads` | Control | 543,069 | 453,999 | 0.84× | 594,909 | 515,923 | 0.87× | 6,270 | 2,400 | No |
| `projection/broken/List/0/two_reads` | Original | 404,122 | 126,785 | 0.31× | 449,482 | 171,789 | 0.38× | 3,762 | 2,016 | No |
| `projection/broken/List/0/two_reads` | Control | 404,122 | 126,785 | 0.31× | 449,482 | 171,789 | 0.38× | 3,762 | 2,016 | No |
| `projection/broken/List/3/two_reads` | Original | 427,943 | 60,919 | 0.14× | 473,303 | 105,923 | 0.22× | 3,762 | 1,952 | No |
| `projection/broken/List/3/two_reads` | Control | 427,943 | 60,919 | 0.14× | 473,303 | 105,923 | 0.22× | 3,762 | 1,952 | No |
| `projection/broken/List/4/two_reads` | Original | 381,694 | 122,696 | 0.32× | 427,054 | 167,700 | 0.39× | 3,762 | 2,016 | No |
| `projection/broken/List/4/two_reads` | Control | 381,694 | 122,696 | 0.32× | 427,054 | 167,700 | 0.39× | 3,762 | 2,016 | No |
| `ragged/table12/step7/reorderedfalse/remotetrue/shortfalse/Hash/16/8` | Original | 1,730,564 | 2,163,193 | 1.25× | 1,774,120 | 2,219,837 | 1.25× | 5,777 | 5,248 | No |
| `ragged/table12/step7/reorderedfalse/remotetrue/shortfalse/Hash/16/8` | Control | 1,730,564 | 2,163,193 | 1.25× | 1,774,120 | 2,219,837 | 1.25× | 5,777 | 5,248 | No |
| `ragged/table12/step7/reorderedtrue/remotefalse/shortfalse/Return/16/8` | Original | 1,723,731 | 1,135,441 | 0.66× | 1,769,715 | 1,197,769 | 0.68× | 6,372 | 11,648 | No |
| `ragged/table12/step7/reorderedtrue/remotefalse/shortfalse/Return/16/8` | Control | 1,723,731 | 1,132,307 | 0.66× | 1,769,715 | 1,194,223 | 0.67× | 6,307 | 11,648 | No |
| `ragged/table9/step5/reorderedfalse/remotetrue/shortfalse/Return/14/19` | Original | 1,535,571 | 1,900,106 | 1.24× | 1,579,835 | 1,955,214 | 1.24× | 5,477 | 9,440 | No |
| `ragged/table9/step5/reorderedfalse/remotetrue/shortfalse/Return/14/19` | Control | 1,535,571 | 1,900,106 | 1.24× | 1,579,835 | 1,955,214 | 1.24× | 5,477 | 9,440 | No |
| `ragged/table9/step5/reorderedtrue/remotefalse/shortfalse/Hash/14/19` | Original | 1,510,359 | 1,022,468 | 0.68× | 1,554,199 | 1,081,132 | 0.70× | 5,839 | 5,216 | No |
| `ragged/table9/step5/reorderedtrue/remotefalse/shortfalse/Hash/14/19` | Control | 1,510,359 | 1,017,237 | 0.67× | 1,554,199 | 1,075,933 | 0.69× | 5,792 | 5,216 | No |
| `recursion/mutual/12/41` | Original | 152,806 | 136,810 | 0.90× | 175,430 | 161,850 | 0.92× | 662 | 608 | No |
| `recursion/mutual/12/41` | Control | 152,806 | 267,048 | 1.75× | 175,430 | 292,092 | 1.67× | 621 | 608 | No |
| `recursion/mutual/2/41` | Original | 31,446 | 33,530 | 1.07× | 54,070 | 58,570 | 1.08× | 662 | 608 | No |
| `recursion/mutual/2/41` | Control | 31,446 | 57,978 | 1.84× | 54,070 | 83,022 | 1.54× | 621 | 608 | No |
| `recursion/mutual/23/41` | Original | 286,302 | 250,418 | 0.87× | 308,926 | 275,458 | 0.89× | 662 | 608 | No |
| `recursion/mutual/23/41` | Control | 286,302 | 497,025 | 1.74× | 308,926 | 522,069 | 1.69× | 621 | 608 | No |
| `recursion/unwind/12/43` | Original | 174,754 | 234,143 | 1.34× | 197,542 | 258,891 | 1.31× | 597 | 672 | No |
| `recursion/unwind/12/43` | Control | 174,754 | 267,048 | 1.53× | 197,542 | 292,092 | 1.48× | 621 | 608 | No |
| `recursion/unwind/2/43` | Original | 35,104 | 52,573 | 1.50× | 57,892 | 77,321 | 1.34× | 597 | 672 | No |
| `recursion/unwind/2/43` | Control | 35,104 | 57,978 | 1.65× | 57,892 | 83,022 | 1.43× | 621 | 608 | No |
| `recursion/unwind/23/43` | Original | 328,369 | 433,870 | 1.32× | 351,157 | 458,618 | 1.31× | 597 | 672 | No |
| `recursion/unwind/23/43` | Control | 328,369 | 497,025 | 1.51× | 351,157 | 522,069 | 1.49× | 621 | 608 | No |
| `reduction/helper/2/12/83` | Original | 31,618 | 81,052 | 2.56× | 55,554 | 110,376 | 1.99× | 1,315 | 800 | No |
| `reduction/helper/2/12/83` | Control | 31,618 | 85,812 | 2.71× | 55,554 | 115,596 | 2.08× | 1,399 | 832 | No |
| `reduction/helper/2/2/83` | Original | 31,618 | 81,052 | 2.56× | 55,554 | 110,376 | 1.99× | 1,315 | 800 | No |
| `reduction/helper/2/2/83` | Control | 31,618 | 85,812 | 2.71× | 55,554 | 115,596 | 2.08× | 1,399 | 832 | No |
| `reduction/helper/2/23/83` | Original | 31,618 | 81,052 | 2.56× | 55,554 | 110,376 | 1.99× | 1,315 | 800 | No |
| `reduction/helper/2/23/83` | Control | 31,618 | 85,812 | 2.71× | 55,554 | 115,596 | 2.08× | 1,399 | 832 | No |
| `reduction/reverse/3/12/91` | Original | 34,182 | 93,050 | 2.72× | 58,294 | 123,330 | 2.12× | 1,466 | 832 | No |
| `reduction/reverse/3/12/91` | Control | 34,182 | 93,090 | 2.72× | 58,294 | 123,370 | 2.12× | 1,466 | 832 | No |
| `reduction/reverse/3/2/91` | Original | 34,182 | 93,050 | 2.72× | 58,294 | 123,330 | 2.12× | 1,466 | 832 | No |
| `reduction/reverse/3/2/91` | Control | 34,182 | 93,090 | 2.72× | 58,294 | 123,370 | 2.12× | 1,466 | 832 | No |
| `reduction/reverse/3/23/91` | Original | 34,182 | 93,050 | 2.72× | 58,294 | 123,330 | 2.12× | 1,466 | 832 | No |
| `reduction/reverse/3/23/91` | Control | 34,182 | 93,090 | 2.72× | 58,294 | 123,370 | 2.12× | 1,466 | 832 | No |
| `scalar_bytes/checked_runtime/12/21/19575` | Original | 12,681 | 12,732 | 1.00× | 35,469 | 35,520 | 1.00× | 245 | 224 | No |
| `scalar_bytes/checked_runtime/12/21/19575` | Control | 12,681 | 12,732 | 1.00× | 35,469 | 35,520 | 1.00× | 245 | 224 | No |
| `scalar_bytes/checked_runtime/12/32/19575` | Original | 16,841 | 16,892 | 1.00× | 39,629 | 39,680 | 1.00× | 245 | 480 | No |
| `scalar_bytes/checked_runtime/12/32/19575` | Control | 16,841 | 16,892 | 1.00× | 39,629 | 39,680 | 1.00× | 245 | 480 | No |
| `scalar_bytes/checked_runtime/12/44/19575` | Original | 12,681 | 12,732 | 1.00× | 35,469 | 35,520 | 1.00× | 245 | 224 | No |
| `scalar_bytes/checked_runtime/12/44/19575` | Control | 12,681 | 12,732 | 1.00× | 35,469 | 35,520 | 1.00× | 245 | 224 | No |
| `scalar_bytes/checked_runtime/12/53/19575` | Original | 8,662 | 8,739 | 1.01× | 31,450 | 31,527 | 1.00× | 245 | 224 | No |
| `scalar_bytes/checked_runtime/12/53/19575` | Control | 8,662 | 8,739 | 1.01× | 31,450 | 31,527 | 1.00× | 245 | 224 | No |
| `scalar_bytes/segments/12/21/19575` | Original | 22,682 | 19,926 | 0.88× | 46,002 | 43,022 | 0.94× | 269 | 544 | No |
| `scalar_bytes/segments/12/21/19575` | Control | 22,682 | 19,926 | 0.88× | 46,002 | 43,022 | 0.94× | 269 | 544 | No |
| `scalar_bytes/segments/12/32/19575` | Original | 22,740 | 19,941 | 0.88× | 46,060 | 43,037 | 0.93× | 269 | 608 | No |
| `scalar_bytes/segments/12/32/19575` | Control | 22,740 | 19,941 | 0.88× | 46,060 | 43,037 | 0.93× | 269 | 608 | No |
| `scalar_bytes/segments/12/44/19575` | Original | 22,743 | 19,987 | 0.88× | 46,063 | 43,083 | 0.94× | 269 | 640 | No |
| `scalar_bytes/segments/12/44/19575` | Control | 22,743 | 19,987 | 0.88× | 46,063 | 43,083 | 0.94× | 269 | 640 | No |
| `scalar_bytes/segments/12/53/19575` | Original | 22,743 | 19,987 | 0.88× | 46,063 | 43,083 | 0.94× | 269 | 640 | No |
| `scalar_bytes/segments/12/53/19575` | Control | 22,743 | 19,987 | 0.88× | 46,063 | 43,083 | 0.94× | 269 | 640 | No |
| `scratch/Digest/4/16/9/62/56` | Original | 51,546 | 76,034 | 1.48× | 85,430 | 111,990 | 1.31× | 1,468 | 640 | No |
| `scratch/Digest/4/16/9/62/56` | Control | 51,546 | 76,034 | 1.48× | 85,430 | 111,990 | 1.31× | 1,468 | 640 | No |
| `scratch/Reordered/6/14/13/48/55` | Original | 443,762 | 365,785 | 0.82× | 507,778 | 422,773 | 0.83× | 4,762 | 5,056 | No |
| `scratch/Reordered/6/14/13/48/55` | Control | 443,762 | 365,785 | 0.82× | 507,778 | 422,773 | 0.83× | 4,762 | 5,056 | No |
| `scratch/WithCopy/4/15/10/17/54` | Original | 334,506 | 275,121 | 0.82× | 388,234 | 323,489 | 0.83× | 3,640 | 2,944 | No |
| `scratch/WithCopy/4/15/10/17/54` | Control | 334,506 | 275,121 | 0.82× | 388,234 | 323,489 | 0.83× | 3,640 | 2,944 | No |
| `snapshot/6/4/29/true/true` | Original | 43,455 | 36,974 | 0.85× | 70,527 | 63,482 | 0.90× | 824 | 3,680 | No |
| `snapshot/6/4/29/true/true` | Control | 43,455 | 36,974 | 0.85× | 70,527 | 63,482 | 0.90× | 824 | 3,680 | No |
| `snapshot/6/7/22/false/false` | Original | 1,288 | 1,288 | 1.00× | 22,784 | 22,784 | 1.00× | 14 | 192 | No |
| `snapshot/6/7/22/false/false` | Control | 1,288 | 1,288 | 1.00× | 22,784 | 22,784 | 1.00× | 14 | 192 | No |
| `snapshot/8/5/37/false/true` | Original | 44,583 | 37,243 | 0.84× | 72,255 | 64,327 | 0.89× | 926 | 4,640 | No |
| `snapshot/8/5/37/false/true` | Control | 44,583 | 37,243 | 0.84× | 72,255 | 64,327 | 0.89× | 926 | 4,640 | No |
| `staged/EarlyExit/6/47/19/23/construct` | Original | 299,853 | 322,604 | 1.08× | 356,037 | 392,680 | 1.10× | 6,997 | 4,704 | No |
| `staged/EarlyExit/6/47/19/23/construct` | Control | 284,398 | 389,595 | 1.37× | 322,622 | 431,687 | 1.34× | 3,138 | 4,256 | No |
| `staged/EarlyExit/6/47/19/23/finalize` | Original | 733,308 | 325,162 | 0.44× | 789,492 | 395,238 | 0.50× | 6,997 | 4,736 | No |
| `staged/EarlyExit/6/47/19/23/finalize` | Control | 717,866 | 311,100 | 0.43× | 760,754 | 354,800 | 0.47× | 3,152 | 4,384 | No |
| `staged/EarlyExit/6/47/19/23/literal` | Original | 11,898 | 7,248 | 0.61× | 68,082 | 77,324 | 1.14× | 6,997 | 3,936 | No |
| `staged/EarlyExit/6/47/19/23/literal` | Control | 2,755 | 2,755 | 1.00× | 29,835 | 29,835 | 1.00× | 1,047 | 3,456 | No |
| `staged/EarlyExit/6/47/19/23/native` | Original | 608,175 | 509,003 | 0.84× | 664,359 | 579,079 | 0.87× | 6,997 | 2,144 | No |
| `staged/EarlyExit/6/47/19/23/native` | Control | 596,739 | 1,342,298 | 2.25× | 635,539 | 1,395,678 | 2.20× | 4,538 | 4,128 | No |
| `staged/Helper/6/47/19/23/construct` | Original | 299,853 | 322,604 | 1.08× | 356,037 | 392,680 | 1.10× | 6,997 | 4,704 | No |
| `staged/Helper/6/47/19/23/construct` | Control | 284,398 | 389,595 | 1.37× | 322,622 | 431,687 | 1.34× | 3,138 | 4,256 | No |
| `staged/Helper/6/47/19/23/finalize` | Original | 729,302 | 325,162 | 0.45× | 785,486 | 395,238 | 0.50× | 6,997 | 4,736 | No |
| `staged/Helper/6/47/19/23/finalize` | Control | 717,866 | 311,100 | 0.43× | 760,754 | 354,800 | 0.47× | 3,152 | 4,384 | No |
| `staged/Helper/6/47/19/23/literal` | Original | 11,898 | 7,248 | 0.61× | 68,082 | 77,324 | 1.14× | 6,997 | 3,936 | No |
| `staged/Helper/6/47/19/23/literal` | Control | 2,755 | 2,755 | 1.00× | 29,835 | 29,835 | 1.00× | 1,047 | 3,456 | No |
| `staged/Helper/6/47/19/23/native` | Original | 612,181 | 509,003 | 0.83× | 668,365 | 579,079 | 0.87× | 6,997 | 2,144 | No |
| `staged/Helper/6/47/19/23/native` | Control | 596,739 | 1,342,298 | 2.25× | 635,539 | 1,395,678 | 2.20× | 4,538 | 4,128 | No |
| `staged/Sparse/6/47/19/23/construct` | Original | 301,583 | 332,433 | 1.10× | 357,931 | 403,361 | 1.13× | 7,176 | 4,704 | No |
| `staged/Sparse/6/47/19/23/construct` | Control | 284,398 | 389,595 | 1.37× | 322,622 | 431,687 | 1.34× | 3,138 | 4,256 | No |
| `staged/Sparse/6/47/19/23/finalize` | Original | 735,038 | 334,991 | 0.46× | 791,386 | 405,919 | 0.51× | 7,176 | 4,736 | No |
| `staged/Sparse/6/47/19/23/finalize` | Control | 717,866 | 311,100 | 0.43× | 760,754 | 354,800 | 0.47× | 3,152 | 4,384 | No |
| `staged/Sparse/6/47/19/23/literal` | Original | 13,628 | 11,291 | 0.83× | 69,976 | 82,219 | 1.17× | 7,176 | 3,936 | No |
| `staged/Sparse/6/47/19/23/literal` | Control | 2,755 | 2,755 | 1.00× | 29,835 | 29,835 | 1.00× | 1,047 | 3,456 | No |
| `staged/Sparse/6/47/19/23/native` | Original | 609,905 | 510,875 | 0.84× | 666,253 | 581,803 | 0.87× | 7,176 | 2,144 | No |
| `staged/Sparse/6/47/19/23/native` | Control | 596,739 | 1,342,298 | 2.25× | 635,539 | 1,395,678 | 2.20× | 4,538 | 4,128 | No |

</details>

<details>
<summary>Input helper (151 rows)</summary>

| Input | Form | V1 exec | Mul exec | Mul / V1 | V1 tx | Mul tx | Mul / V1 | Code bytes | Peak frame bytes | Above 3× |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `addition/mixed/12/13/77` | Input helper | 8,094 | 6,331 | 0.78× | 30,234 | 28,179 | 0.93× | 91 | 416 | No |
| `addition/mixed/2/13/77` | Input helper | 8,094 | 6,331 | 0.78× | 30,234 | 28,179 | 0.93× | 91 | 416 | No |
| `addition/mixed/23/13/77` | Input helper | 8,094 | 6,331 | 0.78× | 30,234 | 28,179 | 0.93× | 91 | 416 | No |
| `addition/reassigned/12/5/101` | Input helper | 8,094 | 6,331 | 0.78× | 30,234 | 28,179 | 0.93× | 91 | 416 | No |
| `addition/reassigned/2/5/101` | Input helper | 8,094 | 6,331 | 0.78× | 30,234 | 28,179 | 0.93× | 91 | 416 | No |
| `addition/reassigned/23/5/101` | Input helper | 8,094 | 6,296 | 0.78× | 30,234 | 28,144 | 0.93× | 91 | 416 | No |
| `array_reduction/11/1/Both/false/false` | Input helper | 19,344 | 15,839 | 0.82× | 50,204 | 47,455 | 0.95× | 1,811 | 448 | No |
| `array_reduction/11/1/Both/true/true` | Input helper | 66,391 | 87,512 | 1.32× | 111,351 | 189,224 | 1.70× | 13,695 | 3,232 | No |
| `array_reduction/11/11/Both/false/false` | Input helper | 118,294 | 57,918 | 0.49× | 149,154 | 89,534 | 0.60× | 1,811 | 448 | No |
| `array_reduction/11/11/Both/true/true` | Input helper | 163,784 | 99,204 | 0.61× | 208,744 | 200,916 | 0.96× | 13,695 | 1,984 | No |
| `array_reduction/11/12/Both/false/false` | Input helper | 117,922 | 52,937 | 0.45× | 148,782 | 84,553 | 0.57× | 1,811 | 224 | No |
| `array_reduction/11/12/Both/true/true` | Input helper | 157,855 | 52,937 | 0.34× | 202,815 | 154,649 | 0.76× | 13,695 | 224 | No |
| `array_reduction/11/6/Both/false/false` | Input helper | 68,819 | 37,793 | 0.55× | 99,679 | 69,409 | 0.70× | 1,811 | 448 | No |
| `array_reduction/11/6/Both/true/true` | Input helper | 115,732 | 95,216 | 0.82× | 160,692 | 196,928 | 1.23× | 13,695 | 2,656 | No |
| `consecutive/step4/extrafalse/rotatefalse/6/62/17` | Input helper | 606,688 | 668,782 | 1.10× | 649,604 | 715,438 | 1.10× | 3,595 | 5,952 | No |
| `consecutive/step4/extratrue/rotatefalse/6/62/17` | Input helper | 620,367 | 682,498 | 1.10× | 663,739 | 729,306 | 1.10× | 3,638 | 6,688 | No |
| `consecutive/step6/extrafalse/rotatetrue/14/43/13` | Input helper | 1,288,199 | 1,341,940 | 1.04× | 1,331,115 | 1,391,124 | 1.05× | 4,010 | 9,632 | No |
| `consecutive/step6/extratrue/rotatetrue/14/43/13` | Input helper | 1,320,143 | 1,373,885 | 1.04× | 1,363,515 | 1,423,701 | 1.04× | 4,160 | 10,976 | No |
| `cyclic/6/6/15/false/false` | Input helper | 130,391 | 153,547 | 1.18× | 165,031 | 193,391 | 1.17× | 3,388 | 3,584 | No |
| `cyclic/8/6/19/true/true` | Input helper | 325,400 | 479,607 | 1.47× | 379,752 | 550,395 | 1.45× | 8,482 | 4,704 | No |
| `cyclic/8/7/17/false/true` | Input helper | 419,664 | 620,539 | 1.48× | 482,976 | 703,727 | 1.46× | 10,466 | 4,704 | No |
| `deferred/4/true/None/0000000000000000000000000000000000000000000000000000000000000001` | Input helper | 164,694 | 277,496 | 1.68× | 192,990 | 317,724 | 1.65× | 2,883 | 992 | No |
| `deferred/4/true/Some(0)/0000000000000000000000000000000000000000000000000000000000000001` | Input helper | 145,652 | 219,737 | 1.51× | 173,948 | 259,965 | 1.49× | 2,883 | 800 | No |
| `deferred/4/true/Some(2)/0000000000000000000000000000000000000000000000000000000000000001` | Input helper | 149,470 | 226,967 | 1.52× | 177,766 | 267,195 | 1.50× | 2,883 | 800 | No |
| `deferred/4/true/Some(4)/0000000000000000000000000000000000000000000000000000000000000001` | Input helper | 153,288 | 234,197 | 1.53× | 181,584 | 274,425 | 1.51× | 2,883 | 800 | No |
| `digest/nested/11/128/59/107` | Input helper | 12,708 | 11,897 | 0.94× | 38,100 | 37,121 | 0.97× | 329 | 608 | No |
| `digest/nested/11/181/144/107` | Input helper | 12,720 | 11,909 | 0.94× | 38,112 | 37,133 | 0.97× | 329 | 608 | No |
| `digest/nested/11/182/60/107` | Input helper | 8,662 | 8,739 | 1.01× | 34,054 | 33,963 | 1.00× | 329 | 224 | No |
| `digest/nested/11/2/1/107` | Input helper | 12,690 | 11,879 | 0.94× | 38,082 | 37,103 | 0.97× | 329 | 608 | No |
| `digest/nested/11/63/17/107` | Input helper | 12,696 | 11,885 | 0.94× | 38,088 | 37,109 | 0.97× | 329 | 608 | No |
| `digest/three_parts/11/128/59/107` | Input helper | 22,030 | 36,877 | 1.67× | 48,114 | 63,709 | 1.32× | 634 | 608 | No |
| `digest/three_parts/11/181/144/107` | Input helper | 22,042 | 36,889 | 1.67× | 48,126 | 63,721 | 1.32× | 634 | 608 | No |
| `digest/three_parts/11/182/60/107` | Input helper | 8,662 | 8,662 | 1.00× | 34,746 | 35,494 | 1.02× | 634 | 224 | No |
| `digest/three_parts/11/2/1/107` | Input helper | 22,012 | 36,859 | 1.67× | 48,096 | 63,691 | 1.32× | 634 | 608 | No |
| `digest/three_parts/11/63/17/107` | Input helper | 22,018 | 36,865 | 1.67× | 48,102 | 63,697 | 1.32× | 634 | 608 | No |
| `dispatch/0d08020d0f0c/6/31/13` | Input helper | 38,910 | 48,451 | 1.25× | 78,486 | 82,959 | 1.06× | 1,808 | 672 | No |
| `dispatch/0d08020d0f0c/6/31/2` | Input helper | 47,387 | 56,931 | 1.20× | 86,963 | 91,439 | 1.05× | 1,808 | 672 | No |
| `dispatch/0d08020d0f0c/6/31/27` | Input helper | 64,320 | 73,901 | 1.15× | 103,896 | 108,409 | 1.04× | 1,808 | 576 | No |
| `dispatch/0d08020d0f0c/6/31/8` | Input helper | 55,876 | 65,457 | 1.17× | 95,452 | 99,965 | 1.05× | 1,808 | 672 | No |
| `growth/Rows/12/5/3/29/local` | Input helper | 9,372 | 8,590 | 0.92× | 32,560 | 31,626 | 0.97× | 185 | 768 | No |
| `growth/Stream/21/6/1/51/reply-37-true` | Input helper | 617,914 | 827,532 | 1.34× | 662,382 | 880,700 | 1.33× | 4,774 | 3,648 | No |
| `growth/TwoSnapshots/19/7/4/47/local` | Input helper | 486,482 | 531,814 | 1.09× | 531,926 | 581,446 | 1.09× | 4,286 | 2,624 | No |
| `input_bits/helper/15/7/8192797898338113886` | Input helper | 37,541 | 56,227 | 1.50× | 61,629 | 82,803 | 1.34× | 932 | 704 | No |
| `input_bits/helper/5/6/8192797898338113886` | Input helper | 37,541 | 56,227 | 1.50× | 61,581 | 82,755 | 1.34× | 932 | 704 | No |
| `input_bits/helper/9/2/8192797898338113886` | Input helper | 37,541 | 56,227 | 1.50× | 61,629 | 82,803 | 1.34× | 932 | 704 | No |
| `input_bits/high_word/15/7/8192797898338113886` | Input helper | 42,167 | 62,397 | 1.48× | 66,631 | 89,641 | 1.35× | 1,059 | 704 | No |
| `input_bits/high_word/5/6/8192797898338113886` | Input helper | 42,167 | 62,397 | 1.48× | 66,583 | 89,593 | 1.35× | 1,059 | 704 | No |
| `input_bits/high_word/9/2/8192797898338113886` | Input helper | 42,167 | 62,397 | 1.48× | 66,631 | 89,641 | 1.35× | 1,059 | 704 | No |
| `opaque/List/false/edit` | Input helper | 503,987 | 442,834 | 0.88× | 549,851 | 489,422 | 0.89× | 4,033 | 4,032 | No |
| `opaque/List/false/encode` | Input helper | 454,154 | 398,530 | 0.88× | 495,974 | 441,010 | 0.89× | 3,407 | 3,936 | No |
| `opaque/List/false/iterate` | Input helper | 490,045 | 431,753 | 0.88× | 532,385 | 473,037 | 0.89× | 3,174 | 2,048 | No |
| `opaque/List/false/memo` | Input helper | 505,701 | 437,515 | 0.87× | 551,769 | 483,811 | 0.88× | 3,993 | 2,432 | No |
| `opaque/List/false/two_reads` | Input helper | 498,482 | 431,904 | 0.87× | 543,842 | 476,908 | 0.88× | 3,762 | 2,240 | No |
| `opaque/List/true/edit` | Input helper | 128,166 | 44,472 | 0.35× | 173,702 | 77,108 | 0.44× | 1,706 | 3,360 | No |
| `opaque/List/true/encode` | Input helper | 112,282 | 4,970 | 0.04× | 152,690 | 33,914 | 0.22× | 1,113 | 3,168 | No |
| `opaque/List/true/iterate` | Input helper | 132,766 | 4,940 | 0.04× | 174,402 | 34,048 | 0.20× | 1,150 | 1,440 | No |
| `opaque/List/true/memo` | Input helper | 121,061 | 54,215 | 0.45× | 163,801 | 87,431 | 0.53× | 1,768 | 1,728 | No |
| `opaque/List/true/two_reads` | Input helper | 123,216 | 51,238 | 0.42× | 166,136 | 84,042 | 0.51× | 1,726 | 1,696 | No |
| `packing/tails2/id0/nestedtrue/separatefalse/remotefalse/Hash/6/47/22` | Input helper | 965,683 | 1,729,797 | 1.79× | 1,013,591 | 1,793,177 | 1.77× | 6,211 | 3,808 | No |
| `packing/tails2/id0/nestedtrue/separatefalse/remotefalse/Return/6/47/22` | Input helper | 974,710 | 1,716,762 | 1.76× | 1,023,526 | 1,779,330 | 1.74× | 6,103 | 8,160 | No |
| `packing/tails2/id0/nestedtrue/separatefalse/remotefalse/Snapshot/6/47/22` | Input helper | 1,993,756 | 1,945,368 | 0.98× | 2,045,408 | 2,031,876 | 0.99× | 9,551 | 15,136 | No |
| `packing/tails3/id2/nestedfalse/separatetrue/remotefalse/Hash/6/47/22` | Input helper | 1,253,195 | 1,248,494 | 1.00× | 1,309,147 | 1,311,778 | 1.00× | 5,749 | 4,480 | No |
| `packing/tails3/id2/nestedfalse/separatetrue/remotefalse/Return/6/47/22` | Input helper | 1,262,366 | 1,235,364 | 0.98× | 1,319,098 | 1,297,964 | 0.98× | 5,641 | 9,600 | No |
| `packing/tails3/id2/nestedfalse/separatetrue/remotefalse/Snapshot/6/47/22` | Input helper | 2,569,080 | 1,489,908 | 0.58× | 2,628,648 | 1,579,224 | 0.60× | 9,562 | 17,888 | No |
| `packing/tails4/id2/nestedtrue/separatetrue/remotefalse/Hash/6/47/22` | Input helper | 1,674,789 | 2,760,520 | 1.65× | 1,736,853 | 2,843,232 | 1.64× | 8,732 | 5,504 | No |
| `packing/tails4/id2/nestedtrue/separatetrue/remotefalse/Return/6/47/22` | Input helper | 1,684,331 | 2,748,006 | 1.63× | 1,747,303 | 2,830,034 | 1.62× | 8,624 | 12,544 | No |
| `packing/tails4/id2/nestedtrue/separatetrue/remotefalse/Snapshot/6/47/22` | Input helper | 3,413,208 | 3,029,121 | 0.89× | 3,478,888 | 3,139,873 | 0.90× | 12,794 | 23,712 | No |
| `projection/FixedGroups/false/edit` | Input helper | 675,322 | 603,293 | 0.89× | 726,546 | 666,789 | 0.92× | 6,535 | 4,320 | No |
| `projection/FixedGroups/false/encode` | Input helper | 612,540 | 527,933 | 0.86× | 658,900 | 584,097 | 0.89× | 5,391 | 4,096 | No |
| `projection/FixedGroups/false/iterate` | Input helper | 687,288 | 583,284 | 0.85× | 735,680 | 641,400 | 0.87× | 5,627 | 2,304 | No |
| `projection/FixedGroups/false/memo` | Input helper | 677,019 | 597,957 | 0.88× | 728,319 | 661,161 | 0.91× | 6,495 | 2,656 | No |
| `projection/FixedGroups/false/two_reads` | Input helper | 669,801 | 592,346 | 0.88× | 720,393 | 654,258 | 0.91× | 6,264 | 2,464 | No |
| `projection/FixedGroups/true/edit` | Input helper | 146,543 | 44,500 | 0.30× | 193,823 | 76,916 | 0.40× | 1,738 | 3,456 | No |
| `projection/FixedGroups/true/encode` | Input helper | 130,659 | 4,998 | 0.04× | 172,903 | 33,698 | 0.19× | 1,145 | 3,264 | No |
| `projection/FixedGroups/true/iterate` | Input helper | 151,127 | 4,953 | 0.03× | 194,611 | 33,817 | 0.17× | 1,182 | 1,472 | No |
| `projection/FixedGroups/true/memo` | Input helper | 139,422 | 54,227 | 0.39× | 183,870 | 87,223 | 0.47× | 1,800 | 1,760 | No |
| `projection/FixedGroups/true/two_reads` | Input helper | 141,577 | 51,250 | 0.36× | 186,345 | 83,834 | 0.45× | 1,758 | 1,728 | No |
| `projection/FixedRows/false/edit` | Input helper | 397,677 | 389,433 | 0.98× | 448,289 | 442,553 | 0.99× | 4,991 | 3,072 | No |
| `projection/FixedRows/false/encode` | Input helper | 347,840 | 329,421 | 0.95× | 394,200 | 376,797 | 0.96× | 4,083 | 2,912 | No |
| `projection/FixedRows/false/iterate` | Input helper | 383,666 | 355,692 | 0.93× | 432,058 | 403,932 | 0.93× | 4,187 | 1,888 | No |
| `projection/FixedRows/false/memo` | Input helper | 406,028 | 384,274 | 0.95× | 457,328 | 437,218 | 0.96× | 4,951 | 2,112 | No |
| `projection/FixedRows/false/two_reads` | Input helper | 392,348 | 378,679 | 0.97× | 442,328 | 430,331 | 0.97× | 4,720 | 1,984 | No |
| `projection/FixedRows/true/edit` | Input helper | 88,720 | 44,164 | 0.50× | 124,688 | 74,216 | 0.60× | 1,354 | 2,304 | No |
| `projection/FixedRows/true/encode` | Input helper | 72,836 | 4,662 | 0.06× | 106,276 | 31,034 | 0.29× | 761 | 2,112 | No |
| `projection/FixedRows/true/iterate` | Input helper | 83,237 | 4,807 | 0.06× | 117,349 | 31,331 | 0.27× | 798 | 1,088 | No |
| `projection/FixedRows/true/memo` | Input helper | 81,770 | 54,066 | 0.66× | 116,422 | 84,722 | 0.73× | 1,416 | 1,312 | No |
| `projection/FixedRows/true/two_reads` | Input helper | 83,943 | 51,104 | 0.61× | 118,667 | 81,336 | 0.69× | 1,374 | 1,344 | No |
| `projection/Groups/false/edit` | Input helper | 689,963 | 604,013 | 0.88× | 742,435 | 667,509 | 0.90× | 6,541 | 4,800 | No |
| `projection/Groups/false/encode` | Input helper | 633,658 | 528,652 | 0.83× | 681,878 | 584,828 | 0.86× | 5,397 | 4,576 | No |
| `projection/Groups/false/iterate` | Input helper | 708,325 | 583,922 | 0.82× | 758,577 | 642,178 | 0.85× | 5,633 | 2,464 | No |
| `projection/Groups/false/memo` | Input helper | 698,087 | 598,627 | 0.86× | 751,247 | 661,971 | 0.88× | 6,501 | 2,944 | No |
| `projection/Groups/false/two_reads` | Input helper | 684,361 | 592,985 | 0.87× | 736,201 | 654,909 | 0.89× | 6,270 | 2,624 | No |
| `projection/Groups/true/edit` | Input helper | 150,677 | 44,642 | 0.30× | 200,721 | 79,258 | 0.39× | 1,898 | 3,936 | No |
| `projection/Groups/true/encode` | Input helper | 134,793 | 5,139 | 0.04× | 179,673 | 36,051 | 0.20× | 1,305 | 3,744 | No |
| `projection/Groups/true/iterate` | Input helper | 155,181 | 5,014 | 0.03× | 201,301 | 36,090 | 0.18× | 1,342 | 1,632 | No |
| `projection/Groups/true/memo` | Input helper | 143,556 | 54,320 | 0.38× | 190,768 | 89,540 | 0.47× | 1,960 | 2,048 | No |
| `projection/Groups/true/two_reads` | Input helper | 145,631 | 51,311 | 0.35× | 193,035 | 86,107 | 0.45× | 1,918 | 1,888 | No |
| `projection/broken/FixedGroups/0/two_reads` | Input helper | 544,460 | 432,842 | 0.79× | 595,052 | 494,754 | 0.83× | 6,264 | 2,240 | No |
| `projection/broken/FixedGroups/3/two_reads` | Input helper | 568,281 | 458,174 | 0.81× | 618,873 | 520,086 | 0.84× | 6,264 | 2,240 | No |
| `projection/broken/FixedGroups/4/two_reads` | Input helper | 522,032 | 453,361 | 0.87× | 572,624 | 515,273 | 0.90× | 6,264 | 2,240 | No |
| `projection/broken/FixedRows/0/two_reads` | Input helper | 273,484 | 230,517 | 0.84× | 323,464 | 282,169 | 0.87× | 4,720 | 1,760 | No |
| `projection/broken/FixedRows/3/two_reads` | Input helper | 297,305 | 259,842 | 0.87× | 347,285 | 311,494 | 0.90× | 4,720 | 1,760 | No |
| `projection/broken/FixedRows/4/two_reads` | Input helper | 251,056 | 255,029 | 1.02× | 301,036 | 306,681 | 1.02× | 4,720 | 1,760 | No |
| `projection/broken/Groups/0/two_reads` | Input helper | 565,497 | 429,487 | 0.76× | 617,337 | 491,411 | 0.80× | 6,270 | 2,400 | No |
| `projection/broken/Groups/3/two_reads` | Input helper | 589,318 | 458,812 | 0.78× | 641,158 | 520,736 | 0.81× | 6,270 | 2,400 | No |
| `projection/broken/Groups/4/two_reads` | Input helper | 543,069 | 453,999 | 0.84× | 594,909 | 515,923 | 0.87× | 6,270 | 2,400 | No |
| `projection/broken/List/0/two_reads` | Input helper | 404,122 | 126,785 | 0.31× | 449,482 | 171,789 | 0.38× | 3,762 | 2,016 | No |
| `projection/broken/List/3/two_reads` | Input helper | 427,943 | 60,919 | 0.14× | 473,303 | 105,923 | 0.22× | 3,762 | 1,952 | No |
| `projection/broken/List/4/two_reads` | Input helper | 381,694 | 122,696 | 0.32× | 427,054 | 167,700 | 0.39× | 3,762 | 2,016 | No |
| `ragged/table12/step7/reorderedfalse/remotetrue/shortfalse/Hash/16/8` | Input helper | 1,730,564 | 2,163,193 | 1.25× | 1,774,120 | 2,219,837 | 1.25× | 5,777 | 5,248 | No |
| `ragged/table12/step7/reorderedtrue/remotefalse/shortfalse/Return/16/8` | Input helper | 1,723,731 | 1,135,441 | 0.66× | 1,769,715 | 1,197,769 | 0.68× | 6,372 | 11,648 | No |
| `ragged/table9/step5/reorderedfalse/remotetrue/shortfalse/Return/14/19` | Input helper | 1,535,571 | 1,900,106 | 1.24× | 1,579,835 | 1,955,214 | 1.24× | 5,477 | 9,440 | No |
| `ragged/table9/step5/reorderedtrue/remotefalse/shortfalse/Hash/14/19` | Input helper | 1,510,359 | 1,022,468 | 0.68× | 1,554,199 | 1,081,132 | 0.70× | 5,839 | 5,216 | No |
| `recursion/mutual/12/41` | Input helper | 152,806 | 136,810 | 0.90× | 175,430 | 161,850 | 0.92× | 662 | 608 | No |
| `recursion/mutual/2/41` | Input helper | 31,446 | 33,530 | 1.07× | 54,070 | 58,570 | 1.08× | 662 | 608 | No |
| `recursion/mutual/23/41` | Input helper | 286,302 | 250,418 | 0.87× | 308,926 | 275,458 | 0.89× | 662 | 608 | No |
| `recursion/unwind/12/43` | Input helper | 174,754 | 234,143 | 1.34× | 197,542 | 258,891 | 1.31× | 597 | 672 | No |
| `recursion/unwind/2/43` | Input helper | 35,104 | 52,573 | 1.50× | 57,892 | 77,321 | 1.34× | 597 | 672 | No |
| `recursion/unwind/23/43` | Input helper | 328,369 | 433,870 | 1.32× | 351,157 | 458,618 | 1.31× | 597 | 672 | No |
| `reduction/helper/2/12/83` | Input helper | 31,618 | 81,052 | 2.56× | 55,554 | 110,376 | 1.99× | 1,315 | 800 | No |
| `reduction/helper/2/2/83` | Input helper | 31,618 | 81,052 | 2.56× | 55,554 | 110,376 | 1.99× | 1,315 | 800 | No |
| `reduction/helper/2/23/83` | Input helper | 31,618 | 81,052 | 2.56× | 55,554 | 110,376 | 1.99× | 1,315 | 800 | No |
| `reduction/reverse/3/12/91` | Input helper | 34,182 | 93,050 | 2.72× | 58,294 | 123,330 | 2.12× | 1,466 | 832 | No |
| `reduction/reverse/3/2/91` | Input helper | 34,182 | 93,050 | 2.72× | 58,294 | 123,330 | 2.12× | 1,466 | 832 | No |
| `reduction/reverse/3/23/91` | Input helper | 34,182 | 93,050 | 2.72× | 58,294 | 123,330 | 2.12× | 1,466 | 832 | No |
| `scalar_bytes/checked_runtime/12/21/19575` | Input helper | 12,681 | 12,732 | 1.00× | 35,469 | 35,520 | 1.00× | 245 | 224 | No |
| `scalar_bytes/checked_runtime/12/32/19575` | Input helper | 16,841 | 16,892 | 1.00× | 39,629 | 39,680 | 1.00× | 245 | 480 | No |
| `scalar_bytes/checked_runtime/12/44/19575` | Input helper | 12,681 | 12,732 | 1.00× | 35,469 | 35,520 | 1.00× | 245 | 224 | No |
| `scalar_bytes/checked_runtime/12/53/19575` | Input helper | 8,662 | 8,739 | 1.01× | 31,450 | 31,527 | 1.00× | 245 | 224 | No |
| `scalar_bytes/segments/12/21/19575` | Input helper | 22,682 | 19,926 | 0.88× | 46,002 | 43,022 | 0.94× | 269 | 544 | No |
| `scalar_bytes/segments/12/32/19575` | Input helper | 22,740 | 19,941 | 0.88× | 46,060 | 43,037 | 0.93× | 269 | 608 | No |
| `scalar_bytes/segments/12/44/19575` | Input helper | 22,743 | 19,987 | 0.88× | 46,063 | 43,083 | 0.94× | 269 | 640 | No |
| `scalar_bytes/segments/12/53/19575` | Input helper | 22,743 | 19,987 | 0.88× | 46,063 | 43,083 | 0.94× | 269 | 640 | No |
| `scratch/Digest/4/16/9/62/56` | Input helper | 51,546 | 76,034 | 1.48× | 85,430 | 111,990 | 1.31× | 1,468 | 640 | No |
| `scratch/Reordered/6/14/13/48/55` | Input helper | 443,762 | 365,785 | 0.82× | 507,778 | 422,773 | 0.83× | 4,762 | 5,056 | No |
| `scratch/WithCopy/4/15/10/17/54` | Input helper | 334,506 | 275,121 | 0.82× | 388,234 | 323,489 | 0.83× | 3,640 | 2,944 | No |
| `snapshot/6/4/29/true/true` | Input helper | 43,455 | 36,974 | 0.85× | 70,527 | 63,482 | 0.90× | 824 | 3,680 | No |
| `snapshot/6/7/22/false/false` | Input helper | 1,288 | 1,288 | 1.00× | 22,784 | 22,784 | 1.00× | 14 | 192 | No |
| `snapshot/8/5/37/false/true` | Input helper | 44,583 | 37,243 | 0.84× | 72,255 | 64,327 | 0.89× | 926 | 4,640 | No |
| `staged/EarlyExit/6/47/19/23/construct` | Input helper | 299,853 | 322,604 | 1.08× | 356,037 | 392,680 | 1.10× | 6,997 | 4,704 | No |
| `staged/EarlyExit/6/47/19/23/finalize` | Input helper | 733,308 | 325,162 | 0.44× | 789,492 | 395,238 | 0.50× | 6,997 | 4,736 | No |
| `staged/EarlyExit/6/47/19/23/literal` | Input helper | 11,898 | 7,248 | 0.61× | 68,082 | 77,324 | 1.14× | 6,997 | 3,936 | No |
| `staged/EarlyExit/6/47/19/23/native` | Input helper | 608,175 | 509,003 | 0.84× | 664,359 | 579,079 | 0.87× | 6,997 | 2,144 | No |
| `staged/Helper/6/47/19/23/construct` | Input helper | 299,853 | 322,604 | 1.08× | 356,037 | 392,680 | 1.10× | 6,997 | 4,704 | No |
| `staged/Helper/6/47/19/23/finalize` | Input helper | 729,302 | 325,162 | 0.45× | 785,486 | 395,238 | 0.50× | 6,997 | 4,736 | No |
| `staged/Helper/6/47/19/23/literal` | Input helper | 11,898 | 7,248 | 0.61× | 68,082 | 77,324 | 1.14× | 6,997 | 3,936 | No |
| `staged/Helper/6/47/19/23/native` | Input helper | 612,181 | 509,003 | 0.83× | 668,365 | 579,079 | 0.87× | 6,997 | 2,144 | No |
| `staged/Sparse/6/47/19/23/construct` | Input helper | 301,583 | 332,433 | 1.10× | 357,931 | 403,361 | 1.13× | 7,176 | 4,704 | No |
| `staged/Sparse/6/47/19/23/finalize` | Input helper | 735,038 | 334,991 | 0.46× | 791,386 | 405,919 | 0.51× | 7,176 | 4,736 | No |
| `staged/Sparse/6/47/19/23/literal` | Input helper | 13,628 | 11,291 | 0.83× | 69,976 | 82,219 | 1.17× | 7,176 | 3,936 | No |
| `staged/Sparse/6/47/19/23/native` | Input helper | 609,905 | 510,875 | 0.84× | 666,253 | 581,803 | 0.87× | 7,176 | 2,144 | No |

</details>

<details>
<summary>Inverted condition (118 rows)</summary>

| Input | Form | V1 exec | Mul exec | Mul / V1 | V1 tx | Mul tx | Mul / V1 | Code bytes | Peak frame bytes | Above 3× |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `array_reduction/11/1/Both/false/false` | Inverted condition | 19,344 | 15,839 | 0.82× | 50,204 | 47,455 | 0.95× | 1,811 | 448 | No |
| `array_reduction/11/1/Both/true/true` | Inverted condition | 66,391 | 87,512 | 1.32× | 111,351 | 189,224 | 1.70× | 13,695 | 3,232 | No |
| `array_reduction/11/11/Both/false/false` | Inverted condition | 118,294 | 57,918 | 0.49× | 149,154 | 89,534 | 0.60× | 1,811 | 448 | No |
| `array_reduction/11/11/Both/true/true` | Inverted condition | 163,784 | 99,204 | 0.61× | 208,744 | 200,916 | 0.96× | 13,695 | 1,984 | No |
| `array_reduction/11/12/Both/false/false` | Inverted condition | 117,922 | 52,937 | 0.45× | 148,782 | 84,553 | 0.57× | 1,811 | 224 | No |
| `array_reduction/11/12/Both/true/true` | Inverted condition | 157,855 | 52,937 | 0.34× | 202,815 | 154,649 | 0.76× | 13,695 | 224 | No |
| `array_reduction/11/6/Both/false/false` | Inverted condition | 68,819 | 37,793 | 0.55× | 99,679 | 69,409 | 0.70× | 1,811 | 448 | No |
| `array_reduction/11/6/Both/true/true` | Inverted condition | 115,732 | 95,216 | 0.82× | 160,692 | 196,928 | 1.23× | 13,695 | 2,656 | No |
| `consecutive/step4/extrafalse/rotatefalse/6/62/17` | Inverted condition | 606,688 | 668,782 | 1.10× | 649,604 | 715,438 | 1.10× | 3,595 | 5,952 | No |
| `consecutive/step4/extratrue/rotatefalse/6/62/17` | Inverted condition | 620,367 | 682,498 | 1.10× | 663,739 | 729,306 | 1.10× | 3,638 | 6,688 | No |
| `consecutive/step6/extrafalse/rotatetrue/14/43/13` | Inverted condition | 1,288,199 | 1,341,940 | 1.04× | 1,331,115 | 1,391,124 | 1.05× | 4,010 | 9,632 | No |
| `consecutive/step6/extratrue/rotatetrue/14/43/13` | Inverted condition | 1,320,143 | 1,373,885 | 1.04× | 1,363,515 | 1,423,701 | 1.04× | 4,160 | 10,976 | No |
| `cyclic/6/6/15/false/false` | Inverted condition | 130,391 | 153,547 | 1.18× | 165,031 | 193,391 | 1.17× | 3,388 | 3,584 | No |
| `cyclic/8/6/19/true/true` | Inverted condition | 325,400 | 479,607 | 1.47× | 379,752 | 550,395 | 1.45× | 8,482 | 4,704 | No |
| `cyclic/8/7/17/false/true` | Inverted condition | 419,664 | 620,539 | 1.48× | 482,976 | 703,727 | 1.46× | 10,466 | 4,704 | No |
| `deferred/4/true/None/0000000000000000000000000000000000000000000000000000000000000001` | Inverted condition | 164,694 | 277,496 | 1.68× | 192,990 | 317,724 | 1.65× | 2,883 | 992 | No |
| `deferred/4/true/Some(0)/0000000000000000000000000000000000000000000000000000000000000001` | Inverted condition | 145,652 | 219,737 | 1.51× | 173,948 | 259,965 | 1.49× | 2,883 | 800 | No |
| `deferred/4/true/Some(2)/0000000000000000000000000000000000000000000000000000000000000001` | Inverted condition | 149,470 | 226,967 | 1.52× | 177,766 | 267,195 | 1.50× | 2,883 | 800 | No |
| `deferred/4/true/Some(4)/0000000000000000000000000000000000000000000000000000000000000001` | Inverted condition | 153,288 | 234,197 | 1.53× | 181,584 | 274,425 | 1.51× | 2,883 | 800 | No |
| `dispatch/0d08020d0f0c/6/31/13` | Inverted condition | 38,910 | 48,451 | 1.25× | 78,486 | 82,959 | 1.06× | 1,808 | 672 | No |
| `dispatch/0d08020d0f0c/6/31/2` | Inverted condition | 47,387 | 56,931 | 1.20× | 86,963 | 91,439 | 1.05× | 1,808 | 672 | No |
| `dispatch/0d08020d0f0c/6/31/27` | Inverted condition | 64,320 | 73,901 | 1.15× | 103,896 | 108,409 | 1.04× | 1,808 | 576 | No |
| `dispatch/0d08020d0f0c/6/31/8` | Inverted condition | 55,876 | 65,457 | 1.17× | 95,452 | 99,965 | 1.05× | 1,808 | 672 | No |
| `growth/Rows/12/5/3/29/local` | Inverted condition | 9,372 | 8,590 | 0.92× | 32,560 | 31,626 | 0.97× | 185 | 768 | No |
| `growth/Stream/21/6/1/51/reply-37-true` | Inverted condition | 617,914 | 827,532 | 1.34× | 662,382 | 880,700 | 1.33× | 4,774 | 3,648 | No |
| `growth/TwoSnapshots/19/7/4/47/local` | Inverted condition | 486,482 | 531,814 | 1.09× | 531,926 | 581,446 | 1.09× | 4,286 | 2,624 | No |
| `opaque/List/false/edit` | Inverted condition | 503,987 | 442,834 | 0.88× | 549,851 | 489,422 | 0.89× | 4,033 | 4,032 | No |
| `opaque/List/false/encode` | Inverted condition | 454,154 | 398,530 | 0.88× | 495,974 | 441,010 | 0.89× | 3,407 | 3,936 | No |
| `opaque/List/false/iterate` | Inverted condition | 490,045 | 431,753 | 0.88× | 532,385 | 473,037 | 0.89× | 3,174 | 2,048 | No |
| `opaque/List/false/memo` | Inverted condition | 505,701 | 437,515 | 0.87× | 551,769 | 483,811 | 0.88× | 3,993 | 2,432 | No |
| `opaque/List/false/two_reads` | Inverted condition | 498,482 | 431,904 | 0.87× | 543,842 | 476,908 | 0.88× | 3,762 | 2,240 | No |
| `opaque/List/true/edit` | Inverted condition | 128,166 | 44,472 | 0.35× | 173,702 | 77,108 | 0.44× | 1,706 | 3,360 | No |
| `opaque/List/true/encode` | Inverted condition | 112,282 | 4,970 | 0.04× | 152,690 | 33,914 | 0.22× | 1,113 | 3,168 | No |
| `opaque/List/true/iterate` | Inverted condition | 132,766 | 4,940 | 0.04× | 174,402 | 34,048 | 0.20× | 1,150 | 1,440 | No |
| `opaque/List/true/memo` | Inverted condition | 121,061 | 54,215 | 0.45× | 163,801 | 87,431 | 0.53× | 1,768 | 1,728 | No |
| `opaque/List/true/two_reads` | Inverted condition | 123,216 | 51,238 | 0.42× | 166,136 | 84,042 | 0.51× | 1,726 | 1,696 | No |
| `packing/tails2/id0/nestedtrue/separatefalse/remotefalse/Hash/6/47/22` | Inverted condition | 965,683 | 1,729,797 | 1.79× | 1,013,591 | 1,793,177 | 1.77× | 6,211 | 3,808 | No |
| `packing/tails2/id0/nestedtrue/separatefalse/remotefalse/Return/6/47/22` | Inverted condition | 974,710 | 1,716,762 | 1.76× | 1,023,526 | 1,779,330 | 1.74× | 6,103 | 8,160 | No |
| `packing/tails2/id0/nestedtrue/separatefalse/remotefalse/Snapshot/6/47/22` | Inverted condition | 1,993,756 | 1,945,368 | 0.98× | 2,045,408 | 2,031,876 | 0.99× | 9,551 | 15,136 | No |
| `packing/tails3/id2/nestedfalse/separatetrue/remotefalse/Hash/6/47/22` | Inverted condition | 1,253,195 | 1,248,494 | 1.00× | 1,309,147 | 1,311,778 | 1.00× | 5,749 | 4,480 | No |
| `packing/tails3/id2/nestedfalse/separatetrue/remotefalse/Return/6/47/22` | Inverted condition | 1,262,366 | 1,235,364 | 0.98× | 1,319,098 | 1,297,964 | 0.98× | 5,641 | 9,600 | No |
| `packing/tails3/id2/nestedfalse/separatetrue/remotefalse/Snapshot/6/47/22` | Inverted condition | 2,569,080 | 1,489,908 | 0.58× | 2,628,648 | 1,579,224 | 0.60× | 9,562 | 17,888 | No |
| `packing/tails4/id2/nestedtrue/separatetrue/remotefalse/Hash/6/47/22` | Inverted condition | 1,674,789 | 2,760,520 | 1.65× | 1,736,853 | 2,843,232 | 1.64× | 8,732 | 5,504 | No |
| `packing/tails4/id2/nestedtrue/separatetrue/remotefalse/Return/6/47/22` | Inverted condition | 1,684,331 | 2,748,006 | 1.63× | 1,747,303 | 2,830,034 | 1.62× | 8,624 | 12,544 | No |
| `packing/tails4/id2/nestedtrue/separatetrue/remotefalse/Snapshot/6/47/22` | Inverted condition | 3,413,208 | 3,029,121 | 0.89× | 3,478,888 | 3,139,873 | 0.90× | 12,794 | 23,712 | No |
| `projection/FixedGroups/false/edit` | Inverted condition | 675,322 | 603,293 | 0.89× | 726,546 | 666,789 | 0.92× | 6,535 | 4,320 | No |
| `projection/FixedGroups/false/encode` | Inverted condition | 612,540 | 527,933 | 0.86× | 658,900 | 584,097 | 0.89× | 5,391 | 4,096 | No |
| `projection/FixedGroups/false/iterate` | Inverted condition | 687,288 | 583,284 | 0.85× | 735,680 | 641,400 | 0.87× | 5,627 | 2,304 | No |
| `projection/FixedGroups/false/memo` | Inverted condition | 677,019 | 597,957 | 0.88× | 728,319 | 661,161 | 0.91× | 6,495 | 2,656 | No |
| `projection/FixedGroups/false/two_reads` | Inverted condition | 669,801 | 592,346 | 0.88× | 720,393 | 654,258 | 0.91× | 6,264 | 2,464 | No |
| `projection/FixedGroups/true/edit` | Inverted condition | 146,543 | 44,500 | 0.30× | 193,823 | 76,916 | 0.40× | 1,738 | 3,456 | No |
| `projection/FixedGroups/true/encode` | Inverted condition | 130,659 | 4,998 | 0.04× | 172,903 | 33,698 | 0.19× | 1,145 | 3,264 | No |
| `projection/FixedGroups/true/iterate` | Inverted condition | 151,127 | 4,953 | 0.03× | 194,611 | 33,817 | 0.17× | 1,182 | 1,472 | No |
| `projection/FixedGroups/true/memo` | Inverted condition | 139,422 | 54,227 | 0.39× | 183,870 | 87,223 | 0.47× | 1,800 | 1,760 | No |
| `projection/FixedGroups/true/two_reads` | Inverted condition | 141,577 | 51,250 | 0.36× | 186,345 | 83,834 | 0.45× | 1,758 | 1,728 | No |
| `projection/FixedRows/false/edit` | Inverted condition | 397,677 | 389,433 | 0.98× | 448,289 | 442,553 | 0.99× | 4,991 | 3,072 | No |
| `projection/FixedRows/false/encode` | Inverted condition | 347,840 | 329,421 | 0.95× | 394,200 | 376,797 | 0.96× | 4,083 | 2,912 | No |
| `projection/FixedRows/false/iterate` | Inverted condition | 383,666 | 355,692 | 0.93× | 432,058 | 403,932 | 0.93× | 4,187 | 1,888 | No |
| `projection/FixedRows/false/memo` | Inverted condition | 406,028 | 384,274 | 0.95× | 457,328 | 437,218 | 0.96× | 4,951 | 2,112 | No |
| `projection/FixedRows/false/two_reads` | Inverted condition | 392,348 | 378,679 | 0.97× | 442,328 | 430,331 | 0.97× | 4,720 | 1,984 | No |
| `projection/FixedRows/true/edit` | Inverted condition | 88,720 | 44,164 | 0.50× | 124,688 | 74,216 | 0.60× | 1,354 | 2,304 | No |
| `projection/FixedRows/true/encode` | Inverted condition | 72,836 | 4,662 | 0.06× | 106,276 | 31,034 | 0.29× | 761 | 2,112 | No |
| `projection/FixedRows/true/iterate` | Inverted condition | 83,237 | 4,807 | 0.06× | 117,349 | 31,331 | 0.27× | 798 | 1,088 | No |
| `projection/FixedRows/true/memo` | Inverted condition | 81,770 | 54,066 | 0.66× | 116,422 | 84,722 | 0.73× | 1,416 | 1,312 | No |
| `projection/FixedRows/true/two_reads` | Inverted condition | 83,943 | 51,104 | 0.61× | 118,667 | 81,336 | 0.69× | 1,374 | 1,344 | No |
| `projection/Groups/false/edit` | Inverted condition | 689,963 | 604,013 | 0.88× | 742,435 | 667,509 | 0.90× | 6,541 | 4,800 | No |
| `projection/Groups/false/encode` | Inverted condition | 633,658 | 528,652 | 0.83× | 681,878 | 584,828 | 0.86× | 5,397 | 4,576 | No |
| `projection/Groups/false/iterate` | Inverted condition | 708,325 | 583,922 | 0.82× | 758,577 | 642,178 | 0.85× | 5,633 | 2,464 | No |
| `projection/Groups/false/memo` | Inverted condition | 698,087 | 598,627 | 0.86× | 751,247 | 661,971 | 0.88× | 6,501 | 2,944 | No |
| `projection/Groups/false/two_reads` | Inverted condition | 684,361 | 592,985 | 0.87× | 736,201 | 654,909 | 0.89× | 6,270 | 2,624 | No |
| `projection/Groups/true/edit` | Inverted condition | 150,677 | 44,642 | 0.30× | 200,721 | 79,258 | 0.39× | 1,898 | 3,936 | No |
| `projection/Groups/true/encode` | Inverted condition | 134,793 | 5,139 | 0.04× | 179,673 | 36,051 | 0.20× | 1,305 | 3,744 | No |
| `projection/Groups/true/iterate` | Inverted condition | 155,181 | 5,014 | 0.03× | 201,301 | 36,090 | 0.18× | 1,342 | 1,632 | No |
| `projection/Groups/true/memo` | Inverted condition | 143,556 | 54,320 | 0.38× | 190,768 | 89,540 | 0.47× | 1,960 | 2,048 | No |
| `projection/Groups/true/two_reads` | Inverted condition | 145,631 | 51,311 | 0.35× | 193,035 | 86,107 | 0.45× | 1,918 | 1,888 | No |
| `projection/broken/FixedGroups/0/two_reads` | Inverted condition | 544,460 | 432,842 | 0.79× | 595,052 | 494,754 | 0.83× | 6,264 | 2,240 | No |
| `projection/broken/FixedGroups/3/two_reads` | Inverted condition | 568,281 | 458,174 | 0.81× | 618,873 | 520,086 | 0.84× | 6,264 | 2,240 | No |
| `projection/broken/FixedGroups/4/two_reads` | Inverted condition | 522,032 | 453,361 | 0.87× | 572,624 | 515,273 | 0.90× | 6,264 | 2,240 | No |
| `projection/broken/FixedRows/0/two_reads` | Inverted condition | 273,484 | 230,517 | 0.84× | 323,464 | 282,169 | 0.87× | 4,720 | 1,760 | No |
| `projection/broken/FixedRows/3/two_reads` | Inverted condition | 297,305 | 259,842 | 0.87× | 347,285 | 311,494 | 0.90× | 4,720 | 1,760 | No |
| `projection/broken/FixedRows/4/two_reads` | Inverted condition | 251,056 | 255,029 | 1.02× | 301,036 | 306,681 | 1.02× | 4,720 | 1,760 | No |
| `projection/broken/Groups/0/two_reads` | Inverted condition | 565,497 | 429,487 | 0.76× | 617,337 | 491,411 | 0.80× | 6,270 | 2,400 | No |
| `projection/broken/Groups/3/two_reads` | Inverted condition | 589,318 | 458,812 | 0.78× | 641,158 | 520,736 | 0.81× | 6,270 | 2,400 | No |
| `projection/broken/Groups/4/two_reads` | Inverted condition | 543,069 | 453,999 | 0.84× | 594,909 | 515,923 | 0.87× | 6,270 | 2,400 | No |
| `projection/broken/List/0/two_reads` | Inverted condition | 404,122 | 126,785 | 0.31× | 449,482 | 171,789 | 0.38× | 3,762 | 2,016 | No |
| `projection/broken/List/3/two_reads` | Inverted condition | 427,943 | 60,919 | 0.14× | 473,303 | 105,923 | 0.22× | 3,762 | 1,952 | No |
| `projection/broken/List/4/two_reads` | Inverted condition | 381,694 | 122,696 | 0.32× | 427,054 | 167,700 | 0.39× | 3,762 | 2,016 | No |
| `ragged/table12/step7/reorderedfalse/remotetrue/shortfalse/Hash/16/8` | Inverted condition | 1,730,564 | 2,163,193 | 1.25× | 1,774,120 | 2,219,837 | 1.25× | 5,777 | 5,248 | No |
| `ragged/table12/step7/reorderedtrue/remotefalse/shortfalse/Return/16/8` | Inverted condition | 1,723,731 | 1,135,441 | 0.66× | 1,769,715 | 1,197,769 | 0.68× | 6,372 | 11,648 | No |
| `ragged/table9/step5/reorderedfalse/remotetrue/shortfalse/Return/14/19` | Inverted condition | 1,535,571 | 1,900,106 | 1.24× | 1,579,835 | 1,955,214 | 1.24× | 5,477 | 9,440 | No |
| `ragged/table9/step5/reorderedtrue/remotefalse/shortfalse/Hash/14/19` | Inverted condition | 1,510,359 | 1,022,468 | 0.68× | 1,554,199 | 1,081,132 | 0.70× | 5,839 | 5,216 | No |
| `recursion/mutual/12/41` | Inverted condition | 152,806 | 136,810 | 0.90× | 175,430 | 161,850 | 0.92× | 662 | 608 | No |
| `recursion/mutual/2/41` | Inverted condition | 31,446 | 33,530 | 1.07× | 54,070 | 58,570 | 1.08× | 662 | 608 | No |
| `recursion/mutual/23/41` | Inverted condition | 286,302 | 250,418 | 0.87× | 308,926 | 275,458 | 0.89× | 662 | 608 | No |
| `recursion/unwind/12/43` | Inverted condition | 174,754 | 234,143 | 1.34× | 197,542 | 258,891 | 1.31× | 597 | 672 | No |
| `recursion/unwind/2/43` | Inverted condition | 35,104 | 52,573 | 1.50× | 57,892 | 77,321 | 1.34× | 597 | 672 | No |
| `recursion/unwind/23/43` | Inverted condition | 328,369 | 433,870 | 1.32× | 351,157 | 458,618 | 1.31× | 597 | 672 | No |
| `reduction/helper/2/12/83` | Inverted condition | 31,618 | 81,052 | 2.56× | 55,554 | 110,376 | 1.99× | 1,315 | 800 | No |
| `reduction/helper/2/2/83` | Inverted condition | 31,618 | 81,052 | 2.56× | 55,554 | 110,376 | 1.99× | 1,315 | 800 | No |
| `reduction/helper/2/23/83` | Inverted condition | 31,618 | 81,052 | 2.56× | 55,554 | 110,376 | 1.99× | 1,315 | 800 | No |
| `reduction/reverse/3/12/91` | Inverted condition | 34,182 | 93,050 | 2.72× | 58,294 | 123,330 | 2.12× | 1,466 | 832 | No |
| `reduction/reverse/3/2/91` | Inverted condition | 34,182 | 93,050 | 2.72× | 58,294 | 123,330 | 2.12× | 1,466 | 832 | No |
| `reduction/reverse/3/23/91` | Inverted condition | 34,182 | 93,050 | 2.72× | 58,294 | 123,330 | 2.12× | 1,466 | 832 | No |
| `scratch/Digest/4/16/9/62/56` | Inverted condition | 51,546 | 76,034 | 1.48× | 85,430 | 111,990 | 1.31× | 1,468 | 640 | No |
| `scratch/Reordered/6/14/13/48/55` | Inverted condition | 443,762 | 365,785 | 0.82× | 507,778 | 422,773 | 0.83× | 4,762 | 5,056 | No |
| `scratch/WithCopy/4/15/10/17/54` | Inverted condition | 334,506 | 275,121 | 0.82× | 388,234 | 323,489 | 0.83× | 3,640 | 2,944 | No |
| `staged/EarlyExit/6/47/19/23/construct` | Inverted condition | 299,853 | 322,604 | 1.08× | 356,037 | 392,680 | 1.10× | 6,997 | 4,704 | No |
| `staged/EarlyExit/6/47/19/23/finalize` | Inverted condition | 733,308 | 325,162 | 0.44× | 789,492 | 395,238 | 0.50× | 6,997 | 4,736 | No |
| `staged/EarlyExit/6/47/19/23/literal` | Inverted condition | 11,898 | 7,248 | 0.61× | 68,082 | 77,324 | 1.14× | 6,997 | 3,936 | No |
| `staged/EarlyExit/6/47/19/23/native` | Inverted condition | 608,175 | 509,003 | 0.84× | 664,359 | 579,079 | 0.87× | 6,997 | 2,144 | No |
| `staged/Helper/6/47/19/23/construct` | Inverted condition | 299,853 | 322,604 | 1.08× | 356,037 | 392,680 | 1.10× | 6,997 | 4,704 | No |
| `staged/Helper/6/47/19/23/finalize` | Inverted condition | 729,302 | 325,162 | 0.45× | 785,486 | 395,238 | 0.50× | 6,997 | 4,736 | No |
| `staged/Helper/6/47/19/23/literal` | Inverted condition | 11,898 | 7,248 | 0.61× | 68,082 | 77,324 | 1.14× | 6,997 | 3,936 | No |
| `staged/Helper/6/47/19/23/native` | Inverted condition | 612,181 | 509,003 | 0.83× | 668,365 | 579,079 | 0.87× | 6,997 | 2,144 | No |
| `staged/Sparse/6/47/19/23/construct` | Inverted condition | 301,583 | 332,433 | 1.10× | 357,931 | 403,361 | 1.13× | 7,176 | 4,704 | No |
| `staged/Sparse/6/47/19/23/finalize` | Inverted condition | 735,038 | 334,991 | 0.46× | 791,386 | 405,919 | 0.51× | 7,176 | 4,736 | No |
| `staged/Sparse/6/47/19/23/literal` | Inverted condition | 13,628 | 11,291 | 0.83× | 69,976 | 82,219 | 1.17× | 7,176 | 3,936 | No |
| `staged/Sparse/6/47/19/23/native` | Inverted condition | 609,905 | 510,875 | 0.84× | 666,253 | 581,803 | 0.87× | 7,176 | 2,144 | No |

</details>

<details>
<summary>Regrouped data flow (35 rows)</summary>

| Input | Form | V1 exec | Mul exec | Mul / V1 | V1 tx | Mul tx | Mul / V1 | Code bytes | Peak frame bytes | Above 3× |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `array_reduction/11/1/Both/false/false` | Regrouped data flow | 19,344 | 15,839 | 0.82× | 50,204 | 47,455 | 0.95× | 1,811 | 448 | No |
| `array_reduction/11/1/Both/true/true` | Regrouped data flow | 66,391 | 87,512 | 1.32× | 111,351 | 189,224 | 1.70× | 13,695 | 3,232 | No |
| `array_reduction/11/11/Both/false/false` | Regrouped data flow | 118,294 | 57,918 | 0.49× | 149,154 | 89,534 | 0.60× | 1,811 | 448 | No |
| `array_reduction/11/11/Both/true/true` | Regrouped data flow | 163,784 | 99,204 | 0.61× | 208,744 | 200,916 | 0.96× | 13,695 | 1,984 | No |
| `array_reduction/11/12/Both/false/false` | Regrouped data flow | 117,922 | 52,937 | 0.45× | 148,782 | 84,553 | 0.57× | 1,811 | 224 | No |
| `array_reduction/11/12/Both/true/true` | Regrouped data flow | 157,855 | 52,937 | 0.34× | 202,815 | 154,649 | 0.76× | 13,695 | 224 | No |
| `array_reduction/11/6/Both/false/false` | Regrouped data flow | 68,819 | 37,793 | 0.55× | 99,679 | 69,409 | 0.70× | 1,811 | 448 | No |
| `array_reduction/11/6/Both/true/true` | Regrouped data flow | 115,732 | 95,216 | 0.82× | 160,692 | 196,928 | 1.23× | 13,695 | 2,656 | No |
| `projection/FixedGroups/false/edit` | Regrouped data flow | 675,322 | 603,293 | 0.89× | 726,546 | 666,789 | 0.92× | 6,535 | 4,320 | No |
| `projection/FixedGroups/false/two_reads` | Regrouped data flow | 669,801 | 592,346 | 0.88× | 720,393 | 654,258 | 0.91× | 6,264 | 2,464 | No |
| `projection/FixedGroups/true/edit` | Regrouped data flow | 146,543 | 44,500 | 0.30× | 193,823 | 76,916 | 0.40× | 1,738 | 3,456 | No |
| `projection/FixedGroups/true/two_reads` | Regrouped data flow | 141,577 | 51,250 | 0.36× | 186,345 | 83,834 | 0.45× | 1,758 | 1,728 | No |
| `projection/FixedRows/false/edit` | Regrouped data flow | 397,677 | 389,433 | 0.98× | 448,289 | 442,553 | 0.99× | 4,991 | 3,072 | No |
| `projection/FixedRows/false/two_reads` | Regrouped data flow | 392,348 | 378,679 | 0.97× | 442,328 | 430,331 | 0.97× | 4,720 | 1,984 | No |
| `projection/FixedRows/true/edit` | Regrouped data flow | 88,720 | 44,164 | 0.50× | 124,688 | 74,216 | 0.60× | 1,354 | 2,304 | No |
| `projection/FixedRows/true/two_reads` | Regrouped data flow | 83,943 | 51,104 | 0.61× | 118,667 | 81,336 | 0.69× | 1,374 | 1,344 | No |
| `projection/Groups/false/edit` | Regrouped data flow | 689,963 | 604,013 | 0.88× | 742,435 | 667,509 | 0.90× | 6,541 | 4,800 | No |
| `projection/Groups/false/two_reads` | Regrouped data flow | 684,361 | 592,985 | 0.87× | 736,201 | 654,909 | 0.89× | 6,270 | 2,624 | No |
| `projection/Groups/true/edit` | Regrouped data flow | 150,677 | 44,642 | 0.30× | 200,721 | 79,258 | 0.39× | 1,898 | 3,936 | No |
| `projection/Groups/true/two_reads` | Regrouped data flow | 145,631 | 51,311 | 0.35× | 193,035 | 86,107 | 0.45× | 1,918 | 1,888 | No |
| `projection/broken/FixedGroups/0/two_reads` | Regrouped data flow | 544,460 | 432,842 | 0.79× | 595,052 | 494,754 | 0.83× | 6,264 | 2,240 | No |
| `projection/broken/FixedGroups/3/two_reads` | Regrouped data flow | 568,281 | 458,174 | 0.81× | 618,873 | 520,086 | 0.84× | 6,264 | 2,240 | No |
| `projection/broken/FixedGroups/4/two_reads` | Regrouped data flow | 522,032 | 453,361 | 0.87× | 572,624 | 515,273 | 0.90× | 6,264 | 2,240 | No |
| `projection/broken/FixedRows/0/two_reads` | Regrouped data flow | 273,484 | 230,517 | 0.84× | 323,464 | 282,169 | 0.87× | 4,720 | 1,760 | No |
| `projection/broken/FixedRows/3/two_reads` | Regrouped data flow | 297,305 | 259,842 | 0.87× | 347,285 | 311,494 | 0.90× | 4,720 | 1,760 | No |
| `projection/broken/FixedRows/4/two_reads` | Regrouped data flow | 251,056 | 255,029 | 1.02× | 301,036 | 306,681 | 1.02× | 4,720 | 1,760 | No |
| `projection/broken/Groups/0/two_reads` | Regrouped data flow | 565,497 | 429,487 | 0.76× | 617,337 | 491,411 | 0.80× | 6,270 | 2,400 | No |
| `projection/broken/Groups/3/two_reads` | Regrouped data flow | 589,318 | 458,812 | 0.78× | 641,158 | 520,736 | 0.81× | 6,270 | 2,400 | No |
| `projection/broken/Groups/4/two_reads` | Regrouped data flow | 543,069 | 453,999 | 0.84× | 594,909 | 515,923 | 0.87× | 6,270 | 2,400 | No |
| `recursion/mutual/12/41` | Regrouped data flow | 152,806 | 216,143 | 1.41× | 175,430 | 242,455 | 1.38× | 860 | 704 | No |
| `recursion/mutual/2/41` | Regrouped data flow | 31,446 | 47,553 | 1.51× | 54,070 | 73,865 | 1.37× | 860 | 704 | No |
| `recursion/mutual/23/41` | Regrouped data flow | 286,302 | 401,592 | 1.40× | 308,926 | 427,904 | 1.39× | 860 | 704 | No |
| `recursion/unwind/12/43` | Regrouped data flow | 174,754 | 234,571 | 1.34× | 197,542 | 259,331 | 1.31× | 602 | 672 | No |
| `recursion/unwind/2/43` | Regrouped data flow | 35,104 | 53,001 | 1.51× | 57,892 | 77,761 | 1.34× | 602 | 672 | No |
| `recursion/unwind/23/43` | Regrouped data flow | 328,369 | 434,298 | 1.32× | 351,157 | 459,058 | 1.31× | 602 | 672 | No |

</details>

<details>
<summary>Named condition (118 rows)</summary>

| Input | Form | V1 exec | Mul exec | Mul / V1 | V1 tx | Mul tx | Mul / V1 | Code bytes | Peak frame bytes | Above 3× |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `array_reduction/11/1/Both/false/false` | Named condition | 19,344 | 15,839 | 0.82× | 50,204 | 47,455 | 0.95× | 1,811 | 448 | No |
| `array_reduction/11/1/Both/true/true` | Named condition | 66,391 | 87,512 | 1.32× | 111,351 | 189,224 | 1.70× | 13,695 | 3,232 | No |
| `array_reduction/11/11/Both/false/false` | Named condition | 118,294 | 57,918 | 0.49× | 149,154 | 89,534 | 0.60× | 1,811 | 448 | No |
| `array_reduction/11/11/Both/true/true` | Named condition | 163,784 | 99,204 | 0.61× | 208,744 | 200,916 | 0.96× | 13,695 | 1,984 | No |
| `array_reduction/11/12/Both/false/false` | Named condition | 117,922 | 52,937 | 0.45× | 148,782 | 84,553 | 0.57× | 1,811 | 224 | No |
| `array_reduction/11/12/Both/true/true` | Named condition | 157,855 | 52,937 | 0.34× | 202,815 | 154,649 | 0.76× | 13,695 | 224 | No |
| `array_reduction/11/6/Both/false/false` | Named condition | 68,819 | 37,793 | 0.55× | 99,679 | 69,409 | 0.70× | 1,811 | 448 | No |
| `array_reduction/11/6/Both/true/true` | Named condition | 115,732 | 95,216 | 0.82× | 160,692 | 196,928 | 1.23× | 13,695 | 2,656 | No |
| `consecutive/step4/extrafalse/rotatefalse/6/62/17` | Named condition | 606,688 | 668,782 | 1.10× | 649,604 | 715,438 | 1.10× | 3,595 | 5,952 | No |
| `consecutive/step4/extratrue/rotatefalse/6/62/17` | Named condition | 620,367 | 682,498 | 1.10× | 663,739 | 729,306 | 1.10× | 3,638 | 6,688 | No |
| `consecutive/step6/extrafalse/rotatetrue/14/43/13` | Named condition | 1,288,199 | 1,341,940 | 1.04× | 1,331,115 | 1,391,124 | 1.05× | 4,010 | 9,632 | No |
| `consecutive/step6/extratrue/rotatetrue/14/43/13` | Named condition | 1,320,143 | 1,373,885 | 1.04× | 1,363,515 | 1,423,701 | 1.04× | 4,160 | 10,976 | No |
| `cyclic/6/6/15/false/false` | Named condition | 130,391 | 153,547 | 1.18× | 165,031 | 193,391 | 1.17× | 3,388 | 3,584 | No |
| `cyclic/8/6/19/true/true` | Named condition | 325,400 | 479,607 | 1.47× | 379,752 | 550,395 | 1.45× | 8,482 | 4,704 | No |
| `cyclic/8/7/17/false/true` | Named condition | 419,664 | 620,539 | 1.48× | 482,976 | 703,727 | 1.46× | 10,466 | 4,704 | No |
| `deferred/4/true/None/0000000000000000000000000000000000000000000000000000000000000001` | Named condition | 164,694 | 277,496 | 1.68× | 192,990 | 317,724 | 1.65× | 2,883 | 992 | No |
| `deferred/4/true/Some(0)/0000000000000000000000000000000000000000000000000000000000000001` | Named condition | 145,652 | 219,737 | 1.51× | 173,948 | 259,965 | 1.49× | 2,883 | 800 | No |
| `deferred/4/true/Some(2)/0000000000000000000000000000000000000000000000000000000000000001` | Named condition | 149,470 | 226,967 | 1.52× | 177,766 | 267,195 | 1.50× | 2,883 | 800 | No |
| `deferred/4/true/Some(4)/0000000000000000000000000000000000000000000000000000000000000001` | Named condition | 153,288 | 234,197 | 1.53× | 181,584 | 274,425 | 1.51× | 2,883 | 800 | No |
| `dispatch/0d08020d0f0c/6/31/13` | Named condition | 38,910 | 48,451 | 1.25× | 78,486 | 82,959 | 1.06× | 1,808 | 672 | No |
| `dispatch/0d08020d0f0c/6/31/2` | Named condition | 47,387 | 56,931 | 1.20× | 86,963 | 91,439 | 1.05× | 1,808 | 672 | No |
| `dispatch/0d08020d0f0c/6/31/27` | Named condition | 64,320 | 73,901 | 1.15× | 103,896 | 108,409 | 1.04× | 1,808 | 576 | No |
| `dispatch/0d08020d0f0c/6/31/8` | Named condition | 55,876 | 65,457 | 1.17× | 95,452 | 99,965 | 1.05× | 1,808 | 672 | No |
| `growth/Rows/12/5/3/29/local` | Named condition | 9,372 | 8,590 | 0.92× | 32,560 | 31,626 | 0.97× | 185 | 768 | No |
| `growth/Stream/21/6/1/51/reply-37-true` | Named condition | 617,914 | 827,532 | 1.34× | 662,382 | 880,700 | 1.33× | 4,774 | 3,648 | No |
| `growth/TwoSnapshots/19/7/4/47/local` | Named condition | 486,482 | 531,814 | 1.09× | 531,926 | 581,446 | 1.09× | 4,286 | 2,624 | No |
| `opaque/List/false/edit` | Named condition | 503,987 | 442,834 | 0.88× | 549,851 | 489,422 | 0.89× | 4,033 | 4,032 | No |
| `opaque/List/false/encode` | Named condition | 454,154 | 398,530 | 0.88× | 495,974 | 441,010 | 0.89× | 3,407 | 3,936 | No |
| `opaque/List/false/iterate` | Named condition | 490,045 | 431,753 | 0.88× | 532,385 | 473,037 | 0.89× | 3,174 | 2,048 | No |
| `opaque/List/false/memo` | Named condition | 505,701 | 437,515 | 0.87× | 551,769 | 483,811 | 0.88× | 3,993 | 2,432 | No |
| `opaque/List/false/two_reads` | Named condition | 498,482 | 431,904 | 0.87× | 543,842 | 476,908 | 0.88× | 3,762 | 2,240 | No |
| `opaque/List/true/edit` | Named condition | 128,166 | 44,472 | 0.35× | 173,702 | 77,108 | 0.44× | 1,706 | 3,360 | No |
| `opaque/List/true/encode` | Named condition | 112,282 | 4,970 | 0.04× | 152,690 | 33,914 | 0.22× | 1,113 | 3,168 | No |
| `opaque/List/true/iterate` | Named condition | 132,766 | 4,940 | 0.04× | 174,402 | 34,048 | 0.20× | 1,150 | 1,440 | No |
| `opaque/List/true/memo` | Named condition | 121,061 | 54,215 | 0.45× | 163,801 | 87,431 | 0.53× | 1,768 | 1,728 | No |
| `opaque/List/true/two_reads` | Named condition | 123,216 | 51,238 | 0.42× | 166,136 | 84,042 | 0.51× | 1,726 | 1,696 | No |
| `packing/tails2/id0/nestedtrue/separatefalse/remotefalse/Hash/6/47/22` | Named condition | 965,683 | 1,729,797 | 1.79× | 1,013,591 | 1,793,177 | 1.77× | 6,211 | 3,808 | No |
| `packing/tails2/id0/nestedtrue/separatefalse/remotefalse/Return/6/47/22` | Named condition | 974,710 | 1,716,762 | 1.76× | 1,023,526 | 1,779,330 | 1.74× | 6,103 | 8,160 | No |
| `packing/tails2/id0/nestedtrue/separatefalse/remotefalse/Snapshot/6/47/22` | Named condition | 1,993,756 | 1,945,368 | 0.98× | 2,045,408 | 2,031,876 | 0.99× | 9,551 | 15,136 | No |
| `packing/tails3/id2/nestedfalse/separatetrue/remotefalse/Hash/6/47/22` | Named condition | 1,253,195 | 1,248,494 | 1.00× | 1,309,147 | 1,311,778 | 1.00× | 5,749 | 4,480 | No |
| `packing/tails3/id2/nestedfalse/separatetrue/remotefalse/Return/6/47/22` | Named condition | 1,262,366 | 1,235,364 | 0.98× | 1,319,098 | 1,297,964 | 0.98× | 5,641 | 9,600 | No |
| `packing/tails3/id2/nestedfalse/separatetrue/remotefalse/Snapshot/6/47/22` | Named condition | 2,569,080 | 1,489,908 | 0.58× | 2,628,648 | 1,579,224 | 0.60× | 9,562 | 17,888 | No |
| `packing/tails4/id2/nestedtrue/separatetrue/remotefalse/Hash/6/47/22` | Named condition | 1,674,789 | 2,760,520 | 1.65× | 1,736,853 | 2,843,232 | 1.64× | 8,732 | 5,504 | No |
| `packing/tails4/id2/nestedtrue/separatetrue/remotefalse/Return/6/47/22` | Named condition | 1,684,331 | 2,748,006 | 1.63× | 1,747,303 | 2,830,034 | 1.62× | 8,624 | 12,544 | No |
| `packing/tails4/id2/nestedtrue/separatetrue/remotefalse/Snapshot/6/47/22` | Named condition | 3,413,208 | 3,029,121 | 0.89× | 3,478,888 | 3,139,873 | 0.90× | 12,794 | 23,712 | No |
| `projection/FixedGroups/false/edit` | Named condition | 675,322 | 603,293 | 0.89× | 726,546 | 666,789 | 0.92× | 6,535 | 4,320 | No |
| `projection/FixedGroups/false/encode` | Named condition | 612,540 | 527,933 | 0.86× | 658,900 | 584,097 | 0.89× | 5,391 | 4,096 | No |
| `projection/FixedGroups/false/iterate` | Named condition | 687,288 | 583,284 | 0.85× | 735,680 | 641,400 | 0.87× | 5,627 | 2,304 | No |
| `projection/FixedGroups/false/memo` | Named condition | 677,019 | 597,957 | 0.88× | 728,319 | 661,161 | 0.91× | 6,495 | 2,656 | No |
| `projection/FixedGroups/false/two_reads` | Named condition | 669,801 | 592,346 | 0.88× | 720,393 | 654,258 | 0.91× | 6,264 | 2,464 | No |
| `projection/FixedGroups/true/edit` | Named condition | 146,543 | 44,500 | 0.30× | 193,823 | 76,916 | 0.40× | 1,738 | 3,456 | No |
| `projection/FixedGroups/true/encode` | Named condition | 130,659 | 4,998 | 0.04× | 172,903 | 33,698 | 0.19× | 1,145 | 3,264 | No |
| `projection/FixedGroups/true/iterate` | Named condition | 151,127 | 4,953 | 0.03× | 194,611 | 33,817 | 0.17× | 1,182 | 1,472 | No |
| `projection/FixedGroups/true/memo` | Named condition | 139,422 | 54,227 | 0.39× | 183,870 | 87,223 | 0.47× | 1,800 | 1,760 | No |
| `projection/FixedGroups/true/two_reads` | Named condition | 141,577 | 51,250 | 0.36× | 186,345 | 83,834 | 0.45× | 1,758 | 1,728 | No |
| `projection/FixedRows/false/edit` | Named condition | 397,677 | 389,433 | 0.98× | 448,289 | 442,553 | 0.99× | 4,991 | 3,072 | No |
| `projection/FixedRows/false/encode` | Named condition | 347,840 | 329,421 | 0.95× | 394,200 | 376,797 | 0.96× | 4,083 | 2,912 | No |
| `projection/FixedRows/false/iterate` | Named condition | 383,666 | 355,692 | 0.93× | 432,058 | 403,932 | 0.93× | 4,187 | 1,888 | No |
| `projection/FixedRows/false/memo` | Named condition | 406,028 | 384,274 | 0.95× | 457,328 | 437,218 | 0.96× | 4,951 | 2,112 | No |
| `projection/FixedRows/false/two_reads` | Named condition | 392,348 | 378,679 | 0.97× | 442,328 | 430,331 | 0.97× | 4,720 | 1,984 | No |
| `projection/FixedRows/true/edit` | Named condition | 88,720 | 44,164 | 0.50× | 124,688 | 74,216 | 0.60× | 1,354 | 2,304 | No |
| `projection/FixedRows/true/encode` | Named condition | 72,836 | 4,662 | 0.06× | 106,276 | 31,034 | 0.29× | 761 | 2,112 | No |
| `projection/FixedRows/true/iterate` | Named condition | 83,237 | 4,807 | 0.06× | 117,349 | 31,331 | 0.27× | 798 | 1,088 | No |
| `projection/FixedRows/true/memo` | Named condition | 81,770 | 54,066 | 0.66× | 116,422 | 84,722 | 0.73× | 1,416 | 1,312 | No |
| `projection/FixedRows/true/two_reads` | Named condition | 83,943 | 51,104 | 0.61× | 118,667 | 81,336 | 0.69× | 1,374 | 1,344 | No |
| `projection/Groups/false/edit` | Named condition | 689,963 | 604,013 | 0.88× | 742,435 | 667,509 | 0.90× | 6,541 | 4,800 | No |
| `projection/Groups/false/encode` | Named condition | 633,658 | 528,652 | 0.83× | 681,878 | 584,828 | 0.86× | 5,397 | 4,576 | No |
| `projection/Groups/false/iterate` | Named condition | 708,325 | 583,922 | 0.82× | 758,577 | 642,178 | 0.85× | 5,633 | 2,464 | No |
| `projection/Groups/false/memo` | Named condition | 698,087 | 598,627 | 0.86× | 751,247 | 661,971 | 0.88× | 6,501 | 2,944 | No |
| `projection/Groups/false/two_reads` | Named condition | 684,361 | 592,985 | 0.87× | 736,201 | 654,909 | 0.89× | 6,270 | 2,624 | No |
| `projection/Groups/true/edit` | Named condition | 150,677 | 44,642 | 0.30× | 200,721 | 79,258 | 0.39× | 1,898 | 3,936 | No |
| `projection/Groups/true/encode` | Named condition | 134,793 | 5,139 | 0.04× | 179,673 | 36,051 | 0.20× | 1,305 | 3,744 | No |
| `projection/Groups/true/iterate` | Named condition | 155,181 | 5,014 | 0.03× | 201,301 | 36,090 | 0.18× | 1,342 | 1,632 | No |
| `projection/Groups/true/memo` | Named condition | 143,556 | 54,320 | 0.38× | 190,768 | 89,540 | 0.47× | 1,960 | 2,048 | No |
| `projection/Groups/true/two_reads` | Named condition | 145,631 | 51,311 | 0.35× | 193,035 | 86,107 | 0.45× | 1,918 | 1,888 | No |
| `projection/broken/FixedGroups/0/two_reads` | Named condition | 544,460 | 432,842 | 0.79× | 595,052 | 494,754 | 0.83× | 6,264 | 2,240 | No |
| `projection/broken/FixedGroups/3/two_reads` | Named condition | 568,281 | 458,174 | 0.81× | 618,873 | 520,086 | 0.84× | 6,264 | 2,240 | No |
| `projection/broken/FixedGroups/4/two_reads` | Named condition | 522,032 | 453,361 | 0.87× | 572,624 | 515,273 | 0.90× | 6,264 | 2,240 | No |
| `projection/broken/FixedRows/0/two_reads` | Named condition | 273,484 | 230,517 | 0.84× | 323,464 | 282,169 | 0.87× | 4,720 | 1,760 | No |
| `projection/broken/FixedRows/3/two_reads` | Named condition | 297,305 | 259,842 | 0.87× | 347,285 | 311,494 | 0.90× | 4,720 | 1,760 | No |
| `projection/broken/FixedRows/4/two_reads` | Named condition | 251,056 | 255,029 | 1.02× | 301,036 | 306,681 | 1.02× | 4,720 | 1,760 | No |
| `projection/broken/Groups/0/two_reads` | Named condition | 565,497 | 429,487 | 0.76× | 617,337 | 491,411 | 0.80× | 6,270 | 2,400 | No |
| `projection/broken/Groups/3/two_reads` | Named condition | 589,318 | 458,812 | 0.78× | 641,158 | 520,736 | 0.81× | 6,270 | 2,400 | No |
| `projection/broken/Groups/4/two_reads` | Named condition | 543,069 | 453,999 | 0.84× | 594,909 | 515,923 | 0.87× | 6,270 | 2,400 | No |
| `projection/broken/List/0/two_reads` | Named condition | 404,122 | 126,785 | 0.31× | 449,482 | 171,789 | 0.38× | 3,762 | 2,016 | No |
| `projection/broken/List/3/two_reads` | Named condition | 427,943 | 60,919 | 0.14× | 473,303 | 105,923 | 0.22× | 3,762 | 1,952 | No |
| `projection/broken/List/4/two_reads` | Named condition | 381,694 | 122,696 | 0.32× | 427,054 | 167,700 | 0.39× | 3,762 | 2,016 | No |
| `ragged/table12/step7/reorderedfalse/remotetrue/shortfalse/Hash/16/8` | Named condition | 1,730,564 | 2,163,193 | 1.25× | 1,774,120 | 2,219,837 | 1.25× | 5,777 | 5,248 | No |
| `ragged/table12/step7/reorderedtrue/remotefalse/shortfalse/Return/16/8` | Named condition | 1,723,731 | 1,135,441 | 0.66× | 1,769,715 | 1,197,769 | 0.68× | 6,372 | 11,648 | No |
| `ragged/table9/step5/reorderedfalse/remotetrue/shortfalse/Return/14/19` | Named condition | 1,535,571 | 1,900,106 | 1.24× | 1,579,835 | 1,955,214 | 1.24× | 5,477 | 9,440 | No |
| `ragged/table9/step5/reorderedtrue/remotefalse/shortfalse/Hash/14/19` | Named condition | 1,510,359 | 1,022,468 | 0.68× | 1,554,199 | 1,081,132 | 0.70× | 5,839 | 5,216 | No |
| `recursion/mutual/12/41` | Named condition | 152,806 | 136,810 | 0.90× | 175,430 | 161,850 | 0.92× | 662 | 608 | No |
| `recursion/mutual/2/41` | Named condition | 31,446 | 33,530 | 1.07× | 54,070 | 58,570 | 1.08× | 662 | 608 | No |
| `recursion/mutual/23/41` | Named condition | 286,302 | 250,418 | 0.87× | 308,926 | 275,458 | 0.89× | 662 | 608 | No |
| `recursion/unwind/12/43` | Named condition | 174,754 | 234,143 | 1.34× | 197,542 | 258,891 | 1.31× | 597 | 672 | No |
| `recursion/unwind/2/43` | Named condition | 35,104 | 52,573 | 1.50× | 57,892 | 77,321 | 1.34× | 597 | 672 | No |
| `recursion/unwind/23/43` | Named condition | 328,369 | 433,870 | 1.32× | 351,157 | 458,618 | 1.31× | 597 | 672 | No |
| `reduction/helper/2/12/83` | Named condition | 31,618 | 81,052 | 2.56× | 55,554 | 110,376 | 1.99× | 1,315 | 800 | No |
| `reduction/helper/2/2/83` | Named condition | 31,618 | 81,052 | 2.56× | 55,554 | 110,376 | 1.99× | 1,315 | 800 | No |
| `reduction/helper/2/23/83` | Named condition | 31,618 | 81,052 | 2.56× | 55,554 | 110,376 | 1.99× | 1,315 | 800 | No |
| `reduction/reverse/3/12/91` | Named condition | 34,182 | 93,050 | 2.72× | 58,294 | 123,330 | 2.12× | 1,466 | 832 | No |
| `reduction/reverse/3/2/91` | Named condition | 34,182 | 93,050 | 2.72× | 58,294 | 123,330 | 2.12× | 1,466 | 832 | No |
| `reduction/reverse/3/23/91` | Named condition | 34,182 | 93,050 | 2.72× | 58,294 | 123,330 | 2.12× | 1,466 | 832 | No |
| `scratch/Digest/4/16/9/62/56` | Named condition | 51,546 | 76,034 | 1.48× | 85,430 | 111,990 | 1.31× | 1,468 | 640 | No |
| `scratch/Reordered/6/14/13/48/55` | Named condition | 443,762 | 365,785 | 0.82× | 507,778 | 422,773 | 0.83× | 4,762 | 5,056 | No |
| `scratch/WithCopy/4/15/10/17/54` | Named condition | 334,506 | 275,121 | 0.82× | 388,234 | 323,489 | 0.83× | 3,640 | 2,944 | No |
| `staged/EarlyExit/6/47/19/23/construct` | Named condition | 299,853 | 322,604 | 1.08× | 356,037 | 392,680 | 1.10× | 6,997 | 4,704 | No |
| `staged/EarlyExit/6/47/19/23/finalize` | Named condition | 733,308 | 325,162 | 0.44× | 789,492 | 395,238 | 0.50× | 6,997 | 4,736 | No |
| `staged/EarlyExit/6/47/19/23/literal` | Named condition | 11,898 | 7,248 | 0.61× | 68,082 | 77,324 | 1.14× | 6,997 | 3,936 | No |
| `staged/EarlyExit/6/47/19/23/native` | Named condition | 608,175 | 509,003 | 0.84× | 664,359 | 579,079 | 0.87× | 6,997 | 2,144 | No |
| `staged/Helper/6/47/19/23/construct` | Named condition | 299,853 | 322,604 | 1.08× | 356,037 | 392,680 | 1.10× | 6,997 | 4,704 | No |
| `staged/Helper/6/47/19/23/finalize` | Named condition | 729,302 | 325,162 | 0.45× | 785,486 | 395,238 | 0.50× | 6,997 | 4,736 | No |
| `staged/Helper/6/47/19/23/literal` | Named condition | 11,898 | 7,248 | 0.61× | 68,082 | 77,324 | 1.14× | 6,997 | 3,936 | No |
| `staged/Helper/6/47/19/23/native` | Named condition | 612,181 | 509,003 | 0.83× | 668,365 | 579,079 | 0.87× | 6,997 | 2,144 | No |
| `staged/Sparse/6/47/19/23/construct` | Named condition | 301,583 | 332,433 | 1.10× | 357,931 | 403,361 | 1.13× | 7,176 | 4,704 | No |
| `staged/Sparse/6/47/19/23/finalize` | Named condition | 735,038 | 334,991 | 0.46× | 791,386 | 405,919 | 0.51× | 7,176 | 4,736 | No |
| `staged/Sparse/6/47/19/23/literal` | Named condition | 13,628 | 11,291 | 0.83× | 69,976 | 82,219 | 1.17× | 7,176 | 3,936 | No |
| `staged/Sparse/6/47/19/23/native` | Named condition | 609,905 | 510,875 | 0.84× | 666,253 | 581,803 | 0.87× | 7,176 | 2,144 | No |

</details>

<details>
<summary>Rotated loop (60 rows)</summary>

| Input | Form | V1 exec | Mul exec | Mul / V1 | V1 tx | Mul tx | Mul / V1 | Code bytes | Peak frame bytes | Above 3× |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `array_reduction/11/1/Both/false/false` | Rotated loop | 19,344 | 15,839 | 0.82× | 50,204 | 47,455 | 0.95× | 1,811 | 448 | No |
| `array_reduction/11/1/Both/true/true` | Rotated loop | 66,391 | 87,512 | 1.32× | 111,351 | 189,224 | 1.70× | 13,695 | 3,232 | No |
| `array_reduction/11/11/Both/false/false` | Rotated loop | 118,294 | 57,918 | 0.49× | 149,154 | 89,534 | 0.60× | 1,811 | 448 | No |
| `array_reduction/11/11/Both/true/true` | Rotated loop | 163,784 | 99,204 | 0.61× | 208,744 | 200,916 | 0.96× | 13,695 | 1,984 | No |
| `array_reduction/11/12/Both/false/false` | Rotated loop | 117,922 | 52,937 | 0.45× | 148,782 | 84,553 | 0.57× | 1,811 | 224 | No |
| `array_reduction/11/12/Both/true/true` | Rotated loop | 157,855 | 52,937 | 0.34× | 202,815 | 154,649 | 0.76× | 13,695 | 224 | No |
| `array_reduction/11/6/Both/false/false` | Rotated loop | 68,819 | 37,793 | 0.55× | 99,679 | 69,409 | 0.70× | 1,811 | 448 | No |
| `array_reduction/11/6/Both/true/true` | Rotated loop | 115,732 | 95,216 | 0.82× | 160,692 | 196,928 | 1.23× | 13,695 | 2,656 | No |
| `consecutive/step4/extrafalse/rotatefalse/6/62/17` | Rotated loop | 606,688 | 668,782 | 1.10× | 649,604 | 715,438 | 1.10× | 3,595 | 5,952 | No |
| `consecutive/step4/extratrue/rotatefalse/6/62/17` | Rotated loop | 620,367 | 682,498 | 1.10× | 663,739 | 729,306 | 1.10× | 3,638 | 6,688 | No |
| `consecutive/step6/extrafalse/rotatetrue/14/43/13` | Rotated loop | 1,288,199 | 1,341,940 | 1.04× | 1,331,115 | 1,391,124 | 1.05× | 4,010 | 9,632 | No |
| `consecutive/step6/extratrue/rotatetrue/14/43/13` | Rotated loop | 1,320,143 | 1,373,885 | 1.04× | 1,363,515 | 1,423,701 | 1.04× | 4,160 | 10,976 | No |
| `cyclic/6/6/15/false/false` | Rotated loop | 130,391 | 153,547 | 1.18× | 165,031 | 193,391 | 1.17× | 3,388 | 3,584 | No |
| `cyclic/8/6/19/true/true` | Rotated loop | 325,400 | 479,607 | 1.47× | 379,752 | 550,395 | 1.45× | 8,482 | 4,704 | No |
| `cyclic/8/7/17/false/true` | Rotated loop | 419,664 | 620,539 | 1.48× | 482,976 | 703,727 | 1.46× | 10,466 | 4,704 | No |
| `growth/Rows/12/5/3/29/local` | Rotated loop | 9,372 | 8,590 | 0.92× | 32,560 | 31,626 | 0.97× | 185 | 768 | No |
| `growth/Stream/21/6/1/51/reply-37-true` | Rotated loop | 617,914 | 827,532 | 1.34× | 662,382 | 880,700 | 1.33× | 4,774 | 3,648 | No |
| `growth/TwoSnapshots/19/7/4/47/local` | Rotated loop | 486,482 | 531,814 | 1.09× | 531,926 | 581,446 | 1.09× | 4,286 | 2,624 | No |
| `opaque/List/false/iterate` | Rotated loop | 490,045 | 431,753 | 0.88× | 532,385 | 473,037 | 0.89× | 3,174 | 2,048 | No |
| `opaque/List/true/iterate` | Rotated loop | 132,766 | 4,940 | 0.04× | 174,402 | 34,048 | 0.20× | 1,150 | 1,440 | No |
| `packing/tails2/id0/nestedtrue/separatefalse/remotefalse/Hash/6/47/22` | Rotated loop | 965,683 | 1,729,797 | 1.79× | 1,013,591 | 1,793,177 | 1.77× | 6,211 | 3,808 | No |
| `packing/tails2/id0/nestedtrue/separatefalse/remotefalse/Return/6/47/22` | Rotated loop | 974,710 | 1,716,762 | 1.76× | 1,023,526 | 1,779,330 | 1.74× | 6,103 | 8,160 | No |
| `packing/tails2/id0/nestedtrue/separatefalse/remotefalse/Snapshot/6/47/22` | Rotated loop | 1,993,756 | 1,945,368 | 0.98× | 2,045,408 | 2,031,876 | 0.99× | 9,551 | 15,136 | No |
| `packing/tails3/id2/nestedfalse/separatetrue/remotefalse/Hash/6/47/22` | Rotated loop | 1,253,195 | 1,248,494 | 1.00× | 1,309,147 | 1,311,778 | 1.00× | 5,749 | 4,480 | No |
| `packing/tails3/id2/nestedfalse/separatetrue/remotefalse/Return/6/47/22` | Rotated loop | 1,262,366 | 1,235,364 | 0.98× | 1,319,098 | 1,297,964 | 0.98× | 5,641 | 9,600 | No |
| `packing/tails3/id2/nestedfalse/separatetrue/remotefalse/Snapshot/6/47/22` | Rotated loop | 2,569,080 | 1,489,908 | 0.58× | 2,628,648 | 1,579,224 | 0.60× | 9,562 | 17,888 | No |
| `packing/tails4/id2/nestedtrue/separatetrue/remotefalse/Hash/6/47/22` | Rotated loop | 1,674,789 | 2,760,520 | 1.65× | 1,736,853 | 2,843,232 | 1.64× | 8,732 | 5,504 | No |
| `packing/tails4/id2/nestedtrue/separatetrue/remotefalse/Return/6/47/22` | Rotated loop | 1,684,331 | 2,748,006 | 1.63× | 1,747,303 | 2,830,034 | 1.62× | 8,624 | 12,544 | No |
| `packing/tails4/id2/nestedtrue/separatetrue/remotefalse/Snapshot/6/47/22` | Rotated loop | 3,413,208 | 3,029,121 | 0.89× | 3,478,888 | 3,139,873 | 0.90× | 12,794 | 23,712 | No |
| `projection/FixedGroups/false/iterate` | Rotated loop | 687,288 | 583,284 | 0.85× | 735,680 | 641,400 | 0.87× | 5,627 | 2,304 | No |
| `projection/FixedGroups/true/iterate` | Rotated loop | 151,127 | 4,953 | 0.03× | 194,611 | 33,817 | 0.17× | 1,182 | 1,472 | No |
| `projection/FixedRows/false/iterate` | Rotated loop | 383,666 | 355,692 | 0.93× | 432,058 | 403,932 | 0.93× | 4,187 | 1,888 | No |
| `projection/FixedRows/true/iterate` | Rotated loop | 83,237 | 4,807 | 0.06× | 117,349 | 31,331 | 0.27× | 798 | 1,088 | No |
| `projection/Groups/false/iterate` | Rotated loop | 708,325 | 583,922 | 0.82× | 758,577 | 642,178 | 0.85× | 5,633 | 2,464 | No |
| `projection/Groups/true/iterate` | Rotated loop | 155,181 | 5,014 | 0.03× | 201,301 | 36,090 | 0.18× | 1,342 | 1,632 | No |
| `ragged/table12/step7/reorderedfalse/remotetrue/shortfalse/Hash/16/8` | Rotated loop | 1,730,564 | 2,163,193 | 1.25× | 1,774,120 | 2,219,837 | 1.25× | 5,777 | 5,248 | No |
| `ragged/table12/step7/reorderedtrue/remotefalse/shortfalse/Return/16/8` | Rotated loop | 1,723,731 | 1,135,441 | 0.66× | 1,769,715 | 1,197,769 | 0.68× | 6,372 | 11,648 | No |
| `ragged/table9/step5/reorderedfalse/remotetrue/shortfalse/Return/14/19` | Rotated loop | 1,535,571 | 1,900,106 | 1.24× | 1,579,835 | 1,955,214 | 1.24× | 5,477 | 9,440 | No |
| `ragged/table9/step5/reorderedtrue/remotefalse/shortfalse/Hash/14/19` | Rotated loop | 1,510,359 | 1,022,468 | 0.68× | 1,554,199 | 1,081,132 | 0.70× | 5,839 | 5,216 | No |
| `reduction/helper/2/12/83` | Rotated loop | 31,618 | 81,052 | 2.56× | 55,554 | 110,376 | 1.99× | 1,315 | 800 | No |
| `reduction/helper/2/2/83` | Rotated loop | 31,618 | 81,052 | 2.56× | 55,554 | 110,376 | 1.99× | 1,315 | 800 | No |
| `reduction/helper/2/23/83` | Rotated loop | 31,618 | 81,052 | 2.56× | 55,554 | 110,376 | 1.99× | 1,315 | 800 | No |
| `reduction/reverse/3/12/91` | Rotated loop | 34,182 | 93,050 | 2.72× | 58,294 | 123,330 | 2.12× | 1,466 | 832 | No |
| `reduction/reverse/3/2/91` | Rotated loop | 34,182 | 93,050 | 2.72× | 58,294 | 123,330 | 2.12× | 1,466 | 832 | No |
| `reduction/reverse/3/23/91` | Rotated loop | 34,182 | 93,050 | 2.72× | 58,294 | 123,330 | 2.12× | 1,466 | 832 | No |
| `scratch/Digest/4/16/9/62/56` | Rotated loop | 51,546 | 76,034 | 1.48× | 85,430 | 111,990 | 1.31× | 1,468 | 640 | No |
| `scratch/Reordered/6/14/13/48/55` | Rotated loop | 443,762 | 365,785 | 0.82× | 507,778 | 422,773 | 0.83× | 4,762 | 5,056 | No |
| `scratch/WithCopy/4/15/10/17/54` | Rotated loop | 334,506 | 275,121 | 0.82× | 388,234 | 323,489 | 0.83× | 3,640 | 2,944 | No |
| `staged/EarlyExit/6/47/19/23/construct` | Rotated loop | 299,853 | 322,604 | 1.08× | 356,037 | 392,680 | 1.10× | 6,997 | 4,704 | No |
| `staged/EarlyExit/6/47/19/23/finalize` | Rotated loop | 733,308 | 325,162 | 0.44× | 789,492 | 395,238 | 0.50× | 6,997 | 4,736 | No |
| `staged/EarlyExit/6/47/19/23/literal` | Rotated loop | 11,898 | 7,248 | 0.61× | 68,082 | 77,324 | 1.14× | 6,997 | 3,936 | No |
| `staged/EarlyExit/6/47/19/23/native` | Rotated loop | 608,175 | 509,003 | 0.84× | 664,359 | 579,079 | 0.87× | 6,997 | 2,144 | No |
| `staged/Helper/6/47/19/23/construct` | Rotated loop | 299,853 | 322,604 | 1.08× | 356,037 | 392,680 | 1.10× | 6,997 | 4,704 | No |
| `staged/Helper/6/47/19/23/finalize` | Rotated loop | 729,302 | 325,162 | 0.45× | 785,486 | 395,238 | 0.50× | 6,997 | 4,736 | No |
| `staged/Helper/6/47/19/23/literal` | Rotated loop | 11,898 | 7,248 | 0.61× | 68,082 | 77,324 | 1.14× | 6,997 | 3,936 | No |
| `staged/Helper/6/47/19/23/native` | Rotated loop | 612,181 | 509,003 | 0.83× | 668,365 | 579,079 | 0.87× | 6,997 | 2,144 | No |
| `staged/Sparse/6/47/19/23/construct` | Rotated loop | 301,583 | 332,433 | 1.10× | 357,931 | 403,361 | 1.13× | 7,176 | 4,704 | No |
| `staged/Sparse/6/47/19/23/finalize` | Rotated loop | 735,038 | 334,991 | 0.46× | 791,386 | 405,919 | 0.51× | 7,176 | 4,736 | No |
| `staged/Sparse/6/47/19/23/literal` | Rotated loop | 13,628 | 11,291 | 0.83× | 69,976 | 82,219 | 1.17× | 7,176 | 3,936 | No |
| `staged/Sparse/6/47/19/23/native` | Rotated loop | 609,905 | 510,875 | 0.84× | 666,253 | 581,803 | 0.87× | 7,176 | 2,144 | No |

</details>

### Probe inputs

The [array](benches/performance/array_variants.rs), [layout](benches/performance/layout_variants.rs), [reply](benches/performance/reply_variants.rs) and [scalar](benches/performance/scalar_variants.rs) generators supplied the starting programs. The full assessment runs outside the repository. The regular benchmark commands also reproduce the two [promoted bounds comparisons](#snapshot). To reconstruct the extra comparisons, use the keys above and the following parameters.

- Scalar cases used 2, 12 and 23 steps, including mutual recursion with seed 41 and unwinding with seed 43. Extraction used widths and offsets (5, 6), (9, 2) and (15, 7). Digest cases began at 11 and used salt 107. Scalar bytes began at 12 with payload 19,575.
- Array cases included an 11-row suffix fold with 1, 6, 11 and 12 removals. Both forms sum amount and data length. One also refills the array and keeps a snapshot. Growth used local rows, two snapshots and a stream with a successful 37-byte reply.
- Packing used six rows and widths 47 and 22. The staged cases used six rows, width 47, start 19 and trim 23. The keys give the remaining table sizes, strides, tags and output modes.
- Reply cases used seed 33 and index 1. List and fixed-groups records put bytes first and used widths [11, 34, 66, 96] and [2, 47, 30, 95]. Fixed-rows and groups put the identifier first and used [97, 23] and [62, 99, 16, 127]. Malformed replies used faults 0, 3 and 4 on a two-field read. Dispatch used tags [13, 8, 2, 13, 15, 12].
