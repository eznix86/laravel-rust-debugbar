mod common;

use common::{Value, configure, create, record_of};
use laravel::console::Signal;
use laravel::testing::prelude::*;

fn body(overrides: Value) -> Value {
    let mut body = json!({
        "note": "Make this button blue",
        "url": "http://localhost:8000/users?page=2",
        "path": "/users",
        "selector": "main > form > button:nth-of-type(2)",
        "element": { "tag": "button", "text": "Save", "id": null, "classes": ["btn"] },
    });
    for (key, value) in overrides.as_object().unwrap() {
        body[key] = value.clone();
    }
    body
}

async fn annotate(app: &Application, overrides: Value) -> Value {
    app.post("/_debugbar/annotations")
        .json(body(overrides))
        .await
        .assert_created()
        .json()
}

async fn resolve(app: &Application, annotation: &Value) {
    app.patch(format!("/_debugbar/annotations/{}", annotation["id"]))
        .json(json!({ "status": "resolved" }))
        .await
        .assert_ok();
}

#[laravel::test(app = create)]
async fn an_annotation_names_the_request_of_its_page(app: Application) {
    let id = record_of(&app, "/inertia").await["id"].clone();

    let annotation = annotate(&app, json!({ "request_id": id })).await;

    assert_eq!(annotation["status"], "pending");
    assert_eq!(annotation["request"], "GET /inertia");
    assert_eq!(annotation["request_id"], id);
}

#[laravel::test(app = create)]
async fn an_annotation_without_a_stored_record_names_no_request(app: Application) {
    let unknown = annotate(
        &app,
        json!({ "request_id": 42, "request": "GET /fake", "view_file": "x" }),
    )
    .await;
    let none = annotate(&app, json!({ "request_id": 0 })).await;

    assert_eq!(unknown["request"], Value::Null);
    assert_eq!(unknown["view_file"], Value::Null);
    assert_eq!(none["request_id"], Value::Null);
}

#[laravel::test(app = create)]
async fn a_saved_annotation_keeps_the_element_the_selector_and_the_component_it_was_sent_with(app: Application) {
    let component = json!({ "framework": "vue", "name": "Card", "file": "resources/js/Card.vue" });

    let saved = annotate(&app, json!({ "component": component })).await;

    assert_eq!(saved["selector"], "main > form > button:nth-of-type(2)");
    assert_eq!(saved["path"], "/users");
    assert_eq!(saved["element"]["tag"], "button");
    assert_eq!(saved["element"]["text"], "Save");
    assert_eq!(saved["component"], component);
}

#[laravel::test(app = create)]
async fn the_server_chooses_the_id_the_status_and_the_time(app: Application) {
    let annotation = annotate(&app, json!({ "id": 7, "status": "resolved", "created_ms": 1 })).await;

    assert_ne!(annotation["id"], 7);
    assert_eq!(annotation["status"], "pending");
    assert_ne!(annotation["created_ms"], 1);
}

#[laravel::test(app = create)]
async fn an_annotation_needs_a_note_and_a_selector(app: Application) {
    for overrides in [
        json!({ "note": "   " }),
        json!({ "note": null }),
        json!({ "selector": "" }),
        json!({ "selector": " " }),
    ] {
        app.post("/_debugbar/annotations")
            .json(body(overrides.clone()))
            .await
            .assert_unprocessable();
    }
    app.post("/_debugbar/annotations")
        .json(json!("Make this button blue"))
        .await
        .assert_unprocessable();

    assert_eq!(app.get("/_debugbar/annotations").await.assert_ok().json(), json!([]));
}

#[laravel::test(app = create)]
async fn annotations_are_listed_oldest_first(app: Application) {
    let first = annotate(&app, json!({ "note": "first" })).await;
    let second = annotate(&app, json!({ "note": "second" })).await;

    let listed = app.get("/_debugbar/annotations").await.assert_ok().json();

    assert_eq!(listed[0]["id"], first["id"]);
    assert_eq!(listed[1]["id"], second["id"]);
}

#[laravel::test(app = create)]
async fn an_annotation_can_be_edited_resolved_and_reopened(app: Application) {
    let path = format!("/_debugbar/annotations/{}", annotate(&app, json!({})).await["id"]);

    let edited = app
        .patch(&path)
        .json(json!({ "note": " Make it green " }))
        .await
        .assert_ok()
        .json();
    let resolved = app
        .patch(&path)
        .json(json!({ "status": "resolved" }))
        .await
        .assert_ok()
        .json();
    let reopened = app
        .patch(&path)
        .json(json!({ "status": "pending" }))
        .await
        .assert_ok()
        .json();

    assert_eq!(edited["note"], "Make it green");
    assert_eq!(edited["status"], "pending");
    assert_eq!(resolved["note"], "Make it green");
    assert!(resolved["resolved_ms"].as_u64().is_some());
    assert_eq!(reopened["resolved_ms"], Value::Null);
    app.patch(&path)
        .json(json!({ "status": "done" }))
        .await
        .assert_unprocessable();
    app.patch(&path)
        .json(json!({ "note": "" }))
        .await
        .assert_unprocessable();
    app.patch("/_debugbar/annotations/1")
        .json(json!({ "note": "x" }))
        .await
        .assert_not_found();
}

#[laravel::test(app = create)]
async fn a_deleted_annotation_is_gone(app: Application) {
    let path = format!("/_debugbar/annotations/{}", annotate(&app, json!({})).await["id"]);

    app.delete(&path).await.assert_no_content();
    app.delete(&path).await.assert_not_found();
    assert_eq!(app.get("/_debugbar/annotations").await.json(), json!([]));
}

#[laravel::test(app = create)]
async fn only_a_local_client_can_use_annotations(app: Application) {
    let path = format!("/_debugbar/annotations/{}", annotate(&app, json!({})).await["id"]);

    app.get("/_debugbar/annotations")
        .with_ip([8, 8, 8, 8])
        .await
        .assert_forbidden();
    app.post("/_debugbar/annotations")
        .with_ip([8, 8, 8, 8])
        .json(json!("not even an annotation"))
        .await
        .assert_forbidden();
    app.patch(&path)
        .with_ip([8, 8, 8, 8])
        .json(json!({ "status": "resolved" }))
        .await
        .assert_forbidden();
    app.delete(&path).with_ip([8, 8, 8, 8]).await.assert_forbidden();
}

#[laravel::test]
async fn clearing_the_history_keeps_the_annotations() {
    let directory = std::env::temp_dir().join(format!("debugbar-annotations-clear-{}", std::process::id()));
    let directory = directory.display().to_string();
    for storage in ["memory", "file"] {
        let app = configure()
            .with_envs([
                ("DEBUGBAR_STORAGE", storage),
                ("DEBUGBAR_STORAGE_PATH", directory.as_str()),
            ])
            .create();
        app.get("/page").await;
        annotate(&app, json!({})).await;

        app.command("debugbar:clear").await.assert_successful();

        assert_eq!(app.get("/_debugbar/requests").await.json(), json!([]), "{storage}");
        assert_eq!(
            app.get("/_debugbar/annotations").await.json().as_array().unwrap().len(),
            1,
            "{storage}"
        );
    }
    let _ = std::fs::remove_dir_all(directory);
}

#[laravel::test(app = create)]
async fn the_markdown_lists_only_the_pending_annotations(app: Application) {
    let kept = annotate(
        &app,
        json!({
            "note": "Make it blue\nAnd bigger",
            "component": { "framework": "vue", "name": "Card", "file": "Card.vue" },
        }),
    )
    .await;
    resolve(&app, &annotate(&app, json!({ "note": "Already done" })).await).await;

    let markdown = app.get("/_debugbar/annotations?format=markdown").await;
    markdown.assert_ok();

    assert!(markdown.header("content-type").unwrap().starts_with("text/plain"));
    let id = &kept["id"];
    assert_eq!(
        markdown.text(),
        format!(
            "# Debugbar annotations\n\n\
             ## 1. Make it blue\n\n\
             And bigger\n\n\
             - Page: http://localhost:8000/users?page=2\n\
             - Element: `button` \"Save\"\n\
             - Selector: `main > form > button:nth-of-type(2)`\n\
             - Component: Card (vue), Card.vue\n\
             - Annotation: {id} (resolve with `debugbar:annotations:resolve {id}`)\n"
        )
    );
}

#[laravel::test(app = create)]
async fn the_markdown_of_one_annotation_shows_it_whatever_its_status(app: Application) {
    let done = annotate(&app, json!({ "note": "Already done" })).await;
    annotate(&app, json!({ "note": "Still to do" })).await;
    resolve(&app, &done).await;

    app.get(format!("/_debugbar/annotations?format=markdown&id={}", done["id"]))
        .await
        .assert_ok()
        .assert_see("## 1. Already done")
        .assert_dont_see("Still to do");
}

#[laravel::test(app = create)]
async fn the_annotations_command_prints_the_pending_ones(app: Application) {
    app.command("debugbar:annotations")
        .await
        .assert_successful()
        .assert_error_output_contains("There are no pending annotations.");
    app.command("debugbar:annotations --json")
        .await
        .assert_successful()
        .assert_output_contains("[]");

    let pending = annotate(&app, json!({ "note": "Still to do" })).await;
    let done = annotate(&app, json!({ "note": "Finished" })).await;
    app.command(&format!("debugbar:annotations:resolve {}", done["id"]))
        .await
        .assert_successful();

    app.command("debugbar:annotations")
        .await
        .assert_successful()
        .assert_output_contains("## 1. Still to do")
        .assert_output_contains(&format!("debugbar:annotations:resolve {}", pending["id"]))
        .assert_output_missing("Finished");
    app.command("debugbar:annotations --all")
        .await
        .assert_successful()
        .assert_output_contains("Finished");
    app.command("debugbar:annotations --json")
        .await
        .assert_successful()
        .assert_output_contains(r#""note": "Still to do""#)
        .assert_output_missing("Finished");
}

#[laravel::test(app = create)]
async fn annotations_are_resolved_from_the_command_line(app: Application) {
    let first = annotate(&app, json!({})).await;
    annotate(&app, json!({})).await;

    app.command(&format!("debugbar:annotations:resolve {}", first["id"]))
        .await
        .assert_successful()
        .assert_error_output_contains("1 annotation resolved.");
    app.command("debugbar:annotations:resolve 1").await.assert_exit_code(1);
    app.command("debugbar:annotations:resolve all")
        .await
        .assert_successful()
        .assert_error_output_contains("1 annotation resolved.");

    let listed = app.get("/_debugbar/annotations").await.json();
    assert!(listed[0]["resolved_ms"].as_u64().is_some());
    assert!(listed[1]["resolved_ms"].as_u64().is_some());
}

#[laravel::test(app = create)]
async fn the_watcher_prints_the_pending_annotations_until_interrupted(app: Application) {
    resolve(&app, &annotate(&app, json!({ "note": "Already done" })).await).await;
    annotate(&app, json!({ "note": "Still to do" })).await;

    app.command("debugbar:annotations:watch")
        .sends_signal(Signal::Interrupt)
        .await
        .assert_successful()
        .assert_output_contains("## 1. Still to do")
        .assert_output_missing("Already done");
    app.command("debugbar:annotations:watch --json")
        .sends_signal(Signal::Interrupt)
        .await
        .assert_successful()
        .assert_output_contains(r#""note":"Still to do""#)
        .assert_output_missing("Already done");
    app.command("debugbar:annotations:watch --interval 0")
        .await
        .assert_failed();
}

#[laravel::test(app = create)]
async fn the_skills_command_prints_a_skill_file(app: Application) {
    app.command("debugbar:skills")
        .await
        .assert_successful()
        .assert_output_contains("name: laravel-rust-debugbar")
        .assert_output_contains("debugbar:annotations:watch");
}

#[laravel::test]
async fn the_database_storage_keeps_annotations_in_a_migrated_table() {
    let file = std::env::temp_dir().join(format!("debugbar-database-annotations-{}.sqlite", std::process::id()));
    let _ = std::fs::remove_file(&file);
    let url = format!("sqlite://{}?mode=rwc", file.display());
    let app = configure()
        .with_envs([("DEBUGBAR_STORAGE", "database")])
        .with_config(move |config, _| {
            config
                .section_mut::<laravel::config::database::Database>()
                .add_connection("sqlite", laravel::config::database::ConnectionConfig::new(url.as_str()));
        })
        .create();
    app.command("migrate --force").await.assert_successful();

    let annotation = annotate(&app, json!({ "note": "In the database" })).await;
    resolve(&app, &annotation).await;
    app.command("debugbar:clear").await.assert_successful();

    let listed = app.get("/_debugbar/annotations").await.assert_ok().json();
    assert_eq!(listed.as_array().unwrap().len(), 1);
    assert_eq!(listed[0]["note"], "In the database");
    assert_eq!(listed[0]["status"], "resolved");
    app.delete(format!("/_debugbar/annotations/{}", annotation["id"]))
        .await
        .assert_no_content();
    assert_eq!(app.get("/_debugbar/annotations").await.json(), json!([]));
    let _ = std::fs::remove_file(&file);
}

#[test]
fn the_skill_names_every_command_and_flag() {
    use laravel::console::clap::CommandFactory;
    use laravel_rust_debugbar::*;

    let skill = laravel_rust_debugbar::SKILL;
    for command in [
        Find::command(),
        Get::command(),
        Queries::command(),
        Clear::command(),
        Annotations::command(),
        ResolveAnnotation::command(),
        WatchAnnotations::command(),
        Skills::command(),
    ] {
        let name = command.get_name();
        assert!(
            skill.contains(&format!("`{name}")) || skill.contains(&format!("laravel {name}")),
            "{name}"
        );
        for flag in command.get_arguments().filter_map(|argument| argument.get_long()) {
            assert!(skill.contains(&format!("--{flag}")), "--{flag} of {name}");
        }
    }
}
