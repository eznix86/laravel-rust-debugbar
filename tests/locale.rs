#[allow(dead_code)]
mod common;

use common::*;
use laravel::http::{Middleware, Next, Streamed};
use laravel::testing::prelude::*;

#[derive(Clone, Copy)]
struct Speak(&'static str);

impl Middleware for Speak {
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
        laravel::lang::set_locale(self.0);
        Ok(next.run(request).await)
    }
}

async fn plain() -> &'static str {
    "ok"
}

async fn speaking() -> &'static str {
    laravel::lang::set_locale("de");
    "ok"
}

async fn speaking_while_streaming() -> Streamed {
    Streamed::channel(|sender| async move {
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        laravel::lang::set_locale("nl");
        sender.send("done").await?;
        Ok(())
    })
}

fn app() -> laravel::foundation::ApplicationBuilder {
    configure().with_routing(|routing, _| {
        routing.web(|route| {
            route.get("/locale/plain", plain);
            route.get("/locale/handler", speaking);
            route.get("/locale/route", plain).middleware(Speak("it"));
            route.get("/locale/stream", speaking_while_streaming);
        });
    })
}

async fn locales(app: &Application, path: &str) -> (Value, Value) {
    let response = app.get(path).await;
    response.assert_ok();
    let environment = record_from(app, &response).await["environment"].take();

    (environment["locale"].clone(), environment["request_locale"].clone())
}

#[laravel::test]
async fn a_request_that_sets_no_locale_shows_the_app_locale_twice() {
    let app = app().create();

    assert_eq!(locales(&app, "/locale/plain").await, (json!("en"), json!("en")));
}

#[laravel::test]
async fn a_locale_set_in_global_middleware_is_the_request_locale() {
    let app = app()
        .with_middleware(|middleware, _| {
            middleware.append(Speak("fr"));
        })
        .create();

    assert_eq!(locales(&app, "/locale/plain").await, (json!("en"), json!("fr")));
}

#[laravel::test]
async fn a_locale_set_in_web_group_middleware_is_the_request_locale() {
    let app = app()
        .with_middleware(|middleware, _| {
            middleware.web(|web| {
                web.append(Speak("es"));
            });
        })
        .create();

    assert_eq!(locales(&app, "/locale/plain").await, (json!("en"), json!("es")));
}

#[laravel::test]
async fn a_locale_set_in_route_middleware_is_the_request_locale() {
    let app = app().create();

    assert_eq!(locales(&app, "/locale/route").await, (json!("en"), json!("it")));
}

#[laravel::test]
async fn a_locale_set_in_the_handler_is_the_request_locale() {
    let app = app().create();

    assert_eq!(locales(&app, "/locale/handler").await, (json!("en"), json!("de")));
}

#[laravel::test]
async fn a_locale_set_while_the_response_streams_is_the_request_locale() {
    let app = app().create();

    assert_eq!(locales(&app, "/locale/stream").await, (json!("en"), json!("nl")));
}
