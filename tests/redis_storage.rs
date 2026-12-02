#![cfg(feature = "redis-storage")]

#[allow(dead_code)]
mod common;

use common::*;
use laravel::testing::prelude::*;

#[laravel::test]
#[ignore = "needs a Redis server at REDIS_URL"]
async fn records_are_kept_in_redis_and_survive_a_new_app() {
    let configure = || {
        configure().with_envs([
            ("DEBUGBAR_STORAGE", "redis"),
            ("REDIS_DB", "15"),
            ("DEBUGBAR_REDIS_CONNECTION", "default"),
        ])
    };
    let app = configure().create();
    let id = app.get("/page").await.header("x-debugbar-id").unwrap().to_owned();

    let fresh = configure().create();
    let record = fresh.get(format!("/_debugbar/requests/{id}")).await.assert_ok().json();
    assert_eq!(record["uri"], "/page");

    fresh.delete("/_debugbar/requests").await.assert_successful();
    fresh.get(format!("/_debugbar/requests/{id}")).await.assert_not_found();
}
