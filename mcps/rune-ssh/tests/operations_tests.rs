use rune_pdk::ToolCallRequest;
use rune_ssh::operations::execute_tool;
use serde_json::{Value, json};

fn error(name: &str, arguments: Value) -> String {
    execute_tool(ToolCallRequest {
        name: name.into(),
        arguments,
    })
    .unwrap_err()
}

#[test]
fn rejects_model_selected_hosts_and_credentials() {
    for key in ["host", "username", "privateKeyPath"] {
        assert!(
            error(
                "ssh_run_command",
                json!({"profile":"fixture","command":"status",(key):"override"})
            )
            .contains("unknown field")
        );
    }
}

#[test]
fn rejects_raw_command_and_path_traversal_before_connecting() {
    assert!(
        error(
            "ssh_run_command",
            json!({"profile":"fixture","command":"echo status"})
        )
        .contains("configured alias")
    );
    assert!(
        error(
            "sftp_download",
            json!({"profile":"fixture","remotePath":"sub/../../outside","localPath":"fixture.txt"})
        )
        .contains("traversal")
    );
    assert!(
        error(
            "sftp_upload",
            json!({"profile":"fixture","remotePath":"fixture.txt","localPath":"C:/outside"})
        )
        .contains("traversal")
    );
}

#[test]
fn rejects_invalid_preview_type() {
    assert!(error("sftp_upload", json!({"profile":"fixture","remotePath":"fixture.txt","localPath":"fixture.txt","dryRun":"true"}))
        .contains("Invalid SSH tool arguments"));
}
