//! Two lines of ComfyUI that we change, for AMD only (PyTorch 2.9.1+rocm7.2.1, RX 9070 XT, tried 2026-12-28 and 29). Both steps get
//! done in parts, so nothing else changes. `docs/ASSETS.md`.
//! - rocSOLVER refuses a batched `torch.linalg.solve` of more than about 25 MB with `HIPBLAS_STATUS_ALLOC_FAILED`, however much memory
//!   is free. The step that unwraps a 3D model solves up to 96 MB in one go.
//! - A linear layer in half precision gives wrong numbers from row 4,194,304 on, and says nothing. The last layer of the decoders for
//!   shape and colors has a row for each voxel.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

/// Only the PyTorch for AMD has it.
const AMD: &str = "ComfyUI/python_embeded/Lib/site-packages/torch/lib/c10_hip.dll";

struct Line {
    file: &'static str,
    known: &'static str,
    ours: &'static str,
}

const LINES: [Line; 2] = [
    Line {
        file: "ComfyUI/ComfyUI/comfy_extras/mesh3d/uv_unwrap/parameterize.py",
        known: "x = torch.linalg.solve(AtA, Atb).cpu().numpy()",
        // 16 MB at most, of 8 bytes a number.
        ours: "x = torch.cat([torch.linalg.solve(a, b) for a, b in zip(*(t.split(max(1, (16 << 20) // (8 * N * N))) \
            for t in (AtA, Atb)))]).cpu().numpy()  # Claude HUD: in parts, for AMD",
    },
    Line {
        file: "ComfyUI/ComfyUI/comfy/ldm/trellis2/vae.py",
        known: "return input.replace(super().forward(input.feats))",
        ours: "return input.replace(torch.cat([super(_SparseLinear, self).forward(f) for f in input.feats.split(1 << 20)]))  \
            # Claude HUD: in parts, for AMD",
    },
];
/// What to tell if one of the lines is not there.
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

/// How it is with one of the lines, and the text it is in.
fn look(root: &Path, line: &Line) -> (Repair, String) {
    let text = fs::read_to_string(root.join(line.file)).unwrap_or_default();
    let count = |wanted: &str| text.lines().filter(|l| l.trim() == wanted).count();
    let how = match (count(line.known), count(line.ours)) {
        (1, 0) => Repair::Waits,
        (0, 1) => Repair::Done,
        _ => Repair::Unknown,
    };
    (how, text)
}

/// Changes nothing. The worst of the lines counts.
pub fn repair(root: &Path) -> Repair {
    if !root.join(AMD).is_file() {
        return Repair::NotNeeded;
    }
    let all = LINES.each_ref().map(|line| look(root, line).0);
    let worst = [Repair::Unknown, Repair::Waits].into_iter().find(|bad| all.contains(bad));
    worst.unwrap_or(Repair::Done)
}

/// Before ComfyUI starts, by who holds its folder. So it also comes to a setup made by an older version of the app.
pub(super) fn mend(root: &Path) -> io::Result<()> {
    if repair(root) == Repair::NotNeeded {
        return Ok(());
    }
    for line in &LINES {
        let (how, text) = look(root, line);
        if how == Repair::Waits {
            let file = root.join(line.file);
            fs::copy(&file, kept(&file))?;
            let new = file.with_extension("py.new");
            fs::write(&new, text.replacen(line.known, line.ours, 1))?;
            fs::rename(&new, &file)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn before(line: &Line) -> String {
        format!("if use_gpu:\r\n    {}\r\nelse:\r\n    x = 1\r\n", line.known)
    }

    /// `texts`: one for each of `LINES`.
    fn setup(name: &str, amd: bool, texts: [&str; 2]) -> PathBuf {
        let root = std::env::temp_dir().join(format!("claude-hud-patch-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let mut files: Vec<_> = LINES.iter().map(|l| l.file).zip(texts).collect();
        if amd {
            files.push((AMD, ""));
        }
        for (file, text) in files {
            fs::create_dir_all(root.join(file).parent().unwrap()).unwrap();
            fs::write(root.join(file), text).unwrap();
        }
        root
    }

    fn texts(root: &Path) -> [String; 2] {
        LINES.each_ref().map(|l| fs::read_to_string(root.join(l.file)).unwrap())
    }

    #[test]
    fn on_amd_each_line_is_changed_once_and_the_original_kept() {
        let old = LINES.each_ref().map(before);
        let root = setup("amd", true, [&old[0], &old[1]]);
        assert_eq!(repair(&root), Repair::Waits);
        assert_eq!(texts(&root), old, "looking changes nothing");
        mend(&root).unwrap();
        let after = texts(&root);
        for (n, line) in LINES.iter().enumerate() {
            assert_eq!(after[n], old[n].replace(line.known, line.ours));
            assert_eq!(fs::read_to_string(kept(&root.join(line.file))).unwrap(), old[n]);
        }
        mend(&root).unwrap();
        assert_eq!((repair(&root), texts(&root)), (Repair::Done, after), "not twice");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_setup_with_the_first_repair_gets_the_second() {
        let old = LINES.each_ref().map(before);
        let first = old[0].replace(LINES[0].known, LINES[0].ours);
        let root = setup("second", true, [&first, &old[1]]);
        assert_eq!(repair(&root), Repair::Waits);
        mend(&root).unwrap();
        assert_eq!((repair(&root), &texts(&root)[0]), (Repair::Done, &first));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_file_we_do_not_know_stays_as_it_is() {
        let good = before(&LINES[1]);
        let twice = before(&LINES[0]).repeat(2);
        for (n, text) in ["x = torch.linalg.solve(AtA, Atb)\n", twice.as_str(), ""].into_iter().enumerate() {
            let root = setup(&format!("unknown{n}"), true, [text, &good]);
            mend(&root).unwrap();
            assert_eq!(repair(&root), Repair::Unknown);
            assert_eq!(texts(&root)[0], text);
            assert!(!kept(&root.join(LINES[0].file)).exists());
            fs::remove_dir_all(root).unwrap();
        }
    }

    #[test]
    fn nothing_is_done_for_nvidia_or_intel() {
        let old = LINES.each_ref().map(before);
        let root = setup("other", false, [&old[0], &old[1]]);
        mend(&root).unwrap();
        assert_eq!((repair(&root), texts(&root)), (Repair::NotNeeded, old));
        fs::remove_dir_all(root).unwrap();
    }
}
