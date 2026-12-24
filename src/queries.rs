use std::backtrace::Backtrace;
use std::path::{Path, PathBuf};
use std::time::Instant;

use laravel::db::{Driver, QueryInfo};

use crate::config::DebugbarConfig;
use crate::history::{Message, Query};
use crate::recorder::{Collected, milliseconds, record as collect};

struct Settings {
    root: PathBuf,
    backtrace: bool,
    frames: usize,
    backtrace_exclude: Vec<String>,
    explain: bool,
    runnable: bool,
    soft_limit: usize,
    hard_limit: usize,
    exclude_paths: Vec<String>,
}

pub fn listener(settings: &DebugbarConfig, root: PathBuf) -> impl Fn(&QueryInfo) + Send + Sync + 'static {
    let settings = Settings {
        root,
        backtrace: settings.backtrace,
        frames: settings.backtrace_frames.max(1),
        backtrace_exclude: trimmed(&settings.backtrace_exclude),
        explain: settings.explain,
        runnable: settings.show_query_result,
        soft_limit: settings.query_soft_limit,
        hard_limit: settings.query_hard_limit,
        exclude_paths: trimmed(&settings.query_exclude_paths),
    };

    move |query| record(query, &settings)
}

fn record(query: &QueryInfo, settings: &Settings) {
    let finished = Instant::now();
    let duration = *query.elapsed;
    let location = format!("{}:{}", short_path(query.location.file()), query.location.line());

    collect(|recorder, collected| {
        let at_ms = recorder.since_start(finished);
        if !settings.admit(collected, at_ms) {
            return;
        }

        let recorded = collected.queries.len();
        let detail = settings.detail(recorded);
        let backtrace = settings.backtrace(detail);
        if settings.excludes(&location, &backtrace) {
            collected.queries_excluded += 1;
            return;
        }

        if recorded == settings.soft_limit {
            collected.messages.push(limit_message(
                at_ms,
                format!(
                    "The query soft limit of {} was reached. Later queries have no bindings or backtrace.",
                    settings.soft_limit
                ),
            ));
        }

        let start_ms = recorder.since_start(finished.checked_sub(duration).unwrap_or(finished));
        collected
            .queries
            .push(settings.query(query, detail, location, backtrace, start_ms, milliseconds(duration)));
    });
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Detail {
    Full,
    Bare,
}

impl Settings {
    fn admit(&self, collected: &mut Collected, at_ms: f64) -> bool {
        if collected.queries.len() < self.hard_limit {
            return true;
        }

        collected.queries_excluded += 1;
        if !collected.hard_limited {
            collected.hard_limited = true;
            collected.messages.push(limit_message(
                at_ms,
                format!(
                    "The query hard limit of {} was reached. Later queries are not recorded.",
                    self.hard_limit
                ),
            ));
        }

        false
    }

    fn detail(&self, recorded: usize) -> Detail {
        if recorded < self.soft_limit {
            Detail::Full
        } else {
            Detail::Bare
        }
    }

    fn backtrace(&self, detail: Detail) -> Vec<String> {
        if !self.backtrace || detail == Detail::Bare {
            return Vec::new();
        }

        app_frames(
            &Backtrace::force_capture().to_string(),
            &self.root,
            &self.backtrace_exclude,
            self.frames,
        )
    }

    fn excludes(&self, location: &str, backtrace: &[String]) -> bool {
        [Some(location), backtrace.first().map(String::as_str)]
            .into_iter()
            .flatten()
            .any(|place| self.exclude_paths.iter().any(|path| place.starts_with(path.as_str())))
    }

    fn query(
        &self,
        query: &QueryInfo,
        detail: Detail,
        location: String,
        backtrace: Vec<String>,
        start_ms: f64,
        duration_ms: f64,
    ) -> Query {
        let is_select = is_explainable(query.driver, &query.sql);
        let bindings = match detail {
            Detail::Full => query
                .bindings
                .iter()
                .map(|binding| {
                    binding
                        .value
                        .clone()
                        .unwrap_or_else(|| format!("<{}>", short_type_name(binding.type_name)))
                })
                .collect(),
            Detail::Bare => Vec::new(),
        };

        Query {
            sql: query.sql.clone(),
            bindings_hidden: detail == Detail::Bare || query.bindings.iter().any(|binding| binding.value.is_none()),
            runnable: self.runnable && is_select && query.bindings.is_empty(),
            bindings,
            origin: backtrace.first().cloned(),
            backtrace,
            explainable: self.explain && is_select,
            connection: query.connection.clone(),
            location,
            start_ms,
            duration_ms,
            duplicate: false,
            slow: false,
        }
    }
}

fn limit_message(at_ms: f64, message: String) -> Message {
    Message {
        level: "INFO".to_owned(),
        target: "debugbar".to_owned(),
        message,
        fields: Vec::new(),
        at_ms,
        location: None,
        value: None,
    }
}

fn trimmed(values: &[String]) -> Vec<String> {
    values
        .iter()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
        .collect()
}

pub fn is_explainable(driver: Driver, sql: &str) -> bool {
    matches!(
        driver,
        Driver::Postgres | Driver::Sqlite | Driver::MySql | Driver::MariaDb
    ) && sql
        .trim_start()
        .get(..6)
        .is_some_and(|start| start.eq_ignore_ascii_case("select"))
}

fn app_frames(backtrace: &str, root: &Path, exclude: &[String], limit: usize) -> Vec<String> {
    let root = format!("{}/", root.display());

    backtrace
        .lines()
        .filter_map(|line| line.trim().strip_prefix("at "))
        .filter_map(|frame| {
            let file = frame.strip_prefix(&root).or_else(|| frame.strip_prefix("./"))?;
            let (path, _column) = file.rsplit_once(':')?;

            (!path.starts_with('/')
                && !path.contains("laravel-rust-debugbar")
                && !exclude.iter().any(|excluded| path.starts_with(excluded.as_str())))
            .then(|| path.to_owned())
        })
        .take(limit)
        .collect()
}

fn short_type_name(name: &str) -> String {
    let mut short = String::new();
    let mut path = String::new();

    for character in name.chars() {
        if character.is_alphanumeric() || character == '_' || character == ':' {
            path.push(character);
        } else {
            short.push_str(path.rsplit("::").next().unwrap_or_default());
            path.clear();
            short.push(character);
        }
    }
    short.push_str(path.rsplit("::").next().unwrap_or_default());

    short
}

pub fn short_path(file: &str) -> String {
    let Some((_, crate_path)) = file
        .split_once("/registry/src/")
        .and_then(|(_, rest)| rest.split_once('/'))
    else {
        return file.to_owned();
    };
    let Some((crate_dir, path)) = crate_path.split_once('/') else {
        return file.to_owned();
    };
    let name = crate_dir.rsplit_once('-').map_or(crate_dir, |(name, _version)| name);

    format!("{name}/{path}")
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{app_frames, short_path, short_type_name};

    const BACKTRACE: &str = "   0: std::backtrace::Backtrace::force_capture
             at /rustc/abc/library/std/src/backtrace.rs:312:13
   1: laravel_rust_debugbar::queries::record
             at /Users/me/laravel-rust-debugbar/src/queries.rs:38:21
   2: laravel_database::db::cache
             at /Users/me/.cargo/registry/src/index.crates.io-1/laravel-rust-cache-0.1.2/src/cache/database.rs:324:9
   3: app::http::handlers::debugbar_demo::show
             at /Users/me/app/src/http/handlers/debugbar_demo.rs:22:5
   4: app::main
             at ./src/main.rs:5:1";

    #[test]
    fn the_backtrace_keeps_the_application_frames() {
        let frames = app_frames(BACKTRACE, Path::new("/Users/me/app"), &[], 5);

        assert_eq!(frames, ["src/http/handlers/debugbar_demo.rs:22", "src/main.rs:5"]);
    }

    #[test]
    fn the_backtrace_stops_at_the_frame_limit() {
        let frames = app_frames(BACKTRACE, Path::new("/Users/me/app"), &[], 1);

        assert_eq!(frames, ["src/http/handlers/debugbar_demo.rs:22"]);
    }

    #[test]
    fn the_backtrace_leaves_out_the_excluded_paths() {
        let excluded = ["src/http".to_owned()];

        let frames = app_frames(BACKTRACE, Path::new("/Users/me/app"), &excluded, 5);

        assert_eq!(frames, ["src/main.rs:5"]);
    }

    #[test]
    fn a_backtrace_without_application_frames_is_empty() {
        let frames = app_frames("at /rustc/x.rs:1:1", Path::new("/Users/me/app"), &[], 5);

        assert!(frames.is_empty());
    }

    #[test]
    fn a_path_in_the_cargo_registry_keeps_the_crate_name_and_its_own_path() {
        assert_eq!(
            short_path(
                "/Users/me/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/laravel-rust-cache-0.1.2/src/cache/database.rs"
            ),
            "laravel-rust-cache/src/cache/database.rs"
        );
        assert_eq!(short_path("src/http/handlers/pings.rs"), "src/http/handlers/pings.rs");
    }

    #[test]
    fn a_type_name_keeps_only_the_last_segment_of_each_path() {
        assert_eq!(short_type_name("core::option::Option<i32>"), "Option<i32>");
        assert_eq!(
            short_type_name("std::collections::HashMap<alloc::string::String, i64>"),
            "HashMap<String, i64>"
        );
        assert_eq!(short_type_name("i64"), "i64");
    }
}
