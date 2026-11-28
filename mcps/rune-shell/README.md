# rune-shell

Opt-in local verification tools for Kit. The native plugin expects Docker Desktop
with Linux containers on Windows or the local Docker socket on Linux.
Run with an explicitly selected tool list and the intended project root.

| Tool | Arguments | Execution |
| --- | --- | --- |
| run_command | recipe of pytest, cargo_test, or bun_test | Run a fixed test command in the configured Linux image against a read-only project mount. |
| eval_python | code | Run a short Python script in a fresh container with no host mounts. |
| eval_js | code | Run a short Node.js script in a fresh container with no host mounts. |

Enable the plugin with RUNE_SHELL_ENABLED=true. Set RUNE_SHELL_PROJECT_ROOT to
an absolute trusted project directory for test recipes. Set the image IDs for
the tools you enable using the ID from docker image inspect. Images must be
preloaded and include GNU /usr/bin/timeout and the appropriate executable.

| Environment variable | Runtime |
| --- | --- |
| RUNE_SHELL_PYTEST_IMAGE | Python, pytest and project dependencies |
| RUNE_SHELL_CARGO_IMAGE | Cargo, Rust and offline dependencies |
| RUNE_SHELL_BUN_IMAGE | Bun and project dependencies |
| RUNE_SHELL_PYTHON_IMAGE | Python |
| RUNE_SHELL_JS_IMAGE | Node.js |

Test recipes cannot write to the checkout. Cargo directs its build outputs to
scratch space and pytest disables its project cache. Prepare images and workspace
fixtures ahead of time for projects with other write or dependency requirements.
Containers have no network and run as an unprivileged user. Each invocation
gets 20 seconds of container runtime, 1 GiB of memory and bounded scratch space.
The result captures 64 KiB per stream. Exit status 124 is reserved for timeout.
Use a trusted local Docker daemon and images. This tool runs test projects as
Linux workloads, even on Windows.

From the code-tools repository, set CARGO_HUSKY_DONT_INSTALL_HOOKS=true before
running these checks:

    cargo build --locked --release -p rune-shell
    cargo xtask test rune-shell
    cargo test --locked -p rune-shell -- --ignored

The last command exercises actual containers and requires all five image
settings plus a fixture directory with passing Python, Cargo and Bun tests.
Keep the fixture under `temp/fixtures/rune-shell` and resolve that relative
path to an absolute path when setting `RUNE_SHELL_PROJECT_ROOT`. For direct
test runs, set `TEMP`, `TMP` and `TMPDIR` to the absolute path of an existing
directory under `temp/tool-tests` so the runner's temporary files stay there.
For local development, serve the built rune-shell-native executable directly
with Kit and select only the desired tool names. Stop that instance to disable
the tools.
