# Architecture

How the parts of godot-mruby fit together, in the words [`.spec/glossary.md`](../.spec/glossary.md) defines, with each part's promises under [`.spec/`](../.spec/).

## 1. Overview

### 1.1 Layers

```
┌───────────────────────────────────┐
│ Godot: the engine and the editor  │
└────────────────┬──────────────────┘
                 │ the contracts of a script language
┌────────────────▼──────────────────┐
│ Extension: Rust, through gdext    │
└────────────────┬──────────────────┘
                 │ realm::enter
┌────────────────▼──────────────────┐
│ Realm: where the game's Ruby runs │
└────────────────┬──────────────────┘
                 │ beni
┌────────────────▼──────────────────┐
│ mruby                             │
└───────────────────────────────────┘
```

Godot never sees Ruby. It talks to the extension through the contracts it gives every script language, so a `.rb` file is served wherever a `.gd` file is.

The extension keeps no Ruby state of its own: it turns what Godot asks into entries into the realm.

The realm is one `mrb_state`, reached only through `realm::enter`, and it reaches mruby only through beni. Calls flow downward, and the realm never turns back to Godot. The files it runs and the log it writes to are given to it as it opens.

### 1.2 The shipped addon

```
res://addons/godot_mruby/
├─ godot_mruby.gdextension      names each platform's library
├─ godot_mruby.gdextension.uid  the uid Godot gives it
├─ bin/                         three libraries per platform (1.2.1)
├─ runner.tscn                  the test runner scene
├─ LICENSE
└─ THIRD_PARTY_LICENSES.txt     mruby, the shipped crates, what was changed in them
```

What ships is the addon folder, placed where Godot expects a non-project asset: `addons/<name>/`, so its files clash with neither the project nor other assets.

Godot loads the library the `.gdextension` names for the platform, from Godot 4.6 on. Each library is a single binary: the crate links the mruby archive beni builds and the Prism parser `ruby-prism` builds. Nothing else is needed at run time, and macOS ships universal libraries. Building needs libclang, which Prism's bindings are generated with.

mruby carries only the gems `build_config/mruby.rb` lists, and none that reaches the host: Ruby reaches files, sockets and processes through Godot.

#### 1.2.1 Builds

Each platform ships three builds of the crate, told apart by its `editor` feature and by the mruby archive it links. Godot picks the key whose tags all hold and are the most, and an export never holds `editor`.

| Build | mruby debug hook | `.gdextension` key | Loaded by |
| --- | --- | --- | --- |
| With `editor` | yes | `<platform>.editor` | The editor and the runs it plays |
| Without | yes | `<platform>.template_debug` | Debug export templates |
| Without | no | `<platform>` | Release export templates |

Only the editor's build carries its tools and the test runner, so a game ships neither. mruby asks before every instruction whether a debugger hook is installed, so the release template's archive leaves the hook out (`build_config/mruby.rb`). The debugger is built where the archive has the hook, as beni-sys reports it (`rust/build.rs`).

### 1.3 Source layout

```
.
├─ rust/                   the extension crate
│  └─ src/                 one module per component (see 2.1)
├─ build_config/           mruby's build: gems, cross build
├─ godot/                  the project the extension is tested in
│  ├─ addons/godot_mruby/  the shipped addon
│  ├─ src/, test/          the game's code, and its tests (see 1.4)
│  ├─ integration/         scenes and runs godot:verify reads
│  └─ stress/              runs rake stress reads, never in CI
├─ .spec/                  glossary, contract, behavior
├─ Rakefile, tasks/        task entry points
│  ├─ support/             the tasks' logic
│  └─ bench/               the projects rake bench plays
├─ .github/                the CI pipeline and its setup
└─ .claude/hooks/          edit-time format, stop-time gate
```

A `.rake` file is thin glue; what a task does lives in `tasks/support/`.

Build output stays out of the repository. `vendor/` holds mruby's source and archives and the changed godot-cell (`tasks/support/godot_cell.rb`). `rust/target/` holds the crate's builds, `bin/` the installed library, and `pkg/` the package.

#### 1.3.1 Bench

`rake bench` reports what a game's Ruby costs without judging it, in projects it generates from the templates under `tasks/bench/`.

| Part | Template | What it times |
|---|---|---|
| Growth | `growth/` | a project's files at each size |
| Battle | `battle/` | a round of `godot/src`'s battle, as written and in `ideal/` |
| Worst frame | `battle/` | the battle's longest frame of physics |
| Battle under a debugger | `battle/` | the same, with Godot's debugger attached as in the editor |
| Calls | `battle/base/` | one call of each kind, and net of its loop |
| Calls under a debugger | `battle/base/` | the same, with Godot's debugger attached as in the editor |

Battle and calls run Ruby and a GDScript twin, written line for line, in turns and report the ratio. A pair whose battles end apart fails the bench, since the twin drifted. `ideal/` writes the battle for the lowest call cost, to time what Ruby can reach. The worst frame is timed between the first and last physics callbacks, so a round's setup stays out of it. The bench names the build, Godot and CPU it measured, and times the library the addon holds, so a release build measures what ships.

#### 1.3.2 Main's Benches

In CI, each ratio stands beside one of main's last ten benches. A runner draws one of several CPUs, and a ratio moves with the CPU.

| main holds | Compared with | Call-cost gate |
|---|---|---|
| a bench of this build and CPU | the newest such | marks a battle ratio over 10% past main's |
| one of this build only | the newest, its CPU named | silent |
| none of this build | nothing | silent |

The gate fails nothing.

### 1.4 Tests

```
godot/
├─ src/                  the game's code, named from the top level
├─ test/unit/<spec>/     Minitest judges, in the game's realm
├─ test/e2e/             Minitest judges, playing src/ to its end
├─ integration/<spec>/   godot:verify judges, from a log or a run's outcome;
│                        godot:release, what only an export template shows
│                        └─ read by tasks/support/<spec>.rb or <spec>/
└─ stress/<spec>/        rake stress raises the chance of a race, outside CI
                         └─ read by tasks/support/stress/<spec>.rb
```

The extension is tested through itself, and `godot/` is sorted by who judges an outcome, then by the `.spec/behavior` file it claims. The extension's own runner judges `test/unit/<spec>/`, whose files loaded by name sit beside their tests. It also judges `test/e2e/`, which plays the game in `src/` and claims what its node scripts do. `godot:verify` judges `integration/<spec>/`, for what no Ruby test can observe: a log line, a run's exit, the editor, an exported game. `godot:release` judges what only an export template's release or debug build shows. Their checks are named after the same spec, and GDScript stays only where a check must ask from outside the realm. `cargo test` beside the code in `rust/src/` judges what only the extension's own code reaches, such as a header, an ancestry or a realm entry. `rust/tests/` judges what a dependency must keep for the extension, such as the order gdext's cell gives threads.

### 1.5 Naming

Names follow the naming chapter of [`convention.md`](convention.md#1-naming).

## 2. Extension

### 2.1 Components

| Component | Godot counterpart |
| --- | --- |
| `RubyLanguage` in `language.rs`, its `Project` in `announcement.rs`, its templates in `template.rs` | `ScriptLanguageExtension` |
| `ResourceFormatLoaderRubyScript` in `loader.rs` | `ResourceFormatLoader` |
| `ResourceFormatSaverRubyScript` in `saver.rs` | `ResourceFormatSaver` |
| `RubyScript` in `script.rs`, answered from `header.rs` and `ancestry.rs` | `ScriptExtension` |
| An inner `RubyScript`, as `res://kennel.rb::Hound` | A GDScript inner class |
| `RubyInstance` in `instance.rs` | A script instance |
| The script's own instance in `script/class_instance.rs` | A GDScript's static functions and `new` |
| `RubyTestRunner` in `runner.rs` | A `Node` in `runner.tscn` |
| `RubyEditorPlugin` in `plugin.rs`, `RubyExportPlugin` in `export.rs` | `EditorPlugin`, `EditorExportPlugin` |
| `RubySyntaxHighlighter` in `highlighter.rs`, from Prism's tokens | `EditorSyntaxHighlighter` |
| `RubyTestPanel` in `panel.rs` | `EditorDock` |
| `settings.rs` | `ProjectSettings` under `mruby/` |
| `GameFiles`, `RealmFiles`, `FilesOnDisk` and their `Listing` in `game.rs` | `ResourceLoader` under `res://`, and the files on disk |
| `GodotLog` in `log.rs` | Godot's log |
| `GodotDebugger` in `debugger.rs` | `EngineDebugger`, in the editor's and the debug template's builds |
| `Godot` in `bridge.rs` and `bridge/` | `ClassDB`, the engine's singletons, value types and utility functions |
| `RubyObject` in `bridge/ruby_object.rs` | A `RefCounted` standing for a Ruby object |
| `Snapshot` in `snapshot.rs` | What Godot asks a script about its class |

Each class Godot knows answers what Godot already asks of a script language; none opens another way for Godot to reach Ruby.

`ResourceFormatLoaderRubyScript` reads a file's source and runs nothing, and `ResourceFormatSaverRubyScript` writes it back. The script answers Godot from its header, which Prism reads from that source, and its ancestry. Only a script of an engine class makes an instance (2.4), and the language announces it (2.5).

The runner is an ordinary node only the editor's build has (1.2.1), and an export leaves out the tests and the runner scene. The test panel plays it with the run file's options. `RealmFiles`, `GodotLog` and the `Godot` gem are what the game's realm is given. They are the files under `res://`, less the test directories in the editor and an exported game, Godot's log, and the engine (2.6). The names Godot knows are in `.spec/contract/godot.md`, and the settings in `.spec/contract/project_settings.md`.

### 2.2 Lifecycle

```
the library loads
  │
  ▼
Scene stage begins
  │  settings::register     mruby/test/*, mruby/loader/*, their defaults
  │  extension_reload::note_reload  in the editor, whether the extension reloads
  │  language::register     RubyLanguage for .rb
  │  loader::register       .rb loads as RubyScript
  │  saver::register        RubyScript saves as .rb
  │  realm::watch_waits     a wait past its patience is logged
  │  realm::prepare         RealmFiles, GodotLog, the Godot gem; GodotDebugger under a debugger
  ▼
Editor stage begins, in the editor
  │  RubyEditorPlugin       added by gdext; adds RubyExportPlugin, RubyTestPanel
  ▼
the first entry
  │  the game's realm opens as prepared
  ▼
every frame
  │  bridge::release_collected objects Ruby's collector let go of
  │  realm::release_queued     objects of nodes freed since
  │  realm::rerun_queued       files of scripts reloaded since
  │  script::remake_instances  nodes of classes made afresh
  │  script::run_placed        in the editor, files of its placeholders
  │  extension_reload::reattach_scripts  after a reload, the detached objects
  ▼
Scene stage ends
  │  extension_reload::detach_scripts  on a reload, each object's script
  │  bridge::disconnect_blocks         on a reload, Ruby blocks' connections
  │  saver::unregister
  │  loader::unregister
  │  language::unregister
  │  realm::close
  │  bridge::release_collected
  ▼
the library unloads
```

Everything registers at the Scene stage, the stage a script language has to be registered by. gdext registers the classes themselves, and the editor plugin at the Editor stage, which only the editor reaches.

Nothing opens the realm at startup: `lib.rs` only prepares how it opens. It opens at the first entry that needs Ruby, so a process that never runs a Ruby file never opens one.

Teardown runs in reverse: Godot stops loading `.rb` files and forgets the language before the realm closes.

Reloading the extension in the editor replaces the library, and nothing of the old one may stay with an object. Teardown first takes each script away, keeping its variables in the engine, and disconnects the Ruby blocks connected to signals. The first frame after reads the sources again and gives each object its script back, as `.spec/behavior/reload.md` lays out.

### 2.3 Dependencies

```
lib.rs    registers Scripting and settings, prepares the realm
          from game, log and bridge, and each frame runs realm, script
  │
  ▼
┌─ Editor ────────────────────────────────────────────────────┐
│  plugin ──► export, panel, highlighter, game, announcement  │
└──┬──────────────────────────────────────────────────────────┘
   ▼
┌─ Scripting ─────────────────────────────┐   ┌─ Testing ────────┐
│  loader, saver ──► script ◄──► language │   │  export, panel   │
│  script ──► instance, documentation     │   │    ──► runner    │
│  language ──► validation, template,     │   │  runner          │
│    completion, lookup                   │   │    ──► minitest  │
│  script, language, validation           │   └──┬───────────────┘
│    ──► announcement                     │      │
│  highlighter ──► language, lexer        │      │
│  lookup ──► completion                  │      │
│  saver ──► template                     │      │
│  completion ──► lexer ──► Prism         │      │
└──┬──────────────────────────────────────┘      │
   ▼                                             ▼
┌─ Given to the realm ────────────────────────────────────────┐
│  game: files, listing, engine classes  bridge    log        │
│  game ──► bridge, the member write rewrite                  │
│  settings                                                   │
└──┬──────────────────────────────────────────────────────────┘
   ▼
┌─ Declarations ─────────────────────┐
│  ancestry ──► header ──► hint      │   Prism
└──┬─────────────────────────────────┘
   ▼
┌─ Realm ────────────────────────────┐
│  realm ──► compiler, snapshot      │
└────────────────────────────────────┘
```

Each layer uses only its own and the layers below it, as `saver` uses `language` and `bridge` uses `log`. Editor and Testing build only with the `editor` feature. `language`, `script` and `saver` keep their editor parts in a child `editor` module, which a build without it replaces with empty answers. Only `language` and `script` refer to each other, since Godot asks each for the other. The realm uses only `compiler` and `snapshot`, the shape it publishes. A property's default keeps its printed text, so the realm handles no engine value. What it needs from Godot, `game` and `log` implement, so it neither parses a file nor knows the engine.

#### 2.3.1 Shared Answers

Several layers ask the same questions, and each has one owner below them all. `bridge`, the engine's own binding, asks `ClassDB` directly.

| Question | Owner |
| --- | --- |
| The project's files, kept listed | `game` |
| Which names are engine classes | `game` |
| The backtrace being reported | `log` |
| The name an export's class goes by | Godot's list of global classes |

`language` answers the backtrace `log` is reporting as its stack. `bridge` names the class an export takes as Godot lists it, as GDScript does. `language` checks typed source through `validation`, in a state no realm holds. It reads files as `announcement` does, so the editor never waits for the realm.

#### 2.3.2 Declarations

`header` and `ancestry` read what a file declares without running it, and Scripting answers Godot from them.

| Through | What crosses |
| --- | --- |
| `Files::roots` | the root directories files are named from |
| `realm::Roots`, `realm::normalize` | how a path spells a constant |
| `Files::file_by_name` | the `ClassIndex` behind a lookup |
| `Files::declarations_by_path` | what a file opens, its superclass, the names it declares |

`game` hands the realm each file's declarations, so the realm holds a node script's class to its superclass. `minitest` compiles its own Ruby, uses the realm only for a failure's `Location`, and writes through `log`.

### 2.4 Node scripts

```
node.set_script ──► instance: recorded        no Ruby runs
                       │
                       │ first call of a method the header has
                       ▼
                    realm.build(node key) ──► made: initialize ──► built
                       │   held already (Player.new made it) ──► built
                       │   file still running, no class yet ──► recorded
                       │ the file or initialize raised: reported once
                       ▼
                    failed: calls nothing again

node freed (any thread) ──► release(key) ──► let go at the next entry or frame
```

Before the file runs, the header and ancestry answer Godot on any thread with the engine node class and what the source writes out. Then the snapshot answers (2.7). Only such a node gets an instance, and in the editor only a tool whose source parses. Any other node there gets Godot's placeholder, its file run at the next frame unless under a test directory.

The instance holds no Ruby value. The realm holds the node's object under its instance id, so a node made by `new` or by Godot meets the same object. The instance goes to Godot through the extension interface rather than gdext's `ScriptInstance`. A call copies what it needs before Ruby runs, since the engine may call back or take the script away before Ruby returns. Freeing a node queues its key and never waits for the realm. The rules are in `.spec/behavior/script.md` and `.spec/behavior/held_objects.md`.

#### 2.4.1 Object scripts

A script extending `Resource`, `RefCounted` or `Object` makes instances the same way. A reference-counted object's count decides whether the realm holds its Ruby object firmly or loosely.

```
count > 1   engine holds it too ──► registry holds the Ruby object firmly
count == 1  only Ruby holds it   ──► held loosely, unmarked, from the next frame
collected   Ruby object freed    ──► engine object let go at the next frame
```

mruby has no weak references, so a loosely held object is found by key only until the collector frees it. An engine object is never let go of inside the collector, since freeing it may call its script.

#### 2.4.2 Class calls

Each script carries an instance of its own, so GDScript calls `new` and the class's methods on `self` on the script as on a GDScript's.

```
load("x.rb").new(5)    ──► script's instance ──► realm: X.new(5)
load("x.rb").temper(3) ──► script's instance ──► realm: X.temper(3)
load("x.rb").get_path  ──► declined, no realm  ──► the Script's own method
```

Godot sends every call on a script through its instance first. The instance answers only `new` and the class methods `def self.name` writes, as the header lists them. It knows the script by id, so a reload changes what it answers. An object of the class answers those methods too.

### 2.5 Announcement

```
the editor scans res://
  │  language.get_global_class_name(path), read from disk
  ▼
announcement::Project
  │  under a test directory             ──► not listed
  │  header + ancestry: no engine class ──► not listed
  │  another node script's name         ──► not listed, warned of
  ▼
name     Boss                      the class's own name
base     Enemy                     nearest listed ancestor, or engine class
tool, abstract, icon               from the header
  │
  ▼
the editor's class list, saved for exported games
```

A node script is listed like a GDScript's `class_name`. Godot keeps the list flat, so a name drops its namespaces. Node scripts sharing one are none of them listed, and the scan order never picks one.

Godot asks every language for its stack as it prints, so the language never prints while it answers. It reads the files from disk, as GDScript does, and writes the warning by a deferred call, once while the clash lasts. Other threads wait while one holds the language, and the game runs and traces a file at a time. So `game` keeps one listing of the project and its class index rather than walking every directory per file. A file asked about joins it, and the editor plugin lists the files again when the editor finds them changed. The rules are in `.spec/behavior/announcement.md`, and what the editor shows in `.spec/behavior/script.md`.

### 2.6 Bridge

```
Ruby                          bridge                                engine
node.position = v    ─►  EngineObject(Gd) ─► setter's bind ──►  the node
Godot::Vector2.new   ─►  EngineValue ─► typed operators or variant calls
Godot.lerp(a, b, t)  ─►  one row of the utility table ─► godot::global
method(:hurt)        ─►  Callable holding a realm key ─────►  kept by the engine
any other object     ─►  RubyObject holding a realm key ───►  kept by the engine
◄── answers: containers and objects shared; a script's node comes back as its Ruby object
```

The `Godot` gem is all Ruby sees of the engine. An engine object carries the engine's object itself, so a reference-counted one lives while Ruby holds it. A value type carries the engine's value (2.6.1). What Ruby hands the engine that the engine keeps, it keeps as a key, released when the engine lets go. An engine class binds a method it declares at its first call, by the hash the engine gives its signature. Later calls skip the engine's lookup by name. A method requiring at most four arguments and taking no others hands the bind each call's arguments as given, gathering none into an array. An extension's method is asked for its bind at each call, since the extension frees it when it unloads. What crosses, and how a refused call fails, is in `.spec/behavior/engine_classes.md`, `.spec/behavior/values.md` and `.spec/behavior/math.md`; what the instance relies on is in `.spec/contract/bridge.md`.

#### 2.6.1 Values

A value type's value is held in one of two ways. Either way the engine computes it as GDScript does, so every supported Godot answers alike. One of fixed size is a copy and never changes. A container is the engine's own, as GDScript shares it. Ruby's Array and Hash reach the engine as copies.

| Value | Held as | Computed by |
| --- | --- | --- |
| `Vector2` | its components | the engine's typed operators; `x`, `y` in place |
| any other | the engine's variant | variant calls; a member binds the getter |
| a container: `Array`, `Dictionary`, packed arrays | the engine's variant | variant calls; Ruby's names in `godot.rb` |

Vector2 is what games build and compute with most. Its division, modulo, power and methods still go through variant calls.

A value type's class defines its members and methods when it is made, so they answer before any ancestor's. `rust/build.rs` reads their names from the API gdext builds against, with each method's required count, and each binds at its first call. Ruby refuses a call given fewer before the engine runs it, since a release engine stops instead.

#### 2.6.2 Member Writes

A value never changes, so assigning one of its members makes a changed copy. Before a project file compiles, `bridge/member_writes.rs` rewrites such an assignment to write the copy back, as GDScript does. The game's files hand the realm the rewrite, so the realm knows no bridge name.

```ruby
position.y = 5        # as written
::Godot::Value.__write_member__(self, :position, :position=, :y, :y=, (5))
```

Each link is written back up to the first one shared in place: an engine object, `Godot::Array` or `Godot::Dictionary`. A packed array a property answers is a copy, so it is written back. Lines keep their numbers.

### 2.7 Snapshot

```
class body runs ──► its declarations, and the methods the class ends up with
                         │ the file's run commits, or Ruby adds a method later
                         ▼
                    one immutable value, published
                         │ read by path: the script's own, then its ancestry
                         ▼
has_signal, get_property_list, has_method, and the default each property was exported with
```

A Ruby class takes its shape as its body runs, so its shape cannot be read from the source alone. The realm publishes what a file's class has when its run commits. Ruby's method hooks publish its methods again as they change, even when a run raised. A class overriding a hook without `super` hides its change. Whatever answers Godot reads that value on any thread without entering the realm. What a class declares is in `.spec/behavior/declarations.md`, and the published shape in `.spec/contract/snapshot.md`.

#### 2.7.1 Answer Sources

What answers Godot depends on how far the file has run, so a scene connects to a signal before any Ruby runs.

| When | What answers |
| --- | --- |
| Before the file runs | its header |
| Source changed, not run again | the header for what it writes out, the run for the rest |
| After the run | the snapshot |
| A property's value | the node's object; without one, what Godot wrote or the default |

Only what the source does not write out as literals waits for the run. The editor holds a changed source while a file is typed. While no Ruby object answers, the instance keeps what Godot writes.

## 3. Realm

### 3.1 Entry

```
RubyInstance ─────┐   on a call of a method its class defines
RubyTestRunner ───┤   when it is ready, and as each frame begins until its run is over
RubyObject ───────┤   when the engine calls a Callable Ruby handed it
lib.rs, script ───┤   each frame: releases, reloads, the editor's placed scripts
                  ▼
realm::enter(body)
  │  waits while another thread is inside; a thread inside goes on
  │  warns once of a wait past its patience, naming the holder
  │  opens the realm at the first entry, as prepared
  ▼
body(&Realm)
  │  run(path)                    a file, once
  │  install::<G: Gem>()          an extension
  │  call(receiver, method, args) a constant's method
  │  build(path, key, make, args) an object of a file's class, held by key
  │  send(key, method, args)      a held object's method
  │  send_awaiting(key, method, args)  the same, where it may await
  ▼
a Rust value, or a RubyError ──► RubyError::write, at its Ruby line
```

The realm is the one way into Ruby. A component hands `realm::enter` a body, which is given the realm, never its `mrb_state`. What comes back is a Rust value, or a `RubyError` the component writes to a log with its backtrace. While it is written, that backtrace answers as the language's stack (`.spec/behavior/report.md`), as a debugger's stop does (`.spec/behavior/debugger.md`). Since nothing outside holds a Ruby value, the realm's inside changes without its callers changing.

There is one realm, the game's, entered by one thread at a time. That thread enters again when the engine calls back into scripts, up to 24 entries deep, which the smallest thread stack holds. Freeing a node never waits: its key goes into a queue the next entry or frame empties. A reloaded script's file runs again at the next frame, as `.spec/behavior/reload.md` lays out. Its operations are in `.spec/contract/realm.md`.

### 3.2 Internals

```
realm.rs              Realm, prepare, enter, Files, Log, RubyError, the queues
│
├─ the mrb_state
│  └─ user data       the bookkeeping, private to realm/
│     ├─ files, log   what the realm was given as it opened
│     ├─ index, runs  the class index and each file's run
│     ├─ registry     the objects held for keys outside
│     ├─ snapshot     what the files that ran declare, as published
│     ├─ takers, changed  which classes take in a module, and whose methods changed
│     ├─ spellings, method symbols  names interned once
│     ├─ outermost, namespace flag  how the running Ruby started, a module the realm makes
│     └─ extension data  what each gem keeps, by its type
│
├─ reentrant_lock.rs  the lock a thread inside takes again
├─ print.rs           puts, print and p write to the log
├─ loader.rs, .rb     the loader: const_missing and const_added hooks
├─ index.rs           the class index: constant path to file
├─ methods.rs, .rb    a class's own methods, published with it and again as Ruby adds one
├─ executor.rs        runs a file once, all or nothing, or again
├─ extensions.rs      each gem's data, added and never removed
├─ registry.rs        keys to objects, rooted for the collector
└─ debugger.rs        Debugger, the code fetch hook a stop starts from
```

A realm's bookkeeping sits in the state's user data. Held objects live in a hash rooted for the collector, so mruby never frees an object a node still uses. Ruby's calls back into Rust reach it from the state they are given, and no gem knows the slot.

What makes this mruby environment its own is defined as the realm opens. Its output goes to its log. Its hooks let a missing constant ask the index, and record a running file's constants and a class's new methods.

The index is built from the paths its files give, and the executor takes each file's source and declaration from them. The realm therefore never reads a file itself. What a file opens loads before it runs, and a node script's class is held to its declared superclass after. The loader's rules are in `.spec/behavior/loader.md`.

#### 3.2.1 Debugger

A debugger attached to the realm stops it before a line, through mruby's code fetch hook. The hook runs no Ruby, so the names a stop shows come from a table kept as each project file compiles. The release template's build has no hook.

```
code fetch hook ──► a project frame starts a line?
                      └─ Debugger: breakpoint, or a step's end ──► stop(stack)
```

### 3.3 Extensions

```
Realm::open(files, log, extend)
  │  the realm's own: output, hooks
  │  extend(&realm)            install::<Godot>()     every game realm
  │  the class index           sees what extend defined
  ▼
RubyTestRunner
  │  realm.install::<Minitest>()                      only a test run
  ▼
Ruby in the realm sees Godot, and Minitest in a test run
```

A gem is an extension: beni's `Gem`, mruby's gem init convention. What every realm of a kind has is installed by its opener's `extend`, before the class index takes the files in. A file naming one of its constants is therefore warned about. What only one use needs is installed by whoever needs it, and that install warns of an indexed file naming what it added. Only the test runner installs `Minitest`, so a shipped game never has it.

A gem's methods run with the state, and reach the realm's bookkeeping only through the functions that take it.

| Function | What a gem gets |
| --- | --- |
| `hold`, `hold_new`, `object_by_key` | an object held under a key, found again |
| `file_by_constant` | the file the class index names |
| `hold_loose`, `note_collected` | an object only Ruby holds, let go once collected |
| `extension_data` | its own data, such as a class it found, closed with the realm |
| `collect_backtrace` | the frames the running Ruby was called through |
| `declare_signal`, `declare_export`, `declare_heading`, `declare_rpc` | what a running class declares, published once its file has run |

The line: what every realm is, output and hooks included, belongs to the realm; what only some need is a gem. The framework is specified in `.spec/contract/minitest.md` and `.spec/behavior/minitest.md`.
