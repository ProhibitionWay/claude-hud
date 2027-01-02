//! Claude HUD: `claude-hud [folder ...] [--model M] [--say TEXT] [--file FILE] [--terminal COMMAND] [--page] [--settings] [--commands] [--demo] [--home FOLDER] [--shot FILE.png] [-- options for claude]`.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod alert;
mod alone;
mod app;
mod assets;
mod attach;
mod autorun;
mod away;
mod changes;
mod chat;
mod checks;
mod cleanup;
mod commands;
mod find;
mod fold;
mod form;
mod fresh;
mod gauges;
mod global;
mod history;
mod intro;
mod live;
mod marks;
mod notify;
mod options;
mod parked;
mod phone;
mod plain;
mod queue;
mod release;
mod review;
mod rewind;
mod rules;
mod screen;
mod secure;
mod select;
mod servers;
mod settings;
mod setup;
mod shell;
mod spell;
mod table;
mod terminal;
#[cfg(test)]
mod tests;
mod tidy;
mod timed;
mod timers;
mod todos;
mod turns;
mod view;
mod watch;
mod whatsnew;
mod window;
mod working;

use app::Start;
use claude_link::keep::Keep;
use claude_looks::{clawd, face, icon, jarvis, season, theme, vector};
use std::{
    path::PathBuf,
    sync::{Arc, atomic::AtomicBool},
};
use window::{Kept, Restart, Window};

const HELP: &str = concat!(
    "Claude HUD ",
    env!("CARGO_PKG_VERSION"),
    ", a window for Claude Code.\n\
    claude-hud [folder ...] [--model M] [--say TEXT] [--file FILE] [--terminal COMMAND] [--page] [--settings] [--commands] [--demo] \
    [--home FOLDER] [--shot FILE.png] [-- options for claude]\n\
    claude-hud --hardware: what is in this PC and which models could make assets on it, no window\n\
    claude-hud --check-assets [FOLDER]: compares the workflows with the ComfyUI that was set up, makes nothing\n\
    claude-hud --make-asset FOLDER TOOL JSON: one asset into this folder, as Claude would, such as make_picture\n\
    Each of the others opens a window. For a try beside the owner's app: --home with an empty folder, which gets its own settings.\n"
);

fn main() -> eframe::Result {
    // Claude starts us again this way, for its `look` and `window_` tools; the second is that server's helper.
    match std::env::args().nth(1).as_deref() {
        Some("--look-server") => {
            if let Ok(exe) = std::env::current_exe() {
                // Claude starts it in the folder of the project.
                let keep = std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("claude-hud"));
                let code = std::env::current_dir().ok().zip(keep).and_then(|(d, k)| claude_media::Code::open(&d, &k));
                // Only in projects where the owner switched it on: `App::given_tools`.
                let mut args = std::env::args_os().skip(2);
                let root = args.next().filter(|a| a == "--assets").and_then(|_| args.next()).map(PathBuf::from);
                let here = std::env::current_dir().ok();
                let studio = root.zip(here).and_then(|(r, d)| claude_media::assets::Studio::open(&r, &d));
                let _ = claude_media::serve(std::io::stdin().lock(), std::io::stdout(), &exe, code, studio.as_ref());
            }
            return Ok(());
        }
        // Holds the conversations: `docs/KEEPER.md`.
        Some("--keep") => {
            claude_link::judge_with(fresh::judge);
            if let Some(pipe) = std::env::args().nth(2) {
                let (tx, clicks) = std::sync::mpsc::channel();
                let tray = claude_link::tray::Tray::new(icon::drawn, tx);
                let show = |now: claude_link::tray::Status| tray.iter().for_each(|t| t.show(now.clone()));
                let idle = std::time::Duration::from_secs(10);
                let _ = claude_link::keeper::keep_shown(&pipe, alone::decide, idle, &clicks, show);
            }
            return Ok(());
        }
        // The keeper asks the installed app what to tell Claude: `fresh.rs`.
        Some("--judge") => {
            let _ = fresh::serve(std::io::stdin().lock(), std::io::stdout());
            return Ok(());
        }
        // Claude runs it to wait for the turn of a project: `turns.rs`.
        Some("--wait-turn") => {
            let mut args = std::env::args_os().skip(2).map(PathBuf::from);
            if let (Some(home), Some(project)) = (args.next(), args.next()) {
                let what = args.next().unwrap_or_default().to_string_lossy().into_owned();
                let alone = args.next().unwrap_or_default().to_string_lossy().into_owned();
                use std::io::Write;
                let _ = writeln!(std::io::stdout(), "{}", turns::wait(home, &project, &what, &alone));
            }
            return Ok(());
        }
        // Claude keeps the TODOs of a project with it: `tidy.rs`.
        Some("--todo") => {
            let mut args = std::env::args_os().skip(2);
            if let (Some(home), Some(project)) = (args.next(), args.next()) {
                let words: Vec<String> = args.map(|a| a.to_string_lossy().into_owned()).collect();
                let mut input = String::new();
                use std::io::{Read, Write};
                if matches!(words.first().map(String::as_str), Some("add" | "checked")) {
                    let _ = std::io::stdin().read_to_string(&mut input);
                }
                let said = tidy::command(home.into(), &PathBuf::from(project), &words, &input);
                let _ = writeln!(std::io::stdout(), "{said}");
            }
            return Ok(());
        }
        // A hook for a Claude outside the app: `--turn-hook <folder of the settings> [<project>]`.
        Some("--turn-hook") => {
            let mut args = std::env::args_os().skip(2).map(PathBuf::from);
            let given = serde_json::from_reader::<_, serde_json::Value>(std::io::stdin()).unwrap_or_default();
            let folder = || std::env::var_os("CLAUDE_PROJECT_DIR").map(PathBuf::from);
            let home = args.next();
            let project = args.next().or_else(folder).or_else(|| given["cwd"].as_str().map(PathBuf::from));
            if let (Some(home), Some(project)) = (home, project)
                && let Some(answer) = turns::hook(home, &project, &given)
            {
                use std::io::Write;
                let _ = writeln!(std::io::stdout(), "{answer}");
            }
            return Ok(());
        }
        // What this PC could make pictures, videos, 3D models and sounds with. Only looks and tells: `docs/ASSETS.md`.
        Some("--hardware") => {
            use std::io::Write;
            let specs = claude_media::assets::look();
            let _ = write!(std::io::stdout(), "{specs}\n{}", claude_media::assets::pick(&specs));
            return Ok(());
        }
        // By hand: whether every workflow fits the ComfyUI that was set up, and one asset without Claude. `docs/ASSETS.md`.
        Some(what @ ("--check-assets" | "--make-asset")) => {
            std::process::exit(assets::by_hand(what == "--check-assets", std::env::args().skip(2).collect()));
        }
        Some("--desk-helper") => {
            claude_media::desk_helper();
            return Ok(());
        }
        _ => {}
    }
    // SAFETY: nothing else runs yet.
    unsafe { claude_link::leave_parent_session() };
    claude_link::judge_with(fresh::judge);
    let mut start = Start::default();
    // Asked now: once the file has another name, Windows may tell that one.
    let own = std::env::current_exe().ok();
    own.iter().for_each(|exe| fresh::installed(exe.clone()));
    let mut again: Option<app::Again> = None;
    let mut folders = Vec::new();
    let mut home: Option<PathBuf> = None;
    let mut look = None;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--model" => start.model = args.next(),
            "--say" => start.say = args.next(),
            "--file" => start.files.extend(args.next().and_then(|f| std::path::absolute(f).ok())),
            "--terminal" => start.terminal = args.next(),
            "--page" => start.page = true,
            "--settings" => start.settings = true,
            // For a picture of the page.
            "--setup" => start.setup = Some(true),
            "--commands" => start.commands = true,
            "--demo" => start.demo = true,
            // Its own settings and keeper, for checks beside the owner's app.
            "--home" => home = args.next().and_then(|d| std::path::absolute(d).ok()),
            // From the version before, see `renew.rs`: with the focus, on the screen, or down at the taskbar.
            "--again" => {
                let how = args.next().unwrap_or_default();
                again = Some(app::Again { front: how == "front", minimized: how == "minimized", ..Default::default() });
            }
            // For pictures: `terminal`, `jarvis`.
            "--look" => look = args.next(),
            "--narrow" => start.narrow = true,
            "--assets" => start.assets = true,
            "--short" => start.short = true,
            // Shows its button and opens it.
            "--secure-chat" => start.secure = Some(true),
            // For pictures: the start on its way into the place of Jarvis, 0 to 1.
            "--landing" => start.landing = args.next().and_then(|t| t.parse().ok()),
            "--shot" => start.shot = args.next().map(PathBuf::from),
            "--" => start.extra_args = args.by_ref().collect(),
            // Else a Claude that tries `--help` opens a second window with the owner's settings and conversations.
            _ if a.starts_with('-') || a == "/?" => {
                use std::io::Write;
                let asked = matches!(a.as_str(), "--help" | "-h" | "/?" | "--version" | "-V");
                let wrong =
                    if asked { String::new() } else { format!("There is no option {a}. No window was opened.\n") };
                let _ = write!(std::io::stdout(), "{wrong}{HELP}");
                std::process::exit(if asked { 0 } else { 2 });
            }
            _ => folders.push(PathBuf::from(a)),
        }
    }
    // A picture is for a check, which must leave nothing behind. Without a keeper the conversations end with the window.
    start.host = if start.shot.is_none() { claude_link::Host::of_this_user().ok() } else { None };
    // For the icon by the clock, which can open the app again.
    let same = home.iter().flat_map(|d| ["--home".to_owned(), d.to_string_lossy().into_owned()]).collect::<Vec<_>>();
    if let (Some(home), Some(host)) = (&home, &mut start.host) {
        let name: String = home.to_string_lossy().chars().filter(char::is_ascii_alphanumeric).collect();
        host.pipe = format!("{}-{name}", host.pipe);
    }
    // With admin rights ourselves all projects have them, and there is nothing to ask.
    start.admin = start.host.as_ref().filter(|_| !claude_link::elevated()).map(claude_link::Host::admin);
    // From the keeper's copy: a conversation that goes on would keep our own exe from being replaced.
    let exe = start.host.as_ref().map(|h| h.exe.clone()).or_else(|| std::env::current_exe().ok());
    start.tools = exe.map(|exe| {
        let look = serde_json::json!({"command": exe, "args": ["--look-server"], "alwaysLoad": true});
        serde_json::json!({"mcpServers": {"hud": look}}).to_string()
    });
    // Not for a check: it would show up on the owner's phone.
    start.remote = start.shot.is_none();
    // Without a keeper the conversations would end with the window.
    start.own = own.clone().filter(|_| start.host.is_some());
    if let Some(own) = own.clone().filter(|_| start.shot.is_none()) {
        release::clean_up(own);
    }
    let (next, host, to_icon) = (start.next.clone(), start.host.clone(), same.clone());
    let hosts: Vec<_> = start.host.iter().chain(&start.admin).cloned().collect();
    let host_here = host.clone();
    let store = home.clone().map_or_else(settings::Store::of_this_user, |d| settings::Store(Some(d)));
    let direct3d = store.direct3d();
    let front = again.as_ref().is_none_or(|a| a.front);
    let options = eframe::NativeOptions {
        persistence_path: home.as_ref().map(|d| d.join("app.ron")),
        viewport: theme::window().with_title(window::TITLE).with_inner_size([1200.0, 800.0]).with_active(front),
        renderer: if direct3d { eframe::Renderer::Wgpu } else { eframe::Renderer::Glow },
        ..Default::default()
    };
    let store_here = store.clone();
    let done = eframe::run_native(
        "claude-hud",
        options,
        Box::new(move |cc| {
            // Without an installed Claude the start fails, and the window says so.
            // The last version that passed the check; on the very first run the newest, while it is being checked.
            start.updater = claude_link::Updater::of_this_user();
            let good = claude_link::Updater::of_this_user().and_then(|u| u.known().good);
            start.exe = good.or_else(claude_link::newest).map_or_else(|| app::NO_CLAUDE.into(), |c| c.exe);
            if start.shot.is_none() {
                start.setup.get_or_insert(false);
            }
            let text = |key| cc.storage.and_then(|s| s.get_string(key)).unwrap_or_default();
            // Until v0.23 "nothing" was the default and saved without a choice, so it does not count.
            let restart = Some(text("reopen")).filter(|r| !r.is_empty());
            let restart = restart.unwrap_or_else(|| text("restart").replace("nothing", ""));
            let (restart, last) = (Restart::read(&restart), Kept::read(&text("projects")));
            // A first message needs a project: the last one, if none was named.
            let needed = start.demo || start.say.is_some() || start.terminal.is_some() || !start.files.is_empty();
            let before = last.projects.get(last.active).map(|p| p.0.clone());
            folders.retain(|d| d.is_dir());
            if folders.is_empty() && needed {
                let before = before.filter(|d| d.is_dir()).or_else(|| history::projects().into_iter().next());
                folders.extend(before.or_else(std::env::home_dir));
            }
            let known = cc.storage.and_then(|s| s.get_string("terminal_commands")).unwrap_or_default();
            start.terminal_commands = known.split_whitespace().map(str::to_owned).collect();
            start.store = store_here;
            start.direct3d = direct3d;
            start.defaults = start.store.defaults().unwrap_or_else(|| {
                // Until v0.18 the detail was one for all projects.
                let detail = text("detail");
                let detail = chat::Detail::ALL.into_iter().find(|d| d.name() == detail);
                settings::Choices { detail, ..settings::Choices::default() }
            });
            start.place = Some(PathBuf::from(text("place"))).filter(|p| p.is_dir());
            // Not in the way of a picture or a first message.
            let quick = start.shot.is_some() || start.say.is_some();
            start.intro = cc.storage.and_then(|s| s.get_string("intro")).as_deref() != Some("false");
            start.skip_intro = quick || again.is_some();
            start.flat_jarvis = text("jarvis_3d") == "false";
            start.flat_clawd = text("clawd_3d") == "false";
            start.flat_cyber = text("cyber_3d") == "false";
            start.look = theme::Look::read(&look.unwrap_or_else(|| text("look")));
            start.renew = cc.storage.and_then(|s| s.get_string("renew")).as_deref() != Some("false");
            start.again = again.map(|a| app::Again { drafts: window::drafts(&text("drafts")), ..a });
            start.stop_on_close = cc.storage.and_then(|s| s.get_string("keep_running")).as_deref() == Some("false");
            start.no_suggestions = cc.storage.and_then(|s| s.get_string("suggestions")).as_deref() == Some("false");
            start.no_away = cc.storage.and_then(|s| s.get_string("away")).as_deref() == Some("false");
            start.no_idle_send = text("idle_send") == "false";
            start.no_hold = text("hold_still") == "false";
            start.no_copy = text("copy_selected") == "false";
            start.no_marks = text("marks") == "false";
            start.no_todos = text("todos") == "false";
            start.no_news = text("whats_new") == "false";
            start.no_list = text("working_on") == "false";
            start.spelling = text("spelling") == "true";
            start.no_spell_hold = text("spell_hold") == "false";
            // Not for a picture or the demo.
            start.makes_todos = start.shot.is_none() && !start.demo;
            start.work_list = true;
            view::set_volume(text("volume").parse().ok().filter(|v: &f32| v.is_finite()).unwrap_or(1.0));
            let many = |key: &'static str, first: usize| text(key).parse().unwrap_or(first);
            let first = Keep::default();
            start.keep = Keep { text: many("keep_text", first.text), pictures: many("keep_pictures", first.pictures) };
            start.narrow |= text("narrow") == "true";
            start.assets |= text("assets") == "true";
            start.short |= text("short") == "true";
            start.talk |= text("talk") == "true";
            let home = std::env::var_os("USERPROFILE").map(PathBuf::from);
            start.whisper = home.and_then(|h| claude_media::Whisper::find(&h.join("Tools").join("whisper")));
            if start.secure.is_none() && text("secure_chat") == "true" {
                // As it was left, also after a restart.
                start.secure = Some(text("secure_open") == "true");
            }
            start.never_send = text("never_send");
            start.secure_at = text("secure_at").parse().unwrap_or_default();
            start.global_relay = text("global_relay");
            start.global = match text("global_chat").as_str() {
                "hidden" => Some(false),
                "open" => Some(true),
                _ => None,
            };
            season::watch();
            // Not for a picture, and only for an app that can go over into a new exe.
            start.news = start.own.is_some() && start.shot.is_none();
            start.source = start.own.as_deref().filter(|_| start.news).and_then(release::source);
            start.self_update = text("self_update") == "true";
            start.make_assets = text("make_assets") == "true";
            start.assets_folder = Some(text("assets_folder")).filter(|t| !t.is_empty()).map(PathBuf::from);
            start.news_every = release::every(&text("news_every"));
            start.hidden_release = text("hidden_release");
            start.jarvis = cc.storage.and_then(|s| s.get_string("jarvis")).as_deref() != Some("false") || start.demo;
            let notify = cc.storage.and_then(|s| s.get_string("notify"));
            start.notify = notify.map(|n| notify::Notify::read(&n)).unwrap_or_default();
            let play_alert = text("play_alert");
            start.chat_list = cc.storage.and_then(|s| s.get_string("chat_list")).as_deref() == Some("true");
            start.commands |= cc.storage.and_then(|s| s.get_string("commands")).as_deref() == Some("true");
            // Saved with the settings: a debug run would leave its red boxes to the release build.
            cc.egui_ctx.options_mut(|o| o.warn_on_id_clash = cfg!(debug_assertions));
            let host = host_here.clone();
            let mut window = Window::new(&cc.egui_ctx, start, restart, last, folders);
            window.alert.wishes = alert::Wishes::read(&play_alert);
            if let (Some(host), Ok(exe)) = (host, std::env::current_exe()) {
                host.here(exe, to_icon, Arc::new(AtomicBool::new(true)), window.worn.clone(), window.on_click());
            }
            Ok(Box::new(window))
        }),
    );
    // No Direct3D 12 here: back to OpenGL, in a process of its own, as a window can be made only once in each.
    if direct3d && done.is_err() && store.keep_direct3d(false).is_ok() {
        let args: Vec<String> = std::env::args().skip(1).collect();
        if own.is_some_and(|exe| claude_link::renew::start(&exe, &args).is_ok()) {
            return Ok(());
        }
        return done;
    }
    // All is saved and the window is gone.
    store.quitting("the window is gone");
    let next = next.lock().ok().and_then(|mut n| n.take());
    if let (Some(next), Some(exe), true) = (next, own, host.is_some()) {
        // The keeper needs a moment to see that we let go.
        let end = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while std::time::Instant::now() < end
            && hosts.iter().any(|h| h.list().iter().any(|k| k.taken) || h.consoles().iter().any(|k| k.taken))
        {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let how = if next.front {
            "front"
        } else if next.minimized {
            "minimized"
        } else {
            "behind"
        };
        let args: Vec<String> = same.into_iter().chain(["--again".to_owned(), how.to_owned()]).collect();
        // It was there and started a moment ago; if it is gone, the icon by the clock still opens the app.
        let _ = claude_link::renew::start(&exe, &args);
        store.quitting("the new version is started");
    }
    // What is left is Windows ending the process.
    store.quitting("ends now");
    if done.is_ok() {
        claude_link::end_at_once();
    }
    done
}
