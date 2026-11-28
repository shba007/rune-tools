# Research tools in Kit

`rune-fetch__http_fetch` fetches one HTTP GET response. It reports the source
URL and HTTP status and returns Markdown or parsed JSON. A JSON object with a
string `next` field provides the next page URL. The tool also uses HTTP Link
pagination and reports Content-Type when the host forwards response headers.
The current Kit WASM host does not forward those headers. HTTP error statuses
are returned as data. The response body limit is 256 KiB. The existing
`rune-fetch__fetch` tool still accepts its original arguments.

See the [SQLite plugin](../mcps/rune-sqlite/README.md) for local database setup.
A small benchmark can first call `PRAGMA table_info(products)` and then generate
a SELECT to answer a question about the prices. Keep local database fixtures,
logs and scratch space under the ignored `temp/` directory.

## Live web search

Use the official Brave Search MCP server in HTTP mode. It exposes
`brave_web_search` with each hit's title, description snippet, and URL.
Configure `BRAVE_API_KEY` in the environment that launches Brave. From
the code-tools checkout, the following starts only the web-search tool on
loopback:

```powershell
npm install --prefix temp/brave-mcp --ignore-scripts @brave/brave-search-mcp-server@2.2.0
node temp/brave-mcp/node_modules/@brave/brave-search-mcp-server/dist/index.js --transport http --host 127.0.0.1 --port 47731 --enabled-tools brave_web_search
```

With Brave running, register it from the code-kit checkout and restart serving:

```powershell
cargo run -- remote add brave http://127.0.0.1:47731/mcp --protocol 2025-11-25
cargo run -- serve
```

Keep the Brave server on loopback. Its local HTTP endpoint does not require
client authentication. A search benchmark should call
`brave__brave_web_search`, fetch one returned URL with
`rune-fetch__http_fetch`, and cite the fetched URL in its answer.
