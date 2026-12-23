mod common;

use std::time::Duration;

use common::*;
use laravel::http::{Middleware, Next};
use laravel::testing::prelude::*;

#[derive(Clone)]
struct Slow(u64);

impl Middleware for Slow {
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
        tokio::time::sleep(Duration::from_millis(self.0)).await;
        let response = next.run(request).await;
        tokio::time::sleep(Duration::from_millis(self.0)).await;
        Ok(response)
    }
}

async fn slow_handler() -> &'static str {
    tokio::time::sleep(Duration::from_millis(150)).await;
    "done"
}

async fn guarded() -> &'static str {
    "never"
}

#[derive(Clone)]
struct Refuse;

impl Middleware for Refuse {
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
        if request.path() != "/guarded" {
            return Ok(next.run(request).await);
        }
        tokio::time::sleep(Duration::from_millis(30)).await;
        Ok(Response::from_http(
            axum::http::Response::builder()
                .status(403)
                .body(axum::body::Body::from("no"))
                .unwrap(),
        ))
    }
}

fn app_with_slow_global_middleware() -> Application {
    configure()
        .with_middleware(|middleware, _| {
            middleware.append(Slow(100));
        })
        .with_routing(|routing, _| {
            routing.web(|route| {
                route.get("/slow", slow_handler);
            });
        })
        .create()
}

#[derive(Clone)]
struct Tag;

impl Middleware for Tag {
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
        Ok(next.run(request).await)
    }
}

fn includes(record: &Value, position: usize) -> Vec<String> {
    record["phases"][position]["includes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|name| name.as_str().unwrap().to_owned())
        .collect()
}

fn phases(record: &Value) -> Vec<(String, String, f64, f64)> {
    record["phases"]
        .as_array()
        .unwrap()
        .iter()
        .map(|phase| {
            (
                phase["kind"].as_str().unwrap().to_owned(),
                phase["detail"].as_str().unwrap().to_owned(),
                phase["start_ms"].as_f64().unwrap(),
                phase["duration_ms"].as_f64().unwrap(),
            )
        })
        .collect()
}

#[laravel::test]
async fn global_middleware_time_lands_in_before_and_after_and_the_handler_keeps_its_own() {
    let app = app_with_slow_global_middleware();

    let record = record_of(&app, "/slow").await;
    let phases = phases(&record);

    assert_eq!(phases.len(), 3);
    assert_eq!((phases[0].0.as_str(), phases[0].1.as_str()), ("middleware", "before"));
    assert_eq!(phases[1].0, "handler");
    assert_eq!((phases[2].0.as_str(), phases[2].1.as_str()), ("middleware", "after"));
    let (before, handler, after) = (&phases[0], &phases[1], &phases[2]);
    assert!(before.3 >= 100.0, "before took {}", before.3);
    assert!(handler.3 >= 150.0 && handler.3 < 190.0, "handler took {}", handler.3);
    assert!(after.3 >= 100.0, "after took {}", after.3);
    assert!(handler.1.contains("slow_handler"));
}

#[laravel::test]
async fn phases_follow_each_other_and_cover_the_request() {
    let app = app_with_slow_global_middleware();

    let record = record_of(&app, "/slow").await;
    let phases = phases(&record);

    assert_eq!(phases[0].2, 0.0);
    for pair in phases.windows(2) {
        assert!((pair[0].2 + pair[0].3 - pair[1].2).abs() < 0.001);
    }
    let last = phases.last().unwrap();
    assert!((last.2 + last.3 - record["duration_ms"].as_f64().unwrap()).abs() < 0.001);
}

#[laravel::test]
async fn group_middleware_the_app_appends_runs_inside_the_handler_phase() {
    let app = configure()
        .with_middleware(|middleware, _| {
            middleware.web(|web| {
                web.append(Slow(100));
            });
        })
        .with_routing(|routing, _| {
            routing.web(|route| {
                route.get("/slow", slow_handler);
            });
        })
        .create();

    let phases = phases(&record_of(&app, "/slow").await);

    assert!(phases[0].3 < 100.0, "before took {}", phases[0].3);
    assert!(phases[1].3 >= 350.0, "handler took {}", phases[1].3);
}

#[laravel::test]
async fn middleware_that_answers_alone_leaves_one_before_phase_and_no_handler() {
    let app = configure()
        .with_middleware(|middleware, _| {
            middleware.append(Refuse);
        })
        .with_routing(|routing, _| {
            routing.web(|route| {
                route.get("/guarded", guarded);
            });
        })
        .create();

    let id = app.get("/guarded").await.header("x-debugbar-id").unwrap().to_owned();
    let record = app.get(format!("/_debugbar/requests/{id}")).await.json();
    let phases = phases(&record);

    assert_eq!(record["status"], 403);
    assert_eq!(phases.len(), 1);
    assert_eq!((phases[0].0.as_str(), phases[0].1.as_str()), ("middleware", "before"));
    assert_eq!(phases[0].2, 0.0);
    assert!((phases[0].3 - record["duration_ms"].as_f64().unwrap()).abs() < 0.001);
}

#[laravel::test(app = create)]
async fn a_streamed_body_does_not_stretch_the_handler_phase(app: Application) {
    let record = record_of(&app, "/stream").await;
    let handler = phases(&record).into_iter().find(|phase| phase.0 == "handler").unwrap();

    assert!(handler.3 < 50.0, "handler took {}", handler.3);
}

#[test]
fn a_record_stored_before_phases_existed_still_loads() {
    let mut record = serde_json::to_value(laravel_rust_debugbar::RequestRecord::new(
        1,
        laravel_rust_debugbar::RecordKind::Request,
        "GET",
        "/old",
    ))
    .unwrap();
    record.as_object_mut().unwrap().remove("phases");

    let loaded: laravel_rust_debugbar::RequestRecord = serde_json::from_value(record).unwrap();

    assert!(loaded.phases.is_empty());
}

#[laravel::test]
async fn the_handler_phase_lists_app_group_and_route_middleware_in_the_order_they_run() {
    let app = configure()
        .with_middleware(|middleware, _| {
            middleware.web(|web| {
                web.append(Tag);
            });
        })
        .with_routing(|routing, _| {
            routing.web(|route| {
                route.get("/listed", slow_handler).middleware(Slow(0));
            });
        })
        .create();

    let record = record_of(&app, "/listed").await;
    let names = includes(&record, 1);

    assert_eq!(names.len(), 2, "{names:?}");
    assert!(names[0].ends_with("Tag"), "{names:?}");
    assert!(names[1].ends_with("Slow"), "{names:?}");
    assert!(includes(&record, 0).is_empty() && includes(&record, 2).is_empty());
}

#[laravel::test]
async fn the_package_marker_is_not_part_of_the_recorded_middleware_list() {
    let app = configure()
        .with_routing(|routing, _| {
            routing.web(|route| {
                route.get("/listed", slow_handler).middleware(Slow(0));
            });
        })
        .create();

    let record = record_of(&app, "/listed").await;

    assert!(
        !record["middleware"].to_string().contains("MarkHandler"),
        "{}",
        record["middleware"]
    );
    assert!(record["middleware"].to_string().contains("Slow"));
}

#[laravel::test]
async fn a_route_outside_the_groups_has_one_handler_phase_over_the_whole_request() {
    let app = configure()
        .with_routing(|routing, _| {
            routing.routes(|route| {
                route.get("/bare", slow_handler).middleware(Tag);
            });
        })
        .create();

    let record = record_of(&app, "/bare").await;

    assert_eq!(record["phases"].as_array().unwrap().len(), 1);
    assert_eq!(record["phases"][0]["kind"], "handler");
    assert_eq!(record["phases"][0]["start_ms"], 0.0);
    assert_eq!(record["phases"][0]["duration_ms"], record["duration_ms"]);
    assert_eq!(includes(&record, 0).len(), 1);
}

#[laravel::test(app = create)]
async fn an_unmatched_request_has_one_before_phase_and_no_handler(app: Application) {
    let record = record_of(&app, "/nowhere").await;

    assert_eq!(record["phases"].as_array().unwrap().len(), 1);
    assert_eq!(record["phases"][0]["kind"], "middleware");
    assert_eq!(record["phases"][0]["detail"], "before");
}

#[laravel::test]
async fn with_the_route_collector_off_the_handler_phase_loses_its_name_and_its_middleware_list() {
    let app = configure()
        .with_envs([("DEBUGBAR_DISABLED_COLLECTORS", "route")])
        .with_routing(|routing, _| {
            routing.web(|route| {
                route.get("/listed", slow_handler).middleware(Slow(0));
            });
        })
        .create();

    let record = record_of(&app, "/listed").await;

    assert_eq!(record["phases"][1]["kind"], "handler");
    assert_eq!(record["phases"][1]["detail"], "");
    assert!(includes(&record, 1).is_empty());
}
