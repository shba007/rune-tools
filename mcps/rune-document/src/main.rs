mod definitions;
mod operations;
mod pdf;

use rune_pdk::{ToolCallRequest, ToolDefinition, ToolDefinitionWithOutputSchema};
use rune_sidecar::SidecarHandler;
use serde_json::{Value, json};
use std::{io, path::Path};

struct Document;

impl SidecarHandler for Document {
    fn info(&self) -> Value {
        json!({"name":"rune-document","version":env!("CARGO_PKG_VERSION"),"description":env!("CARGO_PKG_DESCRIPTION")})
    }

    fn list_tools(&self) -> Vec<ToolDefinition> {
        vec![definitions::extract()]
    }

    fn published_tools(&self) -> Value {
        json!([ToolDefinitionWithOutputSchema {
            definition: definitions::extract(),
            output_schema: Some(definitions::output()),
        }])
    }

    fn call_tool(&self, request: ToolCallRequest) -> Result<Value, String> {
        let result = (|| {
            if request.name != "document_extract" {
                return Err(format!("Unknown tool: {}", request.name));
            }
            let root = std::env::var_os("allowed_dir")
                .or_else(|| std::env::var_os("ALLOWED_DIR"))
                .ok_or("Configure an absolute allowed_dir for rune-document first")?;
            let path = request.arguments["path"]
                .as_str()
                .ok_or("path must be a relative filename")?;
            operations::extract(Path::new(&root), path)
        })();
        Ok(match result {
            Ok(value) => rune_pdk::structured_tool_result(
                value.to_string(),
                value
                    .as_object()
                    .expect("extract returns an object")
                    .clone(),
            ),
            Err(error) => rune_pdk::tool_error(error),
        })
    }
}

fn main() -> io::Result<()> {
    rune_sidecar::run_stdio(Document)
}
