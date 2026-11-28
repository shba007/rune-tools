use lopdf::{Document, LoadOptions, Object, content::Content};
use serde_json::{Value, json};

use super::operations::Budget;

const PAGE_LIMIT: usize = 20;
const OBJECT_STREAM_LIMIT: usize = 4 * 1024 * 1024;
const PAGE_STREAM_LIMIT: usize = 512 * 1024;
const POSITION_TOLERANCE: f32 = 2.0;

pub fn pages(bytes: &[u8]) -> Result<(Vec<Value>, bool), String> {
    let document = Document::load_mem_with_options(
        bytes,
        LoadOptions::with_max_decompressed_size(OBJECT_STREAM_LIMIT),
    )
    .map_err(pdf_error)?;
    if document.is_encrypted() {
        return Err("Use an unlocked copy of the PDF".into());
    }
    let pages = document.get_pages();
    let total = pages.len();
    let mut results = Vec::new();
    let mut budget = Budget::new();

    for (number, id) in pages.into_iter().take(PAGE_LIMIT) {
        let bytes = document
            .get_page_content_with_limit(id, PAGE_STREAM_LIMIT)
            .map_err(pdf_error)?;
        let content = Content::decode(&bytes).map_err(pdf_error)?;
        let fonts = document.get_page_fonts(id).map_err(pdf_error)?;
        let mut encodings = std::collections::BTreeMap::new();
        for (name, font) in fonts {
            if let Ok(encoding) = font.get_font_encoding_with_limit(&document, PAGE_STREAM_LIMIT) {
                encodings.insert(name, encoding);
            }
        }

        let (mut x, mut y, mut leading) = (0.0, 0.0, 0.0);
        let mut font = None;
        let mut runs: Vec<Run> = Vec::new();
        let mut separate = true;
        for operation in &content.operations {
            let args = &operation.operands;
            match operation.operator.as_str() {
                "BT" => {
                    x = 0.0;
                    y = 0.0;
                    separate = true;
                }
                "Tm" => {
                    if let Some((left, top)) = position(args, 4) {
                        (x, y) = (left, top);
                        separate = true;
                    }
                }
                "Td" | "TD" => {
                    if let Some((dx, dy)) = position(args, 0) {
                        x += dx;
                        y += dy;
                        if operation.operator == "TD" {
                            leading = -dy;
                        }
                        separate = true;
                    }
                }
                "TL" => {
                    if let Some(value) = args.first().and_then(|value| value.as_float().ok()) {
                        leading = value;
                    }
                }
                "Tf" => font = args.first().and_then(|value| value.as_name().ok()),
                "T*" => {
                    y -= leading;
                    separate = true;
                }
                "Tj" | "TJ" | "'" | "\"" => {
                    if matches!(operation.operator.as_str(), "'" | "\"") {
                        y -= leading;
                        separate = true;
                    }
                    let Some(encoding) = font.and_then(|name| encodings.get(name)) else {
                        continue;
                    };
                    let Some(value) = args.last() else {
                        continue;
                    };
                    let parts = match value {
                        Object::Array(parts) => parts.as_slice(),
                        value => std::slice::from_ref(value),
                    };
                    let text: String = parts
                        .iter()
                        .filter_map(|part| {
                            Document::decode_text(encoding, part.as_str().ok()?).ok()
                        })
                        .collect();
                    if text.is_empty() || !x.is_finite() || !y.is_finite() {
                        continue;
                    }
                    if separate {
                        runs.push(Run { x, y, text });
                        separate = false;
                    } else if let Some(run) = runs.last_mut() {
                        run.text.push_str(&text);
                    }
                }
                _ => {}
            }
        }

        let has_text = runs.iter().any(|run| !run.text.trim().is_empty());
        let tables = tables(runs);
        let status = if !has_text {
            "ocr_required"
        } else if tables.is_empty() {
            "no_table"
        } else {
            "extracted"
        };
        let page = json!({"page":number,"status":status,"tables":tables});
        if !budget.accept(&page) {
            break;
        }
        results.push(page);
    }
    let truncated = results.len() < total;
    Ok((results, truncated))
}

fn position(args: &[Object], index: usize) -> Option<(f32, f32)> {
    Some((
        args.get(index)?.as_float().ok()?,
        args.get(index + 1)?.as_float().ok()?,
    ))
}

fn pdf_error(error: lopdf::Error) -> String {
    format!("Cannot extract PDF: {error}. Try an unlocked, smaller PDF with a text layer")
}

struct Run {
    x: f32,
    y: f32,
    text: String,
}

fn tables(mut runs: Vec<Run>) -> Vec<Vec<Vec<String>>> {
    runs.retain(|run| !run.text.trim().is_empty());
    runs.sort_by(|a, b| b.y.total_cmp(&a.y).then_with(|| a.x.total_cmp(&b.x)));
    let mut rows: Vec<Vec<Run>> = Vec::new();
    for run in runs {
        match rows.last_mut() {
            Some(row) if (row[0].y - run.y).abs() <= POSITION_TOLERANCE => row.push(run),
            _ => rows.push(vec![run]),
        }
    }

    let mut tables = Vec::new();
    let mut columns: Vec<f32> = Vec::new();
    let mut table = Vec::new();
    for mut row in rows {
        row.sort_by(|a, b| a.x.total_cmp(&b.x));
        let aligned = row.len() == columns.len()
            && row
                .iter()
                .zip(&columns)
                .all(|(run, column)| (run.x - column).abs() <= POSITION_TOLERANCE);
        if !aligned {
            if table.len() >= 2 {
                tables.push(std::mem::take(&mut table));
            }
            table.clear();
            columns = row.iter().map(|run| run.x).collect();
        }
        if row.len() >= 2 {
            table.push(
                row.into_iter()
                    .map(|run| run.text.trim().to_owned())
                    .collect(),
            );
        }
    }
    if table.len() >= 2 {
        tables.push(table);
    }
    tables
}

#[cfg(test)]
mod tests {
    use super::*;
    use lopdf::{Stream, content::Operation, dictionary};

    fn fixture() -> Vec<u8> {
        let mut doc = Document::with_version("1.5");
        let catalog_pages = doc.new_object_id();
        let font = doc.add_object(dictionary! {
            "Type" => "Font",
            "Subtype" => "Type1",
            "BaseFont" => "Helvetica",
            "Encoding" => "WinAnsiEncoding"
        });
        let resources = doc.add_object(dictionary! { "Font" => dictionary! { "F1" => font } });
        let mut ops = vec![
            Operation::new("BT", vec![]),
            Operation::new("Tf", vec!["F1".into(), 12.into()]),
        ];
        for (x, y, text) in [
            (50, 500, "Item"),
            (200, 500, "Total"),
            (50, 485, "Widget"),
            (200, 485, "42.50"),
        ] {
            ops.push(Operation::new(
                "Tm",
                vec![1.into(), 0.into(), 0.into(), 1.into(), x.into(), y.into()],
            ));
            ops.push(Operation::new("Tj", vec![Object::string_literal(text)]));
        }
        ops.push(Operation::new("ET", vec![]));
        let content = doc.add_object(Stream::new(
            dictionary! {},
            Content { operations: ops }.encode().unwrap(),
        ));
        let image = doc.add_object(Stream::new(
            dictionary! {
                "Type" => "XObject", "Subtype" => "Image", "Width" => 1, "Height" => 1,
                "ColorSpace" => "DeviceGray", "BitsPerComponent" => 8
            },
            vec![0],
        ));
        let image_resources =
            doc.add_object(dictionary! { "XObject" => dictionary! { "Scan" => image } });
        let image_content = doc.add_object(Stream::new(
            dictionary! {},
            b"q 100 0 0 100 0 0 cm /Scan Do Q".to_vec(),
        ));
        let page = |contents, resources| {
            dictionary! {
                "Type" => "Page", "Parent" => catalog_pages, "Contents" => contents, "Resources" => resources
            }
        };
        let text_page = doc.add_object(page(content, resources));
        let scan_page = doc.add_object(page(image_content, image_resources));
        doc.objects.insert(
            catalog_pages,
            dictionary! {
                "Type" => "Pages", "Kids" => vec![text_page.into(), scan_page.into()], "Count" => 2,
                "MediaBox" => vec![0.into(),0.into(),612.into(),792.into()]
            }
            .into(),
        );
        let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => catalog_pages });
        doc.trailer.set("Root", catalog);
        let mut bytes = Vec::new();
        doc.save_to(&mut bytes).unwrap();
        bytes
    }

    #[test]
    fn extracts_positioned_invoice_and_reports_image_only_page() {
        let (result, truncated) = pages(&fixture()).unwrap();
        assert!(!truncated);
        assert_eq!(
            result,
            vec![
                json!({"page":1,"status":"extracted","tables":[[["Item","Total"],["Widget","42.50"]]]}),
                json!({"page":2,"status":"ocr_required","tables":[]}),
            ]
        );
    }
}
