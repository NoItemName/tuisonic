use super::*;

/// Sends `lines` and returns the responses and the calls made.
fn talk(lines: &str, lang: Lang) -> (Vec<Value>, Vec<String>) {
    let (mut output, mut calls) = (Vec::new(), Vec::new());
    serve(lines.as_bytes(), &mut output, lang, |tool, arguments| {
        calls.push(format!("{tool} {arguments}"));
        if tool == "next" {
            Reply::error("mal")
        } else {
            Reply::ok("bien")
        }
    })
    .unwrap();
    let responses = String::from_utf8(output)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    (responses, calls)
}

fn one(line: &str) -> Value {
    let (mut responses, _) = talk(line, Lang::Es);
    assert_eq!(responses.len(), 1, "{line}");
    responses.remove(0)
}

#[test]
fn initialize_and_ping() {
    let response = one(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#);
    assert_eq!(response["id"], 1);
    let result = &response["result"];
    assert_eq!(result["protocolVersion"], "2024-11-05");
    assert_eq!(result["capabilities"], json!({"tools": {}}));
    assert_eq!(result["serverInfo"]["name"], "airsonic-cli");
    assert_eq!(result["serverInfo"]["version"], env!("CARGO_PKG_VERSION"));
    let response = one(r#"{"jsonrpc":"2.0","id":"a","method":"ping"}"#);
    assert_eq!(response, json!({"jsonrpc": "2.0", "id": "a", "result": {}}));
}

#[test]
fn notifications_and_blank_lines_get_no_answer() {
    let lines = "{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n\n  \n";
    let (responses, calls) = talk(lines, Lang::Es);
    assert!(responses.is_empty() && calls.is_empty());
}

#[test]
fn protocol_errors_have_the_standard_codes() {
    let cases = [
        ("{nada", -32700),
        (r#"{"id":1}"#, -32600),
        (r#"[1]"#, -32600),
        (r#"{"id":1,"method":"resources/list"}"#, -32601),
        (r#"{"id":1,"method":"tools/call"}"#, -32602),
        (
            r#"{"id":1,"method":"tools/call","params":{"name":"rm"}}"#,
            -32602,
        ),
        (
            r#"{"id":1,"method":"tools/call","params":{"name":"search"}}"#,
            -32602,
        ),
    ];
    for (line, code) in cases {
        assert_eq!(one(line)["error"]["code"], code, "{line}");
    }
}

#[test]
fn the_list_has_every_tool_with_a_schema_in_both_languages() {
    for lang in [Lang::Es, Lang::En] {
        let (responses, _) = talk(r#"{"id":2,"method":"tools/list"}"#, lang);
        let tools = responses[0]["result"]["tools"].as_array().unwrap();
        let names: Vec<_> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert_eq!(
            names,
            [
                "now_playing",
                "play_pause",
                "next",
                "previous",
                "search",
                "play_result",
                "set_volume",
                "set_theme",
                "set_scene"
            ]
        );
        for tool in tools {
            assert!(!tool["description"].as_str().unwrap().is_empty());
            assert_eq!(tool["inputSchema"]["type"], "object");
        }
        assert_eq!(tools[5]["inputSchema"]["required"], json!(["id"]));
        assert_eq!(tools[6]["inputSchema"]["required"], json!(["percent"]));
    }
}

#[test]
fn a_call_is_carried_out_and_its_answer_wrapped() {
    let lines = concat!(
        r#"{"id":1,"method":"tools/call","params":{"name":"set_volume","arguments":{"percent":40}}}"#,
        "\n",
        r#"{"id":2,"method":"tools/call","params":{"name":"next"}}"#,
    );
    let (responses, calls) = talk(lines, Lang::Es);
    assert_eq!(calls, [r#"set_volume {"percent":40}"#, "next null"]);
    assert_eq!(
        responses[0]["result"],
        json!({"content": [{"type": "text", "text": "bien"}], "isError": false})
    );
    assert_eq!(responses[1]["result"]["isError"], true);
}
