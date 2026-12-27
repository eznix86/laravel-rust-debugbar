#[allow(dead_code)]
mod common;

use common::*;
use laravel::config::database::{ConnectionConfig, Database};
use laravel::testing::prelude::*;

async fn on(driver: &'static str, server: &'static str) -> Application {
    let app = configure()
        .with_envs([("DB_CONNECTION", driver), ("DEBUGBAR_SHOW_QUERY_RESULT", "true")])
        .with_config(move |config, _| {
            config
                .section_mut::<Database>()
                .add_connection("server", ConnectionConfig::new(server))
                .add_connection(driver, ConnectionConfig::new(format!("{server}/debugbar_test")));
        })
        .create();
    app.scope(async || {
        let version: String = laravel::db::connection("server")
            .unwrap()
            .query("select version()")
            .scalar()
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            version.contains("MariaDB"),
            driver == "mariadb",
            "the {driver} test is connected to version {version}"
        );
        laravel::db::connection("server")
            .unwrap()
            .query("create database if not exists debugbar_test")
            .statement()
            .await
            .unwrap();
    })
    .await;

    app
}

async fn a_bound_select_is_explained_and_run(app: Application) -> Vec<String> {
    let record = record_of(&app, "/person").await;
    let id = record["id"].as_u64().unwrap();
    assert_eq!(
        record["queries"][3]["sql"],
        "select name from debugbar_people where name = ?"
    );
    assert_eq!(record["queries"][3]["explainable"], true);

    let plan = app
        .get(format!("/_debugbar/requests/{id}/queries/3/explain"))
        .await
        .assert_ok()
        .json();

    let data = record_of(&app, "/data").await;
    let result = app
        .get(format!("/_debugbar/requests/{}/queries/0/result", data["id"]))
        .await
        .assert_ok()
        .json();
    assert_eq!(result["rows"], json!([[1]]));

    plan["plan"]
        .as_array()
        .unwrap()
        .iter()
        .map(|line| line.as_str().unwrap().to_owned())
        .collect()
}

#[laravel::test]
#[ignore = "needs MySQL on 127.0.0.1:3307"]
async fn mysql_queries_can_be_explained_and_run() {
    let plan = a_bound_select_is_explained_and_run(on("mysql", "mysql://root@127.0.0.1:3307").await).await;

    assert!(plan[0].contains("1 for each hidden value"));
    assert!(
        plan[1..].iter().any(|line| line.contains("debugbar_people_name")),
        "{plan:#?}"
    );
}

#[laravel::test]
#[ignore = "needs MariaDB on 127.0.0.1:3306"]
async fn mariadb_queries_can_be_explained_and_run() {
    let plan = a_bound_select_is_explained_and_run(on("mariadb", "mariadb://root@127.0.0.1:3306").await).await;

    assert!(plan[0].contains("1 for each hidden value"));
    assert!(
        plan[1..].iter().any(|line| line.contains("key: debugbar_people_name")),
        "{plan:#?}"
    );
}
