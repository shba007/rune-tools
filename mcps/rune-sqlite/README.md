# rune-sqlite

This native Kit plugin exposes `sqlite_query` for one operator-configured
database. Set `RUNE_SQLITE_DATABASE` to the absolute path of an existing file
before starting Kit. The model supplies SQL, while the operator selects the
database.

Inspect columns with `PRAGMA table_info(products)`, then run a query such as
`SELECT name, price FROM products ORDER BY name`. Results include column names,
rows, the number returned, and whether the result was truncated. BLOB values
are represented by their byte lengths. Each call is limited to 100 rows and a
128 KiB result budget, with a two-second SQLite execution deadline. The
connection opens read-only and rejects writes, attachment of other databases,
and changes to database settings.

From the code-tools root, run `cargo xtask test rune-sqlite` and build
`rune-sqlite-native` with `cargo build --locked -p rune-sqlite`. For a Windows
local install, copy the executable to `rune-sqlite.exe` alongside
`plugin.toml` in an ignored staging directory, then pass that executable path
to Kit's `install` command. Keep fixture databases under `temp/`.
