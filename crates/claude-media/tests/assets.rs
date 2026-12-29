//! The hardware as Windows' own tools tell it, and which models come out for PCs we do not have.

use claude_media::assets::{
    Basis, Card, Cpu, Drive, Gpu, Kind, MODELS, Maker, Miss, Plan, Specs, card, engine, look, pick,
};
use serde_json::Value;
use std::process::Command;

const GIB: u64 = 1 << 30;

fn powershell(script: &str) -> Value {
    let out = Command::new("powershell").args(["-NoProfile", "-NonInteractive", "-Command", script]).output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    serde_json::from_str(text.trim()).unwrap_or_else(|e| panic!("{e}: {text}"))
}

/// Asked a second way, through WMI and the registry of the drivers. True for any PC, not only the one it was written on.
#[test]
fn the_hardware_is_what_windows_tells_elsewhere() {
    let real = powershell(
        "$p = @(Get-CimInstance Win32_Processor); \
         $k = 'HKLM:\\SYSTEM\\CurrentControlSet\\Control\\Class\\{4d36e968-e325-11ce-bfc1-08002be10318}\\0*'; \
         $g = @(Get-ItemProperty $k -ErrorAction SilentlyContinue | ? { $_.'HardwareInformation.qwMemorySize' } | \
             % { @{ name = $_.DriverDesc; vram = [uint64]$_.'HardwareInformation.qwMemorySize' } }); \
         $d = @(Get-CimInstance Win32_LogicalDisk -Filter 'DriveType=3' | \
             % { @{ letter = $_.DeviceID; size = $_.Size; free = $_.FreeSpace } }); \
         $v = @((Get-CimInstance Win32_VideoController).Name); \
         @{ cpu = $p[0].Name; cores = ($p | measure NumberOfCores -Sum).Sum; \
            threads = ($p | measure NumberOfLogicalProcessors -Sum).Sum; mhz = $p[0].MaxClockSpeed; \
            ram = (Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory; gpus = $g; drives = $d; names = $v } | \
         ConvertTo-Json -Depth 4 -Compress",
    );
    let here = look();
    println!("{here}\n{}", pick(&here));
    assert_eq!(here.cpu.name, real["cpu"].as_str().unwrap().trim());
    assert_eq!(u64::from(here.cpu.cores), real["cores"].as_u64().unwrap());
    assert_eq!(u64::from(here.cpu.threads), real["threads"].as_u64().unwrap());
    assert!(here.cpu.fast_cores >= 1 && here.cpu.fast_cores <= here.cpu.cores);
    assert!(u64::from(here.cpu.mhz).abs_diff(real["mhz"].as_u64().unwrap()) <= 100, "{}", here.cpu.mhz);
    assert_eq!(here.ram, real["ram"].as_u64().unwrap());
    let names: Vec<&str> = real["names"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    for g in &here.gpus {
        assert!(names.contains(&g.name.as_str()), "{} is not in {names:?}", g.name);
    }
    // The driver counts all of a card, Windows a little less: what it keeps for itself.
    for g in real["gpus"].as_array().unwrap() {
        let Some(own) = here.gpus.iter().find(|o| Some(o.name.as_str()) == g["name"].as_str()) else { continue };
        let all = g["vram"].as_u64().unwrap();
        assert!(own.vram <= all && own.vram as f64 >= all as f64 * 0.93, "{}: {} of {all}", own.name, own.vram);
    }
    let drives = real["drives"].as_array().unwrap();
    assert_eq!(here.drives.len(), drives.len());
    for (own, d) in here.drives.iter().zip(drives) {
        assert_eq!(format!("{}:", own.letter), d["letter"].as_str().unwrap());
        assert_eq!(own.size, d["size"].as_u64().unwrap());
        assert!(own.free.abs_diff(d["free"].as_u64().unwrap()) < 5 * GIB, "others write meanwhile");
    }
}

fn gpu(maker: Maker, name: &str, sold: f64) -> Gpu {
    // As Windows tells it: a little less than what is on the box.
    let card = card(maker, name, sold * 0.97);
    Gpu { name: name.into(), vram: (sold * 0.97 * GIB as f64) as u64, card }
}

fn pc(gpus: Vec<Gpu>, ram: u64) -> Specs {
    let cpu = Cpu { name: "Test".into(), cores: 8, fast_cores: 8, threads: 16, mhz: 4000, avx2: true };
    let drive = Drive { letter: 'C', size: 2_000_000_000_000, free: 1_000_000_000_000, ssd: Some(true) };
    Specs { cpu, ram: ram * GIB - GIB / 2, gpus, drives: vec![drive] }
}

fn names(plan: &Plan) -> [&'static str; 5] {
    std::array::from_fn(|i| plan.choices[i].model.map_or("-", |m| m.name))
}

#[test]
fn every_size_of_amd_and_nvidia_cards_gets_the_best_that_fits() {
    use Maker::{Amd, Nvidia};
    let (sd, z8, z) = ("Stable Diffusion 1.5", "Z-Image Turbo (int8)", "Z-Image Turbo");
    let (q8, q) = ("Qwen-Image 2512 (fp8)", "Qwen-Image 2512");
    let (w1, w5, w14, w) = ("Wan 2.1 1.3B", "Wan 2.2 5B", "Wan 2.2 14B (fp8)", "Wan 2.2 14B");
    let (t8, t) = ("Pixal3D (int8)", "Pixal3D");
    let (s, m) = ("Stable Audio 3 small (effects)", "Stable Audio 3 medium");
    let (a, a17) = ("ACE-Step 1.5 Turbo", "ACE-Step 1.5 Turbo (1.7B composer)");
    let (xt, x) = ("ACE-Step 1.5 XL Turbo", "ACE-Step 1.5 XL");
    let table = [
        (Amd, "AMD Radeon RX 6400", 4.0, 32, [sd, "-", "-", s, a]),
        (Amd, "AMD Radeon RX 6600 XT", 8.0, 32, [z8, w1, t8, s, a]),
        (Amd, "AMD Radeon RX 7600", 8.0, 32, [z8, w5, t8, s, a]),
        (Amd, "AMD Radeon RX 6700", 10.0, 32, [z8, w5, t8, s, a]),
        (Amd, "AMD Radeon RX 6700 XT", 12.0, 32, [z8, w5, t8, m, a17]),
        (Amd, "AMD Radeon RX 7700 XT", 12.0, 16, [z8, w1, t8, m, a17]),
        (Amd, "AMD Radeon RX 7800 XT", 16.0, 32, [z, w14, t, m, xt]),
        (Amd, "AMD Radeon RX 9070 XT", 16.0, 64, [z, w14, t, m, xt]),
        (Amd, "AMD Radeon RX 7900 XT", 20.0, 32, [z, w14, t, m, xt]),
        (Amd, "AMD Radeon RX 7900 XTX", 24.0, 64, [q8, w14, t, m, x]),
        (Amd, "AMD Radeon AI PRO R9700", 32.0, 64, [q8, w, t, m, x]),
        (Amd, "AMD Radeon PRO W7900", 48.0, 128, [q, w, t, m, x]),
        (Nvidia, "NVIDIA GeForce GTX 1650", 4.0, 16, [sd, "-", "-", s, a]),
        (Nvidia, "NVIDIA GeForce RTX 4050 Laptop GPU", 6.0, 16, [sd, w1, "-", s, a]),
        (Nvidia, "NVIDIA GeForce RTX 4070 Laptop GPU", 8.0, 32, [z8, w5, t8, s, a]),
        (Nvidia, "NVIDIA GeForce RTX 3060", 12.0, 32, [z8, w5, t8, m, a17]),
        (Nvidia, "NVIDIA GeForce RTX 5080", 16.0, 32, [z, w14, t, m, xt]),
        (Nvidia, "NVIDIA GeForce RTX 4090", 24.0, 64, [q8, w14, t, m, x]),
        (Nvidia, "NVIDIA GeForce RTX 5090", 32.0, 64, [q8, w, t, m, x]),
        (Nvidia, "NVIDIA RTX PRO 6000 Blackwell Workstation Edition", 96.0, 128, [q, w, t, m, x]),
    ];
    for (maker, name, vram, ram, want) in table {
        let plan = pick(&pc(vec![gpu(maker, name, vram)], ram));
        assert_eq!(names(&plan), want, "{name}, {vram} GB, {ram} GB of memory");
        println!("{name} {vram} GB\n{plan}");
    }
}

/// The table shown to the owner on 2026-12-27.
#[test]
fn less_memory_or_a_slower_card_gives_smaller_models() {
    use Maker::{Amd, Intel, Nvidia};
    let (z8, z, q8) = ("Z-Image Turbo (int8)", "Z-Image Turbo", "Qwen-Image 2512 (fp8)");
    let (w1, w5, w14) = ("Wan 2.1 1.3B", "Wan 2.2 5B", "Wan 2.2 14B (fp8)");
    let (s, m) = ("Stable Audio 3 small (effects)", "Stable Audio 3 medium");
    let (a, a17, xt, x) =
        ("ACE-Step 1.5 Turbo", "ACE-Step 1.5 Turbo (1.7B composer)", "ACE-Step 1.5 XL Turbo", "ACE-Step 1.5 XL");
    let small = [z8, w1, "Pixal3D (int8)", m, a17];
    let least = ["Stable Diffusion 1.5", "-", "-", s, "-"];
    let table = [
        (Nvidia, "NVIDIA GeForce RTX 5060", 8.0, 16, [z8, w1, "Pixal3D (int8)", s, a]),
        (Amd, "AMD Radeon RX 9070 XT", 16.0, 16, small),
        (Nvidia, "NVIDIA GeForce RTX 4090", 24.0, 16, small),
        (Nvidia, "NVIDIA GeForce RTX 5090", 32.0, 24, small),
        (Amd, "AMD Radeon RX 7600", 8.0, 8, least),
        (Nvidia, "NVIDIA GeForce RTX 5090", 32.0, 8, least),
        (Nvidia, "NVIDIA GeForce RTX 5090", 32.0, 32, [q8, w14, "Pixal3D", m, x]),
        (Nvidia, "NVIDIA RTX PRO 6000 Blackwell Workstation Edition", 96.0, 48, [q8, w14, "Pixal3D", m, x]),
        (Amd, "AMD Radeon RX 6700 XT", 12.0, 48, [z8, w5, "Pixal3D (int8)", m, a17]),
        (Intel, "Intel(R) Arc(TM) Pro B50 Graphics", 16.0, 32, [z, w1, "Pixal3D (int8)", m, xt]),
        (Intel, "Intel(R) Arc(TM) Pro B60 Graphics", 24.0, 64, [z, w14, "Pixal3D", m, x]),
        (Amd, "AMD Radeon(TM) 8060S Graphics", 96.0, 32, [z, w14, "Pixal3D", m, x]),
    ];
    for (maker, name, vram, ram, want) in table {
        let plan = pick(&pc(vec![gpu(maker, name, vram)], ram));
        assert_eq!(names(&plan), want, "{name}, {vram} GB, {ram} GB of memory");
    }
    // Without a card.
    assert_eq!(names(&pick(&pc(vec![], 8))), ["-", "-", "-", s, "-"]);
    // A processor from before AVX2 can do nothing, whatever the card.
    let mut old = pc(vec![gpu(Nvidia, "NVIDIA GeForce RTX 5090", 32.0)], 64);
    old.cpu.avx2 = false;
    assert_eq!(names(&pick(&old)), ["-"; 5]);
}

#[test]
fn cards_are_known_by_their_name() {
    let speed = |maker, name, gib| card(maker, name, gib).map(|c: Card| c.speed);
    use Maker::*;
    assert_eq!(speed(Nvidia, "NVIDIA GeForce RTX 4070 Ti SUPER", 16.0), Some(4));
    assert_eq!(speed(Nvidia, "NVIDIA GeForce RTX 4070 SUPER", 12.0), Some(3));
    assert_eq!(speed(Nvidia, "NVIDIA GeForce RTX 4090 Laptop GPU", 16.0), Some(3));
    assert_eq!(speed(Amd, "AMD Radeon(TM) RX 7900M", 16.0), Some(3));
    assert_eq!(speed(Amd, "AMD Radeon RX 6700M", 10.0), Some(2));
    assert_eq!(speed(Amd, "AMD Radeon RX 7900 GRE", 16.0), Some(3));
    assert_eq!(speed(Amd, "AMD Radeon(TM) 8060S Graphics", 96.0), Some(2));
    // Newer than the table: by its memory.
    assert_eq!(speed(Nvidia, "NVIDIA GeForce RTX 6090", 48.0), Some(4));
    assert_eq!(speed(Amd, "AMD Radeon RX 9990 XT", 24.0), Some(3));
    assert_eq!(speed(Intel, "Intel(R) Arc(TM) B770 Graphics", 16.0), Some(3));
    // The engine does not run on these.
    for (maker, name) in [
        (Nvidia, "NVIDIA GeForce GTX 1080 Ti"),
        (Nvidia, "NVIDIA GeForce MX450"),
        (Amd, "AMD Radeon RX 5700 XT"),
        (Amd, "Radeon RX 580 Series"),
        (Amd, "Radeon RX Vega 64"),
        (Amd, "AMD Radeon VII"),
        (Amd, "AMD Radeon(TM) Graphics"),
        (Intel, "Intel(R) Arc(TM) Graphics"),
        (Intel, "Intel(R) UHD Graphics 770"),
    ] {
        assert_eq!(card(maker, name, 16.0), None, "{name}");
    }
}

#[test]
fn without_a_card_only_sound_and_only_on_a_good_processor() {
    let old = gpu(Maker::Amd, "AMD Radeon RX 580", 8.0);
    for gpus in [vec![], vec![old]] {
        let mut specs = pc(gpus, 32);
        let plan = pick(&specs);
        assert_eq!(names(&plan), ["-", "-", "-", "Stable Audio 3 small (effects)", "ACE-Step 1.5 Turbo"]);
        assert_eq!((&plan.gpu, plan.choices[0].better[0].1), (&None, Miss::NoCard));
        specs.cpu.fast_cores = 4;
        let plan = pick(&specs);
        assert_eq!((names(&plan), plan.bytes), (["-"; 5], 0));
    }
}

#[test]
fn a_full_drive_gives_smaller_models_and_never_more_than_fits() {
    let mut specs = pc(vec![gpu(Maker::Nvidia, "NVIDIA GeForce RTX 5090", 32.0)], 64);
    let all = pick(&specs).bytes;
    let mut last = all;
    for free in (0..260_u64).rev().step_by(5).map(|g| g * 1_000_000_000) {
        specs.drives[0].free = free;
        let plan = pick(&specs);
        assert!(plan.bytes == 0 || plan.bytes + 20_000_000_000 <= free, "{free}: {plan}");
        assert!(plan.bytes <= last || plan.bytes <= all, "{free}");
        last = plan.bytes;
    }
    assert_eq!(last, 0);
    // The one with room is taken, and a fast one before a large one.
    let drive = |letter, free, ssd| Drive { letter, size: 4_000_000_000_000, free, ssd: Some(ssd) };
    specs.drives =
        vec![drive('C', 30_000_000_000, true), drive('D', 500_000_000_000, true), drive('E', 3_000_000_000_000, false)];
    assert_eq!(pick(&specs).drive.unwrap().letter, 'D');
}

#[test]
fn the_strongest_of_several_cards_counts() {
    let own = gpu(Maker::Intel, "Intel(R) Arc(TM) Graphics", 0.125);
    let small = gpu(Maker::Nvidia, "NVIDIA GeForce RTX 3060", 12.0);
    let large = gpu(Maker::Amd, "AMD Radeon RX 7900 XTX", 24.0);
    let plan = pick(&pc(vec![own, small, large.clone()], 64));
    assert_eq!(plan.gpu, Some(large));
}

#[test]
fn the_table_is_in_order_and_whole() {
    for kind in Kind::ALL {
        let of: Vec<_> = MODELS.iter().filter(|m| m.kind == kind).collect();
        assert!(!of.is_empty());
        assert!(of.windows(2).all(|w| w[0].vram > w[1].vram && w[0].ram >= w[1].ram), "{kind:?}: the best first");
    }
    for file in MODELS.iter().flat_map(|m| m.files) {
        assert!(file.sha256.len() == 64 && file.bytes > 0 && file.path.ends_with(".safetensors"), "{file:?}");
    }
    for m in MODELS {
        // Text and picture model take turns in the graphics memory, so the largest file has to fit. Not where the makers say that it
        // runs with parts of it in the memory of the PC: Wan 2.2 5B.
        let largest = m.files.iter().map(|f| f.bytes).max().unwrap();
        let stated = matches!(m.basis, Basis::Stated(_));
        assert!(stated || largest < u64::from(m.vram) * GIB, "{}", m.name);
    }
}

/// `cargo test -p claude-media --test assets -- --ignored`: asks Hugging Face for each file, downloads none of them.
#[test]
#[ignore = "needs the internet"]
fn live_the_files_are_as_in_the_table() {
    let mut repos: Vec<&str> = MODELS.iter().flat_map(|m| m.files).map(|f| f.repo).collect();
    repos.sort_unstable();
    repos.dedup();
    let lists: Vec<(&str, Value)> = std::thread::scope(|s| {
        let ask = |repo| {
            let url = format!("https://huggingface.co/api/models/Comfy-Org/{repo}/tree/main?recursive=true&limit=1000");
            let out = Command::new("curl").args(["-sSfL", "-m", "40", &url]).output().unwrap();
            serde_json::from_slice(&out.stdout).unwrap_or_else(|e| panic!("{repo}: {e}"))
        };
        let all: Vec<_> = repos.iter().map(|repo| (*repo, s.spawn(move || ask(repo)))).collect();
        all.into_iter().map(|(repo, t)| (repo, t.join().unwrap())).collect()
    });
    // The packages of the engine, as GitHub tells them.
    let url = format!("https://api.github.com/repos/Comfy-Org/ComfyUI/releases/tags/{}", engine(None).version);
    let out = Command::new("curl").args(["-sSfL", "-m", "40", &url]).output().unwrap();
    let page: Value = serde_json::from_slice(&out.stdout).unwrap();
    for maker in [Some(Maker::Nvidia), Some(Maker::Amd), Some(Maker::Intel), None] {
        let own = engine(maker);
        let there = page["assets"].as_array().unwrap().iter().find(|a| a["browser_download_url"] == own.url).unwrap();
        assert_eq!(there["size"], own.bytes);
        assert_eq!(there["digest"], format!("sha256:{}", own.sha256));
    }
    for f in MODELS.iter().flat_map(|m| m.files) {
        let list = lists.iter().find(|l| l.0 == f.repo).unwrap().1.as_array().unwrap();
        let there = list.iter().find(|e| e["path"] == f.path).unwrap_or_else(|| panic!("{} is gone", f.path));
        assert_eq!(
            (there["size"].as_u64(), there["lfs"]["oid"].as_str()),
            (Some(f.bytes), Some(f.sha256)),
            "{}",
            f.path
        );
    }
}
