use std::cell::RefCell;
use std::path::{Path, PathBuf};

use backtrace::{Backtrace, BacktraceFrame};
use laravel::Error;
use laravel_http::error::ErrorInternals as _;
use serde::{Deserialize, Serialize};

use crate::queries::short_path;

const MAX_FRAMES: usize = 50;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Frame {
    pub function: String,
    pub location: String,
}

thread_local! {
    static REPORTED: RefCell<Vec<Frame>> = const { RefCell::new(Vec::new()) };
}

pub fn reporter(root: PathBuf) -> impl Fn(&Error) + Send + Sync + 'static {
    move |error| {
        if !crate::recorder::current().is_some_and(|recorder| recorder.is_active()) {
            return;
        }
        if let Some(trace) = error.trace() {
            remember(frames(trace, &root));
        }
    }
}

pub fn remember(frames: Vec<Frame>) {
    REPORTED.set(frames);
}

pub fn take_reported() -> Vec<Frame> {
    REPORTED.take()
}

pub fn frames(trace: &Backtrace, root: &Path) -> Vec<Frame> {
    let mut trace = trace.clone();
    trace.resolve();
    let root = format!("{}/", root.display());

    trace
        .frames()
        .iter()
        .flat_map(BacktraceFrame::symbols)
        .filter_map(|symbol| {
            let file = symbol.filename()?.to_str()?;
            let line = symbol.lineno()?;
            let function = symbol
                .name()
                .map(|name| without_generics(&format!("{name:#}")))
                .unwrap_or_default();
            if file.starts_with("/rustc/") || file.contains("/lib/rustlib/src/") || function.starts_with("backtrace::")
            {
                return None;
            }
            let file = file.strip_prefix(&root).unwrap_or(file);

            Some(Frame {
                function,
                location: format!("{}:{line}", short_path(file)),
            })
        })
        .take(MAX_FRAMES)
        .collect()
}

fn without_generics(name: &str) -> String {
    let mut depth = 0_usize;

    name.chars()
        .filter(|character| match character {
            '<' => {
                depth += 1;
                false
            }
            '>' => {
                depth = depth.saturating_sub(1);
                false
            }
            _ => depth == 0,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use backtrace::Backtrace;

    use super::{frames, without_generics};

    #[test]
    fn a_function_name_drops_its_generic_arguments() {
        assert_eq!(
            without_generics("pipeline::{async_block#0}<app::Inertia<app::Handle>>"),
            "pipeline::{async_block#0}"
        );
    }

    #[test]
    fn a_trace_keeps_the_function_and_the_location_relative_to_the_root() {
        let trace = Backtrace::new_unresolved();

        let frames = frames(&trace, Path::new(env!("CARGO_MANIFEST_DIR")));

        assert!(
            frames.iter().any(|frame| frame.location.starts_with("src/trace.rs:")
                && frame.function.contains("trace::tests::a_trace_keeps")),
            "{frames:#?}"
        );
        assert!(frames.iter().all(|frame| !frame.location.starts_with("/rustc/")));
    }
}
