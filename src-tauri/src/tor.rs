//! Runs the official Tor program, which Tor tabs send everything through.
//!
//! It only listens on this PC, on a port that Windows picks. Its folder keeps
//! the list of Tor computers for a faster start, and never the visited sites.

use std::io::{BufRead, BufReader};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use windows::Win32::System::Threading::CREATE_NO_WINDOW;

#[derive(Debug, PartialEq)]
pub enum News {
    Percent(u32),
    /// Connected. Tabs can use this port.
    Ready(u16),
    /// The program ended, for whatever reason.
    Ended,
}

/// Tor stops as soon as this is dropped.
pub struct Program(Child);

impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Program {
    pub fn start(program: &Path, folder: &Path, mut news: impl FnMut(News) + Send + 'static) -> Result<Self, String> {
        std::fs::create_dir_all(folder).map_err(|e| format!("Tor's folder could not be made: {e}"))?;
        let none = folder.join("no-settings");
        let mut child = Command::new(program)
            .arg("-f")
            .arg(&none)
            .args(["--ignore-missing-torrc", "--defaults-torrc"])
            .arg(&none)
            .arg("--DataDirectory")
            .arg(folder)
            .args(["--SocksPort", "auto", "--ClientOnly", "1", "--AvoidDiskWrites", "1", "--Log", "notice stdout"])
            // Tor also ends if the app is killed
            .args(["--__OwningControllerProcess", &std::process::id().to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW.0)
            .spawn()
            .map_err(|e| format!("Tor could not be started: {e}"))?;
        let output = child.stdout.take().ok_or("Tor could not be started.")?;
        std::thread::spawn(move || {
            let mut port = None;
            // Reading must go on, or Tor would stop once nobody takes its words
            for line in BufReader::new(output).split(b'\n').map_while(Result::ok) {
                if let Some(message) = read(&String::from_utf8_lossy(&line), &mut port) {
                    news(message);
                }
            }
            news(News::Ended);
        });
        Ok(Program(child))
    }
}

fn read(line: &str, port: &mut Option<u16>) -> Option<News> {
    if let Some((_, address)) = line.split_once("Opened Socks listener connection (ready) on 127.0.0.1:") {
        *port = address.trim().parse().ok();
        return None;
    }
    let percent = line.split_once("Bootstrapped ")?.1.split_once('%')?.0.parse().ok()?;
    match *port {
        Some(port) if percent == 100 => Some(News::Ready(port)),
        _ => Some(News::Percent(percent)),
    }
}

/// Addresses that exist only inside Tor.
pub fn is_onion(url: &str) -> bool {
    url::Url::parse(url).is_ok_and(|u| u.host_str().is_some_and(|h| h.trim_end_matches('.').ends_with(".onion")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn understands_tor() {
        let mut port = None;
        assert_eq!(read("Dec 31 [notice] Socks listener listening on port 56875.", &mut port), None);
        assert_eq!(read("Dec 31 [notice] Opened Socks listener connection (ready) on 127.0.0.1:56875\r", &mut port), None);
        assert_eq!(read("Dec 31 [notice] Bootstrapped 45% (requesting_descriptors): Asking", &mut port), Some(News::Percent(45)));
        assert_eq!(read("Dec 31 [notice] Bootstrapped 100% (done): Done", &mut port), Some(News::Ready(56875)));
        // Never ready without knowing where to send things
        assert_eq!(read("Bootstrapped 100% (done): Done", &mut None), Some(News::Percent(100)));
    }

    #[test]
    fn knows_onion_addresses() {
        assert!(is_onion("http://abc.onion/x") && is_onion("https://www.abc.ONION:8080") && is_onion("http://abc.onion./"));
        assert!(!is_onion("https://onion.com/a.onion") && !is_onion("https://abc.onion.evil.com") && !is_onion("about:blank"));
    }
}
