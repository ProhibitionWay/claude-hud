//! Keeps a secret in a file so that only this Windows user can read it: a copy of the file is of no use elsewhere. It does not
//! protect against programs of the same user.

use std::ptr::{null, null_mut};
use windows_sys::Win32::{
    Foundation::LocalFree,
    Security::Cryptography::{CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData},
};

fn through(data: &[u8], hide: bool) -> Option<Vec<u8>> {
    let given = CRYPT_INTEGER_BLOB { cbData: u32::try_from(data.len()).ok()?, pbData: data.as_ptr().cast_mut() };
    let mut made = CRYPT_INTEGER_BLOB { cbData: 0, pbData: null_mut() };
    // SAFETY: `given` lives through the call and is only read; `made` is filled by Windows and freed below.
    let fine = unsafe {
        if hide {
            CryptProtectData(&given, null(), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut made)
        } else {
            CryptUnprotectData(&given, null_mut(), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut made)
        }
    };
    if fine == 0 || made.pbData.is_null() {
        return None;
    }
    // SAFETY: Windows gave this many bytes at this place, and they are ours to free.
    unsafe {
        let all = std::slice::from_raw_parts(made.pbData, made.cbData as usize).to_vec();
        LocalFree(made.pbData.cast());
        Some(all)
    }
}

pub fn hide(data: &[u8]) -> Option<Vec<u8>> {
    through(data, true)
}

pub fn show(data: &[u8]) -> Option<Vec<u8>> {
    through(data, false)
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_secret_comes_back_and_a_changed_one_does_not() {
        let mut kept = super::hide(b"a key").unwrap();
        assert!(!kept.windows(5).any(|w| w == b"a key"));
        assert_eq!(super::show(&kept).unwrap(), b"a key");
        let last = kept.len() - 1;
        kept[last] ^= 1;
        assert!(super::show(&kept).is_none());
    }
}
