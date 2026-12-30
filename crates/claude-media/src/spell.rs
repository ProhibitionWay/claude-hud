//! The spell checker that comes with Windows. It works on this PC and sends nothing. One for each thread, made when first asked.

use std::cell::OnceCell;
use windows::{
    Win32::{
        Globalization::{GetUserDefaultLocaleName, ISpellChecker, ISpellCheckerFactory, SpellCheckerFactory},
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, IEnumString,
        },
    },
    core::{HSTRING, PCWSTR, PWSTR},
};

thread_local! {
    static CHECKER: OnceCell<Option<ISpellChecker>> = const { OnceCell::new() };
}

/// In the language of the user, else in US English.
fn open() -> Option<ISpellChecker> {
    // SAFETY: plain COM calls. "Already started another way" is fine.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let all: ISpellCheckerFactory = CoCreateInstance(&SpellCheckerFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let mut name = [0u16; 85];
        let long = usize::try_from(GetUserDefaultLocaleName(&mut name)).unwrap_or_default();
        let own = String::from_utf16_lossy(&name[..long.saturating_sub(1)]);
        let known = |l: &str| !l.is_empty() && all.IsSupported(&HSTRING::from(l)).is_ok_and(|b| b.as_bool());
        let language = [own.as_str(), "en-US"].into_iter().find(|l| known(l))?;
        all.CreateSpellChecker(&HSTRING::from(language)).ok()
    }
}

fn with<R>(ask: impl FnOnce(&ISpellChecker) -> R) -> Option<R> {
    CHECKER.with(|c| c.get_or_init(open).as_ref().map(ask))
}

/// Whether Windows does not know this word. Without a checker no word is wrong.
pub fn wrong(word: &str) -> bool {
    with(|c| {
        // SAFETY: the text lives through the call; one error is enough to know.
        unsafe {
            c.Check(&HSTRING::from(word)).is_ok_and(|errors| {
                let mut error = None;
                errors.Next(&mut error).is_ok() && error.is_some()
            })
        }
    })
    .unwrap_or_default()
}

/// What it may have been meant to be, the likeliest first.
pub fn suggestions(word: &str) -> Vec<String> {
    with(|c| {
        // SAFETY: the list is read one by one, and each text is freed once.
        unsafe { c.Suggest(&HSTRING::from(word)).map(|all| read(&all)).unwrap_or_default() }
    })
    .unwrap_or_default()
}

/// # Safety
/// `all` has to be a list of texts from COM.
unsafe fn read(all: &IEnumString) -> Vec<String> {
    let mut found = Vec::new();
    while found.len() < 6 {
        let mut one = [PWSTR::null()];
        let mut got = 0;
        // SAFETY: room for one text; COM gives it to us to free.
        unsafe {
            if all.Next(&mut one, Some(&mut got)).is_err() || got == 0 {
                break;
            }
            found.extend(PCWSTR(one[0].0).to_string().ok());
            CoTaskMemFree(Some(one[0].0.cast()));
        }
    }
    found
}

#[cfg(test)]
mod tests {
    #[test]
    fn windows_knows_a_wrong_word_and_what_was_meant() {
        assert!(!super::wrong("receive"));
        assert!(super::wrong("recieve"), "needs a dictionary of Windows for English");
        assert!(super::suggestions("recieve").iter().any(|s| s == "receive"));
    }
}
