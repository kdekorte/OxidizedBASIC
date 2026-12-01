//! `oxbasic mcp`: a Model Context Protocol server over stdio.
//!
//! The client starts this process and sends JSON-RPC 2.0 messages, one per
//! line, on stdin. Each reply is one line on stdout. Nothing else may go to
//! stdout: what a BASIC program prints is captured into the tool result, and
//! logs go to stderr.
//!
//! Tools are headless, as `oxbasic run` is: they parse and run programs, and
//! read form layouts. Anything that needs a window reports that, as the runtime
//! does for a control reference with no form bound.

use oxbasic_runtime::{Output, VbError};
use serde_json::{json, Value};
use std::io::{BufRead, Write};

/// The protocol version this server speaks.
pub const PROTOCOL_VERSION: &str = "2025-06-18";

/// Output captured from a program, so it can be returned in a tool result.
#[derive(Default)]
pub struct Capture {
    pub text: String,
}

impl Output for Capture {
    fn write(&mut self, s: &str) {
        self.text.push_str(s);
    }
}

/// The tool definitions returned by `tools/list`.
pub fn tool_list() -> Value {
    json!([
        {
            "name": "run_program",
            "description": "Run a BASIC program headless and return what it prints. A program that refers to a form control reports an error, as `oxbasic run` does.",
            "inputSchema": {
                "type": "object",
                "properties": { "source": { "type": "string", "description": "The BASIC source code" } },
                "required": ["source"]
            }
        },
        {
            "name": "check_program",
            "description": "Parse a BASIC program and report whether it is valid, with the error and its line if not.",
            "inputSchema": {
                "type": "object",
                "properties": { "source": { "type": "string", "description": "The BASIC source code" } },
                "required": ["source"]
            }
        },
        {
            "name": "inspect_form",
            "description": "Read a .oxform form layout (JSON) and list its name, size and controls.",
            "inputSchema": {
                "type": "object",
                "properties": { "layout": { "type": "string", "description": "The contents of the .oxform file" } },
                "required": ["layout"]
            }
        }
    ])
}

/// The result of a tool call: text content, and whether it is an error.
fn tool_result(text: String, is_error: bool) -> Value {
    json!({ "content": [ { "type": "text", "text": text } ], "isError": is_error })
}

fn string_arg(args: &Value, name: &str) -> Result<String, String> {
    args.get(name)
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| format!("missing string argument '{}'", name))
}

/// Run one tool. An unknown tool or a bad argument is an error result, so the
/// client sees it in the tool output rather than as a protocol failure.
pub fn call_tool(name: &str, args: &Value) -> Value {
    match name {
        "run_program" => match string_arg(args, "source") {
            Err(e) => tool_result(e, true),
            Ok(src) => run_program_text(&src),
        },
        "check_program" => match string_arg(args, "source") {
            Err(e) => tool_result(e, true),
            Ok(src) => match oxbasic_parser::parse(&src) {
                Ok(_) => tool_result("valid".into(), false),
                Err(e) => tool_result(e, true),
            },
        },
        "inspect_form" => match string_arg(args, "layout") {
            Err(e) => tool_result(e, true),
            Ok(json_text) => match oxbasic_ui::FormSpec::from_oxform(&json_text) {
                Ok(form) => tool_result(describe_form(&form), false),
                Err(e) => tool_result(e, true),
            },
        },
        other => tool_result(format!("unknown tool '{}'", other), true),
    }
}

/// Run source headless, capturing what it prints. A runtime error is reported
/// with the output printed before it, so the client sees how far it got.
fn run_program_text(src: &str) -> Value {
    let prog = match oxbasic_parser::parse(src) {
        Ok(p) => p,
        Err(e) => return tool_result(e, true),
    };
    let mut out = Capture::default();
    let result: Result<(), VbError> = oxbasic_runtime::run_program(&prog, &mut out);
    match result {
        Ok(()) => tool_result(out.text, false),
        Err(e) => tool_result(format!("{}{}", out.text, e), true),
    }
}

fn describe_form(form: &oxbasic_ui::FormSpec) -> String {
    let mut s = format!("form {} ({}x{})\n", form.name, form.width, form.height);
    for c in &form.controls {
        s.push_str(&format!("{} ({:?})\n", c.name, c.kind));
    }
    s
}

/// Handle one JSON-RPC message. Returns the reply line, or `None` for a
/// notification, which gets no reply.
pub fn handle(line: &str) -> Option<Value> {
    let msg: Value = match serde_json::from_str(line) {
        Ok(m) => m,
        Err(e) => {
            return Some(json!({
                "jsonrpc": "2.0",
                "id": Value::Null,
                "error": { "code": -32700, "message": format!("parse error: {}", e) }
            }))
        }
    };
    let id = msg.get("id").cloned();
    let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
    let params = msg.get("params").cloned().unwrap_or(Value::Null);
    // a message without an id is a notification: never answered
    let id = id?;
    let result = match method {
        "initialize" => json!({
            "protocolVersion": PROTOCOL_VERSION,
            "capabilities": { "tools": { "listChanged": false } },
            "serverInfo": { "name": "oxbasic", "version": env!("CARGO_PKG_VERSION") }
        }),
        "tools/list" => json!({ "tools": tool_list() }),
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or(json!({}));
            call_tool(name, &args)
        }
        other => {
            return Some(json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": { "code": -32601, "message": format!("method not found: {}", other) }
            }))
        }
    };
    Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

/// Serve until stdin closes: one message per line in, one reply per line out.
pub fn serve(input: impl BufRead, mut output: impl Write) -> std::io::Result<()> {
    for line in input.lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        if let Some(reply) = handle(&line) {
            writeln!(output, "{}", reply)?;
            output.flush()?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Send `input` through `serve` and return the reply lines, parsed.
    fn session(input: &str) -> Vec<Value> {
        let mut out = Vec::new();
        serve(input.as_bytes(), &mut out).unwrap();
        String::from_utf8(out)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).expect("every reply line is JSON"))
            .collect()
    }

    fn call(id: u32, name: &str, args: Value) -> String {
        json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call",
                "params": { "name": name, "arguments": args } })
        .to_string()
    }

    #[test]
    fn initialize_answers_with_the_version_and_tools_capability() {
        let replies =
            session(&json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}).to_string());
        assert_eq!(replies.len(), 1);
        assert_eq!(replies[0]["result"]["protocolVersion"], PROTOCOL_VERSION);
        assert!(replies[0]["result"]["capabilities"]["tools"].is_object());
    }

    #[test]
    fn a_notification_gets_no_reply() {
        let replies =
            session(&json!({"jsonrpc":"2.0","method":"notifications/initialized"}).to_string());
        assert!(replies.is_empty(), "{:?}", replies);
    }

    #[test]
    fn tools_list_names_the_three_tools() {
        let replies = session(&json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}).to_string());
        let names: Vec<&str> = replies[0]["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, ["run_program", "check_program", "inspect_form"]);
    }

    #[test]
    fn run_program_returns_what_the_program_printed() {
        let replies = session(&call(
            3,
            "run_program",
            json!({"source": "For i = 1 To 2\nPrint i\nNext\n"}),
        ));
        assert_eq!(replies[0]["result"]["content"][0]["text"], " 1 \n 2 \n");
        assert_eq!(replies[0]["result"]["isError"], false);
    }

    #[test]
    fn msgbox_output_is_captured_not_shown() {
        let replies = session(&call(
            4,
            "run_program",
            json!({"source": "MsgBox \"hi\"\n"}),
        ));
        assert_eq!(replies[0]["result"]["content"][0]["text"], "hi\n");
    }

    #[test]
    fn a_control_reference_is_an_error_result_not_a_protocol_error() {
        let replies = session(&call(
            5,
            "run_program",
            json!({"source": "Label1.Caption = \"x\""}),
        ));
        assert_eq!(replies[0]["result"]["isError"], true);
        assert!(replies[0]["error"].is_null());
        let text = replies[0]["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("oxbasic run has no form"), "{}", text);
    }

    #[test]
    fn a_program_that_fails_keeps_the_output_printed_before_the_error() {
        let replies = session(&call(
            6,
            "run_program",
            json!({"source": "Print \"before\"\nx = 1 / 0\n"}),
        ));
        assert_eq!(replies[0]["result"]["isError"], true);
        let text = replies[0]["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.starts_with("before\n"), "{}", text);
    }

    #[test]
    fn check_program_says_valid_or_gives_the_error() {
        let ok = session(&call(7, "check_program", json!({"source": "Print 1\n"})));
        assert_eq!(ok[0]["result"]["isError"], false);
        let bad = session(&call(8, "check_program", json!({"source": "Print (1 +"})));
        assert_eq!(bad[0]["result"]["isError"], true);
    }

    #[test]
    fn inspect_form_lists_the_form_and_its_controls() {
        let layout = json!({
            "name": "Form1", "caption": "Demo", "width": 340, "height": 240,
            "controls": [{ "name": "Command1", "kind": "CommandButton",
                           "rect": { "left": 16, "top": 48, "width": 100, "height": 30 },
                           "caption": "Click Me" }]
        })
        .to_string();
        let replies = session(&call(9, "inspect_form", json!({"layout": layout})));
        let text = replies[0]["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("form Form1 (340x240)"), "{}", text);
        assert!(text.contains("Command1 (CommandButton)"), "{}", text);
    }

    #[test]
    fn an_unknown_method_is_a_protocol_error() {
        let replies = session(&json!({"jsonrpc":"2.0","id":10,"method":"bogus"}).to_string());
        assert_eq!(replies[0]["error"]["code"], -32601);
    }

    #[test]
    fn bad_json_is_a_parse_error_and_the_server_carries_on() {
        let replies = session(&format!(
            "not json\n{}",
            json!({"jsonrpc":"2.0","id":11,"method":"tools/list"})
        ));
        assert_eq!(replies[0]["error"]["code"], -32700);
        assert!(
            replies[1]["result"]["tools"].is_array(),
            "the next message is still served"
        );
    }
}
