use rune_pdk::{RiskLevel, ToolDefinition, ToolDefinitionWithOutputSchema, ToolEffect, ToolRules};
use serde_json::{Value, json};

fn object(properties: Value, required: &[&str]) -> Value {
    json!({"type":"object","properties":properties,"required":required,"additionalProperties":false})
}

fn text(description: &str) -> Value {
    json!({"type":"string","description":description})
}

fn boolean(description: &str) -> Value {
    json!({"type":"boolean","description":description})
}

fn tool(
    name: &str,
    description: &str,
    mut properties: Value,
    required: &[&str],
    rules: ToolRules,
) -> ToolDefinition {
    properties["profile"] = json!({"type":"string","minLength":1,"maxLength":64,"description":"Operator-configured SSH profile name."});
    let required = [&["profile"][..], required].concat();
    ToolDefinition::new(name, description, object(properties, &required)).with_rules(rules)
}

pub fn tool_definitions() -> Vec<ToolDefinition> {
    let transfer_args = json!({
        "localPath":text("File path relative to the configured local root. Use forward slashes."),
        "remotePath":text("File path relative to the configured remote root. Use forward slashes."),
        "dryRun":boolean("Check the paths and return a transfer preview without writing files. Defaults to false.")
    });
    let remote_path =
        json!({"remotePath":text("Path relative to the remote root. Use . for the root.")});
    let transfers = || {
        ToolRules::new(
            false,
            RiskLevel::Medium,
            vec![ToolEffect::Read, ToolEffect::Write, ToolEffect::Network],
        )
    };
    let inspection = || {
        ToolRules::new(
            false,
            RiskLevel::Low,
            vec![ToolEffect::Read, ToolEffect::Network],
        )
    };
    vec![
        tool(
            "ssh_run_command",
            "Run a named command defined in the selected SSH profile. Returns stdout, stderr, and exit status.",
            json!({"command":text("Configured command alias.")}),
            &["command"],
            ToolRules::new(
                false,
                RiskLevel::High,
                vec![ToolEffect::Exec, ToolEffect::Write, ToolEffect::Network],
            ),
        ),
        tool(
            "sftp_list",
            "List entries in a directory on the configured SFTP server.",
            remote_path.clone(),
            &["remotePath"],
            inspection(),
        ),
        tool(
            "sftp_stat",
            "Inspect the type, size, and timestamp of a path on the configured SFTP server.",
            remote_path,
            &["remotePath"],
            inspection(),
        ),
        tool(
            "sftp_upload",
            "Transfer a local file to the configured SFTP server with an optional dry run.",
            transfer_args.clone(),
            &["localPath", "remotePath"],
            transfers(),
        ),
        tool(
            "sftp_download",
            "Transfer a file from the configured SFTP server to the local transfer directory with an optional dry run.",
            transfer_args,
            &["localPath", "remotePath"],
            transfers(),
        ),
    ]
}

fn output_schema(name: &str) -> Value {
    let entry = object(
        json!({
            "name":text("File or directory name."),
            "kind":{"type":"string","enum":["file","directory","symlink","other"],"description":"Type reported by the server."},
            "bytes":{"type":["integer","null"],"minimum":0,"description":"Size in bytes when the server reports it."},
            "modifiedUnixSeconds":{"type":["integer","null"],"description":"Last modification in Unix seconds when available."}
        }),
        &["name", "kind", "bytes", "modifiedUnixSeconds"],
    );
    match name {
        "ssh_run_command" => object(
            json!({
                "stdout":text("Captured standard output."),
                "stderr":text("Captured standard error."),
                "exitCode":{"type":["integer","null"],"description":"Remote exit code, or null if the deadline elapsed."},
                "timedOut":boolean("The command exceeded the time limit."),
                "truncated":boolean("One or both output streams exceeded the capture limit.")
            }),
            &["stdout", "stderr", "exitCode", "timedOut", "truncated"],
        ),
        "sftp_list" => object(
            json!({
                "path":text("Requested directory path relative to the remote root."),
                "entries":{"type":"array","items":entry,"description":"Directory entries in server order."},
                "truncated":boolean("More entries exist than were returned.")
            }),
            &["path", "entries", "truncated"],
        ),
        "sftp_stat" => object(
            json!({
                "path":text("Requested path relative to the remote root."),
                "entry":entry
            }),
            &["path", "entry"],
        ),
        _ => object(
            json!({
                "localPath":text("Path relative to the configured local root."),
                "remotePath":text("Path relative to the configured remote root."),
                "bytes":{"type":"integer","minimum":0,"description":"Number of bytes to transfer or transferred."},
                "dryRun":boolean("The result describes a preview without file writes."),
                "warning":{"type":["string","null"],"description":"Cleanup warning, if any."}
            }),
            &["localPath", "remotePath", "bytes", "dryRun", "warning"],
        ),
    }
}

pub fn published_tools() -> Vec<ToolDefinitionWithOutputSchema> {
    tool_definitions()
        .into_iter()
        .map(|definition| ToolDefinitionWithOutputSchema {
            output_schema: Some(output_schema(&definition.name)),
            definition,
        })
        .collect()
}
