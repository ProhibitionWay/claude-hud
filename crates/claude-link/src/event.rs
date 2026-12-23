//! Turns one output line of Claude into an [`Event`].

use serde_json::Value;

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// `system/init`: comes at the start of every turn, not once. Tools, slash commands, model, session id.
    Init(Value),
    /// Live text. `parent` is the tool call of the subagent that wrote it; `None` is the main conversation.
    Text {
        text: String,
        parent: Option<String>,
    },
    Thinking {
        text: String,
        parent: Option<String>,
    },
    /// Any other `stream_event` (block start/stop, tool input as it is typed).
    Stream(Value),
    /// A finished piece of an answer. One answer comes as several of these with the same `id`.
    Assistant {
        id: String,
        blocks: Vec<Block>,
        parent: Option<String>,
        raw: Value,
    },
    /// Tool results, or our own message echoed back (`replay`), whose `uuid` is what a rewind needs.
    User {
        blocks: Vec<Block>,
        uuid: Option<String>,
        replay: bool,
        parent: Option<String>,
        raw: Value,
    },
    /// Claude waits for an answer: a permission, a question or a plan.
    Ask(Ask),
    /// Claude no longer waits for this ask: close its dialog.
    AskCancelled {
        request_id: String,
    },
    /// Answer to a request of ours. Our replies to an [`Ask`] are echoed here too, with the ask's id: ignore ids you
    /// didn't send.
    Reply {
        request_id: String,
        result: Result<Value, String>,
    },
    TurnEnd(TurnEnd),
    /// Plan usage (`unifiedWindows`: five_hour, seven_day; utilization 0 to 1).
    RateLimit(Value),
    /// Any other `system` message: status, tasks, compaction, hooks.
    System {
        subtype: String,
        raw: Value,
    },
    /// Valid JSON of a type we don't know.
    Unknown(Value),
    /// Not JSON at all.
    Broken(String),
    /// Claude closed its output: it has ended. Always the last event. [`crate::Session::exit_code`] has the code.
    Exited {
        stderr: String,
    },
    /// From the keeper: all that was said before has come, now it is live. `busy`: Claude is in a turn.
    CaughtUp {
        busy: bool,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum Block {
    Text(String),
    Thinking(String),
    ToolUse {
        id: String,
        name: String,
        input: Value,
    },
    ToolResult(ToolResult),
    /// Images, server tools and whatever comes next.
    Other(Value),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ToolResult {
    pub tool_use_id: String,
    pub text: String,
    pub is_error: bool,
    pub content: Value,
}

/// The `tool` of an [`Ask`] that an MCP server started, not Claude.
pub const ELICITATION: &str = "elicitation";

#[derive(Debug, Clone, PartialEq)]
pub struct Ask {
    pub request_id: String,
    pub tool: String,
    pub input: Value,
    pub description: Option<String>,
    /// Ready-made "always allow" choices; send the chosen ones back as they are.
    pub suggestions: Vec<Value>,
    pub raw: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TurnEnd {
    pub is_error: bool,
    /// `completed`, `aborted_streaming` (stopped by the user), ... New ones may appear.
    pub reason: Option<String>,
    pub text: Option<String>,
    pub cost_usd: Option<f64>,
    pub raw: Value,
}

fn string(v: &Value, key: &str) -> Option<String> {
    v.get(key)?.as_str().map(str::to_owned)
}

impl Event {
    pub fn parse(line: &str) -> Event {
        match serde_json::from_str::<Value>(line) {
            Ok(v) => Event::from_value(v),
            Err(_) => Event::Broken(line.to_owned()),
        }
    }

    fn from_value(v: Value) -> Event {
        let parent = string(&v, "parent_tool_use_id");
        match v["type"].as_str().unwrap_or_default() {
            "system" => match v["subtype"].as_str().unwrap_or_default() {
                "init" => Event::Init(v),
                s => Event::System { subtype: s.to_owned(), raw: v },
            },
            "stream_event" => {
                let delta = &v["event"]["delta"];
                match delta["type"].as_str() {
                    Some("text_delta") if delta["text"].is_string() => {
                        Event::Text { text: string(delta, "text").unwrap_or_default(), parent }
                    }
                    Some("thinking_delta") if delta["thinking"].is_string() => {
                        Event::Thinking { text: string(delta, "thinking").unwrap_or_default(), parent }
                    }
                    _ => Event::Stream(v),
                }
            }
            "assistant" if v["message"].is_object() => Event::Assistant {
                id: string(&v["message"], "id").unwrap_or_default(),
                blocks: blocks(&v["message"]["content"]),
                parent,
                raw: v,
            },
            "user" if v["message"].is_object() => Event::User {
                blocks: blocks(&v["message"]["content"]),
                uuid: string(&v, "uuid"),
                replay: v["isReplay"].as_bool().unwrap_or(false),
                parent,
                raw: v,
            },
            "control_request" if v["request"]["subtype"] == "can_use_tool" && v["request_id"].is_string() => {
                let r = &v["request"];
                Event::Ask(Ask {
                    request_id: string(&v, "request_id").unwrap_or_default(),
                    tool: string(r, "tool_name").unwrap_or_default(),
                    input: r["input"].clone(),
                    description: string(r, "description"),
                    suggestions: r["permission_suggestions"].as_array().cloned().unwrap_or_default(),
                    raw: v,
                })
            }
            // A question of an MCP server. `input` is all of it.
            "control_request" if v["request"]["subtype"] == ELICITATION && v["request_id"].is_string() => {
                Event::Ask(Ask {
                    request_id: string(&v, "request_id").unwrap_or_default(),
                    tool: ELICITATION.into(),
                    input: v["request"].clone(),
                    description: string(&v["request"], "message"),
                    suggestions: Vec::new(),
                    raw: v,
                })
            }
            "control_cancel_request" if v["request_id"].is_string() => {
                Event::AskCancelled { request_id: string(&v, "request_id").unwrap_or_default() }
            }
            "control_response" if v["response"]["request_id"].is_string() => {
                let r = &v["response"];
                let result = if r["subtype"] == "success" {
                    Ok(r["response"].clone())
                } else {
                    Err(string(r, "error").unwrap_or_else(|| r.to_string()))
                };
                Event::Reply { request_id: string(r, "request_id").unwrap_or_default(), result }
            }
            "result" => Event::TurnEnd(TurnEnd {
                is_error: v["is_error"].as_bool().unwrap_or(false),
                reason: string(&v, "terminal_reason"),
                text: string(&v, "result"),
                cost_usd: v["total_cost_usd"].as_f64(),
                raw: v,
            }),
            "rate_limit_event" => Event::RateLimit(v["rate_limit_info"].clone()),
            _ => Event::Unknown(v),
        }
    }
}

fn blocks(content: &Value) -> Vec<Block> {
    match content {
        Value::String(s) => vec![Block::Text(s.clone())],
        Value::Array(a) => a.iter().map(block).collect(),
        _ => Vec::new(),
    }
}

fn block(b: &Value) -> Block {
    let made = match b["type"].as_str() {
        Some("text") => string(b, "text").map(Block::Text),
        Some("thinking") => string(b, "thinking").map(Block::Thinking),
        Some("tool_use") => string(b, "id").zip(string(b, "name")).map(|(id, name)| Block::ToolUse {
            id,
            name,
            input: b["input"].clone(),
        }),
        Some("tool_result") => string(b, "tool_use_id").map(|tool_use_id| {
            Block::ToolResult(ToolResult {
                tool_use_id,
                text: result_text(&b["content"]),
                is_error: b["is_error"].as_bool().unwrap_or(false),
                content: b["content"].clone(),
            })
        }),
        _ => None,
    };
    made.unwrap_or_else(|| Block::Other(b.clone()))
}

fn result_text(content: &Value) -> String {
    match content {
        Value::String(s) => s.clone(),
        Value::Array(a) => a.iter().filter_map(|b| b["text"].as_str()).collect::<Vec<_>>().join("\n"),
        _ => String::new(),
    }
}
