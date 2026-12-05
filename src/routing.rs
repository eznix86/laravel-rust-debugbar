use laravel::routing::CurrentRoute;
use laravel_http::context::{Context, Internals as _};

use crate::queries::short_path;

#[derive(Default)]
pub struct MatchedRoute {
    pub uri: Option<String>,
    pub handler: Option<String>,
    pub location: Option<String>,
}

impl MatchedRoute {
    pub fn current() -> Self {
        let Some(context) = Context::current() else {
            return Self::default();
        };
        let Some(request) = context.request() else {
            return Self::default();
        };
        let route = request
            .current_route()
            .and_then(|route| route.downcast_ref::<CurrentRoute>());

        Self {
            uri: request.route().map(str::to_owned),
            handler: route.map(|route| route.handler().to_owned()),
            location: request
                .route_location()
                .map(|location| format!("{}:{}", short_path(location.file()), location.line())),
        }
    }
}
