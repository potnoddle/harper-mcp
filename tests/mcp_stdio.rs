use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

use serde_json::{Value, json};

fn read_json_line(reader: &mut BufReader<std::process::ChildStdout>) -> Value {
    let mut line = String::new();
    let bytes = reader.read_line(&mut line).expect("read stdout line");
    assert!(bytes > 0, "unexpected EOF from harper-mcp stdout");
    serde_json::from_str(line.trim()).expect("valid JSON-RPC response")
}

#[test]
fn stdio_initialize_list_and_call_lint_text() {
    let bin = env!("CARGO_BIN_EXE_harper-mcp");
    let mut child = Command::new(bin)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn harper-mcp");

    let mut stdin = child.stdin.take().expect("child stdin");
    let stdout = child.stdout.take().expect("child stdout");
    let mut reader = BufReader::new(stdout);

    // 1. initialize
    let init_req = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {
            "protocolVersion": "2025-03-26",
            "capabilities": {},
            "clientInfo": { "name": "integration-test", "version": "0.1.0" }
        }
    });
    writeln!(stdin, "{init_req}").expect("write initialize");
    stdin.flush().expect("flush initialize");

    let init_resp = read_json_line(&mut reader);
    assert_eq!(init_resp["id"], 1);
    assert_eq!(init_resp["result"]["serverInfo"]["name"], "harper-mcp");

    // 2. notifications/initialized
    let initialized_notif = json!({
        "jsonrpc": "2.0",
        "method": "notifications/initialized"
    });
    writeln!(stdin, "{initialized_notif}").expect("write initialized");
    stdin.flush().expect("flush initialized");

    // 3. tools/list
    let list_req = json!({
        "jsonrpc": "2.0",
        "id": 2,
        "method": "tools/list",
        "params": {}
    });
    writeln!(stdin, "{list_req}").expect("write tools/list");
    stdin.flush().expect("flush tools/list");

    let list_resp = read_json_line(&mut reader);
    assert_eq!(list_resp["id"], 2);
    let tools = list_resp["result"]["tools"]
        .as_array()
        .expect("tools array");
    let tool_names: Vec<&str> = tools.iter().filter_map(|t| t["name"].as_str()).collect();
    for expected in [
        "lint_text",
        "lint_file",
        "apply_safe_fixes",
        "check_words",
        "add_dictionary_words",
    ] {
        assert!(
            tool_names.contains(&expected),
            "missing tool '{expected}' in {tool_names:?}"
        );
    }

    // 4. tools/call -> lint_text
    let call_req = json!({
        "jsonrpc": "2.0",
        "id": 3,
        "method": "tools/call",
        "params": {
            "name": "lint_text",
            "arguments": {
                "text": "This is a example sentence."
            }
        }
    });
    writeln!(stdin, "{call_req}").expect("write tools/call");
    stdin.flush().expect("flush tools/call");

    let call_resp = read_json_line(&mut reader);
    assert_eq!(call_resp["id"], 3);
    assert_ne!(call_resp["result"]["isError"], Value::Bool(true));

    let payload_text = call_resp["result"]["content"][0]["text"]
        .as_str()
        .expect("text content");
    let report: Value = serde_json::from_str(payload_text).expect("parse lint report json");
    assert_eq!(report["has_issues"], Value::Bool(true));
    assert!(
        report["lints"]
            .as_array()
            .expect("lints array")
            .iter()
            .any(|l| l["rule"] == "AnA")
    );

    drop(stdin);
    let status = child.wait().expect("wait child exit");
    assert!(status.success(), "server exited with status: {status}");
}
