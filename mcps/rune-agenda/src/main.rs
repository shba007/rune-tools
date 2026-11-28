mod store;

use rune_pdk::{
    RiskLevel, ToolCallRequest, ToolDefinition, ToolDefinitionWithOutputSchema, ToolRules,
};
use rune_sidecar::SidecarHandler;
use serde_json::{Value, json};
use std::{io, path::Path};

fn object(properties: Value, required: &[&str]) -> Value {
    json!({"type":"object","properties":properties,"required":required,"additionalProperties":false})
}

fn tool(
    name: &str,
    description: &str,
    properties: Value,
    required: &[&str],
    writes: bool,
) -> ToolDefinition {
    ToolDefinition::new(name, description, object(properties, required)).with_rules(if writes {
        ToolRules::write_fs("agenda_database", RiskLevel::Medium)
    } else {
        ToolRules::read_only()
    })
}

fn definitions() -> Vec<ToolDefinition> {
    let start =
        json!({"type":"string","description":"Inclusive RFC 3339 start with explicit UTC offset."});
    let end =
        json!({"type":"string","description":"Exclusive RFC 3339 end with explicit UTC offset."});
    let id =
        json!({"type":"integer","minimum":1,"description":"Stable ID returned by the agenda."});
    let title = json!({"type":"string","minLength":1,"maxLength":200,"description":"Short title."});
    vec![
        tool(
            "calendar_events",
            "List events overlapping a time window to check for conflicts.",
            json!({"start":start,"end":end}),
            &["start", "end"],
            false,
        ),
        tool(
            "calendar_event_create",
            "Create an event if its time window is free.",
            json!({"title":title,"start":start,"end":end}),
            &["title", "start", "end"],
            true,
        ),
        tool(
            "calendar_event_reschedule",
            "Move an existing event if the proposed time is free.",
            json!({"id":id,"start":start,"end":end}),
            &["id", "start", "end"],
            true,
        ),
        tool(
            "tasks_todo",
            "List local tasks, optionally including completed tasks.",
            json!({"includeCompleted":{"type":"boolean","description":"Include completed tasks."}}),
            &[],
            false,
        ),
        tool(
            "todo_create",
            "Create a task with an optional due date and time.",
            json!({"title":title,"due":{"type":"string","description":"Optional RFC 3339 due time with explicit offset."}}),
            &["title"],
            true,
        ),
        tool(
            "todo_complete",
            "Mark a task complete by ID.",
            json!({"id":id}),
            &["id"],
            true,
        ),
    ]
}

fn schema(calendar: bool) -> Value {
    let mut fields = json!({
        "id":{"type":"integer","description":"Stable agenda item ID."},
        "title":{"type":"string","description":"Item title."}
    });
    let mut required = vec!["id", "title"];
    let collection = if calendar {
        fields["start"] = json!({"type":"string","description":"Event start in UTC."});
        fields["end"] = json!({"type":"string","description":"Event end in UTC."});
        required.extend(["start", "end"]);
        "events"
    } else {
        fields["due"] = json!({"type":["string","null"],"description":"Due time in UTC if set."});
        fields["completed"] =
            json!({"type":"boolean","description":"Whether the task is complete."});
        required.extend(["due", "completed"]);
        "tasks"
    };
    object(
        json!({
            "outcome":{"type":"string","enum":["listed","saved","conflict"],"description":"Whether items were listed, saved, or returned as scheduling conflicts."},
            (collection):{"type":"array","items":object(fields,&required),"description":"Listed, saved, or conflicting items."},
            "truncated":{"type":"boolean","description":"More items matched than the result limit."}
        }),
        &["outcome", collection, "truncated"],
    )
}

struct Agenda;
impl SidecarHandler for Agenda {
    fn info(&self) -> Value {
        json!({"name":"rune-agenda","version":env!("CARGO_PKG_VERSION"),"description":env!("CARGO_PKG_DESCRIPTION")})
    }

    fn list_tools(&self) -> Vec<ToolDefinition> {
        definitions()
    }

    fn published_tools(&self) -> Value {
        json!(
            definitions()
                .into_iter()
                .map(|definition| {
                    let output_schema = Some(schema(definition.name.starts_with("calendar_")));
                    ToolDefinitionWithOutputSchema {
                        definition,
                        output_schema,
                    }
                })
                .collect::<Vec<_>>()
        )
    }

    fn call_tool(&self, request: ToolCallRequest) -> Result<Value, String> {
        let result = (|| {
            let path = std::env::var_os("agenda_database")
                .or_else(|| std::env::var_os("RUNE_AGENDA_DATABASE"))
                .ok_or("Configure RUNE_AGENDA_DATABASE as a dedicated agenda file first")?;
            store::execute(Path::new(&path), &request)
        })();
        Ok(match result {
            Ok(value) => rune_pdk::structured_tool_result(
                value.to_string(),
                value.as_object().unwrap().clone(),
            ),
            Err(error) => rune_pdk::tool_error(error),
        })
    }
}

fn main() -> io::Result<()> {
    rune_sidecar::run_stdio(Agenda)
}
