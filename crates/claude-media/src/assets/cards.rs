//! What we know of graphics cards by their name: whether the engine (ComfyUI) runs on them, and about how fast they are.
//! How much memory a card has is not in here: Windows tells it (`hardware.rs`), and many cards were sold in several sizes.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Maker {
    Nvidia,
    Amd,
    Intel,
}

/// A card the engine runs on. `speed`: 1 slow, 2 usable, 3 good, 4 fast, 5 the fastest.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Card {
    pub maker: Maker,
    pub speed: u8,
}

/// The words that have to be in the name, and the speed. The entry with the most words wins: "rtx 4070 ti" before "rtx 4070".
type Row = (&'static str, u8);

/// From Turing (2018) on: the PyTorch of the engine (CUDA 13) has no support for older ones.
const NVIDIA: &[Row] = &[
    ("gtx 1630", 1),
    ("gtx 1650", 1),
    ("gtx 1660", 1),
    ("rtx 2050", 1),
    ("rtx 2060", 1),
    ("rtx 2070", 2),
    ("rtx 2080", 2),
    ("rtx 3050", 1),
    ("rtx 3060", 2),
    ("rtx 3060 laptop", 1),
    ("rtx 3070", 2),
    ("rtx 3080", 3),
    ("rtx 3080 laptop", 2),
    ("rtx 3090", 4),
    ("rtx 4050", 1),
    ("rtx 4060", 2),
    ("rtx 4070", 3),
    ("rtx 4070 laptop", 2),
    ("rtx 4070 ti", 4),
    ("rtx 4080", 4),
    ("rtx 4080 laptop", 3),
    ("rtx 4090", 5),
    ("rtx 4090 laptop", 3),
    ("rtx 5050", 1),
    ("rtx 5060", 2),
    ("rtx 5070", 3),
    ("rtx 5070 laptop", 2),
    ("rtx 5070 ti", 4),
    ("rtx 5070 ti laptop", 3),
    ("rtx 5080", 4),
    ("rtx 5080 laptop", 3),
    ("rtx 5090", 5),
    ("rtx 5090 laptop", 4),
    ("rtx a2000", 1),
    ("rtx a4000", 2),
    ("rtx a5000", 3),
    ("rtx a6000", 4),
    ("rtx 2000 ada", 2),
    ("rtx 4000 ada", 3),
    ("rtx 5000 ada", 4),
    ("rtx 6000 ada", 5),
    ("rtx pro 4000", 4),
    ("rtx pro 5000", 4),
    ("rtx pro 6000", 5),
];

/// RDNA 2, 3, 3.5 and 4: those the engine names for Windows.
const AMD: &[Row] = &[
    ("rx 6300", 1),
    ("rx 6400", 1),
    ("rx 6500", 1),
    ("rx 6600", 1),
    ("rx 6650", 1),
    ("rx 6700", 2),
    ("rx 6750", 2),
    ("rx 6800", 2),
    ("rx 6900", 3),
    ("rx 6950", 3),
    ("rx 7600", 2),
    ("rx 7650", 2),
    ("rx 7700", 2),
    ("rx 7700s", 1),
    ("rx 7800", 3),
    ("rx 7900", 4),
    ("rx 7900 gre", 3),
    ("rx 7900m", 3),
    ("rx 9060", 2),
    ("rx 9070", 4),
    ("rx 9070 gre", 3),
    ("pro w6400", 1),
    ("pro w6600", 1),
    ("pro w6800", 2),
    ("pro w7500", 1),
    ("pro w7600", 1),
    ("pro w7700", 2),
    ("pro w7800", 3),
    ("pro w7900", 4),
    ("pro r9700", 4),
    // In the processor: Ryzen AI 300 and AI Max. Their memory is what the owner sets aside for them in AMD's software or the BIOS.
    ("880m", 1),
    ("890m", 1),
    ("8040s", 1),
    ("8050s", 2),
    ("8060s", 2),
];

const INTEL: &[Row] = &[
    ("arc a380", 1),
    ("arc a580", 1),
    ("arc a750", 1),
    ("arc a770", 2),
    ("arc b570", 1),
    ("arc b580", 2),
    ("arc pro b50", 1),
    ("arc pro b60", 2),
];

/// `None`: too old, or not one for this. `gib`: its memory, for the speed of a card that is newer than this table.
pub fn card(maker: Maker, name: &str, gib: f64) -> Option<Card> {
    let low = name.to_lowercase().replace("(tm)", " ").replace("(r)", " ");
    let words: Vec<&str> = low.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let rows = match maker {
        Maker::Nvidia => NVIDIA,
        Maker::Amd => AMD,
        Maker::Intel => INTEL,
    };
    let fits = |row: &&Row| row.0.split(' ').all(|w| words.iter().any(|have| same(w, have)));
    let known = rows.iter().filter(fits).max_by_key(|row| (row.0.split(' ').count(), row.0.len()));
    let speed = match known {
        Some(row) => row.1,
        None if newer(maker, &words) => match gib {
            g if g < 11.0 => 1,
            g if g < 15.0 => 2,
            g if g < 30.0 => 3,
            _ => 4,
        },
        None => return None,
    };
    Some(Card { maker, speed })
}

/// Laptop cards of AMD and Nvidia's of old have the number and a letter in one word: "6700M", "7600S".
fn same(want: &str, have: &str) -> bool {
    let number = want.len() == 4 && want.bytes().all(|b| b.is_ascii_digit());
    want == have || number && have.strip_prefix(want).is_some_and(|rest| ["m", "s"].contains(&rest))
}

/// Not in the table, but of a series the engine runs on, or of one that came later.
fn newer(maker: Maker, words: &[&str]) -> bool {
    let after = |series: &str| {
        let at = words.iter().position(|w| *w == series)?;
        words[at + 1..].iter().find(|w| w.bytes().any(|b| b.is_ascii_digit())).copied()
    };
    let number = |word: &str| word.trim_matches(|c: char| !c.is_ascii_digit()).parse::<u32>().ok();
    match maker {
        // Every RTX is Turing or newer. "Quadro RTX 5000" too.
        Maker::Nvidia => words.contains(&"rtx"),
        // RX 5700 is RDNA 1, RX 580 and RX Vega 64 are older still.
        Maker::Amd => after("rx").and_then(number).is_some_and(|n| (6000..=9999).contains(&n)),
        // "Arc A310", "Arc B770"; the one in a processor is "Arc Graphics" or "Arc 140V".
        Maker::Intel => after("arc").is_some_and(|w| w.starts_with(|c: char| c.is_ascii_alphabetic())),
    }
}
