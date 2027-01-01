//! Copies of the whole vault, for another drive. Everything in a backup is
//! still encrypted, with the same password and recovery key.
//!
//! Nothing is ever deleted from a backup, and a good copy in it is never
//! replaced: if a vault file is damaged, its backup may be the last good one.

use super::*;
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};

const FOLDER: &str = "Hidden Room backup";
/// Encrypted, so it shows which vault the backup belongs to.
const MARK: &str = "backup.age";
const UNFINISHED: &str = "unfinished.txt";
/// Where the vault itself notes its last backup. Not part of a backup.
pub const RECORD: &str = "last-backup";
const ENTRANCE: &str = "entrance.json";
pub const STOPPED: &str = "Stopped because the vault was locked. Next time it goes on from there.";

type Progress<'a> = &'a dyn Fn(usize, usize);

#[derive(Serialize, Debug, Default)]
pub struct BackedUp {
    pub place: PathBuf,
    /// Files in the backup that were checked, including the new ones.
    pub good: usize,
    pub new: usize,
    /// In the backup, but no longer in the vault.
    pub extra: usize,
    pub failed: Vec<String>,
    pub same_drive: bool,
}

/// A file in the backup that the vault lacks, or has only a damaged copy of.
#[derive(Serialize, Clone, Debug)]
pub struct Missing {
    #[serde(skip)]
    pub id: String,
    pub name: String,
    pub folder: String,
}

#[derive(Serialize, Debug)]
pub struct Restored {
    pub files: usize,
    /// Files that the backup drive could not give back.
    pub unreadable: usize,
    pub unfinished: bool,
}

/// Lets go of a long copy as soon as the vault should lock.
struct Stoppable<'a, R> {
    inner: R,
    stop: &'a AtomicBool,
}

impl<R: Read> Read for Stoppable<'_, R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.stop.load(Ordering::SeqCst) {
            return Err(io::Error::other(STOPPED));
        }
        self.inner.read(buffer)
    }
}

fn go_on(stop: &AtomicBool) -> Result<()> {
    if stop.load(Ordering::SeqCst) { Err(STOPPED.into()) } else { Ok(()) }
}

fn is_id(name: &str) -> bool {
    name.len() == 32 && name.bytes().all(|b| b.is_ascii_hexdigit())
}

fn ids(files: &Path) -> Result<Vec<String>> {
    let mut found = vec![];
    for item in fs::read_dir(files).map_err(say("Could not look in the folder"))? {
        let name = item.map_err(say("Could not look in the folder"))?.file_name();
        found.extend(name.to_str().filter(|n| is_id(n)).map(str::to_owned));
    }
    found.sort();
    Ok(found)
}

/// Copies, reads the copy back and compares. The result keeps its "partial"
/// name, so the caller can look at it before it counts.
fn copy_checked(from: &Path, temp: &Path, stop: &AtomicBool) -> io::Result<()> {
    let copy = || {
        let source = OpenOptions::new().read(true).share_mode(SHARE_READ_DELETE).open(from)?;
        let mut target = File::create(temp)?;
        let written = copy_hashed(&mut Stoppable { inner: source, stop }, &mut target)?;
        target.sync_all()?;
        drop(target);
        let check = copy_hashed(&mut Stoppable { inner: File::open(temp)?, stop }, &mut io::sink())?;
        if check != written {
            return Err(io::Error::other("the copy did not match"));
        }
        Ok(())
    };
    copy().inspect_err(|_| {
        let _ = fs::remove_file(temp);
    })
}

fn replace_small(path: &Path, data: &[u8]) -> io::Result<()> {
    if fs::read(path).is_ok_and(|old| old == data) {
        return Ok(());
    }
    let temp = path.with_extension(PARTIAL);
    let mut file = File::create(&temp)?;
    file.write_all(data)?;
    file.sync_all()?;
    drop(file);
    if fs::read(&temp)? != data {
        return Err(io::Error::other("the copy did not match"));
    }
    fs::rename(&temp, path)
}

fn drive(path: &Path) -> Option<std::ffi::OsString> {
    Some(fs::canonicalize(path).ok()?.components().next()?.as_os_str().to_owned())
}

impl Vault {
    fn owns(&self, place: &Path) -> bool {
        fs::read(place.join(MARK)).is_ok_and(|mark| age::decrypt(&self.key, &mark).is_ok())
    }

    /// The backup in the chosen folder, or a free name for a new one. The backup
    /// of another vault is left alone.
    pub fn backup_place(&self, chosen: &Path) -> Result<PathBuf> {
        let full = fs::canonicalize(chosen).map_err(say("Could not open that folder"))?;
        let home = fs::canonicalize(&self.dir).map_err(say("Could not read the vault"))?;
        if full.starts_with(home) {
            return Err("Pick a folder outside the vault.".into());
        }
        if self.owns(chosen) {
            return Ok(chosen.to_owned());
        }
        (0..1_000)
            .map(|n| chosen.join(if n == 0 { FOLDER.to_owned() } else { format!("{FOLDER} ({n})") }))
            .find(|place| self.owns(place) || matches!(exists(place), Ok(false)))
            .ok_or("That folder has too many backups.".into())
    }

    /// True only if every byte is there and unchanged.
    fn is_good(&self, path: &Path, id: &str, stop: &AtomicBool) -> bool {
        self.open_blob(path, id).is_ok_and(|(entry, contents)| {
            copy_hashed(&mut Stoppable { inner: contents.reader, stop }, &mut io::sink())
                .is_ok_and(|(size, _)| size == entry.size)
        })
    }

    /// Copies a vault file between the vault and a backup. It only gets its
    /// final name after the copy was opened to the last byte.
    fn copy_blob(&self, from: &Path, to: &Path, id: &str, stop: &AtomicBool) -> Result<()> {
        let temp = to.with_extension(PARTIAL);
        copy_checked(from, &temp, stop).map_err(|e| e.to_string())?;
        if !self.is_good(&temp, id, stop) {
            let _ = fs::remove_file(&temp);
            return Err("This file is damaged.".into());
        }
        fs::rename(&temp, to).and_then(|_| flush(to)).map_err(|e| e.to_string())
    }

    /// Brings the backup up to date and checks every file in it.
    pub fn back_up(&self, place: &Path, stop: &AtomicBool, progress: Progress) -> Result<BackedUp> {
        let failed = say("The backup could not be written. Is the drive full or unplugged?");
        let started = millis(SystemTime::now()).unwrap_or(0);
        let files = place.join("files");
        fs::create_dir_all(&files).map_err(&failed)?;
        if !self.owns(place) {
            let mark = age::encrypt(&self.key.to_public(), b"Hidden Room backup").map_err(|e| e.to_string())?;
            replace_small(&place.join(MARK), &mark).map_err(&failed)?;
        }
        replace_small(&place.join(UNFINISHED), b"This backup was not finished. Back up again to complete it.").map_err(&failed)?;
        for item in fs::read_dir(&files).map_err(&failed)?.flatten() {
            if item.path().extension().is_some_and(|e| e == PARTIAL) {
                let _ = fs::remove_file(item.path());
            }
        }

        let mut result = BackedUp { place: place.to_owned(), same_drive: drive(place) == drive(&self.dir), ..Default::default() };
        // Both keys first. Without them the rest could not be opened.
        for name in [PASSWORD_FILE, RECOVERY_FILE] {
            let key = fs::read(self.dir.join(name)).map_err(say("Could not read the vault's key file"))?;
            age::Decryptor::new(&key[..]).map_err(|_| "The vault's key file is damaged, so nothing was backed up.")?;
            replace_small(&place.join(name), &key).map_err(&failed)?;
        }
        for item in fs::read_dir(&self.dir).map_err(say("Could not read the vault"))?.flatten() {
            let name = item.file_name().to_string_lossy().into_owned();
            let skip = [PASSWORD_FILE, RECOVERY_FILE, &format!("{RECORD}.age")].contains(&name.as_str());
            if skip || !(name.ends_with(".age") || name == ENTRANCE) {
                continue;
            }
            match fs::read(item.path()) {
                Ok(data) if name == ENTRANCE || age::decrypt(&self.key, &data).is_ok() => {
                    replace_small(&place.join(&name), &data).map_err(&failed)?
                }
                _ => result.failed.push(format!("{name}: could not be read")),
            }
        }

        let ours = ids(&self.dir.join("files"))?;
        for (n, id) in ours.iter().enumerate() {
            go_on(stop)?;
            progress(n + 1, ours.len());
            let (from, to) = (self.blob(id)?, files.join(id));
            // A file never changes under the same name, so a good copy is final
            if to.exists() && self.is_good(&to, id, stop) {
                result.good += 1;
                continue;
            }
            go_on(stop)?;
            match self.copy_blob(&from, &to, id, stop) {
                Ok(()) => {
                    result.good += 1;
                    result.new += 1;
                }
                Err(why) => {
                    go_on(stop)?;
                    if self.is_good(&from, id, stop) {
                        // The vault is fine, so the backup drive is the problem
                        return Err(failed(io::Error::other(why)));
                    }
                    let name = self.open_blob(&from, id).map(|(e, _)| join(&e.folder, &e.name));
                    result.failed.push(format!("{}: damaged in the vault", name.unwrap_or("One file".into())));
                }
            }
        }
        let ours: HashSet<_> = ours.into_iter().collect();
        result.extra = ids(&files)?.iter().filter(|id| !ours.contains(*id)).count();
        fs::remove_file(place.join(UNFINISHED)).map_err(&failed)?;
        let record = serde_json::json!({ "time": started, "place": place });
        self.save_data(RECORD, record.to_string().as_bytes())?;
        Ok(result)
    }

    /// Looks for good files in the backup that the vault lost.
    pub fn missing(&self, place: &Path, stop: &AtomicBool, progress: Progress) -> Result<Vec<Missing>> {
        if !self.owns(place) {
            return Err("There is no backup of this vault in that folder.".into());
        }
        let theirs = ids(&place.join("files"))?;
        let mut missing = vec![];
        for (n, id) in theirs.iter().enumerate() {
            go_on(stop)?;
            progress(n + 1, theirs.len());
            let ours = self.blob(id)?;
            if ours.exists() && self.is_good(&ours, id, stop) {
                continue;
            }
            if let Ok((entry, _)) = self.open_blob(&place.join("files").join(id), id) {
                missing.push(Missing { id: id.clone(), name: entry.name, folder: entry.folder });
            }
        }
        go_on(stop)?;
        Ok(missing)
    }

    pub fn bring_back(&self, place: &Path, files: &[Missing], stop: &AtomicBool, progress: Progress) -> Result<Report> {
        let mut report = Report::default();
        for (n, file) in files.iter().enumerate() {
            go_on(stop)?;
            progress(n + 1, files.len());
            match self.copy_blob(&place.join("files").join(&file.id), &self.blob(&file.id)?, &file.id, stop) {
                Ok(()) => report.done += 1,
                Err(why) => report.failed.push(format!("{}: {why}", join(&file.folder, &file.name))),
            }
        }
        go_on(stop)?;
        Ok(report)
    }
}

/// Rebuilds the vault from a backup, on a PC that has none. Needs no password:
/// everything is copied as it is, and opening it works as before.
pub fn restore(dir: &Path, chosen: &Path, stop: &AtomicBool, progress: Progress) -> Result<Restored> {
    if exists(dir)? {
        return Err("There is already a vault here. Nothing was changed.".into());
    }
    let is_backup = |p: &Path| p.join(PASSWORD_FILE).is_file() && p.join(RECOVERY_FILE).is_file() && p.join("files").is_dir();
    let place = [chosen.to_owned(), chosen.join(FOLDER)]
        .into_iter()
        .find(|p| is_backup(p))
        .ok_or(format!("There is no backup in that folder. Pick the folder called \"{FOLDER}\"."))?;

    let mut name = dir.file_name().ok_or("Bad vault folder.")?.to_owned();
    name.push(format!("-new-{}", hex(&random::<8>()?)));
    let staging = dir.with_file_name(name);
    let failed = say("The vault could not be restored. Nothing was changed");
    let make = || -> Result<Restored> {
        fs::create_dir_all(staging.join("files")).map_err(&failed)?;
        let copy = |name: &Path| {
            let to = staging.join(name);
            let temp = to.with_extension(PARTIAL);
            copy_checked(&place.join(name), &temp, stop).and_then(|_| fs::rename(&temp, &to)).map_err(&failed)
        };
        for item in fs::read_dir(&place).map_err(&failed)? {
            let name = item.map_err(&failed)?.file_name();
            let text = name.to_string_lossy();
            if text != MARK && (text.ends_with(".age") || text == ENTRANCE) {
                copy(Path::new(&name))?;
            }
        }
        let files = ids(&place.join("files"))?;
        let mut unreadable = 0;
        for (n, id) in files.iter().enumerate() {
            go_on(stop)?;
            progress(n + 1, files.len());
            let name = Path::new("files").join(id);
            if let Err(why) = copy(&name) {
                go_on(stop)?;
                // One bad spot on the drive must not keep the rest away
                let readable = File::open(place.join(&name)).and_then(|mut f| io::copy(&mut f, &mut io::sink())).is_ok();
                if readable {
                    return Err(why);
                }
                unreadable += 1;
            }
        }
        if dir.exists() {
            // Only works on an empty folder.
            fs::remove_dir(dir).map_err(&failed)?;
        }
        fs::rename(&staging, dir).map_err(&failed)?;
        Ok(Restored { files: files.len() - unreadable, unreadable, unfinished: place.join(UNFINISHED).exists() })
    };
    make().inspect_err(|_| {
        let _ = fs::remove_dir_all(&staging);
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const PW: &str = "correct horse battery";
    static GO: AtomicBool = AtomicBool::new(false);

    struct Setup {
        root: tempfile::TempDir,
        vault: Vault,
        recovery: String,
        usb: PathBuf,
    }

    fn setup(files: usize) -> Setup {
        let root = tempfile::tempdir().unwrap();
        let (vault, recovery) = create(&root.path().join("vault"), PW).unwrap();
        let usb = root.path().join("usb");
        fs::create_dir(&usb).unwrap();
        for n in 0..files {
            let path = root.path().join(format!("file{n}.txt"));
            fs::write(&path, format!("contents {n} ").repeat(20_000 * n + 1)).unwrap();
            vault.add(&path, if n % 2 == 1 { "Trip/Day 1" } else { "" }, false).unwrap();
        }
        Setup { root, vault, recovery, usb }
    }

    impl Setup {
        fn back_up(&self) -> BackedUp {
            self.vault.back_up(&self.vault.backup_place(&self.usb).unwrap(), &GO, &|_, _| ()).unwrap()
        }
        fn first(&self) -> (PathBuf, PathBuf) {
            let id = ids(&self.vault.dir.join("files")).unwrap().remove(0);
            (self.vault.dir.join("files").join(&id), self.usb.join(FOLDER).join("files").join(id))
        }
    }

    fn break_it(path: &Path) {
        let mut data = fs::read(path).unwrap();
        let at = data.len() - 5;
        data[at] ^= 1;
        fs::write(path, data).unwrap();
    }

    fn contents(vault: &Vault) -> Vec<(String, String, Vec<u8>)> {
        let mut all: Vec<_> = vault.list().unwrap().files.into_iter().map(|f| {
            let data = vault.view(&f.id).unwrap().1.read_part(0, f.size as usize).unwrap();
            (f.folder, f.name, data)
        }).collect();
        all.sort();
        all
    }

    #[test]
    fn a_lost_vault_comes_back_whole() {
        let s = setup(4);
        s.vault.save_data("browser", b"my sites").unwrap();
        let before = contents(&s.vault);
        let result = s.back_up();
        assert_eq!((result.good, result.new, result.failed.len(), result.same_drive), (4, 4, 0, true));
        let dir = s.vault.dir.clone();
        drop(s.vault);
        assert!(restore(&dir, &s.usb, &GO, &|_, _| ()).unwrap_err().contains("already"));
        fs::remove_dir_all(&dir).unwrap();
        let back = restore(&dir, &s.usb, &GO, &|_, _| ()).unwrap();
        assert_eq!((back.files, back.unfinished), (4, false));
        let vault = unlock(&dir, PW).unwrap();
        assert_eq!(contents(&vault), before);
        assert_eq!(vault.load_data("browser").unwrap().unwrap(), b"my sites");
        drop(vault);
        recover(&dir, &s.recovery, "another password").unwrap();
    }

    #[test]
    fn only_new_files_are_copied_and_nothing_is_deleted() {
        let s = setup(2);
        s.back_up();
        let deleted = s.first().0;
        let extra = s.root.path().join("later.txt");
        fs::write(&extra, "later").unwrap();
        s.vault.add(&extra, "", false).unwrap();
        fs::remove_file(deleted).unwrap();
        let result = s.back_up();
        assert_eq!((result.good, result.new, result.extra), (2, 1, 1));
        let missing = s.vault.missing(&result.place, &GO, &|_, _| ()).unwrap();
        assert_eq!(missing.len(), 1);
        assert_eq!(s.vault.bring_back(&result.place, &missing, &GO, &|_, _| ()).unwrap().done, 1);
        assert_eq!(contents(&s.vault).len(), 3);
    }

    #[test]
    fn a_damaged_vault_file_never_replaces_its_good_backup() {
        let s = setup(2);
        s.back_up();
        let (ours, theirs) = s.first();
        let good = fs::read(&theirs).unwrap();
        break_it(&ours);
        s.back_up();
        assert_eq!(fs::read(&theirs).unwrap(), good);
        let place = s.usb.join(FOLDER);
        let missing = s.vault.missing(&place, &GO, &|_, _| ()).unwrap();
        s.vault.bring_back(&place, &missing, &GO, &|_, _| ()).unwrap();
        assert_eq!(fs::read(&ours).unwrap(), good);
    }

    #[test]
    fn a_damaged_backup_is_repaired_and_a_damaged_original_reported() {
        let s = setup(2);
        s.back_up();
        let (ours, theirs) = s.first();
        break_it(&theirs);
        assert_eq!(s.back_up().new, 1);
        assert_eq!(fs::read(&ours).unwrap(), fs::read(&theirs).unwrap());
        // Damaged on both sides: told, and neither is touched
        break_it(&theirs);
        break_it(&ours);
        let before = fs::read(&theirs).unwrap();
        let result = s.back_up();
        assert_eq!((result.good, result.failed.len()), (1, 1));
        assert_eq!(fs::read(&theirs).unwrap(), before);
    }

    #[test]
    fn another_vaults_backup_is_left_alone() {
        let (a, b) = (setup(1), setup(1));
        let first = a.back_up().place;
        let second = b.vault.backup_place(&a.usb).unwrap();
        assert_ne!(first, second);
        assert!(b.vault.missing(&first, &GO, &|_, _| ()).is_err());
        // Choosing the backup itself, or its parent, means the same
        assert_eq!(a.vault.backup_place(&first).unwrap(), first);
        assert!(a.vault.backup_place(&a.vault.dir.join("files")).is_err());
        // Someone's own folder with the same name is not touched either
        let other = a.root.path().join("other");
        fs::create_dir_all(other.join(FOLDER)).unwrap();
        fs::write(other.join(FOLDER).join("mine.txt"), "x").unwrap();
        assert!(a.vault.backup_place(&other).unwrap().ends_with("Hidden Room backup (1)"));
    }

    #[test]
    fn stopping_is_safe_and_the_next_one_goes_on() {
        let s = setup(4);
        let stop = AtomicBool::new(false);
        let place = s.vault.backup_place(&s.usb).unwrap();
        let halfway = |n, _| if n == 3 { stop.store(true, Ordering::SeqCst) };
        assert_eq!(s.vault.back_up(&place, &stop, &halfway).unwrap_err(), STOPPED);
        assert!(place.join(UNFINISHED).exists() && s.vault.load_data(RECORD).unwrap().is_none());
        assert_eq!(ids(&place.join("files")).unwrap().len(), 2);
        let again = s.back_up();
        assert_eq!((again.good, again.new), (4, 2));
        assert!(!place.join(UNFINISHED).exists());
        assert!(!fs::read_dir(place.join("files")).unwrap().any(|f| f.unwrap().path().extension().is_some()));
    }

    #[test]
    fn a_backup_shows_nothing_readable() {
        let s = setup(3);
        let place = s.back_up().place;
        for item in fs::read_dir(place.join("files")).unwrap().chain(fs::read_dir(&place).unwrap()).flatten() {
            if let Ok(data) = fs::read(item.path()) {
                let text = String::from_utf8_lossy(&data);
                assert!(!text.contains("contents") && !text.contains("file1") && !text.contains("Trip"));
            }
        }
    }

    #[test]
    fn one_unreadable_file_does_not_stop_a_restore() {
        let s = setup(3);
        s.back_up();
        // Held by another program, which looks like a bad spot on the drive
        let _held = OpenOptions::new().read(true).share_mode(0).open(s.first().1).unwrap();
        let dir = s.root.path().join("again");
        let back = restore(&dir, &s.usb, &GO, &|_, _| ()).unwrap();
        assert_eq!((back.files, back.unreadable), (2, 1));
        assert_eq!(contents(&unlock(&dir, PW).unwrap()).len(), 2);
    }

    #[test]
    fn a_failed_restore_leaves_nothing() {
        let s = setup(2);
        s.back_up();
        let dir = s.root.path().join("elsewhere").join("vault");
        fs::create_dir(dir.parent().unwrap()).unwrap();
        let stop = AtomicBool::new(true);
        assert!(restore(&dir, &s.usb, &stop, &|_, _| ()).is_err());
        assert_eq!(fs::read_dir(dir.parent().unwrap()).unwrap().count(), 0);
        assert!(restore(&dir, s.root.path(), &GO, &|_, _| ()).unwrap_err().contains("no backup"));
    }
}
