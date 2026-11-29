# Realm

The one way the extension runs Ruby. A component enters the game's realm and asks it to run a file, install an extension, or call a constant's method, and gets Rust values back; no component outside the realm holds its `mrb_state` or a Ruby value, so what the realm keeps inside can change without its callers changing. An extension's methods run inside the realm with its `mrb_state`, and reach the realm's own state only through the functions taking one. What a realm needs from its host it is given as it opens, so it never asks who the host is.

## Includes

- `rust/src/realm.rs`
- `rust/src/realm/debugger.rs`
- `rust/src/realm/index.rs`
- `rust/src/realm/registry.rs`

## `prepare`

Gives the game's realm the way it opens, which its first entry uses.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
pub fn prepare(open: impl Fn() -> Result<Realm, RubyError> + Send + 'static) {}
```

## `Waits`

How the game's realm tells of a thread that has waited its patience for it: in the log it is given, naming each thread as the host names the one calling, since a thread waiting for one that waits for it never goes on.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
pub struct Waits {
    pub patience: Duration,
    pub log: Box<dyn Log + Sync>,
    pub thread_name: fn() -> String,
}
```

## `watch_waits`

Has the game's realm tell of long waits for it as the given `Waits` says; the first given stays.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
pub fn watch_waits(waits: Waits) {}
```

## `enter`

Runs the body inside the game's realm, one thread at a time and again on a thread already inside, opening the realm at its first entry the way it was prepared; a realm that failed to open fails every entry until it is closed.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
pub fn enter<T>(body: impl FnOnce(&Realm) -> Result<T, RubyError>) -> Result<T, RubyError> {}
```

## `close`

Closes the game's realm unless the calling thread is inside it; the next entry opens a new one.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
pub fn close() {}
```

## `take_in_files`

Takes the files at the given paths that the game's realm does not name yet into its class index, if it is open, so a file added since it opened loads by name.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
pub fn take_in_files(paths: Vec<String>) {}
```

## `Roots`

The root directories a realm names its files from: `res://`, and those inside it whose files are named from the top level too. What reads files outside the realm is given the same roots the realm is, so it names each file as the realm does.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
pub struct Roots;
```

## `Roots::new`

The root directories a list names besides `res://`, each written with or without its trailing slash; `res://` itself and a directory outside it add none.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
impl Roots {
    pub fn new(directories: impl IntoIterator<Item = String>) -> Self {}
}
```

## `Roots::key_by_path`

The constant path a file's path names from the nearest root directory it sits under, one segment per namespace as the class index matches it.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
impl Roots {
    pub fn key_by_path(&self, path: &str) -> Vec<String> {}
}
```

## `Roots::name_by_path`

The constant a path spells from its root directory, each segment camelized, as a template or the editor names a file's class.

| Attribute | Value |
| --- | --- |
| internal | yes |
| relates | `camelize` |

```rust
impl Roots {
    pub fn name_by_path(&self, path: &str) -> String {}
}
```

## `normalize`

A constant's name as the class index matches it against a path's segment: without underscores and in lower case.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
pub fn normalize(segment: &str) -> String {}
```

## `join_inner_path`

The path of the script standing for a class inside a file's class: the file's path followed by the inner names, each after `::`, as GDScript names an inner class.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
pub fn join_inner_path(file: &str, names: &[String]) -> String {}
```

## `split_inner_path`

The file a script's path names, and the names of the class inside that file's class the script stands for, none for the file's own class.

| Attribute | Value |
| --- | --- |
| internal | yes |
| relates | `join_inner_path` |

```rust
pub fn split_inner_path(path: &str) -> (&str, Vec<&str>) {}
```

## `camelize`

A path segment as the constant the loader names it by, as Zeitwerk camelizes it: `http_client` is `HttpClient`.

| Attribute | Value |
| --- | --- |
| internal | yes |
| relates | `normalize` |

```rust
pub fn camelize(segment: &str) -> String {}
```

## `ClassIndex`

The class index of a set of files, read outside any realm, so what reads files without running them finds the file the realm would run.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
pub struct ClassIndex {}
```

## `ClassIndex::with_files`

The class index of files at paths named from their root directories, warning of nothing: the realm gives its own warnings.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
impl ClassIndex {
    pub fn with_files(paths: Vec<String>, roots: Roots) -> Self {}
}
```

## `ClassIndex::file_by_name`

The file a constant path written inside namespaces names, looked up as the realm's loader looks it up: from the innermost namespace outward, with a name two files spell naming none.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
impl ClassIndex {
    pub fn file_by_name(&self, scope: &[String], names: &[String]) -> Option<String> {}
}
```

## `ClassIndex::collect_definitions_around`

What a name written in a file may reach without a namespace: what the index names directly inside each namespace the file is named in, the top level included.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
impl ClassIndex {
    pub fn collect_definitions_around(&self, path: &str) -> Vec<Definition> {}
}
```

## `Definition`

What a constant path names in the index: the file defining it, or a directory's module, so what lists constants can name each as its definition spells it.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
pub enum Definition {}
```

## `Namespace`

A directory a constant path names without a file of its own, with the module's name Zeitwerk gives it.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
pub struct Namespace;
```

## `is_inside`

Whether this thread is inside the game's realm, which something outside asks before reaching for what only the realm can answer, since entering it from another thread waits for the one inside.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
pub fn is_inside() -> bool {}
```

## `hold`

Holds a Ruby object under a key in the realm an extension's method runs in, for an extension making an object something outside keeps the key for.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
pub fn hold(mrb: &Mrb, key: Key, object: Value) -> Result<(), Error> {}
```

## `hold_new`

Holds a Ruby object in the realm an extension's method runs in under a key the realm names, which no node's key ever is, for an extension handing the engine something that keeps only the key.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
pub fn hold_new(mrb: &Mrb, object: Value) -> Result<Key, Error> {}
```

## `object_by_key`

The Ruby object a key holds in the realm an extension's method runs in, if it holds one, so an object the realm holds for something outside reaches Ruby as itself.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
pub fn object_by_key(mrb: &Mrb, key: Key) -> Option<Value> {}
```

## `file_by_constant`

The file the class index of the realm an extension's method runs in names for a constant path, written from `Object`.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
pub fn file_by_constant(mrb: &Mrb, names: &[String]) -> Option<String> {}
```

## `collect_backtrace`

The frames the Ruby an extension's method runs in was called through, most recent first, as an exception raised there would carry them.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
pub fn collect_backtrace(mrb: &Mrb) -> Vec<Location> {}
```


## `collect_running_backtrace`

The frames of the project's Ruby the calling thread runs in the game's realm, most recent first, read without running Ruby; none outside the realm.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
pub fn collect_running_backtrace() -> Vec<Location> {}
```

## `extension_data`

What an extension keeps for the realm its method runs in, one value of each type, made the first time it is asked for, so what an extension remembers of a realm, such as a class it found, lives no longer than the realm.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
pub fn extension_data<T: Default + Send + 'static>(mrb: &Mrb) -> &T {}
```

## `declare_signal`

Takes a signal as declared by a class of the file running now in the realm an extension's method runs in, which the realm publishes for the file's class or the class inside it once that file has run; a name a class or one of its ancestors declared already answers the refusal, and a declaration made while no file runs belongs to no class and is not taken.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
pub fn declare_signal(mrb: &Mrb, class: RClass, signal: Signal) -> Result<(), Error> {}
```

## `declare_rpc`

Takes an rpc as declared by a class of the file running now in the realm an extension's method runs in, which the realm publishes for that class once the file has run; a name the class declared already as another member answers the refusal, and a declaration made while no file runs is not taken.

| Attribute | Value |
| --- | --- |
| internal | yes |
| relates | `declare_signal` |

```rust
pub fn declare_rpc(mrb: &Mrb, class: RClass, rpc: Rpc) -> Result<(), Error> {}
```

## `declare_export`

Takes a property as exported by a class of the file running now in the realm an extension's method runs in, which the realm publishes for the file's class or the class inside it once that file has run; a name a class or one of its ancestors declared already answers the refusal, and a declaration made while no file runs belongs to no class and is not taken.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
pub fn declare_export(mrb: &Mrb, class: RClass, property: Property) -> Result<(), Error> {}
```

## `declare_heading`

Takes a heading as written by a class in the file running now in the realm an extension's method runs in, which the realm publishes with the properties after it; a heading names no member, so none is refused.

| Attribute | Value |
| --- | --- |
| internal | yes |
| relates | `declare_export` |

```rust
pub fn declare_heading(mrb: &Mrb, class: RClass, heading: Heading) {}
```

## `release`

Lets go of the object a key of the game's realm holds, at the realm's next entry or frame; it never waits for the realm, so a node is freed on any thread without waiting for Ruby.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
pub fn release(key: Key) {}
```

## `hold_loose`

Holds a Ruby object under a key loosely in the realm an extension's method runs in, for an object standing for a reference-counted engine object only Ruby holds: the collector frees it once Ruby no longer reaches it.

| Attribute | Value |
| --- | --- |
| internal | yes |
| relates | `hold` |

```rust
pub fn hold_loose(mrb: &Mrb, key: Key, object: Value) {}
```

## `loosen`

Holds the object a key of the game's realm holds loosely from the realm's next entry or frame, since only Ruby holds its reference-counted engine object; it never waits for the realm.

| Attribute | Value |
| --- | --- |
| internal | yes |
| relates | `hold_loose` |

```rust
pub fn loosen(key: Key) {}
```

## `tighten`

Holds the object a key of the game's realm holds as firmly as any other, since the engine holds its reference-counted engine object again: at once inside the realm, where Ruby may collect it next, and otherwise at the realm's next entry or frame.

| Attribute | Value |
| --- | --- |
| internal | yes |
| relates | `loosen` |

```rust
pub fn tighten(key: Key) {}
```

## `note_collected`

Notes that the collector freed the object a key held loosely, so the realm never reaches the memory it was in.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
pub fn note_collected(key: Key) {}
```

## `is_collected`

Whether the collector freed the object a key held loosely.

| Attribute | Value |
| --- | --- |
| internal | yes |
| relates | `note_collected` |

```rust
pub fn is_collected(key: Key) -> bool {}
```

## `release_queued`

Enters the game's realm, if a key is waiting to be released or held loosely, and lets go of or loosens what those keys hold; the extension calls it every frame.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
pub fn release_queued() {}
```

## `rerun`

Runs a file again at the game's realm's next frame, with the source it has then, if it has run; it never waits for the realm, so Godot reloads a script on any thread.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
pub fn rerun(path: &str) {}
```

## `Rerun`

The messages the class of a file running again is sent, when it answers them: one before the run, with the file's path, to take back what its last run declared; one after a clean run, to remove what the last run defined and this one did not; and one with each held object of the class, made before the run.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
pub struct Rerun {
    pub withdraw: &'static CStr,
    pub prune: &'static CStr,
    pub adopt: &'static CStr,
}
```

## `Reruns`

What running changed files again did in a frame: whether any file ran, so what Godot was told of the classes can be told anew, and the files whose classes were made afresh, whose nodes need objects of the new classes.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
pub struct Reruns {
    pub has_run: bool,
    pub remake_paths: Vec<String>,
}
```

## `rerun_queued`

Runs again each file whose source changed, if the game's realm is open: the class of a file that ran cleanly is sent what the `Rerun` names, and the file keeps what it changes if it raises; one that raised runs again all or nothing. A class whose source declares another superclass is made afresh, or put back if the file raises, and the classes inheriting it are made afresh after it. What a file raises is written to the realm's log; the extension calls it every frame.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
pub fn rerun_queued(rerun: &Rerun) -> Reruns {}
```

## `Realm`

Where the game's Ruby runs, handed only to the body of an entry.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
pub struct Realm;
```

## `Realm::open`

Opens a realm that runs the files it is given and whose words go to the log it is given, extended by what every realm of its kind has before its class index takes the files in.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
impl Realm {
    pub fn open(files: impl Files + 'static, log: impl Log + 'static, extend: impl FnOnce(&Realm) -> Result<(), RubyError>) -> Result<Self, RubyError> {}
}
```

## `Realm::run`

Runs the Ruby file at a path once, with the source the realm's files give for it.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
impl Realm {
    pub fn run(&self, path: &str) -> Result<(), RubyError> {}
}
```

## `Realm::install`

Adds an extension - a beni gem - to what Ruby sees in the realm.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
impl Realm {
    pub fn install<G: Gem>(&self) -> Result<(), RubyError> {}
}
```

## `Realm::call`

Calls a method on the constant a name spells with as many arguments as it is given, none included, and answers what it returned as the Rust type asked for, converted as mruby converts a method's argument.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
impl Realm {
    pub fn call<A: IntoValue, R: TryConvert>(&self, receiver: &str, method: &CStr, args: impl IntoIterator<Item = A>) -> Result<R, RubyError> {}
}
```

## `Key`

What something outside a realm keeps for the Ruby object the realm holds for it, rather than the object; the outside names it, as `derive_object_key` does for a scripted object.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
pub struct Key;

impl From<i64> for Key {}
```

## `Realm::build`

Runs the Ruby file at a path once, and holds under a key the object a method makes with the arguments given when called on the class the path names, unless the key holds an object already or the file, still running, has not yet defined the class; answers which, so the caller initializes only the object it made and asks again for a class still to come.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
impl Realm {
    pub fn build<A: IntoValue>(&self, path: &str, key: Key, make: &CStr, args: impl IntoIterator<Item = A>) -> Result<Build, RubyError> {}
}
```

## `Build`

What building an object for a key came to: made now, held already, or waiting for its file to define the class.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
pub enum Build {
    New,
    Existing,
    Pending,
}
```

## `Realm::send`

Calls a method on the object a key holds, and answers what it returned as the Rust type asked for, converted as mruby converts a method's argument.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
impl Realm {
    pub fn send<A: IntoValue, R: TryConvert>(&self, key: Key, method: &str, args: impl IntoIterator<Item = A>) -> Result<R, RubyError> {}
}
```

## `Realm::send_awaiting`

Calls a method on the object a key holds as `Realm::send` does, but in a fiber of its own where it may await, answering what it returned at once or a Signal emitted once it ends; what it answers is reported under the method's own name.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
impl Realm {
    pub fn send_awaiting<A: IntoValue, R: TryConvert>(&self, key: Key, method: &str, args: impl IntoIterator<Item = A>) -> Result<R, RubyError> {}
}
```

## `RubyError`

Why Ruby could not do what it was asked, read out of the realm as a value so a component writes it to the log.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
pub struct RubyError;
```

## `RubyError::write`

Writes the error to a log, at its Ruby line when it has one.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
impl RubyError {
    pub fn write(&self, log: &(impl Log + ?Sized)) {}
}
```

## `RubyError::is_from_opener`

Whether the error comes from the opener of the game's realm, which failed and is answered at every entry until the realm is closed.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
impl RubyError {
    pub fn is_from_opener(&self) -> bool {}
}
```

## `Files`

The Ruby files a realm runs: which there are, for its class index, and what each one's source is. A realm is given them as it opens, so it never knows where they are kept.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
pub trait Files: Send {}
```

## `Files::paths`

Every file the class index takes in, by path.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
pub trait Files {
    fn paths(&self) -> Vec<String>;
}
```

## `Files::roots`

The root directories the class index names the files from; only `res://` for files that give none.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
pub trait Files {
    fn roots(&self) -> Roots {}
}
```

## `Files::source_by_path`

The source of the file at a path, or why there is none.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
pub trait Files {
    fn source_by_path(&self, path: &str) -> Result<String, String>;
}
```

## `Files::rewrite_source`

What the realm compiles of a file's source, so what the language a realm serves does to a file before it runs is the files' to give, and the realm knows none of it.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
pub trait Files {
    fn rewrite_source<'a>(&self, source: &'a str) -> Cow<'a, str> {}
}
```

## `Files::declarations_by_path`

What the file at a path declares before it runs, which the realm keeps as it runs the file.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
pub trait Files {
    fn declarations_by_path(&self, path: &str) -> Declarations;
}
```

## `Files::file_by_name`

The file a constant path written inside namespaces names among these files, as `ClassIndex::file_by_name` finds it; files kept between questions keep their index too.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
pub trait Files {
    fn file_by_name(&self, scope: &[String], names: &[String]) -> Option<String> {}
}
```

## `Files::collect_definitions_around`

What these files' class index names around a file, as `ClassIndex::collect_definitions_around` finds it; files kept between questions keep their index too.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
pub trait Files {
    fn collect_definitions_around(&self, path: &str) -> Vec<Definition> {}
}
```

## `Declarations`

What a file declares before it runs: the constants its statements write, each as the names written from the top level, which the realm loads before the statements open them, the superclass its class extends when something relies on it, which the realm holds the class to once the file has run, the names its class body's `export` and `signal` calls spell out, and what each method its source defines calls.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
pub struct Declarations;
```

## `Parent`

The superclass a file's class is held to: the class another file's path names, or a constant no file names, spelled from the top level.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
pub enum Parent {}
```

## `Log`

Where a realm's words go: what Ruby prints, and the records placed at a Ruby file and line.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
pub trait Log: Send {}
```

## `Log::print_line`

A line Ruby prints, as `puts` and `p` write one.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
pub trait Log {
    fn print_line(&self, text: &str);
}
```

## `Log::print`

Text Ruby prints as it is, as `print` writes it.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
pub trait Log {
    fn print(&self, text: &str);
}
```

## `Log::record`

An error, a warning or a script error, at a Ruby file and line when it has one.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
pub trait Log {
    fn record(&self, level: Level, at: Option<&Location>, text: &str);
}
```

## `Log::record_exception`

An exception, as a script error at the first frame of its backtrace, with the frames that name a line, most recent first.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
pub trait Log {
    fn record_exception(&self, text: &str, backtrace: &[Location]) {}
}
```

## `Realm::attach_debugger`

Stops the Ruby a realm runs where the debugger it is given asks, from then on.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
impl Realm {
    pub fn attach_debugger(&mut self, debugger: impl Debugger + 'static) {}
}
```

## `Debugger`

What a realm stops for: breakpoints, and steps counted as Godot's script debugger counts them.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
pub trait Debugger: Send {}
```

## `Debugger::is_breakpoint`

Whether a line of a file holds a breakpoint.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
pub trait Debugger {
    fn is_breakpoint(&self, line: u32, file: &str) -> bool;
}
```

## `Debugger::lines_left`

The lines a step has left to pass, none while no step is under way.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
pub trait Debugger {
    fn lines_left(&self) -> i32;
}
```

## `Debugger::set_lines_left`

Counts down the lines a step has left to pass.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
pub trait Debugger {
    fn set_lines_left(&self, lines: i32);
}
```

## `Debugger::depth`

How many calls deeper than its start a step is, negative when it stops in any of them.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
pub trait Debugger {
    fn depth(&self) -> i32;
}
```

## `Debugger::set_depth`

Keeps a step's depth as calls go in and return.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
pub trait Debugger {
    fn set_depth(&self, depth: i32);
}
```

## `Debugger::stop`

Holds the Ruby at a stack, nearest frame first, until the debugger lets it go on.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
pub trait Debugger {
    fn stop(&self, stack: &[Location]);
}
```

## `Debugger::poll`

Lets the debugger take in what it was sent, as each line does.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
pub trait Debugger {
    fn poll(&self);
}
```

## `Level`

How serious a record is.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
pub enum Level {}
```

## `Location`

A line of a Ruby file, and the method it is in when it names one.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
pub struct Location;
```

## `Frame`

A frame a debugger stopped in: where it stands and its local variables.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
pub struct Frame;
```

## `Local`

A local variable of a stopped frame, by name.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
pub struct Local;
```

## `LocalValue`

What a local variable holds, as far as a stop reads it without running Ruby.

| Attribute | Value |
| --- | --- |
| internal | yes |

```rust
pub enum LocalValue {}
```
