use laravel::routing::{CurrentRoute, RouteInfo, RouteTable};
use laravel_http::context::{Context, Internals as _};

use crate::queries::short_path;

#[derive(Default)]
pub struct MatchedRoute {
    pub uri: Option<String>,
    pub handler: Option<String>,
    pub location: Option<String>,
    pub middleware: Vec<String>,
}

impl MatchedRoute {
    pub fn current() -> Self {
        let Some(context) = Context::current() else {
            return Self::default();
        };
        let Some(request) = context.request() else {
            return Self::default();
        };
        let Some(route) = request
            .current_route()
            .and_then(|route| route.downcast_ref::<CurrentRoute>())
        else {
            return Self {
                uri: request.route().map(|route| route.uri.clone()),
                ..Self::default()
            };
        };
        let method = request.method().as_str();
        let middleware = context
            .part::<RouteTable>()
            .iter()
            .find(|info| info.uri == route.uri() && info.handler == route.handler() && handles(info, method))
            .map(|info| info.middleware.clone())
            .unwrap_or_default();

        Self {
            uri: Some(route.uri().to_owned()),
            handler: Some(route.handler().to_owned()),
            location: request
                .route()
                .map(|route| format!("{}:{}", short_path(route.location.file()), route.location.line())),
            middleware,
        }
    }
}

fn handles(info: &RouteInfo, method: &str) -> bool {
    info.methods.iter().any(|allowed| allowed == method || allowed == "ANY")
}
