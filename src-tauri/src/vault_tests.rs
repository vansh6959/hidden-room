use super::*;
use std::process::Command;
use tempfile::TempDir;

const PW: &str = "correct horse battery";

struct Setup {
    _root: TempDir,
    dir: PathBuf,
    outside: PathBuf,
    vault: Option<Vault>,
    recovery: String,
}

impl Setup {
    fn new() -> Setup {
        let root = tempfile::tempdir().unwrap();
        let (dir, outside) = (root.path().join("vault"), root.path().join("outside"));
        fs::create_dir(&outside).unwrap();
        let (vault, recovery) = create(&dir, PW).unwrap();
        Setup { _root: root, dir, outside, vault: Some(vault), recovery }
    }
    fn vault(&mut self) -> &mut Vault {
        self.vault.as_mut().unwrap()
    }
    fn file(&self, name: &str, data: &[u8]) -> PathBuf {
        let path = self.outside.join(name);
        fs::write(&path, data).unwrap();
        path
    }
    fn blobs(&self) -> Vec<PathBuf> {
        fs::read_dir(self.dir.join("files")).unwrap().map(|f| f.unwrap().path()).collect()
    }
}

/// Repeatable data that does not repeat inside itself.
fn data(size: usize) -> Vec<u8> {
    let mut x = 0x2545F4914F6CDD1Du64;
    (0..size)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x as u8
        })
        .collect()
}

#[test]
fn files_of_many_sizes_come_back_identical() {
    let mut s = Setup::new();
    // Around the 64 KB pieces the encryption works in, where mistakes would hide
    for size in [0, 1, 65_400, 65_535, 65_536, 65_537, 131_072, 3_000_001] {
        let original = data(size);
        let path = s.file("test.bin", &original);
        let time = fs::metadata(&path).unwrap().modified().unwrap();
        let added = s.vault().add(&path, "", true).unwrap();
        assert!(added.original_removed && !path.exists());
        assert_eq!(s.vault().list().unwrap().files[0].name, "test.bin");

        let outside = s.outside.clone();
        let out = s.vault().take_out(&added.entry.id, &outside).unwrap();
        assert!(out.removed_from_vault);
        assert!(fs::read(&out.path).unwrap() == original, "size {size}");
        assert_eq!(millis(fs::metadata(&out.path).unwrap().modified().unwrap()), millis(time));
        assert!(s.blobs().is_empty());
        fs::remove_file(out.path).unwrap();
    }
}

#[test]
fn original_stays_unless_asked() {
    let mut s = Setup::new();
    let path = s.file("keep.txt", b"keep me");
    assert!(!s.vault().add(&path, "", false).unwrap().original_removed);
    assert_eq!(fs::read(path).unwrap(), b"keep me");
}

#[test]
fn names_survive_and_do_not_leak() {
    let mut s = Setup::new();
    let names = ["फोटो 🏖️.jpg", "no ending", ".hidden", "a.b.c.txt"];
    for name in names {
        let path = s.file(name, b"SECRETCONTENT");
        s.vault().add(&path, "", true).unwrap();
    }
    let mut found: Vec<_> = s.vault().list().unwrap().files.into_iter().map(|f| f.name).collect();
    let mut wanted = names.map(String::from).to_vec();
    found.sort();
    wanted.sort();
    assert_eq!(found, wanted);
    for blob in s.blobs() {
        let raw = fs::read(&blob).unwrap();
        for secret in [&b"SECRETCONTENT"[..], b"hidden", b"a.b.c"] {
            assert!(!raw.windows(secret.len()).any(|w| w == secret));
        }
        assert_eq!(blob.file_name().unwrap().len(), 32);
    }
}

#[test]
fn passwords_and_recovery() {
    let mut s = Setup::new();
    let path = s.file("a.txt", b"hello");
    let id = s.vault().add(&path, "", true).unwrap().entry.id;
    assert!(unlock(&s.dir, PW).err().unwrap().contains("already open"));
    s.vault = None;

    assert!(unlock(&s.dir, "wrong password").is_err());
    assert!(recover(&s.dir, "0000-0000", "a new password").is_err());
    assert!(recover(&s.dir, &s.recovery, "short").is_err());
    assert!(unlock(&s.dir, PW).is_ok());

    // Typed sloppily: lower case, no dashes, letter o for zero
    let typed = s.recovery.to_lowercase().replace('-', " ").replace('0', "o");
    let vault = recover(&s.dir, &typed, "a new password").unwrap();
    let new_key = vault.renew_recovery_key().unwrap();
    drop(vault);
    assert!(unlock(&s.dir, PW).is_err());
    assert!(recover(&s.dir, &s.recovery, "another password").is_err());
    drop(recover(&s.dir, &new_key, "third password").unwrap());

    let vault = unlock(&s.dir, "third password").unwrap();
    let out = vault.take_out(&id, &s.outside).unwrap();
    assert_eq!(fs::read(out.path).unwrap(), b"hello");
}

#[test]
fn never_makes_a_vault_over_another() {
    let s = Setup::new();
    assert!(create(&s.dir, PW).is_err());
    // Even if the password file is gone, the rest must be left alone
    fs::remove_file(s.dir.join(PASSWORD_FILE)).unwrap();
    assert!(create(&s.dir, PW).is_err());
    drop(s.vault);
    assert!(recover(&s.dir, &s.recovery, "a new password").is_ok());
    assert!(unlock(&s.dir, "a new password").is_ok());
}

#[test]
fn any_damage_is_noticed_and_nothing_is_deleted() {
    let mut s = Setup::new();
    let path = s.file("a.bin", &data(200_000));
    let id = s.vault().add(&path, "", false).unwrap().entry.id;
    fs::remove_file(&path).unwrap();
    let blob = s.blobs().remove(0);
    let good = fs::read(&blob).unwrap();
    let outside = s.outside.clone();

    let mut versions: Vec<Vec<u8>> = vec![vec![], good[..good.len() - 1].to_vec()];
    // Cut off exactly where a piece of the encryption ends
    versions.push(good[..good.len() - (good.len() % 65_552)].to_vec());
    versions.push([&good[..], b"x"].concat());
    for at in (0..good.len()).step_by(good.len() / 60).chain([good.len() - 1]) {
        let mut bad = good.clone();
        bad[at] ^= 1;
        versions.push(bad);
    }
    for (n, bad) in versions.iter().enumerate() {
        fs::write(&blob, bad).unwrap();
        assert!(s.vault().take_out(&id, &outside).is_err(), "version {n}");
        assert!(blob.exists());
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 0, "version {n}");
    }
    fs::write(&blob, b"junk").unwrap();
    assert_eq!(s.vault().list().unwrap().damaged, [id.clone()]);

    fs::write(&blob, &good).unwrap();
    assert!(s.vault().take_out(&id, &outside).is_ok());
}

#[test]
fn swapped_vault_files_are_noticed() {
    let mut s = Setup::new();
    for name in ["a.txt", "b.txt"] {
        let path = s.file(name, name.as_bytes());
        s.vault().add(&path, "", true).unwrap();
    }
    let blobs = s.blobs();
    fs::remove_file(&blobs[1]).unwrap();
    fs::rename(&blobs[0], &blobs[1]).unwrap();
    let listing = s.vault().list().unwrap();
    assert_eq!((listing.files.len(), listing.damaged.len()), (0, 1));
}

#[test]
fn a_bad_copy_never_costs_the_file() {
    let mut s = Setup::new();
    let original = data(100_000);
    let path = s.file("a.bin", &original);
    let outside = s.outside.clone();
    let spoil = |step: Step, path: &Path| {
        if step == Step::CopyWritten {
            let mut bytes = fs::read(path).unwrap();
            let middle = bytes.len() / 2;
            bytes[middle] ^= 1;
            fs::write(path, bytes).unwrap();
        }
    };

    s.vault().hook = Some(Box::new(spoil));
    assert!(s.vault().add(&path, "", true).is_err());
    assert!(fs::read(&path).unwrap() == original);
    assert!(s.blobs().is_empty());

    s.vault().hook = None;
    let id = s.vault().add(&path, "", true).unwrap().entry.id;
    s.vault().hook = Some(Box::new(spoil));
    assert!(s.vault().take_out(&id, &outside).is_err());
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);

    s.vault().hook = None;
    let out = s.vault().take_out(&id, &outside).unwrap();
    assert!(fs::read(out.path).unwrap() == original);
}

#[test]
fn taking_out_never_overwrites() {
    let mut s = Setup::new();
    let path = s.file("a.txt", b"from the vault");
    let id = s.vault().add(&path, "", true).unwrap().entry.id;
    s.file("a.txt", b"someone else");
    fs::create_dir(s.outside.join("a (1).txt")).unwrap();
    let outside = s.outside.clone();
    let out = s.vault().take_out(&id, &outside).unwrap();
    assert_eq!(out.path, outside.join("a (2).txt"));
    assert_eq!(fs::read(outside.join("a.txt")).unwrap(), b"someone else");
}

#[test]
fn refuses_what_it_cannot_keep_safe() {
    let mut s = Setup::new();
    let (dir, outside) = (s.dir.clone(), s.outside.clone());
    let path = s.file("busy.txt", b"being written");
    let writer = OpenOptions::new().append(true).open(&path).unwrap();
    assert!(s.vault().add(&path, "", true).is_err());
    drop(writer);
    assert!(path.exists());

    assert!(s.vault().add(&outside, "", true).is_err());
    assert!(s.vault().add(&dir.join(PASSWORD_FILE), "", true).is_err());
    assert!(s.vault().add(&outside.join("missing.txt"), "", true).is_err());
    let id = s.vault().add(&path, "", true).unwrap().entry.id;
    assert!(s.vault().take_out(&id, &dir.join("files")).is_err());
    assert!(s.vault().take_out("..\\password.age", &outside).is_err());
}

#[test]
fn a_replaced_original_is_not_deleted() {
    let mut s = Setup::new();
    let path = s.file("a.txt", b"old");
    let watched = path.clone();
    s.vault().hook = Some(Box::new(move |step, _| {
        if step == Step::CopyInPlace {
            fs::rename(&watched, watched.with_extension("old")).unwrap();
            fs::write(&watched, b"new, never added").unwrap();
        }
    }));
    assert!(!s.vault().add(&path, "", true).unwrap().original_removed);
    assert_eq!(fs::read(path).unwrap(), b"new, never added");
}

/// Kills a real second program at every step, then looks for the file.
#[test]
fn crashes_never_lose_the_file() {
    let original = data(300_000);
    for action in ["add", "take_out"] {
        for step in ["CopyWritten", "CopyChecked", "CopyInPlace"] {
            if (action, step) == ("take_out", "CopyChecked") {
                continue; // taking out has no such step
            }
            let mut s = Setup::new();
            let path = s.file("a.bin", &original);
            let mut id = String::new();
            if action == "take_out" {
                id = s.vault().add(&path, "", true).unwrap().entry.id;
            }
            s.vault = None;

            let run = Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "vault::tests::crash_helper", "--ignored", "--nocapture"])
                .env("CRASH_DIR", &s.dir)
                .env("CRASH_OUTSIDE", &s.outside)
                .env("CRASH_ID", &id)
                .env("CRASH_STEP", step)
                .output()
                .unwrap();
            assert!(!run.status.success());
            assert!(String::from_utf8_lossy(&run.stdout).contains("crashing now"), "{action} {step}");

            let vault = unlock(&s.dir, PW).unwrap();
            let listing = vault.list().unwrap();
            assert!(listing.damaged.is_empty());
            assert!(s.blobs().iter().all(|b| b.extension().is_none()), "leftovers");
            if action == "add" {
                assert!(fs::read(&path).unwrap() == original, "{action} {step}");
                assert_eq!(listing.files.len(), (step == "CopyInPlace") as usize);
            } else {
                assert_eq!(listing.files.len(), 1, "{action} {step}");
            }
            if let Some(file) = listing.files.first() {
                let out = vault.take_out(&file.id, &s.outside).unwrap();
                assert!(fs::read(out.path).unwrap() == original);
            }
        }
    }
}

#[test]
#[ignore = "started by crashes_never_lose_the_file"]
fn crash_helper() {
    let Ok(dir) = std::env::var("CRASH_DIR") else { return };
    let outside = PathBuf::from(std::env::var("CRASH_OUTSIDE").unwrap());
    let id = std::env::var("CRASH_ID").unwrap();
    let wanted = std::env::var("CRASH_STEP").unwrap();
    let mut vault = unlock(Path::new(&dir), PW).unwrap();
    vault.hook = Some(Box::new(move |step, _| {
        if format!("{step:?}") == wanted {
            println!("crashing now");
            std::process::abort();
        }
    }));
    if id.is_empty() {
        let _ = vault.add(&outside.join("a.bin"), "", true);
    } else {
        let _ = vault.take_out(&id, &outside);
    }
}

fn add_all(s: &mut Setup, path: &Path, into: &str, remove: bool) -> Report {
    s.vault().add_all(&[path.to_owned()], into, remove, &|_, _| {}).unwrap()
}

/// Every file below a folder, as "sub/name" with its contents.
fn tree(dir: &Path) -> Vec<(String, Vec<u8>)> {
    fn walk(root: &Path, dir: &Path, found: &mut Vec<(String, Vec<u8>)>) {
        for item in fs::read_dir(dir).unwrap() {
            let path = item.unwrap().path();
            if path.is_dir() {
                walk(root, &path, found);
            } else {
                let name = path.strip_prefix(root).unwrap().to_str().unwrap().replace('\\', "/");
                found.push((name, fs::read(&path).unwrap()));
            }
        }
    }
    let mut found = vec![];
    walk(dir, dir, &mut found);
    found.sort();
    found
}

fn make_trip(s: &Setup) -> PathBuf {
    let trip = s.outside.join("Trip");
    fs::create_dir_all(trip.join("Day 1/more")).unwrap();
    fs::create_dir_all(trip.join("empty")).unwrap();
    fs::write(trip.join("a.txt"), b"top").unwrap();
    fs::write(trip.join("Day 1/a.txt"), b"first day").unwrap();
    fs::write(trip.join("Day 1/more/b.bin"), data(100_000)).unwrap();
    trip
}

#[test]
fn folders_come_back_identical() {
    let mut s = Setup::new();
    let trip = make_trip(&s);
    let before = tree(&trip);
    let report = add_all(&mut s, &trip, "", true);
    assert_eq!((report.done, report.kept.len(), report.failed.len()), (3, 0, 0));
    assert!(!trip.exists());

    // Only the inner folder first, then the rest
    let outside = s.outside.clone();
    let (day, _) = s.vault().take_out_folder("Trip/Day 1", &outside, &|_, _| {}).unwrap();
    assert_eq!(tree(&day).len(), 2);
    assert_eq!(s.vault().list().unwrap().files.len(), 1);
    add_all(&mut s, &day, "Trip", true);
    let (path, report) = s.vault().take_out_folder("Trip", &outside, &|_, _| {}).unwrap();
    assert_eq!((report.done, report.failed.len()), (3, 0));
    assert!(tree(&path) == before);
    assert!(s.blobs().is_empty());
}

#[test]
fn same_named_folders_stay_apart() {
    let mut s = Setup::new();
    let trip = make_trip(&s);
    add_all(&mut s, &trip, "", false);
    add_all(&mut s, &trip, "", false);
    let files = s.vault().list().unwrap().files;
    assert_eq!(files.iter().filter(|f| f.folder.starts_with("Trip (1)")).count(), 3);

    // "Trip" must not also take "Trip (1)", nor land inside the old folder
    let outside = s.outside.clone();
    let (path, report) = s.vault().take_out_folder("Trip", &outside, &|_, _| {}).unwrap();
    assert_eq!((report.done, path), (3, outside.join("Trip (1)")));
    assert_eq!(tree(&trip).len(), 3);
}

#[test]
fn files_that_cannot_be_added_keep_their_folder() {
    let mut s = Setup::new();
    let trip = make_trip(&s);
    let busy = OpenOptions::new().append(true).open(trip.join("Day 1/a.txt")).unwrap();
    let report = add_all(&mut s, &trip, "", true);
    drop(busy);
    assert_eq!((report.done, report.failed.len()), (2, 1));
    assert_eq!(tree(&trip), [("Day 1/a.txt".to_string(), b"first day".to_vec())]);
}

#[test]
fn folder_links_are_not_followed() {
    let mut s = Setup::new();
    let trip = make_trip(&s);
    let other = s.outside.join("other");
    fs::create_dir(&other).unwrap();
    fs::write(other.join("mine.txt"), b"leave me").unwrap();
    let made = Command::new("cmd")
        .args(["/c", "mklink", "/J"])
        .args([trip.join("link"), other.clone()])
        .output()
        .unwrap();
    assert!(made.status.success());
    let report = add_all(&mut s, &trip, "", true);
    assert_eq!((report.done, report.failed.len()), (3, 1));
    assert_eq!(fs::read(other.join("mine.txt")).unwrap(), b"leave me");
}

#[test]
fn the_vault_cannot_swallow_itself() {
    let mut s = Setup::new();
    let (dir, parent) = (s.dir.clone(), s.dir.parent().unwrap().to_owned());
    for folder in [dir.join("files"), dir, parent] {
        let report = add_all(&mut s, &folder, "", true);
        assert_eq!((report.done, report.failed.len()), (0, 1));
    }
    let path = s.file("a.txt", b"a");
    for bad in ["..", "a/../..", "C:", "a//b", "/a", "a\\b"] {
        assert!(s.vault().add(&path, bad, true).is_err(), "{bad}");
    }
}

#[test]
fn parts_can_be_read_from_anywhere() {
    let mut s = Setup::new();
    let original = data(300_000);
    let path = s.file("a.bin", &original);
    let id = s.vault().add(&path, "", false).unwrap().entry.id;
    let (_, mut contents) = s.vault().view(&id).unwrap();
    for (from, len) in [(250_000, 50_000), (0, 10), (65_400, 200), (299_999, 1), (0, 300_000)] {
        let part = contents.read_part(from, len).unwrap();
        assert!(part == original[from as usize..from as usize + len], "{from}");
    }
    assert!(contents.read_part(299_999, 2).is_err());
}

/// Files locked before folders existed have no folder in their header.
#[test]
fn older_vault_files_still_open() {
    let mut s = Setup::new();
    let id = "0123456789abcdef0123456789abcdef";
    let header = format!(r#"{{"id":"{id}","name":"old.txt","size":5,"modified":null,"added":1}}"#);
    let plain = [&(header.len() as u32).to_le_bytes()[..], header.as_bytes(), b"hello"].concat();
    let locked = age::encrypt(&s.vault().key.to_public(), &plain).unwrap();
    fs::write(s.dir.join("files").join(id), locked).unwrap();

    assert_eq!(s.vault().list().unwrap().files[0].folder, "");
    let outside = s.outside.clone();
    let out = s.vault().take_out(id, &outside).unwrap();
    assert_eq!(fs::read(out.path).unwrap(), b"hello");
}

#[test]
fn own_data_is_kept_encrypted() {
    let mut s = Setup::new();
    assert_eq!(s.vault().load_data("browser").unwrap(), None);
    s.vault().save_data("browser", b"MYSITES one").unwrap();
    s.vault().save_data("browser", b"MYSITES two").unwrap();
    assert_eq!(s.vault().load_data("browser").unwrap().unwrap(), b"MYSITES two");
    let raw = fs::read(s.dir.join("browser.age")).unwrap();
    assert!(!raw.windows(7).any(|w| w == b"MYSITES"));
    fs::write(s.dir.join("browser.age"), b"junk").unwrap();
    assert!(s.vault().load_data("browser").is_err());
}

#[test]
fn things_from_memory_are_locked_too() {
    let mut s = Setup::new();
    for size in [0, 1, 65_536, 1_000_000] {
        let entry = s.vault().add_data("Page.pdf", "Saved pages", &data(size)).unwrap();
        let (found, mut contents) = s.vault().view(&entry.id).unwrap();
        assert_eq!((found.name.as_str(), found.folder.as_str()), ("Page.pdf", "Saved pages"));
        assert_eq!(contents.read_part(0, size).unwrap(), data(size));
    }
    for name in ["", "..", "a/b", "a\\b", "c:x"] {
        assert!(s.vault().add_data(name, "", b"x").is_err());
    }
    assert_eq!(s.blobs().len(), 4);
}

#[test]
fn any_title_becomes_a_usable_name() {
    for (title, name) in [
        ("News: \"What?\" <1/2>", "News What 1 2.pdf"),
        ("  ..  ", "Page.pdf"),
        ("", "Page.pdf"),
        ("con", "Page con.pdf"),
        ("Contact", "Contact.pdf"),
        ("a\nb\tc", "a b c.pdf"),
        ("../../x", "x.pdf"),
        ("日本語 ✓", "日本語 ✓.pdf"),
    ] {
        assert_eq!(tidy_name(title, "pdf"), name);
        assert!(is_plain(name));
    }
    assert!(tidy_name(&"é".repeat(500), "png").chars().count() <= 124);
    assert!(tidy_name(&"word ".repeat(100), "png").chars().count() <= 125);
    let s = Setup::new();
    fs::write(s.outside.join(tidy_name("News: <1/2>?", "pdf")), "x").unwrap();
}
