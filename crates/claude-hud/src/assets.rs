//! "Asset generation" in the settings: off at first, and what this PC could make once it is on. `docs/ASSETS.md`.
//! While it is off, not even the hardware is looked at.

use crate::{screen::switch, settings, theme};
use claude_media::assets::{Choice, Maker, Plan, Specs, Terms, look, pick};
use eframe::egui::{self, RichText, Ui};
use std::{
    sync::mpsc::{Receiver, channel},
    thread,
};

const GIB: f64 = (1_u64 << 30) as f64;

#[derive(Default)]
pub struct Assets {
    /// What was found. Read again with "Check again": drives fill up.
    pub found: Option<(Specs, Plan)>,
    looking: Option<Receiver<(Specs, Plan)>>,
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

    pub fn show(&mut self, ui: &mut Ui, on: &mut bool) {
        let text = "Pictures, videos, 3D models, sound effects and music, made on this PC by free models that ComfyUI runs. Switching \
                    it on only shows below what your hardware can do. Nothing is downloaded or installed by that.";
        switch(ui, on, "Let Claude make assets on this PC", text);
        if !*on {
            *self = Assets::default();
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
        let text =
            "The needs of most models are estimates. The setup that gets ComfyUI and the models is not built yet.";
        ui.label(RichText::new(text).small().color(theme::warn()));
        if again.inner {
            self.look(ui.ctx());
        }
    }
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
