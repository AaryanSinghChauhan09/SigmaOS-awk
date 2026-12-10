# SigmaOS-awk

SigmaOS-awk is a SigmaOS Rust component for running record-oriented
pattern-action programs over text input. The package exposes both a command
line executable and a Rust library.

## Component contract

- **Provides:** `sigmaos-awk`
- **Dependencies:** none declared in `COMPONENT.toml`
- **Language:** Rust
- **License:** GPL-3.0-or-later
- **Maturity:** `Implemented`, as declared by the component manifest
- **Next milestone:** runtime integration

The manifest and central registry define the integration contract. Do not add
dependencies solely to create a registry edge.

## Command line

```sh
sigmaos-awk 'NR > 1 { print $1, $2 }' input.txt
cat input.txt | sigmaos-awk -F, '{ print $1 }'
sigmaos-awk -v limit=10 '$1 > limit { print $0 }' input.txt
sigmaos-awk -f rules.awk input.txt
```

Options:

- `-F SEP` sets the input field separator.
- `-v NAME=VALUE` assigns a variable before `BEGIN` rules run.
- `-f FILE` reads the program from a file.
- With no input files, input is read from standard input.
- Parse and runtime errors are written to standard error and return failure.

## Implemented language surface

The source documents support for rule patterns and actions, regular
expressions, `BEGIN`/`END`, `$0` and numbered fields, `NF`, `NR`, `FS`, `OFS`,
`RS`, `ORS`, assignments, arithmetic and logical expressions, ternary
expressions, `if`/`else`, `while`, `for`, `for-in`, `next`, `nextfile`,
`break`, `continue`, `exit`, `print`, `printf`, array operations, and built-ins
including `length`, `substr`, `index`, `split`, `sub`, `gsub`, `sprintf`,
`tolower`, `toupper`, and common math functions.

This is the supported subset recorded in the implementation. Do not describe
the component as fully compatible with any broader language specification
without adding executable coverage for that behavior.

## Architecture

The library separates source processing into a lexer, parser, program and
statement representation, and a virtual machine. `run_program` provides a
convenience entry point for a program and in-memory input; `Vm` and the parsed
program types are available for library integrations. Parse and runtime
failures use the public `AwkError` type.

The command line currently reads its input into memory before execution. A
future streaming interface should be designed and measured as part of runtime
integration rather than inferred from the current CLI.

## Build and development checks

```sh
cargo build
cargo test
cargo clippy --all-targets --all-features -- -D warnings
cargo fmt --all -- --check
```

Keep tests deterministic and organized as Arrange-Act-Assert. Cover parsing,
record and field behavior, built-ins, control flow, and failure paths. Retain
`#![forbid(unsafe_code)]` and keep error messages actionable.

## Connections

- [SigmaOS component registry](https://github.com/AaryanSinghChauhan09/SigmaOS/blob/main/COMPONENTS.toml)
- [SigmaOS-awk source repository](https://github.com/AaryanSinghChauhan09/SigmaOS-awk)

No direct component dependencies are currently declared. Integrators should
invoke the command or depend on its library through the published component
contract rather than reaching into internal modules.

## Development plan

1. Deliver the declared runtime integration milestone.
2. Add CLI-level tests for file input, standard input, option parsing, and
   non-zero failure paths.
3. Define and test memory and streaming behavior before using this component
   for large data sets.
4. Keep documentation and the manifest aligned with behavior demonstrated by
   tests and CI.
