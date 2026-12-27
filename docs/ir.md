# LTVM IR reference

The IR describes one contract: its functions and the cells they use. `ltvm show` prints it, `ltvm build` compiles it to
bytecode. The text and the Rust types in the `ltvm` crate describe the same structure.

- [Example](#example)
- [Module](#module)
- [Values](#values)
- [Blocks](#blocks)
- [Instructions](#instructions)
- [Exits](#exits)
- [Errors and handlers](#errors-and-handlers)
- [Types](#types)
- [Code that is not understood](#code-that-is-not-understood)
- [Verifier](#verifier)
- [Compiling to bytecode](#compiling-to-bytecode)

## Example

This function reads a flag from a cell. If the flag is set, it returns the next 8 bits as a number, otherwise 0.

```text
fn f0 {
b0(v0):
    v1 = ctos v0
    v2, v3 = ldu v1, 1
    if v2 then b1() else b2()
b1():
    v4, v5 = ldu v3, 8
    jump b3(v4)
b2():
    v6 = pushint_4 0
    jump b3(v6)
b3(v7):
    return v7
}
```

`b1` uses `v3`, which is defined in `b0`. `b3` is reached from two blocks with different values, so it takes a parameter.

## Module

A module is a list of cells followed by a list of functions.

```text
cell0 = x{FF00} cell1
cell1 = x{B0CDD7C22_}

fn f0 {
...
}

fn f1 = method 0 {
...
}
```

| Text                        | Meaning                                                                  |
|-----------------------------|--------------------------------------------------------------------------|
| `cell0 = x{FF00} cell1`     | a cell: its bits, then the cells it refers to                            |
| `cell0 = library x{...}`    | an exotic cell with its kind                                             |
| `fn f0 {`                   | a function without a method number                                       |
| `fn f1 = method 0 {`        | a function with method number 0                                          |
| `unknown methods`           | the method table was not read completely, the contract may have more functions |

`f0` is the entry. Every run of the contract starts there. In contracts built by the TON compilers it looks up the
requested method:

```text
fn f0 {
b0(v0):
    setcp 0
    method v0 else b1()
b1():
    throw 11 with v0
}
```

Method 0 receives internal messages, method -1 receives external messages. Get methods have the numbers that the compiler
derived from their names.

Cells, functions and blocks are numbered from 0 without gaps, in the order they appear in the text.

Bits are written in the TON notation: `x{AB}` is 8 bits, `x{B0CDD7C22_}` ends with a completion tag.

## Values

A value is written `v` and a number. It is defined once and never changes. The number is unique within its function.
Numbers can have gaps.

A list of values stands for a part of the TVM stack. The last value is the top.

The IR has no instructions that move values on the stack, such as `XCHG`, `PUSH`, `POP` and `DROP`. The lifter removes
them and the compiler inserts them again.

## Blocks

A block has parameters, instructions and one exit. Control enters a block only at its start.

```text
b1(v2, v3) catch b4(v0):
```

- `v2, v3` are the parameters.
- `catch b4(v0)` names the error handler of the block. It is optional.

A block can use its parameters, the results of its own instructions and every value defined in a block that dominates it.

The parameters of the first block are the arguments of the function. They are taken from the top of the stack. Values
below them stay in place.

## Instructions

```text
v4, v5 = ldu v2, 32
```

The results stand on the left, then the name, the input values and the constants.

Names follow the TVM instruction set in lower case. An instruction with several encodings has one name for each:
`pushint_4`, `pushint_8`, `pushint_16`, `pushint_long`. The full list is in
[crates/ltvm-asm/src/operations](../crates/ltvm-asm/src/operations).

| Constant    | Meaning                                             | Example                     |
|-------------|-----------------------------------------------------|-----------------------------|
| `32`, `-1`  | a number                                            | `v4, v5 = ldu v2, 32`       |
| `c4`        | a control register                                  | `v1 = pushctr c4`           |
| `x{AB}`     | bits written into the instruction                   | `v1 = pushslice x{AB}`      |
| `cell0`     | a cell of the module                                | `v1 = pushref cell0`        |
| `f3`        | a function that is called or used as a value        | `callref v0, f3`            |

A function is called with `calldict` or `callref`. `calldict` finds the function in the method table, so the function needs
a method number. `callref` refers to its code directly.

The registers `c0`, `c1` and `c2` hold return points and error handlers. In the IR these are exits and `catch`, so an
instruction that names one of the three registers is rejected.

## Exits

| Text                                        | Effect                                                                        |
|---------------------------------------------|-------------------------------------------------------------------------------|
| `return v3`                                 | returns to the caller with these values                                       |
| `return only v3`                            | the same, and the rest of the stack is empty                                  |
| `return alt v3`                             | returns to `c1`. At the top level the contract ends with exit code 1          |
| `throw 130`                                 | throws an error with this code                                                |
| `throw 130 with v3`                         | throws an error with this code and an argument                                |
| `throw v2`                                  | throws an error with a code computed at run time                              |
| `jump b2(v3)`                               | goes to `b2`, whose parameter becomes `v3`                                    |
| `if v3 then b1() else b2()`                 | goes to `b1` if `v3` is not 0, otherwise to `b2`                              |
| `repeat v3 in b1() then b2()`               | goes to `b1` if `v3` is greater than 0, otherwise to `b2`                     |
| `dictuget v0, v1, v2 then b1() else b2()`   | runs the instruction, goes to `b1` on success and to `b2` on failure          |
| `method v3 with v0 else b2()`               | goes to the function with method number `v3`, or to `b2` if there is none     |
| `run v3 with v0`                            | runs a continuation that is a value. It returns to the caller                 |
| `run v3 with v0 then f2`                    | the same, and `f2` continues with the stack that it leaves                    |
| `unreachable`                               | the last instruction calls a function that never returns                      |

`repeat` adds one argument in front of the ones written: the first parameter of its body block is the counter minus 1. A
loop goes back to `repeat` with that value.

An instruction with two outcomes adds its results after the arguments written in the target. In
`dictuget ... then b1(v5) else b2()` the block `b1` has two parameters: `v5` and the slice that was found.

## Errors and handlers

An error in a block without `catch` ends the contract with the code of the error.

An error in a block with `catch b4(v0)` clears the stack and goes to `b4`. The block gets the listed values and two more:
the argument of the error and its code.

```text
fn f0 {
b0(v0) catch b2():
    v1, v2 = ldu v0, 32
    ends v2
    jump b1(v1)
b1(v3):
    return v3
b2(v4, v5):
    return v5
}
```

If `v0` is too short, `ldu` throws 9. Control goes to `b2`, where `v4` is the argument and `v5` is 9.

## Types

`ltvm show --types` prints the type of each value at its definition:

```text
v2: slice, v3: int = sdbeginsq v0, x{00000001}
```

| Type      | Values                                             |
|-----------|----------------------------------------------------|
| `int`     | a 257-bit signed number or `NaN`                   |
| `cell`    | a cell                                             |
| `slice`   | a slice                                            |
| `builder` | a builder                                          |
| `tuple`   | a tuple                                            |
| `cont`    | a continuation                                     |
| `null`    | null                                               |
| `any`     | the type is not known                              |
| `never`   | the value is never computed                        |

A value with several possible types is written `cell or null`.

Types are computed from the code. They are part of the printed text only: `ltvm check` and `ltvm build` read IR without
types.

## Code that is not understood

The lifter never guesses. When it cannot prove what the code does, the block ends with one of these exits, and the rest of
the contract is still lifted.

| Text                          | Reason                                                                 |
|-------------------------------|------------------------------------------------------------------------|
| `unknown instruction`         | the next bits match no instruction                                     |
| `undescribed NAME`            | the instruction is known, its effect on the values is not              |
| `unknown jump`                | the target of a jump is not proven                                     |
| `empty stack`                 | the next instruction needs more values than the stack has after an error |
| `too large`                   | the code has too many paths                                            |

`with v2` after any of them lists the values that are left on the stack.

A module with such an exit passes the verifier and can be analyzed. `emit` returns an error for it.

## Verifier

`ltvm check` reports all errors at once, each with its place:

```text
bad.txt: f0 b0, instruction 0: v3 is never made
f0 b0, exit: there is no block b7
```

A valid module satisfies these rules:

- It has at least one function, and every function has at least one block.
- Every function, block and cell that is named exists. No cell refers to itself, directly or through other cells.
- Method numbers are unique.
- Every value is defined once, and its definition dominates every use.
- A block gets as many arguments as it has parameters.
- Every instruction gets the inputs, results and constants that the TVM instruction table lists.
- A called function returns the same number of values on every path.
- `unreachable` follows only a call to a function that never returns.

## Compiling to bytecode

`emit` turns a module into TVM instructions, `assemble` packs them into cells.

`emit` chooses the place of every value on the stack and can replace an instruction with an equivalent one. The IR lifted
from the result can have other instructions than the source text. For example, `leq v1, v0` can come back as
`geq v0, v1`.

`emit` returns an error if:

- the module has code that is not understood, or `unknown methods`
- `calldict` names a function without a method number, or the number does not fit into a key of the method table
- a function needs more than 255 values at once
- an error handler leads to itself, or `method` stands inside a loop or a handler
- one path of a function ends with `return only` and another with `return`, where the difference cannot be compiled
