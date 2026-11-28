use serde_json::{Value, json};
use url::Url;

const MAX_BODY: usize = 256 * 1024;

pub(crate) struct Response {
    pub status: u16,
    pub body: Vec<u8>,
    pub content_type: Option<String>,
    pub link: Option<String>,
}

fn safe_url(url: &Url) -> bool {
    matches!(url.scheme(), "http" | "https")
        && url.host().is_some()
        && url.username().is_empty()
        && url.password().is_none()
}

pub(crate) fn fetch(
    args: &Value,
    get: impl FnOnce(&str) -> Result<Response, String>,
) -> Result<Value, String> {
    let raw = args["url"].as_str().ok_or("url must be a string")?;
    let url = Url::parse(raw.trim()).map_err(|_| "Invalid HTTP or HTTPS URL")?;
    if !safe_url(&url) {
        return Err("Expected an HTTP or HTTPS URL without credentials".into());
    }
    let response = get(url.as_str())?;
    if response.body.len() > MAX_BODY {
        return Err("HTTP response exceeds the 256 KiB body limit; request a smaller page".into());
    }
    let text = String::from_utf8_lossy(&response.body);
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    let parsed = serde_json::from_str::<Value>(text).ok();
    let header_next = response.link.as_deref().and_then(next_link);
    let body_next = parsed
        .as_ref()
        .and_then(|json| json.get("next"))
        .and_then(Value::as_str);
    let next = header_next
        .into_iter()
        .chain(body_next)
        .find_map(|candidate| url.join(candidate).ok().filter(safe_url));
    let (format, content) = if let Some(parsed) = parsed {
        ("json", parsed)
    } else if crate::operations::is_html(text) {
        ("markdown", json!(crate::operations::html_to_markdown(text)))
    } else {
        ("markdown", json!(text))
    };
    Ok(
        json!({"url":url.as_str(),"status":response.status,"contentType":response.content_type,
        "format":format,"content":content,"nextUrl":next.map(|url|url.to_string())}),
    )
}

fn next_link(header: &str) -> Option<&str> {
    // Keep commas inside the angle brackets as part of the target URL.
    let mut links = header;
    while let Some(target) = links.trim_start().strip_prefix('<') {
        let (url, tail) = target.split_once('>')?;
        let (params, rest) = tail.split_once(',').unwrap_or((tail, ""));
        if params
            .split(';')
            .filter_map(|param| param.split_once('='))
            .any(|(name, value)| {
                name.trim().eq_ignore_ascii_case("rel")
                    && value
                        .trim()
                        .trim_matches('"')
                        .split_whitespace()
                        .any(|rel| rel.eq_ignore_ascii_case("next"))
            })
        {
            return Some(url);
        }
        links = rest;
    }
    None
}

#[cfg(any(test, target_arch = "wasm32"))]
pub(crate) fn result(response: Result<Value, String>) -> Value {
    match response {
        Ok(value) => {
            // HTTP statuses describe the upstream response; only transport and
            // parsing failures are MCP errors.
            let text = value.to_string();
            rune_pdk::structured_tool_result(text, value.as_object().unwrap().clone())
        }
        Err(error) => rune_pdk::tool_error(error),
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn native_response(url: &str) -> Result<Response, String> {
    use std::io::Read;
    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .build()
        .map_err(|e| e.to_string())?;
    let response = client
        .get(url)
        .send()
        .map_err(|e| e.without_url().to_string())?;
    let header = |name| {
        response
            .headers()
            .get(name)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned)
    };
    let (status, content_type, link) = (
        response.status().as_u16(),
        header("content-type"),
        header("link"),
    );
    let mut body = Vec::new();
    response
        .take((MAX_BODY + 1) as u64)
        .read_to_end(&mut body)
        .map_err(|e| e.to_string())?;
    Ok(Response {
        status,
        body,
        content_type,
        link,
    })
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn native_response(_: &str) -> Result<Response, String> {
    Err("HTTP fetching in WASM is supplied by the host".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fetches_pages_and_reports_upstream_status() {
        let first = fetch(&json!({"url":"https://example.test/v1/items"}), |_| {
            Ok(Response {
                status: 200,
                body: br#"{"items":[1],"next":"?page=2"}"#.to_vec(),
                content_type: Some("application/json".into()),
                link: None,
            })
        })
        .unwrap();
        assert_eq!(first["nextUrl"], "https://example.test/v1/items?page=2");
        assert_eq!(first["content"]["items"], json!([1]));
        let second = fetch(&json!({"url":first["nextUrl"]}), |url| {
            assert!(url.ends_with("?page=2"));
            Ok(Response {
                status: 404,
                body: b"<html><h1>Missing</h1></html>".to_vec(),
                content_type: None,
                link: None,
            })
        });
        let output = result(second);
        assert_eq!(output["isError"], false);
        assert_eq!(output["structuredContent"]["status"], 404);
        assert!(
            output["structuredContent"]["content"]
                .as_str()
                .unwrap()
                .contains("# Missing")
        );
    }

    #[test]
    fn link_headers_and_invalid_requests() {
        assert_eq!(
            next_link(r#"<a>; rel="previous", <items?x=a,b>; rel="next""#),
            Some("items?x=a,b")
        );
        assert!(
            fetch(&json!({"url":"file:///example"}), |_| panic!(
                "unexpected request"
            ))
            .is_err()
        );
        assert!(
            fetch(
                &json!({"url":"https://user:pass@example.test"}),
                |_| panic!("unexpected request")
            )
            .is_err()
        );
        let err = result(fetch(&json!({"url":"https://example.test"}), |_| {
            Err("offline".into())
        }));
        assert_eq!(err["isError"], true);
    }
}
