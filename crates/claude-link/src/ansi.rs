//! Text of programs that write file names in the old encoding of Windows, as Mercurial does.

use windows_sys::Win32::Globalization::{CP_ACP, MultiByteToWideChar};

/// Line by line, since one text can hold both: what is not UTF-8 is read in the encoding this Windows is set to.
pub fn text(bytes: &[u8]) -> String {
    let lines = bytes.split_inclusive(|b| *b == b'\n' || *b == 0);
    lines.map(|l| std::str::from_utf8(l).map_or_else(|_| old(l), str::to_owned)).collect()
}

fn old(bytes: &[u8]) -> String {
    let Ok(long) = i32::try_from(bytes.len()) else { return String::from_utf8_lossy(bytes).into_owned() };
    // Never more units than bytes.
    let mut wide = vec![0u16; bytes.len()];
    // SAFETY: both pointers are valid for the lengths given with them.
    let n = unsafe { MultiByteToWideChar(CP_ACP, 0, bytes.as_ptr(), long, wide.as_mut_ptr(), long) };
    String::from_utf16_lossy(&wide[..usize::try_from(n).unwrap_or(0)])
}

#[test]
fn both_encodings_are_read() {
    assert_eq!(text("ü\n日本\0x".as_bytes()), "ü\n日本\0x");
    assert_eq!(text(b""), "");
    let mixed = text(b"plain\n\xfc.txt\n\xc3\xbc");
    assert!(mixed.starts_with("plain\n") && mixed.ends_with(".txt\nü") && !mixed.contains('\0'), "{mixed}");
}
