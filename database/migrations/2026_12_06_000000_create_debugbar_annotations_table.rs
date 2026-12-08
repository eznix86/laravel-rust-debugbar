use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("debugbar_annotations", |table| {
            table.big_integer("id").primary();
            table.long_text("annotation");
        })
        .await
}
