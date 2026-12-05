use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("debugbar_annotations", |table| {
            table.big_integer("id").primary();
            table.long_text("annotation");
        })
        .await
}
