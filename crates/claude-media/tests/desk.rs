//! Programs on the hidden desktop. Nothing of this shows up at the screen or takes the focus.

use base64::{Engine, prelude::BASE64_STANDARD};
use claude_media::Desk;
use serde_json::{Value, json};
use std::path::Path;
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

const EXE: &str = env!("CARGO_BIN_EXE_desk-fixture");

fn said(v: &Value) -> &str {
    v["content"].as_array().unwrap().last().unwrap()["text"].as_str().unwrap()
}

struct Use(Desk);

impl Use {
    fn open(args: &[&str]) -> (Use, String) {
        let mut desk = Desk::open(Path::new(EXE)).unwrap();
        let v = desk.call("window_open", &json!({"program": EXE, "args": args})).unwrap();
        (Use(desk), said(&v).to_owned())
    }

    fn call(&mut self, tool: &str, args: Value) -> Value {
        self.0.call(tool, &args).unwrap()
    }

    fn steps(&mut self, steps: Value) -> String {
        said(&self.call("window_do", json!({"steps": steps}))).to_owned()
    }

    /// The number of the first line with this text.
    fn number(&mut self, filter: &str) -> u64 {
        let v = self.call("window_read", json!({"filter": filter}));
        said(&v).split(' ').next().unwrap().parse().unwrap_or_else(|_| panic!("{filter}: {v}"))
    }
}

#[test]
fn a_program_is_read_and_used() {
    // SAFETY: only asks.
    let (mut u, list) = Use::open(&[]);
    println!("{list}");
    for part in
        ["window \"Fixture\"", "button \"Greet\"", "checkbox \"Loud\" off", "text \"nothing yet\"", "out of view"]
    {
        assert!(list.contains(part), "no {part} in:\n{list}");
    }
    let (edit, greet, loud) = (u.number("edit "), u.number("Greet"), u.number("Loud"));

    // Several steps at once, and only what changed comes back.
    let now = u.steps(json!([
        {"do": "text", "number": edit, "value": "Zoë"}, {"do": "press", "number": loud}, {"do": "press", "number": greet}
    ]));
    assert!(now.contains("Hello ZOË") && now.contains("checkbox \"Loud\" on"), "{now}");
    assert!(!now.contains("Row 1"), "{now}");
    assert_eq!(u.number("Greet"), greet, "a control keeps its number");

    let color = u.number("combobox");
    let now = u.steps(json!([{"do": "choose", "number": color, "value": "green"}]));
    assert!(now.contains("Green"), "{now}");
    let now = u.steps(json!([{"do": "choose", "number": color, "value": "Pink"}]));
    assert!(now.contains("no entry \"Pink\""), "{now}");

    // Keys: typed text with shift, a shortcut, and tab + space on the button.
    let now = u.steps(json!([{"do": "key", "number": edit, "value": "ctrl+g"}]));
    assert!(now.contains("ctrl+g pressed"), "{now}");
    let now = u.steps(json!([
        {"do": "text", "number": edit, "value": ""},
        {"do": "key", "number": edit, "value": "shift+a b 1"},
        {"do": "press", "number": loud}, {"do": "press", "number": greet}
    ]));
    assert!(now.contains("Hello Ab1"), "{now}");
    let now = u.steps(
        json!([{"do": "text", "number": edit, "value": "x"}, {"do": "key", "number": edit, "value": "tab space"}]),
    );
    assert!(now.contains("Hello x"), "{now}");

    let rows = u.number("list ");
    let now = u.steps(json!([{"do": "scroll", "number": rows, "value": "down"}]));
    assert!(now.contains("Row 9"), "{now}");

    let window = u.number("window ");
    let now = u.steps(json!([{"do": "click", "number": window, "at": [0.9, 0.9]}]));
    assert!(now.contains("clicked the window"), "{now}");

    // A dialog comes back as something new, although the program waits for its answer.
    let dialog = u.number("Dialog");
    let now = u.steps(json!([{"do": "press", "number": dialog}]));
    assert!(now.contains("Are you sure?") && now.contains("\"Question\""), "{now}");
    let yes = u.number("button \"Y");
    let now = u.steps(json!([{"do": "press", "number": yes}]));
    assert!(now.contains("closed: "), "{now}");

    for bad in [json!({"do": "press", "number": 9999}), json!({"do": "dance", "number": greet}), json!({"do": "press"})]
    {
        let v = u.call("window_do", json!({"steps": [bad]}));
        assert_eq!(v["isError"], true, "{v}");
    }
    // The user may change the window meanwhile, but it must never be one of ours.
    let mut ours = vec![std::process::id()];
    let mut i = 0;
    while i < ours.len() {
        ours.extend(claude_link::children(ours[i]));
        i += 1;
    }
    assert!(ours.len() >= 3, "{ours:?}");
    let mut front = 0;
    // SAFETY: only asks; `front` is a valid place to write to.
    unsafe { GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut front)) };
    assert!(!ours.contains(&front), "a hidden program took the focus");
}

#[test]
fn a_picture_shows_the_window_or_one_control() {
    let (mut u, _) = Use::open(&[]);
    let (window, greet) = (u.number("window "), u.number("Greet"));
    let mut size = |args: Value| {
        let v = u.call("window_look", args);
        let bytes = BASE64_STANDARD.decode(v["content"][0]["data"].as_str().unwrap_or_else(|| panic!("{v}"))).unwrap();
        let image = image::load_from_memory(&bytes).unwrap().into_rgb8();
        let colours: std::collections::HashSet<_> = image.pixels().collect();
        assert!(colours.len() > 3, "only {} colours", colours.len());
        image.dimensions()
    };
    assert_eq!(size(json!({"number": window})), (500, 400));
    assert_eq!(size(json!({"number": greet})), (100, 25));
    assert_eq!(size(json!({"number": window, "size": 250})), (250, 200));
}

#[test]
fn programs_that_fail_say_why() {
    let (_u, said) = Use::open(&["--fail"]);
    assert!(said.contains("ended without a window") && said.contains('3'), "{said}");
    let mut desk = Desk::open(Path::new(EXE)).unwrap();
    for bad in [json!({"program": "no-such-program"}), json!({"program": "calc"}), json!({})] {
        assert_eq!(desk.call("window_open", &bad).unwrap()["isError"], true);
    }
    assert!(Desk::open(Path::new("no-such-helper.exe")).is_err());
}
