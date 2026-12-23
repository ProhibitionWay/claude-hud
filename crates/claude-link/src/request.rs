//! The lines we send to Claude.

use crate::Ask;
use serde_json::{Value, json};

pub fn user_text(text: &str) -> Value {
    user_content(json!(text))
}

/// `content` is a string or a list of API content blocks (text, image).
pub fn user_content(content: Value) -> Value {
    json!({"type": "user", "message": {"role": "user", "content": content}})
}

pub fn image_block(media_type: &str, base64: &str) -> Value {
    json!({"type": "image", "source": {"type": "base64", "media_type": media_type, "data": base64}})
}

/// `fields` must be an object; its keys go next to `subtype`.
pub fn control(request_id: &str, subtype: &str, fields: Value) -> Value {
    let mut request = json!({"subtype": subtype});
    if let (Some(r), Value::Object(f)) = (request.as_object_mut(), fields) {
        r.extend(f);
    }
    json!({"type": "control_request", "request_id": request_id, "request": request})
}

fn answer(ask: &Ask, response: Value) -> Value {
    json!({"type": "control_response",
        "response": {"subtype": "success", "request_id": ask.request_id, "response": response}})
}

/// Approves a tool call or a plan. `always` holds the chosen entries of [`Ask::suggestions`].
pub fn allow(ask: &Ask, always: &[Value]) -> Value {
    let mut r = json!({"behavior": "allow", "updatedInput": ask.input});
    if !always.is_empty() {
        r["updatedPermissions"] = json!(always);
    }
    answer(ask, r)
}

/// `message` is what Claude reads as the reason.
pub fn deny(ask: &Ask, message: &str) -> Value {
    answer(ask, json!({"behavior": "deny", "message": message}))
}

/// Answers an `AskUserQuestion`: pairs of question text and chosen label (or free text).
pub fn answer_questions(ask: &Ask, answers: &[(String, String)]) -> Value {
    let mut input = ask.input.clone();
    if let Some(o) = input.as_object_mut() {
        let a = answers.iter().map(|(q, a)| (q.clone(), json!(a))).collect();
        o.insert("answers".into(), Value::Object(a));
    }
    answer(ask, json!({"behavior": "allow", "updatedInput": input}))
}

/// Answers a question of an MCP server: "accept" with the filled in form, or "decline".
pub fn elicited(ask: &Ask, action: &str, content: Option<&Value>) -> Value {
    let mut r = json!({"action": action});
    if let Some(content) = content {
        r["content"] = content.clone();
    }
    answer(ask, r)
}

/// Refuses a request we don't support, so Claude doesn't wait for it forever.
pub fn unsupported(request_id: &str, subtype: &str) -> Value {
    json!({"type": "control_response", "response": {"subtype": "error", "request_id": request_id,
        "error": format!("Unsupported control request subtype: {subtype}")}})
}
