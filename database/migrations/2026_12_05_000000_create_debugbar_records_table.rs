use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("debugbar_records", |table| {
            table.big_integer("id").primary();
            table.long_text("summary");
            table.long_text("record");
        })
        .await
}
