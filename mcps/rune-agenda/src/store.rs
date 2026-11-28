use chrono::{DateTime, SecondsFormat, Utc};
use rune_pdk::ToolCallRequest;
use rusqlite::{Connection, OpenFlags, OptionalExtension, Row, TransactionBehavior, params};
use serde_json::{Value, json};
use std::{path::Path, time::Duration};

const APP_ID: i32 = 0x5241_4744;
const LIMIT: u32 = 100;

enum Mode {
    Read,
    Update,
    Create,
}

fn open(path: &Path, mode: Mode) -> Result<Connection, String> {
    if !path.is_absolute() {
        return Err("RUNE_AGENDA_DATABASE must be an absolute file path".into());
    }
    let flags = match mode {
        Mode::Read => OpenFlags::SQLITE_OPEN_READ_ONLY,
        Mode::Update => OpenFlags::SQLITE_OPEN_READ_WRITE,
        Mode::Create => OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE,
    };
    let mut db = Connection::open_with_flags(path, flags).map_err(db_error)?;
    db.busy_timeout(Duration::from_secs(2)).map_err(db_error)?;
    db.pragma_update(None, "trusted_schema", "OFF")
        .map_err(db_error)?;
    if matches!(mode, Mode::Create) {
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(db_error)?;
        let app: i32 = tx
            .pragma_query_value(None, "application_id", |r| r.get(0))
            .map_err(db_error)?;
        if app == 0 {
            let objects: i64 = tx
                .query_row("SELECT count(*) FROM sqlite_schema", [], |r| r.get(0))
                .map_err(db_error)?;
            if objects != 0 {
                return Err("The configured database belongs to another application".into());
            }
            tx.execute_batch(
                "CREATE TABLE events(id INTEGER PRIMARY KEY, title TEXT NOT NULL, start INTEGER NOT NULL, end INTEGER NOT NULL CHECK(end > start));
                 CREATE INDEX events_start ON events(start);
                 CREATE TABLE tasks(id INTEGER PRIMARY KEY, title TEXT NOT NULL, due INTEGER, completed INTEGER NOT NULL DEFAULT 0 CHECK(completed IN (0, 1)));"
            ).map_err(db_error)?;
            tx.pragma_update(None, "application_id", APP_ID)
                .map_err(db_error)?;
        } else if app != APP_ID {
            return Err("The configured database belongs to another application".into());
        }
        tx.commit().map_err(db_error)?;
    } else {
        let app: i32 = db
            .pragma_query_value(None, "application_id", |r| r.get(0))
            .map_err(db_error)?;
        if app != APP_ID {
            return Err("The configured file is not a Rune agenda database".into());
        }
    }
    Ok(db)
}

fn db_error(error: rusqlite::Error) -> String {
    format!("Agenda database error: {error}")
}

fn stamp(value: &Value, field: &str) -> Result<i64, String> {
    let raw = value
        .as_str()
        .ok_or_else(|| format!("{field} must be an RFC 3339 timestamp"))?;
    let time = DateTime::parse_from_rfc3339(raw)
        .map_err(|_| format!("{field} must be RFC 3339 with an explicit UTC offset"))?;
    if time.timestamp_subsec_nanos() >= 1_000_000_000
        || !time.timestamp_subsec_nanos().is_multiple_of(1_000_000)
        || !(1..=9999).contains(&time.with_timezone(&Utc).date_naive().year())
    {
        return Err(format!(
            "{field} must have millisecond precision and a UTC year from 0001 to 9999"
        ));
    }
    Ok(time.timestamp_millis())
}

use chrono::Datelike;

fn iso(ms: i64) -> rusqlite::Result<String> {
    DateTime::<Utc>::from_timestamp_millis(ms)
        .map(|time| time.to_rfc3339_opts(SecondsFormat::AutoSi, true))
        .ok_or(rusqlite::Error::InvalidQuery)
}

fn event(row: &Row<'_>) -> rusqlite::Result<Value> {
    Ok(
        json!({"id":row.get::<_,i64>(0)?,"title":row.get::<_,String>(1)?,
        "start":iso(row.get(2)?)?,"end":iso(row.get(3)?)?}),
    )
}

fn task(row: &Row<'_>) -> rusqlite::Result<Value> {
    Ok(
        json!({"id":row.get::<_,i64>(0)?,"title":row.get::<_,String>(1)?,
        "due":row.get::<_,Option<i64>>(2)?.map(iso).transpose()?,"completed":row.get::<_,bool>(3)?}),
    )
}

fn items(outcome: &str, name: &str, mut rows: Vec<Value>) -> Value {
    let truncated = rows.len() > LIMIT as usize;
    rows.truncate(LIMIT as usize);
    json!({"outcome":outcome,(name):rows,"truncated":truncated})
}

fn overlaps(
    db: &Connection,
    start: i64,
    end: i64,
    skip: Option<i64>,
) -> rusqlite::Result<Vec<Value>> {
    db.prepare(
        "SELECT id,title,start,end FROM events
        WHERE start < ?2 AND end > ?1 AND (?3 IS NULL OR id != ?3)
        ORDER BY start,id LIMIT ?4",
    )?
    .query_map(params![start, end, skip, LIMIT + 1], event)?
    .collect()
}

fn title(args: &Value) -> Result<&str, String> {
    args["title"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.chars().count() <= 200)
        .ok_or_else(|| "title must contain 1 to 200 characters".into())
}

fn id(args: &Value) -> Result<i64, String> {
    args["id"]
        .as_i64()
        .filter(|&id| id > 0)
        .ok_or_else(|| "id must be a positive integer".into())
}

pub(crate) fn execute(path: &Path, request: &ToolCallRequest) -> Result<Value, String> {
    let args = &request.arguments;
    if !path.is_absolute() {
        return Err("RUNE_AGENDA_DATABASE must be an absolute file path".into());
    }
    match request.name.as_str() {
        "calendar_events" | "calendar_event_create" | "calendar_event_reschedule" => {
            let start = stamp(&args["start"], "start")?;
            let end = stamp(&args["end"], "end")?;
            if start >= end {
                return Err("end must be later than start".into());
            }
            if request.name == "calendar_events" {
                if !path.try_exists().map_err(|e| e.to_string())? {
                    return Ok(items("listed", "events", vec![]));
                }
                let db = open(path, Mode::Read)?;
                return Ok(items(
                    "listed",
                    "events",
                    overlaps(&db, start, end, None).map_err(db_error)?,
                ));
            }
            let create = if request.name == "calendar_event_create" {
                Some(title(args)?)
            } else {
                None
            };
            let existing = if create.is_none() {
                Some(id(args)?)
            } else {
                None
            };
            let mode = if create.is_some() {
                Mode::Create
            } else {
                Mode::Update
            };
            let mut db = open(path, mode)?;
            let tx = db
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(db_error)?;
            if let Some(id) = existing
                && tx
                    .query_row("SELECT id FROM events WHERE id=?1", [id], |row| {
                        row.get::<_, i64>(0)
                    })
                    .optional()
                    .map_err(db_error)?
                    .is_none()
            {
                return Err("Event ID was not found".into());
            }
            let conflicts = overlaps(&tx, start, end, existing).map_err(db_error)?;
            if !conflicts.is_empty() {
                return Ok(items("conflict", "events", conflicts));
            }
            let id = if let Some(title) = create {
                tx.execute(
                    "INSERT INTO events(title,start,end) VALUES (?1,?2,?3)",
                    params![title, start, end],
                )
                .map_err(db_error)?;
                tx.last_insert_rowid()
            } else {
                let id = existing.unwrap();
                tx.execute(
                    "UPDATE events SET start=?1,end=?2 WHERE id=?3",
                    params![start, end, id],
                )
                .map_err(db_error)?;
                id
            };
            let saved = tx
                .query_row(
                    "SELECT id,title,start,end FROM events WHERE id=?1",
                    [id],
                    event,
                )
                .map_err(db_error)?;
            tx.commit().map_err(db_error)?;
            Ok(items("saved", "events", vec![saved]))
        }
        "tasks_todo" => {
            let include = args
                .get("includeCompleted")
                .map(|value| value.as_bool().ok_or("includeCompleted must be boolean"))
                .transpose()?
                .unwrap_or(false);
            if !path.try_exists().map_err(|e| e.to_string())? {
                return Ok(items("listed", "tasks", vec![]));
            }
            let db = open(path, Mode::Read)?;
            let mut stmt = db.prepare("SELECT id,title,due,completed FROM tasks WHERE ?1 OR completed=0 ORDER BY id LIMIT ?2").map_err(db_error)?;
            let rows = stmt
                .query_map(params![include, LIMIT + 1], task)
                .map_err(db_error)?
                .collect::<rusqlite::Result<Vec<_>>>()
                .map_err(db_error)?;
            Ok(items("listed", "tasks", rows))
        }
        "todo_create" | "todo_complete" => {
            let create = if request.name == "todo_create" {
                Some((
                    title(args)?,
                    args.get("due").map(|due| stamp(due, "due")).transpose()?,
                ))
            } else {
                None
            };
            let existing = if create.is_none() {
                Some(id(args)?)
            } else {
                None
            };
            let mode = if create.is_some() {
                Mode::Create
            } else {
                Mode::Update
            };
            let mut db = open(path, mode)?;
            let tx = db
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(db_error)?;
            let id = if let Some((title, due)) = create {
                tx.execute(
                    "INSERT INTO tasks(title,due) VALUES (?1,?2)",
                    params![title, due],
                )
                .map_err(db_error)?;
                tx.last_insert_rowid()
            } else {
                let id = existing.unwrap();
                if tx
                    .execute("UPDATE tasks SET completed=1 WHERE id=?1", [id])
                    .map_err(db_error)?
                    == 0
                {
                    return Err("Task ID was not found".into());
                }
                id
            };
            let saved = tx
                .query_row(
                    "SELECT id,title,due,completed FROM tasks WHERE id=?1",
                    [id],
                    task,
                )
                .map_err(db_error)?;
            tx.commit().map_err(db_error)?;
            Ok(items("saved", "tasks", vec![saved]))
        }
        _ => Err("Unknown agenda tool".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conflicts_are_offset_aware_and_rescheduling_is_atomic() {
        let scratch = tempfile::tempdir().unwrap();
        let file = scratch.path().join("agenda.db");
        let call = |name: &str, arguments: Value| {
            execute(
                &file,
                &ToolCallRequest {
                    name: name.into(),
                    arguments,
                },
            )
        };
        assert!(call("calendar_event_create",json!({"title":"Invalid","start":"2026-11-28T13:00:00Z","end":"2026-11-28T12:00:00Z"})).is_err());
        assert!(!file.exists());
        let first = call(
            "calendar_event_create",
            json!({"title":"Review","start":"2026-11-28T10:00:00Z","end":"2026-11-28T11:00:00Z"}),
        )
        .unwrap();
        let second = call(
            "calendar_event_create",
            json!({"title":"Build","start":"2026-11-28T11:00:00Z","end":"2026-11-28T12:00:00Z"}),
        )
        .unwrap();
        let id = second["events"][0]["id"].clone();
        let conflict = call(
            "calendar_event_reschedule",
            json!({"id":id,"start":"2026-11-28T16:00:00+05:30","end":"2026-11-28T17:00:00+05:30"}),
        )
        .unwrap();
        assert_eq!(conflict["outcome"], "conflict");
        assert_eq!(conflict["events"], first["events"]);
        let unchanged = call(
            "calendar_events",
            json!({"start":"2026-11-28T11:00:00Z","end":"2026-11-28T12:00:00Z"}),
        )
        .unwrap();
        assert_eq!(unchanged["events"], second["events"]);
        let moved = call(
            "calendar_event_reschedule",
            json!({"id":id,"start":"2026-11-28T12:00:00Z","end":"2026-11-28T13:00:00Z"}),
        )
        .unwrap();
        assert_eq!(moved["events"][0]["start"], "2026-11-28T12:00:00Z");
    }

    #[test]
    fn tasks_can_be_created_listed_and_completed() {
        let scratch = tempfile::tempdir().unwrap();
        let file = scratch.path().join("agenda.db");
        let call = |name: &str, arguments: Value| {
            execute(
                &file,
                &ToolCallRequest {
                    name: name.into(),
                    arguments,
                },
            )
        };
        assert_eq!(call("tasks_todo", json!({})).unwrap()["tasks"], json!([]));
        assert!(call("todo_complete", json!({"id":1})).is_err());
        assert!(!file.exists());
        let task = call(
            "todo_create",
            json!({"title":"Review invoice","due":"2026-11-28T17:00:00+05:30"}),
        )
        .unwrap();
        assert_eq!(task["tasks"][0]["due"], "2026-11-28T11:30:00Z");
        let completed = call("todo_complete", json!({"id":task["tasks"][0]["id"]})).unwrap();
        assert_eq!(completed["tasks"][0]["completed"], true);
        assert_eq!(call("tasks_todo", json!({})).unwrap()["tasks"], json!([]));
        assert_eq!(
            call("tasks_todo", json!({"includeCompleted":true})).unwrap()["tasks"],
            completed["tasks"]
        );
    }
}
