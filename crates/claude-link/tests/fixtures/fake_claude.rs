//! Stands in for a Claude version. Its own file name says how it behaves: 9.0.0 is fine, the others are broken.

use serde_json::{Value, json};
use std::io::{BufRead, stdin};

fn main() {
    let version = std::env::current_exe().unwrap().file_name().unwrap().to_string_lossy().into_owned();
    let is = |v: &str| version == v;
    if is("9.0.1") {
        eprintln!("cannot start");
        std::process::exit(3);
    }
    if std::env::args().any(|a| a == "--help") {
        println!("  --permission-mode <mode>  Mode (choices: \"default\", \"plan\")\n  --mcp-config <c>");
        return;
    }
    let say = |v: Value| println!("{v}");
    let write = || std::fs::write("a.txt", "hi").unwrap();
    let end = || {
        say(json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"t","content":"ok"}]}}));
        say(json!({"type":"stream_event","event":{"delta":{"type":"text_delta","text":"done"}}}));
        say(json!({"type":"result","is_error":false,"result":"done"}));
    };
    for line in stdin().lock().lines() {
        let v: Value = serde_json::from_str(&line.unwrap()).unwrap();
        let reply = |r: Value| {
            say(json!({"type":"control_response",
                "response":{"subtype":"success","request_id":v["request_id"],"response":r}}));
        };
        match (v["type"].as_str().unwrap(), v["request"]["subtype"].as_str().unwrap_or_default()) {
            ("control_request", "initialize") => {
                let models =
                    if is("9.0.2") { json!("moved") } else { json!([{"value":"haiku","displayName":"Haiku"}]) };
                reply(json!({"models": models, "commands": [{"name":"clear","description":"x"}]}));
            }
            ("control_request", "get_context_usage") => reply(json!({"percentage": 1})),
            ("control_request", "set_permission_mode") => reply(json!({"mode": v["request"]["mode"]})),
            // Somebody writes on the phone at once, and also answers there.
            ("control_request", "remote_control") => {
                reply(json!({}));
                say(json!({"type":"system","subtype":"bridge_state","state":"connected"}));
                say(json!({"type":"system","subtype":"init","session_id":"s"}));
                say(json!({"type":"control_request","request_id":"phone",
                    "request":{"subtype":"can_use_tool","tool_name":"Write","input":{}}}));
                say(json!({"type":"control_cancel_request","request_id":"phone"}));
            }
            ("control_request", _) => reply(json!({})),
            ("control_response", _) => {
                write();
                end();
            }
            _ if is("9.0.4") => {} // goes silent
            _ => {
                say(json!({"type":"system","subtype":"init","session_id":"s"}));
                let input = json!({"file_path":"a.txt","content":"hi"});
                say(json!({"type":"assistant","message":{"id":"m",
                    "content":[{"type":"tool_use","id":"t","name":"Write","input":input}]}}));
                if is("9.0.3") {
                    write(); // without asking
                    end();
                } else {
                    say(json!({"type":"control_request","request_id":"p",
                        "request":{"subtype":"can_use_tool","tool_name":"Write","input":input}}));
                }
            }
        }
    }
}
