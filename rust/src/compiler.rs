//! Ruby source turned into what runs in an `mrb_state`, whoever holds it: a
//! realm running a file or its own Ruby, or a gem installing what it ships.
//! Source only checked is compiled in a state of its own.

use std::ffi::CStr;

use beni::{Ccontext, Error, Mrb};

#[cfg(feature = "editor")]
/// What checking source found: the error that stopped it compiling, if any,
/// and every warning.
pub struct Diagnostics {
    pub error: Option<CompileError>,
    pub warnings: Vec<Warning>,
}

#[cfg(feature = "editor")]
/// Why source does not compile, at the 1-based line and column it names.
pub struct CompileError {
    pub line: u32,
    pub column: u32,
    pub message: String,
}

/// What the compiler warns about in the source it compiled, at the line it
/// names.
pub struct Warning {
    pub line: u32,
    pub message: String,
}

/// Compiles and runs `source` under `name`: mruby stamps the name on
/// everything compiled from it, so warnings, errors and backtraces name it.
/// Each warning goes to `warned` once the source has run, and the caller
/// decides where it is reported.
pub fn run(
    mrb: &Mrb,
    name: &CStr,
    source: &str,
    mut warned: impl FnMut(Warning),
) -> Result<(), Error> {
    let Some(mut context) = Ccontext::new(mrb) else {
        let class = mrb.exc_get(c"RuntimeError")?;
        return Err(Error::new(
            mrb,
            class,
            "mruby could not make a compile context",
        ));
    };
    context.filename(name);
    let outcome = context.load_nstring(source.as_bytes());
    collect_warnings(&context).into_iter().for_each(&mut warned);
    outcome.map(|_| ())
}

#[cfg(feature = "editor")]
/// What the compiler says of `source` under `name`, compiled and never run.
/// A new state compiles it, so this belongs to no realm, never waits for one
/// and prints nothing.
pub fn diagnose(name: &CStr, source: &str) -> Diagnostics {
    let error = |message: String| CompileError {
        line: 1,
        column: 1,
        message,
    };
    let mrb = match Mrb::open() {
        Ok(mrb) => mrb,
        Err(opened) => {
            return Diagnostics {
                error: Some(error(format!("mruby could not open a state: {opened}"))),
                warnings: Vec::new(),
            };
        }
    };
    let Some(mut context) = Ccontext::new(&mrb) else {
        return Diagnostics {
            error: Some(error("mruby could not make a compile context".to_owned())),
            warnings: Vec::new(),
        };
    };
    context.filename(name);
    let error = match context.compile(source.as_bytes()) {
        Ok(_) => None,
        Err(Error::Syntax(parsed)) => {
            let line = u32::from(parsed.line()).max(1);
            Some(CompileError {
                line,
                column: count_column(source, line, parsed.column()),
                message: parsed.message().to_owned(),
            })
        }
        Err(failed) => Some(error(failed.message(&mrb))),
    };
    Diagnostics {
        error,
        warnings: collect_warnings(&context),
    }
}

#[cfg(feature = "editor")]
// The column Godot counts, from 1 in characters, of what mruby records as
// the bytes its lexer read on `line` up to and including the offending
// token; an error at the end of the file, or one it recorded no position
// for, stands at 0.
fn count_column(source: &str, line: u32, recorded: i32) -> u32 {
    let bytes = usize::try_from(recorded).unwrap_or(0);
    let text = source.lines().nth(line as usize - 1).unwrap_or("");
    let read = text
        .char_indices()
        .take_while(|(at, _)| *at < bytes)
        .count();
    u32::try_from(read).unwrap_or(u32::MAX).max(1)
}

fn collect_warnings(context: &Ccontext) -> Vec<Warning> {
    context
        .warnings()
        .into_iter()
        .map(|warning| Warning {
            line: warning.line().into(),
            message: warning.message().to_owned(),
        })
        .collect()
}

#[cfg(all(test, feature = "editor"))]
mod tests {
    use super::*;

    fn diagnose_snippet(source: &str) -> Diagnostics {
        diagnose(c"res://checked.rb", source)
    }

    // @behavior RK-001
    #[test]
    fn a_syntax_error_comes_back_at_its_line_and_column() {
        let checked = diagnose_snippet("x = 1\nx = )\n");

        let error = checked.error.map(|error| (error.line, error.column));
        assert_eq!(error, Some((2, 5)));
    }

    // @behavior RK-007
    #[test]
    fn a_syntax_errors_column_counts_characters() {
        let checked = diagnose_snippet("x = '中文' )\n");

        let column = checked.error.map(|error| error.column);
        assert_eq!(column, Some(10));
    }

    // @behavior RK-002
    #[test]
    fn a_compiler_warning_comes_back_at_its_line() {
        let checked = diagnose_snippet("begin\n  :body\nelse\n  :useless\nend\n");

        let lines: Vec<u32> = checked
            .warnings
            .iter()
            .map(|warning| warning.line)
            .collect();
        assert_eq!(lines, vec![5]);
    }

    // @behavior RK-003
    #[test]
    fn checked_source_never_runs() {
        let checked = diagnose_snippet("raise 'ran'\n");

        assert!(checked.error.is_none());
    }
}
