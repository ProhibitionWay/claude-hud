//! "Asset generation" in the settings: off at first, and what this PC could make once it is on. `docs/ASSETS.md`.
//! While it is off, not even the hardware is looked at.

mod get;

use crate::{screen::switch, settings, theme};
use claude_media::assets::{
    Choice, Maker, Plan, Repair, Specs, Terms, UNKNOWN, engine, look, metered, pick, repair, windows_build,
};
use eframe::egui::{self, RichText, Ui};
use get::{Now, Order, Setup};
use std::{
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, channel},
    thread,
    time::{Duration, Instant},
};

const GIB: f64 = (1_u64 << 30) as f64;

#[derive(Default)]
pub struct Assets {
    /// What was found. Read again with "Check again": drives fill up.
    pub found: Option<(Specs, Plan)>,
    looking: Option<Receiver<(Specs, Plan)>>,
    pub setup: Setup,
    asks: Option<Asks>,
    /// The question was just opened: it comes into sight.
    opened: bool,
    /// The internet here may cost by the amount: asked when the question is opened.
    metered: bool,
    /// Whether something of the setup is in the folder, and whether it is all. Looked at once a second, while the page is open.
    there: Option<(Instant, bool, bool)>,
    /// How our repair of ComfyUI is doing. Looked at with `there`.
    repair: Option<Repair>,
    /// In place of the real folder of the drive.
    #[cfg(test)]
    pub instead: Option<PathBuf>,
}

/// What the owner has to confirm first.
#[derive(Clone, Copy, PartialEq)]
enum Asks {
    Install,
    Remove,
}

impl Assets {
    fn look(&mut self, ctx: &egui::Context) {
        let ((tx, rx), ctx) = (channel(), ctx.clone());
        self.looking = Some(rx);
        thread::spawn(move || {
            let specs = look();
            let plan = pick(&specs);
            let _ = tx.send((specs, plan));
            ctx.request_repaint();
        });
    }

    /// `folder`: where the setup put it, once it was started.
    pub fn show(&mut self, ui: &mut Ui, on: &mut bool, folder: &mut Option<PathBuf>) {
        let text = "Pictures, videos, 3D models, sound effects and music, made on this PC by free models that ComfyUI runs. Switching \
                    it on only shows what your hardware can do. Nothing is downloaded before you press the button for it and agree.";
        switch(ui, on, "Let Claude make assets on this PC", text);
        if !*on {
            self.setup.stop();
            (self.found, self.looking) = (None, None);
            // What was installed is not forgotten: it takes a lot of room.
            if let Some(root) = folder.clone()
                && (self.look_there(&root).0 || self.setup.now() != Now::Nothing)
            {
                self.installed(ui, &root, folder);
            }
            return;
        }
        if let Some(rx) = &self.looking {
            match rx.try_recv() {
                Ok(found) => (self.found, self.looking) = (Some(found), None),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.looking = None,
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
        } else if self.found.is_none() {
            self.look(ui.ctx());
        }
        let Some((specs, plan)) = &self.found else {
            ui.spinner();
            return;
        };
        ui.add_space(4.0);
        ui.label(RichText::new("This PC").strong());
        for line in hardware(specs, plan) {
            ui.label(line);
        }
        ui.add_space(8.0);
        ui.label(RichText::new("The best models that fit").strong());
        let maker = plan.gpu.as_ref().and_then(|g| g.card).map(|c| c.maker);
        for choice in &plan.choices {
            one(ui, choice, maker);
        }
        let again = ui.horizontal_wrapped(|ui| {
            if plan.bytes > 0 {
                let on = plan.drive.as_ref().map_or(String::new(), |d| format!(" on drive {}:", d.letter));
                ui.label(format!("Together with ComfyUI about {:.0} GB{on}.", plan.bytes as f64 / 1e9));
            }
            ui.button("Check again").clicked()
        });
        let text = "The needs of most models are estimates. None of them was tried on every PC.";
        ui.label(RichText::new(text).small().color(theme::warn()));
        ui.add_space(8.0);
        let plan = plan.clone();
        if again.inner {
            self.look(ui.ctx());
        }
        self.set_up(ui, &plan, folder);
    }

    fn look_there(&mut self, root: &Path) -> (bool, bool) {
        if self.there.is_none_or(|t| t.0.elapsed() > Duration::from_secs(1)) {
            self.there = Some((Instant::now(), get::is_there(root), get::is_done(root)));
            self.repair = Some(repair(root));
        }
        self.there.map_or((false, false), |t| (t.1, t.2))
    }

    /// The folder with all that is needed to make assets, if the owner has switched it on and the setup is done.
    pub fn ready(&mut self, on: bool, folder: Option<&Path>) -> Option<PathBuf> {
        let root = folder.filter(|_| on)?;
        self.look_there(root).1.then(|| root.to_owned())
    }

    /// The button of the setup, and what comes after it.
    fn set_up(&mut self, ui: &mut Ui, plan: &Plan, folder: &mut Option<PathBuf>) {
        if plan.bytes == 0 {
            return;
        }
        let maker = plan.gpu.as_ref().and_then(|g| g.card).map(|c| c.maker);
        let Some(drive) = &plan.drive else { return };
        let usual = get::folder(drive.letter);
        #[cfg(test)]
        let usual = self.instead.clone().unwrap_or(usual);
        let root = folder.clone().unwrap_or(usual);
        let (there, done) = self.look_there(&root);
        // Set up by another copy of the app: `ready` has to know where.
        if done && folder.is_none() {
            *folder = Some(root.clone());
        }
        if there || self.setup.now() != Now::Nothing {
            self.installed(ui, &root, folder);
        }
        if done || self.setup.works() || self.asks == Some(Asks::Remove) {
            return;
        }
        if maker == Some(Maker::Amd) && windows_build() < 22_000 {
            ui.label("ComfyUI needs Windows 11 for graphics cards of AMD.");
            return;
        }
        if self.asks != Some(Asks::Install) {
            let text = if there { "Continue the setup..." } else { "Set up..." };
            if ui.button(text).clicked() {
                self.asks = Some(Asks::Install);
                self.opened = true;
                self.metered = metered();
            }
            return;
        }
        let engine = engine(maker);
        let bytes = engine.bytes + plan.files().iter().map(|f| f.bytes).sum::<u64>();
        let asked = ui.group(|ui| {
            ui.label(RichText::new("Before you agree").color(theme::accent()));
            ui.label(format!(
                "It downloads {:.0} GB from github.com and huggingface.co: ComfyUI {} and the models above. Installed, it takes about \
                 {:.0} GB in {}.",
                bytes as f64 / 1e9,
                engine.version,
                plan.bytes as f64 / 1e9,
                root.display()
            ));
            // Windows often does not know it: a phone's hotspot or a hotel looks like any other Wi-Fi.
            let (text, color) = if self.metered {
                ("Windows calls your internet connection metered: this download may cost you a lot, or use up your limit.", theme::warn())
            } else {
                ("Better not on mobile data or another connection with a limit.", theme::dim())
            };
            ui.label(RichText::new(text).color(color));
            ui.label("Each file is checked. You can stop at any time and go on later, and remove all of it again here.");
            for model in plan.choices.iter().filter_map(|c| c.model) {
                let (Terms::Free(text) | Terms::Condition(text)) = model.terms;
                ui.label(RichText::new(format!("{}: {text}", model.name)).small());
            }
            ui.label(RichText::new("ComfyUI: GPL-3.0").small());
            ui.horizontal(|ui| {
                if ui.button("I agree to the licenses, download").clicked() {
                    self.asks = None;
                    self.there = None;
                    *folder = Some(root.clone());
                    let ctx = ui.ctx().clone();
                    let mut order = Order::new(plan, engine, root.clone());
                    if cfg!(test) {
                        // No test may ever load the real ones.
                        order.from = "=file";
                    }
                    self.setup.start(order, move || ctx.request_repaint());
                }
                if ui.button("Cancel").clicked() {
                    self.asks = None;
                }
            });
        });
        if std::mem::take(&mut self.opened) {
            asked.response.scroll_to_me(None);
        }
    }

    /// How the setup is doing, and the way to take it away again.
    fn installed(&mut self, ui: &mut Ui, root: &Path, folder: &mut Option<PathBuf>) {
        let (there, done) = self.look_there(root);
        match self.setup.now() {
            Now::Works { what, done, all } => {
                if all > 0 {
                    let gb = |n: u64| n as f64 / 1e9;
                    let text = format!("{:.1} of {:.1} GB", gb(done), gb(all));
                    ui.add(egui::ProgressBar::new(done as f32 / all as f32).desired_width(320.0).text(text));
                }
                ui.horizontal_wrapped(|ui| {
                    ui.spinner();
                    ui.label(what);
                    if all > 0 && ui.button("Stop").clicked() {
                        self.setup.stop();
                    }
                });
                self.there = None;
                return;
            }
            Now::Failed(why) => {
                ui.label(RichText::new(why).color(theme::bad()));
            }
            Now::Stopped => {
                ui.label("Stopped. What was downloaded is kept.");
            }
            Now::Nothing | Now::Done => {}
        }
        if !there {
            return;
        }
        if done {
            ui.label(RichText::new(format!("Set up in {}", root.display())).color(theme::good()));
            if self.repair == Some(Repair::Unknown) {
                ui.label(RichText::new(UNKNOWN).color(theme::warn()));
            }
            ui.label("Now switch it on for a project: Project settings, Asset generation.");
        } else if self.setup.now() == Now::Nothing {
            ui.label(format!("The setup in {} is not finished.", root.display()));
        }
        if self.asks != Some(Asks::Remove) {
            if self.asks.is_none() && ui.button("Remove all of it...").clicked() {
                self.asks = Some(Asks::Remove);
            }
            return;
        }
        ui.label(format!(
            "ComfyUI with all that is in its folder, and the models, are deleted for good from {}.",
            root.display()
        ));
        ui.horizontal(|ui| {
            if ui.button("Delete it").clicked() {
                (self.asks, self.there, *folder) = (None, None, Some(root.to_owned()));
                let ctx = ui.ctx().clone();
                self.setup.remove(root.to_owned(), move || ctx.request_repaint());
            }
            if ui.button("Keep it").clicked() {
                self.asks = None;
            }
        });
    }
}

/// For the command line: says on it how far it is, and nobody stops it but Ctrl+C.
#[derive(Default)]
struct Told(std::sync::Mutex<String>);

impl claude_media::assets::Watch for Told {
    fn go_on(&self) -> Result<(), String> {
        Ok(())
    }

    fn say(&self, what: &str) {
        // Without the seconds, so each step comes once.
        let step = what.split(',').next().unwrap_or_default();
        let mut last = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if *last != step {
            step.clone_into(&mut last);
            tell(step);
        }
    }
}

/// A window program has no output of its own if nobody reads it, so a failure to write is no matter.
fn tell(text: &str) {
    use std::io::Write;
    let _ = writeln!(std::io::stdout(), "{text}");
}

/// `--check-assets [folder]` and `--make-asset <folder> <tool> <json>`. The result is what the program ends with.
pub fn by_hand(checks: bool, args: Vec<String>) -> i32 {
    let mut args = args.into_iter();
    let folder = args.next().map(PathBuf::from);
    let done = if checks {
        // Without a folder: wherever the setup may have put it.
        let drives = ('C'..='Z').map(get::folder).find(|f| get::is_done(f));
        let root = folder.or(drives).ok_or("Nothing is set up on this PC.".to_owned());
        root.and_then(|root| claude_media::assets::check(&root, &Told::default())).map(|found| {
            for (name, wrong) in &found {
                tell(&format!("{}  {name}", if wrong.is_empty() { "ok   " } else { "WRONG" }));
                wrong.iter().for_each(|w| tell(&format!("         {w}")));
            }
            i32::from(found.iter().any(|f| !f.1.is_empty()))
        })
    } else {
        folder.zip(args.next()).zip(args.next()).ok_or("It wants a folder, a tool and JSON.".to_owned()).and_then(
            |((root, tool), json)| {
                let wish = serde_json::from_str(&json).map_err(|e| format!("The JSON can't be read: {e}"))?;
                let here = std::env::current_dir().map_err(|e| e.to_string())?;
                let studio = claude_media::assets::Studio::open(&root, &here).ok_or("That folder is not set up.")?;
                let made = studio.call(&tool, &wish, &Told::default())?;
                let texts = made["content"].as_array().into_iter().flatten().filter_map(|c| c["text"].as_str());
                texts.for_each(tell);
                Ok(0)
            },
        )
    };
    done.unwrap_or_else(|why| {
        tell(&why);
        1
    })
}

/// What counts for the choice, in one line each.
fn hardware(specs: &Specs, plan: &Plan) -> Vec<String> {
    let card = match &plan.gpu {
        Some(g) => format!("{}, {:.1} GB of its own memory", g.name, g.vram as f64 / GIB),
        None => "No graphics card that ComfyUI supports".to_owned(),
    };
    let cpu = format!("{}, {} cores", specs.cpu.name, specs.cpu.cores);
    let mut all = vec![card, cpu, format!("{:.1} GB of memory", specs.ram as f64 / GIB)];
    all.extend(plan.drive.as_ref().map(|d| format!("{:.0} GB free on drive {}:", d.free as f64 / 1e9, d.letter)));
    all
}

fn one(ui: &mut Ui, choice: &Choice, maker: Option<Maker>) {
    let kind = settings::name(ui, choice.kind.name()).color(theme::accent());
    let Some(model) = choice.model else {
        ui.horizontal_wrapped(|ui| {
            ui.label(kind);
            ui.label("Not on this PC");
        });
        let why = choice.better.last().map(|b| (b.1.to_string(), theme::dim()));
        return below(ui, why.into_iter().collect());
    };
    let size = model.files.iter().map(|f| f.bytes).sum::<u64>() as f64 / 1e9;
    ui.horizontal_wrapped(|ui| {
        ui.label(kind);
        ui.label(format!("{}, {size:.1} GB", model.name));
    });
    let mut lines = vec![(model.makes.to_owned(), theme::dim())];
    // To be read before anything is installed, so not only under the mouse.
    if let Terms::Condition(text) = model.terms {
        lines.push((format!("License: {text}"), theme::warn()));
    }
    if model.only_nvidia_proven && maker.is_some_and(|m| m != Maker::Nvidia) {
        lines.push(("Not proven on graphics cards of this maker".into(), theme::warn()));
    }
    if let Some((better, why)) = choice.better.last() {
        lines.push((format!("{} {why}", better.name), theme::dim()));
    }
    below(ui, lines);
}

/// Small lines that belong to what is above them, all at the same place.
fn below(ui: &mut Ui, lines: Vec<(String, egui::Color32)>) {
    ui.horizontal_top(|ui| {
        ui.add_space(ui.spacing().icon_width);
        ui.vertical(|ui| {
            for (text, color) in lines {
                ui.add(egui::Label::new(RichText::new(text).small().color(color)).wrap());
            }
        });
    });
    ui.add_space(4.0);
}
