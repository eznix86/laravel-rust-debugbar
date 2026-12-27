# Features

Source: fruitcake/laravel-debugbar 4.4.5 `config/debugbar.php`, its docs and collectors, and the php-debugbar widgets.

Status:

- **done**: works in this package.
- **partial**: works, but with less detail than PHP.
- **todo**: possible with what Laravel for Rust exposes today.
- **check**: possible only if a framework API exists that was not yet confirmed.
- **blocked**: the framework does not expose the data. It needs an upstream change.

Side: **S** is the Rust collector or endpoint. **UI** is `debugbar.js`, one file with its styles inside.

## Bar and UI

| Feature | Status | Side | Note |
| --- | --- | --- | --- |
| Toolbar with tabs | done | UI | |
| Enable rules (debug mode, override with env) | done | S | `DEBUGBAR_ENABLED` |
| Force-allow boot outside debug, enable at runtime | done | S | `DEBUGBAR_FORCE_ALLOW_ENABLE`, then `enable()` in a request |
| Minimize, close, restore | done | UI | badge, strip, panel |
| Click active tab to collapse | done | UI | |
| Drag to resize | done | UI | |
| Fullscreen toggle | done | UI | |
| Responsive mini design | done | UI | |
| Toolbar position | done | UI | dock bottom, left, right |
| Open-button position | done | UI | |
| Body inset | done | UI | |
| SPA navigation re-padding | done | UI | Inertia navigate event |
| Theme auto, light, dark | done | UI | |
| Hide empty tabs | done | UI | |
| Tab count badges | done | UI | |
| Indicators with tooltip (time, memory, route) | done | UI | memory missing |
| Request switcher | done | UI | |
| Persisted bar state | done | UI | |
| Settings panel | done | UI | |
| Route label on bar | done | UI | data exists |
| Syntax highlighting of SQL and code | done | UI | |
| Expandable value tree | done | UI | Inertia props |
| Editor links | done | S+UI | |
| Click file name to copy the path | done | UI | |
| Remote path mapping (Docker, VM) | done | S | `DEBUGBAR_REMOTE_SITES_PATH`, `DEBUGBAR_LOCAL_SITES_PATH` |
| Inject before `</body>` | done | S | |
| Turn injection off | done | S | `DEBUGBAR_INJECT=false` keeps the header and the record |
| Route prefix | done | S | `DEBUGBAR_ROUTE_PREFIX`, sent to the bar as `prefix` |
| Route domain, extra middleware on bar routes | done | S | `DEBUGBAR_ROUTE_DOMAIN`, `use_route_middleware` |
| Clockwork headers | done | S | `DEBUGBAR_CLOCKWORK`, `/__clockwork/{id}` with queries, log and timeline |
| Backtrace frame limit | done | S | `DEBUGBAR_BACKTRACE_FRAMES` |
| Capture warnings into Messages | done | S | the `tracing` layer gets every level |

## Requests, AJAX and history

| Feature | Status | Side | Note |
| --- | --- | --- | --- |
| Capture XHR and fetch requests | done | S+UI | `x-debugbar-id` |
| Server-Timing header | done | S | `DEBUGBAR_SERVER_TIMING`: `app` and `db` |
| Auto-show new AJAX requests | done | UI | setting |
| AJAX history list | done | UI | |
| Stacked data across redirects | done | S | cookie over redirects, `stacked` ids in the page boot data |
| Streamed responses (SSE) | done | S | the record is stored when the body ends, with the full duration |
| History survives a restart | done | S | needs storage |
| Browse history (open handler) | done | S+UI | file or memory storage |
| Filter history by method, URI wildcard, IP | done | S+UI | |
| Pagination, show only current URL | done | S+UI | |
| Copy request id | done | UI | |
| Clear history | done | S+UI | |
| History access only from local and private IPs | done | S | `DEBUGBAR_OPEN_STORAGE` |
| Search the request list | done | UI | |
| Poll for new requests | done | UI | |
| Badges per request in the list | done | UI | |

## Settings

| Feature | Status | Side | Note |
| --- | --- | --- | --- |
| Theme, hide empty tabs, editor | done | UI | |
| Toolbar position | done | UI | |
| Fullscreen and auto-show toggles | done | UI | |
| Reset to defaults | done | UI | |
| Turn each collector on or off | done | S | `DEBUGBAR_DISABLED_COLLECTORS` plus opt-in session, user, config, log tail |
| Custom collectors | done | S | `Collector` trait, `add_collector`, and `collect(tab, value)` |

## Queries

| Feature | Status | Side | Note |
| --- | --- | --- | --- |
| List with time per query | done | S+UI | |
| Status line: count, duplicates, total time | done | UI | |
| Excluded and failed counts | partial | S | `queries_excluded` per record; failed queries show in Exceptions |
| Sort by duration | done | UI | |
| Duplicate detection | done | S | only when values are visible |
| Show only duplicates | done | UI | |
| Repeated shapes (N+1) | done | S | same SQL, different values |
| Bindings in the SQL | partial | S | values are hidden unless `bind_visible` |
| Bindings table | done | UI | |
| Backtrace to the app line | done | S | `DEBUGBAR_BACKTRACE` |
| Several app frames per query | done | S | `backtrace` list, first frame is `origin` |
| Excluded backtrace paths | done | S | `DEBUGBAR_BACKTRACE_EXCLUDE` |
| Source link per query | done | S+UI | |
| Copy SQL | done | UI | |
| Duration bar behind each query | done | UI | |
| Slow query highlight | done | S+UI | |
| Only slow queries | done | S | `DEBUGBAR_ONLY_SLOW_QUERIES` |
| Queries on timeline | done | UI | |
| `EXPLAIN` | done | S+UI | PostgreSQL, MySQL, MariaDB and SQLite |
| Visual explain link | done | UI | e.g. explain.dalibo.com |
| Run the SELECT and show the result | done | S+UI | `DEBUGBAR_SHOW_QUERY_RESULT`, queries without bindings, 100 rows |
| Format SQL | done | UI | |
| Soft limit and hard limit | done | S | `DEBUGBAR_QUERY_SOFT_LIMIT`, `DEBUGBAR_QUERY_HARD_LIMIT`, with a message each |
| Filter by connection | done | UI | |
| Failed queries with error | partial | S | a reported query error shows in Exceptions with its SQL |
| Transactions (begin, commit, rollback) | done | S | `db::listen` reports them |
| Exclude query paths | done | S | `DEBUGBAR_QUERY_EXCLUDE_PATHS` |
| Row count | blocked | | not in `QueryInfo` |

## Messages and logs

| Feature | Status | Side | Note |
| --- | --- | --- | --- |
| Messages from `tracing` at every level | done | S | |
| Origin file and line | done | S | `location` on each message |
| Messages on timeline | done | UI | |
| Filter by level and target | done | UI | |
| Search | done | UI | |
| Expand a long message | done | UI | |
| Fields table | done | UI | |
| `dump` helper (value as a tree) | done | S | `dump(&value)` |
| Labelled messages | done | S | `message(label, text)` |
| Log file tail | done | S | `DEBUGBAR_LOG_TAIL`, `GET {prefix}/logs` |

## Timeline

| Feature | Status | Side | Note |
| --- | --- | --- | --- |
| Request duration | done | S | |
| Boot and app phases | blocked | | no phase timings exposed |
| `measure` | done | S | |
| `start_measure`, `stop_measure` | done | S |  |
| Measure parameters | done | S | `measure_with(label, params, future)` |
| Grouped measures (Nx, total, percent) | done | UI | |
| Views, mail, cache, HTTP client on timeline | done | UI | entries with a duration |
| Timeline as a trace view | done | UI | name column beside the bars at every width, drag to resize (160px to half the bar, remembered), bars scroll sideways, zoom to 8x, round time marks, duration by its bar or at the edge when off-screen, self time, slowest badge, collapsible tree, an icon per kind, click to select a row |
| Request phases on the timeline | done | S, UI | Middleware before and after, and Handler with the middleware inside it; the handler phase also holds middleware the app adds after the package's, such as `web.append`; records from older versions have none |
| Mail, notification, broadcast and cache with their driver on the timeline | done | UI | SMS and the log broadcast driver only; no duration shows as a dot |

## AI

Needs the `ai` cargo feature.

| Feature | Status | Side | Note |
|---|---|---|---|
| Agent runs, model calls and tool calls on the timeline, with tokens | done | S, UI | nested by who called whom; streamed runs, jobs and commands too |
| AI tab: totals, then each run with its steps and tools | done | UI | shown only when the request used AI |
| Embeddings, classification, images, audio, transcription | done | S, UI | one row each, with counts, format and cache hits |
| Prompts, answers, tool arguments and tool results | wontfix | | never stored |

## Exceptions

| Feature | Status | Side | Note |
| --- | --- | --- | --- |
| Reported errors | done | S | `laravel::errors` log line |
| Add an error by hand | done | S | `add_error(&error)` |
| Occurrence count | done | UI | |
| Code around the error line | done | S | `code` on exception activity |
| Stack trace | done | S | from the error's backtrace, when `APP_DEBUG` is on |
| Editor link | done | UI | |

## Views

| Feature | Status | Side | Note |
| --- | --- | --- | --- |
| Rendered views with time | done | S | `laravel::view` |
| View data and parameter count | done | S | the page view only, up to 64 KiB, secrets hidden with `DEBUGBAR_HIDE_SECRETS`. Markup passed with `with_html` and sub views have none |
| Group repeated views | done | UI | |
| Exclude view paths | done | S | `DEBUGBAR_VIEW_EXCLUDE` |
| Source file link | done | S | `file` field on view activity |

## Route

| Feature | Status | Side | Note |
| --- | --- | --- | --- |
| URI pattern | done | S | |
| Method | done | S | |
| Name and handler | done | S | the handler path is the route name |
| Handler file and line | done | S | where the route is registered |
| Middleware list | done | S | from the route table, outermost first |

## Request, response, session, cookies

| Feature | Status | Side | Note |
| --- | --- | --- | --- |
| Method, URL, headers | done | S | |
| Cookies table | done | S | names and values, session and XSRF hidden with `DEBUGBAR_HIDE_SECRETS` |
| Request body and form input | done | S | `DEBUGBAR_COLLECT_BODY`, JSON and form bodies up to 64 KB, secrets hidden with `DEBUGBAR_HIDE_SECRETS` |
| Response headers | done | S | the outer middleware sees every header |
| Session data | done | S | `DEBUGBAR_COLLECT_SESSION`, tokens hidden with `DEBUGBAR_HIDE_SECRETS` |
| Masked keys | done | S | `DEBUGBAR_MASKED`, always applied |
| Hide secrets | done | S | `DEBUGBAR_HIDE_SECRETS`, off by default, hides the built-in secret names |
| Console commands | done | S | needs storage |
| Queued jobs being processed | done | S | needs storage |

## Auth and gate

| Feature | Status | Side | Note |
| --- | --- | --- | --- |
| Signed-in user and guard | partial | S | `DEBUGBAR_COLLECT_USER`: user id and column, or guest; no guard name |
| Gate and policy checks | blocked | | no event or log line |

## Cache, Redis, mail, HTTP client

| Feature | Status | Side | Note |
| --- | --- | --- | --- |
| Cache operations with key and time | done | S | |
| Cache values and size | blocked | | the framework never logs values |
| Forget a key from the bar | done | S+UI | `DELETE {prefix}/cache?store=&key=` |
| Redis commands | done | S | arguments are never logged |
| Mail sent (mailer, id) | partial | S | |
| Mail subject, recipients, body preview | blocked | | not in the log line |
| HTTP client method, URL, status, time | done | S | |
| HTTP client headers and bodies | blocked | | |

## Events, jobs, models, feature flags

| Feature | Status | Side | Note |
| --- | --- | --- | --- |
| Dispatched events with listeners | blocked | | no dispatcher hook |
| Jobs dispatched in the request | blocked | | no push log line |
| Model counts | blocked | | |
| Feature flags | blocked | S | no log line or hook for feature checks |

## Inertia

| Feature | Status | Side | Note |
| --- | --- | --- | --- |
| Component and props | done | S | |
| Page file path and link | done | S | `inertia_page_file` |
| Page count badge | done | UI | |

## Config and environment

| Feature | Status | Side | Note |
| --- | --- | --- | --- |
| Framework version, environment, locale | done | S | `environment`: version, app name, env, debug, URL, app locale, request locale |
| Config values, masked | done | S | `DEBUGBAR_COLLECT_CONFIG`, `GET {prefix}/config` |
| Peak memory | done | S | `memory_request_peak_bytes` with `CountingAllocator`, else the process peak |

## Storage and CLI

| Feature | Status | Side | Note |
| --- | --- | --- | --- |
| File storage | done | S | `storage/debugbar` |
| SQLite and database storage | done | S | SQLite with the `sqlite-storage` feature; `database` writes to the app's default connection |
| Redis storage | done | S | `redis-storage` feature; its tests need a Redis server and run with `--include-ignored` |
| Custom storage | done | S | `use_storage(storage)`, with an async `Storage` |
| Auto-prune | done | S | `DEBUGBAR_HISTORY` count and `DEBUGBAR_HISTORY_HOURS` age |
| `debugbar:find` | done | S | |
| `debugbar:get` | done | S | |
| `debugbar:queries` (duplicates, N+1, explain) | done | S | `--explain` |
| `debugbar:clear` | done | S | |

## Security

| Feature | Status | Side | Note |
| --- | --- | --- | --- |
| On only in debug mode | done | S | |
| History only from local and private IPs | done | S |  |
| Ignored paths | done | S | `DEBUGBAR_EXCEPT` |

## Developer API

| Feature | Status | Side | Note |
| --- | --- | --- | --- |
| Log levels | done | S | `tracing` macros |
| `measure` | done | S | |
| Labelled message | done | S | `message(label, text)` |
| `dump` | done | S |  |
| `start_measure`, `stop_measure` | done | S |  |
| `add_error` | done | S |  |
| Custom collector | done | S | `Collector` trait |
| Enable and disable at runtime | done | S | `enable()`, `disable()` |

## Annotations

| Feature | Status | Side | Note |
| --- | --- | --- | --- |
| Annotate button and element picker | done | UI | hover highlights the element, click opens the note, Escape leaves |
| Note popup and numbered markers | done | UI | a marker reopens its note to edit, resolve or delete; it follows its element by text when the page changes, and the tab says when the element is gone |
| Annotations tab | done | UI | list, resolve, reopen, copy, delete |
| Copy as markdown | done | S, UI | one annotation or all pending ones, the same text as the CLI |
| Annotation API | done | S | `GET`, `POST`, `PATCH`, `DELETE` on `/_debugbar/annotations`, local and private IPs only |
| Annotation store | done | S | file, memory, database, SQLite and Redis storage, through `AnnotationStore`; clearing the history keeps them; file storage locks the file, so the server and the CLI never lose a save |
| Request, page file and view of the page | done | S | from the record of the page |
| Vue and Svelte component file | done | UI | dev builds |
| React component file | done | UI | dev builds: the fiber's debug stack (React 19) or `_debugSource` (React 18) |
| `debugbar:annotations` | done | S | `--all`, `--json` |
| `debugbar:annotations:resolve <id>` | done | S | `all` resolves every pending one |
| `debugbar:annotations:watch` | done | S | `--json`, `--interval` in seconds, stops on Ctrl+C |
| `debugbar:skills` | done | S | prints a skill file for AI agents |
| Screenshot of the element | todo | UI | `getDisplayMedia` asks for permission on each capture |
