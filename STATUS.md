# SigmaOS-awk Status and Development Rules

> Last inspected: 2026-12-10. Status reflects the local `main` checkout and
> committed component metadata; checks were not rerun for this documentation
> update.

## Current status

- **Component:** `SigmaOS-awk`
- **Purpose:** Rust pattern-action language implementation for record-based
  text processing.
- **Declared maturity:** `Implemented` (from `COMPONENT.toml`).
- **Declared test evidence:** `cargo test`. The implementation has inline
  unit tests; there is no separate `tests/` directory.
- **CI:** One workflow is present.
- **License:** GPL-3.0-or-later.
- **Next milestone:** Runtime integration, as declared in `COMPONENT.toml`.
- **Branch and tree:** `main`, clean at inspection.
- **Origin:** `https://github.com/AaryanSinghChauhan09/SigmaOS-awk.git`.
- **Registry:** Registered in the SigmaOS component registry.

## Connections

- **Provides:** `sigmaos-awk`.
- **Dependencies:** None declared.
- **Reverse dependents:** None declare this component in the current registry.
- **Interconnect helper:** `tools-sigmaos.sh` is present.
- **Wiki:** Component page is staged in `wiki/awk_Wiki.md`; the GitHub Wiki
  must be kept in sync with this source.

## Agent and contributor rules

- Keep the implementation and user-facing documentation SigmaOS-branded.
- Keep `COMPONENT.toml`, the registry, README, status, and Wiki consistent.
- Preserve `#![forbid(unsafe_code)]`; use typed parse/runtime errors and avoid
  unnecessary global state.
- Add real behavior only for a documented requirement. Keep changes cohesive,
  deterministic, and covered by focused tests.
- Tests should use Arrange-Act-Assert and cover successful parsing/execution,
  invalid programs, runtime errors, and CLI input/error paths.
- Before merging code changes, run `cargo fmt --all -- --check`,
  `cargo clippy --all-targets --all-features -- -D warnings`, `cargo build`,
  and `cargo test`.
- Use `main` for routine work. Use a feature branch when a feature needs
  isolated testing, then merge after its checks pass.
- Never commit credentials or personal data. Keep GPL-3.0-or-later licensing.

## Development plan

1. Complete runtime integration and record the concrete integration surface.
2. Expand deterministic CLI coverage for file input, standard input, options,
   parse failures, and runtime failures.
3. Document language behavior and unsupported syntax against executable
   evidence; avoid claiming full language compatibility without tests.
4. Keep startup, memory use, and I/O behavior measured before optimizing.

## Change log

- 2026-12-10: Reconciled status and usage documentation with the current
  component manifest and implementation surface. No code or test result was
  changed by this documentation update.

<!-- sigmaos-whats-next:begin -->

## What's next

- **Declared maturity:** `Implemented`
- **Next milestone:** runtime integration
- **Test evidence:** cargo test
- Declared next milestone: runtime integration
- Harden edge cases, extend differential tests against the reference behavior, and wire the component into the ISO image / dependent suites.
- Agent entry points: `AGENTS.md` (rules), `STATUS.md` (current state + fleet connections), `COMPONENT.toml` (contract), `wiki/` (full docs).

<!-- sigmaos-whats-next:end -->
