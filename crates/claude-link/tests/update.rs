//! Which version the app runs, with faked good and bad ones.

use claude_link::{Updater, check};
use std::{fs, path::Path, time::Duration};

const FAKE: &str = env!("CARGO_BIN_EXE_fake-claude");

struct Pc {
    _dir: tempfile::TempDir,
    up: Updater,
}

impl Pc {
    fn new() -> Pc {
        let dir = tempfile::tempdir().unwrap();
        let (versions, home) = (dir.path().join("versions"), dir.path().join("home"));
        fs::create_dir(&versions).unwrap();
        Pc { _dir: dir, up: Updater { versions, home, patience: Duration::from_secs(3) } }
    }

    fn install(&self, version: &str) {
        fs::copy(FAKE, self.up.versions.join(version)).unwrap();
    }
}

fn why(version: &str) -> Result<(), String> {
    let pc = Pc::new();
    pc.install(version);
    let work = tempfile::tempdir().unwrap();
    check(&pc.up.versions.join(version), work.path(), Duration::from_secs(3))
}

#[test]
fn check_names_what_is_broken() {
    assert_eq!(why("9.0.0"), Ok(()));
    assert_eq!(why("9.0.1").unwrap_err(), "it does not list its permission modes");
    assert_eq!(why("9.0.2").unwrap_err(), "its list of models can't be read");
    assert_eq!(why("9.0.3").unwrap_err(), "it did not ask before writing a file");
    assert_eq!(why("9.0.4").unwrap_err(), "no sign of the end of the answer");
}

#[test]
fn a_bad_version_is_refused_and_the_good_one_stays() {
    let pc = Pc::new();
    pc.install("9.0.0");
    let first = pc.up.look();
    let good = first.good.clone().unwrap();
    assert!(good.exe.starts_with(&pc.up.home) && first.refused.is_none() && first.unclear.is_none());

    pc.install("9.0.2");
    let now = pc.up.look();
    assert_eq!(now.good, first.good);
    let (bad, why) = now.refused.clone().unwrap();
    assert_eq!((bad.version, why.as_str()), ([9, 0, 2], "its list of models can't be read"));
    assert_eq!(pc.up.known(), now, "remembered, also after a restart");

    // Claude cleans up its old versions: ours stays.
    fs::remove_file(pc.up.versions.join("9.0.0")).unwrap();
    assert_eq!(pc.up.look(), now);

    // The next version is fine again; the old copy goes.
    pc.install("9.1.0");
    let now = pc.up.look();
    assert_eq!(now.good.unwrap().version, [9, 1, 0]);
    assert!(now.refused.is_none() && !good.exe.exists());
    assert_eq!(fs::read_dir(pc.up.home.join("check")).unwrap().count(), 0, "nothing left behind");
}

#[test]
fn an_older_version_is_used_if_the_newest_is_bad_from_the_start() {
    let pc = Pc::new();
    pc.install("9.0.0");
    pc.install("9.0.3");
    let now = pc.up.look();
    assert_eq!(now.good.unwrap().version, [9, 0, 0]);
    assert_eq!(now.refused.unwrap().0.version, [9, 0, 3]);
}

#[test]
fn no_version_is_blamed_when_the_good_one_fails_too() {
    let pc = Pc::new();
    pc.install("9.0.0");
    let good = pc.up.look().good.unwrap();
    // Our good copy stops working as well, as it would without a network.
    let broken = |to: &Path| fs::write(to, "x").unwrap();
    broken(&good.exe);
    pc.install("9.0.2");
    let now = pc.up.look();
    assert!(now.refused.is_none());
    assert!(now.unclear.is_some());
    // Later it works again, and the check is repeated.
    fs::copy(FAKE, &good.exe).unwrap();
    assert!(pc.up.look().refused.is_some());
}
