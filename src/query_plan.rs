use std::sync::atomic::{AtomicU64, Ordering};

use laravel::db::sqlx::AssertSqlSafe;
use laravel::db::{AnyConnection, AnyRow, Driver};

use crate::history::Query;

static STATEMENTS: AtomicU64 = AtomicU64::new(0);

pub async fn plan(connection: &AnyConnection, query: &Query) -> laravel::Result<Vec<String>> {
    let sql = query.sql.as_str();
    match connection.driver() {
        Driver::Postgres => postgres(connection, sql).await,
        Driver::Sqlite => lines(
            &connection
                .query(AssertSqlSafe(format!("EXPLAIN QUERY PLAN {sql}")))
                .select()
                .await?,
            3,
        ),
        Driver::MySql => {
            let rows = mysql(connection, &format!("EXPLAIN FORMAT=TREE {sql}"), query).await?;
            let trees = lines(&rows, 0)?;
            Ok(sampled_note(query)
                .into_iter()
                .chain(trees.iter().flat_map(|tree| tree.lines().map(str::to_owned)))
                .collect())
        }
        _ => {
            let rows = mysql(connection, &format!("EXPLAIN {sql}"), query).await?;
            Ok(sampled_note(query)
                .into_iter()
                .chain(rows.iter().map(described))
                .collect())
        }
    }
}

async fn mysql(connection: &AnyConnection, explain: &str, recorded: &Query) -> laravel::Result<Vec<AnyRow>> {
    let mut query = connection.query(AssertSqlSafe(explain.to_owned()));
    for index in 0..question_marks(&recorded.sql) {
        query = query.bind(
            recorded
                .bindings
                .get(index)
                .map_or(Some("1".to_owned()), |binding| sample(binding)),
        );
    }

    query.select().await
}

fn sampled_note(query: &Query) -> Option<String> {
    (question_marks(&query.sql) > 0 && query.bindings_hidden)
        .then(|| "-- The values were not recorded, so this plan uses 1 for each hidden value.".to_owned())
}

fn sample(binding: &str) -> Option<String> {
    if binding.starts_with('<') {
        return Some("1".to_owned());
    }
    if binding == "None" {
        return None;
    }
    let inner = binding
        .strip_prefix("Some(")
        .and_then(|rest| rest.strip_suffix(')'))
        .unwrap_or(binding);
    let unquoted = inner
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
        .unwrap_or(inner);

    Some(unquoted.to_owned())
}

fn described(row: &AnyRow) -> String {
    row.column_names()
        .into_iter()
        .enumerate()
        .filter_map(|(column, name)| match value(row, column) {
            serde_json::Value::Null => None,
            serde_json::Value::String(text) => Some(format!("{name}: {text}")),
            other => Some(format!("{name}: {other}")),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

async fn postgres(connection: &AnyConnection, sql: &str) -> laravel::Result<Vec<String>> {
    let parameters = highest_placeholder(sql);
    if parameters == 0 {
        return lines(
            &connection
                .query(AssertSqlSafe(format!("EXPLAIN {sql}")))
                .select()
                .await?,
            0,
        );
    }

    let name = format!("debugbar_explain_{}", STATEMENTS.fetch_add(1, Ordering::Relaxed));
    let arguments = vec!["NULL"; parameters].join(", ");
    let mut transaction = connection.begin().await?;

    transaction
        .query("SET LOCAL plan_cache_mode = force_generic_plan")
        .unprepared()
        .await?;
    transaction
        .query(AssertSqlSafe(format!("PREPARE {name} AS {sql}")))
        .unprepared()
        .await?;
    let rows = transaction
        .query(AssertSqlSafe(format!("EXPLAIN EXECUTE {name}({arguments})")))
        .select()
        .await;
    if rows.is_ok() {
        transaction
            .query(AssertSqlSafe(format!("DEALLOCATE {name}")))
            .unprepared()
            .await?;
    }
    transaction.rollback().await?;

    lines(&rows?, 0)
}

pub struct QueryResult {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<serde_json::Value>>,
}

pub async fn result(connection: &AnyConnection, sql: &str) -> laravel::Result<QueryResult> {
    let rows = connection
        .query(AssertSqlSafe(format!(
            "select * from ({sql}) as debugbar_result limit 100"
        )))
        .select()
        .await?;
    let columns = rows
        .first()
        .map(|row| row.column_names().into_iter().map(str::to_owned).collect())
        .unwrap_or_default();
    let rows = rows
        .iter()
        .map(|row| (0..row.len()).map(|column| value(row, column)).collect())
        .collect();

    Ok(QueryResult { columns, rows })
}

fn value(row: &AnyRow, column: usize) -> serde_json::Value {
    use serde_json::Value;

    if let Ok(value) = row.try_get::<Option<i64>>(column) {
        return value.map_or(Value::Null, Value::from);
    }
    if let Ok(value) = row.try_get::<Option<f64>>(column) {
        return value.map_or(Value::Null, Value::from);
    }
    if let Ok(value) = row.try_get::<Option<bool>>(column) {
        return value.map_or(Value::Null, Value::from);
    }
    if let Ok(value) = row.try_get::<Option<String>>(column) {
        return value.map_or(Value::Null, Value::from);
    }

    Value::String("(unsupported type)".to_owned())
}

fn lines(rows: &[AnyRow], column: usize) -> laravel::Result<Vec<String>> {
    rows.iter().map(|row| row.try_get::<String>(column)).collect()
}

fn question_marks(sql: &str) -> usize {
    let mut quote = None;
    let mut count = 0;

    for character in sql.chars() {
        match (quote, character) {
            (None, '\'' | '"' | '`') => quote = Some(character),
            (Some(open), _) if character == open => quote = None,
            (None, '?') => count += 1,
            _ => {}
        }
    }

    count
}

fn highest_placeholder(sql: &str) -> usize {
    sql.split('$')
        .skip(1)
        .filter_map(|after| {
            let digits: String = after.chars().take_while(char::is_ascii_digit).collect();
            digits.parse().ok()
        })
        .max()
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::{highest_placeholder, question_marks, sample};

    #[test]
    fn recorded_bindings_become_values_and_hidden_ones_a_sample() {
        assert_eq!(sample("42").as_deref(), Some("42"));
        assert_eq!(sample("\"taylor\"").as_deref(), Some("taylor"));
        assert_eq!(sample("Some(\"taylor\")").as_deref(), Some("taylor"));
        assert_eq!(sample("None"), None);
        assert_eq!(sample("<Option<&str>>").as_deref(), Some("1"));
    }

    #[test]
    fn question_marks_inside_quotes_are_not_placeholders() {
        assert_eq!(question_marks("select * from users where id = ? and name = ?"), 2);
        assert_eq!(question_marks("select '?', `a?` from users where id = ?"), 1);
        assert_eq!(question_marks("select 1"), 0);
    }

    #[test]
    fn the_highest_numbered_placeholder_counts_the_parameters() {
        assert_eq!(
            highest_placeholder("select * from cache where key = $1 and owner = $2"),
            2
        );
        assert_eq!(highest_placeholder("select $3, $1"), 3);
        assert_eq!(highest_placeholder("select 1"), 0);
    }
}
