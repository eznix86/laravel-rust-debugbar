# Debugbar for Laravel Rust

![The Timeline tab, with an AI agent run, its model calls and its tools nested under the request](docs/timeline.png)

A debug bar for Laravel for Rust. It shows what each request, command and job did, right in your browser.

Looking for a debug bar for Laravel for Go? See [laravel-go-debugbar](https://github.com/eznix86/laravel-go-debugbar).

![The debug bar open on the Queries tab, over the Laravel welcome page](docs/screenshot.png)

## Installation

Add the crate:

```toml
[dependencies]
laravel-rust-debugbar = "0.5"
```

The crate uses PostgreSQL by default. For another database, turn off the default features and choose the one your app uses: `mysql` (also for MariaDB) or `sqlite`.

```toml
laravel-rust-debugbar = { version = "0.5", default-features = false, features = ["mysql"] }
```

The optional `sqlite-storage` and `redis-storage` features add the SQLite and Redis storages.

The optional `ai` feature shows agent runs, model calls and tool calls, with their tokens. It also shows embedding, classification, image, audio and transcription calls, with their counts. Prompts, answers and tool arguments are stored only for agents that use the `AiContent` middleware. Add it to the `middleware()` of an agent, or with `.middleware(AiContent)` on one prompt. Masked keys and API keys are hidden, and long text is cut at 10,000 characters. The result of a tool is stored only when the run makes another model call after it.

Register the provider in `src/app.rs`:

```rust
use laravel_rust_debugbar::DebugbarServiceProvider;

Application::configure()
    .with_providers(|providers| {
        providers.add(DebugbarServiceProvider);
    })
```

To see the memory each request uses, wrap your global allocator in `src/main.rs`. Without it, the bar shows the peak memory of the whole process.

```rust
#[global_allocator]
static ALLOCATOR: laravel_rust_debugbar::CountingAllocator<std::alloc::System> =
    laravel_rust_debugbar::CountingAllocator::new(std::alloc::System);
```

The bar shows when `APP_DEBUG=true` and `APP_ENV` is not `production` or `testing`. Its history can only be read from local and private addresses unless you change `DEBUGBAR_OPEN_STORAGE`. Never turn it on in production.

## Settings

### General

| Variable | Default | What it does |
| --- | --- | --- |
| `DEBUGBAR_ENABLED` | unset | Turns the bar on or off, whatever the environment. |
| `DEBUGBAR_FORCE_ALLOW_ENABLE` | `false` | Sets the bar up but leaves it off, so a request can turn it on with `enable()`. |
| `DEBUGBAR_INJECT` | `true` | Adds the bar to HTML pages. When `false`, requests are still recorded. |
| `DEBUGBAR_ROUTE_PREFIX` | `_debugbar` | The path prefix of the bar's endpoints. |
| `DEBUGBAR_ROUTE_DOMAIN` | unset | Serves the bar's endpoints on this domain only. |
| `DEBUGBAR_EXCEPT` | empty | Paths that are never recorded, separated by commas. `*` matches anything, as in `/horizon*`. |
| `DEBUGBAR_EDITOR` | `vscode` | The editor that file links open: `vscode`, `cursor`, `phpstorm`, `zed`, `sublime` or `none`. Each browser can change it in the bar's settings. |
| `DEBUGBAR_REMOTE_SITES_PATH`, `DEBUGBAR_LOCAL_SITES_PATH` | unset | Maps the application's path in a container or VM to the path on your machine, for editor links. |
| `DEBUGBAR_SERVER_TIMING` | `true` | Adds a `Server-Timing` header with the request and database time. |
| `DEBUGBAR_CLOCKWORK` | `true` | Adds Clockwork headers and serves `/__clockwork/{id}` for the Clockwork browser extension. |

### What is collected

| Variable | Default | What it does |
| --- | --- | --- |
| `DEBUGBAR_DISABLED_COLLECTORS` | empty | Collectors to leave out, separated by commas: `queries`, `messages`, `timeline`, `headers`, `cookies`, `session`, `user`, `body`, `environment`, `memory`, `route`, `inertia`, `cache`, `redis`, `mail`, `views`, `http`, `exceptions`. |
| `DEBUGBAR_COLLECT_HEADERS` | `true` | Records request and response headers. |
| `DEBUGBAR_COLLECT_BODY` | `true` | Records JSON and form request bodies up to 64 KB. |
| `DEBUGBAR_COLLECT_INERTIA_PROPS` | `true` | Records the props of Inertia pages. |
| `DEBUGBAR_COLLECT_SESSION` | `true` | Records the session data. |
| `DEBUGBAR_COLLECT_USER` | `true` | Records the signed-in user's ID, or that the visitor is a guest. |
| `DEBUGBAR_COLLECT_CONFIG` | `true` | Lets the bar show the configuration. |
| `DEBUGBAR_LOG_TAIL` | `true` | Lets the bar show the end of the newest log file. |
| `DEBUGBAR_LOG_TAIL_LINES` | `124` | How many log lines it shows. |
| `DEBUGBAR_MASKED` | empty | More header, cookie, body and session names to mask, separated by commas. Passwords, tokens, cookies and CSRF headers are always masked. |
| `DEBUGBAR_VIEW_EXCLUDE` | empty | View names to leave out, by prefix. |

### Queries

| Variable | Default | What it does |
| --- | --- | --- |
| `DEBUGBAR_SLOW_QUERY_MS` | `100` | Queries at or above this time are marked slow. |
| `DEBUGBAR_ONLY_SLOW_QUERIES` | `false` | Keeps only the slow queries. |
| `DEBUGBAR_BACKTRACE` | `true` | Finds the application lines that ran each query. This adds time to each query. |
| `DEBUGBAR_BACKTRACE_FRAMES` | `5` | How many application lines it keeps per query. |
| `DEBUGBAR_BACKTRACE_EXCLUDE` | empty | Paths to skip in backtraces, by prefix. |
| `DEBUGBAR_QUERY_EXCLUDE_PATHS` | empty | Queries from these paths are counted but not listed. |
| `DEBUGBAR_QUERY_SOFT_LIMIT` | `100` | After this many queries, later ones have no bindings or backtrace. |
| `DEBUGBAR_QUERY_HARD_LIMIT` | `500` | After this many queries, later ones are only counted. |
| `DEBUGBAR_EXPLAIN` | `true` | Lets the bar run `EXPLAIN` on a `SELECT`, on PostgreSQL, MySQL, MariaDB and SQLite. On MySQL and MariaDB, a value that was not recorded is replaced by `1`, and the plan says so. |
| `DEBUGBAR_TIMELINE_QUERIES` | `true` | Shows each query as a bar in the timeline. |
| `DEBUGBAR_SHOW_QUERY_RESULT` | `true` | Lets the bar run a `SELECT` without bindings again and show its first 100 rows. |

### Storage

| Variable | Default | What it does |
| --- | --- | --- |
| `DEBUGBAR_STORAGE` | `file` | Where records are kept: `file`, `memory`, `database`, `sqlite` with the `sqlite-storage` feature, or `redis` with the `redis-storage` feature. File, database, SQLite and Redis storage keep records across restarts and let commands and queue workers add theirs. |
| `DEBUGBAR_REDIS_CONNECTION` | `default` | The app's Redis connection that Redis storage uses. Keys start with `debugbar:`. |
| `DEBUGBAR_STORAGE_PATH` | `storage/debugbar` | The folder for file storage, or the file for SQLite storage (`storage/debugbar.sqlite`). |
| `DEBUGBAR_HISTORY` | `200` | How many records are kept. Older ones are deleted. |
| `DEBUGBAR_HISTORY_HOURS` | `72` | Records older than this are deleted. `0` keeps them until the count limit removes them. |
| `DEBUGBAR_OPEN_STORAGE` | unset | Who may read the history. Unset allows only local and private addresses, `true` allows everyone, and `false` turns the history list off. |

Database storage writes to the `debugbar_records` table on the app's default connection. Its migration runs with `migrate` once `DEBUGBAR_STORAGE=database` is set.

To keep records somewhere else, implement `Storage` with `#[async_trait::async_trait]` and call `laravel_rust_debugbar::use_storage(storage)` before the application starts.

## Protecting the bar's endpoints

To add middleware to the bar's endpoints, such as an authentication check, call this before the application starts:

```rust
laravel_rust_debugbar::use_route_middleware(RequireAdmin);
```

## View data

The page view in the Views tab shows the data the handler passed, with the number of parameters. Sensitive names are masked at every depth. Data above 64 KiB is not stored. Markup passed with `with_html` is not part of the data. A view rendered to a string inside the handler has no data.

## Timeline

The Timeline tab keeps its names in a column on the left and its bars on the right at every size. Drag the column edge to resize it, and double click the edge to reset it. A request shows Middleware before, the Handler and Middleware after. The Handler row lists the route middleware that runs inside it. Middleware the app adds to the `web` or `api` group after the package runs inside the Handler row.

## Commands and jobs

The bar also records console commands and queued jobs, with their queries, log lines and timeline. They show in the request list next to the HTTP requests. Long-running commands such as `serve` and `queue:work` are not recorded, but each job the worker runs is.

## Console

```shell
laravel debugbar:find --uri "/users/*" --kind request
laravel debugbar:find --issues
laravel debugbar:get latest
laravel debugbar:queries latest --explain
laravel debugbar:clear
laravel debugbar:annotations
laravel debugbar:annotations:resolve 1796461188686168
laravel debugbar:annotations:watch
laravel debugbar:skills
```

Each command takes `--json` for machine-readable output, except `debugbar:clear`, `debugbar:skills` and `debugbar:annotations:resolve`.

## Annotations

Press the Annotate button in the bar, click an element of the page, and write a note about what to change. The bar saves the note with the element's selector, the front-end component that drew it, the page or view file, and the record of the page.

`debugbar:annotations` prints the pending notes as markdown for an AI agent. Add `--all` to include the resolved notes. `debugbar:annotations:resolve` takes an annotation ID, or `all`. `debugbar:annotations:watch` keeps running and prints each new note as soon as it is saved. `--interval 5` reads the notes every 5 seconds instead of every second.

Annotations need a storage that keeps them: `file`, `database`, `sqlite`, `redis` or `memory`. Clearing the history keeps them. A custom `Storage` turns them on when its `annotation_store` returns an `AnnotationStore`.

`debugbar:skills` prints a skill file that teaches an AI agent these commands. Save it where your agent reads skills, for example `.claude/skills/laravel-rust-debugbar/SKILL.md`.

## In your code

Every `tracing` line written during a request shows in the Messages tab with its file and line. The package also has these helpers:

```rust
use laravel_rust_debugbar as debugbar;

debugbar::dump(&order);
debugbar::message("billing", "Invoice sent");
debugbar::add_error(&error);

let report = debugbar::measure("monthly report", build_report()).await;
let rows = debugbar::measure_with("import", [("file", "users.csv")], import()).await;

debugbar::start_measure("render");
debugbar::stop_measure("render");

debugbar::collect("payments", &payment);
debugbar::disable();
```

A custom collector adds its own tab to every record:

```rust
struct SlowRequests;

impl debugbar::Collector for SlowRequests {
    fn name(&self) -> &str {
        "slow requests"
    }

    fn collect(&self, record: &debugbar::RequestRecord) -> Option<serde_json::Value> {
        (record.duration_ms > 500.0).then(|| serde_json::json!({ "ms": record.duration_ms }))
    }
}

debugbar::add_collector(SlowRequests);
```

## The interface

The bar comes from [laravel-debugbar-ui](https://github.com/eznix86/laravel-debugbar-ui). It is one file, `resources/assets/debugbar.js`, with its styles inside. To update it, run `scripts/update-ui <version>`, for example `scripts/update-ui v0.1.0`. The script checks the download against its checksum and writes the version to `resources/ui-version`.

## Limits

- Query values show as their type, such as `<Option<&str>>`, unless the query binds them with `bind_visible`.
- Request memory counts what the request's own task allocates. Work in tasks it spawns is not counted.
- Some features need data that Laravel for Rust does not expose yet, such as cache values, mail bodies, gate checks and dispatched events. The [issues](https://github.com/eznix86/laravel-rust-debugbar/issues) list them, with the framework change each one needs.

## License

MIT. See [LICENSE](LICENSE).
