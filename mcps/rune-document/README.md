# rune-document

`document_extract` reads a relative path inside the absolute directory set by
`allowed_dir` (or `ALLOWED_DIR`). It accepts regular files up to 4 MiB.

- CSV returns the header and rows as strings, including quoted delimiters and
  multiline fields.
- JSON returns the parsed value with its JSON types.
- PDF returns aligned text tables by source page number. It detects tables
  with at least two consecutive rows of consistently positioned text columns.
  Other layouts can return `no_table`. Pages without extractable text return
  `ocr_required`. Run OCR on a scanned document before extracting its tables.

PDF extraction processes up to 20 pages and a decoded content limit of 512 KiB
per page. The tool bounds output to roughly 1 MiB of serialized data and at most
1,000 complete entries, counting the CSV header as one entry. When a list
exceeds the limit, the result contains a prefix of complete entries and sets
`truncated`. Oversized JSON objects can be split into smaller documents.
