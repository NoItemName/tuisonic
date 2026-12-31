//! A small MCP server over stdio: JSON-RPC 2.0, one message per line.

use std::io::{self, BufRead, Write};

use rusonic_cli_domain::{Lang, Text};
use serde_json::{Value, json};

use crate::control::{Call, Reply};

const PROTOCOL: &str = "2024-11-05";
const PARSE_ERROR: i32 = -32700;
const INVALID_REQUEST: i32 = -32600;
const NO_METHOD: i32 = -32601;
const BAD_PARAMS: i32 = -32602;

/// Answers the messages of `input` until it ends. `run` carries out a tool
/// call, given its name and arguments, once they are known to be valid.
pub(crate) fn serve(
    mut input: impl BufRead,
    mut output: impl Write,
    lang: Lang,
    mut run: impl FnMut(&str, &Value) -> Reply,
) -> io::Result<()> {
    let mut line = Vec::new();
    loop {
        line.clear();
        if input.read_until(b'\n', &mut line)? == 0 {
            return Ok(());
        }
        if line.trim_ascii().is_empty() {
            continue;
        }
        if let Some(response) = handle(&line, lang, &mut run) {
            writeln!(output, "{response}")?;
            output.flush()?;
        }
    }
}

fn failure(id: &Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

/// The response to one message; `None` for notifications.
fn handle(line: &[u8], lang: Lang, run: &mut impl FnMut(&str, &Value) -> Reply) -> Option<Value> {
    let Ok(message) = serde_json::from_slice::<Value>(line) else {
        return Some(failure(&Value::Null, PARSE_ERROR, "Parse error"));
    };
    let Some(method) = message["method"].as_str() else {
        let id = &message["id"];
        return Some(failure(id, INVALID_REQUEST, "Invalid request"));
    };
    // Without an id nobody waits for an answer.
    let id = message.get("id")?;
    let result = match method {
        "initialize" => json!({
            "protocolVersion": PROTOCOL,
            "capabilities": {"tools": {}},
            "serverInfo": {"name": "rusonic-cli", "version": env!("CARGO_PKG_VERSION")},
        }),
        "ping" => json!({}),
        "tools/list" => json!({"tools": tools(lang)}),
        "tools/call" => {
            let params = &message["params"];
            let arguments = &params["arguments"];
            let tool = params["name"]
                .as_str()
                .filter(|name| Call::parse(name, arguments).is_some());
            let Some(tool) = tool else {
                return Some(failure(id, BAD_PARAMS, Text::BadArguments.get(lang)));
            };
            let Reply { text, failed } = run(tool, arguments);
            json!({"content": [{"type": "text", "text": text}], "isError": failed})
        }
        _ => return Some(failure(id, NO_METHOD, "Method not found")),
    };
    Some(json!({"jsonrpc": "2.0", "id": id, "result": result}))
}

/// The tools on offer.
fn tools(lang: Lang) -> Vec<Value> {
    let tool = |name: &str, description: Text, argument: Option<(&str, Value)>| {
        let schema = match argument {
            Some((key, kind)) => json!({
                "type": "object",
                "properties": {key: kind},
                "required": [key],
            }),
            None => json!({"type": "object", "properties": {}}),
        };
        json!({"name": name, "description": description.get(lang), "inputSchema": schema})
    };
    let string = || json!({"type": "string"});
    vec![
        tool("now_playing", Text::ToolNowPlaying, None),
        tool("play_pause", Text::ToolPlayPause, None),
        tool("next", Text::ToolNext, None),
        tool("previous", Text::ToolPrevious, None),
        tool("search", Text::ToolSearch, Some(("query", string()))),
        tool("play_result", Text::ToolPlayResult, Some(("id", string()))),
        tool(
            "set_volume",
            Text::ToolSetVolume,
            Some((
                "percent",
                json!({"type": "integer", "minimum": 0, "maximum": 100}),
            )),
        ),
        tool("set_theme", Text::ToolSetTheme, Some(("name", string()))),
        tool("set_scene", Text::ToolSetScene, Some(("name", string()))),
    ]
}

#[cfg(test)]
mod tests;
