use rune_pdk::{RiskLevel, ToolDefinition, ToolEffect, ToolRules};
use serde_json::json;

pub fn tool_definitions() -> Vec<ToolDefinition> {
    vec![
        ToolDefinition::new("git_ops", "Inspect the owner-configured local Git repository.", json!({
            "type": "object", "required": ["operation"], "additionalProperties": false,
            "properties": {
                "operation": {"type":"string", "enum":["status","diff","diff_staged","log"], "description":"Read-only Git operation."}
            }
        })).with_rules(ToolRules::read_only_exec(["git"])),
        ToolDefinition {
            name: "git_status".to_string(),
            description: "Shows the working tree status using host git.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "repoPath": { "type": "string", "description": "Path to the repository (default: current directory or REPO_PATH)" }
                }
            }),
            rules: Some(ToolRules::read_only_exec(["git"])),
        },
        ToolDefinition {
            name: "git_diff_unstaged".to_string(),
            description: "Shows changes in the working tree not yet staged.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "repoPath": { "type": "string", "description": "Path to the repository" }
                }
            }),
            rules: Some(ToolRules::read_only_exec(["git"])),
        },
        ToolDefinition {
            name: "git_diff_staged".to_string(),
            description: "Shows changes that are staged for commit.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "repoPath": { "type": "string", "description": "Path to the repository" }
                }
            }),
            rules: Some(ToolRules::read_only_exec(["git"])),
        },
        ToolDefinition {
            name: "git_diff".to_string(),
            description: "Shows changes between branches or commits.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "repoPath": { "type": "string", "description": "Path to the repository" },
                    "target": { "type": "string", "description": "Target commit/branch (default: HEAD)" }
                }
            }),
            rules: Some(ToolRules::read_only_exec(["git"])),
        },
        ToolDefinition {
            name: "git_commit".to_string(),
            description: "Records changes to the repository with a commit message.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "repoPath": { "type": "string", "description": "Path to the repository" },
                    "message": { "type": "string", "description": "The commit message" }
                },
                "required": ["message"]
            }),
            rules: Some(ToolRules::exec(
                RiskLevel::Medium,
                vec![ToolEffect::Write],
                ["git"],
            )),
        },
        ToolDefinition {
            name: "git_add".to_string(),
            description: "Adds file contents to the staging area.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "repoPath": { "type": "string", "description": "Path to the repository" },
                    "files": { "type": "array", "items": { "type": "string" }, "description": "List of files to add (default: all)" }
                }
            }),
            rules: Some(ToolRules::exec(
                RiskLevel::Low,
                vec![ToolEffect::Write],
                ["git"],
            )),
        },
        ToolDefinition {
            name: "git_reset".to_string(),
            description: "Resets current HEAD to the specified state.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "repoPath": { "type": "string", "description": "Path to the repository" }
                }
            }),
            rules: Some(ToolRules::exec(
                RiskLevel::High,
                vec![ToolEffect::Write, ToolEffect::Delete],
                ["git"],
            )),
        },
        ToolDefinition {
            name: "git_log".to_string(),
            description: "Shows commit logs from the current branch.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "repoPath": { "type": "string", "description": "Path to the repository" },
                    "maxCount": { "type": "integer", "description": "Max number of commits to return (default: 10)" }
                }
            }),
            rules: Some(ToolRules::read_only_exec(["git"])),
        },
        ToolDefinition {
            name: "git_create_branch".to_string(),
            description: "Creates a new branch from current HEAD.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "repoPath": { "type": "string", "description": "Path to the repository" },
                    "branchName": { "type": "string", "description": "Name of the new branch" }
                },
                "required": ["branchName"]
            }),
            rules: Some(ToolRules::exec(
                RiskLevel::Low,
                vec![ToolEffect::Write],
                ["git"],
            )),
        },
        ToolDefinition {
            name: "git_checkout".to_string(),
            description: "Switches branches in the repository.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "repoPath": { "type": "string", "description": "Path to the repository" },
                    "branchName": { "type": "string", "description": "Branch to switch to" }
                },
                "required": ["branchName"]
            }),
            rules: Some(ToolRules::exec(
                RiskLevel::Medium,
                vec![ToolEffect::Write],
                ["git"],
            )),
        },
        ToolDefinition {
            name: "git_show".to_string(),
            description: "Shows commit metadata and patch details.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "repoPath": { "type": "string", "description": "Path to the repository" },
                    "revision": { "type": "string", "description": "Commit SHA or ref (default: HEAD)" }
                }
            }),
            rules: Some(ToolRules::read_only_exec(["git"])),
        },
        ToolDefinition {
            name: "git_init".to_string(),
            description: "Initializes a new empty Git repository.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "repoPath": { "type": "string", "description": "Directory path to initialize" }
                }
            }),
            rules: Some(ToolRules::exec(
                RiskLevel::Low,
                vec![ToolEffect::Write],
                ["git"],
            )),
        },
        ToolDefinition {
            name: "validate_commit_message".to_string(),
            description: "Validates a commit message against character length constraints and Conventional Commits formatting rules.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "message": {
                        "type": "string",
                        "description": "The full commit message (subject and optional body) to validate"
                    },
                    "maxSubjectLength": {
                        "type": "integer",
                        "description": "Maximum allowed character count for the subject line (default: 72)"
                    },
                    "conventional": {
                        "type": "boolean",
                        "description": "Whether to enforce Conventional Commits format (e.g. feat:, fix:) (default: false)"
                    }
                },
                "required": ["message"]
            }),
            rules: Some(ToolRules::read_only()),
        },
    ]
}

pub fn published_tool_definitions() -> serde_json::Value {
    json!(tool_definitions().into_iter().map(|tool| {
        if tool.name != "git_ops" {
            return serde_json::to_value(tool).expect("serialize tool");
        }
        serde_json::to_value(tool.with_output_schema(json!({
            "type": "object",
            "properties": {
                "operation":{"type":"string","description":"Requested inspection."},
                "entries":{"type":"array","description":"Status rows, commit records, or patch lines.", "items":{
                    "type":"object",
                    "properties":{
                        "text":{"type":"string","description":"Patch line, file path, or commit subject."},
                        "status":{"type":"string","description":"Two-character porcelain status for a file."},
                        "commit":{"type":"string","description":"Full commit hash for a log row."}
                    },
                    "required":["text"],"additionalProperties":false
                }},
                "truncated":{"type":"boolean","description":"The output limit was reached."}
            },
            "required":["operation","entries","truncated"], "additionalProperties":false
        }))).expect("serialize tool")
    }).collect::<Vec<_>>())
}
