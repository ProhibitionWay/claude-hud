//! The MCP server behind Claude's `look` and `window_` tools: JSON lines on stdin and stdout.

use crate::{Code, Desk, Look, code, look};
use base64::{Engine, prelude::BASE64_STANDARD};
use serde_json::{Value, json};
use std::{
    io::{self, BufRead, Write},
    path::Path,
};

const USE: &str = "To see a picture or video file, use `look` in place of Read: it returns a small image and costs far \
    fewer tokens. Start small, then ask for a region or a time if you need detail.";

/// Answers until the input ends. `helper` is a program that runs [`crate::desk_helper`] when started with `--desk-helper`.
/// `code`: only with an Unreal project, as each tool costs tokens.
pub fn serve(from: impl BufRead, mut to: impl Write, helper: &Path, mut code: Option<Code>) -> io::Result<()> {
    let mut desk = None;
    for line in from.split(b'\n') {
        let Ok(v) = serde_json::from_slice::<Value>(&line?) else { continue };
        // Without an id it is a note that wants no answer.
        let Some(id) = v.get("id") else { continue };
        let mut reply = json!({"jsonrpc": "2.0", "id": id});
        match v["method"].as_str() {
            Some("initialize") => {
                reply["result"] = json!({
                    "protocolVersion": v["params"]["protocolVersion"],
                    "capabilities": {"tools": {}},
                    "serverInfo": {"name": "hud", "version": env!("CARGO_PKG_VERSION")},
                    "instructions": if code.is_some() { format!("{USE}{}", code::USE) } else { USE.into() },
                });
            }
            Some("ping") => reply["result"] = json!({}),
            Some("tools/list") => reply["result"] = json!({"tools": tools(code.is_some())}),
            Some("tools/call") => {
                let args = &v["params"]["arguments"];
                let done = match v["params"]["name"].as_str() {
                    Some("look") => call(args),
                    Some("code") if let Some(code) = &mut code => code.call(args),
                    Some(name) if name.starts_with("window_") => on_desk(&mut desk, helper, name, args),
                    _ => Err("unknown tool".into()),
                };
                reply["result"] =
                    done.unwrap_or_else(|e| json!({"isError": true, "content": [{"type": "text", "text": e}]}));
            }
            Some(_) => reply["error"] = json!({"code": -32601, "message": "unknown method"}),
            None => continue,
        }
        writeln!(to, "{reply}")?;
        to.flush()?;
    }
    Ok(())
}

/// The desk lives from the first `window_open` to `window_close`, or until it stops answering.
fn on_desk(desk: &mut Option<Desk>, helper: &Path, name: &str, args: &Value) -> Result<Value, String> {
    if name == "window_close" {
        let was_open = desk.take().is_some();
        let text = if was_open { "all programs ended" } else { "nothing was open" };
        return Ok(json!({"content": [{"type": "text", "text": text}]}));
    }
    if desk.is_none() {
        if name != "window_open" {
            return Err("no program is open: use window_open first".into());
        }
        *desk = Some(Desk::open(helper)?);
    }
    let reply = desk.as_mut().expect("just opened").call(name, args);
    if reply.is_err() {
        *desk = None;
    }
    reply
}

fn tools(unreal: bool) -> Value {
    let mut tools = json!([
        look_tool(),
        {
            "name": "window_open",
            "description": "Start a Windows program (GUI) on a hidden desktop, to test or use it without disturbing the \
                user. Returns its controls, numbered. Browsers need their own --user-data-dir. No Store apps.",
            "inputSchema": {"type": "object", "required": ["program"], "properties": {
                "program": {"type": "string"},
                "args": {"type": "array", "items": {"type": "string"}},
                "folder": {"type": "string"}
            }}
        },
        {
            "name": "window_read",
            "description": "List the controls of the opened programs. Numbers stay the same.",
            "annotations": {"readOnlyHint": true},
            "inputSchema": {"type": "object", "properties": {
                "filter": {"type": "string", "description": "Only lines with this text, also those scrolled out of view"},
                "limit": {"type": "integer", "description": "Lines. Default 80"}
            }}
        },
        {
            "name": "window_do",
            "description": "Use controls, several steps in one call. Returns what changed. press; text (replaces it by \
                `value`); choose (the entry `value` of a list or box); scroll (`value`: up, down, left, right); key (`value`: \
                \"ctrl+s\", \"tab enter\"); click (the mouse, only if press fails).",
            "inputSchema": {"type": "object", "required": ["steps"], "properties": {
                "steps": {"type": "array", "items": {"type": "object", "required": ["do", "number"], "properties": {
                    "do": {"enum": ["press", "text", "choose", "scroll", "key", "click"]},
                    "number": {"type": "integer", "description": "The control or window"},
                    "value": {"type": "string"},
                    "at": {"type": "array", "items": {"type": "number"}, "minItems": 2, "maxItems": 2,
                        "description": "click: [left, top] in it, each 0 to 1. Default the middle"}
                }}}
            }}
        },
        {
            "name": "window_look",
            "description": "Picture of a window or control, when the text is not enough.",
            "annotations": {"readOnlyHint": true},
            "inputSchema": {"type": "object", "required": ["number"], "properties": {
                "number": {"type": "integer"},
                "region": {"type": "array", "items": {"type": "number"}, "minItems": 4, "maxItems": 4,
                    "description": "As in look"},
                "size": {"type": "integer", "description": "Longest side in pixels. Default 768"}
            }}
        },
        {
            "name": "window_close",
            "description": "End all programs opened with window_open.",
            "inputSchema": {"type": "object", "properties": {}}
        }
    ]);
    if let Some(list) = tools.as_array_mut().filter(|_| unreal) {
        list.push(code::tool());
    }
    tools
}

fn look_tool() -> Value {
    json!({
        "name": "look",
        "description": "See a picture or video file as one small image. A video without `at` gives a sheet of frames \
            with their times. Zoom in with `region` rather than a bigger `size`.",
        "annotations": {"readOnlyHint": true},
        "inputSchema": {"type": "object", "required": ["path"], "properties": {
            "path": {"type": "string"},
            "region": {"type": "array", "items": {"type": "number"}, "minItems": 4, "maxItems": 4,
                "description": "[left, top, width, height], each 0 to 1 of the whole"},
            "size": {"type": "integer", "description": "Longest side in pixels. Default 768, sheet 1024"},
            "at": {"type": "number", "description": "Video: one frame at this second"},
            "frames": {"type": "integer", "description": "Video: frames on the sheet. Default 9, at most 36"},
            "from": {"type": "number", "description": "Video: sheet starts at this second"},
            "to": {"type": "number", "description": "Video: sheet ends at this second"}
        }}
    })
}

fn call(a: &Value) -> Result<Value, String> {
    let path = a["path"].as_str().ok_or("path is missing")?;
    let region = region(a)?;
    let count = |key: &str| a[key].as_f64().map(|n| n as u32);
    let l = Look {
        region,
        size: count("size"),
        at: a["at"].as_f64(),
        frames: count("frames"),
        from: a["from"].as_f64(),
        to: a["to"].as_f64(),
    };
    let seen = look(Path::new(path), &l)?;
    Ok(with_picture(&seen.bytes, seen.media_type, &seen.about))
}

pub(crate) fn region(a: &Value) -> Result<Option<[f64; 4]>, String> {
    if a["region"].is_null() {
        return Ok(None);
    }
    let r: Option<Vec<f64>> = a["region"].as_array().and_then(|r| r.iter().map(Value::as_f64).collect());
    Ok(Some(r.and_then(|r| r.try_into().ok()).ok_or("region needs four numbers")?))
}

pub(crate) fn with_picture(bytes: &[u8], media_type: &str, about: &str) -> Value {
    json!({"content": [
        {"type": "image", "data": BASE64_STANDARD.encode(bytes), "mimeType": media_type},
        {"type": "text", "text": about}
    ]})
}
