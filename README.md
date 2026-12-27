# LTVM

LTVM is not a language and not a compiler. It is what stands between them and the machine of TON: a common
representation of contracts, an *IR*, to which bytecode is lifted and from which it is written again.

Every tool for TVM starts by taking bytecode apart, and each does it anew. Bytecode speaks of places on a stack:
`xchg s1, s3` tells nothing of what is exchanged. The IR speaks of values, functions and ways between blocks:

```text
$ ltvm show counter.boc

fn f1 = method 0 {
b0(v0):
    v1 = inmsg_bounced
    throwif_short v1, 0
    v2, v3 = sdbeginsq v0, x{00000001}
    throwifnot_short v3, 63
    v4, v5 = ldu v2, 32
    ends v5
    v6 = pushctr c4
    v7 = ctos v6
    v8, v9 = ldu v7, 32
    ...
```

## At the command line

```text
cargo build --release -p ltvm-cli        makes target/release/ltvm

ltvm show CONTRACT.boc [--types]                   the IR of a contract
ltvm check MODULE.txt                              what is wrong with a text of IR
ltvm build MODULE.txt OUT.boc                      a text of IR to bytecode
ltvm optimize IN.boc OUT.boc [--version NUMBER]    the same contract for less gas
```

## In Rust

```rust
let code = disassemble(read(&bytes)?);             // cells to commands
let module = lift(&code).verify()?;                // commands to IR, and the check of it

let terms = Terms::find(&module);                  // what every value is made of
let module = optimize(module, Version(13));        // the same contract for less gas

let bytes = write(&assemble(&emit(&module)?)?);    // and back to cells
```

A language starts from the other end: it writes the code with `Editor`, or as text for `parse`, and gets bytecode
from `emit`. Which value lies where on the stack is not its concern.

| Crate       | What it does                                                             |
|-------------|--------------------------------------------------------------------------|
| `ltvm-cell` | cells, bags of cells, dictionaries                                       |
| `ltvm-asm`  | the instructions as a table, commands to cells and back                  |
| `ltvm`      | the IR: its check, its text, types, formulas of values                   |
| `ltvm-lift` | commands to IR, and the way of a run over the IR                         |
| `ltvm-emit` | IR to commands                                                           |
| `ltvm-opt`  | passes that make a contract cheaper                                      |
| `ltvm-cli`  | the program `ltvm`                                                       |

No crate takes anything from others than these. All but the program live without `std`.

## What to rely on

- **Nothing is guessed.** Where the code is not understood, a block ends with `unknown` and the reason. Such a
  contract can be looked at, and it is refused by `emit`.
- **A `Module` is always checked.** Only `Draft::verify` makes one, and it tells every fault with its place.
- **The same input gives the same output,** to the byte.

## How it was checked

The judge is the official machine of TON: the contract and what LTVM made of it get the same messages, and the exit
code, the storage and the messages that are sent must be the same.

| What                                                                 | Result                    |
|----------------------------------------------------------------------|---------------------------|
| contracts of the network that are lifted and written back whole      | 240 of 258                |
| gas of incoming messages after `optimize`, mean of 25 contracts      | -26 %                     |
| messages of the network that became dearer                           | 6 of 892, by less than 1 % |
| length of the code after `optimize`                                  | +2 %                      |

## What it does not do

- It does not prove that two contracts are equal. It was seen on runs, and a way that no run has taken rests on the
  rules of the passes alone.
- It does not make a contract that is deployed cheaper: the address follows from the code.
- It does not turn bytecode into source code. There are no names in it, and LTVM invents none.
- It cannot tell what code does that a contract gets in a message.
- It is no audit. Before a contract that holds money is replaced by what `optimize` gives, run its own tests on it.

## License

MIT or Apache-2.0, as you like. The contracts in `fixtures` belong to their authors, see `fixtures/licenses`.
