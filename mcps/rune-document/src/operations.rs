use cap_std::{ambient_authority, fs::Dir};
use serde_json::{Value, json};
use std::{
    io::Read,
    path::{Component, Path},
};

const INPUT_LIMIT: usize = 4 * 1024 * 1024;
// The JSON occurs twice in the Kit envelope, with another escaping pass for text.
const DATA_LIMIT: usize = 1024 * 1024;
const ITEM_LIMIT: usize = 1000;

pub fn extract(root: &Path, path: &str) -> Result<Value, String> {
    if !root.is_absolute() {
        return Err("allowed_dir must be absolute".into());
    }
    let relative = Path::new(path);
    if path.is_empty()
        || path.len() > 4096
        || path.contains(':')
        || relative
            .components()
            .any(|part| !matches!(part, Component::Normal(_)))
    {
        return Err(
            "Use a file path relative to allowed_dir without traversal or a drive prefix".into(),
        );
    }
    let extension = relative
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if !matches!(extension.as_str(), "csv" | "json" | "pdf") {
        return Err("Choose a .csv, .json, or .pdf document".into());
    }
    let dir = Dir::open_ambient_dir(root, ambient_authority())
        .map_err(|error| format!("Cannot open allowed_dir: {error}"))?;
    let metadata = dir
        .metadata(relative)
        .map_err(|error| format!("Cannot read document: {error}"))?;
    if !metadata.is_file() || metadata.len() > INPUT_LIMIT as u64 {
        return Err("Choose a regular document of at most 4 MiB inside allowed_dir".into());
    }
    let mut bytes = Vec::new();
    dir.open(relative)
        .map_err(|error| format!("Cannot open document: {error}"))?
        .take((INPUT_LIMIT + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("Cannot read document: {error}"))?;
    if bytes.len() > INPUT_LIMIT {
        return Err("Document exceeds 4 MiB. Split the document into smaller files".into());
    }
    let (data, truncated) = match extension.as_str() {
        "csv" => csv(&bytes)?,
        "json" => json_document(&bytes)?,
        "pdf" => {
            let (pages, truncated) = super::pdf::pages(&bytes)?;
            (json!({"pages": pages}), truncated)
        }
        _ => unreachable!(),
    };
    Ok(json!({"source":path,"format":extension,"data":data,"truncated":truncated}))
}

fn csv(bytes: &[u8]) -> Result<(Value, bool), String> {
    let mut reader = csv::Reader::from_reader(bytes);
    let headers = reader.headers().map_err(csv_error)?;
    if headers.is_empty() {
        return Err("CSV requires a header row".into());
    }
    let headers = json!(headers.iter().collect::<Vec<_>>());
    let mut budget = Budget::new();
    if !budget.accept(&headers) {
        return Err(
            "CSV headers exceed the output limit. Use fewer or shorter column names".into(),
        );
    }
    let mut rows = Vec::new();
    let mut truncated = false;
    for record in reader.records() {
        let record = record.map_err(csv_error)?;
        if !truncated {
            let row = json!(record.iter().collect::<Vec<_>>());
            truncated = !budget.accept(&row);
            if !truncated {
                rows.push(row);
            }
        }
    }
    Ok((json!({"headers":headers,"rows":rows}), truncated))
}

fn csv_error(error: csv::Error) -> String {
    format!("Invalid CSV: {error}. Use UTF-8 and the same number of columns in every row")
}

fn json_document(bytes: &[u8]) -> Result<(Value, bool), String> {
    let value: Value =
        serde_json::from_slice(bytes).map_err(|error| format!("Invalid JSON: {error}"))?;
    let mut budget = Budget::new();
    let Value::Array(items) = value else {
        if budget.accept(&value) {
            return Ok((value, false));
        }
        return Err("JSON exceeds the output limit. Split it into smaller documents".into());
    };
    let total = items.len();
    let shown = items
        .into_iter()
        .take_while(|item| budget.accept(item))
        .collect::<Vec<_>>();
    let truncated = shown.len() < total;
    Ok((Value::Array(shown), truncated))
}

pub(super) struct Budget {
    remaining_items: usize,
    remaining_bytes: usize,
}

impl Budget {
    pub(super) fn new() -> Self {
        Self {
            remaining_items: ITEM_LIMIT,
            remaining_bytes: DATA_LIMIT,
        }
    }

    pub(super) fn accept(&mut self, value: &Value) -> bool {
        let size = value.to_string().len() + 1;
        if size > self.remaining_bytes || self.remaining_items == 0 {
            return false;
        }
        self.remaining_bytes -= size;
        self.remaining_items -= 1;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scoped_csv_and_json() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        std::fs::write(
            root.join("invoice.csv"),
            "Item,Amount\r\n\"a,b\",42\r\n\"a\nline\",0\r\n",
        )
        .unwrap();
        std::fs::write(
            root.join("typed.json"),
            r#"{"flag":true,"cost":3.25,"items":[null,"3"]}"#,
        )
        .unwrap();
        assert_eq!(
            extract(root, "invoice.csv").unwrap()["data"]["rows"],
            json!([["a,b", "42"], ["a\nline", "0"]])
        );
        assert_eq!(
            extract(root, "typed.json").unwrap()["data"],
            json!({"flag":true,"cost":3.25,"items":[null,"3"]})
        );
        assert!(extract(root, "../outside.csv").is_err());
        assert!(extract(root, root.join("invoice.csv").to_str().unwrap()).is_err());
        std::fs::write(root.join("invoice.csv"), "Item,Amount\nshort\n").unwrap();
        assert!(
            extract(root, "invoice.csv")
                .unwrap_err()
                .contains("Invalid CSV")
        );
        std::fs::write(root.join("typed.json"), "[").unwrap();
        assert!(
            extract(root, "typed.json")
                .unwrap_err()
                .contains("Invalid JSON")
        );
    }

    #[test]
    fn preserves_complete_items_when_bounding_json() {
        let items = vec![json!({"name":"test"}); ITEM_LIMIT + 1];
        let (shown, truncated) = json_document(&serde_json::to_vec(&items).unwrap()).unwrap();
        assert!(truncated);
        assert_eq!(shown, json!(&items[..ITEM_LIMIT]));
    }
}
