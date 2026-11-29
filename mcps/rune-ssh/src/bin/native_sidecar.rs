#[cfg(not(target_arch = "wasm32"))]
use rune_pdk::{ToolCallRequest, ToolDefinition};
#[cfg(not(target_arch = "wasm32"))]
use rune_sidecar::{SidecarHandler, run_stdio};
#[cfg(not(target_arch = "wasm32"))]
use rune_ssh::{definitions, operations};
#[cfg(not(target_arch = "wasm32"))]
use serde_json::{Value, json};

#[cfg(not(target_arch = "wasm32"))]
struct SshHandler;

#[cfg(not(target_arch = "wasm32"))]
impl SidecarHandler for SshHandler {
    fn info(&self) -> Value {
        json!({
            "name": env!("CARGO_PKG_NAME"),
            "version": env!("CARGO_PKG_VERSION"),
            "description": option_env!("CARGO_PKG_DESCRIPTION")
        })
    }

    fn list_tools(&self) -> Vec<ToolDefinition> {
        definitions::tool_definitions()
    }

    fn published_tools(&self) -> Value {
        json!(definitions::published_tools())
    }

    fn call_tool(&self, req: ToolCallRequest) -> Result<Value, String> {
        Ok(match operations::execute_tool(req) {
            Ok(Value::Object(fields)) => {
                let text = serde_json::to_string(&fields).map_err(|error| error.to_string())?;
                rune_pdk::structured_tool_result(text, fields)
            }
            Ok(_) => unreachable!("all SSH tools return objects"),
            Err(error) => rune_pdk::tool_error(error),
        })
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn main() -> std::io::Result<()> {
    let args: Vec<String> = std::env::args().collect();

    if args.len() >= 3 && args[1] == "--exec" {
        let raw_payload = &args[2];
        let request: ToolCallRequest = match serde_json::from_str(raw_payload) {
            Ok(req) => req,
            Err(e) => {
                let err_resp =
                    json!({ "status": "error", "error": format!("Invalid JSON request: {}", e) });
                println!("{}", err_resp);
                return Ok(());
            }
        };

        match operations::execute_tool(request) {
            Ok(val) => println!("{}", serde_json::to_string(&val).unwrap()),
            Err(err) => {
                let err_resp = json!({ "status": "error", "error": err });
                println!("{}", err_resp);
            }
        }
        return Ok(());
    }

    run_stdio(SshHandler)
}

#[cfg(target_arch = "wasm32")]
fn main() {}
