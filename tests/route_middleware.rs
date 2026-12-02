#[allow(dead_code)]
mod common;

use common::*;
use laravel::http::{Middleware, Next};
use laravel::testing::prelude::*;

#[derive(Clone)]
struct MarkTeamRoutes;

impl Middleware for MarkTeamRoutes {
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
        let mut response = next.run(request).await;
        response
            .headers_mut()
            .insert("x-team-only", laravel::http::HeaderValue::from_static("yes"));
        Ok(response)
    }
}

#[laravel::test]
async fn extra_middleware_runs_on_the_bar_routes_only() {
    assert!(laravel_rust_debugbar::use_route_middleware(MarkTeamRoutes));
    let app = create();

    app.get("/_debugbar/requests").await.assert_header("x-team-only", "yes");
    app.get("/page").await.assert_header_missing("x-team-only");
}
