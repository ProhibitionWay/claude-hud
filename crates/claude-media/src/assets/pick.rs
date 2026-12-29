//! From what is in the PC to one model of each kind: the best that fits. The same PC always gets the same answer.

use super::{
    hardware::{Drive, Gpu, Specs},
    models::{File, Kind, MODELS, Model},
};
use std::{collections::HashMap, fmt};

const GB: f64 = 1e9;
const GIB: f64 = (1_u64 << 30) as f64;

/// A card of 8 GB tells 7.8, one of 24 tells 23.6.
const VRAM_SOLD: f64 = 0.93;
/// Of 16 GB Windows can use 15.4, or 13.9 where graphics in the processor take a part.
const RAM_SOLD: f64 = 0.85;
/// The engine with its Python and PyTorch, unpacked. Ours, generous: the ones for AMD are the largest.
const ENGINE: u64 = 15_000_000_000;
/// Never filled: Windows and the projects of the owner need room too.
pub const SPARE: u64 = 20_000_000_000;
/// Without a graphics card only from here on.
const CPU_CORES: u32 = 6;

/// Why a model is not the one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Miss {
    /// No card the engine runs on.
    NoCard,
    Vram {
        need: u32,
        have: f64,
    },
    Ram {
        need: u32,
        have: f64,
    },
    Slow,
    Cpu,
    Disk,
}

impl fmt::Display for Miss {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Miss::NoCard => write!(f, "needs a supported graphics card"),
            Miss::Vram { need, have } => write!(f, "needs {need} GB of graphics memory, there are {have:.1}"),
            Miss::Ram { need, have } => write!(f, "needs {need} GB of memory, there are {have:.1}"),
            Miss::Slow => write!(f, "would take too long on this graphics card"),
            Miss::Cpu => write!(f, "needs a graphics card or a faster processor"),
            Miss::Disk => write!(f, "not enough room on the drive"),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Choice {
    pub kind: Kind,
    /// `None`: this PC can't make this kind.
    pub model: Option<&'static Model>,
    /// The better ones, the best first, and why not.
    pub better: Vec<(&'static Model, Miss)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    /// The card that is used, if one is.
    pub gpu: Option<Gpu>,
    pub drive: Option<Drive>,
    /// One for each of `Kind::ALL`.
    pub choices: Vec<Choice>,
    /// The files of all models, each once, and the engine.
    pub bytes: u64,
}

impl Plan {
    /// All files, each once: some models share theirs.
    pub fn files(&self) -> Vec<&'static File> {
        files(self.choices.iter().filter_map(|c| c.model))
    }
}

fn files(of: impl Iterator<Item = &'static Model>) -> Vec<&'static File> {
    let mut all: Vec<&'static File> = Vec::new();
    for file in of.flat_map(|m| m.files.iter().copied()) {
        if !all.iter().any(|f| f.sha256 == file.sha256) {
            all.push(file);
        }
    }
    all
}

pub fn pick(specs: &Specs) -> Plan {
    let gpu = best_gpu(specs);
    let drive = best_drive(specs);
    let room = drive.as_ref().map_or(0, |d| d.free.saturating_sub(SPARE));
    // The models of each kind from the best to the smallest, with what speaks against each.
    let mut out: HashMap<Kind, Vec<(&'static Model, Option<Miss>)>> = HashMap::new();
    for m in MODELS {
        out.entry(m.kind).or_default().push((m, misses(m, specs, gpu.as_ref())));
    }
    let bytes = loop {
        let now: Vec<(Kind, &'static Model)> =
            Kind::ALL.iter().filter_map(|k| Some((*k, taken(out.get(k)?)?))).collect();
        let bytes = match now.is_empty() {
            true => 0,
            false => ENGINE + files(now.iter().map(|n| n.1)).iter().map(|f| f.bytes).sum::<u64>(),
        };
        if bytes <= room {
            break bytes;
        }
        // Too much: the largest one makes room, first those that have a smaller one to take their place.
        let large = |(k, m): &&(Kind, &'static Model)| {
            let smaller = out[k].iter().filter(|(_, miss)| miss.is_none()).count() > 1;
            (smaller, m.files.iter().map(|f| f.bytes).sum::<u64>())
        };
        let Some((kind, model)) = now.iter().max_by_key(large).copied() else { break bytes };
        for entry in out.get_mut(&kind).into_iter().flatten().filter(|e| std::ptr::eq(e.0, model)) {
            entry.1 = Some(Miss::Disk);
        }
    };
    let choices = Kind::ALL.iter().map(|&kind| {
        let list = out.remove(&kind).unwrap_or_default();
        let better = list.iter().map_while(|(m, miss)| miss.map(|why| (*m, why))).collect();
        Choice { kind, model: taken(&list), better }
    });
    let choices: Vec<Choice> = choices.collect();
    let gpu = gpu.filter(|_| choices.iter().any(|c| c.model.is_some()));
    Plan { gpu, drive, choices, bytes }
}

fn taken(list: &[(&'static Model, Option<Miss>)]) -> Option<&'static Model> {
    list.iter().find(|(_, miss)| miss.is_none()).map(|(m, _)| *m)
}

/// The one with the most memory; of two alike the faster.
fn best_gpu(specs: &Specs) -> Option<Gpu> {
    let speed = |g: &Gpu| g.card.map_or(0, |c| c.speed);
    let known = specs.gpus.iter().filter(|g| g.card.is_some());
    known.max_by_key(|g| ((g.vram as f64 / GIB).round() as u64, speed(g))).cloned()
}

/// A fast one with room for something, else the one with the most room.
fn best_drive(specs: &Specs) -> Option<Drive> {
    let fast = |d: &&Drive| d.ssd == Some(true) && d.free > SPARE + ENGINE * 2;
    let most = |d: &&Drive| d.free;
    specs.drives.iter().filter(fast).max_by_key(most).or_else(|| specs.drives.iter().max_by_key(most)).cloned()
}

fn misses(m: &Model, specs: &Specs, gpu: Option<&Gpu>) -> Option<Miss> {
    let ram = specs.ram as f64 / GIB;
    let rest = if !specs.cpu.avx2 {
        Some(Miss::Cpu)
    } else if ram < f64::from(m.ram) * RAM_SOLD {
        Some(Miss::Ram { need: m.ram, have: ram })
    } else {
        None
    };
    // The card first: it is what most PCs lack, and what the owner can do least about.
    let on_card = match gpu.and_then(|g| Some((g, g.card?))) {
        None => Miss::NoCard,
        Some((g, card)) => {
            let vram = g.vram as f64 / GIB;
            if vram < f64::from(m.vram) * VRAM_SOLD {
                Miss::Vram { need: m.vram, have: vram }
            } else if card.speed < m.speed {
                Miss::Slow
            } else {
                return rest;
            }
        }
    };
    match m.cpu {
        true if specs.cpu.fast_cores >= CPU_CORES => rest,
        true => Some(Miss::Cpu),
        false => Some(on_card),
    }
}

/// For people: `claude-hud --hardware`.
impl fmt::Display for Specs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let c = &self.cpu;
        let fast = if c.fast_cores < c.cores { format!(" ({} fast)", c.fast_cores) } else { String::new() };
        let clock = f64::from(c.mhz) / 1000.0;
        writeln!(f, "Processor  {}: {} cores{fast}, {} threads, {clock:.1} GHz", c.name, c.cores, c.threads)?;
        writeln!(f, "Memory     {:.1} GB", self.ram as f64 / GIB)?;
        for g in &self.gpus {
            let what = g.card.map_or("not used for this".to_owned(), |c| format!("speed {} of 5", c.speed));
            writeln!(f, "Graphics   {}: {:.1} GB, {what}", g.name, g.vram as f64 / GIB)?;
        }
        for d in &self.drives {
            let what = d.ssd.map_or("unknown kind", |ssd| if ssd { "SSD" } else { "hard disk" });
            let (free, size) = (d.free as f64 / GB, d.size as f64 / GB);
            writeln!(f, "Drive      {}: {what}, {free:.0} of {size:.0} GB free", d.letter)?;
        }
        Ok(())
    }
}

impl fmt::Display for Plan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let amd = self.gpu.as_ref().and_then(|g| g.card).is_some_and(|c| c.maker != super::Maker::Nvidia);
        for c in &self.choices {
            let Some(m) = c.model else {
                let why = c.better.last().map(|b| b.1.to_string()).unwrap_or_default();
                writeln!(f, "{:<14} not on this PC: {why}", c.kind.name())?;
                continue;
            };
            let bytes = m.files.iter().map(|f| f.bytes).sum::<u64>() as f64 / GB;
            writeln!(f, "{:<14} {}, {bytes:.1} GB: {}", c.kind.name(), m.name, m.makes)?;
            if let super::Terms::Condition(text) = m.terms {
                writeln!(f, "{:<14}   {text}", "")?;
            }
            if amd && m.unproven_on.contains(&super::Maker::Amd) {
                writeln!(f, "{:<14}   not proven on cards of this maker", "")?;
            }
            if let Some((next, why)) = c.better.last() {
                writeln!(f, "{:<14}   {} {why}", "", next.name)?;
            }
        }
        let on = self.drive.as_ref().map_or(String::new(), |d| format!(" on {}:", d.letter));
        writeln!(f, "Would need about {:.0} GB{on}. Nothing was downloaded or installed.", self.bytes as f64 / GB)
    }
}
