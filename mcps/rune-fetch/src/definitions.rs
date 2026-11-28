use rune_pdk::{
    PromptDefinition, ResourceDefinition, ToolDefinition, ToolDefinitionWithOutputSchema, ToolRules,
};
use serde_json::json;

pub fn tool_definitions() -> Vec<ToolDefinition> {
    vec![ToolDefinition::new("http_fetch", "Fetch one HTTP page as Markdown or JSON, with status and a next-page URL when available.", json!({
        "type":"object","required":["url"],"additionalProperties":false,
        "properties":{"url":{"type":"string","description":"HTTP or HTTPS URL to fetch."}}
    })).with_rules(ToolRules::read_only_network(["*"])), ToolDefinition {
        name: "fetch".to_string(),
        description:
            "Fetches a URL from the internet and extracts its contents as markdown (or raw text)."
                .to_string(),
        input_schema: json!({
            "type": "object",
            "properties": {
                "url": {
                    "type": "string",
                    "description": "The full HTTP/HTTPS URL to fetch (e.g. 'https://example.com')"
                },
                "maxLength": {
                    "type": "integer",
                    "minimum": 1,
                    "description": "Maximum number of characters to return (default: 50000)"
                },
                "startIndex": {
                    "type": "integer",
                    "minimum": 0,
                    "description": "Start character index for pagination (default: 0)"
                },
                "raw": {
                    "type": "boolean",
                    "description": "Return raw HTML/content instead of converting to Markdown (default: false)"
                },
                "paginate": {
                    "type": "boolean",
                    "description": "Enable cursor pagination with next_start_index (default: false)"
                }
            },
            "required": ["url"]
        }),
        rules: Some(ToolRules::read_only_network(["*"])),
    }]
}

pub fn published_tool_definitions() -> Vec<ToolDefinitionWithOutputSchema> {
    tool_definitions().into_iter().map(|definition| {
        let output_schema = (definition.name == "http_fetch").then(|| json!({
            "type":"object",
            "properties": {
                "url":{"type":"string","description":"Requested source URL."},
                "status":{"type":"integer","description":"HTTP response status, including non-success statuses."},
                "contentType":{"type":["string","null"],"description":"Content-Type when supplied by the host."},
                "format":{"type":"string","enum":["markdown","json"],"description":"Format of the content field."},
                "content":{"description":"Parsed JSON or Markdown text."},
                "nextUrl":{"type":["string","null"],"description":"Next HTTP page URL when supplied."}
            },
            "required":["url","status","contentType","format","content","nextUrl"],"additionalProperties":false
        }));
        ToolDefinitionWithOutputSchema { definition, output_schema }
    }).collect()
}

pub fn resource_definitions() -> Vec<ResourceDefinition> {
    vec![ResourceDefinition {
        uri: "rune://fetch/help".to_string(),
        name: "Fetch Documentation".to_string(),
        description:
            "Overview and guidelines for URL fetching, Markdown conversion, and pagination."
                .to_string(),
        mime_type: Some("text/markdown".to_string()),
    }]
}

pub fn prompt_definitions() -> Vec<PromptDefinition> {
    vec![
        PromptDefinition {
            name: "fetch_and_summarize".to_string(),
            description: "Fetches a web page and produces a structured summary of its contents."
                .to_string(),
            arguments: json!([
                {
                    "name": "url",
                    "description": "The HTTP or HTTPS URL to fetch and summarize",
                    "required": true
                }
            ]),
        },
        PromptDefinition {
            name: "fetch_and_extract_markdown".to_string(),
            description:
                "Fetches a URL and formats the page contents as clean, structured Markdown."
                    .to_string(),
            arguments: json!([
                {
                    "name": "url",
                    "description": "The HTTP or HTTPS URL to extract",
                    "required": true
                }
            ]),
        },
    ]
}
