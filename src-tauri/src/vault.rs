//! The vault: a folder of encrypted files.
//!
//! All encryption is done by the `age` library. What is in the vault folder:
//!   password.age   the vault's master key, locked with the password
//!   recovery.age   the same master key, locked with the recovery key
//!   files/<id>     one encrypted file each; its real name is encrypted inside it
//!
//! There is no separate index, so there is no list that can be lost or disagree
//! with the files. The rule everywhere: a file is only removed from one place
//! after its copy in the other place was read back and matched.

pub mod backup;

use age::secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const MIN_PASSWORD: usize = 10;

const PASSWORD_FILE: &str = "password.age";
const RECOVERY_FILE: &str = "recovery.age";
const PARTIAL: &str = "partial";
const MAX_HEADER: usize = 1024 * 1024;

// How slow each password guess is. 18 needs about 256 MB of memory per guess.
const WORK_FACTOR: u8 = if cfg!(test) { 8 } else { 18 };

// Windows sharing flags: others may read or delete the file, but not write to it.
const SHARE_READ_DELETE: u32 = 0x1 | 0x4;

type Result<T> = std::result::Result<T, String>;

/// Stored encrypted at the start of every vault file.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Entry {
    pub id: String,
    pub name: String,
    /// Where it is inside the vault, like "Trip/Day 1". Empty for the top.
    #[serde(default)]
    pub folder: String,
    pub size: u64,
    /// Milliseconds since 1970, or none if Windows did not tell us.
    pub modified: Option<u64>,
    pub added: u64,
}

#[derive(Serialize, Debug, Default)]
pub struct Listing {
    pub files: Vec<Entry>,
    /// Vault files that could not be opened. They are never deleted.
    pub damaged: Vec<String>,
}

/// What happened when adding or taking out several files.
#[derive(Serialize, Debug, Default)]
pub struct Report {
    pub done: usize,
    /// Files that were copied, but could not be removed from the old place.
    pub kept: Vec<String>,
    pub failed: Vec<String>,
}

#[derive(Debug)]
pub struct Added {
    pub entry: Entry,
    pub original_removed: bool,
}

#[derive(Serialize, Debug)]
pub struct TakenOut {
    pub path: PathBuf,
    pub removed_from_vault: bool,
}

/// The decrypted contents of a vault file, read piece by piece in memory.
pub struct Contents {
    reader: age::stream::StreamReader<BufReader<File>>,
    /// Where the contents begin, after our own header.
    start: u64,
}

impl Contents {
    pub fn read_part(&mut self, from: u64, len: usize) -> io::Result<Vec<u8>> {
        self.reader.seek(SeekFrom::Start(self.start + from))?;
        let mut part = vec![0; len];
        self.reader.read_exact(&mut part)?;
        Ok(part)
    }
}

/// Points where tests damage files or crash the program.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Step {
    CopyWritten,
    CopyChecked,
    CopyInPlace,
}

/// An open vault. Dropping it locks the vault.
pub struct Vault {
    dir: PathBuf,
    key: age::pq::Identity,
    _lock: File,
    #[cfg(test)]
    hook: Option<Box<dyn Fn(Step, &Path) + Send>>,
}

fn say(what: &str) -> impl Fn(io::Error) -> String + '_ {
    move |e| format!("{what}: {e}")
}

fn millis(time: SystemTime) -> Option<u64> {
    let ms = time.duration_since(UNIX_EPOCH).ok()?.as_millis();
    u64::try_from(ms).ok()
}

fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0u8; N];
    getrandom::fill(&mut bytes).map_err(|e| format!("Windows gave no random numbers: {e}"))?;
    Ok(bytes)
}

// ---------- Keys ----------

// 32 characters without the easily confused I, L, O and U.
const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// 28 characters of 5 random bits each: 140 bits, far beyond guessing.
fn new_recovery_key() -> Result<String> {
    let chars: Vec<char> = random::<28>()?
        .iter()
        .map(|b| ALPHABET[(b & 31) as usize] as char)
        .collect();
    let groups: Vec<String> = chars.chunks(4).map(|c| c.iter().collect()).collect();
    Ok(groups.join("-"))
}

/// Forgives lower case, spaces, missing dashes and lookalike letters.
fn tidy_recovery_key(typed: &str) -> SecretString {
    let tidy: String = typed
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| match c.to_ascii_uppercase() {
            'O' => '0',
            'I' | 'L' => '1',
            c => c,
        })
        .collect();
    SecretString::from(tidy)
}

fn check_new_password(password: &str) -> Result<()> {
    if password.chars().count() < MIN_PASSWORD {
        return Err(format!("Use at least {MIN_PASSWORD} characters."));
    }
    Ok(())
}

/// Locks the master key with a secret. The new file replaces the old one only
/// after it has been read back and opened.
fn save_key(path: &Path, key: &age::pq::Identity, secret: SecretString) -> Result<()> {
    let mut recipient = age::scrypt::Recipient::new(secret.clone());
    recipient.set_work_factor(WORK_FACTOR);
    let locked = age::encrypt(&recipient, key.to_string().expose_secret().as_bytes())
        .map_err(|e| format!("Could not lock the key: {e}"))?;

    let temp = path.with_extension(PARTIAL);
    let mut file = File::create(&temp).map_err(say("Could not save the key"))?;
    file.write_all(&locked)
        .and_then(|_| file.sync_all())
        .map_err(say("Could not save the key"))?;
    drop(file);

    let opened = load_key(&temp, secret)?;
    if opened.to_string().expose_secret() != key.to_string().expose_secret() {
        return Err("The saved key did not match. Nothing was changed.".into());
    }
    fs::rename(&temp, path).map_err(say("Could not save the key"))?;
    flush(path).map_err(say("Could not save the key"))
}

fn load_key(path: &Path, secret: SecretString) -> Result<age::pq::Identity> {
    let locked = fs::read(path).map_err(say("Could not read the vault's key file"))?;
    let mut identity = age::scrypt::Identity::new(secret);
    identity.set_max_work_factor(WORK_FACTOR);
    let plain = SecretString::from(
        age::decrypt(&identity, &locked)
            .ok()
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .ok_or("That does not open the vault.")?,
    );
    plain
        .expose_secret()
        .parse()
        .map_err(|_| "The vault's key file is damaged.".to_string())
}

/// Makes Windows write the file, and its new name, all the way to the disk.
fn flush(path: &Path) -> io::Result<()> {
    OpenOptions::new().write(true).open(path)?.sync_all()
}

// ---------- Opening and creating ----------

pub fn exists(dir: &Path) -> Result<bool> {
    match fs::read_dir(dir) {
        Ok(mut items) => Ok(items.next().is_some()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        // Never treat "cannot look" as "not there": that would offer a new vault.
        Err(e) => Err(format!("Could not look in the vault folder: {e}")),
    }
}

/// Makes a new vault and returns it with its recovery key.
pub fn create(dir: &Path, password: &str) -> Result<(Vault, String)> {
    check_new_password(password)?;
    if exists(dir)? {
        return Err("There is already a vault here.".into());
    }

    // Built next to its final place, then renamed, so a crash never leaves half
    // a vault. Files are only added after the rename, so a leftover holds none.
    let mut name = dir.file_name().ok_or("Bad vault folder.")?.to_owned();
    name.push(format!("-new-{}", hex(&random::<8>()?)));
    let staging = dir.with_file_name(name);
    let make = || -> Result<String> {
        fs::create_dir_all(staging.join("files")).map_err(say("Could not make the vault"))?;
        let key = age::pq::Identity::generate();
        let recovery = new_recovery_key()?;
        save_key(&staging.join(RECOVERY_FILE), &key, tidy_recovery_key(&recovery))?;
        save_key(&staging.join(PASSWORD_FILE), &key, SecretString::from(password.to_owned()))?;
        if dir.exists() {
            // Only works on an empty folder.
            fs::remove_dir(dir).map_err(say("Could not make the vault"))?;
        }
        fs::rename(&staging, dir).map_err(say("Could not make the vault"))?;
        Ok(recovery)
    };
    let recovery = make().inspect_err(|_| {
        let _ = fs::remove_dir_all(&staging);
    })?;
    Ok((unlock(dir, password)?, recovery))
}

pub fn unlock(dir: &Path, password: &str) -> Result<Vault> {
    let secret = SecretString::from(password.to_owned());
    Vault::open(dir, load_key(&dir.join(PASSWORD_FILE), secret)?)
}

/// Opens the vault with the recovery key and sets a new password.
pub fn recover(dir: &Path, recovery: &str, new_password: &str) -> Result<Vault> {
    check_new_password(new_password)?;
    let key = load_key(&dir.join(RECOVERY_FILE), tidy_recovery_key(recovery))?;
    let vault = Vault::open(dir, key)?;
    let secret = SecretString::from(new_password.to_owned());
    save_key(&dir.join(PASSWORD_FILE), &vault.key, secret)?;
    Ok(vault)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A plain name, with nothing in it that could lead to another folder.
fn is_plain(name: &str) -> bool {
    !name.contains(['/', '\\', ':']) && Path::new(name).file_name().is_some_and(|n| n == name)
}

fn is_vault_folder(folder: &str) -> bool {
    folder.is_empty() || folder.split('/').all(is_plain)
}

fn join(folder: &str, name: &str) -> String {
    if folder.is_empty() { name.to_owned() } else { format!("{folder}/{name}") }
}

/// Makes a file name out of any text, such as the title of a page. Windows must
/// accept it too, for when the file is taken out.
pub fn tidy_name(text: &str, ending: &str) -> String {
    let clean: String = text
        .chars()
        .map(|c| if c.is_control() || r#"<>:"/\|?*"#.contains(c) { ' ' } else { c })
        .collect();
    let mut name = String::new();
    for word in clean.split_whitespace() {
        if name.chars().count() + word.chars().count() > 120 {
            if name.is_empty() {
                name = word.chars().take(120).collect();
            }
            break;
        }
        if !name.is_empty() {
            name.push(' ');
        }
        name.push_str(word);
    }
    let name = name.trim_matches(['.', ' ']);
    // Windows keeps names such as CON and NUL for itself, with any ending
    let first = name.split('.').next().unwrap_or_default().trim_end().to_ascii_uppercase();
    let taken = ["CON", "PRN", "AUX", "NUL"].contains(&first.as_str())
        || (first.len() == 4 && (first.starts_with("COM") || first.starts_with("LPT")));
    match name {
        "" => format!("Page.{ending}"),
        name if taken => format!("Page {name}.{ending}"),
        name => format!("{name}.{ending}"),
    }
}

/// Copies everything and returns the size and fingerprint of what was copied.
fn copy_hashed(from: &mut dyn Read, to: &mut dyn Write) -> io::Result<(u64, [u8; 32])> {
    let mut hash = Sha256::new();
    let mut size = 0;
    let mut buffer = vec![0u8; 256 * 1024];
    loop {
        let n = match from.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        hash.update(&buffer[..n]);
        to.write_all(&buffer[..n])?;
        size += n as u64;
    }
    Ok((size, hash.finalize().into()))
}

impl Vault {
    fn open(dir: &Path, key: age::pq::Identity) -> Result<Vault> {
        let lock = File::create(dir.join("lock")).map_err(say("Could not open the vault"))?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => {
                return Err("The vault is already open in another window.".into())
            }
            Err(TryLockError::Error(e)) => return Err(say("Could not open the vault")(e)),
        }
        fs::create_dir_all(dir.join("files")).map_err(say("Could not open the vault"))?;
        let vault = Vault {
            dir: dir.to_owned(),
            key,
            _lock: lock,
            #[cfg(test)]
            hook: None,
        };
        vault.clear_partials()?;
        Ok(vault)
    }

    /// Removes half-written copies from a crash. Safe, because the original is
    /// never touched before its copy has lost the "partial" ending.
    fn clear_partials(&self) -> Result<()> {
        for item in fs::read_dir(self.dir.join("files")).map_err(say("Could not read the vault"))? {
            let path = item.map_err(say("Could not read the vault"))?.path();
            if path.extension().is_some_and(|e| e == PARTIAL) {
                let _ = fs::remove_file(path);
            }
        }
        Ok(())
    }

    fn at(&self, _step: Step, _path: &Path) {
        #[cfg(test)]
        if let Some(hook) = &self.hook {
            hook(_step, _path);
        }
    }

    fn blob(&self, id: &str) -> Result<PathBuf> {
        if id.len() != 32 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("Unknown file.".into());
        }
        Ok(self.dir.join("files").join(id))
    }

    /// Replaces the recovery key. The old one stops working.
    pub fn renew_recovery_key(&self) -> Result<String> {
        let recovery = new_recovery_key()?;
        save_key(&self.dir.join(RECOVERY_FILE), &self.key, tidy_recovery_key(&recovery))?;
        Ok(recovery)
    }

    /// Opens a vault file and reads its header. The reader gives the contents,
    /// and fails if any byte was changed or cut off.
    fn open_blob(&self, path: &Path, id: &str) -> Result<(Entry, Contents)> {
        let bad = |_| "This vault file is damaged.".to_string();
        let file = File::open(path).map_err(say("Could not open the vault file"))?;
        let mut reader = age::Decryptor::new_buffered(BufReader::new(file))
            .and_then(|d| d.decrypt(std::iter::once(&self.key as &dyn age::Identity)))
            .map_err(|_| "This vault file is damaged.")?;

        let mut len = [0u8; 4];
        reader.read_exact(&mut len).map_err(bad)?;
        let len = u32::from_le_bytes(len) as usize;
        if len > MAX_HEADER {
            return Err("This vault file is damaged.".into());
        }
        let mut header = vec![0u8; len];
        reader.read_exact(&mut header).map_err(bad)?;
        let entry: Entry =
            serde_json::from_slice(&header).map_err(|_| "This vault file is damaged.")?;
        if entry.id != id || !is_plain(&entry.name) || !is_vault_folder(&entry.folder) {
            return Err("This vault file is not the one it claims to be.".into());
        }
        Ok((entry, Contents { reader, start: 4 + len as u64 }))
    }

    /// Saves a small piece of the app's own data, encrypted. The old copy is
    /// replaced only after the new one was read back and matched.
    pub fn save_data(&self, name: &str, data: &[u8]) -> Result<()> {
        let path = self.dir.join(format!("{name}.age"));
        let temp = path.with_extension(PARTIAL);
        let failed = say("Could not save");
        let locked = age::encrypt(&self.key.to_public(), data).map_err(|e| format!("Could not encrypt: {e}"))?;
        let mut file = File::create(&temp).map_err(&failed)?;
        file.write_all(&locked).and_then(|_| file.sync_all()).map_err(&failed)?;
        drop(file);
        let check = fs::read(&temp).map_err(&failed)?;
        if !age::decrypt(&self.key, &check).is_ok_and(|back| back == data) {
            return Err("The saved copy did not match, so the old one was kept.".into());
        }
        fs::rename(&temp, &path).map_err(&failed)
    }

    pub fn load_data(&self, name: &str) -> Result<Option<Vec<u8>>> {
        match fs::read(self.dir.join(format!("{name}.age"))) {
            Ok(locked) => age::decrypt(&self.key, &locked).map(Some).map_err(|_| "The saved data is damaged.".into()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("Could not read the saved data: {e}")),
        }
    }

    /// Opens a file for looking at it. Nothing is written to the disk.
    pub fn view(&self, id: &str) -> Result<(Entry, Contents)> {
        self.open_blob(&self.blob(id)?, id)
    }

    pub fn list(&self) -> Result<Listing> {
        let mut listing = Listing::default();
        for item in fs::read_dir(self.dir.join("files")).map_err(say("Could not read the vault"))? {
            let name = item.map_err(say("Could not read the vault"))?.file_name();
            let name = name.to_string_lossy().into_owned();
            if name.ends_with(".partial") {
                continue;
            }
            match self.blob(&name).and_then(|path| self.open_blob(&path, &name)) {
                Ok((entry, _)) => listing.files.push(entry),
                Err(_) => listing.damaged.push(name),
            }
        }
        listing.files.sort_by_key(|f| (std::cmp::Reverse(f.added), f.name.to_lowercase()));
        Ok(listing)
    }

    /// Adds files and whole folders to a folder of the vault. One file failing
    /// does not stop the others.
    pub fn add_all(
        &self,
        sources: &[PathBuf],
        into: &str,
        remove_originals: bool,
        progress: &dyn Fn(usize, usize),
    ) -> Result<Report> {
        let mut report = Report::default();
        let mut files: Vec<(PathBuf, String)> = vec![];
        let mut folders: Vec<PathBuf> = vec![];
        for source in sources {
            if !fs::symlink_metadata(source).is_ok_and(|m| m.is_dir()) {
                files.push((source.clone(), into.to_owned()));
                continue;
            }
            match self.new_folder_name(source, into) {
                Ok(name) => collect(source, &join(into, &name), &mut files, &mut folders, &mut report.failed),
                Err(e) => report.failed.push(format!("{}: {e}", source.display())),
            }
        }
        for (n, (path, folder)) in files.iter().enumerate() {
            progress(n + 1, files.len());
            let shown = join(folder, &path.file_name().unwrap_or_default().to_string_lossy());
            match self.add(path, folder, remove_originals) {
                Ok(added) => {
                    report.done += 1;
                    if remove_originals && !added.original_removed {
                        report.kept.push(shown);
                    }
                }
                Err(e) => report.failed.push(format!("{shown}: {e}")),
            }
        }
        if remove_originals {
            // Inner folders first. Windows refuses this for any folder that
            // still has something in it, so nothing can be lost here.
            for folder in folders.iter().rev() {
                let _ = fs::remove_dir(folder);
            }
        }
        Ok(report)
    }

    /// Checks a folder can be added, and picks "Trip (1)" if "Trip" is taken.
    fn new_folder_name(&self, source: &Path, into: &str) -> Result<String> {
        let full = fs::canonicalize(source).map_err(say("Could not open the folder"))?;
        let home = fs::canonicalize(&self.dir).map_err(say("Could not read the vault"))?;
        if full.starts_with(&home) || home.starts_with(&full) {
            return Err("The vault itself is in there.".into());
        }
        let name = source
            .file_name()
            .ok_or("Pick a folder, not a whole drive.")?
            .to_str()
            .ok_or("This folder's name has characters the vault cannot store.")?;
        let taken: Vec<String> =
            self.list()?.files.iter().map(|f| f.folder.to_lowercase() + "/").collect();
        let is_free = |name: &str| {
            let path = join(into, name).to_lowercase() + "/";
            !taken.iter().any(|t| t.starts_with(&path))
        };
        if is_free(name) {
            return Ok(name.to_owned());
        }
        (1..10_000)
            .map(|n| format!("{name} ({n})"))
            .find(|name| is_free(name))
            .ok_or("The vault has too many folders with this name.".into())
    }

    /// Adds a file. The original is only deleted if asked, and only after the
    /// encrypted copy was opened again and matched it byte for byte.
    pub fn add(&self, source: &Path, folder: &str, remove_original: bool) -> Result<Added> {
        if !is_vault_folder(folder) {
            return Err("Unknown folder.".into());
        }
        let kind = fs::symlink_metadata(source).map_err(say("Could not open the file"))?;
        if !kind.is_file() {
            return Err("Only normal files can go in the vault, not folders or shortcuts to them.".into());
        }
        let full = fs::canonicalize(source).map_err(say("Could not open the file"))?;
        let home = fs::canonicalize(&self.dir).map_err(say("Could not read the vault"))?;
        if full.starts_with(home) {
            return Err("That file is part of the vault itself.".into());
        }
        let name = source
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or("This file's name has characters the vault cannot store.")?
            .to_owned();

        // While this is open, no other program can change the file.
        let original = OpenOptions::new()
            .read(true)
            .share_mode(SHARE_READ_DELETE)
            .open(source)
            .map_err(say("Could not open the file. Another program may be using it"))?;
        let info = original.metadata().map_err(say("Could not read the file"))?;
        let entry = Entry {
            id: hex(&random::<16>()?),
            name,
            folder: folder.to_owned(),
            size: info.len(),
            modified: info.modified().ok().and_then(millis),
            added: millis(SystemTime::now()).unwrap_or(0),
        };

        let path = self.blob(&entry.id)?;
        let temp = path.with_extension(PARTIAL);
        self.write_checked_copy(&mut &original, &entry, &temp).inspect_err(|_| {
            let _ = fs::remove_file(&temp);
        })?;
        fs::rename(&temp, &path).map_err(say("Could not save the encrypted copy"))?;
        // From here the vault has the file. A failure below just keeps both.
        let on_disk = flush(&path).is_ok();
        self.at(Step::CopyInPlace, &path);

        let original_removed = remove_original && on_disk && delete_if_same(source, &original);
        Ok(Added { entry, original_removed })
    }

    /// Locks something that only exists in memory, so no normal copy of it ever
    /// touches the disk.
    pub fn add_data(&self, name: &str, folder: &str, data: &[u8]) -> Result<Entry> {
        if !is_plain(name) || !is_vault_folder(folder) {
            return Err("This name cannot be used in the vault.".into());
        }
        let now = millis(SystemTime::now());
        let entry = Entry {
            id: hex(&random::<16>()?),
            name: name.to_owned(),
            folder: folder.to_owned(),
            size: data.len() as u64,
            modified: now,
            added: now.unwrap_or(0),
        };
        let path = self.blob(&entry.id)?;
        let temp = path.with_extension(PARTIAL);
        self.write_checked_copy(&mut &*data, &entry, &temp)
            .and_then(|_| fs::rename(&temp, &path).map_err(say("Could not save the encrypted copy")))
            .inspect_err(|_| {
                let _ = fs::remove_file(&temp);
            })?;
        let _ = flush(&path);
        Ok(entry)
    }

    fn write_checked_copy(&self, original: &mut dyn Read, entry: &Entry, temp: &Path) -> Result<()> {
        let failed = say("Could not write the encrypted copy");
        let header = serde_json::to_vec(entry).map_err(|e| e.to_string())?;
        if header.len() > MAX_HEADER {
            return Err("This file's name is too long.".into());
        }

        let file = File::create_new(temp).map_err(&failed)?;
        let recipient = self.key.to_public();
        let mut writer = age::Encryptor::with_recipients(std::iter::once(&recipient as &dyn age::Recipient))
            .map_err(|e| format!("Could not encrypt: {e}"))?
            .wrap_output(BufWriter::new(file))
            .map_err(&failed)?;
        writer.write_all(&(header.len() as u32).to_le_bytes()).map_err(&failed)?;
        writer.write_all(&header).map_err(&failed)?;
        let (size, hash) = copy_hashed(original, &mut writer).map_err(&failed)?;
        let file = writer
            .finish()
            .and_then(|w| w.into_inner().map_err(|e| e.into_error()))
            .map_err(&failed)?;
        file.sync_all().map_err(&failed)?;
        drop(file);
        self.at(Step::CopyWritten, temp);

        let (_, mut copy) = self.open_blob(temp, &entry.id)?;
        let check = copy_hashed(&mut copy.reader, &mut io::sink())
            .map_err(say("The encrypted copy could not be read back"))?;
        if check != (size, hash) || size != entry.size {
            return Err("The encrypted copy did not match, so it was thrown away. Your file was not touched.".into());
        }
        self.at(Step::CopyChecked, temp);
        Ok(())
    }

    /// Puts a file back in a normal folder. It only leaves the vault after the
    /// normal copy was read back and matched.
    pub fn take_out(&self, id: &str, folder: &Path) -> Result<TakenOut> {
        let blob = self.blob(id)?;
        let (entry, mut contents) = self.open_blob(&blob, id)?;
        let full = fs::canonicalize(folder).map_err(say("Could not open that folder"))?;
        let home = fs::canonicalize(&self.dir).map_err(say("Could not read the vault"))?;
        if full.starts_with(home) {
            return Err("Pick a folder outside the vault.".into());
        }

        let (file, path) = create_free_name(folder, &entry.name)?;
        let write = || -> Result<()> {
            let failed = say("Could not write the file");
            let mut writer = BufWriter::new(&file);
            let (size, hash) = copy_hashed(&mut contents.reader, &mut writer)
                .map_err(say("Could not take the file out. It is still in the vault"))?;
            writer.flush().map_err(&failed)?;
            drop(writer);
            if let Some(ms) = entry.modified {
                let _ = file.set_modified(UNIX_EPOCH + Duration::from_millis(ms));
            }
            file.sync_all().map_err(&failed)?;
            drop(file);
            self.at(Step::CopyWritten, &path);

            let mut copy = File::open(&path).map_err(say("Could not check the file"))?;
            let check = copy_hashed(&mut copy, &mut io::sink()).map_err(say("Could not check the file"))?;
            if check != (size, hash) || size != entry.size {
                return Err("The copy did not match, so it was thrown away. Your file is still in the vault.".into());
            }
            Ok(())
        };
        write().inspect_err(|_| {
            let _ = fs::remove_file(&path);
        })?;
        self.at(Step::CopyInPlace, &path);
        let removed_from_vault = fs::remove_file(&blob).is_ok();
        Ok(TakenOut { path, removed_from_vault })
    }

    /// Takes out a vault folder with everything in it, as a new folder.
    pub fn take_out_folder(
        &self,
        folder: &str,
        target: &Path,
        progress: &dyn Fn(usize, usize),
    ) -> Result<(PathBuf, Report)> {
        let inside = format!("{folder}/");
        let mut files = self.list()?.files;
        files.retain(|f| format!("{}/", f.folder).starts_with(&inside));
        if folder.is_empty() || files.is_empty() {
            return Err("Unknown folder.".into());
        }
        let name = folder.rsplit('/').next().unwrap_or(folder);
        let ((), root) = first_free(target, name, "", |path| fs::create_dir(path))?;

        let mut report = Report::default();
        for (n, file) in files.iter().enumerate() {
            progress(n + 1, files.len());
            let below = file.folder[folder.len()..].trim_start_matches('/');
            let place = root.join(below);
            let result = fs::create_dir_all(&place)
                .map_err(say("Could not make the folder"))
                .and_then(|_| self.take_out(&file.id, &place));
            let shown = join(&file.folder, &file.name);
            match result {
                Ok(out) => {
                    report.done += 1;
                    if !out.removed_from_vault {
                        report.kept.push(shown);
                    }
                }
                Err(e) => report.failed.push(format!("{shown}: {e}")),
            }
        }
        Ok((root, report))
    }
}

/// Finds every file in a folder. Links to other places are not followed.
fn collect(
    dir: &Path,
    folder: &str,
    files: &mut Vec<(PathBuf, String)>,
    folders: &mut Vec<PathBuf>,
    failed: &mut Vec<String>,
) {
    folders.push(dir.to_owned());
    let items = match fs::read_dir(dir).and_then(|items| items.collect::<io::Result<Vec<_>>>()) {
        Ok(items) => items,
        Err(e) => return failed.push(format!("{folder}: could not look inside: {e}")),
    };
    for item in items {
        let (path, name) = (item.path(), item.file_name());
        let shown = join(folder, &name.to_string_lossy());
        match (item.file_type(), name.to_str()) {
            (Err(e), _) => failed.push(format!("{shown}: {e}")),
            (Ok(_), None) => failed.push(format!("{shown}: this name has characters the vault cannot store.")),
            (Ok(kind), Some(_)) if kind.is_dir() => collect(&path, &shown, files, folders, failed),
            (Ok(_), Some(_)) => files.push((path, folder.to_owned())),
        }
    }
}

/// Deletes the original, unless another file has taken its place meanwhile.
fn delete_if_same(path: &Path, original: &File) -> bool {
    let same = || -> io::Result<bool> {
        let ours = same_file::Handle::from_file(original.try_clone()?)?;
        Ok(ours == same_file::Handle::from_path(path)?)
    };
    same().unwrap_or(false) && fs::remove_file(path).is_ok()
}

/// Creates "photo.jpg", or "photo (1).jpg" if that is taken. Never overwrites.
fn create_free_name(folder: &Path, name: &str) -> Result<(File, PathBuf)> {
    let as_path = Path::new(name);
    let stem = as_path.file_stem().unwrap_or_default().to_string_lossy();
    let ending = as_path
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    first_free(folder, &stem, &ending, |path| File::create_new(path))
}

fn first_free<T>(
    folder: &Path,
    stem: &str,
    ending: &str,
    create: impl Fn(&Path) -> io::Result<T>,
) -> Result<(T, PathBuf)> {
    for n in 0..10_000 {
        let path = match n {
            0 => folder.join(format!("{stem}{ending}")),
            n => folder.join(format!("{stem} ({n}){ending}")),
        };
        match create(&path) {
            Ok(made) => return Ok((made, path)),
            Err(_) if fs::symlink_metadata(&path).is_ok() => {}
            Err(e) => return Err(say("Could not write to that folder")(e)),
        }
    }
    Err("That folder has too many things with this name.".into())
}

#[cfg(test)]
#[path = "vault_tests.rs"]
mod tests;
