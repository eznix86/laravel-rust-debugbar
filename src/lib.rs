#[cfg(feature = "ai")]
mod ai_content;
#[cfg(feature = "ai")]
mod ai_listeners;
#[cfg(feature = "ai")]
mod ai_trace;
mod annotations;
mod api;
mod commands;
mod config;
mod history;
mod memory;
mod messages;
mod middleware;
mod queries;
mod query_plan;
mod recorder;
mod routes;
mod routing;
mod storage;
mod streaming;
mod trace;

use std::path::PathBuf;
use std::sync::Arc;

use laravel::config::app::Environment;
use laravel::config::{Config, Env};
use laravel::container::{Container, Registrar};
use laravel::foundation::ServiceProvider;

#[cfg(feature = "ai")]
pub use ai_content::AiContent;
pub use annotations::{
    Annotation, AnnotationStatus, AnnotationStore, Annotations, Component, Element, ResolveAnnotation, SKILL, Skills,
    WatchAnnotations,
};
pub use api::{
    Collector, add_collector, add_error, collect, disable, dump, enable, message, start_measure, stop_measure,
};
pub use commands::{Clear, Find, Get, Queries};
pub use config::DebugbarConfig;
pub use history::{
    Activity, ActivityKind, AiDetails, AiEntry, AiKind, AiPayload, AiSpan, AiUsage, Filter, History, Measure, Message,
    Query, RecordKind, RequestRecord, RequestSummary,
};
pub use memory::CountingAllocator;
pub use messages::MessagesLayer;
pub use middleware::{CollectRequests, CollectSession, MarkHandler};
pub use recorder::{measure, measure_with};
pub use routes::{
    clockwork, config_values, destroy, explain, forget_cache, index, logs, result, show, use_route_middleware,
};
#[cfg(feature = "redis-storage")]
pub use storage::RedisStorage;
#[cfg(feature = "sqlite-storage")]
pub use storage::SqliteStorage;
pub use storage::{DatabaseStorage, FileStorage, MemoryStorage, Storage, use_storage};

laravel::db::migrations!(fn migrations = "database/migrations");

pub struct DebugbarServiceProvider;

impl ServiceProvider for DebugbarServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        let settings = Arc::new(app.config().section::<DebugbarConfig>().clone());
        if settings.storage == "database" {
            app.migrations().add(migrations());
        }
        let history = Arc::new(history(app.config(), &settings));

        app.instance_as(history.clone());
        register_commands(app);

        let active = enabled(app.config());
        if !active && !settings.force_allow_enable {
            return;
        }

        app.errors().report_all(trace::reporter(root()));
        #[cfg(feature = "ai")]
        ai_listeners::listen(app.events());

        register_routes(app, &settings);
        register_middleware(app, &history, &settings, active);
    }

    async fn boot(&self, app: &Container) -> laravel::Result<()> {
        let settings = app.config().section::<DebugbarConfig>();
        if enabled(app.config()) || settings.force_allow_enable {
            laravel::db::listen(queries::listener(app.config().section::<DebugbarConfig>(), root()));
        }

        Ok(())
    }
}

fn register_commands(app: &mut Registrar) {
    app.commands()
        .add::<Find>()
        .add::<Get>()
        .add::<Queries>()
        .add::<Clear>()
        .add::<Annotations>()
        .add::<ResolveAnnotation>()
        .add::<WatchAnnotations>()
        .add::<Skills>();
}

fn register_routes(app: &mut Registrar, settings: &DebugbarConfig) {
    let prefix = settings.prefix();
    app.routing().assets("debugbar", laravel::embed!("resources/assets"));
    let domain = settings.route_domain.clone();
    app.routing().web(move |route| {
        let group = route.prefix(&prefix);
        let group = match &domain {
            Some(domain) => group.domain(domain),
            None => group,
        };
        let group = match routes::extra_middleware() {
            Some(middleware) => group.middleware(middleware),
            None => group,
        };
        group.group(|route| {
            route.get("/requests", index);
            route.delete("/requests", destroy);
            route.get("/requests/{id}", show);
            route.get("/requests/{id}/queries/{index}/explain", explain);
            route.get("/requests/{id}/queries/{index}/result", result);
            route.delete("/cache", forget_cache);
            route.get("/logs", logs);
            route.get("/config", config_values);
            route.get("/annotations", annotations::index);
            route.post("/annotations", annotations::store);
            route.patch("/annotations/{id}", annotations::update);
            route.delete("/annotations/{id}", annotations::destroy);
        });
        route.get("/__clockwork/{id}", clockwork);
    });
}

fn register_middleware(app: &mut Registrar, history: &Arc<History>, settings: &Arc<DebugbarConfig>, active: bool) {
    app.middleware().prepend(CollectRequests::new(
        history.clone(),
        settings.clone(),
        root().display().to_string(),
        active,
    ));
    app.middleware().web(|web| {
        web.append(CollectSession::new(settings.clone())).append(MarkHandler);
    });
    app.middleware().api(|api| {
        api.append(MarkHandler);
    });

    let layer = MessagesLayer::new(history.clone()).excluding_views(&settings.view_exclude);
    app.logging()
        .layer(if active { layer } else { layer.inactive_until_enabled() });
}

fn history(config: &Config, settings: &DebugbarConfig) -> History {
    History::new(storage(config, settings), settings.history, settings.slow_query_ms)
        .max_age_hours(settings.history_hours)
        .only_slow_queries(settings.only_slow_queries)
        .disabled_collectors(&settings.disabled_collectors)
}

fn storage(config: &Config, settings: &DebugbarConfig) -> Box<dyn Storage> {
    if let Some(storage) = storage::custom() {
        return Box::new(storage);
    }

    match settings.storage.as_str() {
        #[cfg(feature = "sqlite-storage")]
        "sqlite" => {
            let path = settings
                .storage_path
                .as_ref()
                .map_or_else(|| config.app.storage_path("debugbar.sqlite"), PathBuf::from);
            match SqliteStorage::open(&path) {
                Ok(storage) => Box::new(storage),
                Err(error) => {
                    tracing::warn!(target: "laravel_rust_debugbar", %error, "The debugbar couldn't open its SQLite storage, so it keeps records in memory");
                    Box::<MemoryStorage>::default()
                }
            }
        }
        #[cfg(feature = "redis-storage")]
        "redis" => match redis_storage(config, &settings.redis_connection) {
            Ok(storage) => Box::new(storage),
            Err(error) => {
                tracing::warn!(target: "laravel_rust_debugbar", %error, "The debugbar couldn't use its Redis storage, so it keeps records in memory");
                Box::<MemoryStorage>::default()
            }
        },
        "memory" => Box::<MemoryStorage>::default(),
        "database" => Box::<DatabaseStorage>::default(),
        _ => Box::new(FileStorage::new(
            settings
                .storage_path
                .as_ref()
                .map_or_else(|| config.app.storage_path("debugbar"), PathBuf::from),
        )),
    }
}

#[cfg(feature = "redis-storage")]
fn redis_storage(config: &Config, name: &str) -> std::io::Result<RedisStorage> {
    use laravel::config::redis::Source;

    let connection = config
        .redis
        .connections
        .get(name)
        .ok_or_else(|| std::io::Error::other(format!("there is no Redis connection named {name}")))?;
    match &connection.source {
        Source::Url(url) => RedisStorage::open(url, connection.database, "debugbar:"),
        _ => Err(std::io::Error::other("Redis clusters are not supported")),
    }
}

pub(crate) fn root() -> PathBuf {
    std::env::current_dir().unwrap_or_default()
}

fn enabled(config: &Config) -> bool {
    config
        .section::<DebugbarConfig>()
        .enabled
        .unwrap_or(config.app.debug && !matches!(config.app.env, Environment::Production | Environment::Testing))
}
