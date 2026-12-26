//! The first start on a PC without Claude, or with nobody signed in: two steps, a click each. Anthropic's own installer and
//! Claude's own sign-in do the work, in a terminal on the page. The app never sees or keeps the login, it only asks Claude whether there is one.

use crate::{app::NO_CLAUDE, terminal::Terminal, theme, view};
use eframe::egui::{self, RichText, Ui};
use std::{
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, channel},
    thread,
};

const INSTALLER: &str = "irm https://claude.ai/install.ps1 | iex";

/// How it is done. The tests have their own.
pub struct Ways {
    pub installer: (PathBuf, Vec<String>),
    pub sign_in: Vec<String>,
    pub find: fn() -> Option<PathBuf>,
    /// `None`: it did not say.
    pub signed_in: fn(&Path) -> Option<bool>,
}

impl Default for Ways {
    fn default() -> Ways {
        // The one that comes with every Windows.
        let args = ["-NoLogo", "-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", INSTALLER];
        Ways {
            installer: ("powershell.exe".into(), args.map(str::to_owned).to_vec()),
            sign_in: ["auth", "login"].map(str::to_owned).to_vec(),
            find: || claude_link::newest().map(|c| c.exe),
            signed_in: claude_link::signed_in,
        }
    }
}

/// Whether Windows itself finds a Claude, installed in another way.
pub fn on_path() -> bool {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path).any(|d| d.join(NO_CLAUDE).symlink_metadata().is_ok())
}

pub struct Setup {
    ways: Ways,
    /// The Claude to sign in with. `None`: it has to be installed first.
    exe: Option<PathBuf>,
    /// The step at work, or what the last one said if it failed.
    screen: Option<Terminal>,
    problem: Option<String>,
    asked: Option<Receiver<Option<bool>>>,
}

/// What came of a frame.
#[derive(Debug, PartialEq)]
pub enum Now {
    Open,
    /// All is there, or the user wants to go on without it.
    Closed,
}

impl Setup {
    pub fn new(exe: Option<PathBuf>, ways: Ways) -> Setup {
        Setup { ways, exe, screen: None, problem: None, asked: None }
    }

    pub fn exe(&self) -> Option<&PathBuf> {
        self.exe.as_ref()
    }

    /// A step is at work: a bad moment to restart the app.
    pub fn works(&self) -> bool {
        self.asked.is_some() || self.screen.as_ref().is_some_and(|s| !s.ended())
    }

    fn run(&mut self, ctx: &egui::Context) {
        let (exe, args) = match &self.exe {
            None => (&self.ways.installer.0, &self.ways.installer.1),
            Some(exe) => (exe, &self.ways.sign_in),
        };
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let home = std::env::home_dir().filter(|h| h.is_dir()).unwrap_or_else(std::env::temp_dir);
        // Not in the keeper: it ends with the window.
        match Terminal::start(ctx, None, exe, &args, &home, &[]) {
            Ok(t) => (self.screen, self.problem) = (Some(t), None),
            Err(e) => (self.screen, self.problem) = (None, Some(format!("It did not start: {e}"))),
        }
    }

    /// Goes on when a step has ended.
    fn follow(&mut self, ctx: &egui::Context) -> Now {
        if let Some(answer) = &self.asked {
            let Ok(answer) = answer.try_recv() else { return Now::Open };
            self.asked = None;
            // A Claude that does not answer this question any more must not lock anybody out.
            if answer != Some(false) {
                return Now::Closed;
            }
            // Also after the installation: then it is simply the next step.
            if self.screen.is_some() {
                self.problem = Some("Nobody is signed in yet. What Claude said is below. You can try again.".into());
            }
        } else if self.problem.is_none() && self.screen.as_ref().is_some_and(Terminal::ended) {
            if self.exe.is_none() {
                let Some(exe) = (self.ways.find)() else {
                    let text = "Claude was not installed. What the installer said is below. Is the internet there? You can try again.";
                    self.problem = Some(text.into());
                    return Now::Open;
                };
                (self.exe, self.screen) = (Some(exe), None);
            }
            self.ask(ctx);
        }
        Now::Open
    }

    fn ask(&mut self, ctx: &egui::Context) {
        let Some(exe) = self.exe.clone() else { return };
        let ((tx, rx), ctx, ask) = (channel(), ctx.clone(), self.ways.signed_in);
        self.asked = Some(rx);
        thread::spawn(move || {
            let _ = tx.send(ask(&exe));
            ctx.request_repaint();
        });
    }

    pub fn show(&mut self, ui: &mut Ui) -> Now {
        if self.follow(ui.ctx()) == Now::Closed {
            return Now::Closed;
        }
        let mut now = Now::Open;
        egui::CentralPanel::default().show(ui, |ui| view::centred(ui, |ui| now = self.page(ui)));
        now
    }

    fn page(&mut self, ui: &mut Ui) -> Now {
        let (installed, works) = (self.exe.is_some(), self.works());
        ui.add_space((ui.available_height() * 0.08).min(60.0));
        ui.label(RichText::new("Welcome to Claude HUD").heading().strong().color(theme::accent()));
        ui.label("This app works with Claude Code, made by Anthropic. It needs two things, only once.");
        ui.add_space(14.0);
        let mut run = step(
            ui,
            "1.  Install Claude",
            "Install Claude",
            installed,
            !works,
            "Gets Claude Code from claude.ai with Anthropic's own installer. That is a large download and can take some minutes.",
        );
        ui.add_space(14.0);
        run |= step(
            ui,
            "2.  Sign in",
            "Sign in",
            false,
            installed && !works,
            "Opens Claude's own page in your browser. This app does not see or keep your login. You need a Claude account with \
             Claude Code in its plan.",
        );
        ui.add_space(14.0);
        if run {
            self.run(ui.ctx());
        }
        if let Some(why) = &self.problem {
            ui.label(RichText::new(why).color(theme::bad()));
        } else if self.works() {
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new().size(14.0));
                ui.label(match (&self.exe, &self.asked) {
                    (None, _) => "Claude is being installed. The installer can be silent for some minutes.",
                    (_, Some(_)) => "Looking whether you are signed in",
                    _ => {
                        "Go on in your browser. If it shows a code, copy it and paste it here with Ctrl+V, then Enter."
                    }
                });
            });
        }
        let mut now = Now::Open;
        let stop = self.screen.is_some() && self.works();
        ui.horizontal(|ui| {
            if stop && ui.button(RichText::new("Stop").color(theme::bad())).clicked() {
                (self.screen, self.asked) = (None, None);
            }
            if ui.button("Not now").on_hover_text("Opens the app. This page comes back when Claude is needed").clicked()
            {
                now = Now::Closed;
            }
        });
        if let Some(screen) = &mut self.screen {
            ui.add_space(8.0);
            let size = egui::vec2(ui.available_width(), ui.available_height().clamp(60.0, 300.0));
            ui.allocate_ui(size, |ui| screen.show(ui));
        }
        now
    }
}

/// `true`: its button was clicked.
fn step(ui: &mut Ui, title: &str, button: &str, done: bool, can: bool, about: &str) -> bool {
    ui.horizontal(|ui| {
        ui.label(RichText::new(title).strong().color(theme::accent()));
        if done {
            ui.label(RichText::new("✔ done").color(theme::good()));
        }
    });
    ui.label(RichText::new(about).color(theme::dim()));
    !done && ui.add_enabled(can, egui::Button::new(button)).clicked()
}
