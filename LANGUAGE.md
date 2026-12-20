# Mul Language Specification — v0

Mul is a compiled programming language targeting the Multicall4V1 stack-based bytecode interpreter. A Mul program compiles to a raw `bytes` blob accepted by `Multicall4V1.multicall(bytes)`.

---

## 1. Lexical structure

### 1.1 Source encoding
Source files are UTF-8. The compiler accepts a leading UTF-8 BOM. Outside literals and comments, LF and CR are whitespace. LF advances the diagnostic line number.

### 1.2 Whitespace
Space (` `), tab (`	`), and line separators are whitespace. Whitespace separates tokens but is otherwise insignificant.

### 1.3 Comments
- Line comment: `//` to end of line.
- Block comment: `/* ... */`. Block comments do not nest.

### 1.4 Identifiers
Identifiers match `[A-Za-z_][A-Za-z0-9_]*`. Identifiers are case-sensitive. Shadowing of an identifier by an inner declaration is a compile error.

### 1.5 Reserved keywords
```
address      bool         break        bytes        continue
else         export       false        fn           from
halt         if           import       return       revert
sint         struct       true         uint         while
```



### 1.6 Literals

| Kind | Syntax | Notes |
|---|---|---|
| `uint` literal | one or more decimal digits | Decimal only. No `0x`, no underscores. |
| `sint` literal | optional `-`, then one or more decimal digits | Decimal only. Unary minus on a decimal magnitude produces a signed value. |
| `bool` literal | `true` \| `false` | |
| `address` literal | `0x` followed by exactly 40 hex characters | Checksum not enforced. |
| `bytes` literal, hex form | `0x` followed by an even number of hex characters (including zero) | |
| `bytes` literal, text form | `"..."` or `'...'` | UTF-8 encoded bytes of the enclosed text. |

Hex characters are `[0-9a-fA-F]`. A decimal literal defaults to `uint` unless a signed context selects `sint`. A 20-byte hex literal defaults to `address` and can be used as `bytes` where that type is expected. Literal magnitudes must fit the selected type.

### 1.7 Bytes text literals

`bytes` text literals have no escape sequences. Delimiter choice is the only escape mechanism:

- Content containing `"` must be written with `'...'`.
- Content containing `'` must be written with `"..."`.
- Content containing both is not expressible as a single literal; use `concat(a, b)`.

Text-literal length is the byte length of the UTF-8 encoding, not the codepoint count.

---

## 2. Types

### 2.1 Type set

Every Mul value has exactly one type. The complete set of types is:

- **Scalar types**: `uint`, `sint`, `bool`, `address`.
- **Sequence types**: `bytes`, `T[]`, `T[N]`, where `T` is any type and `N` is a compile-time `uint` literal.
- **Composite types**: user-declared `struct`s (§2.6).

There are no type aliases, no narrow-width integers, no `string` type, no references, no pointers.

### 2.2 Serialized value width

The following widths describe the payload of `halt expr;` and `revert expr;`. Integers use big-endian byte order. Composite values concatenate their recursively encoded components without alignment padding. Section 7 describes Solidity ABI encoding and §10.2 describes internal storage.

| Type | Footprint (bytes) |
|---|---|
| `uint` | 32 |
| `sint` | 32 |
| `bool` | 1 |
| `address` | 20 |
| `bytes` | 4 + length |
| `T[N]` | if `T` is fixed-footprint: `N * sizeof(T)`; else: `4 + Σ sizeof(elem_i)` |
| `T[]` | `4 + Σ sizeof(elem_i)` |
| `struct S` | if all fields fixed-footprint: `Σ sizeof(field_i)`; else: `4 + Σ sizeof(field_i)` |

**Fixed-footprint types**: `uint`, `sint`, `bool`, `address`, `T[N]` where `T` is fixed-footprint, `struct S` where every field is fixed-footprint.
**Variable-footprint types**: `bytes`, `T[]`, `T[N]` where `T` is variable-footprint, `struct S` where any field is variable-footprint.

Each variable-footprint value starts with a four-byte little-endian prefix. For `T[]` the prefix counts elements. For `bytes`, variable-footprint fixed arrays and variable-footprint structs it counts the payload bytes following that prefix. Nested prefixes contribute to the enclosing payload size.

### 2.3 Value semantics

Assignment, argument passing and return preserve the value at the time of evaluation. Mutating an array element or struct field affects only the destination, including when the path traverses nested composites. The compiler may share storage until a write requires an independent copy.

For example, after `uint[] a = [1, 2]; uint[] b = a; b[0] = 9;`, reading `a[0]` still produces 1. A function that mutates its parameter likewise leaves its caller's value unchanged.

### 2.4 Scalar types

**`uint`**: unsigned 256-bit integer. Arithmetic is wrapping modulo 2²⁵⁶.
**`sint`**: signed 256-bit integer, two's complement. Arithmetic is wrapping.
**`bool`**: single byte, value `0x00` (false) or `0x01` (true). No other bit patterns are valid; producing one is undefined behavior.
**`address`**: 20-byte Ethereum address. No arithmetic.

### 2.5 `bytes`

The exit encoding is `length(4) || data(length)`.

`length` is a 4-byte little-endian unsigned integer, giving the number of data bytes. The prefix can represent up to 2³²−1 bytes. Available stack space, gas and transaction limits constrain actual values.

### 2.6 Structs

**Declaration**:
```
struct Name {
    Type1 field1;
    Type2 field2;
    ...
}
```

Rules:
- Declared at module top level only.
- May be prefixed with `export` to make importable.
- Field names are unique within a struct.
- Field types can be any type, including other structs and arrays. Recursive field types (`struct A { A x; }`) are a compile error. A dynamic array of self (`struct A { A[] xs; }`) is allowed.
- Field order is the declaration order and is also the ABI tuple order when the struct participates in ABI encode/decode.

**Layout**: serialize fields in declaration order. Variable-footprint structs include a leading payload length (§2.2).

**Construction**: positional, all fields required, in declaration order:
```
Name val = Name(v1, v2, ..., vN);
```

**Field access**: `val.field`.

**Field mutation**: `val.field = expr`. Type of `expr` must match the declared field type exactly.

### 2.7 Arrays

Two array kinds:

- **Fixed-length**: `T[N]`, where `N` is a compile-time `uint` literal ≥ 0.
- **Dynamic-length**: `T[]`.

**Construction**:
```
T[N] a = [e1, e2, ..., eN];        // N elements, all typed T
T[]  b = [e1, e2, ..., eK];        // K elements, all typed T
T[]  empty = T[]();                // empty dynamic array of T
```

Array literals `[...]` require at least one element. The compiler infers the element type from the elements. To construct an empty array, use `T[]()`. The last (outermost) dimension must be dynamic. For example, `uint[2][]()` creates an empty array of pairs. Both `uint[2]()` and `uint[][2]()` are invalid because their outer dimension requires two elements.

**Layout**:
- `T[N]` with fixed-footprint `T`: `N` copies of `sizeof(T)`, contiguous.
- `T[N]` with variable-footprint `T`: `total-length(4) || elem_0 || ... || elem_{N-1}`.
- `T[]`: `element-count(4) || elem_0 || ... || elem_{K-1}`.

**Access**: `a[i]` reads the element at index `i`. Runtime bounds check: index must satisfy `0 ≤ i < len(a)`, else revert. The compiler may omit a check when it can prove the index is in range.

**Mutation**: `a[i] = expr`. Type of `expr` must match `T` exactly.

**Length**: use `len(a)` (§9.1). Returns `uint`. For `T[N]`, compile-time constant `N`. For `T[]`, returns the current element count.

### 2.8 Casts

Function-style syntax: `Type(expr)`. The complete cast table:

| From \ To | `uint` | `sint` | `bool` | `address` | `bytes` |
|---|---|---|---|---|---|
| `uint` | — | reinterpret bits | `x != 0` | forbidden | 32-byte big-endian |
| `sint` | reinterpret bits | — | `x != 0` | forbidden | 32-byte big-endian |
| `bool` | zero-extend to 32 (0 or 1) | zero-extend to 32 (0 or 1) | — | forbidden | 1 byte (0x00 or 0x01) |
| `address` | zero-extend to 32 | zero-extend to 32 | `x != 0` | — | 20 bytes |
| `bytes` | require `len == 32`, reinterpret big-endian | require `len == 32`, reinterpret big-endian | require `len == 1`, `x != 0` | require `len == 20`, reinterpret | — |

Runtime length checks on the `bytes` row revert if not satisfied. Checks are elided at compile time when the `bytes` value's length is known and matches.

Structs and arrays have no scalar casts. They are converted to/from `bytes` only through the ABI encode/decode methods (§7).

There are no implicit conversions; every type change requires an explicit cast.

---

## 3. Operators

### 3.1 Precedence and associativity

The table runs from tightest binding (1) to loosest (12).

| Prec | Operators | Associativity |
|---|---|---|
| 1 | unary `!`, unary `~`, unary `-` | right |
| 2 | `**` | right |
| 3 | `*`, `/`, `%` | left |
| 4 | `+`, `-` (binary) | left |
| 5 | `<<`, `>>` | left |
| 6 | `&` | left |
| 7 | `^` | left |
| 8 | `\|` | left |
| 9 | `<`, `<=`, `>`, `>=` | non-associative |
| 10 | `==`, `!=` | non-associative |
| 11 | `&&` | left |
| 12 | `\|\|` | left |

Non-associative operators cannot be chained: `a < b < c` is a compile error.

### 3.2 Operand types and signedness

| Operator | Accepted operand types | Result type |
|---|---|---|
| `+`, `-`, `*`, `/`, `%`, `**` | `uint × uint` or `sint × sint` | same as operands |
| `<`, `<=`, `>`, `>=` | `uint × uint` or `sint × sint` or `address × address` (address unsigned) | `bool` |
| `==`, `!=` | any two operands of the same type | `bool` |
| `&`, `\|`, `^` | `uint × uint`, `sint × sint`, or `bool × bool` | same as operands |
| `<<`, `>>` | `uint × uint` or `sint × sint`; shift count in low 8 bits | same as first operand |
| `~` (unary) | `uint`, `sint`, `bool` | same |
| `!` (unary) | `bool` | `bool` |
| `-` (unary) | `sint` | `sint` |
| `&&`, `\|\|` | `bool × bool` | `bool`, short-circuit |

Mixing `uint` and `sint` in a binary operator is a compile error. Explicit cast required.

`/` and `%` on `sint` are signed. `>>` on `sint` is arithmetic (sign-extending). Bitwise operators on `sint` and `uint` are bit-level identical.

All integer arithmetic is wrapping modulo 2²⁵⁶. Division by zero and modulo by zero revert.

### 3.3 Constant folding

The compiler may evaluate pure expressions at compile time using the same 256-bit wrapping rules as runtime execution. For example, `0 - 1` in a `uint` context gives 2²⁵⁶−1. Evaluating `1 / 0` or `1 % 0` reverts even when both operands are constants. Short-circuited operands remain unevaluated. Folding a result must preserve required calls, failures and their order.

---

## 4. Statements

Statements are terminated by `;` unless enclosed in a block.

### 4.1 Declaration

```
Type name = expr;
```

Every declaration requires an initializer. There are no uninitialized variables.

### 4.2 Tuple-binding declaration

```
(Type1 name1, Type2 name2, ..., TypeN nameN) = callLike;
```

Valid only when the RHS is a call to `call`, `create`, `create2`, a user-defined function with a tuple return, or a `.decode(...)` method call on an ABI item / tuple signature whose output arity is N.

### 4.3 Assignment

```
lvalue = expr;
```

Where `lvalue` is:
```
lvalue = ident { "." ident | "[" expr "]" }
```

`lvalue` chains combine field access `.name` and index `[expr]` segments in any order, resolved left to right on a live variable. RHS type must match the resolved lvalue type exactly.

### 4.4 Expression statement

```
expr;
```

Any well-typed expression may stand alone as a statement, including `42;`, `a + b;`, `Order(maker, amount);` and `(uint8).decode(raw);`. The statement supplies no expected result type. Normal name resolution and type checking apply.

Execution evaluates the expression and discards all results, including tuple results. Calls that return no value are also valid. Discarding a result preserves evaluation order, short-circuiting, side effects and runtime checks. For example, `(uint8).decode(raw);` reverts on invalid input even though the decoded value is unused.

### 4.5 Block

```
{ statement* }
```

Blocks introduce a new scope. Variables declared in a block are live only within that block.

### 4.6 `if` / `else`

```
if (cond) { ... }
if (cond) { ... } else { ... }
if (cond) { ... } else if (cond) { ... } else { ... }
```

`cond` must have type `bool`.

### 4.7 `while`

```
while { ... }
```

`while` takes no header condition. Execution repeats the body until control leaves the loop. Loop exit conditions are expressed with `if (cond) { break; }` inside the body.

### 4.8 `break` and `continue`

```
break;
continue;
```

Valid only inside a `while` body, referring to the innermost enclosing loop. `break` exits the loop; `continue` starts the next iteration at the beginning of the body.

### 4.9 `return` (function-level)

```
return;
return expr;
return (expr1, expr2, ..., exprN);
```

`return` exits the enclosing function and delivers value(s) to the caller. It is valid only inside a function body.

- `return;` — valid only when the enclosing function has no return type.
- `return expr;` — valid when the enclosing function has a single-type return; `expr`'s type must match.
- `return (expr1, ..., exprN);` — valid when the enclosing function has a tuple return of arity `N`; each `expr_i`'s type must match the corresponding return-slot type in order.

### 4.10 `halt` (multicall-level)

```
halt;
halt expr;
```

`halt` corresponds to the Multicall4 `RETURN` opcode. It terminates the entire program and delivers a single byte range as the multicall's return data. Valid anywhere in the program, at any call depth.

- `halt;` — halts with empty return data.
- `halt expr;` serializes one expression according to §2.2. For instance, `halt "Mul";` delivers `0x030000004d756c`. The Solidity caller receives this payload as the content of the outer `bytes` return value. Halting with an ABI-encoded `bytes` value also includes the Mul length prefix.

If a program falls off the end of its top-level statements without executing an explicit `halt` or `revert`, execution ends as if `halt;` had been executed. See §10.3.

### 4.11 `revert` (multicall-level)

```
revert;
revert expr;
```

`revert` corresponds to the Multicall4 `REVERT` opcode. It terminates the entire program and reverts the transaction. Valid anywhere in the program, at any call depth.

- `revert;` — reverts with empty revert data.
- `revert expr;` — reverts with the raw byte encoding of `expr`. Single-expression rule identical to `halt`.

---

## 5. Expressions

### 5.1 Primary expressions

- Literals (§1.6)
- Identifier references
- Parenthesized expressions `( expr )`
- Struct construction `StructName(arg1, ..., argN)`
- Array literals `[e1, ..., eN]`
- Empty-array constructor `T[]()`

### 5.2 Postfix expressions

- Field access: `expr . ident`
- Index: `expr [ expr ]`
- Function call: `ident ( args )`
- ABI method invocation (§7)

### 5.3 Unary and binary operators

Per §3.

### 5.4 Casts

A scalar cast takes exactly one expression. For example, `bool(callvalue())` tests whether the value is nonzero. The target must be `uint`, `sint`, `bool`, `address` or `bytes`. See §2.8 for allowed conversions and length checks.

---

## 6. Functions

### 6.1 Declaration

```
[export] fn name(paramList) [-> returnSpec] { body }

paramList  ::= (Type ident) ("," Type ident)*
returnSpec ::= Type
             | "(" Type ident ("," Type ident)* ")"
```

Functions are declared at module top level. Nested function definitions are not permitted.

- `export`: makes the function importable from other modules.
- Absence of `->` means the function returns no value.
- Single-type return: `-> uint`.
- Tuple return: `-> (uint a, bytes b)`.
- Parameters are passed by value (§2.3).

### 6.2 Function calls

Direct call: `name(arg1, arg2, ...)`.
Qualified call to imported function: `module.name(arg1, arg2, ...)`.

Argument types must match parameter types exactly. No implicit conversions.

### 6.3 Overloading

Multiple functions in the same module may share a name if their parameter type lists differ. Resolution at each call site is by exact match against the argument types. Ambiguous or zero-match calls are compile errors.

### 6.4 Forward references and mutual recursion

Function declarations are collected across the module before any body is compiled. Any function may call any other function in the same module regardless of declaration order.

### 6.5 Recursion

Direct and mutual recursion are permitted. Each active invocation has its own logical parameters, locals and return destination. Available gas, call frames, temporary storage and live data limit recursion. There is no fixed portable recursion depth. Bound recursion on runtime input, as in [factorial.mul](examples/factorial.mul).

### 6.6 Calling convention

Arguments are evaluated left to right. A function returns its results in declaration order. A void function can return explicitly or reach the end of its body. A `halt` or `revert` inside any function terminates the entire Mul invocation.

The following details describe the current compiler. They are internal to one compiled program.

1. For an ordinary out-of-line call, the caller fills the shared argument slots, saves any required caller frame, sets the return link and jumps to the function.
2. The callee preserves the link and frame position and binds its parameters. Nested calls can reuse the shared argument slots.
3. The callee places results in those slots and jumps to the saved continuation. The caller restores its frame, preserves live results and can reclaim temporary storage.

The compiler may inline a call, reuse a continuation for a tail call or turn eligible recursive scalar computations into loops. These transformations preserve observable results and side effects. See §10.2 for the register layout.

---

## 7. ABI

The `call` builtin accepts raw `bytes`. ABI item references and anonymous tuple signatures provide typed encoding and decoding. These receivers support the language’s only method-call syntax.

### 7.1 ABI JSON imports

A `.json` file containing a Solidity ABI is imported by an `import` statement:

```
import erc20 from "erc20.json";
```

- Path rules per §8.
- File contents must be a JSON array of ABI item objects per the Solidity ABI JSON specification (`type`, `name`, `inputs`, `outputs`, `stateMutability`). Wrapped artifact forms are rejected.
- The imported identifier (`erc20`) is a compile-time namespace of ABI items. It is not a value; it cannot be stored in a variable, passed to a function, or otherwise used except as the head of an ABI item reference (§7.2).

Supported ABI item `type` values:
- `function` — encode calldata, decode return data.
- `constructor` — encode initcode arguments.
- `error` — encode or decode revert data.

ABI items with `type` in `{event, fallback, receive}` are parsed but not usable v0; referencing them is a compile error.

### 7.2 ABI item reference

Syntax:

```
namespace "." name "(" [ solType ("," solType)* ] ")"
```

Where:
- `namespace` is an identifier bound to a `.json` import.
- `name` is the function, error, or `constructor` name.
- The parenthesized list is the Solidity **input** signature.

`solType` is Solidity ABI type syntax (`uint256`, `int128`, `address`, `bool`, `bytes`, `string`, `bytes4`, `uint256[]`, `(address,uint256)`, `(address,uint256)[]`, and so on). Additionally, a Mul struct name that is in scope is a valid `solType` and is expanded to the tuple of its ABI-encoded field types.

The compiler resolves the reference at compile time by matching the input signature against the entries in the namespace. Compile errors:
- `name` not present in the namespace.
- No entry with matching input signature (error message lists available signatures for that name).
- Duplicate matches (should not occur in a valid Solidity ABI).

Once resolved, the reference is a compile-time handle whose outputs, kind, and canonical signature are known. It has no runtime representation and can appear only as the receiver of `.encode`, `.decode`, or `.selector` (§7.4).

### 7.3 Anonymous tuple signature

Syntax:

```
"(" [ solType ("," solType)* ] ")"
```

An anonymous tuple signature has no function name and no selector. It represents a raw ABI tuple type used for encoding or decoding argument groups outside a function context.

Compile-time handle only; no runtime representation. Can appear only as the receiver of `.encode` or `.decode` (§7.4). `.selector` on a tuple signature is a compile error.

### 7.4 Methods on ABI receivers

An **ABI receiver** is either an ABI item reference (§7.2) or an anonymous tuple signature (§7.3). Three methods:

**`.encode(v1, v2, ..., vN)` → `bytes`**

Encodes the argument values per the Solidity ABI, using the receiver's input signature as the tuple type.

- Arity: exactly N arguments matching the receiver's slot count.
- Types: each `v_i` must be **compatible** with slot `i` per §7.5.
- For ABI function items, the encoding is prefixed with the 4-byte selector.
- For `constructor` items and anonymous tuple signatures, no selector is prefixed.
- For `error` items, the encoding is prefixed with the 4-byte selector (as required by Solidity error ABI).

**`.decode(bytes b)` → typed result**

Decodes `b` per the receiver's output signature (for `function`; input signature for `error` and tuple sig).

- The result type is determined by the destination variable(s) at the call site:
  - Single-variable destination `T x = ...decode(b);`: the receiver's output arity must be 1 and its single output type must be compatible with `T` (§7.5).
  - Tuple-binding destination `(T1 x1, ..., TN xN) = ...decode(b);`: arity must match; each `Ti` must be compatible with output slot `i`.
- Function outputs and anonymous tuples start at the first byte. An error requires its four-byte selector followed by its encoded arguments.
- Decoding is strict and recursive. Each dynamic offset must identify the next tail in declaration order, relative to its enclosing head. For a dynamic array the element head begins immediately after its count. Gaps, overlapping or reordered tails, truncated values and trailing bytes cause a revert.
- Scalar words must have canonical high bits. Fixed bytes and dynamic byte payloads must have zero right padding. The decoder checks the entire value even if the program uses only one field.
- Array counts must fit in 32 bits. Arrays of zero-width elements also require enough addressable space and remaining gas for the expanded representation. A small encoded payload can therefore revert on resource limits.

**`.selector` → `bytes`** (property, no parens)

Returns the 4-byte selector `keccak256(canonicalSignature)[0:4]`. Computed at compile time. Only valid on ABI item references whose kind is `function` or `error`; a compile error on `constructor` items and on anonymous tuple signatures.

Methods on ABI receivers are the only method-call syntax in the language. No user-defined methods exist.

### 7.5 Boundary compatibility

The width N in `uintN` and `intN` counts bits. In `bytesN` it counts bytes. The compiler may omit checks proven redundant.

| Mul source type | Compatible ABI slots | Required representation |
|---|---|---|
| `uint` | `uintN` for N ∈ {8, 16, ..., 256} | `0 ≤ x < 2^N`, zero-extended |
| `sint` | `intN` for N ∈ {8, 16, ..., 256} | `-2^(N-1) ≤ x < 2^(N-1)`, sign-extended |
| `bool` | `bool` | word equal to 0 or 1 |
| `address` | `address` | high 12 bytes zero |
| `bytes` | `bytes`, `string` | length and right-padded payload, treated as bytes |
| `bytes` | `bytesN` for N ∈ {1, ..., 32} | exactly N bytes, left-aligned with zero right padding |
| `struct S` | tuple slot `(T1, ..., TK)` where fields of `S` are compatible with `T1, ..., TK` in order | recursively per field |
| `T[N]` | `U[N]` where `T` compatible with `U` | recursively per element |
| `T[]` | `U[]` where `T` compatible with `U` | recursively per element |

Type-shape mismatches (e.g. passing `bytes` for a `uint256` slot) are compile errors at the `.encode` / `.decode` call site.

Failed runtime checks revert the entire Multicall4 program.

### 7.6 ABI encoding rules

Follows the Solidity ABI Version 2 specification exactly. Notable consequences:

- Top-level tuple wrapping is applied per Solidity: `.encode(a, b)` on receiver `(A, B)` produces the same bytes as `.encode(x)` on receiver `((A, B))` when both are fully static, but differs when any component is dynamic (the single-slot dynamic tuple adds an offset pointer).
- Dynamic types (`bytes`, `string`, `T[]`, fixed arrays of dynamic elements and tuples containing dynamic components) are encoded head-tail with 32-byte offset pointers.
- Fixed-size types are encoded inline in the head.

### 7.7 Return-data lifecycle

`call` returns `(bool, bytes)`. The bytes contain the target’s raw return or revert data. Check the flag before choosing a decoder. A failed call does not automatically revert the enclosing program. To propagate a failure, use `if (!ok) { revert reply; }`. The resulting Mul revert payload includes the four-byte length prefix (§2.2).

`create` and `create2` return `(bool, address)` (§9.3). The address is zero on failure.

---

## 8. Modules

### 8.1 Module unit

A Mul module is a single `.mul` file. Modules are the only unit of code organization; there are no packages, namespaces, or sub-modules within a file.

### 8.2 `import`

```
import <name> from "path";
```

`<name>` is a single identifier that becomes the namespace under which the imported file's contents are addressed in the importing module. Exactly one name per `import` — Mul does not support cherry-picking individual symbols, glob imports, `as` renames, or default-import shorthand. To pull in multiple files, use multiple `import` statements.

Behavior depends on the file extension of the `path`:

- **`.mul`**: Mul module import. `<name>` binds the target module's namespace of `export`ed functions and `export struct`s. Symbols are addressed as `name.symbol`.
- **`.json`**: ABI import per §7.1. `<name>` binds the target file's ABI namespace, accessed per §7.2.

Any other file extension is a compile error.

### 8.3 Path rules

- Paths are relative to the importing file's directory.
- The `.mul` or `.json` extension is required in the path string.
- Paths are case-sensitive regardless of host filesystem.
- Path separator is `/`. Backslashes are a compile error.

The file compiler normalizes `.` and `..` components. Parent imports can leave the entry directory. With `--import-root DIR`, the entry and imported files must resolve to regular files within DIR. The driver counts the entry and imported Mul and ABI files against its input budgets. It loads each normalized import key once. The maximum nested Mul import depth is 64. See the [CLI options](README.md#cli).

### 8.4 Cyclic imports

Import graph cycles are compile errors. Since `.json` files cannot import, cycles are only possible between `.mul` files.

### 8.5 Exports

Only declarations marked `export` are importable:

```
export fn f(...) { ... }
export struct Order { ... }
```

Unmarked declarations are module-local.

### 8.6 Compilation and import roles

Every `.mul` file can be compiled directly and can also be imported. There is no language-level distinction between "executable" and "library" files — those are informal labels for whether the author included top-level statements. A file with no top-level statements, when compiled, is a valid program that executes an implicit `halt;` immediately.

When the compiler is invoked on file `F`:

- `F`'s top-level statements form the program body and execute in source order (§10.3).
- Every module imported by `F` (directly or transitively) contributes only its `export`ed declarations. Top-level statements in imported modules are not executed.

By convention, files intended as reusable code omit top-level statements; files intended as entry points contain them. The compiler enforces no rule beyond the above.

---

## 9. Builtins

Builtins are functions the language provides directly. Their names are reserved.

### 9.1 Sequence operations

Applies to `bytes`, `T[]`, `T[N]` as noted.

**`len(seq) → uint`**
Returns the element count for arrays or the byte length for `bytes`. A known length may be folded while preserving evaluation of the argument.

**`concat(a, b) → same type as arguments`**
Both arguments must have the same top-level type. Concatenates them, producing a new value.
- `concat(bytes, bytes) → bytes`: concatenates data, sums lengths.
- `concat(T[], T[]) → T[]`: concatenates elements, sums element counts.
- Not defined for `T[N]` (fixed arrays cannot grow).
- Binary only. For three or more values, chain: `concat(concat(a, b), c)`.

**`slice(seq, uint start, uint length) → bytes or T[]`**
Returns a copy of a subrange.
- For `bytes`: `start` and `length` are byte offsets. Runtime bounds check: `start + length ≤ len(seq)`.
- For `T[]` and `T[N]`: `start` and `length` are element indices. Runtime bounds check as above. Returns `T[]`.
- Bounds checks are elided when arguments are compile-time constants known to be in range.

**`push(T[] a, T x) → void`**
Appends `x` to the dynamic array `a`. Increases its length by one. Requires a writable dynamic array.

**`pop(T[] a) → void`**
Removes the last element of `a`. Reverts if `a` is empty. Decreases its length by one. Requires a writable dynamic array.

### 9.2 Hashing

**`keccak(bytes data) → bytes`**
Returns the 32-byte Keccak-256 digest of the contents of `data`. The input excludes the Mul length prefix. The compiler can compute the digest at compile time when it knows the input bytes. For runtime inputs, it evaluates the operand once and hashes its contents with Multicall4 `SHA3`. If evaluation reverts, the revert propagates even when the digest would be discarded.

| Expression | Payload delivered by Mul |
|---|---|
| `halt keccak(data);` | A framed `bytes` value, with the four-byte little-endian length `20 00 00 00` (hex) followed by the digest |
| `halt uint(keccak(data));` | The same digest as a raw 32-byte word, with no prefix |

The same framing rules apply to `revert`. Neither form changes the bytes being hashed.

### 9.3 External calls and deployment

**`call(address to, uint value, bytes data) → (bool success, bytes returnData)`**
Uses Multicall4 `CALL`.

**`create(uint value, bytes initcode) → (bool success, address deployedAddress)`**
Uses Multicall4 `CREATE`. On failure, `deployedAddress` is `0x0000000000000000000000000000000000000000`.

**`create2(bytes salt, uint value, bytes initcode) → (bool success, address deployedAddress)`**
Uses Multicall4 `CREATE2`. `salt` must be exactly 32 bytes; enforced by runtime `len(salt) == 32` check (elided when known). On failure, `deployedAddress` is zero.

### 9.4 Environment queries

Each maps to a single Multicall4 opcode, taking no arguments.

| Signature | Opcode |
|---|---|
| `self() → address` | `ADDRESS` |
| `caller() → address` | `CALLER` |
| `origin() → address` | `ORIGIN` |
| `callvalue() → uint` | `CALLVALUE` |
| `gasprice() → uint` | `GASPRICE` |
| `chainid() → uint` | `CHAINID` |
| `number() → uint` | `NUMBER` |
| `timestamp() → uint` | `TIMESTAMP` |
| `basefee() → uint` | `BASEFEE` |
| `coinbase() → address` | `COINBASE` |
| `prevrandao() → uint` | `PREVRANDAO` |
| `gaslimit() → uint` | `GASLIMIT` |
| `gas() → uint` | `GAS` |

### 9.5 Account queries

| Signature | Opcode |
|---|---|
| `balance(address a) → uint` | `BALANCE` |
| `extcodesize(address a) → uint` | `EXTCODESIZE` |
| `extcodehash(address a) → bytes` | `EXTCODEHASH`; result is always 32 bytes |
| `extcodecopy(address a, uint offset, uint length) → bytes` | `EXTCODECOPY`; result length is `length` |
| `blockhash(uint n) → bytes` | `BLOCKHASH`; result is always 32 bytes, zero when out of range |

---

## 10. Runtime model

### 10.1 Compilation target

The compiler emits a byte sequence acceptable to `Multicall4V1.multicall(bytes)`. Every emitted byte is either an opcode from the Multicall4V1 opcode set or an inline operand of a preceding opcode.

### 10.2 Stack layout

Multicall4V1 exposes one untyped byte stack. The compiler can emit simple exits directly. For general programs, an initial `PUSH` reserves a register area at the base of that stack. Each register is 32 bytes. The heap pointer initially points just beyond the reserved area.

| Byte offset from the stack base | Purpose |
| --- | --- |
| 0 | Heap pointer (`HP`), the next free position |
| 32 | Scratch space |
| 64 | Return link (`LINK`) |
| 96 | Saved frame position (`FRAME`) |
| 128 onward | Shared argument and result slots, followed by local and temporary registers |

The heap is a region of the same V1 stack. Registers can hold scalar words or offsets to data in that region. An internal byte buffer typically has a 32-byte length followed by its data. Arrays and records can use a count and word-sized slots pointing to nested values or holding scalars. The compiler reuses temporary registers and reclaims heap space when live values permit it. These internal offsets and lengths are private to the invocation.

At exit the program produces the compact payload in §2.2. V1 program indices, offsets and sizes use 32-bit fields. Gas and memory costs can limit execution well before those fields are exhausted.

### 10.3 Program lifecycle

The compiler takes one entry file and resolves its imports (§8.6). Declarations are available before execution. Entry statements run in source order. An entry containing declarations alone halts with an empty payload.

Top-level variable declarations introduce module-scope variables live for the entire program execution. They are visible to subsequent top-level statements but not to function bodies (functions capture no ambient state — arguments only, per §6).

A compiled Mul program executes as a single Multicall4 program. Each invocation starts with an empty V1 stack. Successful external calls can change persistent contract state. Reverting the enclosing invocation rolls back those changes.

### 10.4 Halting and error propagation

- Explicit `halt` at any point halts execution and delivers a value via `RETURN`.
- Explicit `revert` at any point halts execution and reverts the transaction.
- Runtime check failures (bounds, length assertions, boundary checks in `.encode` / `.decode`, division by zero, empty `pop`, etc.) revert the transaction.
- Falling off the end of the top-level program is equivalent to executing `halt;`.
- `return` inside a function unwinds only that function's frame; it cannot halt the program (use `halt` for that).

---

### 10.5 Compiler limits

The compiler rejects input that exceeds any of these fixed limits. A value exactly at a limit is allowed if it meets the other checks.

| Check | Maximum | What counts |
|---|---:|---|
| Parser nesting | 64 | Active syntax contexts, including enclosing statements and expressions. The parser also checks type and expression tree height and the length of postfix chains. |
| Mul import depth | 64 | Nested `.mul` imports along the active chain, excluding the entry file. Completed sibling imports and JSON files add no levels. |
| ABI nesting | 64 | Array dimensions and tuple or struct edges along one path from a top-level parameter. A scalar starts at depth zero. |
| ABI expansion per source signature | 16,384 nodes | Sum of all expanded parameter types in a single signature. |
| Compilation-wide ABI expansion | 524,288 nodes | All source signature occurrences across modules plus imported JSON ABI layouts. Each compilation starts with a fresh budget. |

Each scalar, array dimension and tuple or struct contributes one node. A fixed array counts its element type once regardless of length. For example, `uint256[100]` costs two nodes. Repeated uses of a struct count its expanded fields each time, even when the compiler reuses a layout. Imported JSON entries count inputs and, for functions, outputs. Reusing the same resolved JSON file does not load it again.

Excessive syntax produces a parse diagnostic. The enclosing statement and expression already use two contexts in `halt (1);`, so at most 62 nested pairs of parentheses fit around the literal. Import resolution reports an excessive chain at the offending import. ABI analysis reports invalid JSON ABI layouts at import and excessive source expansion at the signature that exceeds the limit.

The CLI options `--max-source-files` and `--max-source-bytes` bound the number and total size of input files, including the entry file. Raising either input budget cannot raise the fixed compiler limits. Runtime gas pays for execution after compilation and does not affect these checks.

---

## 11. Grammar (EBNF)

```
program        = { topItem } ;
topItem        = topDecl | stmt ;
topDecl        = importDecl | structDecl | fnDecl ;

importDecl     = "import" ident "from" stringLit ";" ;

structDecl     = [ "export" ] "struct" ident "{" fieldDecl { fieldDecl } "}" ;
fieldDecl      = type ident ";" ;

fnDecl         = [ "export" ] "fn" ident "(" [ paramList ] ")"
                 [ "->" returnSpec ] block ;
paramList      = type ident { "," type ident } ;
returnSpec     = type
               | "(" type ident { "," type ident } ")" ;

block          = "{" { stmt } "}" ;

stmt           = block
               | decl ";"
               | tupleDecl ";"
               | assign ";"
               | exprStmt ";"
               | ifStmt
               | whileStmt
               | "break" ";"
               | "continue" ";"
               | returnStmt ";"
               | haltStmt ";"
               | revertStmt ";" ;

decl           = type ident "=" expr ;
tupleDecl      = "(" type ident { "," type ident } ")" "=" expr ;
assign         = lvalue "=" expr ;
lvalue         = ident { "." ident | "[" expr "]" } ;
exprStmt       = expr ;

ifStmt         = "if" "(" expr ")" block [ "else" ( ifStmt | block ) ] ;
whileStmt      = "while" block ;
returnStmt     = "return" [ expr | "(" expr { "," expr } ")" ] ;
haltStmt       = "halt"   [ expr ] ;
revertStmt     = "revert" [ expr ] ;

scalarType     = "uint" | "sint" | "bool" | "address" | "bytes" ;
type           = ( scalarType | qualIdent )
                 { arraySuffix } ;
arraySuffix    = "[" [ uintLit ] "]" ;
qualIdent      = ident { "." ident } ;

expr           = orExpr ;
orExpr         = andExpr { "||" andExpr } ;
andExpr        = eqExpr { "&&" eqExpr } ;
eqExpr         = relExpr [ ( "==" | "!=" ) relExpr ] ;
relExpr        = bitOrExpr [ ( "<" | "<=" | ">" | ">=" ) bitOrExpr ] ;
bitOrExpr      = bitXorExpr { "|" bitXorExpr } ;
bitXorExpr     = bitAndExpr { "^" bitAndExpr } ;
bitAndExpr     = shiftExpr { "&" shiftExpr } ;
shiftExpr      = addExpr { ( "<<" | ">>" ) addExpr } ;
addExpr        = mulExpr { ( "+" | "-" ) mulExpr } ;
mulExpr        = powExpr { ( "*" | "/" | "%" ) powExpr } ;
powExpr        = unaryExpr [ "**" powExpr ] ;
unaryExpr      = { "!" | "~" | "-" } postfixExpr ;
postfixExpr    = primary { "." ident
                         | "[" expr "]"
                         | "(" [ argList ] ")"                  ; function/struct call
                         | "." ( "encode" "(" [ argList ] ")"
                               | "decode" "(" expr ")"
                               | "selector" )                    ; ABI methods
                         } ;
primary        = literal
               | qualIdent
               | "(" expr ")"
               | arrayLit
               | scalarCast
               | emptyArrayLit
               | abiTupleSig ;
scalarCast     = scalarType "(" expr ")" ;
arrayLit       = "[" expr { "," expr } "]" ;
emptyArrayLit  = type "[" "]" "(" ")" ;
abiTupleSig    = "(" [ solType { "," solType } ] ")" ;

argList        = expr { "," expr } ;

; ABI item references — only appear syntactically as postfix `.name(solTypes)` on
; an identifier bound to a `.json` import. Grammatically indistinguishable from a
; qualified call; semantic pass resolves the head identifier.

solType        = ident                                             ; Mul struct name, or Solidity type keyword
               { "[" [ decDigits ] "]" }
               | "(" [ solType { "," solType } ] ")"               ; tuple
                 { "[" [ decDigits ] "]" } ;

literal        = uintLit | boolLit | addressLit | bytesLit ;
uintLit        = decDigits ;
boolLit        = "true" | "false" ;
addressLit     = "0x" hexDigit^40 ;
bytesLit       = hexBytesLit | textBytesLit ;
hexBytesLit    = "0x" ( hexDigit hexDigit )* ;
textBytesLit   = '"' dqBytesChar* '"' | "'" sqBytesChar* "'" ;
dqBytesChar    = any UTF-8 character except '"' ;
sqBytesChar    = any UTF-8 character except "'" ;

decDigits      = digit { digit } ;
digit          = "0" .. "9" ;
hexDigit       = digit | "a" .. "f" | "A" .. "F" ;
stringLit      = textBytesLit ;

ident          = identStart { identCont } ;
identStart     = "A".."Z" | "a".."z" | "_" ;
identCont      = identStart | digit ;
```
