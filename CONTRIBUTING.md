# Contributing to LTVM

Bug reports and pull requests are welcome.

Report vulnerabilities as described in [SECURITY.md](SECURITY.md).

## Reporting a bug

Open an [issue](https://github.com/KDaniello/ltvm/issues) with:

- the commit you used
- the command or the code that you ran
- the `.boc` file or the text of IR, as small as possible
- the result you got and the result you expected

A contract that LTVM cannot lift or compile back is a useful report too. Attach its `.boc` or its address.

## Building

You need [rustup](https://rustup.rs). It installs the Rust version pinned in `rust-toolchain.toml` on the first build.

```bash
cargo build                # all crates
cargo xtask check          # everything a pull request must pass
```

`cargo xtask check` runs four steps. Each can be run alone:

| Step                | What it checks                                                          |
|---------------------|-------------------------------------------------------------------------|
| `cargo xtask fmt`   | formatting                                                              |
| `cargo xtask lint`  | clippy, where every warning is an error                                 |
| `cargo xtask test`  | the tests of all crates                                                 |
| `cargo xtask rings` | dependencies between the crates, third-party dependencies, use of `std` |

GitHub Actions runs `cargo xtask check` for every pull request, on Linux and Windows.

## Repository layout

| Path                       | Contents                                                       |
|----------------------------|----------------------------------------------------------------|
| `crates/ltvm-cell`         | cells, bags of cells, dictionaries                             |
| `crates/ltvm-asm`          | the table of TVM instructions, assembler and disassembler      |
| `crates/ltvm`              | the IR: verifier, printer, parser, types, formulas, editor     |
| `crates/ltvm-lift`         | bytecode to IR, TVM log to a path over the IR                  |
| `crates/ltvm-emit`         | IR to bytecode                                                 |
| `crates/ltvm-opt`          | optimization passes                                            |
| `crates/ltvm-cli`          | the `ltvm` command                                             |
| `crates/ltvm-fixtures`     | contracts and generators for tests                             |
| `fixtures/mainnet`         | 258 contracts from ton-blockchain/abis                         |
| `fixtures/mainnet.tsv`     | their hashes, sources and whether each compiles back           |
| `fixtures/instructions.tsv` | the behavior of each instruction, recorded from the official TVM |
| `xtask`                    | the checks above                                               |

Dependencies between the crates are listed in `xtask/src/rings.rs`. Discuss a new dependency or a new crate in an issue
first.

## Code rules

Clippy and `cargo xtask rings` enforce most of these rules. Review covers the rest.

- Library crates are `no_std`, have no third-party dependencies and no `unsafe`.
- The same input gives the same output, byte for byte. `HashMap`, clocks, randomness and floating point are forbidden.
- A contract is untrusted input. Recursion over it is forbidden, and every loop over it has a limit.
- Bad input returns an error. A panic means a bug in LTVM, and its message names the broken invariant.
- Code that the lifter cannot prove becomes an unknown exit. A guess is a bug.
- An instruction is one row in `crates/ltvm-asm/src/operations`. Other code asks the table and does not match on names.
- A `match` on an LTVM enum lists every variant.
- A function has at most 40 lines and 6 parameters.
- Comments explain the reason for the code, in English.

## Tests

Tests live in `crates/*/tests`. The name of a test is a sentence that states what must hold:
`an_instruction_takes_the_kinds_that_the_machine_takes`.

- A bug fix comes with a test that fails without the fix.
- A change in the lifter or in `emit` must keep every `yes` in `fixtures/mainnet.tsv`. If a contract starts to compile back,
  change its `no` to `yes`.
- A new or corrected instruction must match the official TVM. Add the source: a line in
  [ton-blockchain/ton](https://github.com/ton-blockchain/ton) or the output of a run.
- A new optimization pass needs an example before and after, and the gas it saves on a real contract.

## Pull requests

- One pull request makes one change.
- `cargo xtask check` passes.
- The commit message is one line in the present tense that states the result: `Loops with a constant count are written as REPEAT`.
- The description says what was wrong or missing, what changes for the user and how you tested it.
- Discuss changes to public types and to the text format of the IR in an issue first.

## License

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in LTVM by you, as defined
in the Apache-2.0 license, shall be dual licensed as in [README.md](README.md#license), without any additional terms or
conditions.
