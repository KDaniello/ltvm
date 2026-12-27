# LTVM

**LTVM** (Low-Level TON Virtual Machine) is an intermediate representation (IR) between TON smart-contract languages
and TVM.

It lifts TVM bytecode to SSA form, checks it, analyzes it, optimizes it and compiles it back to bytecode. A compiler can
also build the IR directly and use LTVM as its backend.

```text
$ ltvm show fixtures/contracts/counter-tolk.boc

...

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
    ends v9
    v10 = add v4, v8
    ...
```

## Features

- **Lift.** Turns a compiled contract into functions, blocks and values. No source code is needed.
- **Compile.** Turns the IR into bytecode and places values on the TVM stack.
- **Check.** Reports every broken rule with its function, block and instruction.
- **Analyze.** Gives the type of each value, the formula it is computed by and the conditions that hold at each point.
- **Trace.** Maps a TVM log to the IR and shows the path a transaction took.
- **Optimize.** Rewrites a contract to use less gas.

## Getting started

You need [rustup](https://rustup.rs). It installs the Rust version pinned in `rust-toolchain.toml` on the first build.

```bash
git clone https://github.com/KDaniello/ltvm
cd ltvm
cargo build --release -p ltvm-cli
./target/release/ltvm show fixtures/contracts/counter-tolk.boc
```

| Command                                             | Result                                  |
|-----------------------------------------------------|-----------------------------------------|
| `ltvm show CONTRACT.boc [--types]`                  | prints the IR of a contract             |
| `ltvm check MODULE.txt`                             | checks a text of IR and lists the errors |
| `ltvm build MODULE.txt OUT.boc`                     | compiles a text of IR to bytecode       |
| `ltvm optimize IN.boc OUT.boc [--version NUMBER]`   | writes an optimized contract            |

`--version` is the TVM version of the target network. The default is 13.

## Using the library

The crates are not on crates.io yet. Add them as git dependencies.

```rust
use std::error::Error;

use ltvm_asm::{Version, assemble, disassemble};
use ltvm_cell::{read, write};
use ltvm_emit::emit;
use ltvm_lift::lift;
use ltvm_opt::optimize;

fn cheaper(boc: &[u8]) -> Result<Vec<u8>, Box<dyn Error>> {
    let module = lift(&disassemble(read(boc)?)).verify()?;
    println!("{}", ltvm::print(module.draft()));

    let module = optimize(module, Version(13));
    Ok(write(&assemble(&emit(&module)?)?))
}
```

`Draft` is a contract under construction. `Draft::verify` checks it and returns a `Module`. Analyses, passes and `emit`
accept only a `Module`.

A compiler creates a `Draft`, fills its functions with `Editor` and calls `verify` and `emit`.

| Crate       | Contents                                                      |
|-------------|---------------------------------------------------------------|
| `ltvm-cell` | cells, bags of cells, dictionaries                            |
| `ltvm-asm`  | the table of TVM instructions, assembler and disassembler     |
| `ltvm`      | the IR: verifier, printer, parser, types, formulas, editor    |
| `ltvm-lift` | bytecode to IR, TVM log to a path over the IR                 |
| `ltvm-emit` | IR to bytecode                                                |
| `ltvm-opt`  | optimization passes                                           |
| `ltvm-cli`  | the `ltvm` command                                            |

The library crates are `no_std` and have no third-party dependencies.

## Documentation

- [docs/ir.md](docs/ir.md): the IR reference
- `cargo doc --open --no-deps`: the API
- [CONTRIBUTING.md](CONTRIBUTING.md): building, testing and sending changes
- [SECURITY.md](SECURITY.md): reporting a vulnerability

## Status

LTVM is at version 0.0.0. The API and the text format of the IR can change in any commit.

Results on the 258 contracts in `fixtures/mainnet`, taken from
[ton-blockchain/abis](https://github.com/ton-blockchain/abis):

| Measurement                                                  | Result           |
|--------------------------------------------------------------|------------------|
| functions lifted completely                                  | 3,924 of 3,978   |
| contracts compiled back to bytecode                          | 240 of 258       |
| code size after `optimize`, 240 contracts                    | +2.3 %           |

Gas was measured on 25 contract codes with 892 messages taken from the network. Every message ran on the original and on
the optimized code in the official TVM:

| Measurement                                                  | Result           |
|--------------------------------------------------------------|------------------|
| gas for incoming messages, mean over the contracts           | -26 %            |
| messages that cost more                                      | 6, by up to 0.95 % |
| different exit code, storage or outgoing messages            | 0                |

## Limitations

- 18 of the 258 contracts cannot be compiled back. In most of them the stack depth depends on data, or the contract runs
  code it receives at run time. `show` prints them and marks the places that are not understood. `emit` returns an error.
- Equivalence of the original and the optimized code is tested, with no formal proof. Run the tests of your contract on
  the optimized code before you deploy it.
- New code has a new hash, and the address of a contract depends on that hash. A deployed contract can take optimized
  code only through its own code upgrade.
- Bytecode has no names and comments, so the IR has numbers in their place.

## Contributing

Bug reports and pull requests are welcome. See [CONTRIBUTING.md](CONTRIBUTING.md).

## License

LTVM is licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option.

The contracts in `fixtures` belong to their authors. Their licenses are in [fixtures/licenses](fixtures/licenses).

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in LTVM by you, as defined
in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.
