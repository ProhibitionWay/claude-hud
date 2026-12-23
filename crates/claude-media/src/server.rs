//! The MCP server behind Claude's `look` tool: JSON lines on stdin and stdout.

use crate::{Look, look};
use base64::{Engine, prelude::BASE64_STANDARD};
use serde_json::{Value, json};
use std::{
    io::{self, BufRead, Write},
    path::Path,
};

const USE: &str = "To see a picture or video file, use `look` in place of Read: it returns a small image and costs far \
    fewer tokens. Start small, then ask for a region or a time if you need detail.";

/// Answers until the input ends.
pub fn serve(from: impl BufRead, mut to: impl Write) -> io::Result<()> {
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
                    "instructions": USE,
                });
            }
            Some("ping") => reply["result"] = json!({}),
            Some("tools/list") => reply["result"] = json!({"tools": [tool()]}),
            Some("tools/call") if v["params"]["name"] == "look" => {
                reply["result"] = call(&v["params"]["arguments"]).unwrap_or_else(
                    |e| json!({"isError": true, "content": [{"type": "text", "text": e}]}),
                );
            }
            Some(_) => reply["error"] = json!({"code": -32601, "message": "unknown method or tool"}),
            None => continue,
        }
        writeln!(to, "{reply}")?;
        to.flush()?;
    }
    Ok(())
}

fn tool() -> Value {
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
    let region = match &a["region"] {
        Value::Null => None,
        r => {
            let r: Option<Vec<f64>> = r.as_array().and_then(|r| r.iter().map(Value::as_f64).collect());
            Some(r.and_then(|r| r.try_into().ok()).ok_or("region needs four numbers")?)
        }
    };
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
    Ok(json!({"content": [
        {"type": "image", "data": BASE64_STANDARD.encode(&seen.bytes), "mimeType": seen.media_type},
        {"type": "text", "text": seen.about}
    ]}))
}
