use std::collections::BTreeMap;

use laravel::console::{Console, clap};
use laravel::container::Inject;
use serde::Serialize;

use crate::history::{Filter, History, Query, RecordKind, RequestRecord, now_ms};

/// List the requests, commands, and jobs that the debugbar stored, newest first.
#[derive(clap::Parser)]
#[command(name = "debugbar:find")]
pub struct Find {
    /// Only this HTTP method, such as GET.
    #[arg(long)]
    method: Option<String>,
    /// Only URIs that match this pattern, such as /users/*.
    #[arg(long)]
    uri: Option<String>,
    /// Only this client IP.
    #[arg(long)]
    ip: Option<String>,
    /// Only requests, commands, or jobs.
    #[arg(long, value_parser = ["request", "command", "job"])]
    kind: Option<String>,
    /// Only records with an exception, a failed status, or duplicate queries.
    #[arg(long)]
    issues: bool,
    /// How many records to list.
    #[arg(long, default_value_t = 20)]
    limit: usize,
    /// Print JSON instead of a table.
    #[arg(long)]
    json: bool,
}

#[laravel::console::command]
impl Find {
    async fn handle(self, console: &mut Console, history: Inject<History>) -> laravel::Result<()> {
        let filter = Filter {
            method: self.method,
            uri: self.uri,
            ip: self.ip,
            kind: self
                .kind
                .as_deref()
                .map(|kind| RecordKind::parse(kind).unwrap_or(RecordKind::Request)),
            ..Filter::default()
        };
        let summaries: Vec<_> = history
            .summaries(&filter)
            .await?
            .into_iter()
            .filter(|summary| {
                !self.issues || summary.exceptions > 0 || summary.duplicates > 0 || failed(summary.kind, summary.status)
            })
            .take(self.limit)
            .collect();

        if self.json {
            console.line(serde_json::to_string_pretty(&summaries)?);
            return Ok(());
        }
        if summaries.is_empty() {
            console.info("The debugbar has no stored records.");
            return Ok(());
        }

        let now = now_ms();
        console.table(
            [
                "ID",
                "When",
                "Kind",
                "Method",
                "URI",
                "Status",
                "Duration",
                "Queries",
                "Exceptions",
            ],
            summaries.iter().map(|summary| {
                [
                    summary.id.to_string(),
                    ago(now.saturating_sub(summary.time_ms)),
                    summary.kind.name().to_owned(),
                    summary.method.clone(),
                    summary.uri.clone(),
                    summary.status.to_string(),
                    format!("{:.1} ms", summary.duration_ms),
                    summary.queries.to_string(),
                    summary.exceptions.to_string(),
                ]
            }),
        );

        Ok(())
    }
}

/// Show one stored record: a request, a command, or a job.
#[derive(clap::Parser)]
#[command(name = "debugbar:get")]
pub struct Get {
    /// The record's ID, or `latest`.
    id: String,
    /// Print the whole record as JSON.
    #[arg(long)]
    json: bool,
}

#[laravel::console::command]
impl Get {
    async fn handle(self, console: &mut Console, history: Inject<History>) -> laravel::Result<u8> {
        let Some(record) = find(&history, &self.id).await? else {
            console.error(format!("The debugbar has no record `{}`.", self.id));
            return Ok(1);
        };

        if self.json {
            console.line(serde_json::to_string_pretty(&record)?);
            return Ok(0);
        }

        let mut activity: BTreeMap<String, usize> = BTreeMap::new();
        for entry in &record.activity {
            *activity
                .entry(
                    serde_json::to_value(entry.kind)?
                        .as_str()
                        .unwrap_or_default()
                        .to_owned(),
                )
                .or_default() += 1;
        }

        let mut rows = vec![
            ["ID".to_owned(), record.id.to_string()],
            ["Kind".to_owned(), record.kind.name().to_owned()],
            ["Method".to_owned(), record.method.clone()],
            ["URI".to_owned(), record.uri.clone()],
            ["Status".to_owned(), record.status.to_string()],
            ["Duration".to_owned(), format!("{:.1} ms", record.duration_ms)],
            [
                "Route".to_owned(),
                record.route.clone().unwrap_or_else(|| "-".to_owned()),
            ],
            [
                "Inertia".to_owned(),
                record.inertia_component.clone().unwrap_or_else(|| "-".to_owned()),
            ],
            ["Queries".to_owned(), record.queries.len().to_string()],
            ["Messages".to_owned(), record.messages.len().to_string()],
            ["Measures".to_owned(), record.measures.len().to_string()],
        ];
        rows.extend(
            activity
                .into_iter()
                .map(|(kind, count)| [capitalize(&kind), count.to_string()]),
        );
        rows.extend(
            record
                .details
                .iter()
                .map(|(name, value)| [capitalize(name), value.clone()]),
        );
        console.table(["Field", "Value"], rows);

        Ok(0)
    }
}

/// Show the queries of one stored record, with its duplicates and repeated query shapes.
#[derive(clap::Parser)]
#[command(name = "debugbar:queries")]
pub struct Queries {
    /// The record's ID, or `latest`.
    id: String,
    /// Run EXPLAIN on each SELECT and show its plan.
    #[arg(long)]
    explain: bool,
    /// Print JSON instead of tables.
    #[arg(long)]
    json: bool,
}

#[derive(Serialize)]
struct QueryReport<'a> {
    queries: &'a [Query],
    excluded: usize,
    duplicates: usize,
    repeated: Vec<Repeated>,
    plans: BTreeMap<usize, Vec<String>>,
}

#[derive(Serialize)]
pub struct Repeated {
    pub sql: String,
    pub count: usize,
    pub total_ms: f64,
}

#[laravel::console::command]
impl Queries {
    async fn handle(self, console: &mut Console, history: Inject<History>) -> laravel::Result<u8> {
        let Some(record) = find(&history, &self.id).await? else {
            console.error(format!("The debugbar has no record `{}`.", self.id));
            return Ok(1);
        };

        let plans = if self.explain {
            explain_all(&record.queries).await?
        } else {
            BTreeMap::new()
        };
        let report = QueryReport {
            queries: &record.queries,
            excluded: record.queries_excluded,
            duplicates: record.queries.iter().filter(|query| query.duplicate).count(),
            repeated: repeated(&record.queries),
            plans,
        };

        if self.json {
            console.line(serde_json::to_string_pretty(&report)?);
            return Ok(0);
        }

        let total = record
            .queries
            .iter()
            .fold(0.0, |total, query| total + query.duration_ms);
        console.info(format!(
            "{} queries in {total:.2} ms, {} excluded, {} duplicates, {} repeated shapes.",
            record.queries.len(),
            report.excluded,
            report.duplicates,
            report.repeated.len()
        ));
        if record.queries.is_empty() {
            return Ok(0);
        }

        print_queries(console, &record.queries);
        print_plans(console, &report.plans);
        print_repeated(console, &report.repeated);

        Ok(0)
    }
}

async fn explain_all(queries: &[Query]) -> laravel::Result<BTreeMap<usize, Vec<String>>> {
    let mut plans = BTreeMap::new();
    for (index, query) in queries.iter().enumerate().filter(|(_, query)| query.explainable) {
        let connection = laravel::db::connection(&query.connection)?;
        let plan = crate::query_plan::plan(&connection, query)
            .await
            .unwrap_or_else(|error| vec![format!("EXPLAIN failed: {error}")]);
        plans.insert(index, plan);
    }

    Ok(plans)
}

fn print_queries(console: &mut Console, queries: &[Query]) {
    console.table(
        ["#", "Time", "SQL", "Where", "Flags"],
        queries.iter().enumerate().map(|(index, query)| {
            let flags: Vec<&str> = [(query.duplicate, "duplicate"), (query.slow, "slow")]
                .into_iter()
                .filter_map(|(on, flag)| on.then_some(flag))
                .collect();
            [
                index.to_string(),
                format!("{:.2} ms", query.duration_ms),
                query.sql.clone(),
                query.origin.clone().unwrap_or_else(|| query.location.clone()),
                flags.join(", "),
            ]
        }),
    );
}

fn print_plans(console: &mut Console, plans: &BTreeMap<usize, Vec<String>>) {
    for (index, plan) in plans {
        console.line(format!("Plan for query #{index}:"));
        for line in plan {
            console.line(format!("  {line}"));
        }
    }
}

fn print_repeated(console: &mut Console, repeated: &[Repeated]) {
    if repeated.is_empty() {
        return;
    }

    console.warn("Repeated query shapes, which may be N+1 queries:");
    console.table(
        ["Count", "Total", "SQL"],
        repeated.iter().map(|shape| {
            [
                shape.count.to_string(),
                format!("{:.2} ms", shape.total_ms),
                shape.sql.clone(),
            ]
        }),
    );
}

/// Delete every record that the debugbar stored.
#[derive(clap::Parser)]
#[command(name = "debugbar:clear")]
pub struct Clear;

#[laravel::console::command]
impl Clear {
    async fn handle(self, console: &mut Console, history: Inject<History>) -> laravel::Result<()> {
        history.clear().await?;
        console.info("The debugbar's stored records are deleted.");

        Ok(())
    }
}

pub fn repeated(queries: &[Query]) -> Vec<Repeated> {
    let mut shapes: Vec<Repeated> = Vec::new();

    for query in queries {
        match shapes.iter_mut().find(|shape| shape.sql == query.sql) {
            Some(shape) => {
                shape.count += 1;
                shape.total_ms += query.duration_ms;
            }
            None => shapes.push(Repeated {
                sql: query.sql.clone(),
                count: 1,
                total_ms: query.duration_ms,
            }),
        }
    }

    shapes.retain(|shape| shape.count > 1);
    shapes.sort_by_key(|shape| std::cmp::Reverse(shape.count));
    shapes
}

async fn find(history: &History, id: &str) -> laravel::Result<Option<RequestRecord>> {
    if id == "latest" {
        return history.latest().await;
    }

    match id.parse() {
        Ok(id) => history.find(id).await,
        Err(_) => Ok(None),
    }
}

fn failed(kind: RecordKind, status: u16) -> bool {
    match kind {
        RecordKind::Request => status >= 500,
        RecordKind::Command | RecordKind::Job => status != 0,
    }
}

fn ago(milliseconds: u64) -> String {
    match milliseconds / 1000 {
        seconds @ 0..60 => format!("{seconds}s ago"),
        seconds @ 60..3600 => format!("{}m ago", seconds / 60),
        seconds @ 3600..86_400 => format!("{}h ago", seconds / 3600),
        seconds => format!("{}d ago", seconds / 86_400),
    }
}

fn capitalize(text: &str) -> String {
    let mut characters = text.chars();
    characters
        .next()
        .map(|first| first.to_uppercase().chain(characters).collect())
        .unwrap_or_default()
}
