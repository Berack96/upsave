<!-- Template: replace the <...> placeholders and delete this comment. -->
# AGENTS.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Language

Code, comments, docstrings, CLI help, commit messages, PR titles and descriptions, and documentation are **in English**. Keep this convention in everything you write.

## How to work in this repo

**Rule number one: do not touch anything that was not asked for.** Everything else in this section follows from it.

- **Closed scope**: change only the files and lines needed to satisfy the request. Do not rewrite working code, rename, reorder imports, reformat lines you are not already changing, add docstrings/comments/type hints to unrelated code, or "tidy up" nearby files. If a file is not needed for the task, leave it as it is.
- **Short comments**: if a comment is really needed (it explains a non-obvious why), 1-2 lines at most. No long comment blocks. No references to issues, PRs, tasks or the history of the change ("issue #NN", "added for...", "it used to be like this, now..."): the comment describes the current state of the code, not how it got there — those references rot as soon as the code changes again and belong in the commit message or the PR, not in the code. No file paths in comments: name the thing (function, type, command), not the file it lives in, which moves.
- **Bare minimum**: of what was asked, implement the smallest version that works; bugs found along the way are reported at the end of the work, not fixed on your own initiative. Before declaring done, self-check the diff with the `code-minimal` skill.
- **Do not be minimal on**: input validation at trust boundaries, error handling that prevents data loss, security measures, basic accessibility, anything explicitly requested.
- **Autonomy**: proceed without asking for confirmation on code changes; ask only if two readings of the task lead to substantially different work.
- **Git**: do not commit or push unless explicitly asked. The main branch is `main` and work happens on dedicated branches merged via PR. Commits and PR titles follow Conventional Commits: types `feat`, `fix`, `refactor`, `docs`, `test`, `chore`, `ci`; scope, mandatory in PR titles, `core`, `derive`, `cli`, `godot`, `addon`, `ffi`, `csharp`, `repo`.

### When a new feature is requested

When committed work is explicitly requested (a feature, a fix, or other work structured in several steps — the **Git** bullet above still applies: only if asked), the flow — branch, checklist, draft PR, one commit per step, handling requests that widen the work, pre-ready code review, PR ready for review — is in the `pr-create` skill; for the format of individual commits see the `git-commit` skill.

## Project documentation

The [README.md](README.md) at the root is the source of general knowledge about the repository (structure, setup, workflow), while the product info of each project lives **only** in its README. When you need to understand *what* a project does or *why*, read its README (and the code), not this file.

Projects in the repository:
- **`crates/upsave-core`**: container, formats, digests, encryption, migration engine; no engine dependencies.
- **`crates/upsave-derive`**: proc-macro `#[derive(Saveable)]`.
- **`crates/upsave`**: Rust facade (core + derive), the crate games use.
- **`crates/upsave-cli`**: the `upsave` command line tool.
- **`crates/upsave-godot`**: GDExtension that exposes the core to GDScript.
- **`crates/upsave-ffi`**: C ABI of the core, used by the C# bindings.

Until the README exists, `PLAN.md` describes the design and the development phases.

This AGENTS.md is only an operational map to find your way around: where things are, how to run them, which constraints to respect.

## Maintaining this file

**By default this file is NOT touched**: it is not a changelog. When and how to update it (and when a project's README should be updated instead) is in the `docs-update` skill.

## Commands

```bash
mise run setup                    # git hooks and rules of the repo
mise run lint                     # cargo fmt + clippy with warnings as errors
mise run lint:check               # format check only (pre-commit hook)
mise run test                     # cargo test on the whole workspace, all features, then test:godot
mise run test:godot               # build the addon, run the GDScript tests and the demo check in headless Godot (Linux)
```

**Tests**: `mise run test` (`cargo test --workspace --all-features`, then the GDScript tests of `tests/godot/`). Do not invent test commands beyond these.

## Architecture

Cargo workspace with the crates in `crates/`. Toolchain pinned in `.mise.toml` (keep `rust-version` in `Cargo.toml` in sync), license and source rules of the dependencies in `deny.toml`. Only `upsave-godot` may depend on `godot`: everything else is tested with plain `cargo test`. `addons/upsave/` is the Godot addon (its `bin/` is filled by the build); `tests/godot/` is a Godot project whose `tests/test_*.gd` are run by `run_tests.gd`, with migrations written by hand under `upsave/migrations/`. `examples/godot-demo/` is the demo project, checked by its `check.gd`; its `index.tres` and `example_saves/old_game.sav` (a save of version 1) were generated once and are committed.
