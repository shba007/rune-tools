use rune_pdk::{ToolDefinition, ToolRules};
use serde_json::{Value, json};

pub fn extract() -> ToolDefinition {
    ToolDefinition::new(
        "document_extract",
        "Read a CSV, JSON, or PDF inside the configured document directory. Extracts CSV fields, typed JSON, or aligned text tables from PDF pages. Reports PDF pages that need OCR.",
        json!({
            "type":"object",
            "properties":{"path":{"type":"string","minLength":1,"description":"Relative path to a .csv, .json, or .pdf file inside the configured document directory."}},
            "required":["path"],
            "additionalProperties":false
        }),
    ).with_rules(ToolRules::read_only())
}

pub fn output() -> Value {
    let format = |name: &str, data: Value| {
        json!({
            "properties": {"format": {"const": name}, "data": data}
        })
    };
    let row = json!({"type":"array","items":{"type":"string"}});
    json!({
        "type":"object",
        "properties":{
            "source":{"type":"string","description":"Requested relative path."},
            "format":{"type":"string","enum":["csv","json","pdf"],"description":"Source document format."},
            "data":{"description":"CSV headers and rows, typed JSON, or the result for each processed PDF page."},
            "truncated":{"type":"boolean","description":"Whether complete rows, array entries, or pages were omitted due to extraction limits."}
        },
        "required":["source","format","data","truncated"],
        "additionalProperties":false,
        "oneOf":[
            format("csv", json!({
                "type":"object","additionalProperties":false,"required":["headers","rows"],
                "properties":{
                    "headers":{"type":"array","items":{"type":"string"},"description":"Header cells in column order."},
                    "rows":{"type":"array","items":row,"description":"Data cells in row and column order."}
                }
            })),
            format("json", json!({})),
            format("pdf", json!({
                "type":"object","additionalProperties":false,"required":["pages"],
                "properties":{"pages":{"type":"array","description":"Processed PDF pages in source order.","items":{
                    "type":"object","additionalProperties":false,"required":["page","status","tables"],
                    "properties":{
                        "page":{"type":"integer","minimum":1,"description":"One-based source page number."},
                        "status":{"type":"string","enum":["extracted","no_table","ocr_required"],"description":"Extraction outcome for this page."},
                        "tables":{"type":"array","description":"Detected tables, represented as arrays of rows.","items":{"type":"array","items":row}}
                    }
                }}}
            }))
        ]
    })
}
