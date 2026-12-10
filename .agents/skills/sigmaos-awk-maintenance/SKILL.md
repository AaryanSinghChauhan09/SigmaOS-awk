---
name: sigmaos-awk-maintenance
description: Maintain SigmaOS-awk's Rust interpreter, command line interface, tests, and language documentation.
---

# SigmaOS-awk Maintenance

Use this skill when changing the interpreter, CLI, language behavior, tests,
or component documentation.

## Source of truth

- Read `COMPONENT.toml`, `README.md`, and `STATUS.md` for the declared
  contract, maturity, usage, and next milestone.
- `src/lib.rs` contains the lexer, parser, syntax tree, virtual machine,
  built-ins, and `run_program` library entry point.
- `src/main.rs` owns option parsing, program/file input, standard input, and
  process exit behavior.
- The implementation is a documented language subset. Update docs only for
  behavior visible in code and covered by tests; do not claim complete
  compatibility with an unspecified language standard.

## Change guidance

- Keep parsing, evaluation, and CLI concerns separate. Prefer typed
  `AwkError::Parse` and `AwkError::Runtime` failures over panics or silent
  fallbacks.
- Preserve `#![forbid(unsafe_code)]` and keep global mutable state out of the
  interpreter.
- Add tests in Arrange-Act-Assert form. Cover successful behavior and the
  corresponding invalid-input or runtime-failure path.
- The current CLI reads all input into memory. Do not describe it as
  streaming; design and measure a streaming API as a distinct change.
- Keep docs SigmaOS-branded and avoid external product names. Record the
  component's own interfaces, limitations, and integration points.
- When changing `provides` or `depends_on`, update the manifest and central
  registry, then run the central registry verification.

## Required checks for code changes

```sh
cargo fmt --all -- --check
cargo clippy --all-targets --all-features -- -D warnings
cargo build
cargo test
```

Do not report checks as passing unless they were run on the resulting tree.
