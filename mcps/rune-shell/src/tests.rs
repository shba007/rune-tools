use super::*;

fn request(name: &str, arguments: Value) -> ToolCallRequest {
    ToolCallRequest {
        name: name.into(),
        arguments,
    }
}

#[test]
fn recipes_are_fixed_and_only_test_recipes_mount_the_project() {
    let root = tempfile::tempdir().unwrap();
    let image = format!("sha256:{}", "a".repeat(64));
    for (name, arguments, expected) in [
        (
            "run_command",
            json!({"recipe":"pytest"}),
            vec!["python", "-m", "pytest", "-p", "no:cacheprovider"],
        ),
        (
            "run_command",
            json!({"recipe":"cargo_test"}),
            vec![
                "cargo",
                "test",
                "--locked",
                "--offline",
                "--target-dir",
                "/build/target",
            ],
        ),
        (
            "run_command",
            json!({"recipe":"bun_test"}),
            vec!["bun", "test"],
        ),
        (
            "eval_python",
            json!({"code":"print(6 * 7)"}),
            vec!["python", "-I", "-B", "-c", "print(6 * 7)"],
        ),
        (
            "eval_js",
            json!({"code":"console.log(6 * 7)"}),
            vec!["node", "-e", "console.log(6 * 7)"],
        ),
    ] {
        let recipe = recipe(&request(name, arguments)).unwrap();
        let args = container_args(&recipe, &image, "fixture", Some(root.path())).unwrap();
        assert!(args.ends_with(&expected.into_iter().map(str::to_owned).collect::<Vec<_>>()));
        for flag in [
            "--network=none",
            "--cap-drop=ALL",
            "--read-only",
            "--pull=never",
            "--user=65534:65534",
            "--entrypoint=/usr/bin/timeout",
        ] {
            assert!(args.iter().any(|arg| arg == flag));
        }
        assert_eq!(
            args.iter().any(|arg| arg == "--mount"),
            name == "run_command"
        );
        assert!(container_args(&recipe, "latest", "fixture", Some(root.path())).is_err());
    }
    assert!(recipe(&request("run_command", json!({"recipe":"sh"}))).is_err());
    assert!(recipe(&request("eval_js", json!({"code":"a".repeat(17000)}))).is_err());
}

#[test]
fn native_tool_discovery_publishes_structured_results() {
    let tools = Shell.published_tools();
    assert_eq!(tools.as_array().unwrap().len(), 3);
    for tool in tools.as_array().unwrap() {
        jsonschema::options()
            .offline()
            .build(&tool["outputSchema"])
            .unwrap();
    }
}

#[test]
fn captures_separate_streams_status_and_truncation() {
    let mut process = if cfg!(windows) {
        let mut process = Command::new("cmd.exe");
        process.args(["/D", "/C", "(echo out) & (echo err 1>&2) & exit /b 7"]);
        process
    } else {
        let mut process = Command::new("/bin/sh");
        process.args(["-c", "printf out; printf err >&2; exit 7"]);
        process
    };
    let result = capture(&mut process, Duration::from_secs(3)).unwrap();
    assert_eq!(result["stdout"].as_str().unwrap().trim(), "out");
    assert_eq!(result["stderr"].as_str().unwrap().trim(), "err");
    assert_eq!(result["exitCode"], 7);
    assert_eq!(result["timedOut"], false);
    jsonschema::validator_for(&schema())
        .unwrap()
        .validate(&result)
        .unwrap();
    let (data, truncated) = read_output(vec![b'x'; OUTPUT_LIMIT + 1].as_slice()).unwrap();
    assert_eq!(data.len(), OUTPUT_LIMIT);
    assert!(truncated);
}

#[test]
fn capture_stops_a_timed_out_process() {
    #[cfg(windows)]
    let mut process = {
        let mut command = Command::new("cmd.exe");
        command.args(["/D", "/C", "for /L %i in (1,1,1000000) do @rem wait"]);
        command
    };
    #[cfg(not(windows))]
    let mut process = {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", "while :; do :; done"]);
        command
    };
    let result = capture(&mut process, Duration::ZERO).unwrap();
    assert_eq!(result["timedOut"], true);
    assert!(result["exitCode"].is_null());
}

#[test]
#[ignore = "requires a running local Docker daemon and operator-configured images/project"]
fn executes_all_recipes_and_snippets_in_docker() {
    for (name, args, expected) in [
        ("eval_python", json!({"code":"print(6 * 7)"}), "42"),
        ("eval_js", json!({"code":"console.log(6 * 7)"}), "42"),
        ("run_command", json!({"recipe":"pytest"}), ""),
        ("run_command", json!({"recipe":"cargo_test"}), ""),
        ("run_command", json!({"recipe":"bun_test"}), ""),
    ] {
        let result = Shell.call_tool(request(name, args)).unwrap();
        assert_eq!(result["isError"], false, "{result}");
        assert_eq!(result["structuredContent"]["exitCode"], 0, "{result}");
        assert!(
            result["structuredContent"]["stdout"]
                .as_str()
                .unwrap()
                .contains(expected),
            "{result}"
        );
    }
}
