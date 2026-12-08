use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("debugbar_records", |table| {
            table.big_integer("id").primary();
            table.long_text("summary");
            table.long_text("record");
        })
        .await
}
