use rune_pdk::{ToolCallRequest, ToolDefinition, ToolRules, structured_tool_result, tool_error};
use rune_sidecar::SidecarHandler;
use rusqlite::{
    Connection, OpenFlags,
    hooks::{AuthAction, AuthContext, Authorization},
    limits::Limit,
    types::ValueRef,
};
use serde_json::{Value, json};
use std::{
    io,
    path::Path,
    time::{Duration, Instant},
};

const MAX_ROWS: usize = 100;
const MAX_BYTES: usize = 128 * 1024;

fn authorize(context: AuthContext<'_>) -> Authorization {
    match context.action {
        AuthAction::Read { .. } | AuthAction::Select | AuthAction::Recursive => {
            Authorization::Allow
        }
        AuthAction::Function { function_name }
            if !["load_extension", "readfile", "writefile", "fts3_tokenizer"]
                .iter()
                .any(|name| function_name.eq_ignore_ascii_case(name)) =>
        {
            Authorization::Allow
        }
        AuthAction::Pragma {
            pragma_name,
            pragma_value: Some(_),
        } if ["table_info", "table_xinfo"]
            .iter()
            .any(|name| pragma_name.eq_ignore_ascii_case(name)) =>
        {
            Authorization::Allow
        }
        _ => Authorization::Deny,
    }
}

fn query(path: &Path, sql: &str) -> Result<Value, String> {
    if !path.is_absolute() || !path.is_file() {
        return Err(
            "Configure RUNE_SQLITE_DATABASE as an absolute path to an existing file".into(),
        );
    }
    if sql.len() > 16 * 1024 {
        return Err("SQL exceeds the 16 KiB statement limit".into());
    }
    query_inner(path, sql).map_err(|error| error.to_string())
}

fn query_inner(path: &Path, sql: &str) -> rusqlite::Result<Value> {
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    db.busy_timeout(Duration::from_millis(100))?;
    db.execute_batch("PRAGMA query_only=ON; PRAGMA trusted_schema=OFF; PRAGMA temp_store=MEMORY;")?;
    db.set_limit(Limit::SQLITE_LIMIT_LENGTH, 256 * 1024)?;
    db.set_limit(Limit::SQLITE_LIMIT_COLUMN, 128)?;
    db.authorizer(Some(authorize))?;
    let started = Instant::now();
    db.progress_handler(
        1000,
        Some(move || started.elapsed() >= Duration::from_secs(2)),
    )?;
    let mut statement = db.prepare(sql)?;
    if !statement.readonly() || statement.column_count() == 0 {
        return Err(rusqlite::Error::InvalidQuery);
    }
    let columns: Vec<_> = statement
        .column_names()
        .into_iter()
        .map(str::to_owned)
        .collect();
    let mut bytes = serde_json::to_vec(&columns)
        .expect("serialize column names")
        .len();
    if bytes > MAX_BYTES {
        return Err(rusqlite::Error::InvalidQuery);
    }
    let mut cursor = statement.query([])?;
    let mut rows = Vec::new();
    let mut truncated = false;
    while let Some(row) = cursor.next()? {
        if rows.len() == MAX_ROWS {
            truncated = true;
            break;
        }
        let values = (0..columns.len())
            .map(|i| {
                Ok(match row.get_ref(i)? {
                    ValueRef::Null => Value::Null,
                    ValueRef::Integer(i) => json!(i),
                    ValueRef::Real(f) => json!(f),
                    ValueRef::Text(text) => json!(String::from_utf8_lossy(text)),
                    ValueRef::Blob(blob) => json!({"blobBytes":blob.len()}),
                })
            })
            .collect::<rusqlite::Result<Vec<Value>>>()?;
        bytes += serde_json::to_vec(&values).expect("serialize row").len() + 1;
        if bytes > MAX_BYTES {
            truncated = true;
            break;
        }
        rows.push(values);
    }
    Ok(json!({"columns":columns,"rows":rows,"rowCount":rows.len(),"truncated":truncated}))
}

fn definition() -> ToolDefinition {
    ToolDefinition::new("sqlite_query", "Run one read-only SELECT or PRAGMA table_info on the configured SQLite database.", json!({
        "type":"object","required":["sql"],"additionalProperties":false,
        "properties":{"sql":{"type":"string","description":"One SQLite SELECT, read-only CTE, or PRAGMA table_info for schema inspection."}}
    })).with_rules(ToolRules::read_only())
}

fn schema() -> Value {
    json!({
        "type":"object","properties":{
            "columns":{"type":"array","items":{"type":"string"},"description":"Result column names in order."},
            "rows":{"type":"array","items":{"type":"array"},"description":"Complete returned rows. Blobs are reported by size."},
            "rowCount":{"type":"integer","minimum":0,"description":"Number of returned rows."},
            "truncated":{"type":"boolean","description":"The row or byte limit omitted additional results."}
        },
        "required":["columns","rows","rowCount","truncated"],"additionalProperties":false
    })
}

struct Sqlite;

impl SidecarHandler for Sqlite {
    fn info(&self) -> Value {
        json!({"name":"rune-sqlite","version":env!("CARGO_PKG_VERSION"),"description":env!("CARGO_PKG_DESCRIPTION")})
    }

    fn list_tools(&self) -> Vec<ToolDefinition> {
        vec![definition()]
    }

    fn published_tools(&self) -> Value {
        json!([definition().with_output_schema(schema())])
    }

    fn call_tool(&self, request: ToolCallRequest) -> Result<Value, String> {
        let run = || {
            if request.name != "sqlite_query" {
                return Err("Unknown tool".into());
            }
            let sql = request.arguments["sql"]
                .as_str()
                .ok_or("sql must be a string")?;
            let path = std::env::var_os("RUNE_SQLITE_DATABASE")
                .ok_or("Configure RUNE_SQLITE_DATABASE first")?;
            query(Path::new(&path), sql)
        };
        Ok(match run() {
            Ok(value) => {
                structured_tool_result(value.to_string(), value.as_object().unwrap().clone())
            }
            Err(error) => tool_error(error),
        })
    }
}

fn main() -> io::Result<()> {
    rune_sidecar::run_stdio(Sqlite)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inspects_schema_and_runs_bounded_queries() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("fixture.db");
        let db = Connection::open(&path).unwrap();
        db.execute_batch(
            "CREATE TABLE products (id INTEGER PRIMARY KEY, price INTEGER);
            INSERT INTO products VALUES (1, 12), (2, 18);",
        )
        .unwrap();
        drop(db);
        let hash = std::fs::read(&path).unwrap();
        let schema = query(&path, "PRAGMA table_info(products)").unwrap();
        assert_eq!(schema["rows"][1][1], "price");
        assert_eq!(
            query(&path, "SELECT sum(price) AS total FROM products").unwrap()["rows"],
            json!([[30]])
        );
        for sql in [
            "UPDATE products SET price=99",
            "PRAGMA writable_schema=ON",
            "ATTACH DATABASE ':memory:' AS extra",
            "SELECT 1; SELECT 2",
            "SELECT load_extension('test')",
        ] {
            assert!(query(&path, sql).is_err(), "{sql}");
        }
        let large = query(&path,"WITH RECURSIVE n(x) AS (VALUES(1) UNION ALL SELECT x+1 FROM n WHERE x<120) SELECT x FROM n").unwrap();
        assert_eq!(large["rowCount"], 100);
        assert_eq!(large["truncated"], true);
        assert_eq!(std::fs::read(&path).unwrap(), hash);
    }
}
