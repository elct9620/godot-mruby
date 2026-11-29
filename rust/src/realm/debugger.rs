//! Stopping the realm's Ruby where a debugger asks: mruby's code fetch hook
//! runs before each instruction, and the first instruction of a line is
//! where a breakpoint or a step stops, as GDScript stops at each line. The
//! Ruby the extension ships is stepped over, as its frames are left out of a
//! backtrace.

use std::sync::{Arc, Mutex, PoisonError};

use beni::debug::{DebugInspector, Irep, TraceArg};
use beni::{FromValue, Id, Mrb, Qfalse, Qnil, Qtrue, Symbol, Value};
use ruby_prism::{Node, Visit};
use rustc_hash::{FxHashMap, FxHashSet};

use super::{
    EXTENSION_DIRECTORY, Location, Outermost, Realm, bookkeeping, leave_out_extension_frames,
    locate_frame,
};

/// The debugger a realm stops for. Its breakpoints and steps follow Godot's
/// script debugger: a step counts the lines left to pass, and its depth the
/// calls it has gone into since it began.
pub trait Debugger: Send {
    /// Whether `line` of `file` holds a breakpoint.
    fn is_breakpoint(&self, line: u32, file: &str) -> bool;
    /// The lines a step has left to pass, none while no step is under way.
    fn lines_left(&self) -> i32;
    fn set_lines_left(&self, lines: i32);
    /// How many calls deeper than its start a step is, negative when it
    /// stops in any of them.
    fn depth(&self) -> i32;
    fn set_depth(&self, depth: i32);
    /// Holds the Ruby at `stack`, nearest frame first, until the debugger
    /// lets it go on.
    fn stop(&self, stack: &[Frame]);
    /// Lets the debugger take in what it was sent, as each line does.
    fn poll(&self);
}

/// A frame a debugger stopped in: where it stands, in the method it names,
/// and its local variables.
pub struct Frame {
    pub location: Location,
    pub locals: Vec<Local>,
}

/// A local variable of a stopped frame.
#[derive(Clone)]
pub struct Local {
    pub name: String,
    pub value: LocalValue,
}

/// What a local variable holds, as far as a stop reads it: a stop runs no
/// Ruby, so only values read without it, and a symbol whose name a project
/// file spells.
#[derive(Clone)]
pub enum LocalValue {
    Nil,
    Bool(bool),
    Integer(i64),
    Float(f64),
    String(String),
    Symbol(String),
    Unreadable,
}

/// The name of each symbol the project's files spell, which a stop answers
/// for a method or a variable, since the hook it runs in cannot ask mruby.
#[derive(Default)]
pub(super) struct Names(Mutex<FxHashMap<Id, String>>);

/// Keeps the names `source` spells in the realm `mrb` once a debugger is
/// attached, before it compiles them into the same symbols. Only what mruby
/// interns of the source is kept, so no symbol is made that it would not
/// make; the extension's own Ruby is stepped over, so its names are not.
pub(super) fn learn_names(mrb: &Mrb, file: &str, source: &str) {
    let Some(names) = bookkeeping(mrb).names.get() else {
        return;
    };
    if file.starts_with(EXTENSION_DIRECTORY) {
        return;
    }
    let result = ruby_prism::parse(source.as_bytes());
    let mut spelled = SpelledNames::default();
    spelled.visit(&result.node());
    let mut table = names.0.lock().unwrap_or_else(PoisonError::into_inner);
    for name in spelled.0 {
        if let Ok(id) = mrb.intern(&name) {
            table
                .entry(id)
                .or_insert_with(|| String::from_utf8_lossy(&name).into_owned());
        }
    }
}

// The names of the methods, variables and symbols a file spells: each
// scope's locals, which Prism lists with a block's numbered parameters, each
// method it defines or calls, and each symbol literal.
#[derive(Default)]
struct SpelledNames(FxHashSet<Vec<u8>>);

impl SpelledNames {
    fn add(&mut self, name: &[u8]) {
        if !self.0.contains(name) {
            self.0.insert(name.to_vec());
        }
    }

    fn add_node(&mut self, node: &Node<'_>) {
        if let Some(def) = node.as_def_node() {
            self.add(def.name().as_slice());
        }
        let locals = node
            .as_program_node()
            .map(|scope| scope.locals())
            .or_else(|| node.as_class_node().map(|scope| scope.locals()))
            .or_else(|| node.as_module_node().map(|scope| scope.locals()))
            .or_else(|| node.as_singleton_class_node().map(|scope| scope.locals()))
            .or_else(|| node.as_def_node().map(|scope| scope.locals()))
            .or_else(|| node.as_block_node().map(|scope| scope.locals()))
            .or_else(|| node.as_lambda_node().map(|scope| scope.locals()));
        for local in locals.iter().flatten() {
            self.add(local.as_slice());
        }
        if let Some(call) = node.as_call_node() {
            self.add(call.name().as_slice());
        } else if let Some(symbol) = node.as_symbol_node() {
            self.add(symbol.unescaped());
        }
    }
}

impl<'pr> Visit<'pr> for SpelledNames {
    fn visit_branch_node_enter(&mut self, node: Node<'pr>) {
        self.add_node(&node);
    }

    fn visit_leaf_node_enter(&mut self, node: Node<'pr>) {
        self.add_node(&node);
    }
}

impl Realm {
    /// Stops the Ruby this realm runs where `debugger` asks, from now on.
    pub fn attach_debugger(&mut self, debugger: impl Debugger + 'static) {
        let names = Arc::clone(bookkeeping(&self.mrb).names.get_or_init(Arc::default));
        let outermost = Arc::clone(&bookkeeping(&self.mrb).outermost);
        let mut lines = Lines::default();
        let mut depth = 0;
        // The extension's methods and blocks met so far, whose lines are
        // stepped over without reading their file. Their code lives as long
        // as their method stays defined, which an extension's method always
        // does, so no other code comes to share its identity.
        let mut extension_code = FxHashSet::<Irep>::default();
        self.mrb.set_code_fetch_hook(move |arg: TraceArg<'_>| {
            let Some(line) = arg.lineno() else { return };
            let inspector = arg.debug_inspector();
            let Some(running) = inspector.frame_depth(0) else {
                return;
            };
            if !lines.start(running, line.get()) {
                return;
            }
            let code = inspector.frame_iseq_get(0);
            if code.is_some_and(|code| extension_code.contains(&code)) {
                return;
            }
            let file = arg.path().unwrap_or_default();
            if file.starts_with(EXTENSION_DIRECTORY) {
                if let Some(code) = code
                    && inspector.frame_method_id(0).is_some()
                {
                    extension_code.insert(code);
                }
                return;
            }
            lines.claim(running);
            let entered = lines.count_project_frames() - depth;
            depth += entered;
            if is_stopping(&debugger, entered, line.get() as u32, &file) {
                debugger.stop(&collect_stack(inspector, &outermost, &names));
            }
            debugger.poll();
        });
    }
}

// Whether the line about to start in a frame `entered` calls deeper than the
// last one stops: a step reaching the end of its lines, or a breakpoint. As
// GDScript keeps a step's depth at each call and return, the calls between
// two lines are counted at the second.
fn is_stopping(debugger: &impl Debugger, entered: i32, line: u32, file: &str) -> bool {
    let mut stops = false;
    if debugger.lines_left() > 0 {
        if debugger.depth() >= 0 {
            debugger.set_depth(debugger.depth() + entered);
        }
        if debugger.depth() <= 0 {
            debugger.set_lines_left(debugger.lines_left() - 1);
        }
        stops = debugger.lines_left() <= 0;
    }
    stops || debugger.is_breakpoint(line, file)
}

// The frames of the running fiber that stand at a line, nearest first, as a
// backtrace keeps them, each with what its method and variables are named.
// The top level of the last file run, which finished, is left out; it lies
// only in the root fiber, as another fiber starts with its block.
fn collect_stack(
    inspector: DebugInspector<'_>,
    outermost: &Outermost,
    names: &Names,
) -> Vec<Frame> {
    let names = names.0.lock().unwrap_or_else(PoisonError::into_inner);
    let count = inspector.frame_depth(0).map_or(0, |depth| depth + 1);
    let has_finished_frame = inspector.is_root_fiber() && outermost.has_finished_frame(count);
    let mut frames: Vec<Frame> = (0..count)
        .filter(|&index| !(has_finished_frame && index + 1 == count))
        .filter_map(|index| read_frame(inspector, index, &names))
        .collect();
    leave_out_extension_frames(&mut frames, |frame| &frame.location);
    frames
}

// The frame `index` of a stop, named from `names`; nothing for a frame
// running Rust or C code, or code that carries no line numbers.
fn read_frame(
    inspector: DebugInspector<'_>,
    index: usize,
    names: &FxHashMap<Id, String>,
) -> Option<Frame> {
    let mut location = locate_frame(inspector, index)?;
    if let Some(name) = inspector
        .frame_method_id(index)
        .and_then(|id| names.get(&id))
    {
        location.function.clone_from(name);
    }
    let locals = inspector
        .frame_local_variables(index)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(id, value)| {
            Some(Local {
                name: names.get(&id)?.clone(),
                value: read_value(value, names),
            })
        })
        .collect();
    Some(Frame { location, locals })
}

// What `value` holds, read without running Ruby.
fn read_value(value: Value, names: &FxHashMap<Id, String>) -> LocalValue {
    if Qnil::from_value(value).is_some() {
        LocalValue::Nil
    } else if Qtrue::from_value(value).is_some() {
        LocalValue::Bool(true)
    } else if Qfalse::from_value(value).is_some() {
        LocalValue::Bool(false)
    } else if let Some(integer) = i64::from_value(value) {
        LocalValue::Integer(integer)
    } else if let Some(float) = f64::from_value(value) {
        LocalValue::Float(float)
    } else if let Some(string) = String::from_value(value) {
        LocalValue::String(string)
    } else if let Some(name) =
        Symbol::from_value(value).and_then(|symbol| names.get(&Id::from(symbol)))
    {
        LocalValue::Symbol(name.clone())
    } else {
        LocalValue::Unreadable
    }
}

// The line each frame of the running fiber last started, outermost first, so
// a frame a call returned to goes on with its line rather than starting it
// again; and whether that line is the project's, so a step's depth counts
// the project's frames alone, as GDScript's counts its functions.
#[derive(Default)]
struct Lines(Vec<FrameLine>);

#[derive(Clone, Copy, Default)]
struct FrameLine {
    line: usize,
    is_project: bool,
}

impl Lines {
    // Whether `line` starts anew in the frame `depth` frames above the
    // outermost, which forgets the frames above it.
    fn start(&mut self, depth: usize, line: usize) -> bool {
        self.0.resize(depth + 1, FrameLine::default());
        if self.0[depth].line == line {
            return false;
        }
        self.0[depth] = FrameLine {
            line,
            is_project: false,
        };
        true
    }

    // Marks the line the frame `depth` started as the project's.
    fn claim(&mut self, depth: usize) {
        self.0[depth].is_project = true;
    }

    fn count_project_frames(&self) -> i32 {
        self.0.iter().filter(|frame| frame.is_project).count() as i32
    }
}
