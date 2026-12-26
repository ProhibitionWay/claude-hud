//! How much of a conversation stays in memory. What is older is only taken out here: the files of Claude stay as they are.

use serde_json::{Value, json};
use std::collections::HashSet;

/// In place of the data of a picture that is not in memory.
pub const NOT_LOADED: &str = "not loaded";
/// The type of the line that says that something was taken out before it.
pub const DROPPED: &str = "hud_dropped";

/// So many compactions back; what is before them goes. 0: all stays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Keep {
    pub text: usize,
    /// These go with their messages at the latest.
    pub pictures: usize,
}

impl Default for Keep {
    fn default() -> Keep {
        Keep { text: 2, pictures: 2 }
    }
}

impl Keep {
    pub const ALL: Keep = Keep { text: 0, pictures: 0 };

    pub fn written(self) -> Value {
        json!({"text": self.text, "pictures": self.pictures})
    }

    /// Nothing is taken out for somebody who does not say it.
    pub fn read(v: &Value) -> Keep {
        let count = |key: &str| v[key].as_u64().unwrap_or_default() as usize;
        Keep { text: count("text"), pictures: count("pictures") }
    }

    /// Where what stays begins, for text and pictures. `at`: the places of the compactions, in their order.
    pub fn cuts(self, at: &[usize]) -> (usize, usize) {
        let cut = |count: usize| if count == 0 || at.len() < count { 0 } else { at[at.len() - count] };
        let text = cut(self.text);
        (text, cut(self.pictures).max(text))
    }
}

/// Whether Claude has compacted the conversation here.
pub(crate) fn compacted(line: &str) -> bool {
    let is = |v: Value| v["type"] == "system" && v["subtype"] == "compact_boundary";
    line.contains("compact_boundary") && serde_json::from_str(line).is_ok_and(is)
}

/// Takes the old part out of the lines of Claude. What tells how things stand is kept: its timers, open questions, the mode.
pub(crate) fn trim(lines: &mut Vec<String>, keep: Keep) {
    let at: Vec<usize> = (0..lines.len()).filter(|n| compacted(&lines[*n])).collect();
    let (text, pictures) = keep.cuts(&at);
    for line in &mut lines[text..pictures] {
        without_pictures(line);
    }
    let rest = lines.split_off(text);
    let (mut timers, mut last, mut dropped) = (HashSet::new(), HashSet::new(), false);
    // From the end, because only the last one of some kinds counts.
    let old: Vec<String> = std::mem::take(lines);
    let read: Vec<Value> = old.iter().map(|l| serde_json::from_str(l).unwrap_or_default()).collect();
    for v in &read {
        timers.extend(blocks(v).filter(|b| is_timer(b)).filter_map(|b| b["id"].as_str().map(str::to_owned)));
    }
    let mut stays = |v: &Value| match v["type"].as_str().unwrap_or_default() {
        "user" | "assistant" => blocks(v).any(|b| {
            let id = if b["type"] == "tool_result" { &b["tool_use_id"] } else { &b["id"] };
            id.as_str().is_some_and(|id| timers.contains(id))
        }),
        "tool_progress" | "tool_use_summary" => false,
        DROPPED => {
            dropped = true;
            false
        }
        kind @ ("result" | "rate_limit_event") => last.insert(kind.to_owned()),
        "system" if v["subtype"] == "compact_boundary" => false,
        "system" if v["subtype"] == "init" => last.insert("init".into()),
        _ => true,
    };
    let stay: Vec<bool> = read.iter().rev().map(&mut stays).collect();
    dropped |= stay.contains(&false);
    lines.extend(old.into_iter().zip(stay.into_iter().rev()).filter(|l| l.1).map(|l| l.0));
    if dropped {
        lines.push(json!({"type": DROPPED}).to_string());
    }
    lines.extend(rest);
    lines.shrink_to_fit();
}

fn blocks(line: &Value) -> impl Iterator<Item = &Value> {
    line["message"]["content"].as_array().into_iter().flatten()
}

fn is_timer(b: &Value) -> bool {
    b["type"] == "tool_use" && b["name"].as_str().is_some_and(|n| n.starts_with("Cron") || n == "ScheduleWakeup")
}

fn without_pictures(line: &mut String) {
    /// Whether there was one.
    fn go(v: &mut Value) -> bool {
        match v {
            Value::Array(all) => all.iter_mut().fold(false, |any, v| go(v) | any),
            Value::Object(o) => {
                let media = |v: &Value| v.as_str().is_some_and(|m| m.starts_with("image/"));
                // As Claude gets it, and as it stands in the data for apps.
                let key = match () {
                    () if o.get("media_type").is_some_and(media) => "data",
                    () if o.get("type").is_some_and(media) => "base64",
                    () => "",
                };
                match o.get_mut(key) {
                    Some(data) if *data != NOT_LOADED => {
                        *data = NOT_LOADED.into();
                        true
                    }
                    _ => o.values_mut().fold(false, |any, v| go(v) | any),
                }
            }
            _ => false,
        }
    }
    if line.contains("\"image/")
        && let Ok(mut v) = serde_json::from_str(line)
        && go(&mut v)
    {
        *line = v.to_string();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(text: &str) -> String {
        json!({"type": "assistant", "message": {"content": [{"type": "text", "text": text}]}}).to_string()
    }

    fn boundary() -> String {
        json!({"type": "system", "subtype": "compact_boundary"}).to_string()
    }

    fn tool(name: &str, id: &str) -> [String; 2] {
        let picture =
            json!({"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": id.repeat(500)}});
        let used = json!({"type": "tool_use", "id": id, "name": name, "input": {}});
        let result = json!({"type": "tool_result", "tool_use_id": id, "content": [picture]});
        let told = json!({"type": "image", "file": {"type": "image/png", "base64": id.repeat(500)}});
        [
            json!({"type": "assistant", "message": {"content": [used]}}).to_string(),
            json!({"type": "user", "message": {"content": [result]}, "tool_use_result": told}).to_string(),
        ]
    }

    #[test]
    fn old_lines_go_and_what_still_counts_stays() {
        let init = |n: u8| json!({"type": "system", "subtype": "init", "n": n}).to_string();
        let ask = json!({"type": "control_request", "request_id": "q"}).to_string();
        let mut lines = vec![init(1), line("one: compact_boundary"), init(2), ask.clone()];
        lines.extend(tool("CronCreate", "timer"));
        lines.extend(tool("Read", "old"));
        lines.extend([boundary(), line("two")]);
        lines.extend(tool("Read", "new"));
        let whole = lines.clone();
        trim(&mut lines, Keep::default());
        assert_eq!(lines, whole, "one compaction only");
        lines.extend([boundary(), line("three")]);
        let whole = lines.clone();
        trim(&mut lines, Keep::ALL);
        assert_eq!(lines, whole);

        trim(&mut lines, Keep { text: 2, pictures: 1 });
        let mark = json!({"type": DROPPED}).to_string();
        let timer = tool("CronCreate", "timer");
        assert_eq!(lines[..5], [init(2), ask, timer[0].clone(), timer[1].clone(), mark.clone()]);
        assert_eq!(lines[5..8], [boundary(), line("two"), tool("Read", "new")[0].clone()]);
        assert!(!lines[8].contains("newnew") && lines[8].matches(NOT_LOADED).count() == 2, "{}", lines[8]);
        assert_eq!(lines[9..], [boundary(), line("three")]);
        // Once more: one mark only, at the new place.
        lines.push(boundary());
        trim(&mut lines, Keep::default());
        assert_eq!(lines.iter().filter(|l| **l == mark).count(), 1);
        assert_eq!(lines[4..], [mark, boundary(), line("three"), boundary()]);
    }
}
