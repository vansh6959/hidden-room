//! Downloads big files in several pieces at once, and carries on after a pause
//! or a lost connection. The work is done by DivinePulse's engine, see
//! `vendor/divinepulse`.
//!
//! Only for normal tabs. The engine makes its own connections, which would go
//! around Tor.

use idm_net::download::{download_with_progress, DownloadConfig, DownloadError, ErrorKind, Expected};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use tauri::async_runtime::{spawn, JoinHandle};
use tokio::sync::mpsc::unbounded_channel;

/// Smaller files are there before several connections would help.
pub const WORTH_IT: i64 = 5 * 1024 * 1024;
/// The browser waits while the engine tries, so this must not take long.
const TO_BEGIN: Duration = Duration::from_secs(10);
const SILENCE: Duration = Duration::from_secs(20);
/// Well over a quarter of an hour without anything new.
const MAX_TRIES: u32 = 32;

/// Programs stay with the browser while it warns about dangerous sites,
/// because that check looks at programs when they are downloaded.
const PROGRAMS: [&str; 24] = [
    "exe", "msi", "msix", "appx", "msixbundle", "appxbundle", "bat", "cmd", "com", "scr", "pif", "ps1", "vbs", "js", "jse", "wsf", "hta",
    "jar", "dll", "cpl", "lnk", "reg", "msp", "appinstaller",
];

pub fn is_program(name: &str) -> bool {
    // Windows ignores dots and spaces at the end
    let name = name.trim_end_matches(['.', ' ']).to_ascii_lowercase();
    name.rsplit_once('.').is_some_and(|(_, ending)| PROGRAMS.contains(&ending))
}

/// What a website may know about where a visitor came from, as browsers do it.
pub fn referrer(page: &str, file: &str) -> Option<String> {
    let (mut page, file) = (url::Url::parse(page).ok()?, url::Url::parse(file).ok()?);
    if !matches!(page.scheme(), "http" | "https") || (page.scheme() == "https" && file.scheme() != "https") {
        return None;
    }
    if page.origin() != file.origin() {
        return Some(format!("{}/", page.origin().ascii_serialization()));
    }
    page.set_fragment(None);
    let _ = page.set_username("");
    let _ = page.set_password(None);
    Some(page.into())
}

#[derive(Clone)]
pub struct Job {
    pub url: String,
    pub name: String,
    pub folder: PathBuf,
    pub size: u64,
    pub agent: String,
    pub cookies: Option<String>,
    pub referrer: Option<String>,
}

pub enum News {
    /// The first part is there, so the browser can stop.
    Taken,
    Moved(u64),
    /// The connection is gone. It tries again by itself.
    Waiting,
    /// It no longer tries by itself.
    Stuck,
    Done(PathBuf),
    Failed(String),
}

enum End {
    Done(PathBuf),
    Again,
    Failed(String),
}

/// Starts or continues a download. `before` is an earlier try that was stopped,
/// and may still be letting go of its files.
pub fn start(job: Job, mut taken: bool, before: Option<JoinHandle<()>>, tell: impl Fn(News) + Send + Sync + 'static) -> JoinHandle<()> {
    spawn(async move {
        if let Some(before) = before {
            let _ = before.await;
        }
        let (mut best, mut tries) = (0, 0);
        loop {
            let had = best;
            match attempt(&job, &mut taken, &mut best, &tell).await {
                End::Done(path) => return tell(News::Done(path)),
                End::Failed(why) => return tell(News::Failed(why)),
                End::Again if !taken => return tell(News::Failed("The connection was lost.".into())),
                End::Again => {}
            }
            tries = if best > had { 0 } else { tries + 1 };
            if tries > MAX_TRIES {
                return tell(News::Stuck);
            }
            tell(News::Waiting);
            tokio::time::sleep(Duration::from_secs((2 << tries.min(4)).min(30))).await;
        }
    })
}

async fn attempt(job: &Job, taken: &mut bool, best: &mut u64, tell: &(impl Fn(News) + Sync)) -> End {
    let mut config = DownloadConfig::new(&job.url, &job.folder);
    config.filename = Some(job.name.clone());
    config.http.user_agent = job.agent.clone();
    config.cookies = job.cookies.clone();
    config.referrer = job.referrer.clone();
    config.refuse_pages = true;
    config.only_in_parts = true;
    config.expected = Some(Expected { size: Some(job.size), page: false });

    let (send, mut moved) = unbounded_channel();
    let mut download = std::pin::pin!(download_with_progress(&config, move |p| {
        let _ = send.send(p.durable);
    }));
    let mut since = Instant::now();
    // Keeps its own time, because news also comes when nothing has moved
    let mut look = tokio::time::interval(Duration::from_secs(1));
    let result = loop {
        tokio::select! {
            biased;
            result = &mut download => break result,
            _ = look.tick() => {
                if since.elapsed() > if *taken { SILENCE } else { TO_BEGIN } {
                    return End::Again;
                }
            }
            Some(now) = moved.recv() => {
                if !*taken {
                    *taken = true;
                    tell(News::Taken);
                }
                if now > *best {
                    *best = now;
                    since = Instant::now();
                }
                tell(News::Moved(now));
            }
        }
    };
    match result {
        Ok(report) => End::Done(report.path),
        Err(error) if error.is_transient() => End::Again,
        Err(error) => End::Failed(match (&error, error.kind()) {
            (DownloadError::RepresentationChanged, _) => "The file changed on the website. Start the download again.".into(),
            (_, ErrorKind::Storage) => "The file could not be written. The disk may be full.".into(),
            _ => "The website no longer gives this file. Start the download again from its page.".into(),
        }),
    }
}

/// Forgets which servers could not be reached.
pub fn forget() {
    idm_net::edges::forget();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_are_recognised() {
        for name in ["setup.exe", "A.MSI", "x.tar.exe", "x.exe. ", "run.ps1"] {
            assert!(is_program(name), "{name}");
        }
        for name in ["film.mp4", "exe", "a.exe.zip", "disk.iso", ""] {
            assert!(!is_program(name), "{name}");
        }
    }

    #[test]
    fn other_sites_only_learn_the_site() {
        let same = referrer("https://a.com/page?q=1#part", "https://a.com/file");
        assert_eq!(same.as_deref(), Some("https://a.com/page?q=1"));
        assert_eq!(referrer("https://a.com/page?q=1", "https://b.com/file").as_deref(), Some("https://a.com/"));
        assert_eq!(referrer("https://u:p@a.com/x", "https://a.com/file").as_deref(), Some("https://a.com/x"));
        assert_eq!(referrer("https://a.com/page", "http://a.com/file"), None);
        assert_eq!(referrer("about:blank", "https://a.com/file"), None);
    }

    /// Sends parts of `file`, and drops every seventh connection halfway.
    fn server(file: std::sync::Arc<Vec<u8>>) -> u16 {
        use std::io::{BufRead, BufReader, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for (n, stream) in listener.incoming().flatten().enumerate() {
                let file = file.clone();
                std::thread::spawn(move || {
                    let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
                    let mut out = stream;
                    loop {
                        let mut range = None;
                        loop {
                            let Some(Ok(line)) = lines.next() else { return };
                            if line.is_empty() {
                                break;
                            }
                            let line = line.to_ascii_lowercase();
                            if let Some((a, b)) = line.strip_prefix("range: bytes=").and_then(|r| r.split_once('-')) {
                                let last = file.len() - 1;
                                range = Some((a.parse::<usize>().unwrap(), b.parse().unwrap_or(last).min(last)));
                            }
                        }
                        let (a, b) = range.unwrap_or((0, file.len() - 1));
                        let head = format!(
                            "HTTP/1.1 206 Partial Content\r\nAccept-Ranges: bytes\r\nETag: \"x\"\r\nContent-Range: bytes {a}-{b}/{}\r\nContent-Length: {}\r\n\r\n",
                            file.len(),
                            b + 1 - a
                        );
                        if out.write_all(head.as_bytes()).is_err() {
                            return;
                        }
                        let end = if n % 7 == 3 { a + (b + 1 - a) / 2 } else { b + 1 };
                        for piece in file[a..end].chunks(32 * 1024) {
                            if out.write_all(piece).is_err() {
                                return;
                            }
                            std::thread::sleep(Duration::from_millis(8));
                        }
                        if end != b + 1 {
                            return;
                        }
                    }
                });
            }
        });
        port
    }

    #[test]
    fn every_byte_is_right_after_pauses_and_lost_connections() {
        let mut seed = 7u64;
        let file: Vec<u8> = std::iter::repeat_with(|| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 56) as u8
        })
        .take(48 * 1024 * 1024 + 123)
        .collect();
        let file = std::sync::Arc::new(file);
        let folder = tempfile::tempdir().unwrap();
        let job = Job {
            url: format!("http://127.0.0.1:{}/file", server(file.clone())),
            name: "film.bin".into(),
            folder: folder.path().join("fast"),
            size: file.len() as u64,
            agent: "test".into(),
            cookies: None,
            referrer: None,
        };
        let (mut before, mut taken, mut stops) = (None, false, 0);
        let path = loop {
            let (send, news) = std::sync::mpsc::channel();
            let task = start(job.clone(), taken, before.take(), move |n| drop(send.send(n)));
            let mut moves = 0;
            let done = loop {
                match news.recv_timeout(Duration::from_secs(40)).expect("no news") {
                    News::Taken => taken = true,
                    News::Moved(_) => moves += 1,
                    News::Done(path) => break Some(path),
                    News::Failed(why) => panic!("{why}"),
                    News::Waiting | News::Stuck => {}
                }
                if moves == 1 && stops < 3 {
                    break None;
                }
            };
            if let Some(path) = done {
                break path;
            }
            stops += 1;
            task.abort();
            before = Some(task);
        };
        assert!(stops > 0, "it was never paused");
        assert!(std::fs::read(&path).unwrap() == *file, "the file differs");
    }

    /// Needs the internet: `cargo test https -- --ignored`
    #[test]
    #[ignore]
    fn https_works() {
        let client = idm_net::client::redirect_resolver(&Default::default()).unwrap();
        tauri::async_runtime::block_on(async {
            let answer = client.get("https://www.wikipedia.org/").header("range", "bytes=0-99").send().await.unwrap();
            println!("HTTPS {} {:?}", answer.status(), answer.version());
            assert!(answer.status().is_success());
            let wrong = client.get("https://expired.badssl.com/").send().await;
            assert!(wrong.is_err(), "a bad certificate was accepted");
        });
    }
}
