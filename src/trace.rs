use std::cell::RefCell;
use std::path::{Path, PathBuf};

use laravel::Error;
use laravel::errors::Frame as ErrorFrame;
use laravel_http::error::ErrorInternals as _;
use serde::{Deserialize, Serialize};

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
        if let Some(captured) = error.captured_frames() {
            remember(frames(captured, &root));
        }
    }
}

pub fn remember(frames: Vec<Frame>) {
    REPORTED.set(frames);
}

pub fn take_reported() -> Vec<Frame> {
    REPORTED.take()
}

pub fn frames(frames: &[ErrorFrame], root: &Path) -> Vec<Frame> {
    let root = format!("{}/", root.display());

    frames
        .iter()
        .filter_map(|frame| {
            let file = frame.file.as_deref()?;
            let line = frame.line?;
            if file.starts_with("/rustc/") || file.contains("/lib/rustlib/src/") {
                return None;
            }
            let file = file.strip_prefix(&root).unwrap_or(file);

            Some(Frame {
                function: without_generics(frame.function.as_deref().unwrap_or_default()),
                location: format!("{file}:{line}"),
            })
        })
        .take(MAX_FRAMES)
        .collect()
}

fn without_generics(name: &str) -> String {
    let mut depth = 0_usize;
    let mut previous = '\0';

    name.chars()
        .filter(|&character| {
            let kept = match character {
                '<' => {
                    depth += 1;
                    false
                }
                '>' if previous != '-' => {
                    depth = depth.saturating_sub(1);
                    false
                }
                _ => depth == 0,
            };
            previous = character;
            kept
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Arc;

    use laravel::Error;
    use laravel::testing::prelude::*;

    use super::{reporter, take_reported, without_generics};
    use crate::recorder::Recorder;

    #[test]
    fn a_function_name_drops_its_generic_arguments() {
        assert_eq!(
            without_generics("pipeline::{async_block#0}<app::Inertia<app::Handle>>"),
            "pipeline::{async_block#0}"
        );
    }

    #[test]
    fn a_function_type_among_the_generic_arguments_does_not_end_them() {
        assert_eq!(
            without_generics(
                "{async_block#1}<fn() -> app::http::handlers::debugbar_demo::fail::{async_fn_env#0}, app::http::handlers::debugbar_demo::fail::{async_fn_env#0}>"
            ),
            "{async_block#1}"
        );
    }

    #[inline(never)]
    fn a_failing_step() -> Error {
        Error::msg("the payment gateway timed out")
    }

    async fn reported(debug: &str) -> Vec<super::Frame> {
        let app = Application::configure()
            .for_testing(env!("CARGO_MANIFEST_DIR"))
            .with_envs([("APP_DEBUG", debug)])
            .create();
        let recorder = Arc::new(Recorder::with_active(true));

        app.scope(async || {
            recorder
                .scope(async {
                    reporter(PathBuf::from(env!("CARGO_MANIFEST_DIR")))(&a_failing_step());
                    take_reported()
                })
                .await
        })
        .await
    }

    #[laravel::test]
    async fn a_captured_trace_keeps_the_function_and_the_location_relative_to_the_root() {
        let frames = reported("true").await;

        assert_eq!(
            frames[0].function,
            "laravel_rust_debugbar::trace::tests::a_failing_step"
        );
        assert!(frames[0].location.starts_with("src/trace.rs:"), "{frames:#?}");
        assert!(
            frames
                .iter()
                .any(|frame| frame.function.contains("tokio::") && frame.location.starts_with("tokio-")),
            "{frames:#?}"
        );
        assert!(
            frames
                .iter()
                .all(|frame| !frame.location.starts_with("/rustc/") && !frame.location.contains("/lib/rustlib/")),
            "{frames:#?}"
        );
    }

    #[laravel::test]
    async fn an_error_without_a_captured_trace_leaves_no_frames() {
        assert!(reported("false").await.is_empty());
    }
}
