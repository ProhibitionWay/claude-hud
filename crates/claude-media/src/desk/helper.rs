//! The process that lives on the hidden desktop. It sees the windows there by UI Automation, the interface screen readers
//! use, and does what the tools ask.

use super::{input, shot::shot};
use crate::{
    Look,
    look::{encode, still},
    server::{region, with_picture},
};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    io::Write,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread::sleep,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, POINT, RECT},
        System::{
            Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, SAFEARRAY},
            Ole::{
                SafeArrayAccessData, SafeArrayDestroy, SafeArrayGetLBound, SafeArrayGetUBound, SafeArrayUnaccessData,
            },
            Threading::CREATE_NO_WINDOW,
            Variant::VARIANT,
        },
        UI::{
            Accessibility::*,
            HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext},
            WindowsAndMessaging::{EnumWindows, GetWindowRect, GetWindowThreadProcessId, IsWindowVisible},
        },
    },
    core::{BOOL, BSTR},
};

/// UI Automation says so when a program takes too long to answer, for example because it opened a dialog.
const TIMEOUT: i32 = 0x8013_1505_u32 as i32;

/// Answers on stdout until stdin ends.
pub fn helper() {
    // SAFETY: first thing in the process; a failure only makes the places less exact.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let mut eyes = Eyes::new().map_err(why);
    for line in std::io::stdin().lines() {
        let Ok(line) = line else { return };
        let ask: Value = serde_json::from_str(&line).unwrap_or_default();
        let done = match &mut eyes {
            Ok(eyes) => eyes.answer(ask["tool"].as_str().unwrap_or_default(), &ask["arguments"]),
            Err(e) => Err(e.clone()),
        };
        let reply = done.unwrap_or_else(|e| json!({"isError": true, "content": [{"type": "text", "text": e}]}));
        let mut out = std::io::stdout().lock();
        if writeln!(out, "{reply}").and_then(|()| out.flush()).is_err() {
            return;
        }
    }
}

fn why(e: windows::core::Error) -> String {
    match e.code().0 {
        TIMEOUT => "the program does not answer".into(),
        c if c == UIA_E_ELEMENTNOTAVAILABLE as i32 => "it is gone: read again".into(),
        c if c == UIA_E_ELEMENTNOTENABLED as i32 => "it is disabled".into(),
        _ => e.message(),
    }
}

fn text(t: String) -> Value {
    json!({"content": [{"type": "text", "text": t}]})
}

struct Item {
    element: IUIAutomationElement,
    /// The window it is in.
    window: HWND,
}

#[derive(Clone, PartialEq)]
struct Line {
    number: usize,
    text: String,
    /// Scrolled away or covered by its parent.
    out_of_view: bool,
}

struct Eyes {
    uia: IUIAutomation2,
    all: IUIAutomationCondition,
    cache: IUIAutomationCacheRequest,
    /// By number, from 1. A control keeps its number as long as it lives.
    items: Vec<Item>,
    numbers: HashMap<Vec<i32>, usize>,
    programs: Vec<Child>,
}

impl Eyes {
    fn new() -> windows::core::Result<Eyes> {
        // SAFETY: COM is on in this thread; no pointers of ours.
        unsafe {
            let uia: IUIAutomation2 = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
            uia.SetConnectionTimeout(3000)?;
            uia.SetTransactionTimeout(5000)?;
            // Else it brings the window of a control to the front.
            uia.SetAutoSetFocus(false)?;
            let cache = uia.CreateCacheRequest()?;
            for p in [
                UIA_NamePropertyId,
                UIA_ControlTypePropertyId,
                UIA_AutomationIdPropertyId,
                UIA_IsEnabledPropertyId,
                UIA_IsOffscreenPropertyId,
                UIA_IsPasswordPropertyId,
                UIA_HasKeyboardFocusPropertyId,
                UIA_ValueValuePropertyId,
                UIA_LegacyIAccessibleValuePropertyId,
                UIA_IsTogglePatternAvailablePropertyId,
                UIA_ToggleToggleStatePropertyId,
                UIA_SelectionItemIsSelectedPropertyId,
                UIA_IsRangeValuePatternAvailablePropertyId,
                UIA_RangeValueValuePropertyId,
            ] {
                cache.AddProperty(p)?;
            }
            Ok(Eyes {
                all: uia.ControlViewCondition()?,
                cache,
                uia,
                items: Vec::new(),
                numbers: HashMap::new(),
                programs: Vec::new(),
            })
        }
    }

    fn answer(&mut self, tool: &str, a: &Value) -> Result<Value, String> {
        match tool {
            "window_open" => self.open(a),
            "window_read" => {
                let limit = a["limit"].as_f64().map_or(80, |n| n as usize);
                Ok(text(listed(&self.read(), a["filter"].as_str(), limit)))
            }
            "window_do" => self.steps(a),
            "window_look" => self.look(a),
            _ => Err("unknown tool".into()),
        }
    }

    fn open(&mut self, a: &Value) -> Result<Value, String> {
        let program = a["program"].as_str().filter(|p| !p.is_empty()).ok_or("program is missing")?;
        let args: Vec<&str> = a["args"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        let folder = a["folder"].as_str().map(Path::new);
        if let Some(f) = folder.filter(|f| !f.is_dir()) {
            return Err(format!("no such folder: {}", f.display()));
        }
        let beside = folder.map(|f| f.join(program)).filter(|p| p.is_file());
        let program = beside.and_then(|p| std::path::absolute(p).ok()).unwrap_or_else(|| program.into());
        allowed(&program, &args)?;
        let before = windows();
        let mut command = Command::new(&program);
        command.args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        // A console window could be handed to the user's Windows Terminal, on the desktop in use.
        command.creation_flags(CREATE_NO_WINDOW.0);
        if let Some(f) = folder {
            command.current_dir(f);
        }
        let mut child = command.spawn().map_err(|e| format!("{} does not start: {e}", program.display()))?;
        let (begun, mut ended) = (Instant::now(), None);
        loop {
            sleep(Duration::from_millis(100));
            if windows().iter().any(|w| !before.contains(w)) {
                self.programs.push(child);
                let lines = self.settled(Duration::from_secs(8));
                return Ok(text(listed(&lines, None, 80)));
            }
            if ended.is_none() {
                ended = child.try_wait().ok().flatten().map(|code| (code, Instant::now()));
            }
            // Some programs start another one and end.
            if let Some((code, at)) = ended
                && at.elapsed() > Duration::from_secs(3)
            {
                return Err(format!("it ended without a window ({code})"));
            }
            if begun.elapsed() > Duration::from_secs(20) {
                self.programs.push(child);
                return Ok(text("it runs, but has no window after 20 seconds: read again later".into()));
            }
        }
    }

    /// Reads until two readings are the same: windows fill bit by bit.
    fn settled(&mut self, most: Duration) -> Vec<Line> {
        let begun = Instant::now();
        let mut lines = self.read();
        loop {
            sleep(Duration::from_millis(200));
            let next = self.read();
            if next == lines && lines.len() > 1 || begun.elapsed() > most {
                return next;
            }
            lines = next;
        }
    }

    /// All windows and their controls, the front window first.
    fn read(&mut self) -> Vec<Line> {
        let mut lines = Vec::new();
        for window in windows() {
            // A window that closes or hangs right now is left out.
            // SAFETY: COM calls without pointers of ours.
            let found = unsafe {
                self.uia
                    .ElementFromHandle(window)
                    .and_then(|top| top.FindAllBuildCache(TreeScope_Subtree, &self.all, &self.cache))
            };
            let Ok(found) = found else { continue };
            let count = unsafe { found.Length() }.unwrap_or(0);
            let (mut last_name, mut system_menu) = (String::new(), false);
            for i in 0..count {
                let Ok(element) = (unsafe { found.GetElement(i) }) else { continue };
                // The menu behind the icon of a window, and its one entry: always there, and new at each reading.
                let was_system_menu = system_menu;
                system_menu = unsafe { element.CachedAutomationId() }.is_ok_and(|id| id == "SystemMenuBar");
                if system_menu || was_system_menu {
                    continue;
                }
                let Some((name, words, out_of_view)) = describe(&element, i == 0) else { continue };
                // The label inside a button says the same again.
                if words.starts_with("text ") && name == last_name {
                    continue;
                }
                last_name = name;
                let number = self.number(element, window);
                lines.push(Line { number, text: words, out_of_view });
            }
        }
        lines
    }

    fn number(&mut self, element: IUIAutomationElement, window: HWND) -> usize {
        // SAFETY: the array is ours to free, `ints` does it.
        let id = unsafe { element.GetRuntimeId().map(|a| ints(a)) }.unwrap_or_default();
        let item = Item { element, window };
        if let Some(&n) = self.numbers.get(&id) {
            self.items[n - 1] = item;
            return n;
        }
        self.items.push(item);
        if !id.is_empty() {
            self.numbers.insert(id, self.items.len());
        }
        self.items.len()
    }

    fn item(&self, a: &Value) -> Result<&Item, String> {
        let n = a["number"].as_f64().ok_or("number is missing")? as usize;
        n.checked_sub(1).and_then(|n| self.items.get(n)).ok_or(format!("no control has the number {n}: read again"))
    }

    fn steps(&mut self, a: &Value) -> Result<Value, String> {
        let steps = a["steps"].as_array().filter(|s| !s.is_empty()).ok_or("steps are missing")?;
        let before = self.read();
        let mut failed = None;
        for (i, step) in steps.iter().enumerate() {
            if i > 0 {
                sleep(Duration::from_millis(150));
            }
            if let Err(e) = self.step(step) {
                failed = Some(format!("step {} failed: {e}", i + 1));
                break;
            }
        }
        sleep(Duration::from_millis(100));
        let after = self.settled(Duration::from_secs(2));
        let mut said = changes(&before, &after);
        for p in &mut self.programs {
            if let Ok(Some(code)) = p.try_wait() {
                said += &format!("\na program ended ({code})");
            }
        }
        self.programs.retain_mut(|p| matches!(p.try_wait(), Ok(None)));
        Ok(match failed {
            Some(f) => json!({"isError": true, "content": [{"type": "text", "text": format!("{f}\n{said}")}]}),
            None => text(said),
        })
    }

    fn step(&self, s: &Value) -> Result<(), String> {
        let item = self.item(s)?;
        let value = s["value"].as_str();
        let need = || value.ok_or("value is missing");
        match s["do"].as_str() {
            Some("press") => press(item),
            Some("text") => write(item, need()?),
            Some("choose") => self.choose(item, need()?),
            Some("scroll") => scroll(item, need()?),
            Some("key") => {
                take_focus(item);
                input::keys(item.window, need()?)
            }
            Some("click") => {
                let at = match &s["at"] {
                    Value::Null => [0.5, 0.5],
                    at => match [at[0].as_f64(), at[1].as_f64()] {
                        [Some(x), Some(y)] if (0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y) => [x, y],
                        _ => return Err("at is [left, top], each a share from 0 to 1".into()),
                    },
                };
                input::click(item.window, place(item, at)?)
            }
            _ => Err("do is one of press, text, choose, scroll, key, click".into()),
        }
    }

    fn choose(&self, item: &Item, value: &str) -> Result<(), String> {
        // SAFETY: a COM call without pointers.
        let own = unsafe { item.element.CurrentNativeWindowHandle() }.unwrap_or_default();
        if let Some(done) = input::choose(own, value) {
            return done;
        }
        // SAFETY: COM calls; the strings live until they return.
        unsafe {
            let expand: Option<IUIAutomationExpandCollapsePattern> =
                item.element.GetCurrentPatternAs(UIA_ExpandCollapsePatternId).ok();
            if let Some(e) = &expand {
                let _ = e.Expand();
            }
            let name = VARIANT::from(BSTR::from(value));
            let named = self
                .uia
                .CreatePropertyConditionEx(UIA_NamePropertyId, &name, PropertyConditionFlags_IgnoreCase)
                .map_err(why)?;
            let begun = Instant::now();
            let entry = loop {
                // The open list can be a window of its own.
                let places = windows().into_iter().filter_map(|w| self.uia.ElementFromHandle(w).ok());
                let found = std::iter::once(item.element.clone()).chain(places).find_map(|place| {
                    let all = place.FindAll(TreeScope_Descendants, &named).ok()?;
                    (0..all.Length().ok()?).filter_map(|i| all.GetElement(i).ok()).find(|e| {
                        e.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId).is_ok()
                    })
                });
                if found.is_some() || begun.elapsed() > Duration::from_secs(1) {
                    break found;
                }
                sleep(Duration::from_millis(100));
            };
            let done = match entry {
                Some(e) => e
                    .GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId)
                    .and_then(|p| p.Select())
                    .map_err(why),
                None => Err(format!("no entry \"{value}\"")),
            };
            if let Some(e) = &expand {
                let _ = e.Collapse();
            }
            done
        }
    }

    fn look(&self, a: &Value) -> Result<Value, String> {
        let item = self.item(a)?;
        let l = Look { region: region(a)?, size: a["size"].as_f64().map(|n| n as u32), ..Look::default() };
        let (image, about) = still(shot(item.window, rect(item)?)?, &l, 768)?;
        let (bytes, media_type) = encode(&image)?;
        Ok(with_picture(&bytes, media_type, &about))
    }
}

/// Programs that would show up at the user's desktop, because another process opens their window.
fn allowed(program: &Path, args: &[&str]) -> Result<(), String> {
    let name = program.file_stem().unwrap_or_default().to_string_lossy().to_lowercase();
    let store = |p: &Path| p.to_string_lossy().to_lowercase().contains("\\windowsapps\\");
    let alias = || {
        let apps = PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Microsoft/WindowsApps");
        // The entry is a special link: `exists` would say no.
        apps.join(format!("{name}.exe")).symlink_metadata().ok()
    };
    let bare = program.components().count() == 1;
    let handed_over = ["explorer", "calc", "notepad", "mspaint", "wt", "snippingtool"].contains(&name.as_str());
    if handed_over || store(program) || bare && alias().is_some() {
        return Err(format!("{name} is a Store app or part of Windows: its window would open at the user's desktop"));
    }
    let browser = ["msedge", "chrome", "brave", "vivaldi", "opera", "chromium"].contains(&name.as_str());
    if browser && !args.iter().any(|a| a.starts_with("--user-data-dir=")) {
        return Err("a browser needs --user-data-dir=<a new folder>, else the user's own browser opens the page".into());
    }
    if name == "firefox" && !args.iter().any(|a| a.trim_start_matches('-') == "profile") {
        return Err("Firefox needs -no-remote -profile <a new folder>, else the user's own one opens the page".into());
    }
    Ok(())
}

/// The visible windows of this desktop, the front one first.
fn windows() -> Vec<HWND> {
    unsafe extern "system" fn add(window: HWND, to: LPARAM) -> BOOL {
        let mut r = RECT::default();
        // SAFETY: `to` is the list below, which lives until EnumWindows returns.
        unsafe {
            let sized = GetWindowRect(window, &mut r).is_ok() && r.right > r.left && r.bottom > r.top;
            let mut process = 0;
            GetWindowThreadProcessId(window, Some(&mut process));
            if sized && IsWindowVisible(window).as_bool() && process != std::process::id() {
                (*(to.0 as *mut Vec<HWND>)).push(window);
            }
        }
        true.into()
    }
    let mut found: Vec<HWND> = Vec::new();
    // SAFETY: see above.
    let _ = unsafe { EnumWindows(Some(add), LPARAM(&raw mut found as isize)) };
    found
}

/// Copies the numbers out and frees the array.
unsafe fn ints(array: *mut SAFEARRAY) -> Vec<i32> {
    let mut data = std::ptr::null_mut();
    // SAFETY: the caller gives an array of i32 with one dimension that nobody else uses.
    unsafe {
        let (low, high) = (SafeArrayGetLBound(array, 1).unwrap_or(0), SafeArrayGetUBound(array, 1).unwrap_or(-1));
        let mut all = Vec::new();
        if high >= low && SafeArrayAccessData(array, &mut data).is_ok() {
            all = std::slice::from_raw_parts(data.cast::<i32>(), (high - low + 1) as usize).to_vec();
            let _ = SafeArrayUnaccessData(array);
        }
        let _ = SafeArrayDestroy(array);
        all
    }
}

const KINDS: [&str; 39] = [
    "button",
    "calendar",
    "checkbox",
    "combobox",
    "edit",
    "link",
    "image",
    "listitem",
    "list",
    "menu",
    "menubar",
    "menuitem",
    "progress",
    "radio",
    "scrollbar",
    "slider",
    "spinner",
    "status",
    "tabs",
    "tab",
    "text",
    "toolbar",
    "tooltip",
    "tree",
    "treeitem",
    "custom",
    "group",
    "thumb",
    "grid",
    "row",
    "document",
    "splitbutton",
    "window",
    "pane",
    "header",
    "column",
    "table",
    "titlebar",
    "separator",
];

/// Name, words for Claude, and whether it is out of view. Nothing for what only holds other controls.
fn describe(e: &IUIAutomationElement, top: bool) -> Option<(String, String, bool)> {
    // SAFETY: all of it was fetched with the element; these calls only read it.
    unsafe {
        let kind = e.CachedControlType().ok()?.0;
        let kind = if top { "window" } else { KINDS.get((kind - UIA_ButtonControlTypeId.0) as usize).copied()? };
        let name = short(&e.CachedName().unwrap_or_default().to_string(), 120);
        let id = e.CachedAutomationId().unwrap_or_default().to_string();
        let part_of_scrollbar = ["UpButton", "DownButton", "UpPageButton", "DownPageButton"].contains(&id.as_str());
        if part_of_scrollbar || ["scrollbar", "thumb", "titlebar", "separator", "header"].contains(&kind) {
            return None;
        }
        let get = |p| e.GetCachedPropertyValue(p).unwrap_or_default();
        let yes = |p| bool::try_from(&get(p)).unwrap_or(false);
        let mut value = String::new();
        if e.CachedIsPassword().unwrap_or_default().as_bool() {
            value = "(hidden)".into();
        } else if let Ok(v) = BSTR::try_from(&get(UIA_ValueValuePropertyId)) {
            value = short(&v.to_string(), 200);
        }
        // A classic box with a list tells its choice only the old way.
        if value.is_empty()
            && kind == "combobox"
            && let Ok(v) = BSTR::try_from(&get(UIA_LegacyIAccessibleValuePropertyId))
        {
            value = short(&v.to_string(), 200);
        }
        if value.is_empty() && yes(UIA_IsRangeValuePatternAvailablePropertyId) {
            value = f64::try_from(&get(UIA_RangeValueValuePropertyId)).map(|v| v.to_string()).unwrap_or_default();
        }
        let useful = ["button", "checkbox", "combobox", "edit", "link", "radio", "slider", "spinner", "splitbutton"];
        if name.is_empty() && value.is_empty() && !top && !useful.contains(&kind) {
            return None;
        }
        let mut words = format!("{kind} \"{name}\"");
        if name.is_empty() && !id.is_empty() {
            words = format!("{kind} #{id}");
        }
        if kind == "edit" || !value.is_empty() && value != name {
            words += &format!(" = \"{value}\"");
        }
        if yes(UIA_IsTogglePatternAvailablePropertyId) {
            words += match i32::try_from(&get(UIA_ToggleToggleStatePropertyId)) {
                Ok(1) => " on",
                Ok(2) => " partly on",
                _ => " off",
            };
        }
        if yes(UIA_SelectionItemIsSelectedPropertyId) {
            words += " selected";
        }
        if !e.CachedIsEnabled().unwrap_or_default().as_bool() {
            words += " disabled";
        }
        if e.CachedHasKeyboardFocus().unwrap_or_default().as_bool() {
            words += " focus";
        }
        Some((name, words, !top && e.CachedIsOffscreen().unwrap_or_default().as_bool()))
    }
}

/// One line, not too long.
fn short(t: &str, most: usize) -> String {
    let mut line = t.split_whitespace().collect::<Vec<_>>().join(" ");
    if let Some((end, _)) = line.char_indices().nth(most) {
        line.truncate(end);
        line += "…";
    }
    line
}

fn listed(lines: &[Line], filter: Option<&str>, limit: usize) -> String {
    let filter = filter.unwrap_or_default().to_lowercase();
    let fits = |l: &&Line| if filter.is_empty() { !l.out_of_view } else { l.text.to_lowercase().contains(&filter) };
    let shown: Vec<&Line> = lines.iter().filter(fits).collect();
    let mut out: Vec<String> = shown.iter().take(limit).map(|l| format!("{} {}", l.number, l.text)).collect();
    if shown.len() > limit {
        out.push(format!("{} more: use filter or limit", shown.len() - limit));
    }
    let away = lines.iter().filter(|l| l.out_of_view).count();
    if filter.is_empty() && away > 0 {
        out.push(format!("{away} out of view: scroll, or use filter"));
    }
    if out.is_empty() {
        out.push(if lines.is_empty() { "no window is open" } else { "nothing fits the filter" }.into());
    }
    out.join("\n")
}

fn changes(before: &[Line], after: &[Line]) -> String {
    let old: HashMap<usize, &Line> = before.iter().map(|l| (l.number, l)).collect();
    let new: Vec<Line> = after.iter().filter(|l| old.get(&l.number) != Some(l)).cloned().collect();
    let left: Vec<&Line> = before.iter().filter(|l| !after.iter().any(|a| a.number == l.number)).collect();
    let mut out = Vec::new();
    if new.iter().any(|l| !l.out_of_view) {
        let in_view: Vec<Line> = new.into_iter().filter(|l| !l.out_of_view).collect();
        out.push(format!("done, new or changed:\n{}", listed(&in_view, None, 40)));
    }
    let closed = left.iter().filter(|l| l.text.starts_with("window "));
    out.extend(closed.map(|l| format!("closed: {} {}", l.number, l.text)));
    let gone = left.iter().filter(|l| !l.text.starts_with("window ")).count();
    if gone > 0 {
        out.push(format!("{gone} controls are gone"));
    }
    if out.is_empty() { "done, no control changed".into() } else { out.join("\n") }
}

fn rect(item: &Item) -> Result<RECT, String> {
    // SAFETY: a COM call without pointers.
    unsafe { item.element.CurrentBoundingRectangle() }.map_err(why)
}

/// A point in the control, on the desktop.
fn place(item: &Item, at: [f64; 2]) -> Result<POINT, String> {
    let r = rect(item)?;
    if r.right <= r.left || r.bottom <= r.top {
        return Err("it is out of view: scroll to it first".into());
    }
    let along = |from: i32, to: i32, share: f64| from + (f64::from(to - from - 1) * share).round() as i32;
    Ok(POINT { x: along(r.left, r.right, at[0]), y: along(r.top, r.bottom, at[1]) })
}

fn take_focus(item: &Item) {
    // SAFETY: COM calls without pointers. A control that takes no focus says no, then the keys go to the window.
    unsafe {
        let _ = item.element.SetFocus();
        if let Ok(own) = item.element.CurrentNativeWindowHandle()
            && !own.is_invalid()
            && own != item.window
            && input::focused(item.window) != own
        {
            input::focus(own);
        }
    }
}

fn press(item: &Item) -> Result<(), String> {
    let e = &item.element;
    // SAFETY: COM calls without pointers.
    let done = unsafe {
        if !e.CurrentIsEnabled().map_err(why)?.as_bool() {
            return Err("it is disabled".into());
        }
        if let Ok(p) = e.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId) {
            p.Invoke()
        } else if let Ok(p) = e.GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId) {
            p.Toggle()
        } else if let Ok(p) = e.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId) {
            p.Select()
        } else if let Ok(p) = e.GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(UIA_ExpandCollapsePatternId) {
            let open = p.CurrentExpandCollapseState().map_err(why)? == ExpandCollapseState_Expanded;
            if open { p.Collapse() } else { p.Expand() }
        } else {
            return input::click(item.window, place(item, [0.5, 0.5])?);
        }
    };
    match done {
        // It was pressed; a dialog keeps the program from answering.
        Err(e) if e.code().0 == TIMEOUT => Ok(()),
        done => done.map_err(why),
    }
}

fn write(item: &Item, value: &str) -> Result<(), String> {
    let same = |a: &str| a.replace("\r\n", "\n").replace('\r', "\n") == value.replace("\r\n", "\n");
    // SAFETY: COM calls; the string lives until they return.
    unsafe {
        if let Ok(p) = item.element.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId) {
            if p.CurrentIsReadOnly().is_ok_and(|r| r.as_bool()) {
                return Err("it is read-only".into());
            }
            if p.SetValue(&BSTR::from(value)).is_ok() {
                // Some programs say yes and do nothing.
                for _ in 0..5 {
                    if p.CurrentValue().is_ok_and(|v| same(&v.to_string())) {
                        return Ok(());
                    }
                    sleep(Duration::from_millis(60));
                }
            }
        }
    }
    take_focus(item);
    // A program that draws itself gives the focus only to a click.
    // SAFETY: as above.
    if !unsafe { item.element.CurrentHasKeyboardFocus() }.is_ok_and(|f| f.as_bool()) {
        input::click(item.window, place(item, [0.5, 0.5])?)?;
        sleep(Duration::from_millis(100));
    }
    input::keys(item.window, "ctrl+a")?;
    if value.is_empty() { input::keys(item.window, "delete") } else { input::text(item.window, value) }
}

fn scroll(item: &Item, way: &str) -> Result<(), String> {
    let (right, down) = match way {
        "up" => (0, -1),
        "down" => (0, 1),
        "left" => (-1, 0),
        "right" => (1, 0),
        _ => return Err("value is one of up, down, left, right".into()),
    };
    let amount = |n: i32| match n {
        -1 => ScrollAmount_LargeDecrement,
        1 => ScrollAmount_LargeIncrement,
        _ => ScrollAmount_NoAmount,
    };
    // SAFETY: COM calls without pointers.
    unsafe {
        if let Ok(p) = item.element.GetCurrentPatternAs::<IUIAutomationScrollPattern>(UIA_ScrollPatternId)
            && p.Scroll(amount(right), amount(down)).is_ok()
        {
            return Ok(());
        }
    }
    input::wheel(item.window, place(item, [0.5, 0.5])?, right * 3, down * 3)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(number: usize, text: &str, out_of_view: bool) -> Line {
        Line { number, text: text.into(), out_of_view }
    }

    #[test]
    fn lists_are_short_and_say_what_is_missing() {
        let lines = [line(1, "window \"A\"", false), line(2, "button \"Save\"", false), line(3, "link \"Far\"", true)];
        assert_eq!(
            listed(&lines, None, 1),
            "1 window \"A\"\n1 more: use filter or limit\n1 out of view: scroll, or use filter"
        );
        assert_eq!(listed(&lines, Some("FAR"), 80), "3 link \"Far\"");
        assert_eq!(listed(&lines, Some("zzz"), 80), "nothing fits the filter");
        assert_eq!(listed(&[], None, 80), "no window is open");
        let after = [line(1, "window \"A\"", false), line(2, "button \"Save\" disabled", false)];
        let said = changes(&lines, &after);
        assert_eq!(said, "done, new or changed:\n2 button \"Save\" disabled\n1 controls are gone");
        assert_eq!(changes(&after, &after), "done, no control changed");
        assert_eq!(changes(&after[..1], &[]), "closed: 1 window \"A\"");
    }

    #[test]
    fn programs_that_open_at_the_users_desktop_are_refused() {
        let no = |p: &str, a: &[&str]| allowed(Path::new(p), a).is_err();
        assert!(no("calc.exe", &[]) && no(r"C:\Windows\System32\notepad.exe", &[]) && no("explorer", &["C:\\"]));
        assert!(no(r"C:\Program Files\WindowsApps\x\y.exe", &[]));
        assert!(no("msedge", &["https://example.com"]) && !no(r"C:\e\msedge.exe", &["--user-data-dir=C:\\t"]));
        assert!(!no("charmap", &[]) && !no(r"C:\some\app.exe", &[]));
    }

    #[test]
    fn long_texts_become_one_short_line() {
        assert_eq!(short("a\r\n  b", 10), "a b");
        assert_eq!(short("äöüß", 2), "äö…");
    }
}
