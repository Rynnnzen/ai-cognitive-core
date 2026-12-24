use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Command, Stdio};

fn spawn(state: &std::path::Path) -> Child {
    Command::new(env!("CARGO_BIN_EXE_ai-cognitive-mcp-rs"))
        .env("COGNITIVE_STATE_DIR", state)
        .env("COGNITIVE_DEVICE_ID", "fixture")
        .env_remove("GDRIVE_OAUTH_TOKEN_JSON")
        .env_remove("GDRIVE_SERVICE_ACCOUNT_JSON")
        .env("GDRIVE_TOKEN_PATH", state.join("no-token.json"))
        .env("GDRIVE_CREDENTIALS_PATH", state.join("no-sa.json"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap()
}
fn rpc(child: &mut Child, lines: &[Value]) -> Vec<Value> {
    {
        let stdin = child.stdin.as_mut().unwrap();
        for l in lines {
            writeln!(stdin, "{}", l).unwrap();
        }
    }
    drop(child.stdin.take());
    let out = BufReader::new(child.stdout.take().unwrap());
    let mut res = vec![];
    for line in out.lines() {
        let line = line.unwrap();
        if !line.trim().is_empty() {
            res.push(serde_json::from_str(&line).unwrap());
        }
    }
    let status = child.wait().unwrap();
    assert!(status.success(), "exit {status}");
    res
}
fn golden() -> Value {
    serde_json::from_str(include_str!("../../../contract/python-tools.json")).unwrap()
}

#[test]
fn q1_golden_tools_resources_and_calls() {
    let tmp = tempfile::tempdir().unwrap();
    let mut child = spawn(&tmp.path().join("state"));
    let res = rpc(
        &mut child,
        &[
            json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"t","version":"1"}}}),
            json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
            json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
            json!({"jsonrpc":"2.0","id":3,"method":"resources/list"}),
            json!({"jsonrpc":"2.0","id":"four","method":"ping"}),
            json!({"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"cognitive_perceive_and_think","arguments":{"user_input":"dear halo","turn_id":"m1"}}}),
            json!({"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"cognitive_commit_turn","arguments":{"user_input":"dear halo","agent_response":"halo dear","turn_id":"m1"}}}),
            json!({"jsonrpc":"2.0","id":7,"method":"resources/read","params":{"uri":"cognitive://state/current"}}),
            json!({"jsonrpc":"2.0","id":8,"method":"resources/read","params":{"uri":"cognitive://mood/daily"}}),
            json!({"jsonrpc":"2.0","id":9,"method":"tools/call","params":{"name":"nope","arguments":{}}}),
            json!({"jsonrpc":"2.0","id":10,"method":"bogus/method"}),
            json!({"jsonrpc":"2.0","id":11,"method":"resources/read","params":{"uri":"cognitive://nope"}}),
        ],
    );
    // notification unanswered: 11 responses for 12 lines
    assert_eq!(res.len(), 11, "{res:?}");
    let g = golden();
    assert_eq!(res[0]["result"]["protocolVersion"], g["protocolVersion"]);
    assert_eq!(res[0]["result"]["serverInfo"], g["serverInfo"]);
    assert_eq!(
        res[1]["result"]["tools"], g["tools"],
        "Q1 tools golden identical"
    );
    assert_eq!(
        res[2]["result"]["resources"], g["resources"],
        "Q1 resources golden identical"
    );
    assert_eq!(res[3]["id"], "four");
    let text = res[4]["result"]["content"][0]["text"].as_str().unwrap();
    let perceived: Value = serde_json::from_str(text).unwrap();
    assert!(perceived["emotional_directive"]["bubble_style"].is_string());
    assert_eq!(res[4]["result"]["structuredContent"]["result"], text);
    assert_eq!(res[4]["result"]["isError"], false);
    let committed: Value =
        serde_json::from_str(res[5]["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(committed["status"], "committed");
    assert!(res[6]["result"]["contents"][0]["text"]
        .as_str()
        .unwrap()
        .contains("compact"));
    assert!(res[7]["result"]["contents"][0]["text"].is_string());
    assert_eq!(res[8]["error"]["code"], -32602);
    assert_eq!(res[9]["error"]["code"], -32601);
    assert_eq!(res[10]["error"]["code"], -32602);
}

#[test]
fn q8_eof_and_500_sequential() {
    let tmp = tempfile::tempdir().unwrap();
    // 500 sequential ping/status, no lost responses
    let mut lines = vec![json!({"jsonrpc":"2.0","id":0,"method":"initialize","params":{}})];
    for i in 1..=500 {
        lines.push(json!({"jsonrpc":"2.0","id":i,"method":"tools/call",
            "params":{"name":"cognitive_get_status","arguments":{}}}));
    }
    let mut child = spawn(&tmp.path().join("state500"));
    let res = rpc(&mut child, &lines);
    assert_eq!(res.len(), 501);
    for (i, r) in res.iter().enumerate() {
        assert_eq!(r["id"], i);
    }
    // EOF right after a complete request line (stdin closed): response arrives
    let mut child = spawn(&tmp.path().join("state-eof"));
    let res = rpc(
        &mut child,
        &[json!({"jsonrpc":"2.0","id":1,"method":"tools/call",
               "params":{"name":"cognitive_get_status","arguments":{"detail_level":"full"}}})],
    );
    assert_eq!(res.len(), 1);
    assert!(res[0]["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .contains("\"full\""));
}
