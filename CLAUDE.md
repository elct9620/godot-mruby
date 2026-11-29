# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

godot-mruby is a Godot 4 addon that embeds mruby through a Rust GDExtension (godot-rust/gdext + beni).

## Index

The full source layout, and how the parts fit together, is in `docs/architecture.md`.

| Path | Role |
|---|---|
| `.spec/` | Specification verified by sumitsubo (`sumi`): glossary, contract, behavior |
| `rust/src/realm.rs` | The one way into Ruby; its pieces are under `src/realm/` |
| `godot/project.godot` | Lists the test directories the runner and `godot:verify` use, and the root directories named from the top level |
| `godot/src/` | The game's code, a root directory, so its files are named from the top level |
| `godot/test/unit/` | Ruby unit tests, one directory per `.spec/behavior` file they claim, with the files they load by name beside them |
| `godot/test/e2e/` | Ruby tests playing the game in `godot/src/` to its end |
| `godot/integration/` | What only a log or a run's outcome shows, one directory per `.spec/behavior` file, read by `tasks/support/` |
| `godot/stress/` | What raises the chance of a race no check can make happen, read by `tasks/support/stress/`, run by `rake stress` and never in CI |
| `build_config/mruby.rb` | mruby build config (host + x86_64 cross build) |
| `.github/workflows/pipeline.yml` | Reusable check → build → package → integration → publish, with a bench beside compared with main's; `ci.yml` calls it |

## Commands

```bash
bundle install
bundle exec rake beni:build              # download mruby and godot-cell into vendor/, build mruby's archives
bundle exec rake extension:build         # host debug editor and template libraries, into the addon's bin/
bundle exec rake godot:verify            # headless editor pass, then its scenes and the Ruby tests
GODOT_RELEASE_TEMPLATE=<binary> GODOT_DEBUG_TEMPLATE=<binary> bundle exec rake godot:release   # the checks on export templates
bundle exec rake editor                  # build, then open the editor on godot/
godot --headless --path godot res://addons/godot_mruby/runner.tscn -- --dir res://test   # the Ruby tests alone
bundle exec rake extension:dist          # the libraries this platform ships (PROFILE=release|debug; macOS: lipo universal)
bundle exec rake addon:package           # zip the addon with every platform's library and third-party licenses
bundle exec rake bench                   # time a game's Ruby beside GDScript; read it on a release build
bundle exec rake stress                  # raise the chance of the races no check makes happen; not in CI
bundle exec rake addon:verify            # install the zip into a copy of godot/ and run godot:verify's checks on it
bundle exec rake addon:release           # install the zip likewise and run godot:release's checks on it
bundle exec rake                         # rubocop + extension:build + godot:verify
bundle exec rake beni:clean beni:build   # rebuild mruby from nothing
sumi verify                              # check the source against .spec/
sumi fmt                                 # write .spec/ in sumi's form (--check only reports)
```

`sumi help glossary|contract|behavior` has the form of each specification.

`cargo` works directly from the repo root or `rust/` once `rake beni:build` has filled `vendor/`: `.cargo/config.toml` points it there, `rust/Cargo.toml` patches godot-cell from there, and `rust-toolchain.toml` pins the compiler.

## Guidelines

- Run Godot only with `--headless`; never start anything that opens its GUI, `rake editor` included: it is how the user sees what a headless run cannot.
- Minimum Godot is 4.6: keep gdext's `api-4-6` feature, `rust/build.rs`'s `version_4_6` with the `gdextension-api` pin, and the `.gdextension`'s `compatibility_minimum` in step.
- `godot/.godot/extension_list.cfg` is committed so Godot loads the addon at startup; an editor that first discovers it and quits at once crashes (godotengine/godot#111048).
- The native library's file names are shared by `godot_mruby.gdextension` and `tasks/support/extension.rb`; change both together.
- The mruby build names are shared by `build_config/mruby.rb` and `tasks/support/mruby_build.rb`; change both together.
- A scenario is claimed where its outcome is observed: a Ruby test under `godot/test/unit/<spec>/` or, playing the game, `godot/test/e2e/`; or, when only a log or a run's outcome shows it, a check in `tasks/support/<spec>` reading `godot/integration/<spec>/`; or, when only the extension's own code reaches it, a Rust test beside that code; or, when a dependency must keep it, a Rust test under `rust/tests/`; or, when only chance makes it happen, a stress check in `tasks/support/stress/` reading `godot/stress/<spec>/`, which no CI run gates on; a fixture claims nothing.
- Name code, files and fixtures as `docs/convention.md` chapter 1 lays out; check a sibling's pattern against it before joining it.
- Put task logic in `tasks/support/` (the only Ruby RuboCop checks) and keep `.rake` files as thin glue.
- `beni:build` hands every run to mruby's rake, which rebuilds what a changed `build_config/mruby.rb` touches.
- Hooks format on edit and gate lint/tests at stop; formatting is settled before commit, not at stop.
- Commits follow Conventional Commits.
