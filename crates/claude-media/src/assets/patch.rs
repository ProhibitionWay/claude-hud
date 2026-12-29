//! One line of ComfyUI that we change, for AMD only. AMD's rocSOLVER (PyTorch 2.9.1+rocm7.2.1, RX 9070 XT, tried 2026-12-28) refuses
//! a batched `torch.linalg.solve` of more than about 25 MB with `HIPBLAS_STATUS_ALLOC_FAILED`, however much memory is free. The step
//! that unwraps a 3D model solves up to 96 MB in one go. Here it does so in parts, each a batch of its own, so nothing else changes.
//! `docs/ASSETS.md`.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

const FILE: &str = "ComfyUI/ComfyUI/comfy_extras/mesh3d/uv_unwrap/parameterize.py";
/// Only the PyTorch for AMD has it.
const AMD: &str = "ComfyUI/python_embeded/Lib/site-packages/torch/lib/c10_hip.dll";
const KNOWN: &str = "x = torch.linalg.solve(AtA, Atb).cpu().numpy()";
/// 16 MB at most, of 8 bytes a number.
const OURS: &str = "x = torch.cat([torch.linalg.solve(a, b) for a, b in zip(*(t.split(max(1, (16 << 20) // (8 * N * N))) \
    for t in (AtA, Atb)))]).cpu().numpy()  # Claude HUD: in parts, for AMD";
/// What to tell if neither line is there.
pub const UNKNOWN: &str = "3D models may not work: this ComfyUI is not the one Claude HUD knows, so its repair for AMD graphics cards \
    was left out.";
const NOT_WRITTEN: &str = "3D models may not work: the repair of ComfyUI for AMD graphics cards could not be written.";

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Repair {
    /// Not a setup for AMD.
    NotNeeded,
    /// Comes with the next start of ComfyUI.
    Waits,
    Done,
    /// The file is not the one we know, and stays as it is.
    Unknown,
}

impl Repair {
    /// What to tell when a 3D model failed. ComfyUI runs, so a repair that still waits could not be made.
    pub(super) fn flaw(self) -> Option<&'static str> {
        match self {
            Repair::NotNeeded | Repair::Done => None,
            Repair::Waits => Some(NOT_WRITTEN),
            Repair::Unknown => Some(UNKNOWN),
        }
    }
}

/// The file as it was, beside the changed one.
fn kept(file: &Path) -> PathBuf {
    file.with_extension("py.original")
}

fn look(root: &Path) -> (Repair, String) {
    if !root.join(AMD).is_file() {
        return (Repair::NotNeeded, String::new());
    }
    let text = fs::read_to_string(root.join(FILE)).unwrap_or_default();
    let count = |line: &str| text.lines().filter(|l| l.trim() == line).count();
    let how = match (count(KNOWN), count(OURS)) {
        (1, 0) => Repair::Waits,
        (0, 1) => Repair::Done,
        _ => Repair::Unknown,
    };
    (how, text)
}

/// Changes nothing.
pub fn repair(root: &Path) -> Repair {
    look(root).0
}

/// Before ComfyUI starts, by who holds its folder. So it also comes to a setup made by an older version of the app.
pub(super) fn mend(root: &Path) -> io::Result<Repair> {
    let (how, text) = look(root);
    if how != Repair::Waits {
        return Ok(how);
    }
    let file = root.join(FILE);
    fs::copy(&file, kept(&file))?;
    let new = file.with_extension("py.new");
    fs::write(&new, text.replacen(KNOWN, OURS, 1))?;
    fs::rename(&new, &file)?;
    Ok(Repair::Done)
}

#[cfg(test)]
mod tests {
    use super::*;

    const BEFORE: &str = "if use_gpu:\r\n    x = torch.linalg.solve(AtA, Atb).cpu().numpy()\r\nelse:\r\n    x = 1\r\n";

    fn setup(name: &str, amd: bool, text: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("claude-hud-patch-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let mut files = vec![(FILE, text)];
        if amd {
            files.push((AMD, ""));
        }
        for (file, text) in files {
            fs::create_dir_all(root.join(file).parent().unwrap()).unwrap();
            fs::write(root.join(file), text).unwrap();
        }
        root
    }

    #[test]
    fn on_amd_the_line_is_changed_once_and_the_original_kept() {
        let root = setup("amd", true, BEFORE);
        let file = root.join(FILE);
        assert_eq!(repair(&root), Repair::Waits);
        assert_eq!(fs::read_to_string(&file).unwrap(), BEFORE, "looking changes nothing");
        assert_eq!(mend(&root).unwrap(), Repair::Done);
        let after = fs::read_to_string(&file).unwrap();
        assert_eq!(after, BEFORE.replace(KNOWN, OURS));
        assert_eq!(mend(&root).unwrap(), Repair::Done);
        assert_eq!(repair(&root), Repair::Done);
        assert_eq!(fs::read_to_string(&file).unwrap(), after, "not twice");
        assert_eq!(fs::read_to_string(kept(&file)).unwrap(), BEFORE);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_file_we_do_not_know_stays_as_it_is() {
        let twice = BEFORE.repeat(2);
        for (n, text) in ["x = torch.linalg.solve(AtA, Atb)\n", twice.as_str(), ""].into_iter().enumerate() {
            let root = setup(&format!("unknown{n}"), true, text);
            assert_eq!(mend(&root).unwrap(), Repair::Unknown);
            assert_eq!(fs::read_to_string(root.join(FILE)).unwrap(), text);
            assert!(!kept(&root.join(FILE)).exists());
            fs::remove_dir_all(root).unwrap();
        }
    }

    #[test]
    fn nothing_is_done_for_nvidia_or_intel() {
        let root = setup("other", false, BEFORE);
        assert_eq!(mend(&root).unwrap(), Repair::NotNeeded);
        assert_eq!(fs::read_to_string(root.join(FILE)).unwrap(), BEFORE);
        fs::remove_dir_all(root).unwrap();
    }
}
