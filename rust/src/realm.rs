use std::borrow::Cow;
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{BTreeSet, HashMap, VecDeque};
use std::ffi::CStr;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

use beni::debug::DebugInspector;
use beni::{
    Class as _, Error, FromValue, Gem, IntoValue, Module as _, Mrb, Qtrue, RClass, ReprValue,
    Symbol, TryConvert, Value, value::Opaque,
};
use rustc_hash::FxHashMap;
use smallvec::SmallVec;

use crate::compiler;
use crate::snapshot::{self, Heading, MethodCalls, Property, Rpc, Signal, Snapshot};

#[cfg(mrb_debug_hook)]
mod debugger;
mod executor;
mod extensions;
mod index;
mod loader;
mod methods;
mod print;
mod reentrant_lock;
mod registry;

#[cfg(mrb_debug_hook)]
pub use debugger::{Debugger, Frame, Local, LocalValue};
use executor::Declaration;
use extensions::ExtensionData;
pub use index::{ClassIndex, Roots, join_inner_path, normalize, split_inner_path};
#[cfg(feature = "editor")]
pub use index::{Definition, camelize};
use reentrant_lock::{ReentrantLock, ReentrantLockGuard, Watch};
use registry::Registry;
pub use registry::{Key, is_collected, note_collected};

/// Where the game's Ruby runs: an `mrb_state`, the bookkeeping kept beside
/// it, and the extensions installed into it. It opens at the first entry, one
/// thread at a time is inside it, and it hands out Rust values rather than
/// Ruby ones.
pub struct Realm {
    mrb: Mrb,
}

/// How serious a record is.
#[derive(Clone, Copy)]
pub enum Level {
    Error,
    Warn,
    /// Ruby that fails as a script: a file that does not parse, or an
    /// exception it raises, the way Godot reports a GDScript one.
    ScriptError,
}

/// A line of a Ruby file, and the method it is in when it names one.
#[derive(Clone)]
pub struct Location {
    pub file: String,
    pub line: u32,
    pub function: String,
}

impl Location {
    /// A line of a file, in no method it names.
    pub fn new(file: String, line: u32) -> Self {
        Self {
            file,
            line,
            function: String::new(),
        }
    }
}

/// The Ruby files a realm runs: which there are, for its class index, and
/// what each one's source is. A realm is given them as it opens, so it never
/// knows where they are kept.
pub trait Files: Send {
    /// Every file the class index takes in, by path.
    fn paths(&self) -> Vec<String>;
    /// The root directories the class index names those files from.
    fn roots(&self) -> Roots {
        Roots::default()
    }
    /// The source of the file at `path`, or why there is none.
    fn source_by_path(&self, path: &str) -> Result<String, String>;
    /// What the realm compiles of a file's `source`: the source itself,
    /// unless what is given the files rewrites it as the language it serves
    /// runs a file.
    fn rewrite_source<'a>(&self, source: &'a str) -> Cow<'a, str> {
        Cow::Borrowed(source)
    }
    /// What the file at `path` declares before it runs.
    fn declarations_by_path(&self, path: &str) -> Declarations;
    /// The file the constant path `names`, written inside the namespaces
    /// `scope`, names among these files.
    fn file_by_name(&self, scope: &[String], names: &[String]) -> Option<String> {
        ClassIndex::with_files(self.paths(), self.roots()).file_by_name(scope, names)
    }
    #[cfg(feature = "editor")]
    /// What these files' class index names directly inside each namespace
    /// the file at `path` is named in, from the top level inward.
    fn collect_definitions_around(&self, path: &str) -> Vec<Definition> {
        ClassIndex::with_files(self.paths(), self.roots()).collect_definitions_around(path)
    }
}

/// What a file declares before it runs.
#[derive(Debug, Default)]
pub struct Declarations {
    /// The constants its statements write, each as its names from the top
    /// level; the realm loads them before the statements open them.
    pub constant_paths: Vec<Vec<String>>,
    /// The superclass its class extends when something relies on it; once the
    /// file has run, a class extending another raises `TypeError`.
    pub parent: Option<Parent>,
    /// The names its class body's `export` calls spell out.
    pub exports: Vec<String>,
    /// The names its class body's `signal` calls spell out.
    pub signals: Vec<String>,
    /// What each method its source defines calls.
    pub method_calls: Vec<MethodCalls>,
}

/// The superclass a file's class is held to.
#[derive(Debug)]
pub enum Parent {
    /// The class the file at this path names.
    File(String),
    /// A constant no file names, as its names from the top level.
    Constant(Vec<String>),
}

/// Where a realm's words go: what Ruby prints, and the records placed at a
/// Ruby file and line. A realm is given one as it opens, so it never knows
/// whose log it writes to.
pub trait Log: Send {
    /// A line Ruby prints, as `puts` and `p` write one.
    fn print_line(&self, text: &str);
    /// Text Ruby prints as it is, as `print` writes it.
    fn print(&self, text: &str);
    /// An error, a warning or a script error, at a Ruby file and line when
    /// it has one.
    #[track_caller]
    fn record(&self, level: Level, at: Option<&Location>, text: &str);
    /// An exception, a script error at the first frame of its backtrace,
    /// with the frames that name a line, most recent first.
    fn record_exception(&self, text: &str, backtrace: &[Location]) {
        self.record(Level::ScriptError, backtrace.first(), text);
    }
}

/// What a realm keeps beside its `mrb_state`, in the state's user data so
/// Ruby's calls back into Rust reach it from the state they are given.
struct Bookkeeping {
    files: Box<dyn Files>,
    log: Box<dyn Log>,
    index: RefCell<ClassIndex>,
    runs: executor::Runs,
    registry: Registry,
    // What the files that have run declare, published once each of them has
    // run, so what any thread reads is never half-declared.
    snapshot: RefCell<Arc<Snapshot>>,
    // The paths of the files whose class takes in each module, by the
    // module's identity: a method Ruby adds to one later is one Godot may call
    // on a node of every class taking it in.
    takers: RefCell<HashMap<i64, BTreeSet<String>>>,
    // The paths of the files whose class Ruby changed the methods of since
    // they were last read.
    changed: RefCell<BTreeSet<String>>,
    // Set while the realm defines a directory's module, which no file created.
    is_defining_namespace: Cell<bool>,
    // How the Ruby running now started, while any does; a debugger reads it
    // as it stops.
    outermost: Arc<Outermost>,
    // How each constant defined since the realm opened is spelled, by the
    // key the class index matches it with.
    spellings: RefCell<HashMap<Vec<String>, Opaque<Symbol>>>,
    // The symbol of each method name Rust has sent, interned once.
    method_symbols: RefCell<FxHashMap<String, Opaque<Symbol>>>,
    // What each extension keeps for the realm, by its type.
    extension_data: ExtensionData,
    // The names the project's files spell, kept once a debugger is attached,
    // so a stop names what it reads.
    #[cfg(mrb_debug_hook)]
    names: OnceCell<Arc<debugger::Names>>,
}

// How the Ruby running now started, while any does.
#[derive(Default)]
struct Outermost(AtomicU8);

impl Outermost {
    fn get(&self) -> Option<Origin> {
        match self.0.load(Ordering::Relaxed) {
            1 => Some(Origin::Run),
            2 => Some(Origin::Call),
            _ => None,
        }
    }

    // Whether the outermost of `count` frames, nearest first, can be the top
    // level of the last file run, which finished: under a call from Rust it
    // lies below the frame running, as a fiber's block running a line, the
    // fiber's only frame, never does.
    fn has_finished_frame(&self, count: usize) -> bool {
        matches!(self.get(), Some(Origin::Call)) && count > 1
    }

    fn set(&self, origin: Option<Origin>) {
        let code = match origin {
            None => 0,
            Some(Origin::Run) => 1,
            Some(Origin::Call) => 2,
        };
        self.0.store(code, Ordering::Relaxed);
    }
}

// The realm's outermost Ruby while it runs, forgotten once it returns or
// panics; an entry inside it leaves it as it is.
struct OutermostGuard<'a>(Option<&'a Outermost>);

impl<'a> OutermostGuard<'a> {
    fn start(outermost: &'a Outermost, origin: Origin) -> Self {
        if outermost.get().is_some() {
            return Self(None);
        }
        outermost.set(Some(origin));
        Self(Some(outermost))
    }
}

impl Drop for OutermostGuard<'_> {
    fn drop(&mut self) {
        if let Some(outermost) = self.0 {
            outermost.set(None);
        }
    }
}

/// How the realm's outermost Ruby started. mruby runs a file's top level from
/// Rust in its base frame and leaves it there once the file has run, so under
/// a call from Rust a backtrace ends with a top level that finished.
#[derive(Clone, Copy)]
enum Origin {
    Run,
    Call,
}

// The symbol `name` interns to in `mrb`'s realm, interned once, since
// interning searches every name the realm has.
fn symbol_by_name(mrb: &Mrb, name: &str) -> Result<Symbol, Error> {
    let symbols = &bookkeeping(mrb).method_symbols;
    if let Some(&symbol) = symbols.borrow().get(name) {
        return Ok(mrb.get_inner(symbol));
    }
    let symbol = Symbol::from(mrb.intern(name.as_bytes())?);
    symbols.borrow_mut().insert(name.to_owned(), symbol.into());
    Ok(symbol)
}

// The constant path the file at `path` spells in `mrb`'s realm.
fn key_by_path(mrb: &Mrb, path: &str) -> index::ConstantKey {
    bookkeeping(mrb).index.borrow().key_by_path(path)
}

// The bookkeeping `mrb`'s realm put there as it opened.
fn bookkeeping(mrb: &Mrb) -> &Bookkeeping {
    mrb.user_data()
        .expect("a realm keeps its bookkeeping from the moment it opens")
}

// Compiles and runs `source` under `name` in the realm `mrb` belongs to,
// writing what the compiler warns about to the log at its line.
fn compile(mrb: &Mrb, name: &CStr, source: &str) -> Result<(), Error> {
    let file = name.to_string_lossy();
    #[cfg(mrb_debug_hook)]
    debugger::learn_names(mrb, &file, source);
    compiler::run(mrb, name, source, |warning| {
        let at = Location::new(file.clone().into_owned(), warning.line);
        bookkeeping(mrb)
            .log
            .record(Level::Warn, Some(&at), &warning.message);
    })
}

type Opener = Box<dyn Fn() -> Result<Realm, RubyError> + Send>;

// The way the game's realm opens, given before anything enters it.
static OPENER: Mutex<Option<Opener>> = Mutex::new(None);
// A thread inside the game's realm enters it again, since Godot calls back
// into scripts while the Ruby it started still runs.
static GAME: ReentrantLock<RefCell<Game>> = ReentrantLock::new(RefCell::new(Game::Closed));
// How many entries one thread holds at once before the next fails. Every
// entry past the first is Ruby calling the engine calling Ruby, which takes
// about 12 KiB of a debug build's stack and 5 KiB of a release build's, so
// the 23 of them stay within the 512 KiB the smallest thread stack holds.
const DEEPEST_ENTRY: usize = 24;
// Keys let go of on any thread, waiting for the game's realm to take them.
static RELEASES: Mutex<Vec<Key>> = Mutex::new(Vec::new());
// Keys whose object is to be held loosely or firmly, as its reference-counted
// engine object's count last said, waiting for the game's realm; true holds
// it firmly.
static HOLDINGS: Mutex<Vec<(Key, bool)>> = Mutex::new(Vec::new());
// Whether a key may be waiting in either queue, set once one is queued, so
// an entry finding nothing queued takes neither lock.
static QUEUED: AtomicBool = AtomicBool::new(false);
// Paths of files whose source changed, waiting for the game's realm's next
// frame to run them again.
static SOURCE_CHANGES: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// How the game's realm tells of a thread that has waited `patience` for
/// it: in `log`, naming each thread as `thread_name` names the one calling.
pub struct Waits {
    pub patience: Duration,
    pub log: Box<dyn Log + Sync>,
    pub thread_name: fn() -> String,
}

// How long waits for the game's realm are told of; the first given stays.
static WAITS: OnceLock<Waits> = OnceLock::new();

thread_local! {
    // The name this thread goes by when a wait for the realm is told of.
    static THREAD_NAME: OnceCell<Arc<str>> = const { OnceCell::new() };
}

/// Has the game's realm tell of a thread waiting long for it as `waits`
/// says, since a thread waiting for one that waits for it never goes on.
pub fn watch_waits(waits: Waits) {
    WAITS.set(waits).ok();
}

// Takes the game's realm, telling of a wait for it that outlasts the
// patience it was given.
fn lock_game() -> ReentrantLockGuard<'static, RefCell<Game>> {
    let Some(waits) = WAITS.get() else {
        return GAME.lock();
    };
    THREAD_NAME.with(|name| {
        let name = name.get_or_init(|| Arc::from((waits.thread_name)()));
        let report = |holder: &str, wait: Duration| {
            let text = format!(
                "{name} has waited {:.1} s for the game's realm, which {holder} holds; neither goes on if {holder} waits for {name}",
                wait.as_secs_f64()
            );
            waits.log.record(Level::Warn, None, &text);
        };
        GAME.lock_watched(Some(&Watch {
            name,
            patience: waits.patience,
            report: &report,
        }))
    })
}

// The way the game's realm opens, which an opener that panicked leaves as it
// was, so the lock is taken whether or not that poisoned it.
fn opener() -> MutexGuard<'static, Option<Opener>> {
    OPENER.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Gives the game's realm the way it opens, which its first entry uses.
pub fn prepare(open: impl Fn() -> Result<Realm, RubyError> + Send + 'static) {
    *opener() = Some(Box::new(open));
}

/// The game's realm, as far as it has come.
enum Game {
    Closed,
    Opening,
    Open(Realm),
    // The way it opens failed or panicked; trying again would fail the same
    // way at every entry, so it stays failed until it is closed.
    Failed,
}

/// Runs `body` inside the game's realm, opening the realm first, the way it
/// was prepared, if this is its first entry; a realm that failed to open
/// fails every entry until it is closed. A thread already inside enters
/// again, unless it is already as deep as its stack allows.
pub fn enter<T>(body: impl FnOnce(&Realm) -> Result<T, RubyError>) -> Result<T, RubyError> {
    let game = lock_game();
    if game.depth() > DEEPEST_ENTRY {
        return Err(RubyError::from_message(format!(
            "SystemStackError: the game's realm is already entered {DEEPEST_ENTRY} deep on this thread"
        )));
    }
    if matches!(*game.borrow(), Game::Closed) {
        open_game(&game)?;
    }
    let game = game.borrow();
    match &*game {
        Game::Open(realm) => {
            realm.release_queued();
            body(realm)
        }
        Game::Failed => Err(RubyError::from_message(
            "the game's realm failed to open, and opens again only once closed".to_owned(),
        )
        .into_opener_error()),
        Game::Closed | Game::Opening => Err(RubyError::from_message(
            "the game's realm was entered while it opens".to_owned(),
        )),
    }
}

// The game's realm while it opens. It fails unless it opened, so an opener
// that fails or panics is not tried again until the realm is closed.
struct Opening<'a>(&'a RefCell<Game>);

impl<'a> Opening<'a> {
    fn start(game: &'a RefCell<Game>) -> Self {
        *game.borrow_mut() = Game::Opening;
        Self(game)
    }

    fn finish(self, realm: Realm) {
        *self.0.borrow_mut() = Game::Open(realm);
    }
}

impl Drop for Opening<'_> {
    fn drop(&mut self) {
        let mut game = self.0.borrow_mut();
        if matches!(*game, Game::Opening) {
            *game = Game::Failed;
        }
    }
}

// Opens the game's realm the way it was prepared, holding no borrow of it, so
// what it opens with may enter and be refused. A realm not prepared yet stays
// closed, for the entry after it is prepared to open.
fn open_game(game: &RefCell<Game>) -> Result<(), RubyError> {
    let opener = opener();
    let open = opener.as_ref().ok_or_else(|| {
        RubyError::from_message("the game's realm was entered before it was prepared".to_owned())
    })?;
    let opening = Opening::start(game);
    opening.finish(open().map_err(RubyError::into_opener_error)?);
    Ok(())
}

/// Takes `signal` as declared by `class`, whose file is running now in the
/// realm `mrb` belongs to, refusing a name the class or one of its ancestors
/// declared already; a declaration made while no file runs belongs to no
/// class and is not taken.
pub fn declare_signal(mrb: &Mrb, class: RClass, signal: Signal) -> Result<(), Error> {
    executor::declare(mrb, class, Declaration::Signal(signal))
}

/// Takes `property` as exported by `class`, whose file is running now in the
/// realm `mrb` belongs to, refusing a name the class or one of its ancestors
/// declared already; a declaration made while no file runs belongs to no
/// class and is not taken.
pub fn declare_export(mrb: &Mrb, class: RClass, property: Property) -> Result<(), Error> {
    executor::declare(mrb, class, Declaration::Property(property))
}

/// Takes `rpc` as declared by a class of the file running now in the realm
/// `mrb` belongs to, refusing a name the class declared already as another
/// member; a declaration made while no file runs is not taken.
pub fn declare_rpc(mrb: &Mrb, class: RClass, rpc: Rpc) -> Result<(), Error> {
    executor::declare(mrb, class, Declaration::Rpc(rpc))
}

/// Takes `heading` as written by `class` in the file running now in the
/// realm `mrb` belongs to: a heading names no member, so nothing is refused
/// for having been written before.
pub fn declare_heading(mrb: &Mrb, class: RClass, heading: Heading) {
    executor::declare_heading(mrb, class, heading);
}

/// Whether this thread is inside the game's realm. Something outside asks
/// before reaching for what only the realm can answer, since entering it
/// from another thread waits for the one inside.
pub fn is_inside() -> bool {
    GAME.is_held_here()
}

/// Holds `object` under `key` in the realm `mrb` belongs to, for an
/// extension making an object something outside keeps the key for.
pub fn hold(mrb: &Mrb, key: Key, object: Value) -> Result<(), Error> {
    bookkeeping(mrb).registry.hold(mrb, key, object)
}

/// Holds `object` in the realm `mrb` belongs to under a key the realm names,
/// which no node's key ever is.
pub fn hold_new(mrb: &Mrb, object: Value) -> Result<Key, Error> {
    bookkeeping(mrb).registry.hold_new(mrb, object)
}

/// The Ruby object `key` holds in the realm `mrb` belongs to, if it holds
/// one.
pub fn object_by_key(mrb: &Mrb, key: Key) -> Option<Value> {
    bookkeeping(mrb).registry.object_by_key(mrb, key).ok()
}

/// What an extension keeps for the realm `mrb` belongs to, one value of each
/// type, made the first time it is asked for, so nothing an extension
/// remembers of a realm outlives it.
pub fn extension_data<T: Default + Send + 'static>(mrb: &Mrb) -> &T {
    bookkeeping(mrb).extension_data.data_by_type()
}

/// The file the class index of the realm `mrb` belongs to names for the
/// constant `names` spells from Object.
pub fn file_by_constant(mrb: &Mrb, names: &[String]) -> Option<String> {
    let key: Vec<String> = names.iter().map(|name| normalize(name)).collect();
    match bookkeeping(mrb).index.borrow().definition_by_key(&key)? {
        index::Definition::File(path) => Some(path),
        index::Definition::Namespace(_) => None,
    }
}

/// The frames the Ruby running in the realm `mrb` was called through, most
/// recent first, as an exception raised here would carry them, read off the
/// frame stack without running Ruby.
pub fn collect_backtrace(mrb: &Mrb) -> Vec<Location> {
    filter_locations(mrb, read_frames(mrb))
}

/// The frames of the project's Ruby this thread runs in the game's realm,
/// most recent first, none outside it. It runs no Ruby, so it answers what
/// Godot asks of the language as it prints; what the extension's own Ruby
/// reports is placed already, so its frames are left out.
pub fn collect_running_backtrace() -> Vec<Location> {
    if !is_inside() {
        return Vec::new();
    }
    let game = lock_game();
    let Ok(held) = game.try_borrow() else {
        return Vec::new();
    };
    let Game::Open(realm) = &*held else {
        return Vec::new();
    };
    let mut frames = collect_backtrace(&realm.mrb);
    frames.retain(|frame| !frame.file.starts_with(EXTENSION_DIRECTORY));
    frames
}

// The frames of the running fiber in `mrb` that stand at a line, nearest
// first, each in the method it runs.
fn read_frames(mrb: &Mrb) -> Vec<Location> {
    let mut frames = Vec::new();
    mrb.debug_inspector_open(|inspector| {
        let count = inspector.frame_depth(0).map_or(0, |depth| depth + 1);
        frames = (0..count)
            .filter_map(|index| {
                let mut frame = locate_frame(inspector, index)?;
                if let Some(id) = inspector.frame_method_id(index) {
                    frame.function = id.name(mrb).unwrap_or_default();
                }
                Some(frame)
            })
            .collect();
    })
    .ok();
    frames
}

// Where the frame `index` stands, in no method it names; nothing for a frame
// running Rust or C code, or code that carries no line numbers.
fn locate_frame(inspector: DebugInspector<'_>, index: usize) -> Option<Location> {
    let file = inspector.frame_path(index)?;
    let line = inspector.frame_lineno(index)?;
    Some(Location::new(file.into_owned(), line.get() as u32))
}

/// Lets go of the object `key` holds at the realm's next entry or frame,
/// never waiting for the realm, so whatever frees a node never waits for Ruby.
pub fn release(key: Key) {
    RELEASES.lock().unwrap().push(key);
    QUEUED.store(true, Ordering::Release);
}

/// Holds the object `key` holds loosely at the realm's next entry or frame,
/// never waiting for the realm: only Ruby holds its reference-counted engine
/// object now, so the collector may free both once Ruby no longer reaches it.
pub fn loosen(key: Key) {
    queue_holding(key, false);
}

/// Holds the object `key` holds as firmly as any other, since the engine
/// holds its reference-counted engine object again. Inside the game's realm
/// it is held now, since Ruby running there may collect it next; outside, at
/// the realm's next entry or frame.
pub fn tighten(key: Key) {
    if !is_inside() {
        queue_holding(key, true);
        return;
    }
    HOLDINGS
        .lock()
        .unwrap()
        .retain(|(waiting, _)| *waiting != key);
    let game = lock_game();
    if let Game::Open(realm) = &*game.borrow() {
        bookkeeping(&realm.mrb)
            .registry
            .tighten(&realm.mrb, key)
            .ok();
    }
}

// Replaces what `key` waits for with `is_firm`, the count's last word.
fn queue_holding(key: Key, is_firm: bool) {
    let mut holdings = HOLDINGS.lock().unwrap();
    holdings.retain(|(waiting, _)| *waiting != key);
    holdings.push((key, is_firm));
    QUEUED.store(true, Ordering::Release);
}

/// Holds `object` under `key` loosely in the realm `mrb` belongs to, for an
/// object standing for a reference-counted engine object only Ruby holds.
pub fn hold_loose(mrb: &Mrb, key: Key, object: Value) {
    bookkeeping(mrb).registry.hold_loose(key, object);
}

/// Lets go of the objects released keys hold, and holds loosely those whose
/// engine object only Ruby holds, entering the game's realm only when a key
/// is waiting; the extension calls it every frame.
pub fn release_queued() {
    if !QUEUED.load(Ordering::Acquire) {
        return;
    }
    let game = lock_game();
    if let Game::Open(realm) = &*game.borrow() {
        realm.release_queued();
    }
}

/// Runs the file at `path` again at the game's realm's next frame, with the
/// source it has then, if it has run; it never waits for the realm, so Godot
/// reloads a script on any thread, Ruby's included.
pub fn rerun(path: &str) {
    let mut changed = SOURCE_CHANGES.lock().unwrap();
    if !changed.iter().any(|queued| queued == path) {
        changed.push(path.to_owned());
    }
}

/// The messages the class of a file running again is sent, when it answers
/// them: `withdraw` before, with the file's path, to take back what its
/// last run declared; `prune` after a clean run, to remove what the last run
/// defined and this one did not; then `adopt`, with each held object of the
/// class, made before the run.
pub struct Rerun {
    pub withdraw: &'static CStr,
    pub prune: &'static CStr,
    pub adopt: &'static CStr,
}

/// What running changed files again did in a frame.
#[derive(Default)]
pub struct Reruns {
    /// Whether any file ran again, so what was told of the classes is told
    /// anew.
    pub has_run: bool,
    /// The files whose classes were made afresh, the ones inheriting a class
    /// made afresh included, whose objects are of a class gone.
    pub remake_paths: Vec<String>,
}

/// Runs again each file whose source changed, if the game's realm is open;
/// one that has not run is left to run when it is needed. The class of a
/// file that ran cleanly is sent what `rerun` names, and what a file raises
/// is written to the realm's log. A class whose source declares another
/// superclass is made afresh, and the files of the classes inheriting it run
/// again after it, so they are made afresh on it. The extension calls it
/// every frame.
pub fn rerun_queued(rerun: &Rerun) -> Reruns {
    let mut paths: VecDeque<String> = std::mem::take(&mut *SOURCE_CHANGES.lock().unwrap()).into();
    if paths.is_empty() {
        return Reruns::default();
    }
    let game = lock_game();
    let Game::Open(realm) = &*game.borrow() else {
        return Reruns::default();
    };
    let mut remake_paths = Vec::new();
    while let Some(path) = paths.pop_front() {
        match realm.run_again(&path, rerun) {
            Ok(Some(heirs)) => {
                for heir in heirs {
                    if !paths.contains(&heir) {
                        paths.push_back(heir);
                    }
                }
                remake_paths.push(path);
            }
            Ok(None) => {}
            Err(error) => error.write(bookkeeping(&realm.mrb).log.as_ref()),
        }
    }
    Reruns {
        has_run: true,
        remake_paths,
    }
}

#[cfg(any(test, feature = "editor"))]
/// Takes the files at `paths` the game's realm does not name yet into its
/// class index, if it is open, so a file added since it opened loads by name.
pub fn take_in_files(paths: Vec<String>) {
    let game = lock_game();
    if let Game::Open(realm) = &*game.borrow() {
        let added: Vec<String> = {
            let index = bookkeeping(&realm.mrb).index.borrow();
            paths
                .into_iter()
                .filter(|path| !index.is_named(path))
                .collect()
        };
        realm.index_files(added);
    }
}

/// Closes the game's realm, unless this thread is inside it; a key released
/// for it holds nothing in the next.
pub fn close() {
    let game = lock_game();
    if game.is_nested() {
        return;
    }
    *game.borrow_mut() = Game::Closed;
    RELEASES.lock().unwrap().clear();
    HOLDINGS.lock().unwrap().clear();
    QUEUED.store(false, Ordering::Release);
    SOURCE_CHANGES.lock().unwrap().clear();
    snapshot::publish(Arc::default());
}

impl Realm {
    /// Opens a realm that runs `files` and whose words go to `log`, first
    /// given by `extend` what every realm of its kind has, so the class
    /// index sees those names as it takes the files in.
    pub fn open(
        files: impl Files + 'static,
        log: impl Log + 'static,
        extend: impl FnOnce(&Realm) -> Result<(), RubyError>,
    ) -> Result<Self, RubyError> {
        let mut mrb = Mrb::open()
            .map_err(|error| RubyError::from_message(format!("mruby did not open: {error}")))?;
        let paths = files.paths();
        let index = RefCell::new(ClassIndex::new(files.roots()));
        let bookkeeping = Bookkeeping {
            files: Box::new(files),
            log: Box::new(log),
            index,
            runs: executor::Runs::default(),
            registry: Registry::new(&mrb),
            takers: RefCell::default(),
            changed: RefCell::default(),
            snapshot: RefCell::default(),
            is_defining_namespace: Cell::default(),
            outermost: Arc::default(),
            spellings: RefCell::default(),
            method_symbols: RefCell::default(),
            extension_data: ExtensionData::default(),
            #[cfg(mrb_debug_hook)]
            names: OnceCell::new(),
        };
        if mrb.set_user_data(bookkeeping).is_err() {
            return Err(RubyError::from_message(
                "mruby opened holding user data".to_owned(),
            ));
        }
        print::define(&mrb)
            .and_then(|()| loader::define(&mrb))
            .and_then(|()| methods::define(&mrb))
            .map_err(|error| RubyError::from_error(&mrb, None, &error))?;
        let realm = Self { mrb };
        extend(&realm)?;
        realm.index_files(paths);
        Ok(realm)
    }

    // Adds the files at `paths` to the class index, each named from its root
    // directory.
    fn index_files(&self, paths: impl IntoIterator<Item = String>) {
        let _scope = self.mrb.arena_scope();
        let bookkeeping = bookkeeping(&self.mrb);
        bookkeeping.index.borrow_mut().add(
            paths,
            |key| loader::constant_by_key(&self.mrb, key).is_some(),
            bookkeeping.log.as_ref(),
        );
    }

    /// Adds what `G` defines to what Ruby sees in this realm, refusing the
    /// indexed files that name what it added, as the index refuses a file
    /// naming a constant the realm already has.
    pub fn install<G: Gem>(&self) -> Result<(), RubyError> {
        let _scope = self.mrb.arena_scope();
        let bookkeeping = bookkeeping(&self.mrb);
        let missing: Vec<_> = bookkeeping
            .index
            .borrow()
            .file_keys()
            .into_iter()
            .filter(|key| loader::constant_by_key(&self.mrb, key).is_none())
            .collect();
        self.mrb
            .init_gem::<G>()
            .map_err(|error| RubyError::from_error(&self.mrb, None, &error))?;
        let added = missing
            .into_iter()
            .filter(|key| loader::constant_by_key(&self.mrb, key).is_some());
        bookkeeping
            .index
            .borrow_mut()
            .refuse_constants(added, bookkeeping.log.as_ref());
        Ok(())
    }

    /// Runs the file at `path` with the source the realm's files give, unless it
    /// has run in this realm already, whether it succeeded or not.
    pub fn run(&self, path: &str) -> Result<(), RubyError> {
        let _scope = self.mrb.arena_scope();
        self.run_as(Origin::Run, || {
            executor::run(
                &self.mrb,
                path,
                || loader::ensure_opened(&self.mrb, path),
                |parent| loader::keep_parent(&self.mrb, path, parent),
            )
            .map_err(|error| RubyError::from_error(&self.mrb, Some(path), &error))
        })
    }

    // Runs the file at `path` again, its class sent what `rerun` names
    // around the run when the file ran cleanly before it. A class whose
    // source declares another superclass is made afresh, or put back when
    // the file raises; answers then the files of the classes inheriting the
    // one it took the place of.
    fn run_again(&self, path: &str, rerun: &Rerun) -> Result<Option<Vec<String>>, RubyError> {
        let _scope = self.mrb.arena_scope();
        let read = |error| RubyError::from_error(&self.mrb, Some(path), &error);
        self.run_as(Origin::Run, || {
            let ran = executor::has_run(&self.mrb, path);
            if ran && let Some(class) = self.find_respondent(path, rerun.withdraw).map_err(read)? {
                let path_value = self.mrb.str_new(path.as_bytes()).as_value();
                class
                    .funcall::<_, _, Value>(&self.mrb, rerun.withdraw, [path_value])
                    .map_err(read)?;
            }
            let former = if ran {
                loader::take_class_for_remake(&self.mrb, path).map_err(read)?
            } else {
                None
            };
            let run = executor::run_again(
                &self.mrb,
                path,
                || loader::ensure_opened(&self.mrb, path),
                |parent| loader::keep_parent(&self.mrb, path, parent),
            );
            if let Err(error) = run {
                if let Some(former) = former {
                    loader::put_back(&self.mrb, former).map_err(read)?;
                }
                return Err(read(error));
            }
            if ran && let Some(class) = self.find_respondent(path, rerun.prune).map_err(read)? {
                class
                    .funcall::<_, _, Value>(&self.mrb, rerun.prune, ())
                    .map_err(read)?;
            }
            if ran && let Some(class) = self.find_respondent(path, rerun.adopt).map_err(read)? {
                for object in bookkeeping(&self.mrb).registry.objects(&self.mrb) {
                    if object
                        .funcall(&self.mrb, c"is_a?", [class])
                        .map_err(read)
                        .map(Qtrue::from_value)?
                        .is_some()
                    {
                        class
                            .funcall::<_, _, Value>(&self.mrb, rerun.adopt, [object])
                            .map_err(read)?;
                    }
                }
            }
            Ok(former.map(|former| self.find_heirs(path, former.class())))
        })
    }

    // The files other than `path` whose classes extend `class` directly.
    fn find_heirs(&self, path: &str, class: Value) -> Vec<String> {
        executor::clean_run_paths(&self.mrb)
            .into_iter()
            .filter(|heir| heir != path)
            .filter(|heir| {
                loader::constant_by_key(&self.mrb, &key_by_path(&self.mrb, heir))
                    .and_then(RClass::from_value)
                    .and_then(|heir| heir.superclass(&self.mrb))
                    .is_some_and(|superclass| superclass.as_value().is_equal(&self.mrb, class))
            })
            .collect()
    }

    // The class the file at `path` defined, if it answers `message`, even
    // privately.
    fn find_respondent(&self, path: &str, message: &CStr) -> Result<Option<Value>, Error> {
        let Some(class) = loader::constant_by_key(&self.mrb, &key_by_path(&self.mrb, path)) else {
            return Ok(None);
        };
        let name = Symbol::new(&self.mrb, message.to_string_lossy())?.into_value(&self.mrb);
        let answers = class.funcall(
            &self.mrb,
            c"respond_to?",
            [name, true.into_value(&self.mrb)],
        )?;
        Ok(Qtrue::from_value(answers).map(|_| class))
    }

    /// Calls `method` on the constant `receiver` names with `args`, and
    /// answers what it returned as `R`, converted as mruby converts an
    /// argument.
    pub fn call<A: IntoValue, R: TryConvert>(
        &self,
        receiver: &str,
        method: &CStr,
        args: impl IntoIterator<Item = A>,
    ) -> Result<R, RubyError> {
        let _scope = self.mrb.arena_scope();
        let args: Vec<Value> = args
            .into_iter()
            .map(|arg| arg.into_value(&self.mrb))
            .collect();
        let answer = self.run_as(Origin::Call, || {
            self.mrb
                .class_object()
                .const_get::<_, Value>(&self.mrb, receiver)
                .and_then(|receiver| receiver.funcall(&self.mrb, method, args.as_slice()))
                .map_err(|error| RubyError::from_error(&self.mrb, None, &error))
        })?;
        self.to_rust(answer, || {
            format!("{receiver}.{}", method.to_string_lossy())
        })
    }

    // The objects it takes out of the registry stay in the arena only for the
    // call, or the collector would keep each one as long as the realm stays
    // entered.
    fn release_queued(&self) {
        if !QUEUED.swap(false, Ordering::AcqRel) {
            return;
        }
        let _scope = self.mrb.arena_scope();
        let keys = std::mem::take(&mut *RELEASES.lock().unwrap());
        let registry = &bookkeeping(&self.mrb).registry;
        for key in keys {
            registry.release(&self.mrb, key);
        }
        let holdings = std::mem::take(&mut *HOLDINGS.lock().unwrap());
        for (key, is_firm) in holdings {
            if is_firm {
                registry.tighten(&self.mrb, key).ok();
            } else {
                registry.loosen(&self.mrb, key).ok();
            }
        }
    }

    /// Runs the file `path` names once, and holds under `key` the object
    /// `make` answers with `args` on the class its path names, an inner
    /// script's path naming the class inside the file's class, unless `key`
    /// holds one already or the file, still running, has not defined the
    /// class yet. Answers which, so its caller initializes only what it made.
    pub fn build<A: IntoValue>(
        &self,
        path: &str,
        key: Key,
        make: &CStr,
        args: impl IntoIterator<Item = A>,
    ) -> Result<Build, RubyError> {
        let (file, _) = split_inner_path(path);
        self.run(file)?;
        let _scope = self.mrb.arena_scope();
        let registry = &bookkeeping(&self.mrb).registry;
        let read = |error| RubyError::from_error(&self.mrb, Some(path), &error);
        if registry.has_object(&self.mrb, key).map_err(read)? {
            return Ok(Build::Existing);
        }
        let Some(class) = loader::constant_by_key(&self.mrb, &key_by_path(&self.mrb, path)) else {
            if executor::is_running(&self.mrb, file) {
                return Ok(Build::Pending);
            }
            return Err(RubyError::from_message(format!(
                "{path} has not defined the class its path names, so no object of it is built"
            )));
        };
        let args: Vec<Value> = args
            .into_iter()
            .map(|arg| arg.into_value(&self.mrb))
            .collect();
        self.run_as(Origin::Call, || {
            class
                .funcall(&self.mrb, make, args.as_slice())
                .and_then(|object| registry.hold(&self.mrb, key, object))
                .map(|()| Build::New)
                .map_err(read)
        })
    }

    /// Calls `method` with `args` on the object `key` holds, and answers what
    /// it returned as `R`, converted as mruby converts an argument.
    pub fn send<A: IntoValue, R: TryConvert>(
        &self,
        key: Key,
        method: &str,
        args: impl IntoIterator<Item = A>,
    ) -> Result<R, RubyError> {
        let _scope = self.mrb.arena_scope();
        let args: SmallVec<[Value; 4]> = args
            .into_iter()
            .map(|arg| arg.into_value(&self.mrb))
            .collect();
        let answer = self.funcall(key, method, &args)?;
        self.to_rust(answer, || format!("#{method}"))
    }

    /// Calls `method` as `send` does, but in a fiber of its own where it may
    /// await, as `__call_awaiting__` runs it; what it answers is reported
    /// under its own name.
    pub fn send_awaiting<A: IntoValue, R: TryConvert>(
        &self,
        key: Key,
        method: &str,
        args: impl IntoIterator<Item = A>,
    ) -> Result<R, RubyError> {
        let _scope = self.mrb.arena_scope();
        let name = symbol_by_name(&self.mrb, method)
            .map_err(|error| RubyError::from_error(&self.mrb, None, &error))?;
        let args: SmallVec<[Value; 4]> = std::iter::once(name.as_value())
            .chain(args.into_iter().map(|arg| arg.into_value(&self.mrb)))
            .collect();
        let answer = self.funcall(key, "__call_awaiting__", &args)?;
        self.to_rust(answer, || format!("#{method}"))
    }

    // Calls `method` with `args` on the object `key` holds, as Rust calls it.
    fn funcall(&self, key: Key, method: &str, args: &[Value]) -> Result<Value, RubyError> {
        self.run_as(Origin::Call, || {
            bookkeeping(&self.mrb)
                .registry
                .object_by_key(&self.mrb, key)
                .and_then(|object| {
                    let method = symbol_by_name(&self.mrb, method)?;
                    object.funcall(&self.mrb, method, args)
                })
                .map_err(|error| RubyError::from_error(&self.mrb, None, &error))
        })
    }

    // Runs `ruby`, which Rust starts; it is the outermost Ruby when none runs.
    fn run_as<T>(&self, origin: Origin, ruby: impl FnOnce() -> T) -> T {
        let _outermost = OutermostGuard::start(&bookkeeping(&self.mrb).outermost, origin);
        ruby()
    }

    // `answer` as the Rust value its caller takes, or why it is not one.
    fn to_rust<R: TryConvert>(
        &self,
        answer: Value,
        call: impl FnOnce() -> String,
    ) -> Result<R, RubyError> {
        R::try_convert(answer, &self.mrb).map_err(|error| {
            RubyError::from_message(format!(
                "{} answered {}: {}",
                call(),
                answer.inspect(&self.mrb),
                error.message(&self.mrb)
            ))
        })
    }
}

/// What building an object for a key came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Build {
    /// Made now, for its caller to initialize.
    New,
    /// Held already, made by whoever made it.
    Existing,
    /// Not made: its file is still running and has not defined the class.
    Pending,
}

/// Why Ruby could not do what it was asked, read out of the realm so it can
/// be written to a log from anywhere.
pub struct RubyError {
    level: Level,
    message: String,
    at: Option<Location>,
    backtrace: Vec<Location>,
    is_from_opener: bool,
}

impl RubyError {
    fn from_message(message: String) -> Self {
        Self {
            level: Level::Error,
            message,
            at: None,
            backtrace: Vec::new(),
            is_from_opener: false,
        }
    }

    // The same error, told as the game's realm failing to open.
    fn into_opener_error(self) -> Self {
        Self {
            is_from_opener: true,
            ..self
        }
    }

    /// Whether the game's realm failed to open, so nothing reaches it until
    /// it is closed.
    pub fn is_from_opener(&self) -> bool {
        self.is_from_opener
    }

    // A syntax error names its own line, the way Godot reports a script that
    // does not parse; an exception carries the frames of its backtrace that
    // name a line, as GDScript reports one raised at run time. Both read
    // through the realm they came from.
    fn from_error(mrb: &Mrb, path: Option<&str>, error: &Error) -> Self {
        let named = |message: String| match path {
            Some(path) => format!("{path}: {message}"),
            None => message,
        };
        match error {
            Error::Syntax(parse) => Self {
                level: Level::ScriptError,
                message: parse.message().to_owned(),
                at: path.map(|path| Location::new(path.to_owned(), parse.line().into())),
                backtrace: Vec::new(),
                is_from_opener: false,
            },
            Error::Exception(_) => {
                let backtrace = collect_frames(mrb, error);
                if backtrace.is_empty() {
                    Self::from_message(named(error.message(mrb)))
                } else {
                    Self {
                        level: Level::ScriptError,
                        message: error.message(mrb),
                        at: None,
                        backtrace,
                        is_from_opener: false,
                    }
                }
            }
            _ => Self::from_message(named(error.to_string())),
        }
    }

    /// Writes the error to `log`, at its Ruby line when it has one.
    #[track_caller]
    pub fn write(&self, log: &(impl Log + ?Sized)) {
        if self.backtrace.is_empty() {
            log.record(self.level, self.at.as_ref(), &self.message);
        } else {
            log.record_exception(&self.message, &self.backtrace);
        }
    }
}

// Where the Ruby the extension ships is compiled, apart from any project path.
const EXTENSION_DIRECTORY: &str = "godot_mruby/";

// The frames of `error`'s backtrace that name a line, most recent first.
fn collect_frames(mrb: &Mrb, error: &Error) -> Vec<Location> {
    filter_frames(mrb, &error.backtrace(mrb))
}

// The frames of `backtrace` that name a line, most recent first.
fn filter_frames(mrb: &Mrb, backtrace: &[String]) -> Vec<Location> {
    let frames = backtrace
        .iter()
        .filter_map(|frame| parse_location(frame))
        .collect();
    filter_locations(mrb, frames)
}

// The frames Ruby called through among `frames`, most recent first. Under a
// call from Rust, the top level mruby's base frame kept from the last file it
// ran is not one Ruby called through, so an outermost frame in no method is
// left out unless it is the only one, as a fiber's block is. So are the
// frames of the Ruby the extension ships, as minitest leaves out its own, so
// what the extension reports is placed where the project's Ruby called it; a
// backtrace with no project frame keeps them all.
fn filter_locations(mrb: &Mrb, mut frames: Vec<Location>) -> Vec<Location> {
    let has_finished_frame = mrb
        .user_data::<Bookkeeping>()
        .is_some_and(|kept| kept.outermost.has_finished_frame(frames.len()));
    if has_finished_frame && frames.last().is_some_and(|frame| frame.function.is_empty()) {
        frames.pop();
    }
    leave_out_extension_frames(&mut frames, |frame| frame);
    frames
}

// Leaves out the frames of the Ruby the extension ships, each standing at
// the location `locate` reads, unless no frame is the project's.
fn leave_out_extension_frames<T>(frames: &mut Vec<T>, locate: impl Fn(&T) -> &Location) {
    let is_extension = |frame: &T| locate(frame).file.starts_with(EXTENSION_DIRECTORY);
    if !frames.iter().all(is_extension) {
        frames.retain(|frame| !is_extension(frame));
    }
}

// The place a backtrace frame names, as mruby writes one: `file:line`, then
// `:in method` when it is in one. A frame without a line, `(unknown):0`,
// places nothing.
fn parse_location(frame: &str) -> Option<Location> {
    let (place, function) = frame.rsplit_once(":in ").unwrap_or((frame, ""));
    let (file, line) = place.rsplit_once(':')?;
    let line = line.parse().ok().filter(|&line| line > 0)?;
    Some(Location {
        file: file.to_owned(),
        line,
        function: function.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use std::panic;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc;
    use std::sync::{Arc, Mutex, MutexGuard};
    use std::thread;
    use std::time::Duration;

    use super::index::Silence;
    use super::*;

    // The game's realm is one for the whole process, so its tests take turns.
    static TURN: Mutex<()> = Mutex::new(());

    const THING: &str = "res://thing.rb";

    struct Thing;

    impl Files for Thing {
        fn paths(&self) -> Vec<String> {
            vec![THING.to_owned()]
        }

        fn source_by_path(&self, _path: &str) -> Result<String, String> {
            Ok(concat!(
                "class Thing\n",
                "  def answer = 42\n",
                "  def ratio = 1.5\n",
                "  def name = \"thing\"\n",
                "  def fail = raise(\"failed\")\n",
                "end\n"
            )
            .to_owned())
        }

        fn declarations_by_path(&self, _path: &str) -> Declarations {
            Declarations::default()
        }
    }

    const TRIPWIRE: &str = "res://tripwire.rb";

    // A file whose top level raises on its second line.
    struct Raiser;

    impl Files for Raiser {
        fn paths(&self) -> Vec<String> {
            vec![TRIPWIRE.to_owned()]
        }

        fn source_by_path(&self, _path: &str) -> Result<String, String> {
            Ok("ready = true\nraise \"raised at the top\"\n".to_owned())
        }

        fn declarations_by_path(&self, _path: &str) -> Declarations {
            Declarations::default()
        }
    }

    const REFUSER: &str = "res://refuser.rb";

    // A file whose top level, on its second line, calls a method the
    // extension's Ruby defines that raises.
    struct Refuser;

    impl Files for Refuser {
        fn paths(&self) -> Vec<String> {
            vec![REFUSER.to_owned()]
        }

        fn source_by_path(&self, _path: &str) -> Result<String, String> {
            Ok("ready = true\nrefuse\n".to_owned())
        }

        fn declarations_by_path(&self, _path: &str) -> Declarations {
            Declarations::default()
        }
    }

    const BENCH: &str = "res://bench.rb";
    const PATCH: &str = "res://patch.rb";

    // A class's file, and a file that gives the class a method and then
    // raises.
    struct Workshop;

    impl Files for Workshop {
        fn paths(&self) -> Vec<String> {
            vec![BENCH.to_owned(), PATCH.to_owned()]
        }

        fn source_by_path(&self, path: &str) -> Result<String, String> {
            Ok(if path == BENCH {
                "class Bench\nend\n".to_owned()
            } else {
                "class Bench\n  def mend = 1\nend\nraise \"patched\"\n".to_owned()
            })
        }

        fn declarations_by_path(&self, _path: &str) -> Declarations {
            Declarations::default()
        }
    }

    const SWORD: &str = "res://game/items/sword.rb";
    const SHIELD: &str = "res://mods/items/shield.rb";

    // One namespace under two root directories, and a file at the top of
    // `res://` asking for a constant from each.
    struct Armory;

    impl Files for Armory {
        fn paths(&self) -> Vec<String> {
            vec![
                SWORD.to_owned(),
                SHIELD.to_owned(),
                "res://probe.rb".to_owned(),
            ]
        }

        fn roots(&self) -> Roots {
            Roots::new(["res://game".to_owned(), "res://mods/".to_owned()])
        }

        fn source_by_path(&self, path: &str) -> Result<String, String> {
            Ok(match path {
                SWORD => "module Items\n  class Sword\n  end\nend\n",
                SHIELD => "module Items\n  class Shield\n  end\nend\n",
                _ => concat!(
                    "class Probe\n",
                    "  def self.armed(_) = [Items::Sword, Items::Shield].map(&:to_s)",
                    " == %w[Items::Sword Items::Shield] && !Object.const_defined?(:Game)\n",
                    "end\n"
                ),
            }
            .to_owned())
        }

        fn declarations_by_path(&self, _path: &str) -> Declarations {
            Declarations::default()
        }
    }

    // The files at `paths` under `res://` and `res://src`, and a Lamp's file
    // at any other path, as one added since they were listed.
    #[derive(Clone)]
    struct Shelf(Vec<&'static str>);

    impl Files for Shelf {
        fn paths(&self) -> Vec<String> {
            self.0.iter().map(|path| (*path).to_owned()).collect()
        }

        fn roots(&self) -> Roots {
            Roots::new(["res://src".to_owned()])
        }

        fn source_by_path(&self, path: &str) -> Result<String, String> {
            Ok(match path {
                "res://probe.rb" => {
                    "class Probe\n  def self.reach(_) = Lamp.to_s == \"Lamp\"\nend\n"
                }
                _ => "class Lamp\nend\n",
            }
            .to_owned())
        }

        fn declarations_by_path(&self, _path: &str) -> Declarations {
            Declarations::default()
        }
    }

    const REACHER: &str = "res://reacher.rb";

    // A project of `items` library files spread over directories, beside a
    // file whose class reaches each of them by name, counting what the realm
    // asks of it.
    #[derive(Clone)]
    struct Library {
        items: usize,
        asked: Arc<Mutex<Asked>>,
    }

    // How many times the files were listed, and each file's source and
    // declarations read.
    #[derive(Default)]
    struct Asked {
        listings: usize,
        sources: HashMap<String, usize>,
        declarations: HashMap<String, usize>,
    }

    impl Library {
        fn new(items: usize) -> Self {
            Self {
                items,
                asked: Arc::default(),
            }
        }

        fn item_path(index: usize) -> String {
            format!("res://library/shelf_{}/item_{index}.rb", index % 10)
        }
    }

    impl Files for Library {
        fn paths(&self) -> Vec<String> {
            self.asked.lock().unwrap().listings += 1;
            (0..self.items)
                .map(Self::item_path)
                .chain([REACHER.to_owned()])
                .collect()
        }

        fn source_by_path(&self, path: &str) -> Result<String, String> {
            *self
                .asked
                .lock()
                .unwrap()
                .sources
                .entry(path.to_owned())
                .or_default() += 1;
            if path == REACHER {
                return Ok(format!(
                    "class Reacher\n  def self.reach(_)\n    {}.times {{ |index| \
                     Library.const_get(\"Shelf#{{index % 10}}\").const_get(\"Item#{{index}}\") }}\n    \
                     true\n  end\nend\n",
                    self.items
                ));
            }
            let (shelf, item) = path
                .trim_end_matches(".rb")
                .rsplit_once("/item_")
                .and_then(|(shelf, item)| {
                    Some((shelf.rsplit_once("shelf_")?.1.to_owned(), item.to_owned()))
                })
                .ok_or_else(|| format!("no file at {path}"))?;
            Ok(format!(
                "module Library\n  module Shelf{shelf}\n    class Item{item}\n    end\n  end\nend\n"
            ))
        }

        fn declarations_by_path(&self, path: &str) -> Declarations {
            *self
                .asked
                .lock()
                .unwrap()
                .declarations
                .entry(path.to_owned())
                .or_default() += 1;
            Declarations::default()
        }
    }

    // How many times a realm listed its files, and read one library file's
    // source and declarations at most.
    #[derive(Debug, PartialEq)]
    struct Reads {
        listings: usize,
        most_sources: usize,
        most_declarations: usize,
    }

    // What a game's realm over `library` read once its every file was
    // reached by name.
    fn count_reads(library: Library) -> Reads {
        close();
        let files = library.clone();
        prepare(move || Realm::open(files.clone(), Silence, |_| Ok(())));
        let reached = enter(|realm| realm.call::<_, bool>("Reacher", c"reach", [0_i64]));
        assert_eq!(reached.map_err(|error| error.message), Ok(true));
        let asked = library.asked.lock().unwrap();
        let most_by_item = |reads: &HashMap<String, usize>| {
            (0..library.items)
                .map(|index| reads.get(&Library::item_path(index)).copied().unwrap_or(0))
                .max()
                .unwrap_or(0)
        };
        Reads {
            listings: asked.listings,
            most_sources: most_by_item(&asked.sources),
            most_declarations: most_by_item(&asked.declarations),
        }
    }

    // The warnings a realm wrote.
    #[derive(Clone, Default)]
    struct Warnings(Arc<Mutex<Vec<String>>>);

    impl Log for Warnings {
        fn print_line(&self, _text: &str) {}
        fn print(&self, _text: &str) {}
        fn record(&self, level: Level, _at: Option<&Location>, text: &str) {
            if matches!(level, Level::Warn) {
                self.0.lock().unwrap().push(text.to_owned());
            }
        }
    }

    // The frames an error carries, each as `file:line:method`.
    fn format_frames(error: Option<RubyError>) -> Vec<String> {
        error
            .map(|error| error.backtrace)
            .unwrap_or_default()
            .iter()
            .map(|frame| format!("{}:{}:{}", frame.file, frame.line, frame.function))
            .collect()
    }

    // A fresh game's realm holding a Thing, and the key it holds it for.
    fn thing_key() -> (MutexGuard<'static, ()>, Key) {
        let turn = TURN.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        close();
        prepare(|| Realm::open(Thing, Silence, |_| Ok(())));
        let key = Key::from(1);
        enter(|realm| realm.build(THING, key, c"new", no_args()))
            .unwrap_or_else(|_| panic!("a Thing is built"));
        (turn, key)
    }

    fn no_args() -> std::iter::Empty<Value> {
        std::iter::empty()
    }

    // @behavior RO-001
    #[test]
    fn a_released_key_no_longer_reaches_its_object() {
        let (_turn, key) = thing_key();

        release(key);
        let sent = enter(|realm| realm.send::<_, i64>(key, "answer", no_args()));

        assert!(sent.is_err_and(|error| error.message.contains("the object was released")));
    }

    // @behavior RO-004
    #[test]
    fn an_answer_converts_to_what_its_caller_takes_as_an_argument_does() {
        let (_turn, key) = thing_key();

        let sent = enter(|realm| realm.send::<_, i64>(key, "ratio", no_args()));

        assert_eq!(sent.ok(), Some(1));
    }

    // @behavior RO-005
    #[test]
    fn an_answer_the_caller_cannot_take_names_the_call_and_why() {
        let (_turn, key) = thing_key();

        let sent = enter(|realm| realm.send::<_, i64>(key, "name", no_args()));

        let message = sent.err().map(|error| error.message);
        assert_eq!(
            message.as_deref(),
            Some("#name answered \"thing\": String cannot be converted to Integer")
        );
    }

    // @behavior RR-004 RR-006
    #[test]
    fn a_raised_backtrace_holds_only_the_frames_ruby_called_through() {
        let (_turn, key) = thing_key();

        let sent = enter(|realm| realm.send::<_, i64>(key, "fail", no_args()));

        assert_eq!(format_frames(sent.err()), ["res://thing.rb:5:fail"]);
    }

    // @behavior RD-075
    #[test]
    fn a_method_a_file_that_raised_gave_a_class_is_published() {
        let _turn = TURN.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        close();
        prepare(|| Realm::open(Workshop, Silence, |_| Ok(())));

        enter(|realm| realm.run(BENCH)).unwrap_or_else(|_| panic!("the bench runs"));
        let patched = enter(|realm| realm.run(PATCH));

        assert!(patched.is_err());
        assert!(snapshot::latest().has_method(BENCH, "mend"));
    }

    // @behavior RR-005
    #[test]
    fn a_backtrace_raised_by_a_files_top_level_after_a_call_holds_that_top_level() {
        let _turn = TURN.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        close();
        prepare(|| Realm::open(Raiser, Silence, |_| Ok(())));

        let ran = enter(|realm| {
            realm.call::<_, bool>("Integer", c"===", [4_i64])?;
            realm.run(TRIPWIRE)
        });

        assert_eq!(format_frames(ran.err()), ["res://tripwire.rb:2:"]);
    }

    // @behavior RR-007
    #[test]
    fn an_error_the_extensions_ruby_raises_is_placed_where_the_project_called_it() {
        let _turn = TURN.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        close();
        prepare(|| {
            Realm::open(Refuser, Silence, |realm| {
                let source = "def refuse = raise(ArgumentError, \"refused\")\n";
                compiler::run(&realm.mrb, c"godot_mruby/refusal.rb", source, |_| {})
                    .map_err(|error| RubyError::from_error(&realm.mrb, None, &error))
            })
        });

        let ran = enter(|realm| realm.run(REFUSER));

        assert_eq!(format_frames(ran.err()), ["res://refuser.rb:2:"]);
    }

    // @behavior RL-037
    #[test]
    fn reaching_a_file_by_name_reads_that_file_alone() {
        let _turn = TURN.lock().unwrap_or_else(|poisoned| poisoned.into_inner());

        let small = count_reads(Library::new(20));
        let large = count_reads(Library::new(400));

        assert_eq!(small, large);
        assert!(
            small.most_sources >= 1,
            "each file is read as it is reached: {small:?}"
        );
    }

    // @behavior RL-039
    #[test]
    fn a_file_added_since_the_realm_opened_loads_by_name_once_taken_in() {
        let _turn = TURN.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        close();
        let shelf = Shelf(vec!["res://probe.rb"]);
        prepare(move || Realm::open(shelf.clone(), Silence, |_| Ok(())));
        enter(|_| Ok(())).ok();
        take_in_files(vec!["res://lamp.rb".to_owned()]);

        let reached = enter(|realm| realm.call::<_, bool>("Probe", c"reach", [0_i64]));

        assert_eq!(reached.map_err(|error| error.message), Ok(true));
    }

    // @behavior RL-040
    #[test]
    fn taking_in_the_files_the_realm_holds_warns_of_nothing_again() {
        let _turn = TURN.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        close();
        let shelf = Shelf(vec!["res://probe.rb", "res://lamp.rb", "res://src/lamp.rb"]);
        let warnings = Warnings::default();
        let (files, log) = (shelf.clone(), warnings.clone());
        prepare(move || Realm::open(files.clone(), log.clone(), |_| Ok(())));
        enter(|_| Ok(())).ok();
        let count_at_open = warnings.0.lock().unwrap().len();

        take_in_files(shelf.paths());

        assert_eq!(count_at_open, 1);
        assert_eq!(warnings.0.lock().unwrap().len(), count_at_open);
    }

    // @behavior RL-032
    #[test]
    fn one_namespace_spans_the_directories_spelling_it_under_different_root_directories() {
        let _turn = TURN.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        close();
        prepare(|| Realm::open(Armory, Silence, |_| Ok(())));

        let armed = enter(|realm| realm.call::<_, bool>("Probe", c"armed", [0_i64]));

        assert_eq!(armed.map_err(|e| e.message), Ok(true));
    }

    // @behavior RO-002
    #[test]
    fn releasing_a_key_never_waits_for_the_realm() {
        let (_turn, key) = thing_key();
        let (inside, entered) = mpsc::channel();
        let (leave, left) = mpsc::channel::<()>();
        let holder = thread::spawn(move || {
            enter(|_| {
                inside.send(()).ok();
                left.recv().ok();
                Ok(())
            })
            .ok();
        });
        entered.recv().unwrap();

        let (released, done) = mpsc::channel();
        thread::spawn(move || {
            release(key);
            released.send(()).ok();
        });
        let returned = done.recv_timeout(Duration::from_secs(1)).is_ok();

        leave.send(()).unwrap();
        holder.join().unwrap();
        assert!(returned);
    }

    // @behavior RE-017
    #[test]
    fn a_thread_waiting_long_for_the_realm_is_told_of_once_naming_the_thread_inside() {
        let (_turn, _key) = thing_key();
        let warnings = Warnings::default();
        watch_waits(Waits {
            patience: Duration::from_millis(20),
            log: Box::new(warnings.clone()),
            thread_name: || thread::current().name().unwrap_or_default().to_owned(),
        });
        let (inside, entered) = mpsc::channel();
        let (leave, left) = mpsc::channel::<()>();
        let holder = thread::Builder::new()
            .name("holder".to_owned())
            .spawn(move || {
                enter(|_| {
                    inside.send(()).ok();
                    left.recv().ok();
                    Ok(())
                })
                .ok();
            })
            .unwrap();
        entered.recv().unwrap();

        let waiter = thread::Builder::new()
            .name("waiter".to_owned())
            .spawn(|| enter(|_| Ok(())).is_ok())
            .unwrap();
        thread::sleep(Duration::from_millis(100));
        leave.send(()).unwrap();
        holder.join().unwrap();
        let entered_after = waiter.join().unwrap();

        let records: Vec<String> = warnings.0.lock().unwrap().clone();
        let waiter_records: Vec<&String> = records
            .iter()
            .filter(|text| text.starts_with("waiter "))
            .collect();
        assert!(entered_after);
        assert_eq!(waiter_records.len(), 1, "{records:?}");
        assert!(
            waiter_records[0].contains("which holder holds"),
            "{records:?}"
        );
    }

    // @behavior RO-003
    #[test]
    fn a_frame_lets_go_of_released_keys_without_any_other_entry() {
        let (_turn, key) = thing_key();
        release(key);

        release_queued();

        let game = GAME.lock();
        let held = match &*game.borrow() {
            Game::Open(realm) => Some(bookkeeping(&realm.mrb).registry.len(&realm.mrb)),
            _ => None,
        };
        assert_eq!(held, Some(0));
    }

    // @behavior RE-001
    #[test]
    fn a_thread_inside_the_realm_enters_it_again() {
        let (_turn, key) = thing_key();

        let answer = enter(|_| enter(|realm| realm.send::<_, i64>(key, "answer", no_args())));

        assert_eq!(answer.ok(), Some(42));
    }

    // @behavior RE-006
    #[test]
    fn entries_nested_too_deep_on_one_thread_raise_system_stack_error() {
        let (_turn, key) = thing_key();
        let deepest = enter_nested(DEEPEST_ENTRY - 1, key);
        let beyond = enter_nested(DEEPEST_ENTRY, key);

        assert_eq!(deepest.ok(), Some(42));
        assert!(beyond.is_err_and(|error| error.message.starts_with("SystemStackError")));
    }

    // @behavior RE-016
    #[test]
    fn an_entry_nested_too_deep_is_not_told_as_the_openers() {
        let (_turn, key) = thing_key();
        let beyond = enter_nested(DEEPEST_ENTRY, key);

        assert!(beyond.is_err_and(|error| !error.is_from_opener()));
    }

    // @behavior RE-002
    #[test]
    fn another_thread_waits_until_the_outermost_entry_returns() {
        let (_turn, _key) = thing_key();
        let (inner_returned, returned) = mpsc::channel();
        let (leave, left) = mpsc::channel::<()>();
        let holder = thread::spawn(move || {
            enter(|_| {
                enter(|_| Ok(())).ok();
                inner_returned.send(()).ok();
                left.recv().ok();
                Ok(())
            })
            .ok();
        });
        returned.recv().unwrap();

        let (entered, inside) = mpsc::channel();
        let waiter = thread::spawn(move || {
            enter(|_| {
                entered.send(()).ok();
                Ok(())
            })
            .ok();
        });
        let entered_early = inside.recv_timeout(Duration::from_millis(200)).is_ok();
        leave.send(()).unwrap();
        let entered_after = inside.recv_timeout(Duration::from_secs(1)).is_ok();

        holder.join().unwrap();
        waiter.join().unwrap();
        assert!(!entered_early);
        assert!(entered_after);
    }

    // @behavior RE-007
    #[test]
    fn a_realm_opened_again_gives_each_extension_its_data_afresh() {
        let (_turn, _key) = thing_key();
        #[derive(Default)]
        struct Tally(Cell<u32>);
        enter(|realm| {
            extension_data::<Tally>(&realm.mrb).0.set(7);
            Ok(())
        })
        .ok();

        close();
        let tally = enter(|realm| Ok(extension_data::<Tally>(&realm.mrb).0.get()));

        assert_eq!(tally.ok(), Some(0));
    }

    // @behavior RE-008
    #[test]
    fn an_extensions_data_lasts_from_one_entry_to_the_next() {
        let (_turn, _key) = thing_key();
        #[derive(Default)]
        struct Tally(Cell<u32>);
        enter(|realm| {
            extension_data::<Tally>(&realm.mrb).0.set(7);
            Ok(())
        })
        .ok();

        let tally = enter(|realm| Ok(extension_data::<Tally>(&realm.mrb).0.get()));

        assert_eq!(tally.ok(), Some(7));
    }

    // @behavior RE-003
    #[test]
    fn an_entry_made_while_the_realm_opens_fails() {
        let _turn = TURN.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        close();
        let (nested, outcome) = mpsc::channel();
        prepare(move || {
            let nested = nested.clone();
            Realm::open(Thing, Silence, move |_| {
                nested.send(enter(|_| Ok(())).is_err()).ok();
                Ok(())
            })
        });

        enter(|_| Ok(())).ok();

        assert_eq!(outcome.try_recv().ok(), Some(true));
    }

    // Asks the Thing held under `key` for its answer from `depth` entries
    // inside the one this makes.
    fn enter_nested(depth: usize, key: Key) -> Result<i64, RubyError> {
        enter(|realm| match depth {
            0 => realm.send::<_, i64>(key, "answer", no_args()),
            _ => enter_nested(depth - 1, key),
        })
    }

    // A fresh game's realm whose way of opening counts its tries, opening
    // the realm after it answered `failures` in turn.
    fn prepare_counted(
        failures: Vec<fn() -> Result<Realm, RubyError>>,
    ) -> (MutexGuard<'static, ()>, Arc<AtomicUsize>) {
        let turn = TURN.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        close();
        let tries = Arc::new(AtomicUsize::new(0));
        let opener_tries = tries.clone();
        prepare(move || {
            let tried = opener_tries.fetch_add(1, Ordering::SeqCst);
            match failures.get(tried) {
                Some(fail) => fail(),
                None => Realm::open(Thing, Silence, |_| Ok(())),
            }
        });
        (turn, tries)
    }

    fn opener_panic() -> Result<Realm, RubyError> {
        panic!("the opener panics")
    }

    fn opener_error() -> Result<Realm, RubyError> {
        Err(RubyError::from_message("the opener fails".to_owned()))
    }

    // @behavior RE-005
    #[test]
    fn an_entry_after_the_realm_panicked_while_opening_fails_without_opening_it_again() {
        let (_turn, tries) = prepare_counted(vec![opener_panic]);
        panic::catch_unwind(|| enter(|_| Ok(()))).ok();

        let entered = enter(|_| Ok(()));

        assert!(entered.is_err());
        assert_eq!(tries.load(Ordering::SeqCst), 1);
    }

    // @behavior RE-011
    #[test]
    fn an_entry_after_the_realm_failed_to_open_fails_without_opening_it_again() {
        let (_turn, tries) = prepare_counted(vec![opener_error]);
        enter(|_| Ok(())).ok();

        let entered = enter(|_| Ok(()));

        assert!(entered.is_err());
        assert_eq!(tries.load(Ordering::SeqCst), 1);
    }

    // @behavior RE-014
    #[test]
    fn the_error_the_realms_opener_answers_is_told_as_the_openers() {
        let (_turn, _tries) = prepare_counted(vec![opener_error]);

        let entered = enter(|_| Ok(()));

        assert!(entered.is_err_and(|error| error.is_from_opener()));
    }

    // @behavior RE-015
    #[test]
    fn an_entry_into_a_realm_that_failed_to_open_is_told_as_the_openers() {
        let (_turn, _tries) = prepare_counted(vec![opener_error]);
        enter(|_| Ok(())).ok();

        let entered = enter(|_| Ok(()));

        assert!(entered.is_err_and(|error| error.is_from_opener()));
    }

    // @behavior RE-012
    #[test]
    fn a_realm_that_failed_to_open_opens_again_once_closed() {
        let (_turn, _tries) = prepare_counted(vec![opener_error]);
        enter(|_| Ok(())).ok();
        close();

        let entered = enter(|_| Ok(()));

        assert!(entered.is_ok());
    }

    // @behavior RE-013
    #[test]
    fn an_entry_before_the_realm_is_prepared_leaves_it_to_open_once_prepared() {
        let _turn = TURN.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        close();
        opener().take();
        enter(|_| Ok(())).ok();
        prepare(|| Realm::open(Thing, Silence, |_| Ok(())));

        let entered = enter(|_| Ok(()));

        assert!(entered.is_ok());
    }

    // @behavior RE-004
    #[test]
    fn closing_the_realm_from_inside_it_leaves_it_open() {
        let (_turn, key) = thing_key();

        let answer = enter(|_| {
            close();
            enter(|realm| realm.send::<_, i64>(key, "answer", no_args()))
        });

        assert_eq!(answer.ok(), Some(42));
    }
}
