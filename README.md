# Debugbar for Laravel for Rust

See what each request, command and job of your app did, right in your browser: its queries, logs, errors, timeline and AI calls. Your AI agent can read the same data from the console, and act on notes that you pin to the page.

![The Timeline tab, with an AI agent run, its model calls and its tools nested under the request](docs/timeline.png)

## Set it up with your AI agent

Paste this into Claude Code, Cursor or another coding agent, in the folder of your app:

```text
Read https://raw.githubusercontent.com/eznix86/laravel-rust-debugbar/main/llms.txt, then add the debug bar to this app. Open the main pages, and list each error, slow query and repeated query you find, with the file and line it comes from. Ask me before you fix anything.
```

Prefer to do it yourself? Follow the next section. Using Laravel for Go? See [laravel-go-debugbar](https://github.com/eznix86/laravel-go-debugbar).

## Install

1. Add the crate, with the database your app uses:

   ```shell
   # PostgreSQL
   cargo add laravel-rust-debugbar

   # MySQL or MariaDB
   cargo add laravel-rust-debugbar --no-default-features --features mysql

   # SQLite
   cargo add laravel-rust-debugbar --no-default-features --features sqlite
   ```

2. Register the provider in `src/app.rs`:

   ```rust
   use laravel_rust_debugbar::DebugbarServiceProvider;

   Application::configure()
       .with_providers(|providers| {
           providers.add(DebugbarServiceProvider);
       })
   ```

3. Run `laravel dev`, and open a page. The bar is at the bottom.

> [!WARNING]
> Never turn the bar on in production. It shows queries, session data and configuration. By default, it is on only when `APP_DEBUG=true` and `APP_ENV` is not `production` or `testing`, and only local and private addresses can read its history.

### Optional features

| Feature | What it adds |
| --- | --- |
| `ai` | The AI tab, for apps that use `laravel::ai`. |
| `sqlite-storage` | Keeps the records in a SQLite file. |
| `redis-storage` | Keeps the records in Redis. |

To see the memory of each request, and not only the peak of the whole process, wrap your global allocator in `src/main.rs`:

```rust
#[global_allocator]
static ALLOCATOR: laravel_rust_debugbar::CountingAllocator<std::alloc::System> =
    laravel_rust_debugbar::CountingAllocator::new(std::alloc::System);
```

## What you see

![The debug bar open on the Queries tab, over the Laravel welcome page](docs/screenshot.png)

- **Queries:** the SQL, its time and the line of your code that ran it. Slow and repeated queries are marked, and `EXPLAIN` is one click away.
- **Timeline:** middleware, handler, queries, cache, HTTP calls, mail and views, nested in the order they ran.
- **AI:** each agent run, model call and tool call, with its tokens. [Show the input and output too](#ai-calls).
- **Messages and exceptions:** each log line and error, with its file and line.
- **And more:** request, session, views, Inertia props, cache, Redis commands, mail and log files. [FEATURES.md](FEATURES.md) lists every feature.

AJAX requests, console commands and queued jobs are recorded too. Pick them in the list at the top right of the bar.

## Work with your agent

**Let it read what happened.** Your agent uses these commands. You can too:

| Command | What it does |
| --- | --- |
| `laravel debugbar:find --issues` | Lists the records with an exception, a failed status or duplicate queries. |
| `laravel debugbar:get latest` | Shows one record. Use an ID in place of `latest` for another one. |
| `laravel debugbar:queries latest --explain` | Lists the queries of a record, with their plans. |
| `laravel debugbar:clear` | Deletes every record. |

`debugbar:find` also takes filters, such as `--uri "/users/*"` and `--kind job`. Add `--json` to the first three for machine-readable output.

**Point at what to change.** Press Annotate in the bar, click an element and write a note. The note keeps the element, the file that drew it and the record of the page. Then give your agent this prompt:

```text
Run `laravel debugbar:annotations:watch` in the background. For each note it prints, make the change, then run `laravel debugbar:annotations:resolve <id>`. Ask me when a note is not clear.
```

The marker leaves your page when the note is resolved. [More about annotations](docs/annotations.md).

**Teach it once.** Save the skill file, and your agent knows all of this in each session:

```shell
mkdir -p .claude/skills/laravel-rust-debugbar
laravel debugbar:skills > .claude/skills/laravel-rust-debugbar/SKILL.md
```

## AI calls

With the `ai` feature, the bar shows each agent run, model call and tool call, with its tokens and time. It also shows embedding, classification, image, audio and transcription calls. It does not store what was sent unless you ask. Add one line to a prompt to store it, or list `AiContent` in the `middleware()` of your agent:

```rust
use laravel_rust_debugbar::AiContent;

ai::agent("Answer questions about orders.").middleware(AiContent).prompt(question).await?;
```

A model call then shows its instructions, the new messages, and its reasoning, answer and tool calls. A tool call shows its arguments and its result. Attachments show only their type. API keys are always masked, and a text over 10,000 characters is cut. Agents without the line store nothing.

The result of a tool shows only when the run makes another model call after it.

## Add your own data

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

## Settings

The defaults work for most apps. These are the ones people change first, in `.env`:

| Variable | Default | What it does |
| --- | --- | --- |
| `DEBUGBAR_ENABLED` | unset | Turns the bar on or off, whatever the environment. |
| `DEBUGBAR_EDITOR` | `vscode` | The editor that file links open. |
| `DEBUGBAR_SLOW_QUERY_MS` | `100` | Queries at or above this time are marked slow. |
| `DEBUGBAR_EXCEPT` | empty | Paths that are never recorded, separated by commas. |
| `DEBUGBAR_HIDE_SECRETS` | `false` | Masks passwords, tokens, two-factor values and cookies, also in Inertia props. The bar shows them by default. |

[docs/settings.md](docs/settings.md) lists every setting, the storages, and how to protect the bar's endpoints.

## Limits

- Query values show as their type, such as `<Option<&str>>`, unless the query binds them with `bind_visible`.
- Request memory counts what the request's own task allocates. Work in tasks it spawns is not counted.
- Some features need data that Laravel for Rust does not expose yet, such as cache values, mail bodies, gate checks and dispatched events. The [issues](https://github.com/eznix86/laravel-rust-debugbar/issues) list them, with the framework change each one needs.
- Long-running commands such as `serve` and `queue:work` are not recorded, but each job that the worker runs is.
- Middleware that the app adds to the `web` or `api` group after the package shows inside the Handler row of the timeline.

## The interface

The bar comes from [laravel-debugbar-ui](https://github.com/eznix86/laravel-debugbar-ui). It is one file, `resources/assets/debugbar.js`, with its styles inside. To update it, run `scripts/update-ui <version>`, for example `scripts/update-ui v0.1.0`. The script checks the download against its checksum and writes the version to `resources/ui-version`.

## License

MIT. See [LICENSE](LICENSE).
