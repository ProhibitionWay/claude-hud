//! Deletes files so that what was in them is not left on the disk: it is overwritten first, and the name goes too. An SSD may still keep
//! old blocks that no program can reach.

use std::{
    ffi::OsString,
    fs::{self, File, OpenOptions},
    io::{self, Write},
    os::windows::{
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawHandle,
    },
    path::{Path, PathBuf},
};
use windows_sys::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_READONLY, FILE_ATTRIBUTE_REPARSE_POINT,
    FILE_FLAG_OPEN_REPARSE_POINT, GetFileInformationByHandle,
};

/// Whether the same content has another name somewhere: then it is not only ours.
fn has_other_names(file: &File) -> bool {
    // SAFETY: a plain struct of numbers, for which zeros are fine.
    let mut about: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: the handle is open as long as `file` lives, and Windows fills the struct.
    let fine = unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut about) };
    fine == 0 || about.nNumberOfLinks != 1
}

fn overwrite(path: &Path) -> io::Result<()> {
    // A link itself, and not what it leads to.
    let mut file = OpenOptions::new().write(true).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT).open(path)?;
    let about = file.metadata()?;
    if !about.is_file() || about.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 || has_other_names(&file) {
        return Ok(());
    }
    let (nothing, mut left) = (vec![0; 1 << 20], about.len());
    while left > 0 {
        let part = left.min(nothing.len() as u64);
        file.write_all(&nothing[..part as usize])?;
        left -= part;
    }
    // Else Windows may never write it, as the file is deleted right after.
    file.sync_all()
}

/// Of the link itself, if it is one.
fn can_be_written(path: &Path) -> io::Result<()> {
    let about = fs::symlink_metadata(path)?;
    if about.file_attributes() & (FILE_ATTRIBUTE_READONLY | FILE_ATTRIBUTE_REPARSE_POINT) == FILE_ATTRIBUTE_READONLY {
        let mut may = about.permissions();
        #[expect(clippy::permissions_set_readonly_false, reason = "only Windows, where it is one attribute")]
        may.set_readonly(false);
        fs::set_permissions(path, may)?;
    }
    Ok(())
}

/// Deletes a file, or a folder with all that is in it. What a link leads to stays as it is.
pub fn wipe(path: &Path) -> io::Result<()> {
    let about = fs::symlink_metadata(path)?;
    let link = about.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0;
    if about.is_dir() || link && about.file_attributes() & FILE_ATTRIBUTE_DIRECTORY != 0 {
        if !link {
            for one in fs::read_dir(path)? {
                wipe(&one?.path())?;
            }
        }
        return fs::remove_dir(path);
    }
    can_be_written(path)?;
    if !link {
        overwrite(path)?;
    }
    // The entry of a deleted file stays for a while, with its name.
    let bare = (0..100).map(|n| path.with_file_name(format!("{n}.gone"))).find(|p| fs::symlink_metadata(p).is_err());
    match bare.filter(|bare| fs::rename(path, bare).is_ok()) {
        Some(bare) => fs::remove_file(bare),
        None => fs::remove_file(path),
    }
}

fn with(file: &Path, more: &str) -> PathBuf {
    let mut name: OsString = file.as_os_str().to_owned();
    name.push(more);
    name.into()
}

/// Puts this into the file, and nothing of what was there before is left. A crash in between leaves one of the two whole (`mend`).
pub fn replace(file: &Path, bytes: &[u8]) -> io::Result<()> {
    let (new, old) = (with(file, ".new"), with(file, ".old"));
    mend(file);
    fs::write(&new, bytes)?;
    match fs::rename(file, &old) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    fs::rename(&new, file)?;
    match wipe(&old) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// After a crash in `replace`: the file is there again, and what was left beside it is gone.
pub fn mend(file: &Path) {
    let (new, old) = (with(file, ".new"), with(file, ".old"));
    if !file.exists() && old.exists() {
        let _ = fs::rename(&old, file);
    }
    for left in [new, old] {
        let _ = wipe(&left);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Another name for the same content shows what became of it.
    #[test]
    fn what_was_in_a_file_is_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.txt");
        fs::write(&file, "a secret").unwrap();
        overwrite(&file).unwrap();
        assert_eq!(fs::read(&file).unwrap(), [0; 8]);
        let large = vec![7; (1 << 20) + 5];
        fs::write(&file, &large).unwrap();
        overwrite(&file).unwrap();
        assert!(fs::read(&file).unwrap() == vec![0; large.len()]);
        wipe(&file).unwrap();
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
        assert_eq!(wipe(&file).unwrap_err().kind(), io::ErrorKind::NotFound);
    }

    #[test]
    fn a_folder_goes_as_a_whole_and_nothing_outside_is_touched() {
        let dir = tempfile::tempdir().unwrap();
        let (gone, own) = (dir.path().join("gone"), dir.path().join("own"));
        fs::create_dir_all(gone.join("deep/deeper")).unwrap();
        fs::create_dir_all(&own).unwrap();
        for file in [own.join("a.txt"), own.join("b.txt"), gone.join("deep/deeper/c.txt"), gone.join("locked.txt")] {
            fs::write(file, "content").unwrap();
        }
        let mut may = fs::metadata(gone.join("locked.txt")).unwrap().permissions();
        may.set_readonly(true);
        fs::set_permissions(gone.join("locked.txt"), may).unwrap();
        // The same content under a second name, and a folder that is a link: Claude could have made both.
        fs::hard_link(own.join("a.txt"), gone.join("a.txt")).unwrap();
        let made =
            std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(gone.join("link")).arg(&own).output();
        assert!(made.unwrap().status.success() && gone.join("link/b.txt").exists());
        wipe(&gone).unwrap();
        assert!(!gone.exists());
        for file in ["a.txt", "b.txt"] {
            assert_eq!(fs::read_to_string(own.join(file)).unwrap(), "content", "{file}");
        }
    }

    #[test]
    fn a_new_version_leaves_nothing_of_the_old_one_and_survives_a_crash() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("kept.bin");
        let names = || fs::read_dir(dir.path()).unwrap().map(|e| e.unwrap().file_name()).collect::<Vec<_>>();
        replace(&file, b"one").unwrap();
        replace(&file, b"two").unwrap();
        assert_eq!((fs::read(&file).unwrap().as_slice(), names().len()), (&b"two"[..], 1));
        // It crashed after the old one was put aside, and before that.
        fs::rename(&file, with(&file, ".old")).unwrap();
        fs::write(with(&file, ".new"), "three").unwrap();
        mend(&file);
        assert_eq!((fs::read(&file).unwrap().as_slice(), names().len()), (&b"two"[..], 1));
        fs::write(with(&file, ".new"), "thr").unwrap();
        mend(&file);
        assert_eq!((fs::read(&file).unwrap().as_slice(), names().len()), (&b"two"[..], 1));
    }
}
