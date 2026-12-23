# SigmaOS-awk

SigmaOS-awk is a Rust implementation of an AWK-style pattern-action language.
It reads records from standard input or files and supports rule blocks,
`BEGIN`/`END`, fields, expressions, control flow, formatting, and built-in
functions.

## Usage

```sh
sigmaos-awk 'NR > 1 { print $1, $2 }' input.txt
cat input.txt | sigmaos-awk -F, '{ print $1 }'
sigmaos-awk -v limit=10 '$1 > limit { print $0 }' input.txt
sigmaos-awk -f rules.awk input.txt
```

With no input files, the command reads standard input. `-F SEP` sets the field
separator, `-v NAME=VALUE` sets a variable before `BEGIN`, and `-f FILE` reads
the program from a file. Run `sigmaos-awk --help` for the usage summary.

The implementation supports rule patterns and actions, `BEGIN` and `END`
blocks, regular-expression matching, fields and record variables, arithmetic
and logical expressions, conditional and loop statements, `next`, `exit`,
`print`, `printf`, and the built-ins listed in the library source API docs.
This is a documented supported subset; check the component Wiki for its
current scope and development plan.

## Development

```sh
cargo build
cargo test
cargo clippy --all-targets --all-features -- -D warnings
cargo fmt --all -- --check
```

## What's next

- Declared next milestone: runtime integration
- Harden edge cases, extend differential tests against the reference behavior, and wire the component into the ISO image / dependent suites.
- Agent entry points: `AGENTS.md` (rules), `STATUS.md` (current state + fleet connections), `COMPONENT.toml` (contract), `wiki/` (full docs).

## See Also

- [SigmaOS component registry](https://github.com/AaryanSinghChauhan09/SigmaOS/blob/main/COMPONENTS.toml)
- [SigmaOS-awk Wiki](https://github.com/AaryanSinghChauhan09/SigmaOS-awk/wiki)
