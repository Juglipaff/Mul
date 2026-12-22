# Handwritten Multicall4 V1 vs Mul

21 December 2026 UTC · **1,558 workloads** · [Benchmark method](benches/performance/README.md) · [Generality](#generality)

**All 1,069 catalog workloads and 489 development variants stayed within 3× handwritten gas for both execution and the full transaction.** All 328 comparisons against reusable V1 programs also passed. The limits use exact gas counts before rounding.

| Highest ratio | Workload | V1 gas | Mul gas | Mul / V1 |
| --- | --- | ---: | ---: | ---: |
| Catalog · execution | `pack/variable/8/0` | 169,016 | 505,326 | 2.990× |
| Catalog · transaction | `decode/packet/forward/0/0` | 29,344 | 87,314 | 2.976× |
| Runtime V1 · execution | `growth/echo/length/64/129/1` | 2,995,452 | 2,624,455 | 0.876× |
| Runtime V1 · transaction | `growth/echo/length/64/129/1` | 3,046,856 | 2,675,183 | 0.878× |
| Generality candidate · execution | `staged/EarlyExit/0/0/3/5/construct` | 42,469 | 125,664 | 2.959× |
| Generality candidate · transaction | `reduction/temporary/2/0/11` | 55,554 | 115,596 | 2.081× |
| Generality control · execution | `reduction/ascending/2/0/11` | 31,618 | 85,812 | 2.714× |
| Generality control · transaction | `staged/EarlyExit/9/65/3/5/native` | 906,438 | 2,015,334 | 2.223× |

## Catalog changes

Compared with 20 December, execution gas fell in 59 workloads, stayed flat in 1,004 and rose in six. Transaction gas fell in 79, stayed flat in 984 and rose in six. Handwritten gas stayed constant across the catalog.

| Workload group | Cases | Above 3× now | Peak exec Dec 20 | Peak exec Dec 21 | Peak tx Dec 20 | Peak tx Dec 21 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| [Hashing](#hashing) | 54 | 0 | 1.675× | 1.398× | 1.350× | 1.096× |
| [Arithmetic and control flow](#arithmetic-and-control-flow) | 195 | 0 | 2.511× | 2.511× | 2.224× | 2.224× |
| [Calls and responses](#calls-and-responses) | 120 | 0 | 2.611× | 2.611× | 2.297× | 2.297× |
| [ABI and byte buffers](#abi-and-byte-buffers) | 490 | 0 | 2.990× | 2.990× | 2.984× | 2.976× |
| [Arrays and memory](#arrays-and-memory) | 210 | 0 | 2.974× | 2.974× | 2.608× | 2.608× |

The largest execution saving was 395,968 gas for `growth_control/helper_echo/64/1`. Each of the six `records/mutate/8/` workloads cost 4,242 more execution gas and 4,618 more transaction gas. All six still cost less than handwritten V1 on both measures.

Some decoding workloads send known byte strings to Ethereum’s identity precompile (address `0x04`). Mul can check canonical ABI encoding at compile time for these inputs. The generated program still makes the call and checks its status. These cases measure the cost of using a predictable reply. Arbitrary contract replies still require runtime validation.

| Mul compared with earlier Mul measurements | Lower | Equal | Higher |
| --- | ---: | ---: | ---: |
| Execution gas vs [standard reference](tests/fixtures/performance_reference.txt) | 436 | 36 | 0 |
| Transaction gas vs standard reference | 436 | 36 | 0 |
| Program size vs [original baseline](tests/fixtures/benchmark_baseline.txt) | 87 | 1 | 0 |
| Peak frame memory vs original baseline | 87 | 1 | 0 |

The standard reference covers 472 workloads. The original baseline covers 88. The [catalog validator](scripts/validate-benchmarks.py) checks 472 standard cases and 597 paired comparisons.

## Reading the tables

**Below 1× means Mul uses less gas.** The tables show two decimal places for individual workloads and three for peaks.

| Comparison | Mul lower | Equal | Mul higher |
| --- | ---: | ---: | ---: |
| Catalog · execution | 413 | 34 | 622 |
| Catalog · transaction | 381 | 32 | 656 |
| Runtime V1 · execution | 328 | 0 | 0 |
| Runtime V1 · transaction | 328 | 0 | 0 |
| Generality candidate · execution | 241 | 17 | 231 |
| Generality candidate · transaction | 238 | 6 | 245 |
| Generality control · execution | 248 | 36 | 205 |
| Generality control · transaction | 255 | 25 | 209 |

**Exec** excludes transaction base and calldata costs and adds back refunds. **Tx** includes base gas and calldata and applies refunds. Both columns use gas units. Each measurement starts with a fresh snapshot in local REVM, Cancun, Solidity 0.8.36, optimizer 200 runs.

The catalog compares each Mul program with its default handwritten V1 reference. For the 597 paired cases, the table reports the Mul candidate’s standalone gas. Some handwritten programs specialize counts, lengths or layouts. The [runtime comparison](#runtime-v1) repeats 328 of these rows against reusable handwritten programs. These rows do not add to the total. Workloads have different sizes and frequencies, so the counts do not predict application costs.

The [generality suite](benches/performance/generality.rs) compares two equivalent Mul programs per workload. Both the candidate and the control must pass against their matched handwritten implementations. The figures cover the development set only.

- [Hashing](#hashing) (54)
- [Arithmetic and control flow](#arithmetic-and-control-flow) (195)
- [Calls and responses](#calls-and-responses) (120)
- [ABI and byte buffers](#abi-and-byte-buffers) (490)
- [Arrays and memory](#arrays-and-memory) (210)
- [Runtime V1](#runtime-v1) (328 alternate comparisons)
- [Generality](#generality) (489 development variants across 19 families)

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
| `response/forward/halt/0` | 70,732 | 184,084 | 2.60× | 104,680 | 232,160 | 2.22× |
| `response/forward/halt/1` | 70,750 | 184,102 | 2.60× | 104,698 | 232,178 | 2.22× |
| `response/forward/halt/31` | 70,805 | 184,244 | 2.60× | 104,753 | 232,320 | 2.22× |
| `response/forward/halt/32` | 70,805 | 184,204 | 2.60× | 104,753 | 232,280 | 2.22× |
| `response/forward/halt/33` | 70,823 | 184,222 | 2.60× | 104,771 | 232,298 | 2.22× |
| `response/forward/halt/128` | 70,906 | 184,444 | 2.60× | 104,854 | 232,520 | 2.22× |
| `response/forward/halt/256` | 71,040 | 184,604 | 2.60× | 104,988 | 232,680 | 2.22× |
| `response/forward/halt/512` | 71,311 | 184,928 | 2.59× | 105,259 | 233,004 | 2.21× |
| `response/forward/revert/0` | 70,349 | 183,698 | 2.61× | 104,297 | 231,774 | 2.22× |
| `response/forward/revert/1` | 70,364 | 183,716 | 2.61× | 104,312 | 231,792 | 2.22× |
| `response/forward/revert/31` | 70,407 | 183,842 | 2.61× | 104,355 | 231,918 | 2.22× |
| `response/forward/revert/32` | 70,407 | 183,802 | 2.61× | 104,355 | 231,878 | 2.22× |
| `response/forward/revert/33` | 70,422 | 183,820 | 2.61× | 104,370 | 231,896 | 2.22× |
| `response/forward/revert/128` | 70,462 | 183,995 | 2.61× | 104,410 | 232,071 | 2.22× |
| `response/forward/revert/256` | 70,534 | 184,093 | 2.61× | 104,482 | 232,169 | 2.22× |
| `response/forward/revert/512` | 70,679 | 184,289 | 2.61× | 104,627 | 232,365 | 2.22× |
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
| `pack/construct/0/0` | 4,045 | 7,324 | 1.81× | 30,177 | 72,172 | 2.39× |
| `pack/construct/1/0` | 24,776 | 50,359 | 2.03× | 53,348 | 116,531 | 2.18× |
| `pack/construct/4/32` | 86,793 | 242,272 | 2.79× | 122,581 | 313,360 | 2.56× |
| `pack/construct/8/65` | 172,548 | 419,534 | 2.43× | 218,808 | 497,978 | 2.28× |
| `pack/construct/8/129` | 173,275 | 419,657 | 2.42× | 219,419 | 501,605 | 2.29× |
| `pack/construct/16/65` | 340,634 | 773,622 | 2.27× | 406,846 | 864,434 | 2.12× |
| `pack/continue/0/0` | 4,045 | 7,307 | 1.81× | 30,177 | 58,751 | 1.95× |
| `pack/continue/1/0` | 4,045 | 7,307 | 1.81× | 30,177 | 58,751 | 1.95× |
| `pack/continue/4/32` | 45,460 | 120,867 | 2.66× | 76,356 | 172,311 | 2.26× |
| `pack/continue/8/65` | 109,233 | 280,814 | 2.57× | 148,009 | 332,258 | 2.24× |
| `pack/continue/8/129` | 109,830 | 280,909 | 2.56× | 148,502 | 332,353 | 2.24× |
| `pack/continue/16/65` | 214,007 | 501,282 | 2.34× | 265,275 | 552,726 | 2.08× |
| `pack/finalize/0/0` | 4,045 | 7,324 | 1.81× | 30,177 | 72,172 | 2.39× |
| `pack/finalize/1/0` | 24,776 | 55,751 | 2.25× | 53,348 | 121,923 | 2.29× |
| `pack/finalize/4/32` | 86,793 | 244,805 | 2.82× | 122,581 | 315,893 | 2.58× |
| `pack/finalize/8/65` | 172,548 | 421,977 | 2.45× | 218,808 | 500,421 | 2.29× |
| `pack/finalize/8/129` | 173,275 | 422,082 | 2.44× | 219,419 | 504,030 | 2.30× |
| `pack/finalize/16/65` | 340,634 | 775,909 | 2.28× | 406,846 | 866,721 | 2.13× |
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
| `pack/literal/0/0` | 2,534 | 7,324 | 2.89× | 24,394 | 72,172 | 2.96× |
| `pack/literal/1/0` | 2,641 | 6,698 | 2.54× | 25,429 | 72,870 | 2.87× |
| `pack/literal/4/32` | 3,053 | 7,114 | 2.33× | 30,769 | 78,202 | 2.54× |
| `pack/literal/8/65` | 3,731 | 7,797 | 2.09× | 38,803 | 86,241 | 2.22× |
| `pack/literal/8/129` | 3,870 | 7,937 | 2.05× | 42,446 | 89,885 | 2.12× |
| `pack/literal/16/65` | 4,980 | 9,055 | 1.82× | 52,420 | 99,867 | 1.91× |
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
| `records/pop/48/33/0` | 1,512,993 | 2,800,727 | 1.85× | 1,760,889 | 2,916,875 | 1.66× |
| `records/pop/48/33/1` | 1,512,289 | 2,856,271 | 1.89× | 1,759,961 | 2,972,419 | 1.69× |
| `records/pop/48/33/8` | 1,506,955 | 2,972,973 | 1.97× | 1,753,059 | 3,089,121 | 1.76× |
| `records/pop/48/33/16` | 1,500,777 | 3,106,338 | 2.07× | 1,745,089 | 3,222,486 | 1.85× |
| `records/pop/48/33/32` | 1,490,024 | 3,373,201 | 2.26× | 1,730,952 | 3,489,349 | 2.02× |
| `records/pop/48/33/48` | 1,477,915 | 3,635,907 | 2.46× | 1,715,387 | 3,752,055 | 2.19× |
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
| `records/slice/48/33/0` | 1,512,993 | 2,800,727 | 1.85× | 1,760,889 | 2,916,875 | 1.66× |
| `records/slice/48/33/1` | 1,512,289 | 2,856,271 | 1.89× | 1,759,961 | 2,972,419 | 1.69× |
| `records/slice/48/33/8` | 1,506,955 | 2,972,973 | 1.97× | 1,753,059 | 3,089,121 | 1.76× |
| `records/slice/48/33/16` | 1,500,777 | 3,106,338 | 2.07× | 1,745,089 | 3,222,486 | 1.85× |
| `records/slice/48/33/32` | 1,490,024 | 3,373,201 | 2.26× | 1,730,952 | 3,489,349 | 2.02× |
| `records/slice/48/33/48` | 1,477,915 | 3,635,907 | 2.46× | 1,715,387 | 3,752,055 | 2.19× |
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

Each workload has two rows. The first compares the candidate with handwritten V1. The second compares the equivalent Mul control with V1. For the 40 staged workloads the candidate includes dispatch and the control runs standalone, so each uses its own V1 reference. Other pairs share a reference. The 3× limit applies to each whole program. Differences between stages are excluded from these ratios.

| Family | Workloads | Peak exec across both programs | Peak tx across both programs |
| --- | ---: | ---: | ---: |
| [Addition](#addition) | 13 | 1.939× | 1.332× |
| [Array reduction](#array-reduction) | 6 | 1.003× | 1.113× |
| [Consecutive](#consecutive) | 24 | 1.120× | 1.118× |
| [Cyclic](#cyclic) | 20 | 1.708× | 1.442× |
| [Deferred](#deferred) | 36 | 2.040× | 1.812× |
| [Digest](#digest) | 36 | 1.952× | 1.306× |
| [Dispatch](#dispatch) | 22 | 1.980× | 1.325× |
| [Growth](#growth) | 11 | 1.722× | 1.508× |
| [Input bits](#input-bits) | 16 | 1.628× | 1.441× |
| [Opaque](#opaque) | 36 | 2.742× | 1.929× |
| [Packing](#packing) | 54 | 1.678× | 1.654× |
| [Projection](#projection) | 100 | 2.753× | 1.932× |
| [Ragged](#ragged) | 10 | 1.287× | 1.286× |
| [Recursion](#recursion) | 12 | 2.253× | 1.684× |
| [Reduction](#reduction) | 12 | 2.714× | 2.081× |
| [Scalar bytes](#scalar-bytes) | 32 | 1.000× | 1.000× |
| [Scratch](#scratch) | 5 | 1.475× | 1.317× |
| [Snapshot](#snapshot) | 4 | 1.000× | 0.988× |
| [Staged](#staged) | 40 | 2.959× | 2.223× |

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
| `array_reduction/3/0/Amount/false/false` | Candidate | 9,449 | 9,451 | 1.00× | 33,505 | 35,007 | 1.04× |
| `array_reduction/3/0/Amount/false/false` | Control | 9,449 | 9,451 | 1.00× | 33,505 | 35,007 | 1.04× |
| `array_reduction/3/3/Width/false/true` | Candidate | 41,274 | 31,255 | 0.76× | 68,310 | 61,647 | 0.90× |
| `array_reduction/3/3/Width/false/true` | Control | 41,274 | 31,255 | 0.76× | 68,310 | 61,647 | 0.90× |
| `array_reduction/5/2/Width/false/false` | Candidate | 20,987 | 17,501 | 0.83× | 46,039 | 42,989 | 0.93× |
| `array_reduction/5/2/Width/false/false` | Control | 20,987 | 17,501 | 0.83× | 46,039 | 42,989 | 0.93× |
| `array_reduction/5/5/Amount/false/false` | Candidate | 50,109 | 50,249 | 1.00× | 75,421 | 79,009 | 1.05× |
| `array_reduction/5/5/Amount/false/false` | Control | 50,109 | 50,249 | 1.00× | 75,421 | 79,009 | 1.05× |
| `array_reduction/5/6/Amount/false/false` | Candidate | 49,737 | 28,787 | 0.58× | 75,049 | 57,547 | 0.77× |
| `array_reduction/5/6/Amount/false/false` | Control | 49,737 | 28,787 | 0.58× | 75,049 | 57,547 | 0.77× |
| `array_reduction/7/3/Amount/true/false` | Candidate | 64,819 | 60,101 | 0.93× | 99,467 | 110,701 | 1.11× |
| `array_reduction/7/3/Amount/true/false` | Control | 64,819 | 60,101 | 0.93× | 99,467 | 110,701 | 1.11× |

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
| `deferred/1/false/None/` | Candidate | 48,848 | 91,583 | 1.87× | 73,764 | 122,939 | 1.67× |
| `deferred/1/false/None/` | Control | 48,848 | 81,241 | 1.66× | 73,764 | 112,493 | 1.53× |
| `deferred/1/false/None/00000000000000000000000000000000000000000000000000000000000000` | Candidate | 48,900 | 91,635 | 1.87× | 73,828 | 122,991 | 1.67× |
| `deferred/1/false/None/00000000000000000000000000000000000000000000000000000000000000` | Control | 48,900 | 81,293 | 1.66× | 73,828 | 112,545 | 1.52× |
| `deferred/1/false/None/0000000000000000000000000000000000000000000000000000000000000000` | Candidate | 56,316 | 114,617 | 2.04× | 81,244 | 145,973 | 1.80× |
| `deferred/1/false/None/0000000000000000000000000000000000000000000000000000000000000000` | Control | 56,316 | 111,319 | 1.98× | 81,244 | 142,571 | 1.75× |
| `deferred/1/false/None/000000000000000000000000000000000000000000000000000000000000000000` | Candidate | 48,909 | 91,644 | 1.87× | 73,837 | 123,000 | 1.67× |
| `deferred/1/false/None/000000000000000000000000000000000000000000000000000000000000000000` | Control | 48,909 | 81,302 | 1.66× | 73,837 | 112,554 | 1.52× |
| `deferred/1/false/None/0000000000000000000000000000000000000000000000000000000000000001` | Candidate | 56,316 | 114,617 | 2.04× | 81,244 | 145,973 | 1.80× |
| `deferred/1/false/None/0000000000000000000000000000000000000000000000000000000000000001` | Control | 56,316 | 111,319 | 1.98× | 81,244 | 142,571 | 1.75× |
| `deferred/1/false/None/0000000000000000000000000000000000000000000000000000000000000002` | Candidate | 52,989 | 108,107 | 2.04× | 77,917 | 139,463 | 1.79× |
| `deferred/1/false/None/0000000000000000000000000000000000000000000000000000000000000002` | Control | 52,989 | 97,765 | 1.85× | 77,917 | 129,017 | 1.66× |
| `deferred/1/false/Some(0)/` | Candidate | 42,906 | 83,232 | 1.94× | 67,822 | 114,588 | 1.69× |
| `deferred/1/false/Some(0)/` | Control | 42,906 | 75,339 | 1.76× | 67,822 | 106,591 | 1.57× |
| `deferred/1/false/Some(0)/00000000000000000000000000000000000000000000000000000000000000` | Candidate | 42,958 | 83,284 | 1.94× | 67,886 | 114,640 | 1.69× |
| `deferred/1/false/Some(0)/00000000000000000000000000000000000000000000000000000000000000` | Control | 42,958 | 75,391 | 1.75× | 67,886 | 106,643 | 1.57× |
| `deferred/1/false/Some(0)/0000000000000000000000000000000000000000000000000000000000000000` | Candidate | 42,958 | 83,284 | 1.94× | 67,886 | 114,640 | 1.69× |
| `deferred/1/false/Some(0)/0000000000000000000000000000000000000000000000000000000000000000` | Control | 42,958 | 75,391 | 1.75× | 67,886 | 106,643 | 1.57× |
| `deferred/1/false/Some(0)/000000000000000000000000000000000000000000000000000000000000000000` | Candidate | 42,967 | 83,293 | 1.94× | 67,895 | 114,649 | 1.69× |
| `deferred/1/false/Some(0)/000000000000000000000000000000000000000000000000000000000000000000` | Control | 42,967 | 75,400 | 1.75× | 67,895 | 106,652 | 1.57× |
| `deferred/1/false/Some(0)/0000000000000000000000000000000000000000000000000000000000000001` | Candidate | 42,958 | 83,284 | 1.94× | 67,886 | 114,640 | 1.69× |
| `deferred/1/false/Some(0)/0000000000000000000000000000000000000000000000000000000000000001` | Control | 42,958 | 75,391 | 1.75× | 67,886 | 106,643 | 1.57× |
| `deferred/1/false/Some(0)/0000000000000000000000000000000000000000000000000000000000000002` | Candidate | 42,958 | 83,284 | 1.94× | 67,886 | 114,640 | 1.69× |
| `deferred/1/false/Some(0)/0000000000000000000000000000000000000000000000000000000000000002` | Control | 42,958 | 75,391 | 1.75× | 67,886 | 106,643 | 1.57× |
| `deferred/1/false/Some(1)/` | Candidate | 44,815 | 86,847 | 1.94× | 69,731 | 118,203 | 1.70× |
| `deferred/1/false/Some(1)/` | Control | 44,815 | 77,248 | 1.72× | 69,731 | 108,500 | 1.56× |
| `deferred/1/false/Some(1)/00000000000000000000000000000000000000000000000000000000000000` | Candidate | 44,867 | 86,899 | 1.94× | 69,795 | 118,255 | 1.69× |
| `deferred/1/false/Some(1)/00000000000000000000000000000000000000000000000000000000000000` | Control | 44,867 | 77,300 | 1.72× | 69,795 | 108,552 | 1.56× |
| `deferred/1/false/Some(1)/0000000000000000000000000000000000000000000000000000000000000000` | Candidate | 44,867 | 86,899 | 1.94× | 69,795 | 118,255 | 1.69× |
| `deferred/1/false/Some(1)/0000000000000000000000000000000000000000000000000000000000000000` | Control | 44,867 | 77,300 | 1.72× | 69,795 | 108,552 | 1.56× |
| `deferred/1/false/Some(1)/000000000000000000000000000000000000000000000000000000000000000000` | Candidate | 44,876 | 86,908 | 1.94× | 69,804 | 118,264 | 1.69× |
| `deferred/1/false/Some(1)/000000000000000000000000000000000000000000000000000000000000000000` | Control | 44,876 | 77,309 | 1.72× | 69,804 | 108,561 | 1.56× |
| `deferred/1/false/Some(1)/0000000000000000000000000000000000000000000000000000000000000001` | Candidate | 44,867 | 86,899 | 1.94× | 69,795 | 118,255 | 1.69× |
| `deferred/1/false/Some(1)/0000000000000000000000000000000000000000000000000000000000000001` | Control | 44,867 | 77,300 | 1.72× | 69,795 | 108,552 | 1.56× |
| `deferred/1/false/Some(1)/0000000000000000000000000000000000000000000000000000000000000002` | Candidate | 44,867 | 86,899 | 1.94× | 69,795 | 118,255 | 1.69× |
| `deferred/1/false/Some(1)/0000000000000000000000000000000000000000000000000000000000000002` | Control | 44,867 | 77,300 | 1.72× | 69,795 | 108,552 | 1.56× |
| `deferred/2/true/None/` | Candidate | 84,974 | 149,228 | 1.76× | 111,106 | 184,848 | 1.66× |
| `deferred/2/true/None/` | Control | 84,974 | 127,522 | 1.50× | 111,106 | 160,946 | 1.45× |
| `deferred/2/true/None/00000000000000000000000000000000000000000000000000000000000000` | Candidate | 85,026 | 149,281 | 1.76× | 111,170 | 184,901 | 1.66× |
| `deferred/2/true/None/00000000000000000000000000000000000000000000000000000000000000` | Control | 85,026 | 127,574 | 1.50× | 111,170 | 160,998 | 1.45× |
| `deferred/2/true/None/0000000000000000000000000000000000000000000000000000000000000000` | Candidate | 92,442 | 179,306 | 1.94× | 118,586 | 214,926 | 1.81× |
| `deferred/2/true/None/0000000000000000000000000000000000000000000000000000000000000000` | Control | 92,442 | 157,600 | 1.70× | 118,586 | 191,024 | 1.61× |
| `deferred/2/true/None/000000000000000000000000000000000000000000000000000000000000000000` | Candidate | 85,038 | 149,290 | 1.76× | 111,182 | 184,910 | 1.66× |
| `deferred/2/true/None/000000000000000000000000000000000000000000000000000000000000000000` | Control | 85,038 | 127,583 | 1.50× | 111,182 | 161,007 | 1.45× |
| `deferred/2/true/None/0000000000000000000000000000000000000000000000000000000000000001` | Candidate | 92,442 | 179,306 | 1.94× | 118,586 | 214,926 | 1.81× |
| `deferred/2/true/None/0000000000000000000000000000000000000000000000000000000000000001` | Control | 92,442 | 157,600 | 1.70× | 118,586 | 191,024 | 1.61× |
| `deferred/2/true/None/0000000000000000000000000000000000000000000000000000000000000002` | Candidate | 89,115 | 165,753 | 1.86× | 115,259 | 201,373 | 1.75× |
| `deferred/2/true/None/0000000000000000000000000000000000000000000000000000000000000002` | Control | 89,115 | 144,046 | 1.62× | 115,259 | 177,470 | 1.54× |
| `deferred/2/true/Some(0)/` | Candidate | 77,163 | 128,724 | 1.67× | 103,295 | 164,344 | 1.59× |
| `deferred/2/true/Some(0)/` | Control | 77,163 | 119,711 | 1.55× | 103,295 | 153,135 | 1.48× |
| `deferred/2/true/Some(0)/00000000000000000000000000000000000000000000000000000000000000` | Candidate | 77,215 | 128,777 | 1.67× | 103,359 | 164,397 | 1.59× |
| `deferred/2/true/Some(0)/00000000000000000000000000000000000000000000000000000000000000` | Control | 77,215 | 119,763 | 1.55× | 103,359 | 153,187 | 1.48× |
| `deferred/2/true/Some(0)/0000000000000000000000000000000000000000000000000000000000000000` | Candidate | 77,215 | 128,777 | 1.67× | 103,359 | 164,397 | 1.59× |
| `deferred/2/true/Some(0)/0000000000000000000000000000000000000000000000000000000000000000` | Control | 77,215 | 119,763 | 1.55× | 103,359 | 153,187 | 1.48× |
| `deferred/2/true/Some(0)/000000000000000000000000000000000000000000000000000000000000000000` | Candidate | 77,227 | 128,786 | 1.67× | 103,371 | 164,406 | 1.59× |
| `deferred/2/true/Some(0)/000000000000000000000000000000000000000000000000000000000000000000` | Control | 77,227 | 119,772 | 1.55× | 103,371 | 153,196 | 1.48× |
| `deferred/2/true/Some(0)/0000000000000000000000000000000000000000000000000000000000000001` | Candidate | 77,215 | 128,777 | 1.67× | 103,359 | 164,397 | 1.59× |
| `deferred/2/true/Some(0)/0000000000000000000000000000000000000000000000000000000000000001` | Control | 77,215 | 119,763 | 1.55× | 103,359 | 153,187 | 1.48× |
| `deferred/2/true/Some(0)/0000000000000000000000000000000000000000000000000000000000000002` | Candidate | 77,215 | 128,777 | 1.67× | 103,359 | 164,397 | 1.59× |
| `deferred/2/true/Some(0)/0000000000000000000000000000000000000000000000000000000000000002` | Control | 77,215 | 119,763 | 1.55× | 103,359 | 153,187 | 1.48× |
| `deferred/2/true/Some(2)/` | Candidate | 80,981 | 135,954 | 1.68× | 107,113 | 171,574 | 1.60× |
| `deferred/2/true/Some(2)/` | Control | 80,981 | 123,529 | 1.53× | 107,113 | 156,953 | 1.47× |
| `deferred/2/true/Some(2)/00000000000000000000000000000000000000000000000000000000000000` | Candidate | 81,033 | 136,007 | 1.68× | 107,177 | 171,627 | 1.60× |
| `deferred/2/true/Some(2)/00000000000000000000000000000000000000000000000000000000000000` | Control | 81,033 | 123,581 | 1.53× | 107,177 | 157,005 | 1.46× |
| `deferred/2/true/Some(2)/0000000000000000000000000000000000000000000000000000000000000000` | Candidate | 81,033 | 136,007 | 1.68× | 107,177 | 171,627 | 1.60× |
| `deferred/2/true/Some(2)/0000000000000000000000000000000000000000000000000000000000000000` | Control | 81,033 | 123,581 | 1.53× | 107,177 | 157,005 | 1.46× |
| `deferred/2/true/Some(2)/000000000000000000000000000000000000000000000000000000000000000000` | Candidate | 81,045 | 136,016 | 1.68× | 107,189 | 171,636 | 1.60× |
| `deferred/2/true/Some(2)/000000000000000000000000000000000000000000000000000000000000000000` | Control | 81,045 | 123,590 | 1.52× | 107,189 | 157,014 | 1.46× |
| `deferred/2/true/Some(2)/0000000000000000000000000000000000000000000000000000000000000001` | Candidate | 81,033 | 136,007 | 1.68× | 107,177 | 171,627 | 1.60× |
| `deferred/2/true/Some(2)/0000000000000000000000000000000000000000000000000000000000000001` | Control | 81,033 | 123,581 | 1.53× | 107,177 | 157,005 | 1.46× |
| `deferred/2/true/Some(2)/0000000000000000000000000000000000000000000000000000000000000002` | Candidate | 81,033 | 136,007 | 1.68× | 107,177 | 171,627 | 1.60× |
| `deferred/2/true/Some(2)/0000000000000000000000000000000000000000000000000000000000000002` | Control | 81,033 | 123,581 | 1.53× | 107,177 | 157,005 | 1.46× |

### Digest

| Benchmark | Mul program | V1 exec | Mul exec | Mul / V1 | V1 tx | Mul tx | Mul / V1 |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `digest/inner_bounds/7/0/0/31` | Candidate | 11,883 | 11,064 | 0.93× | 37,239 | 36,536 | 0.98× |
| `digest/inner_bounds/7/0/0/31` | Control | 11,883 | 19,220 | 1.62× | 37,239 | 46,728 | 1.25× |
| `digest/inner_bounds/7/135/7/31` | Candidate | 11,883 | 11,064 | 0.93× | 37,239 | 36,536 | 0.98× |
| `digest/inner_bounds/7/135/7/31` | Control | 11,883 | 19,220 | 1.62× | 37,239 | 46,728 | 1.25× |
| `digest/inner_bounds/7/136/68/31` | Candidate | 11,883 | 11,064 | 0.93× | 37,239 | 36,536 | 0.98× |
| `digest/inner_bounds/7/136/68/31` | Control | 11,883 | 19,220 | 1.62× | 37,239 | 46,728 | 1.25× |
| `digest/inner_bounds/7/137/136/31` | Candidate | 11,883 | 11,064 | 0.93× | 37,239 | 36,536 | 0.98× |
| `digest/inner_bounds/7/137/136/31` | Control | 11,883 | 19,220 | 1.62× | 37,239 | 46,728 | 1.25× |
| `digest/inner_bounds/7/185/86/31` | Candidate | 11,883 | 11,064 | 0.93× | 37,239 | 36,536 | 0.98× |
| `digest/inner_bounds/7/185/86/31` | Control | 11,883 | 19,220 | 1.62× | 37,239 | 46,728 | 1.25× |
| `digest/inner_bounds/7/186/1/31` | Candidate | 8,662 | 7,861 | 0.91× | 34,018 | 33,333 | 0.98× |
| `digest/inner_bounds/7/186/1/31` | Control | 8,662 | 16,909 | 1.95× | 34,018 | 44,417 | 1.31× |
| `digest/inner_bounds/7/31/1/31` | Candidate | 11,883 | 11,064 | 0.93× | 37,239 | 36,536 | 0.98× |
| `digest/inner_bounds/7/31/1/31` | Control | 11,883 | 19,220 | 1.62× | 37,239 | 46,728 | 1.25× |
| `digest/inner_bounds/7/32/32/31` | Candidate | 11,883 | 11,064 | 0.93× | 37,239 | 36,536 | 0.98× |
| `digest/inner_bounds/7/32/32/31` | Control | 11,883 | 19,220 | 1.62× | 37,239 | 46,728 | 1.25× |
| `digest/inner_bounds/7/33/34/31` | Candidate | 11,883 | 11,064 | 0.93× | 37,239 | 36,536 | 0.98× |
| `digest/inner_bounds/7/33/34/31` | Control | 11,883 | 19,220 | 1.62× | 37,239 | 46,728 | 1.25× |
| `digest/nested/7/0/0/31` | Candidate | 12,684 | 11,865 | 0.94× | 38,076 | 37,233 | 0.98× |
| `digest/nested/7/0/0/31` | Control | 12,684 | 11,865 | 0.94× | 38,076 | 37,233 | 0.98× |
| `digest/nested/7/135/7/31` | Candidate | 12,714 | 11,895 | 0.94× | 38,106 | 37,263 | 0.98× |
| `digest/nested/7/135/7/31` | Control | 12,714 | 11,895 | 0.94× | 38,106 | 37,263 | 0.98× |
| `digest/nested/7/136/68/31` | Candidate | 12,714 | 11,895 | 0.94× | 38,106 | 37,263 | 0.98× |
| `digest/nested/7/136/68/31` | Control | 12,714 | 11,895 | 0.94× | 38,106 | 37,263 | 0.98× |
| `digest/nested/7/137/136/31` | Candidate | 12,714 | 11,895 | 0.94× | 38,106 | 37,263 | 0.98× |
| `digest/nested/7/137/136/31` | Control | 12,714 | 11,895 | 0.94× | 38,106 | 37,263 | 0.98× |
| `digest/nested/7/185/86/31` | Candidate | 12,720 | 11,901 | 0.94× | 38,112 | 37,269 | 0.98× |
| `digest/nested/7/185/86/31` | Control | 12,720 | 11,901 | 0.94× | 38,112 | 37,269 | 0.98× |
| `digest/nested/7/186/1/31` | Candidate | 8,662 | 8,662 | 1.00× | 34,054 | 34,030 | 1.00× |
| `digest/nested/7/186/1/31` | Control | 8,662 | 8,662 | 1.00× | 34,054 | 34,030 | 1.00× |
| `digest/nested/7/31/1/31` | Candidate | 12,690 | 11,871 | 0.94× | 38,082 | 37,239 | 0.98× |
| `digest/nested/7/31/1/31` | Control | 12,690 | 11,871 | 0.94× | 38,082 | 37,239 | 0.98× |
| `digest/nested/7/32/32/31` | Candidate | 12,690 | 11,871 | 0.94× | 38,082 | 37,239 | 0.98× |
| `digest/nested/7/32/32/31` | Control | 12,690 | 11,871 | 0.94× | 38,082 | 37,239 | 0.98× |
| `digest/nested/7/33/34/31` | Candidate | 12,696 | 11,877 | 0.94× | 38,088 | 37,245 | 0.98× |
| `digest/nested/7/33/34/31` | Control | 12,696 | 11,877 | 0.94× | 38,088 | 37,245 | 0.98× |
| `digest/reuse/7/0/0/31` | Candidate | 14,341 | 16,483 | 1.15× | 39,921 | 42,215 | 1.06× |
| `digest/reuse/7/0/0/31` | Control | 14,341 | 16,483 | 1.15× | 39,921 | 42,215 | 1.06× |
| `digest/reuse/7/135/7/31` | Candidate | 14,371 | 16,513 | 1.15× | 39,951 | 42,245 | 1.06× |
| `digest/reuse/7/135/7/31` | Control | 14,371 | 16,513 | 1.15× | 39,951 | 42,245 | 1.06× |
| `digest/reuse/7/136/68/31` | Candidate | 14,371 | 16,513 | 1.15× | 39,951 | 42,245 | 1.06× |
| `digest/reuse/7/136/68/31` | Control | 14,371 | 16,513 | 1.15× | 39,951 | 42,245 | 1.06× |
| `digest/reuse/7/137/136/31` | Candidate | 14,371 | 16,513 | 1.15× | 39,951 | 42,245 | 1.06× |
| `digest/reuse/7/137/136/31` | Control | 14,371 | 16,513 | 1.15× | 39,951 | 42,245 | 1.06× |
| `digest/reuse/7/185/86/31` | Candidate | 14,377 | 16,519 | 1.15× | 39,957 | 42,251 | 1.06× |
| `digest/reuse/7/185/86/31` | Control | 14,377 | 16,519 | 1.15× | 39,957 | 42,251 | 1.06× |
| `digest/reuse/7/186/1/31` | Candidate | 8,662 | 8,662 | 1.00× | 34,242 | 34,394 | 1.00× |
| `digest/reuse/7/186/1/31` | Control | 8,662 | 8,662 | 1.00× | 34,242 | 34,394 | 1.00× |
| `digest/reuse/7/31/1/31` | Candidate | 14,347 | 16,489 | 1.15× | 39,927 | 42,221 | 1.06× |
| `digest/reuse/7/31/1/31` | Control | 14,347 | 16,489 | 1.15× | 39,927 | 42,221 | 1.06× |
| `digest/reuse/7/32/32/31` | Candidate | 14,347 | 16,489 | 1.15× | 39,927 | 42,221 | 1.06× |
| `digest/reuse/7/32/32/31` | Control | 14,347 | 16,489 | 1.15× | 39,927 | 42,221 | 1.06× |
| `digest/reuse/7/33/34/31` | Candidate | 14,353 | 16,495 | 1.15× | 39,933 | 42,227 | 1.06× |
| `digest/reuse/7/33/34/31` | Control | 14,353 | 16,495 | 1.15× | 39,933 | 42,227 | 1.06× |
| `digest/split/7/0/0/31` | Candidate | 22,006 | 21,187 | 0.96× | 48,090 | 47,119 | 0.98× |
| `digest/split/7/0/0/31` | Control | 22,006 | 21,187 | 0.96× | 48,090 | 47,119 | 0.98× |
| `digest/split/7/135/7/31` | Candidate | 22,036 | 21,217 | 0.96× | 48,120 | 47,149 | 0.98× |
| `digest/split/7/135/7/31` | Control | 22,036 | 21,217 | 0.96× | 48,120 | 47,149 | 0.98× |
| `digest/split/7/136/68/31` | Candidate | 22,036 | 21,217 | 0.96× | 48,120 | 47,149 | 0.98× |
| `digest/split/7/136/68/31` | Control | 22,036 | 21,217 | 0.96× | 48,120 | 47,149 | 0.98× |
| `digest/split/7/137/136/31` | Candidate | 22,036 | 21,217 | 0.96× | 48,120 | 47,149 | 0.98× |
| `digest/split/7/137/136/31` | Control | 22,036 | 21,217 | 0.96× | 48,120 | 47,149 | 0.98× |
| `digest/split/7/185/86/31` | Candidate | 22,042 | 21,223 | 0.96× | 48,126 | 47,155 | 0.98× |
| `digest/split/7/185/86/31` | Control | 22,042 | 21,223 | 0.96× | 48,126 | 47,155 | 0.98× |
| `digest/split/7/186/1/31` | Candidate | 8,662 | 8,662 | 1.00× | 34,746 | 34,594 | 1.00× |
| `digest/split/7/186/1/31` | Control | 8,662 | 8,662 | 1.00× | 34,746 | 34,594 | 1.00× |
| `digest/split/7/31/1/31` | Candidate | 22,012 | 21,193 | 0.96× | 48,096 | 47,125 | 0.98× |
| `digest/split/7/31/1/31` | Control | 22,012 | 21,193 | 0.96× | 48,096 | 47,125 | 0.98× |
| `digest/split/7/32/32/31` | Candidate | 22,012 | 21,193 | 0.96× | 48,096 | 47,125 | 0.98× |
| `digest/split/7/32/32/31` | Control | 22,012 | 21,193 | 0.96× | 48,096 | 47,125 | 0.98× |
| `digest/split/7/33/34/31` | Candidate | 17,987 | 17,987 | 1.00× | 44,071 | 43,919 | 1.00× |
| `digest/split/7/33/34/31` | Control | 17,987 | 17,987 | 1.00× | 44,071 | 43,919 | 1.00× |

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
| `opaque/contract/List/3/forward` | Candidate | 21,503 | 58,955 | 2.74× | 45,463 | 87,695 | 1.93× |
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
| `opaque/contract/List/5/forward` | Candidate | 21,926 | 59,380 | 2.71× | 45,886 | 88,120 | 1.92× |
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
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/15/0/0` | Candidate | 2,139,481 | 1,726,603 | 0.81× | 2,187,193 | 1,777,451 | 0.81× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/15/0/0` | Control | 2,139,481 | 466,402 | 0.22× | 2,187,193 | 518,978 | 0.24× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/15/31/32` | Candidate | 2,141,499 | 1,728,623 | 0.81× | 2,189,211 | 1,779,471 | 0.81× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/15/31/32` | Control | 2,141,499 | 545,133 | 0.25× | 2,189,211 | 597,709 | 0.27× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/15/32/33` | Candidate | 2,141,454 | 1,728,578 | 0.81× | 2,189,166 | 1,779,426 | 0.81× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/15/32/33` | Control | 2,141,454 | 545,133 | 0.25× | 2,189,166 | 597,709 | 0.27× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/15/33/31` | Candidate | 2,142,427 | 1,729,553 | 0.81× | 2,190,139 | 1,780,401 | 0.81× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/15/33/31` | Control | 2,142,427 | 546,106 | 0.25× | 2,190,139 | 598,682 | 0.27× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/16/0/0` | Candidate | 2,275,625 | 1,832,967 | 0.81× | 2,323,337 | 1,883,815 | 0.81× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/16/0/0` | Control | 2,275,625 | 367,088 | 0.16× | 2,323,337 | 419,664 | 0.18× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/16/31/32` | Candidate | 2,277,786 | 1,835,131 | 0.81× | 2,325,498 | 1,885,979 | 0.81× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/16/31/32` | Control | 2,277,786 | 449,939 | 0.20× | 2,325,498 | 502,515 | 0.22× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/16/32/33` | Candidate | 2,277,738 | 1,835,083 | 0.81× | 2,325,450 | 1,885,931 | 0.81× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/16/32/33` | Control | 2,277,738 | 449,939 | 0.20× | 2,325,450 | 502,515 | 0.22× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/16/33/31` | Candidate | 2,278,786 | 1,836,132 | 0.81× | 2,326,498 | 1,886,980 | 0.81× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/16/33/31` | Control | 2,278,786 | 450,987 | 0.20× | 2,326,498 | 503,563 | 0.22× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/17/0/0` | Candidate | 2,411,770 | 1,939,333 | 0.80× | 2,459,482 | 1,990,181 | 0.81× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/17/0/0` | Control | 2,411,770 | 519,423 | 0.22× | 2,459,482 | 571,999 | 0.23× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/17/31/32` | Candidate | 2,414,076 | 1,941,642 | 0.80× | 2,461,788 | 1,992,490 | 0.81× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/17/31/32` | Control | 2,414,076 | 606,396 | 0.25× | 2,461,788 | 658,972 | 0.27× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/17/32/33` | Candidate | 2,414,025 | 1,941,591 | 0.80× | 2,461,737 | 1,992,439 | 0.81× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/17/32/33` | Control | 2,414,025 | 606,396 | 0.25× | 2,461,737 | 658,972 | 0.27× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/17/33/31` | Candidate | 2,415,148 | 1,942,715 | 0.80× | 2,462,860 | 1,993,563 | 0.81× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/17/33/31` | Control | 2,415,148 | 607,519 | 0.25× | 2,462,860 | 660,095 | 0.27× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/7/0/0` | Candidate | 1,050,395 | 875,753 | 0.83× | 1,098,107 | 926,601 | 0.84× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/7/0/0` | Control | 1,050,395 | 254,388 | 0.24× | 1,098,107 | 306,964 | 0.28× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/7/31/32` | Candidate | 1,051,305 | 876,664 | 0.83× | 1,099,017 | 927,512 | 0.84× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/7/31/32` | Control | 1,051,305 | 300,194 | 0.29× | 1,099,017 | 352,770 | 0.32× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/7/32/33` | Candidate | 1,051,284 | 876,643 | 0.83× | 1,098,996 | 927,491 | 0.84× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/7/32/33` | Control | 1,051,284 | 300,194 | 0.29× | 1,098,996 | 352,770 | 0.32× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/7/33/31` | Candidate | 1,051,686 | 877,045 | 0.83× | 1,099,398 | 927,893 | 0.84× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/7/33/31` | Control | 1,051,686 | 300,596 | 0.29× | 1,099,398 | 353,172 | 0.32× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/8/0/0` | Candidate | 1,186,525 | 982,103 | 0.83× | 1,234,237 | 1,032,951 | 0.84× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/8/0/0` | Control | 1,186,525 | 218,337 | 0.18× | 1,234,237 | 270,913 | 0.22× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/8/31/32` | Candidate | 1,187,570 | 983,149 | 0.83× | 1,235,282 | 1,033,997 | 0.84× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/8/31/32` | Control | 1,187,570 | 268,255 | 0.23× | 1,235,282 | 320,831 | 0.26× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/8/32/33` | Candidate | 1,187,546 | 983,125 | 0.83× | 1,235,258 | 1,033,973 | 0.84× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/8/32/33` | Control | 1,187,546 | 268,255 | 0.23× | 1,235,258 | 320,831 | 0.26× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/8/33/31` | Candidate | 1,188,016 | 983,596 | 0.83× | 1,235,728 | 1,034,444 | 0.84× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/8/33/31` | Control | 1,188,016 | 268,725 | 0.23× | 1,235,728 | 321,301 | 0.26× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/9/0/0` | Candidate | 1,322,656 | 1,088,455 | 0.82× | 1,370,368 | 1,139,303 | 0.83× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/9/0/0` | Control | 1,322,656 | 307,381 | 0.23× | 1,370,368 | 359,957 | 0.26× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/9/31/32` | Candidate | 1,323,837 | 1,089,637 | 0.82× | 1,371,549 | 1,140,485 | 0.83× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/9/31/32` | Control | 1,323,837 | 361,412 | 0.27× | 1,371,549 | 413,988 | 0.30× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/9/32/33` | Candidate | 1,323,810 | 1,089,610 | 0.82× | 1,371,522 | 1,140,458 | 0.83× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/9/32/33` | Control | 1,323,810 | 361,412 | 0.27× | 1,371,522 | 413,988 | 0.30× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/9/33/31` | Candidate | 1,324,350 | 1,090,151 | 0.82× | 1,372,062 | 1,140,999 | 0.83× |
| `packing/tails2/id1/nestedfalse/separatefalse/remotefalse/Return/9/33/31` | Control | 1,324,350 | 361,952 | 0.27× | 1,372,062 | 414,528 | 0.30× |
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
| `packing/tails2/id2/nestedfalse/separatetrue/remotefalse/Echo/3/33/63` | Candidate | 511,369 | 524,168 | 1.03× | 565,181 | 588,180 | 1.04× |
| `packing/tails2/id2/nestedfalse/separatetrue/remotefalse/Echo/3/33/63` | Control | 511,369 | 456,191 | 0.89× | 565,181 | 518,931 | 0.92× |
| `packing/tails2/id2/nestedfalse/separatetrue/remotefalse/Hash/3/33/63` | Candidate | 497,982 | 475,380 | 0.95× | 548,998 | 532,264 | 0.97× |
| `packing/tails2/id2/nestedfalse/separatetrue/remotefalse/Hash/3/33/63` | Control | 497,982 | 407,403 | 0.82× | 548,998 | 463,015 | 0.84× |
| `packing/tails2/id2/nestedfalse/separatetrue/remotefalse/Return/3/33/63` | Candidate | 506,639 | 461,692 | 0.91× | 558,435 | 517,892 | 0.93× |
| `packing/tails2/id2/nestedfalse/separatetrue/remotefalse/Return/3/33/63` | Control | 506,639 | 393,715 | 0.78× | 558,435 | 448,643 | 0.80× |
| `packing/tails2/id2/nestedfalse/separatetrue/remotefalse/Revert/3/33/63` | Candidate | 505,711 | 460,761 | 0.91× | 557,507 | 516,961 | 0.93× |
| `packing/tails2/id2/nestedfalse/separatetrue/remotefalse/Revert/3/33/63` | Control | 505,711 | 392,785 | 0.78× | 557,507 | 447,713 | 0.80× |
| `packing/tails2/id2/nestedfalse/separatetrue/remotefalse/Saved/3/33/63` | Candidate | 510,728 | 492,434 | 0.96× | 563,064 | 551,122 | 0.98× |
| `packing/tails2/id2/nestedfalse/separatetrue/remotefalse/Saved/3/33/63` | Control | 510,728 | 424,457 | 0.83× | 563,064 | 481,873 | 0.86× |
| `packing/tails2/id2/nestedfalse/separatetrue/remotefalse/Snapshot/3/33/63` | Candidate | 1,018,780 | 687,235 | 0.67× | 1,073,412 | 768,411 | 0.72× |
| `packing/tails2/id2/nestedfalse/separatetrue/remotefalse/Snapshot/3/33/63` | Control | 1,018,780 | 636,044 | 0.62× | 1,073,412 | 715,596 | 0.67× |
| `packing/tails3/id1/nestedtrue/separatetrue/remotefalse/Echo/3/33/63` | Candidate | 714,930 | 1,199,985 | 1.68× | 774,782 | 1,281,601 | 1.65× |
| `packing/tails3/id1/nestedtrue/separatetrue/remotefalse/Echo/3/33/63` | Control | 714,930 | 1,149,869 | 1.61× | 774,782 | 1,230,013 | 1.59× |
| `packing/tails3/id1/nestedtrue/separatetrue/remotefalse/Hash/3/33/63` | Candidate | 701,241 | 1,150,754 | 1.64× | 758,169 | 1,225,370 | 1.62× |
| `packing/tails3/id1/nestedtrue/separatetrue/remotefalse/Hash/3/33/63` | Control | 701,241 | 1,100,639 | 1.57× | 758,169 | 1,173,783 | 1.55× |
| `packing/tails3/id1/nestedtrue/separatetrue/remotefalse/Return/3/33/63` | Candidate | 710,092 | 1,137,502 | 1.60× | 767,928 | 1,211,306 | 1.58× |
| `packing/tails3/id1/nestedtrue/separatetrue/remotefalse/Return/3/33/63` | Control | 710,092 | 1,087,387 | 1.53× | 767,928 | 1,159,719 | 1.51× |
| `packing/tails3/id1/nestedtrue/separatetrue/remotefalse/Revert/3/33/63` | Candidate | 708,862 | 1,136,267 | 1.60× | 766,698 | 1,210,071 | 1.58× |
| `packing/tails3/id1/nestedtrue/separatetrue/remotefalse/Revert/3/33/63` | Control | 708,862 | 1,086,152 | 1.53× | 766,698 | 1,158,484 | 1.51× |
| `packing/tails3/id1/nestedtrue/separatetrue/remotefalse/Saved/3/33/63` | Candidate | 714,181 | 1,168,048 | 1.64× | 772,429 | 1,244,340 | 1.61× |
| `packing/tails3/id1/nestedtrue/separatetrue/remotefalse/Saved/3/33/63` | Control | 714,181 | 1,117,932 | 1.57× | 772,429 | 1,192,880 | 1.54× |
| `packing/tails3/id1/nestedtrue/separatetrue/remotefalse/Snapshot/3/33/63` | Candidate | 1,425,737 | 1,389,103 | 0.97× | 1,486,409 | 1,489,379 | 1.00× |
| `packing/tails3/id1/nestedtrue/separatetrue/remotefalse/Snapshot/3/33/63` | Control | 1,425,737 | 1,337,911 | 0.94× | 1,486,409 | 1,436,679 | 0.97× |
| `packing/tails4/id3/nestedfalse/separatetrue/remotefalse/Echo/3/33/63` | Candidate | 866,170 | 994,770 | 1.15× | 930,054 | 1,073,374 | 1.15× |
| `packing/tails4/id3/nestedfalse/separatetrue/remotefalse/Echo/3/33/63` | Control | 866,170 | 944,654 | 1.09× | 930,054 | 1,021,798 | 1.10× |
| `packing/tails4/id3/nestedfalse/separatetrue/remotefalse/Hash/3/33/63` | Candidate | 852,447 | 945,491 | 1.11× | 913,407 | 1,017,095 | 1.11× |
| `packing/tails4/id3/nestedfalse/separatetrue/remotefalse/Hash/3/33/63` | Control | 852,447 | 895,376 | 1.05× | 913,407 | 965,520 | 1.06× |
| `packing/tails4/id3/nestedfalse/separatetrue/remotefalse/Return/3/33/63` | Candidate | 861,320 | 932,023 | 1.08× | 923,188 | 1,002,815 | 1.09× |
| `packing/tails4/id3/nestedfalse/separatetrue/remotefalse/Return/3/33/63` | Control | 861,320 | 881,907 | 1.02× | 923,188 | 951,367 | 1.03× |
| `packing/tails4/id3/nestedfalse/separatetrue/remotefalse/Revert/3/33/63` | Candidate | 860,056 | 930,752 | 1.08× | 921,924 | 1,001,544 | 1.09× |
| `packing/tails4/id3/nestedfalse/separatetrue/remotefalse/Revert/3/33/63` | Control | 860,056 | 880,637 | 1.02× | 921,924 | 950,097 | 1.03× |
| `packing/tails4/id3/nestedfalse/separatetrue/remotefalse/Saved/3/33/63` | Candidate | 865,409 | 962,765 | 1.11× | 927,689 | 1,036,045 | 1.12× |
| `packing/tails4/id3/nestedfalse/separatetrue/remotefalse/Saved/3/33/63` | Control | 865,409 | 912,649 | 1.05× | 927,689 | 984,597 | 1.06× |
| `packing/tails4/id3/nestedfalse/separatetrue/remotefalse/Snapshot/3/33/63` | Candidate | 1,728,200 | 1,209,211 | 0.70× | 1,792,904 | 1,308,703 | 0.73× |
| `packing/tails4/id3/nestedfalse/separatetrue/remotefalse/Snapshot/3/33/63` | Control | 1,728,200 | 1,158,020 | 0.67× | 1,792,904 | 1,256,016 | 0.70× |

### Projection

| Benchmark | Mul program | V1 exec | Mul exec | Mul / V1 | V1 tx | Mul tx | Mul / V1 |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `projection/contract/Fixed/2/edit` | Candidate | 317,392 | 297,936 | 0.94× | 361,396 | 343,328 | 0.95× |
| `projection/contract/Fixed/2/edit` | Control | 317,392 | 297,936 | 0.94× | 361,396 | 343,328 | 0.95× |
| `projection/contract/Fixed/2/encode` | Candidate | 267,559 | 253,633 | 0.95× | 307,519 | 295,033 | 0.96× |
| `projection/contract/Fixed/2/encode` | Control | 267,559 | 253,633 | 0.95× | 307,519 | 295,033 | 0.96× |
| `projection/contract/Fixed/2/forward` | Candidate | 21,365 | 58,816 | 2.75× | 45,325 | 87,556 | 1.93× |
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
| `projection/contract/Groups/3/forward` | Candidate | 21,700 | 59,152 | 2.73× | 45,660 | 87,892 | 1.92× |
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
| `scalar_bytes/checked/0/0/5036` | Candidate | 12,681 | 12,681 | 1.00× | 35,365 | 35,365 | 1.00× |
| `scalar_bytes/checked/0/0/5036` | Control | 12,681 | 12,681 | 1.00× | 35,365 | 35,365 | 1.00× |
| `scalar_bytes/checked/0/32/5036` | Candidate | 14,435 | 14,435 | 1.00× | 37,119 | 37,119 | 1.00× |
| `scalar_bytes/checked/0/32/5036` | Control | 14,435 | 14,435 | 1.00× | 37,119 | 37,119 | 1.00× |
| `scalar_bytes/checked/17/47/5036` | Candidate | 8,662 | 1,288 | 0.15× | 31,346 | 22,784 | 0.73× |
| `scalar_bytes/checked/17/47/5036` | Control | 8,662 | 1,288 | 0.15× | 31,346 | 22,784 | 0.73× |
| `scalar_bytes/checked/17/48/5036` | Candidate | 8,662 | 1,288 | 0.15× | 31,346 | 22,784 | 0.73× |
| `scalar_bytes/checked/17/48/5036` | Control | 8,662 | 1,288 | 0.15× | 31,346 | 22,784 | 0.73× |
| `scalar_bytes/checked/3/31/5036` | Candidate | 12,681 | 12,681 | 1.00× | 35,365 | 35,365 | 1.00× |
| `scalar_bytes/checked/3/31/5036` | Control | 12,681 | 12,681 | 1.00× | 35,365 | 35,365 | 1.00× |
| `scalar_bytes/checked/5/32/5036` | Candidate | 14,435 | 14,435 | 1.00× | 37,119 | 37,119 | 1.00× |
| `scalar_bytes/checked/5/32/5036` | Control | 14,435 | 14,435 | 1.00× | 37,119 | 37,119 | 1.00× |
| `scalar_bytes/checked/7/33/5036` | Candidate | 8,662 | 1,288 | 0.15× | 31,346 | 22,784 | 0.73× |
| `scalar_bytes/checked/7/33/5036` | Control | 8,662 | 1,288 | 0.15× | 31,346 | 22,784 | 0.73× |
| `scalar_bytes/flag/0/1/7` | Candidate | 22,160 | 21,533 | 0.97× | 45,444 | 44,757 | 0.98× |
| `scalar_bytes/flag/0/1/7` | Control | 22,160 | 21,533 | 0.97× | 45,444 | 44,757 | 0.98× |
| `scalar_bytes/flag/0/6/7` | Candidate | 22,160 | 21,533 | 0.97× | 45,444 | 44,757 | 0.98× |
| `scalar_bytes/flag/0/6/7` | Control | 22,160 | 21,533 | 0.97× | 45,444 | 44,757 | 0.98× |
| `scalar_bytes/flag/1/5/7` | Candidate | 22,160 | 21,533 | 0.97× | 45,444 | 44,757 | 0.98× |
| `scalar_bytes/flag/1/5/7` | Control | 22,160 | 21,533 | 0.97× | 45,444 | 44,757 | 0.98× |
| `scalar_bytes/flag/2/5/7` | Candidate | 8,662 | 8,662 | 1.00× | 31,946 | 31,886 | 1.00× |
| `scalar_bytes/flag/2/5/7` | Control | 8,662 | 8,662 | 1.00× | 31,946 | 31,886 | 1.00× |
| `scalar_bytes/long/0/0/5036` | Candidate | 19,928 | 17,081 | 0.86× | 43,704 | 40,645 | 0.93× |
| `scalar_bytes/long/0/0/5036` | Control | 19,928 | 17,081 | 0.86× | 43,704 | 40,645 | 0.93× |
| `scalar_bytes/long/0/32/5036` | Candidate | 19,989 | 17,142 | 0.86× | 43,765 | 40,706 | 0.93× |
| `scalar_bytes/long/0/32/5036` | Control | 19,989 | 17,142 | 0.86× | 43,765 | 40,706 | 0.93× |
| `scalar_bytes/long/17/47/5036` | Candidate | 20,035 | 17,145 | 0.86× | 43,811 | 40,709 | 0.93× |
| `scalar_bytes/long/17/47/5036` | Control | 20,035 | 17,145 | 0.86× | 43,811 | 40,709 | 0.93× |
| `scalar_bytes/long/17/48/5036` | Candidate | 20,035 | 17,145 | 0.86× | 43,811 | 40,709 | 0.93× |
| `scalar_bytes/long/17/48/5036` | Control | 20,035 | 17,145 | 0.86× | 43,811 | 40,709 | 0.93× |
| `scalar_bytes/long/3/31/5036` | Candidate | 19,989 | 17,099 | 0.86× | 43,765 | 40,663 | 0.93× |
| `scalar_bytes/long/3/31/5036` | Control | 19,989 | 17,099 | 0.86× | 43,765 | 40,663 | 0.93× |
| `scalar_bytes/long/5/32/5036` | Candidate | 19,989 | 17,142 | 0.86× | 43,765 | 40,706 | 0.93× |
| `scalar_bytes/long/5/32/5036` | Control | 19,989 | 17,142 | 0.86× | 43,765 | 40,706 | 0.93× |
| `scalar_bytes/long/7/33/5036` | Candidate | 19,992 | 17,145 | 0.86× | 43,768 | 40,709 | 0.93× |
| `scalar_bytes/long/7/33/5036` | Control | 19,992 | 17,145 | 0.86× | 43,768 | 40,709 | 0.93× |
| `scalar_bytes/runtime/0/0/5036` | Candidate | 22,288 | 19,829 | 0.89× | 45,512 | 42,841 | 0.94× |
| `scalar_bytes/runtime/0/0/5036` | Control | 22,288 | 19,829 | 0.89× | 45,512 | 42,841 | 0.94× |
| `scalar_bytes/runtime/0/32/5036` | Candidate | 22,349 | 19,890 | 0.89× | 45,573 | 42,902 | 0.94× |
| `scalar_bytes/runtime/0/32/5036` | Control | 22,349 | 19,890 | 0.89× | 45,573 | 42,902 | 0.94× |
| `scalar_bytes/runtime/17/47/5036` | Candidate | 22,352 | 19,893 | 0.89× | 45,576 | 42,905 | 0.94× |
| `scalar_bytes/runtime/17/47/5036` | Control | 22,352 | 19,893 | 0.89× | 45,576 | 42,905 | 0.94× |
| `scalar_bytes/runtime/17/48/5036` | Candidate | 8,662 | 8,662 | 1.00× | 31,886 | 31,674 | 0.99× |
| `scalar_bytes/runtime/17/48/5036` | Control | 8,662 | 8,662 | 1.00× | 31,886 | 31,674 | 0.99× |
| `scalar_bytes/runtime/3/31/5036` | Candidate | 22,349 | 19,890 | 0.89× | 45,573 | 42,902 | 0.94× |
| `scalar_bytes/runtime/3/31/5036` | Control | 22,349 | 19,890 | 0.89× | 45,573 | 42,902 | 0.94× |
| `scalar_bytes/runtime/5/32/5036` | Candidate | 22,349 | 19,890 | 0.89× | 45,573 | 42,902 | 0.94× |
| `scalar_bytes/runtime/5/32/5036` | Control | 22,349 | 19,890 | 0.89× | 45,573 | 42,902 | 0.94× |
| `scalar_bytes/runtime/7/33/5036` | Candidate | 22,352 | 19,893 | 0.89× | 45,576 | 42,905 | 0.94× |
| `scalar_bytes/runtime/7/33/5036` | Control | 22,352 | 19,893 | 0.89× | 45,576 | 42,905 | 0.94× |
| `scalar_bytes/short/0/0/5036` | Candidate | 19,882 | 17,032 | 0.86× | 42,990 | 39,916 | 0.93× |
| `scalar_bytes/short/0/0/5036` | Control | 19,882 | 17,032 | 0.86× | 42,990 | 39,916 | 0.93× |
| `scalar_bytes/short/0/32/5036` | Candidate | 19,943 | 17,093 | 0.86× | 43,051 | 39,977 | 0.93× |
| `scalar_bytes/short/0/32/5036` | Control | 19,943 | 17,093 | 0.86× | 43,051 | 39,977 | 0.93× |
| `scalar_bytes/short/17/47/5036` | Candidate | 8,662 | 8,662 | 1.00× | 31,770 | 31,546 | 0.99× |
| `scalar_bytes/short/17/47/5036` | Control | 8,662 | 8,662 | 1.00× | 31,770 | 31,546 | 0.99× |
| `scalar_bytes/short/17/48/5036` | Candidate | 8,662 | 8,662 | 1.00× | 31,770 | 31,546 | 0.99× |
| `scalar_bytes/short/17/48/5036` | Control | 8,662 | 8,662 | 1.00× | 31,770 | 31,546 | 0.99× |
| `scalar_bytes/short/3/31/5036` | Candidate | 19,943 | 17,093 | 0.86× | 43,051 | 39,977 | 0.93× |
| `scalar_bytes/short/3/31/5036` | Control | 19,943 | 17,093 | 0.86× | 43,051 | 39,977 | 0.93× |
| `scalar_bytes/short/5/32/5036` | Candidate | 19,943 | 17,093 | 0.86× | 43,051 | 39,977 | 0.93× |
| `scalar_bytes/short/5/32/5036` | Control | 19,943 | 17,093 | 0.86× | 43,051 | 39,977 | 0.93× |
| `scalar_bytes/short/7/33/5036` | Candidate | 8,662 | 8,662 | 1.00× | 31,770 | 31,546 | 0.99× |
| `scalar_bytes/short/7/33/5036` | Control | 8,662 | 8,662 | 1.00× | 31,770 | 31,546 | 0.99× |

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

### Staged

| Benchmark | Mul program | V1 exec | Mul exec | Mul / V1 | V1 tx | Mul tx | Mul / V1 |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `staged/EarlyExit/0/0/3/5/construct` | Candidate | 42,469 | 125,664 | 2.96× | 93,385 | 188,952 | 2.02× |
| `staged/EarlyExit/0/0/3/5/construct` | Control | 27,014 | 48,592 | 1.80× | 59,970 | 85,416 | 1.42× |
| `staged/EarlyExit/0/0/3/5/finalize` | Candidate | 105,413 | 129,365 | 1.23× | 156,329 | 192,653 | 1.23× |
| `staged/EarlyExit/0/0/3/5/finalize` | Control | 89,971 | 5,552 | 0.06× | 132,859 | 49,252 | 0.37× |
| `staged/EarlyExit/0/0/3/5/literal` | Candidate | 11,245 | 14,499 | 1.29× | 62,161 | 77,787 | 1.25× |
| `staged/EarlyExit/0/0/3/5/literal` | Control | 2,103 | 2,103 | 1.00× | 23,903 | 23,903 | 1.00× |
| `staged/EarlyExit/0/0/3/5/native` | Candidate | 66,889 | 157,997 | 2.36× | 117,805 | 221,285 | 1.88× |
| `staged/EarlyExit/0/0/3/5/native` | Control | 55,453 | 82,552 | 1.49× | 94,253 | 135,932 | 1.44× |
| `staged/EarlyExit/1/31/3/5/construct` | Candidate | 85,364 | 198,303 | 2.32× | 137,292 | 263,615 | 1.92× |
| `staged/EarlyExit/1/31/3/5/construct` | Control | 69,909 | 105,457 | 1.51× | 103,877 | 143,293 | 1.38× |
| `staged/EarlyExit/1/31/3/5/finalize` | Candidate | 210,093 | 258,604 | 1.23× | 262,021 | 323,916 | 1.24× |
| `staged/EarlyExit/1/31/3/5/finalize` | Control | 194,651 | 65,304 | 0.34× | 237,539 | 109,004 | 0.46× |
| `staged/EarlyExit/1/31/3/5/literal` | Candidate | 11,352 | 14,607 | 1.29× | 63,280 | 79,919 | 1.26× |
| `staged/EarlyExit/1/31/3/5/literal` | Control | 2,210 | 2,210 | 1.00× | 25,022 | 25,022 | 1.00× |
| `staged/EarlyExit/1/31/3/5/native` | Candidate | 157,103 | 314,639 | 2.00× | 209,031 | 379,951 | 1.82× |
| `staged/EarlyExit/1/31/3/5/native` | Control | 145,667 | 310,524 | 2.13× | 184,467 | 363,904 | 1.97× |
| `staged/EarlyExit/7/32/3/5/construct` | Candidate | 342,754 | 634,190 | 1.85× | 399,998 | 710,158 | 1.78× |
| `staged/EarlyExit/7/32/3/5/construct` | Control | 327,299 | 446,425 | 1.36× | 366,595 | 489,589 | 1.34× |
| `staged/EarlyExit/7/32/3/5/finalize` | Candidate | 837,954 | 801,021 | 0.96× | 895,198 | 876,989 | 0.98× |
| `staged/EarlyExit/7/32/3/5/finalize` | Control | 822,512 | 353,961 | 0.43× | 865,400 | 397,661 | 0.46× |
| `staged/EarlyExit/7/32/3/5/literal` | Candidate | 12,010 | 15,274 | 1.27× | 69,254 | 91,242 | 1.32× |
| `staged/EarlyExit/7/32/3/5/literal` | Control | 2,867 | 2,867 | 1.00× | 31,019 | 31,019 | 1.00× |
| `staged/EarlyExit/7/32/3/5/native` | Candidate | 698,350 | 1,254,382 | 1.80× | 755,594 | 1,330,350 | 1.76× |
| `staged/EarlyExit/7/32/3/5/native` | Control | 686,914 | 1,548,713 | 2.25× | 725,714 | 1,602,093 | 2.21× |
| `staged/EarlyExit/8/33/3/5/construct` | Candidate | 385,656 | 706,840 | 1.83× | 443,996 | 784,976 | 1.77× |
| `staged/EarlyExit/8/33/3/5/construct` | Control | 370,201 | 503,256 | 1.36× | 410,581 | 547,504 | 1.33× |
| `staged/EarlyExit/8/33/3/5/finalize` | Candidate | 942,598 | 891,426 | 0.95× | 1,000,938 | 969,562 | 0.97× |
| `staged/EarlyExit/8/33/3/5/finalize` | Control | 927,156 | 396,819 | 0.43× | 970,044 | 440,519 | 0.45× |
| `staged/EarlyExit/8/33/3/5/literal` | Candidate | 12,123 | 15,388 | 1.27× | 70,463 | 93,524 | 1.33× |
| `staged/EarlyExit/8/33/3/5/literal` | Control | 2,980 | 2,980 | 1.00× | 32,216 | 32,216 | 1.00× |
| `staged/EarlyExit/8/33/3/5/native` | Candidate | 788,605 | 1,411,024 | 1.79× | 846,945 | 1,489,160 | 1.76× |
| `staged/EarlyExit/8/33/3/5/native` | Control | 777,169 | 1,755,143 | 2.26× | 815,969 | 1,808,523 | 2.22× |
| `staged/EarlyExit/9/65/3/5/construct` | Candidate | 428,700 | 779,922 | 1.82× | 491,028 | 866,058 | 1.76× |
| `staged/EarlyExit/9/65/3/5/construct` | Control | 413,245 | 560,228 | 1.36× | 457,625 | 608,476 | 1.33× |
| `staged/EarlyExit/9/65/3/5/finalize` | Candidate | 1,047,631 | 982,263 | 0.94× | 1,109,959 | 1,068,399 | 0.96× |
| `staged/EarlyExit/9/65/3/5/finalize` | Control | 1,032,189 | 440,064 | 0.43× | 1,075,077 | 483,764 | 0.45× |
| `staged/EarlyExit/9/65/3/5/literal` | Candidate | 12,374 | 15,643 | 1.26× | 74,702 | 101,779 | 1.36× |
| `staged/EarlyExit/9/65/3/5/literal` | Control | 3,231 | 3,231 | 1.00× | 36,467 | 36,467 | 1.00× |
| `staged/EarlyExit/9/65/3/5/native` | Candidate | 879,074 | 1,568,328 | 1.78× | 941,402 | 1,654,464 | 1.76× |
| `staged/EarlyExit/9/65/3/5/native` | Control | 867,638 | 1,961,954 | 2.26× | 906,438 | 2,015,334 | 2.22× |
| `staged/Shifted/0/0/3/5/construct` | Candidate | 42,469 | 7,324 | 0.17× | 93,385 | 71,640 | 0.77× |
| `staged/Shifted/0/0/3/5/construct` | Control | 27,014 | 48,592 | 1.80× | 59,970 | 85,416 | 1.42× |
| `staged/Shifted/0/0/3/5/finalize` | Candidate | 101,407 | 7,324 | 0.07× | 152,323 | 71,640 | 0.47× |
| `staged/Shifted/0/0/3/5/finalize` | Control | 89,971 | 5,552 | 0.06× | 132,859 | 49,252 | 0.37× |
| `staged/Shifted/0/0/3/5/literal` | Candidate | 11,245 | 7,324 | 0.65× | 62,161 | 71,640 | 1.15× |
| `staged/Shifted/0/0/3/5/literal` | Control | 2,103 | 2,103 | 1.00× | 23,903 | 23,903 | 1.00× |
| `staged/Shifted/0/0/3/5/native` | Candidate | 70,895 | 90,971 | 1.28× | 121,811 | 155,287 | 1.27× |
| `staged/Shifted/0/0/3/5/native` | Control | 55,453 | 82,552 | 1.49× | 94,253 | 135,932 | 1.44× |
| `staged/Shifted/1/31/3/5/construct` | Candidate | 85,364 | 50,359 | 0.59× | 137,292 | 116,035 | 0.85× |
| `staged/Shifted/1/31/3/5/construct` | Control | 69,909 | 105,457 | 1.51× | 103,877 | 143,293 | 1.38× |
| `staged/Shifted/1/31/3/5/finalize` | Candidate | 206,087 | 79,363 | 0.39× | 258,015 | 145,039 | 0.56× |
| `staged/Shifted/1/31/3/5/finalize` | Control | 194,651 | 65,304 | 0.34× | 237,539 | 109,004 | 0.46× |
| `staged/Shifted/1/31/3/5/literal` | Candidate | 11,352 | 6,698 | 0.59× | 63,280 | 72,374 | 1.14× |
| `staged/Shifted/1/31/3/5/literal` | Control | 2,210 | 2,210 | 1.00× | 25,022 | 25,022 | 1.00× |
| `staged/Shifted/1/31/3/5/native` | Candidate | 161,109 | 163,318 | 1.01× | 213,037 | 228,994 | 1.07× |
| `staged/Shifted/1/31/3/5/native` | Control | 145,667 | 310,524 | 2.13× | 184,467 | 363,904 | 1.97× |
| `staged/Shifted/7/32/3/5/construct` | Candidate | 342,754 | 365,480 | 1.07× | 399,998 | 436,484 | 1.09× |
| `staged/Shifted/7/32/3/5/construct` | Control | 327,299 | 446,425 | 1.36× | 366,595 | 489,589 | 1.34× |
| `staged/Shifted/7/32/3/5/finalize` | Candidate | 833,948 | 368,023 | 0.44× | 891,192 | 439,027 | 0.49× |
| `staged/Shifted/7/32/3/5/finalize` | Control | 822,512 | 353,961 | 0.43× | 865,400 | 397,661 | 0.46× |
| `staged/Shifted/7/32/3/5/literal` | Candidate | 12,010 | 7,361 | 0.61× | 69,254 | 78,365 | 1.13× |
| `staged/Shifted/7/32/3/5/literal` | Control | 2,867 | 2,867 | 1.00× | 31,019 | 31,019 | 1.00× |
| `staged/Shifted/7/32/3/5/native` | Candidate | 702,356 | 582,579 | 0.83× | 759,600 | 653,583 | 0.86× |
| `staged/Shifted/7/32/3/5/native` | Control | 686,914 | 1,548,713 | 2.25× | 725,714 | 1,602,093 | 2.21× |
| `staged/Shifted/8/33/3/5/construct` | Candidate | 385,656 | 408,354 | 1.06× | 443,996 | 480,442 | 1.08× |
| `staged/Shifted/8/33/3/5/construct` | Control | 370,201 | 503,256 | 1.36× | 410,581 | 547,504 | 1.33× |
| `staged/Shifted/8/33/3/5/finalize` | Candidate | 938,592 | 410,882 | 0.44× | 996,932 | 482,970 | 0.48× |
| `staged/Shifted/8/33/3/5/finalize` | Control | 927,156 | 396,819 | 0.43× | 970,044 | 440,519 | 0.45× |
| `staged/Shifted/8/33/3/5/literal` | Candidate | 12,123 | 7,474 | 0.62× | 70,463 | 79,562 | 1.13× |
| `staged/Shifted/8/33/3/5/literal` | Control | 2,980 | 2,980 | 1.00× | 32,216 | 32,216 | 1.00× |
| `staged/Shifted/8/33/3/5/native` | Candidate | 792,611 | 652,476 | 0.82× | 850,951 | 724,564 | 0.85× |
| `staged/Shifted/8/33/3/5/native` | Control | 777,169 | 1,755,143 | 2.26× | 815,969 | 1,808,523 | 2.22× |
| `staged/Shifted/9/65/3/5/construct` | Candidate | 428,700 | 451,633 | 1.05× | 491,028 | 527,721 | 1.07× |
| `staged/Shifted/9/65/3/5/construct` | Control | 413,245 | 560,228 | 1.36× | 457,625 | 608,476 | 1.33× |
| `staged/Shifted/9/65/3/5/finalize` | Candidate | 1,043,625 | 454,128 | 0.44× | 1,105,953 | 530,216 | 0.48× |
| `staged/Shifted/9/65/3/5/finalize` | Control | 1,032,189 | 440,064 | 0.43× | 1,075,077 | 483,764 | 0.45× |
| `staged/Shifted/9/65/3/5/literal` | Candidate | 12,374 | 7,727 | 0.62× | 74,702 | 83,815 | 1.12× |
| `staged/Shifted/9/65/3/5/literal` | Control | 3,231 | 3,231 | 1.00× | 36,467 | 36,467 | 1.00× |
| `staged/Shifted/9/65/3/5/native` | Candidate | 883,080 | 722,745 | 0.82× | 945,408 | 798,833 | 0.84× |
| `staged/Shifted/9/65/3/5/native` | Control | 867,638 | 1,961,954 | 2.26× | 906,438 | 2,015,334 | 2.22× |
