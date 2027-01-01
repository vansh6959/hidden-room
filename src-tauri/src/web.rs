//! The private browser: real browser tabs inside the room.
//!
//! Tabs are made with WebView2 directly, not through Tauri, so a website never
//! gets any of the links between our own page and the app. All tabs run in
//! private mode in a folder of their own, which is deleted on every lock.
//!
//! Tor tabs run in a second browser that can only reach the internet through
//! Tor. If Tor stops, they load nothing.
//!
//! Everything here lives on the main thread, as WebView2 demands. `with` must
//! never be held while calling WebView2, because it may call us back.

use crate::shield::{PagePlan, Shield, Verdict};
use crate::{fast, tor, App};
use base64::prelude::{Engine as _, BASE64_STANDARD};
use serde::Deserialize;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager, State};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::*;
use windows::core::{Interface, Result, BOOL, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, RECT, WAIT_OBJECT_0};
use windows::Win32::Graphics::Gdi::{CombineRgn, CreateRectRgn, CreateRoundRectRgn, DeleteObject, SetWindowRgn, RGN_OR};
use windows::Win32::System::Com::IStream;
use windows::Win32::System::Threading::{OpenProcess, TerminateProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::SHCreateMemStream;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Tabs opened by websites get numbers from here, so they never clash with
/// the numbers our page gives out.
const SITE_TABS: u32 = 1_000_000;
/// Where popups.js reports to.
const POPUP: &str = "https://popup.hidden-room.invalid/?";
const NO_CALLS: &str = "for(const n of ['RTCPeerConnection','webkitRTCPeerConnection','RTCDataChannel'])delete window[n]";
const MAX_ICON: usize = 200 * 1024;

#[derive(Deserialize, Clone)]
pub struct Settings {
    shield: bool,
    /// Sites where the shield is switched off.
    off: HashSet<String>,
    /// Microsoft's check for dangerous sites.
    reputation: bool,
    /// Sites that stay logged in, such as "example.com".
    #[serde(default)]
    remember: HashSet<String>,
    /// Whether big files come in several pieces at once.
    #[serde(default = "on")]
    fast: bool,
    /// The accounts the person added. The main one is not in here.
    #[serde(default)]
    accounts: Vec<Account>,
}

/// The account that is always there. Its sites are in `Settings::remember`.
const MAIN: u32 = 0;

/// A separate set of logins, so one site can be open as two people.
#[derive(Deserialize, Clone, PartialEq)]
struct Account {
    id: u32,
    /// Keeps every login, not only those of the sites in `remember`.
    all: bool,
    #[serde(default)]
    remember: HashSet<String>,
}

impl Settings {
    /// The cookies out of these that an account may keep. None for an account
    /// that is gone.
    fn kept(&self, account: u32, cookies: Vec<Value>) -> Vec<Value> {
        if account == MAIN {
            return remembered(cookies, &self.remember);
        }
        match self.accounts.iter().find(|a| a.id == account) {
            Some(a) if a.all => cookies,
            Some(a) => remembered(cookies, &a.remember),
            None => vec![],
        }
    }

    fn keeps_any(&self) -> bool {
        !self.remember.is_empty() || self.accounts.iter().any(|a| a.all || !a.remember.is_empty())
    }
}

fn on() -> bool {
    true
}

struct Tab {
    tor: bool,
    controller: ICoreWebView2Controller,
    view: ICoreWebView2,
    url: String,
    plan: PagePlan,
    script: Option<String>,
    /// Goes up with every page, so late answers can be told apart.
    page: u32,
    names_seen: HashSet<String>,
    blocked: HashMap<String, u32>,
    /// What showed before, in case the new address turns out to be a download.
    before: Option<(String, PagePlan, HashMap<String, u32>)>,
    telling: bool,
}

/// One running browser. Normal tabs and Tor tabs never share one.
#[derive(Default)]
struct Engine {
    env: Option<ICoreWebView2Environment>,
    folder: Option<PathBuf>,
    /// One for each account in use. Tor tabs only have the main one.
    spaces: HashMap<u32, Space>,
    starting: bool,
    /// How many tabs are being made right now.
    making: u32,
    /// Goes up when it closes. Things from an older visit are thrown away.
    visit: u32,
}

/// What one account has in a running browser. Accounts share nothing.
#[derive(Default)]
struct Space {
    /// An empty hidden page. It keeps the browser running, so tabs open at
    /// once, and it is the one that reads and sets cookies.
    keeper: Option<(ICoreWebView2Controller, ICoreWebView2)>,
    /// True once the remembered logins are in place.
    ready: bool,
    starting: bool,
    waiting: Vec<(u32, String)>,
}

impl Engine {
    fn keepers(&self) -> Vec<(ICoreWebView2Controller, ICoreWebView2)> {
        self.spaces.values().filter_map(|s| s.keeper.clone()).collect()
    }

    fn is_waiting(&self) -> bool {
        self.spaces.values().any(|s| !s.waiting.is_empty())
    }
}

struct Download {
    /// The browser's own download, until the fast one has taken over.
    operation: Option<ICoreWebView2DownloadOperation>,
    tor: bool,
    account: u32,
    /// Its folder holds everything that belongs to this download.
    path: PathBuf,
    /// Set while the fast download is used or tried.
    job: Option<fast::Job>,
    task: Option<tauri::async_runtime::JoinHandle<()>>,
    /// True once the fast download has the file, and the browser has let go.
    taken: bool,
    /// Goes up with every start and pause, to tell late news apart.
    run: u32,
    paused: bool,
}

impl Download {
    fn stop(&self) {
        if let Some(task) = &self.task {
            task.abort();
        }
        if let Some(operation) = &self.operation {
            let _ = unsafe { operation.Cancel() };
        }
    }
}

struct Web {
    app: AppHandle,
    window: HWND,
    ui: HWND,
    channel: Option<Channel<Value>>,
    settings: Settings,
    main: Engine,
    tor: Engine,
    tor_program: Option<tor::Program>,
    /// Where Tor listens, once it is connected.
    tor_port: Option<u16>,
    /// Goes up with every start and stop, to tell late news apart.
    tor_run: u32,
    /// The cookies each account keeps, as last saved.
    logins: HashMap<u32, Vec<Value>>,
    saving_soon: bool,
    tabs: HashMap<u32, Tab>,
    /// Tabs closed while they were still being made.
    unwanted: HashSet<u32>,
    active: Option<u32>,
    top: i32,
    left: i32,
    panels: Vec<[i32; 4]>,
    video: bool,
    was_fullscreen: bool,
    focus_in_page: bool,
    asks: HashMap<u32, (ICoreWebView2PermissionRequestedEventArgs, ICoreWebView2Deferral)>,
    downloads: HashMap<u32, Download>,
    /// When a download last received something.
    download_news: Option<Instant>,
    /// The page being saved, while its last pictures still load.
    keeping: Option<u32>,
    next: u32,
}

impl Web {
    fn engine(&mut self, tor: bool) -> &mut Engine {
        if tor { &mut self.tor } else { &mut self.main }
    }
}

thread_local! {
    static WEB: RefCell<Option<Web>> = const { RefCell::new(None) };
}

fn with<T>(work: impl FnOnce(&mut Web) -> T) -> Option<T> {
    WEB.with(|web| web.try_borrow_mut().ok()?.as_mut().map(work))
}

fn tell(message: Value) {
    if let Some(channel) = with(|w| w.channel.clone()).flatten() {
        let _ = channel.send(message);
    }
}

fn on_main(app: &AppHandle, work: impl FnOnce() + Send + 'static) {
    let _ = app.run_on_main_thread(work);
}

/// For closing pages from inside one of their own messages, which would freeze
/// the browser. `on_main` runs at once when it is already on the main thread.
fn after_this(app: &AppHandle, work: impl FnOnce() + Send + 'static) {
    later(app, 0, work);
}

fn later(app: &AppHandle, wait: u64, work: impl FnOnce() + Send + 'static) {
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(wait));
        on_main(&app, work);
    });
}

fn text(read: impl FnOnce(*mut PWSTR) -> Result<()>) -> String {
    let mut value = PWSTR::null();
    match read(&mut value) {
        Ok(()) => take_pwstr(value),
        Err(_) => String::new(),
    }
}

fn yes(read: impl FnOnce(*mut BOOL) -> Result<()>) -> bool {
    let mut value = BOOL(0);
    read(&mut value).is_ok() && value.as_bool()
}

fn view_of(id: u32) -> Option<ICoreWebView2> {
    with(|w| w.tabs.get(&id).map(|t| t.view.clone())).flatten()
}

/// "www.example.com" and "example.com" are the same site to a person.
fn site(url: &str) -> String {
    let host = url::Url::parse(url).ok().and_then(|u| u.host_str().map(str::to_owned)).unwrap_or_default();
    host.strip_prefix("www.").map(str::to_owned).unwrap_or(host)
}

/// The part of an address that one owner has: "example.co.uk" for
/// "shop.example.co.uk". Logins belong to all of it.
fn root(host: &str) -> String {
    let host = host.trim_start_matches('.').to_ascii_lowercase();
    addr::parse_domain_name(&host).ok().and_then(|name| name.root().map(str::to_owned)).unwrap_or(host)
}

fn root_of(url: &str) -> String {
    root(&site(url))
}

fn is_web(url: &str) -> bool {
    url.starts_with("https://") || url.starts_with("http://")
}

/// Files on this PC and the browser's own pages have no place in here.
fn may_visit(url: &str) -> bool {
    let scheme = url.split(':').next().unwrap_or_default().to_ascii_lowercase();
    !["file", "edge", "chrome", "chrome-extension", "chrome-devtools", "devtools", "ftp"].contains(&scheme.as_str())
}

// ---------- Folder ----------

fn folder(app: &AppHandle) -> PathBuf {
    crate::data_folder(app).join("web")
}

/// Deletes what earlier visits left behind. The browser needs a moment to let
/// go of its files, so this tries for a while.
fn clean(folder: PathBuf, keep: Option<PathBuf>, tries: u32) {
    for n in 0..tries {
        let Ok(items) = std::fs::read_dir(&folder) else { return };
        let old: Vec<_> = items.flatten().map(|i| i.path()).filter(|p| Some(p) != keep.as_ref()).collect();
        if old.iter().all(|path| std::fs::remove_dir_all(path).is_ok()) {
            return;
        }
        if n + 1 < tries {
            std::thread::sleep(Duration::from_millis(250));
        }
    }
}

pub fn clean_leftovers(app: &AppHandle) {
    let folder = folder(app);
    std::thread::spawn(move || clean(folder, None, 3));
}

// ---------- Layout ----------

/// Our own page covers the whole window and lies on top. While a tab shows, a
/// hole is cut into it, except where a panel such as a menu is open.
fn arrange() {
    let Some((window, ui, active, top, left, panels, video)) =
        with(|w| (w.window, w.ui, w.active, w.top, w.left, w.panels.clone(), w.video))
    else {
        return;
    };
    let tabs = with(|w| w.tabs.iter().map(|(id, t)| (*id, t.controller.clone(), t.view.clone())).collect::<Vec<_>>())
        .unwrap_or_default();
    let shown = active.filter(|id| tabs.iter().any(|t| t.0 == *id));
    unsafe {
        let mut area = RECT::default();
        let _ = GetClientRect(window, &mut area);
        let (top, left) = if video { (0, 0) } else { (top.min(area.bottom), left.min(area.right)) };
        if let Some((_, controller, view)) = tabs.iter().find(|t| Some(t.0) == shown) {
            let _ = controller.SetBounds(RECT { top, left, ..area });
            let _ = controller.SetIsVisible(true);
            if let Ok(view) = view.cast::<ICoreWebView2_19>() {
                let _ = view.SetMemoryUsageTargetLevel(COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL);
            }
        }
        // The new one shows before the old one goes, so nothing flickers
        for (_, controller, view) in tabs.iter().filter(|t| Some(t.0) != shown) {
            if yes(|v| controller.IsVisible(v)) {
                let _ = controller.SetIsVisible(false);
                if let Ok(view) = view.cast::<ICoreWebView2_19>() {
                    let _ = view.SetMemoryUsageTargetLevel(COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW);
                }
            }
        }
        if active.is_none() {
            SetWindowRgn(ui, None, true);
            return;
        }
        let shape = CreateRectRgn(0, 0, area.right, top);
        let side = CreateRectRgn(0, 0, left, area.bottom);
        CombineRgn(Some(shape), Some(shape), Some(side), RGN_OR);
        let _ = DeleteObject(side.into());
        for [x, y, right, bottom] in panels {
            let panel = CreateRoundRectRgn(x, y, right + 1, bottom + 1, 20, 20);
            CombineRgn(Some(shape), Some(shape), Some(panel), RGN_OR);
            let _ = DeleteObject(panel.into());
        }
        // Windows owns the shape from here
        SetWindowRgn(ui, Some(shape), true);
    }
}

pub fn resized() {
    arrange();
}

/// Gives the keyboard back to the page after switching between apps.
pub fn window_focused() {
    let controller = with(|w| {
        w.active.filter(|_| w.focus_in_page).and_then(|id| w.tabs.get(&id)).map(|t| t.controller.clone())
    });
    if let Some(controller) = controller.flatten() {
        let _ = unsafe { controller.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC) };
    }
}

// ---------- Making tabs ----------

fn open(id: u32, url: String, tor: bool, account: u32) {
    let Some((env, app, starting, ready)) = with(|w| {
        let app = w.app.clone();
        let engine = w.engine(tor);
        (engine.env.clone(), app, engine.starting, engine.spaces.get(&account).is_some_and(|s| s.ready))
    }) else {
        return;
    };
    match env {
        // No page may load before the blocker and the logins are there
        Some(env) if ready && app.state::<Shield>().is_ready() => {
            let made = make_tab(&env, id, tor, account, move |view| {
                if let Some(view) = view {
                    let _ = unsafe { view.Navigate(&HSTRING::from(url)) };
                }
            });
            if made.is_err() {
                tell(json!({ "type": "closed", "id": id }));
            }
        }
        env => {
            with(|w| w.engine(tor).spaces.entry(account).or_default().waiting.push((id, url)));
            if let Some(env) = env {
                start_space(&env, tor, account);
            } else if !starting {
                if tor {
                    start_tor();
                } else if start_browser(false).is_err() {
                    browser_died();
                }
            }
        }
    }
}

pub fn open_waiting() {
    for tor in [false, true] {
        let waiting = with(|w| {
            let ready = w.engine(tor).spaces.iter_mut().filter(|(_, s)| s.ready);
            ready.flat_map(|(account, s)| std::mem::take(&mut s.waiting).into_iter().map(|(id, url)| (id, url, *account))).collect::<Vec<_>>()
        });
        for (id, url, account) in waiting.unwrap_or_default() {
            open(id, url, tor, account);
        }
    }
}

/// Gets an account ready in a browser that already runs.
fn start_space(env: &ICoreWebView2Environment, tor: bool, account: u32) {
    let needed = with(|w| {
        let space = w.engine(tor).spaces.entry(account).or_default();
        space.keeper.is_none() && !std::mem::replace(&mut space.starting, true)
    });
    if needed == Some(true) && make_keeper(env, tor, account).is_err() {
        engine_died(tor);
    }
}

// ---------- Tor ----------

/// Connects to Tor if needed, and then starts the browser for its tabs.
fn start_tor() {
    let Some((app, running, port)) = with(|w| (w.app.clone(), w.tor_program.is_some(), w.tor_port)) else { return };
    if port.is_some() {
        if start_browser(true).is_err() {
            tor_failed("The browser for Tor tabs could not start.");
        }
        return;
    }
    if running {
        return;
    }
    let run = with(|w| {
        w.tor_run += 1;
        w.tor_run
    });
    let to_tell = app.clone();
    let news = move |news| {
        on_main(&to_tell, move || {
            if with(|w| w.tor_run) == run {
                tor_news(news);
            }
        });
    };
    let program = app.path().resource_dir().unwrap_or_default().join("tor").join("tor.exe");
    match tor::Program::start(&program, &crate::data_folder(&app).join("tor"), news) {
        Ok(program) => {
            with(|w| w.tor_program = Some(program));
            tell(json!({ "type": "tor", "state": "connecting", "percent": 0 }));
        }
        Err(why) => tor_failed(&why),
    }
}

fn tor_news(news: tor::News) {
    match news {
        tor::News::Percent(percent) => tell(json!({ "type": "tor", "state": "connecting", "percent": percent })),
        tor::News::Ready(port) => {
            let wanted = with(|w| {
                w.tor_port = Some(port);
                w.tor.env.is_none() && !w.tor.starting && w.tor.is_waiting()
            });
            tell(json!({ "type": "tor", "state": "ready" }));
            if wanted == Some(true) {
                start_tor();
            }
        }
        tor::News::Ended => tor_failed("Tor stopped."),
    }
}

fn tor_failed(why: &str) {
    shut_tor(true);
    tell(json!({ "type": "tor", "state": "failed", "why": why }));
}

/// Closes the Tor tabs and forgets everything about them. `stop` also ends Tor
/// itself, so the next start uses other computers along the way.
fn shut_tor(stop: bool) {
    let parts = with(|w| {
        let visit = w.tor.visit + 1;
        let engine = std::mem::replace(&mut w.tor, Engine { visit, ..Engine::default() });
        let ids: Vec<u32> = w.tabs.iter().filter(|(_, t)| t.tor).map(|(id, _)| *id).collect();
        if w.active.is_some_and(|id| ids.contains(&id)) {
            w.active = None;
            w.panels.clear();
            w.focus_in_page = false;
        }
        let tabs: Vec<Tab> = ids.iter().filter_map(|id| w.tabs.remove(id)).collect();
        let ids: Vec<u32> = w.downloads.iter().filter(|(_, d)| d.tor).map(|(id, _)| *id).collect();
        let downloads: Vec<_> = ids.iter().filter_map(|id| w.downloads.remove(id)).collect();
        let program = stop.then(|| {
            w.tor_run += 1;
            w.tor_port = None;
            w.tor_program.take()
        });
        (engine, tabs, downloads, program)
    });
    let Some((engine, tabs, downloads, program)) = parts else { return };
    // First, so nothing can be sent any more
    drop(program);
    downloads.iter().for_each(Download::stop);
    let keepers = engine.keepers();
    let process = keepers.first().and_then(|(_, view)| browser_process(view));
    for controller in tabs.iter().map(|t| &t.controller).chain(keepers.iter().map(|k| &k.0)) {
        let _ = unsafe { controller.Close() };
    }
    arrange();
    let folder = engine.folder;
    std::thread::spawn(move || {
        if let Some(process) = process {
            end(process);
        }
        if let Some(folder) = folder {
            delete(&[folder]);
        }
    });
}

/// Once the last Tor tab is gone, everything about them is forgotten.
fn shut_tor_if_unused() {
    let unused = with(|w| {
        w.tor.env.is_some()
            && !w.tor.is_waiting()
            && w.tor.making == 0
            && !w.tabs.values().any(|t| t.tor)
            && !w.downloads.values().any(|d| d.tor)
    });
    if unused == Some(true) {
        shut_tor(false);
    }
}

/// Everything goes through Tor, also the question which computer a name belongs
/// to. Whatever cannot do that finds no computer at all.
fn tor_arguments(port: u16) -> String {
    format!(
        "--disable-features=msWebOOUI,CalculateNativeWinOcclusion,WebRtcHideLocalIpsWithMdns --enable-features=BackForwardCache \
         --proxy-server=socks5://127.0.0.1:{port} --proxy-bypass-list=\"<-loopback>\" \
         --host-resolver-rules=\"MAP * ~NOTFOUND , EXCLUDE 127.0.0.1\" --dns-prefetch-disable --disable-quic \
         --force-webrtc-ip-handling-policy=disable_non_proxied_udp --webrtc-ip-handling-policy=disable_non_proxied_udp \
         --disable-background-networking --no-pings"
    )
}

fn start_browser(tor: bool) -> Result<()> {
    let Some((app, visit, port)) = with(|w| {
        w.engine(tor).starting = true;
        (w.app.clone(), w.engine(tor).visit, w.tor_port)
    }) else {
        return Ok(());
    };
    let name: u128 = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
    let folder = folder(&app).join(name.to_string());
    let _ = std::fs::create_dir_all(&folder);
    with(|w| w.engine(tor).folder = Some(folder.clone()));
    let options = CoreWebView2EnvironmentOptions::default();
    // BackForwardCache keeps the last pages in memory, which makes Back instant.
    // It is not an official setting. Without it, Back loads the page again.
    let mut arguments =
        "--disable-features=msWebOOUI,CalculateNativeWinOcclusion --enable-features=BackForwardCache".to_string();
    if tor {
        // Never without a port, or the tabs would use the normal connection
        arguments = tor_arguments(port.ok_or_else(windows::core::Error::empty)?);
        if let Some(port) = crate::test_port() {
            arguments += &format!(" --remote-debugging-port={}", port + 2);
        }
    } else if let Some(port) = crate::test_port() {
        arguments += &format!(" --remote-debugging-port={} --host-resolver-rules=\"MAP *.room-test.com 127.0.0.1\"", port + 1);
    }
    unsafe {
        options.set_additional_browser_arguments(arguments);
        if tor {
            // The PC's own language would narrow down who this is
            options.set_language("en-US".to_string());
        }
        CreateCoreWebView2EnvironmentWithOptions(
            PCWSTR::null(),
            &HSTRING::from(folder.as_path()),
            &ICoreWebView2EnvironmentOptions::from(options),
            &CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |result, env| {
                let fresh = with(|w| {
                    let engine = w.engine(tor);
                    if engine.visit != visit {
                        return false;
                    }
                    engine.starting = false;
                    engine.env = env.clone();
                    true
                });
                if fresh == Some(true) {
                    let Some(env) = env.filter(|_| result.is_ok()) else {
                        engine_died(tor);
                        return Ok(());
                    };
                    // The main account always, so the first tab opens at once
                    start_space(&env, tor, MAIN);
                    let others = with(|w| w.engine(tor).spaces.iter().filter(|(_, s)| !s.waiting.is_empty()).map(|(a, _)| *a).collect::<Vec<_>>());
                    for account in others.unwrap_or_default() {
                        start_space(&env, tor, account);
                    }
                }
                Ok(())
            })),
        )
    }
}

/// Private mode, and for an added account a place of its own. The name ends up
/// on the disk until the vault locks, so it is only a number.
fn page_options(env: &ICoreWebView2Environment10, account: u32) -> Result<ICoreWebView2ControllerOptions> {
    unsafe {
        let options = env.CreateCoreWebView2ControllerOptions()?;
        options.SetIsInPrivateModeEnabled(true)?;
        if account != MAIN {
            options.SetProfileName(&HSTRING::from(format!("account{account}")))?;
        }
        Ok(options)
    }
}

/// Clears up after the browser ended by itself. Says so only if a tab was lost.
fn browser_died() {
    if with(|w| !w.tabs.is_empty() || w.main.is_waiting()) == Some(true) {
        tell(json!({ "type": "gone" }));
    }
    shut(false);
}

fn engine_died(tor: bool) {
    if tor {
        tor_failed("The browser for Tor tabs stopped working.");
    } else {
        browser_died();
    }
}

fn make_keeper(env: &ICoreWebView2Environment, tor: bool, account: u32) -> Result<()> {
    let Some((window, visit)) = with(|w| (w.window, w.engine(tor).visit)) else { return Ok(()) };
    unsafe {
        let env: ICoreWebView2Environment10 = env.cast()?;
        let options = page_options(&env, account)?;
        env.CreateCoreWebView2ControllerWithOptions(
            window,
            &options,
            &CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |_, controller| {
                // The browser was closed, or the account removed, in the meantime
                if with(|w| w.engine(tor).visit == visit && w.engine(tor).spaces.contains_key(&account)) != Some(true) {
                    if let Some(controller) = controller {
                        let _ = controller.Close();
                    }
                    return Ok(());
                }
                let Some((controller, view)) = controller.and_then(|c| c.CoreWebView2().ok().map(|v| (c, v))) else {
                    engine_died(tor);
                    return Ok(());
                };
                let _ = controller.SetIsVisible(false);
                let mut token = 0i64;
                view.add_ProcessFailed(&ProcessFailedEventHandler::create(Box::new(move |_, args| watch_browser(args, tor))), &mut token)?;
                let logins = with(|w| {
                    w.engine(tor).spaces.entry(account).or_default().keeper = Some((controller, view.clone()));
                    // Kept logins would tell who is visiting
                    if tor { vec![] } else { w.logins.get(&account).cloned().unwrap_or_default() }
                });
                put_logins(&view, logins.unwrap_or_default(), move || {
                    let engine_ready = with(|w| {
                        let engine = w.engine(tor);
                        engine.spaces.get_mut(&account).filter(|_| engine.visit == visit).map(|s| s.ready = true)
                    });
                    if engine_ready.flatten().is_some() {
                        open_waiting();
                    }
                });
                Ok(())
            })),
        )
    }
}

fn watch_browser(args: Option<ICoreWebView2ProcessFailedEventArgs>, tor: bool) -> Result<()> {
    let Some(args) = args else { return Ok(()) };
    let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
    unsafe { args.ProcessFailedKind(&mut kind)? };
    if kind == COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED {
        if let Some(app) = with(|w| w.app.clone()) {
            after_this(&app, move || {
                // Every page reports this, but one clean-up is enough
                if with(|w| w.engine(tor).env.is_some()) == Some(true) {
                    engine_died(tor);
                }
            });
        }
    }
    Ok(())
}

// ---------- Logins ----------

/// Where the main account's cookies are kept, and those of all others.
const LOGIN_FILES: [&str; 2] = ["logins", "accounts"];

/// Cookies waiting to be written to the vault. Only the newest matter.
static TO_WRITE: Mutex<Option<[Vec<u8>; 2]>> = Mutex::new(None);
static WRITING: Mutex<()> = Mutex::new(());

fn devtools(view: &ICoreWebView2, method: &str, input: &Value, done: impl FnOnce(Option<Value>) + 'static) {
    let answer = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |result, answer| {
        done(result.ok().and_then(|_| serde_json::from_str(&answer).ok()));
        Ok(())
    }));
    let _ = unsafe { view.CallDevToolsProtocolMethod(&HSTRING::from(method), &HSTRING::from(input.to_string()), &answer) };
}

/// Turns a cookie as the browser reports it into one that it accepts.
fn to_set(cookie: &Value) -> Value {
    let domain = cookie["domain"].as_str().unwrap_or_default();
    let path = cookie["path"].as_str().unwrap_or("/");
    let scheme = if cookie["secure"] == true { "https" } else { "http" };
    let mut new = json!({ "url": format!("{scheme}://{}{path}", domain.trim_start_matches('.')) });
    for key in ["name", "value", "path", "secure", "httpOnly", "sameSite", "priority", "sourceScheme", "sourcePort", "partitionKey"] {
        if !cookie[key].is_null() {
            new[key] = cookie[key].clone();
        }
    }
    // Without a dot, the cookie is for that one host only, and naming a domain
    // would widen it
    if domain.starts_with('.') {
        new["domain"] = json!(domain);
    }
    if cookie["expires"].as_f64().is_some_and(|time| time > 0.0) {
        new["expires"] = cookie["expires"].clone();
    }
    new
}

fn put_logins(view: &ICoreWebView2, cookies: Vec<Value>, done: impl FnOnce() + 'static) {
    for cookie in &cookies {
        devtools(view, "Network.setCookie", &to_set(cookie), |_| ());
    }
    // Answers come in order, so this one is last
    devtools(view, "Network.enable", &json!({}), move |_| done());
}

fn remembered(cookies: Vec<Value>, remember: &HashSet<String>) -> Vec<Value> {
    cookies.into_iter().filter(|c| c["domain"].as_str().is_some_and(|d| remember.contains(&root(d)))).collect()
}

/// Reads the cookies that accounts may keep and notes them for the vault.
/// `done` always runs, unless the browser is stuck.
fn collect_logins(done: impl FnOnce(bool) + 'static) {
    let info = with(|w| {
        let any = w.settings.keeps_any() || !w.logins.is_empty();
        any.then(|| {
            let ready = w.main.spaces.iter().filter(|(_, s)| s.ready);
            (ready.filter_map(|(a, s)| Some((*a, s.keeper.as_ref()?.1.clone()))).collect::<Vec<_>>(), w.main.visit)
        })
    });
    let Some((views, visit)) = info.flatten() else { return done(false) };
    if views.is_empty() {
        return done(note_logins(HashMap::new(), visit));
    }
    // The last answer finishes the work
    let all = Rc::new(RefCell::new((views.len(), HashMap::new(), Some(done))));
    for (account, view) in views {
        let all = all.clone();
        devtools(&view, "Network.getAllCookies", &json!({}), move |answer| {
            let (left, found, done) = &mut *all.borrow_mut();
            if let Some(cookies) = answer.and_then(|mut a| serde_json::from_value::<Vec<Value>>(a["cookies"].take()).ok()) {
                found.insert(account, cookies);
            }
            *left -= 1;
            if let Some(done) = done.take_if(|_| *left == 0) {
                done(note_logins(std::mem::take(found), visit));
            }
        });
    }
}

/// Accounts that were not read keep what they had, as far as they still may.
fn merge_logins(old: &HashMap<u32, Vec<Value>>, found: HashMap<u32, Vec<Value>>, settings: &Settings) -> HashMap<u32, Vec<Value>> {
    let mut new = old.clone();
    new.extend(found);
    new.into_iter().map(|(account, cookies)| (account, settings.kept(account, cookies))).filter(|(_, c)| !c.is_empty()).collect()
}

/// True if there is something new to write.
fn note_logins(found: HashMap<u32, Vec<Value>>, visit: u32) -> bool {
    let changed = with(|w| {
        // After locking there are no settings any more to go by
        if w.main.visit != visit {
            return None;
        }
        let new = merge_logins(&w.logins, found, &w.settings);
        if new == w.logins {
            return None;
        }
        w.logins = new;
        pack_logins(&w.logins)
    })
    .flatten();
    let any = changed.is_some();
    if any {
        *TO_WRITE.lock().unwrap_or_else(|e| e.into_inner()) = changed;
    }
    any
}

/// The main account keeps its own file, which older versions can read too.
fn pack_logins(logins: &HashMap<u32, Vec<Value>>) -> Option<[Vec<u8>; 2]> {
    let others: HashMap<_, _> = logins.iter().filter(|(a, _)| **a != MAIN).collect();
    let main = logins.get(&MAIN).map(Vec::as_slice).unwrap_or_default();
    Some([serde_json::to_vec(main).ok()?, serde_json::to_vec(&others).ok()?])
}

fn unpack_logins(main: Option<Vec<u8>>, others: Option<Vec<u8>>) -> serde_json::Result<HashMap<u32, Vec<Value>>> {
    let mut logins: HashMap<u32, Vec<Value>> = others.map_or(Ok(HashMap::new()), |data| serde_json::from_slice(&data))?;
    if let Some(data) = main {
        logins.insert(MAIN, serde_json::from_slice(&data)?);
    }
    Ok(logins)
}

/// Must not run on the main thread, because the vault may be busy.
fn write_logins(app: &AppHandle) {
    let _one_at_a_time = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    let Some(data) = TO_WRITE.lock().unwrap_or_else(|e| e.into_inner()).take() else { return };
    let vault = app.state::<App>();
    let saved = LOGIN_FILES.iter().zip(&data).try_for_each(|(name, data)| vault.with(|v| v.save_data(name, data)));
    if let Err(why) = saved {
        on_main(app, move || tell(json!({ "type": "problem", "why": format!("The logins were not saved. {why}") })));
    }
}

fn save_logins() {
    collect_logins(|changed| {
        if let Some(app) = with(|w| w.app.clone()).filter(|_| changed) {
            std::thread::spawn(move || write_logins(&app));
        }
    });
}

/// A site may renew its login at any time, so this runs after every page.
fn save_logins_soon() {
    let app = with(|w| {
        let wanted = w.settings.keeps_any() && !std::mem::replace(&mut w.saving_soon, true);
        wanted.then(|| w.app.clone())
    });
    if let Some(app) = app.flatten() {
        later(&app, 1_500, || {
            with(|w| w.saving_soon = false);
            save_logins();
        });
    }
}

fn make_tab(
    env: &ICoreWebView2Environment,
    id: u32,
    tor: bool,
    account: u32,
    done: impl FnOnce(Option<ICoreWebView2>) + 'static,
) -> Result<()> {
    let Some((window, visit)) = with(|w| (w.window, w.engine(tor).visit)) else { return Ok(()) };
    unsafe {
        let env: ICoreWebView2Environment10 = env.cast()?;
        let options = page_options(&env, account)?;
        let made = env.CreateCoreWebView2ControllerWithOptions(
            window,
            &options,
            &CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |_, controller| {
                let wanted = with(|w| {
                    let current = w.engine(tor).visit == visit;
                    if current {
                        w.engine(tor).making -= 1;
                    }
                    current && !w.unwanted.remove(&id)
                });
                let wanted = wanted == Some(true);
                let view = match controller {
                    Some(controller) if wanted => set_up(id, &controller, tor, account).inspect_err(|_| {
                        let _ = controller.Close();
                    }),
                    Some(controller) => {
                        let _ = controller.Close();
                        done(None);
                        return Ok(shut_tor_if_unused());
                    }
                    None => Err(windows::core::Error::empty()),
                };
                if view.is_err() && wanted {
                    tell(json!({ "type": "closed", "id": id }));
                }
                done(view.ok());
                arrange();
                Ok(())
            })),
        );
        if made.is_ok() {
            with(|w| w.engine(tor).making += 1);
        }
        made
    }
}

fn set_up(id: u32, controller: &ICoreWebView2Controller, tor: bool, account: u32) -> Result<ICoreWebView2> {
    let mut token = 0i64;
    unsafe {
        let view = controller.CoreWebView2()?;
        controller.SetIsVisible(false)?;
        if let Some(ui) = with(|w| w.ui) {
            let _ = SetWindowPos(ui, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }

        let settings = view.Settings()?;
        settings.SetIsWebMessageEnabled(false)?;
        settings.SetAreHostObjectsAllowed(false)?;
        let settings: ICoreWebView2Settings4 = settings.cast()?;
        settings.SetIsPasswordAutosaveEnabled(false)?;
        settings.SetIsGeneralAutofillEnabled(false)?;
        let reputation = !tor && with(|w| w.settings.reputation).unwrap_or(true);
        if let Ok(settings) = settings.cast::<ICoreWebView2Settings8>() {
            let _ = settings.SetIsReputationCheckingRequired(reputation);
        }
        if let Ok(profile) = view.cast::<ICoreWebView2_13>().and_then(|v| v.Profile()) {
            let _ = profile.SetPreferredColorScheme(COREWEBVIEW2_PREFERRED_COLOR_SCHEME_DARK);
        }

        if tor {
            // The time zone tells roughly where someone lives
            devtools(&view, "Emulation.setTimezoneOverride", &json!({ "timezoneId": "UTC" }), |_| ());
            // Video calls could go around Tor, so Tor tabs do without them
            view.AddScriptToExecuteOnDocumentCreated(
                &HSTRING::from(NO_CALLS),
                &AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(|_, _| Ok(()))),
            )?;
            // Another app would open the link over the normal connection
            view.cast::<ICoreWebView2_18>()?.add_LaunchingExternalUriScheme(
                &LaunchingExternalUriSchemeEventHandler::create(Box::new(|_, args| match args {
                    Some(args) => args.SetCancel(true),
                    None => Ok(()),
                })),
                &mut token,
            )?;
        }

        controller.add_GotFocus(
            &FocusChangedEventHandler::create(Box::new(move |_, _| {
                with(|w| w.focus_in_page = true);
                tell(json!({ "type": "focus", "id": id }));
                Ok(())
            })),
            &mut token,
        )?;
        controller.add_LostFocus(
            &FocusChangedEventHandler::create(Box::new(move |_, _| {
                // Only when the focus went to our own page, not to another app
                with(|w| w.focus_in_page = GetForegroundWindow() != w.window);
                Ok(())
            })),
            &mut token,
        )?;
        controller.add_AcceleratorKeyPressed(
            &AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                let mut kind = COREWEBVIEW2_KEY_EVENT_KIND::default();
                let mut key = 0u32;
                args.KeyEventKind(&mut kind)?;
                args.VirtualKey(&mut key)?;
                if kind != COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN && kind != COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN {
                    return Ok(());
                }
                let down = |key: VIRTUAL_KEY| GetKeyState(key.0 as i32) < 0;
                if let Some(action) = shortcut(key, down(VK_CONTROL), down(VK_SHIFT), down(VK_MENU)) {
                    args.SetHandled(true)?;
                    tell(json!({ "type": "key", "action": action }));
                }
                Ok(())
            })),
            &mut token,
        )?;

        view.add_NavigationStarting(
            &NavigationStartingEventHandler::create(Box::new(move |view, args| {
                let (Some(view), Some(args)) = (view, args) else { return Ok(()) };
                let url = text(|v| args.Uri(v));
                if !may_visit(&url) {
                    return args.SetCancel(true);
                }
                if !tor && tor::is_onion(&url) {
                    // Only Tor knows these, so nobody else is asked about them
                    tell(json!({ "type": "onion", "id": id, "url": url }));
                    return args.SetCancel(true);
                }
                page_starts(id, &view, url);
                Ok(())
            })),
            &mut token,
        )?;
        view.add_SourceChanged(
            &SourceChangedEventHandler::create(Box::new(move |view, _| {
                let Some(view) = view else { return Ok(()) };
                let url = text(|v| view.Source(v));
                with(|w| {
                    w.tabs.get_mut(&id).map(|t| {
                        t.url = url.clone();
                        t.before = None;
                    })
                });
                save_logins_soon();
                tell(json!({ "type": "tab", "id": id, "root": root_of(&url), "url": url }));
                Ok(())
            })),
            &mut token,
        )?;
        view.add_DocumentTitleChanged(
            &DocumentTitleChangedEventHandler::create(Box::new(move |view, _| {
                let Some(view) = view else { return Ok(()) };
                tell(json!({ "type": "tab", "id": id, "title": text(|v| view.DocumentTitle(v)) }));
                Ok(())
            })),
            &mut token,
        )?;
        view.add_HistoryChanged(
            &HistoryChangedEventHandler::create(Box::new(move |view, _| {
                let Some(view) = view else { return Ok(()) };
                let (back, forward) = (yes(|v| view.CanGoBack(v)), yes(|v| view.CanGoForward(v)));
                tell(json!({ "type": "tab", "id": id, "back": back, "forward": forward }));
                Ok(())
            })),
            &mut token,
        )?;
        view.add_NavigationCompleted(
            &NavigationCompletedEventHandler::create(Box::new(move |view, args| {
                let (Some(view), Some(args)) = (view, args) else { return Ok(()) };
                let mut error = COREWEBVIEW2_WEB_ERROR_STATUS::default();
                args.WebErrorStatus(&mut error)?;
                let success = yes(|v| args.IsSuccess(v));
                let failed = !success && error != COREWEBVIEW2_WEB_ERROR_STATUS_OPERATION_CANCELED;
                let unreachable = [
                    COREWEBVIEW2_WEB_ERROR_STATUS_CANNOT_CONNECT,
                    COREWEBVIEW2_WEB_ERROR_STATUS_SERVER_UNREACHABLE,
                    COREWEBVIEW2_WEB_ERROR_STATUS_CONNECTION_RESET,
                    COREWEBVIEW2_WEB_ERROR_STATUS_DISCONNECTED,
                    COREWEBVIEW2_WEB_ERROR_STATUS_TIMEOUT,
                ]
                .contains(&error);
                // Some sites never say that their icon changed
                fetch_icon(id, &view);
                save_logins_soon();
                still_here(id, text(|v| view.Source(v)), success);
                tell(json!({ "type": "tab", "id": id, "loading": false, "failed": failed, "unreachable": failed && unreachable }));
                Ok(())
            })),
            &mut token,
        )?;
        view.add_NewWindowRequested(
            &NewWindowRequestedEventHandler::create(Box::new(move |_, args| match args {
                Some(args) => new_window(id, args, tor, account),
                None => Ok(()),
            })),
            &mut token,
        )?;
        view.add_WindowCloseRequested(
            &WindowCloseRequestedEventHandler::create(Box::new(move |_, _| {
                if let Some(app) = with(|w| w.app.clone()) {
                    after_this(&app, move || {
                        close(id);
                        tell(json!({ "type": "closed", "id": id }));
                    });
                }
                Ok(())
            })),
            &mut token,
        )?;
        view.add_ContainsFullScreenElementChanged(
            &ContainsFullScreenElementChangedEventHandler::create(Box::new(move |view, _| {
                let Some(view) = view else { return Ok(()) };
                fill_screen(id, yes(|v| view.ContainsFullScreenElement(v)));
                Ok(())
            })),
            &mut token,
        )?;
        view.add_PermissionRequested(
            &PermissionRequestedEventHandler::create(Box::new(move |_, args| match args {
                Some(args) => ask(id, args, tor),
                None => Ok(()),
            })),
            &mut token,
        )?;
        view.add_ProcessFailed(
            &ProcessFailedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
                args.ProcessFailedKind(&mut kind)?;
                if kind == COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED {
                    return watch_browser(Some(args), tor);
                } else if kind == COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED {
                    tell(json!({ "type": "tab", "id": id, "loading": false, "crashed": true }));
                }
                Ok(())
            })),
            &mut token,
        )?;

        // The browser's own way of saving would leave a normal copy on the disk
        if let Ok(view) = view.cast::<ICoreWebView2_25>() {
            view.add_SaveAsUIShowing(
                &SaveAsUIShowingEventHandler::create(Box::new(|_, args| {
                    if let Some(args) = args {
                        args.SetCancel(true)?;
                        tell(json!({ "type": "key", "action": "save" }));
                    }
                    Ok(())
                })),
                &mut token,
            )?;
        }

        view.add_WebResourceRequested(
            &WebResourceRequestedEventHandler::create(Box::new(move |_, args| match args {
                Some(args) => request(id, &args),
                None => Ok(()),
            })),
            &mut token,
        )?;
        let everything = HSTRING::from("*");
        match view.cast::<ICoreWebView2_22>() {
            Ok(view) => view.AddWebResourceRequestedFilterWithRequestSourceKinds(
                &everything,
                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
                COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
            )?,
            Err(_) => view.AddWebResourceRequestedFilter(&everything, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL)?,
        }

        view.AddScriptToExecuteOnDocumentCreated(
            &HSTRING::from(include_str!("popups.js")),
            &AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(|_, _| Ok(()))),
        )?;
        if let Ok(view) = view.cast::<ICoreWebView2_2>() {
            view.add_DOMContentLoaded(
                &DOMContentLoadedEventHandler::create(Box::new(move |_, _| {
                    let Some((app, page)) = with(|w| w.tabs.get(&id).map(|t| (w.app.clone(), t.page))).flatten() else {
                        return Ok(());
                    };
                    hide_by_names(id, page);
                    for wait in [700, 2_000, 5_000, 10_000] {
                        later(&app, wait, move || hide_by_names(id, page));
                    }
                    Ok(())
                })),
                &mut token,
            )?;
        }
        if let Ok(view) = view.cast::<ICoreWebView2_4>() {
            view.add_DownloadStarting(
                &DownloadStartingEventHandler::create(Box::new(move |_, args| match args {
                    Some(args) => download(&args, id, tor, account),
                    None => Ok(()),
                })),
                &mut token,
            )?;
        }
        if let Ok(view) = view.cast::<ICoreWebView2_8>() {
            let sound = move |view: Option<ICoreWebView2>| {
                if let Some(view) = view.and_then(|v| v.cast::<ICoreWebView2_8>().ok()) {
                    let (playing, muted) = (yes(|v| view.IsDocumentPlayingAudio(v)), yes(|v| view.IsMuted(v)));
                    tell(json!({ "type": "tab", "id": id, "sound": playing, "muted": muted }));
                }
                Ok(())
            };
            view.add_IsDocumentPlayingAudioChanged(
                &IsDocumentPlayingAudioChangedEventHandler::create(Box::new(move |view, _| sound(view))),
                &mut token,
            )?;
            view.add_IsMutedChanged(&IsMutedChangedEventHandler::create(Box::new(move |view, _| sound(view))), &mut token)?;
        }
        if let Ok(view) = view.cast::<ICoreWebView2_15>() {
            view.add_FaviconChanged(
                &FaviconChangedEventHandler::create(Box::new(move |view, _| {
                    if let Some(view) = view {
                        fetch_icon(id, &view);
                    }
                    Ok(())
                })),
                &mut token,
            )?;
        }

        with(|w| {
            let tab = Tab {
                tor,
                controller: controller.clone(),
                view: view.clone(),
                url: String::new(),
                plan: PagePlan::default(),
                script: None,
                page: 0,
                names_seen: HashSet::new(),
                blocked: HashMap::new(),
                before: None,
                telling: false,
            };
            w.tabs.insert(id, tab);
        });
        Ok(view)
    }
}

fn fetch_icon(id: u32, view: &ICoreWebView2) {
    let Ok(view) = view.cast::<ICoreWebView2_15>() else { return };
    let done = GetFaviconCompletedHandler::create(Box::new(move |_, stream| {
        if let Some(icon) = stream.and_then(read_icon) {
            tell(json!({ "type": "tab", "id": id, "icon": icon }));
        }
        Ok(())
    }));
    let _ = unsafe { view.GetFavicon(COREWEBVIEW2_FAVICON_IMAGE_FORMAT_PNG, &done) };
}

fn read_icon(stream: IStream) -> Option<String> {
    let mut data = vec![0u8; MAX_ICON];
    let mut size = 0usize;
    while size < MAX_ICON {
        let mut read = 0u32;
        let left = (MAX_ICON - size) as u32;
        let _ = unsafe { stream.Read(data[size..].as_mut_ptr().cast(), left, Some(&mut read)) };
        if read == 0 {
            break;
        }
        size += read as usize;
    }
    (size > 0 && size < MAX_ICON).then(|| format!("data:image/png;base64,{}", BASE64_STANDARD.encode(&data[..size])))
}

/// Keys that belong to the browser and not to the page. Finding, zooming,
/// reloading and printing are handled by WebView2 itself.
fn shortcut(key: u32, ctrl: bool, shift: bool, alt: bool) -> Option<String> {
    let key = VIRTUAL_KEY(key as u16);
    let name = match (ctrl, shift, alt, key) {
        (true, false, false, VK_T | VK_N) => "new",
        (true, true, false, VK_T) => "reopen",
        (true, true, false, VK_N) => "tor",
        (true, false, false, VK_W | VK_F4) => "close",
        (true, false, false, VK_TAB | VK_NEXT) => "next",
        (true, true, false, VK_TAB) | (true, false, false, VK_PRIOR) => "previous",
        (true, false, false, VK_L | VK_E | VK_K) | (false, false, true, VK_D) | (false, false, false, VK_F6) => "address",
        (true, false, false, VK_D) => "star",
        (true, false, false, VK_S) => "save",
        (true, true, false, VK_S) => "picture",
        (true, false, false, VK_J) => "downloads",
        (true, true, false, VK_M) => "accounts",
        (true, true, false, VK_DELETE) => "clear",
        (false, false, false, VK_F11) => "fullscreen",
        (true, false, false, key) if (VK_0.0 + 1..=VK_0.0 + 9).contains(&key.0) => {
            return Some(format!("tab{}", key.0 - VK_0.0));
        }
        _ => return None,
    };
    Some(name.to_owned())
}

// ---------- Pages ----------

fn shield_covers(web: &Web, url: &str) -> bool {
    web.settings.shield && !web.settings.off.contains(&site(url))
}

fn page_starts(id: u32, view: &ICoreWebView2, url: String) {
    let Some((app, covered)) = with(|w| (w.app.clone(), shield_covers(w, &url))) else { return };
    let plan = match covered && is_web(&url) {
        true => app.state::<Shield>().plan(&url),
        false => PagePlan::default(),
    };
    let script = plan.script.clone();
    let started = with(|w| {
        let tab = w.tabs.get_mut(&id)?;
        tab.page += 1;
        let old = (std::mem::replace(&mut tab.url, url.clone()), std::mem::replace(&mut tab.plan, plan), std::mem::take(&mut tab.blocked));
        tab.before.get_or_insert(old);
        tab.names_seen.clear();
        Some((tab.page, tab.script.take()))
    });
    let Some((page, old)) = started.flatten() else { return };
    unsafe {
        if let Some(old) = old {
            let _ = view.RemoveScriptToExecuteOnDocumentCreated(&HSTRING::from(old));
        }
        if !script.is_empty() {
            let _ = view.AddScriptToExecuteOnDocumentCreated(
                &HSTRING::from(script),
                &AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(move |_, name| {
                    let late = with(|w| {
                        let tab = w.tabs.get_mut(&id)?;
                        if tab.page == page {
                            tab.script = Some(name.clone());
                            return None;
                        }
                        Some(tab.view.clone())
                    });
                    if let Some(view) = late.flatten() {
                        let _ = view.RemoveScriptToExecuteOnDocumentCreated(&HSTRING::from(name));
                    }
                    Ok(())
                })),
            );
        }
    }
    tell(json!({ "type": "tab", "id": id, "loading": true, "going": url, "covered": covered, "blocked": 0, "hosts": [] }));
}

/// A download or a stopped page leaves the old page in place, so the old
/// address and counts must come back.
fn still_here(id: u32, url: String, success: bool) {
    let back = with(|w| {
        let tab = w.tabs.get_mut(&id)?;
        let (_, plan, blocked) = tab.before.take().filter(|_| !success)?;
        tab.url = url.clone();
        tab.plan = plan;
        tab.blocked = blocked;
        let hosts = most_blocked(&tab.blocked);
        let count: u32 = tab.blocked.values().sum();
        Some(json!({ "type": "tab", "id": id, "root": root_of(&url), "url": url, "covered": shield_covers(w, &url), "back_to": true, "blocked": count, "hosts": hosts }))
    });
    if let Some(message) = back.flatten() {
        tell(message);
    }
}

fn most_blocked(hosts: &HashMap<String, u32>) -> Vec<(String, u32)> {
    let mut hosts: Vec<_> = hosts.clone().into_iter().collect();
    hosts.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    hosts.truncate(30);
    hosts
}

/// Looks which class names and ids the page uses, and hides those that the
/// lists know as ads. The page only supplies names to look up.
fn hide_by_names(id: u32, page: u32) {
    const COLLECT: &str = "(()=>{const s=new Set;for(const e of document.querySelectorAll('[class],[id]')){if(s.size>8000)break;if(e.id)s.add('#'+e.id);for(const c of e.classList)s.add('.'+c)}return [...s]})()";
    let view = with(|w| w.tabs.get(&id).filter(|t| t.page == page && t.plan.generic).map(|t| t.view.clone()));
    let Some(view) = view.flatten() else { return };
    let done = ExecuteScriptCompletedHandler::create(Box::new(move |_, answer| {
        let names: Vec<String> = serde_json::from_str(&answer).unwrap_or_default();
        let found = with(|w| {
            let app = w.app.clone();
            let tab = w.tabs.get_mut(&id).filter(|t| t.page == page)?;
            let fresh: Vec<_> = names.into_iter().filter(|n| tab.names_seen.insert(n.clone())).collect();
            Some((app, tab.view.clone(), tab.plan.clone(), fresh))
        });
        let Some((app, view, plan, fresh)) = found.flatten() else { return Ok(()) };
        let part = |mark: char| fresh.iter().filter_map(|n| n.strip_prefix(mark).map(str::to_owned)).collect::<Vec<_>>();
        if let Some(script) = app.state::<Shield>().hide_by_names(&part('.'), &part('#'), &plan) {
            let nothing = ExecuteScriptCompletedHandler::create(Box::new(|_, _| Ok(())));
            let _ = unsafe { view.ExecuteScript(&HSTRING::from(script), &nothing) };
        }
        Ok(())
    }));
    let _ = unsafe { view.ExecuteScript(&HSTRING::from(COLLECT), &done) };
}

/// Every single thing a page loads passes through here.
fn request(id: u32, args: &ICoreWebView2WebResourceRequestedEventArgs) -> Result<()> {
    let url = text(|v| unsafe { args.Request()?.Uri(v) });
    if let Some(popup) = url.strip_prefix(POPUP) {
        let popup = url::form_urlencoded::parse(popup.as_bytes()).next().map(|p| p.0.into_owned()).unwrap_or_default();
        tell(json!({ "type": "popup", "id": id, "url": popup }));
        if let Some(env) = with(|w| {
            let tor = w.tabs.get(&id)?.tor;
            w.engine(tor).env.clone()
        })
        .flatten() {
            unsafe { args.SetResponse(&env.CreateWebResourceResponse(None, 204, &HSTRING::from("Noted"), &HSTRING::new())?)? };
        }
        return Ok(());
    }
    let info = with(|w| {
        let tab = w.tabs.get(&id)?;
        if !shield_covers(w, &tab.url) {
            return None;
        }
        let (page, tor) = (tab.url.clone(), tab.tor);
        Some((w.app.clone(), w.engine(tor).env.clone()?, page))
    });
    let Some((app, env, page)) = info.flatten() else { return Ok(()) };
    unsafe {
        let request = args.Request()?;
        let mut context = COREWEBVIEW2_WEB_RESOURCE_CONTEXT::default();
        args.ResourceContext(&mut context)?;
        let kind = match context {
            COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT if url == page.split('#').next().unwrap_or_default() => return Ok(()),
            COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT => "subdocument",
            COREWEBVIEW2_WEB_RESOURCE_CONTEXT_STYLESHEET => "stylesheet",
            COREWEBVIEW2_WEB_RESOURCE_CONTEXT_IMAGE => "image",
            COREWEBVIEW2_WEB_RESOURCE_CONTEXT_MEDIA => "media",
            COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FONT => "font",
            COREWEBVIEW2_WEB_RESOURCE_CONTEXT_SCRIPT => "script",
            COREWEBVIEW2_WEB_RESOURCE_CONTEXT_XML_HTTP_REQUEST | COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FETCH => "xmlhttprequest",
            COREWEBVIEW2_WEB_RESOURCE_CONTEXT_WEBSOCKET => "websocket",
            COREWEBVIEW2_WEB_RESOURCE_CONTEXT_PING => "ping",
            _ => "other",
        };
        let response = match app.state::<Shield>().check(&url, &page, kind, &text(|v| request.Method(v))) {
            Verdict::Allow => return Ok(()),
            Verdict::Block => env.CreateWebResourceResponse(None, 403, &HSTRING::from("Blocked"), &HSTRING::new())?,
            Verdict::Replace { mime, body } => env.CreateWebResourceResponse(
                SHCreateMemStream(Some(&body)).as_ref(),
                200,
                &HSTRING::from("OK"),
                &HSTRING::from(format!("Content-Type: {mime}\r\nAccess-Control-Allow-Origin: *")),
            )?,
        };
        args.SetResponse(&response)?;
        count_blocked(id, &app, site(&url));
    }
    Ok(())
}

/// Told in batches, because some pages try hundreds of trackers at once.
fn count_blocked(id: u32, app: &AppHandle, host: String) {
    let first = with(|w| {
        let tab = w.tabs.get_mut(&id)?;
        *tab.blocked.entry(host).or_default() += 1;
        Some(!std::mem::replace(&mut tab.telling, true))
    });
    if first.flatten() == Some(true) {
        later(app, 200, move || {
            let hosts = with(|w| {
                let tab = w.tabs.get_mut(&id)?;
                tab.telling = false;
                Some(tab.blocked.clone())
            });
            if let Some(hosts) = hosts.flatten() {
                let count: u32 = hosts.values().sum();
                tell(json!({ "type": "tab", "id": id, "blocked": count, "hosts": most_blocked(&hosts) }));
            }
        });
    }
}

/// A click may open a new tab. A page doing it by itself is a pop-up.
fn new_window(opener: u32, args: ICoreWebView2NewWindowRequestedEventArgs, tor: bool, account: u32) -> Result<()> {
    unsafe {
        let url = text(|v| args.Uri(v));
        args.SetHandled(true)?;
        let allowed = is_web(&url) || url.is_empty() || url.starts_with("about:blank") || url.starts_with("blob:") || url.starts_with("view-source:http");
        if !allowed || !yes(|v| args.IsUserInitiated(v)) {
            tell(json!({ "type": "popup", "id": opener, "url": url }));
            return Ok(());
        }
        if !tor && tor::is_onion(&url) {
            tell(json!({ "type": "onion", "id": opener, "url": url }));
            return Ok(());
        }
        let Some((env, id)) = with(|w| {
            w.next += 1;
            Some((w.engine(tor).env.clone()?, SITE_TABS + w.next))
        })
        .flatten() else {
            return Ok(());
        };
        let behind = GetAsyncKeyState(VK_CONTROL.0 as i32) < 0 || GetAsyncKeyState(VK_MBUTTON.0 as i32) != 0;
        tell(json!({ "type": "opened", "id": id, "tor": tor, "account": account, "opener": opener, "url": url, "behind": behind }));
        let deferral = args.GetDeferral()?;
        let waiting = deferral.clone();
        let made = make_tab(&env, id, tor, account, move |view| {
            if let Some(view) = view {
                // Keeps the link between both pages that sign-in windows need
                let _ = args.SetNewWindow(&view);
            }
            let _ = waiting.Complete();
        });
        if made.is_err() {
            let _ = deferral.Complete();
            tell(json!({ "type": "closed", "id": id }));
        }
        Ok(())
    }
}

fn fill_screen(id: u32, on: bool) {
    let Some((app, changed)) = with(|w| {
        let on = on && w.active == Some(id);
        (w.app.clone(), std::mem::replace(&mut w.video, on) != on)
    }) else {
        return;
    };
    if !changed {
        return;
    }
    if let Some(window) = app.get_webview_window("main") {
        if on {
            let full = window.is_fullscreen().unwrap_or(false);
            with(|w| w.was_fullscreen = full);
            let _ = window.set_fullscreen(true);
        } else if with(|w| w.was_fullscreen) == Some(false) {
            let _ = window.set_fullscreen(false);
        }
    }
    tell(json!({ "type": "video", "on": on }));
    arrange();
}

fn ask(id: u32, args: ICoreWebView2PermissionRequestedEventArgs, tor: bool) -> Result<()> {
    unsafe {
        let mut kind = COREWEBVIEW2_PERMISSION_KIND::default();
        args.PermissionKind(&mut kind)?;
        let what = match kind {
            COREWEBVIEW2_PERMISSION_KIND_MICROPHONE => "use your microphone",
            COREWEBVIEW2_PERMISSION_KIND_CAMERA => "use your camera",
            COREWEBVIEW2_PERMISSION_KIND_GEOLOCATION if tor => return args.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY),
            COREWEBVIEW2_PERMISSION_KIND_GEOLOCATION => "know your location",
            COREWEBVIEW2_PERMISSION_KIND_CLIPBOARD_READ => "read what you copied",
            COREWEBVIEW2_PERMISSION_KIND_MULTIPLE_AUTOMATIC_DOWNLOADS => "download several files",
            COREWEBVIEW2_PERMISSION_KIND_AUTOPLAY => return Ok(()),
            // Notifications would show private things outside the room
            _ => return args.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY),
        };
        let origin = site(&text(|v| args.Uri(v)));
        let deferral = args.GetDeferral()?;
        let request = with(|w| {
            w.next += 1;
            w.asks.insert(w.next, (args.clone(), deferral.clone()));
            w.next
        });
        match request {
            Some(request) => tell(json!({ "type": "ask", "request": request, "id": id, "origin": origin, "what": what })),
            None => {
                args.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY)?;
                deferral.Complete()?;
            }
        }
    }
    Ok(())
}

// ---------- Downloads ----------

/// The browser can only save to a normal file. It goes to a hidden-away folder
/// first, then into the vault, and the normal file is deleted.
fn download(args: &ICoreWebView2DownloadStartingEventArgs, tab: u32, tor: bool, account: u32) -> Result<()> {
    unsafe {
        let Some((app, id, visit)) = with(|w| {
            w.next += 1;
            (w.app.clone(), w.next, w.main.visit)
        }) else {
            return args.SetCancel(true);
        };
        let suggested = PathBuf::from(text(|v| args.ResultFilePath(v)));
        let name = suggested.file_name().and_then(|n| n.to_str()).unwrap_or("download").to_owned();
        let place = downloads_folder(&app).join(format!("{visit}-{id}"));
        if std::fs::create_dir_all(&place).is_err() {
            return args.SetCancel(true);
        }
        let path = place.join(&name);
        args.SetResultFilePath(&HSTRING::from(path.as_path()))?;
        args.SetHandled(true)?;

        let operation = args.DownloadOperation()?;
        with(|w| {
            w.download_news = Some(Instant::now());
            let operation = Some(operation.clone());
            w.downloads.insert(id, Download { operation, tor, account, path, job: None, task: None, taken: false, run: 0, paused: false })
        });
        let mut total = 0i64;
        let _ = operation.TotalBytesToReceive(&mut total);
        tell(json!({ "type": "download", "id": id, "name": name, "total": total, "state": "going" }));

        let mut token = 0i64;
        let mut last = Instant::now();
        operation.add_BytesReceivedChanged(
            &BytesReceivedChangedEventHandler::create(Box::new(move |operation, _| {
                let Some(operation) = operation else { return Ok(()) };
                let mut received = 0i64;
                operation.BytesReceived(&mut received)?;
                // The browser checks programs after the last byte, and may hold them back
                let all = total > 0 && received >= total;
                if all || last.elapsed() > Duration::from_millis(150) {
                    last = Instant::now();
                    let ours = with(|w| {
                        w.download_news = Some(last);
                        w.downloads.get(&id).is_some_and(|d| d.job.is_none() && !d.paused)
                    });
                    if ours == Some(true) {
                        let state = if all { "checking" } else { "going" };
                        tell(json!({ "type": "download", "id": id, "received": received, "state": state }));
                    }
                }
                Ok(())
            })),
            &mut token,
        )?;
        operation.add_StateChanged(
            &StateChangedEventHandler::create(Box::new(move |operation, _| {
                if let Some(operation) = operation {
                    browser_download_changed(id, &operation)?;
                }
                Ok(())
            })),
            &mut token,
        )?;
        if !tor && total >= fast::WORTH_IT {
            let page = with(|w| w.tabs.get(&tab).map(|t| t.before.as_ref().map_or(&t.url, |b| &b.0).clone())).flatten();
            after_this(&app, move || speed_up(id, name, total as u64, page.unwrap_or_default()));
        }
        Ok(())
    }
}

fn browser_download_changed(id: u32, operation: &ICoreWebView2DownloadOperation) -> Result<()> {
    // Once the fast download has the file, the browser's is no longer listed
    let Some((app, path)) = with(|w| {
        let d = w.downloads.get(&id).filter(|d| !d.taken)?;
        Some((w.app.clone(), d.path.clone()))
    })
    .flatten() else {
        return Ok(());
    };
    let mut state = COREWEBVIEW2_DOWNLOAD_STATE::default();
    unsafe { operation.State(&mut state)? };
    if state == COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED {
        let task = with(|w| w.downloads.get_mut(&id).and_then(|d| d.task.take())).flatten();
        if let Some(task) = task {
            task.abort();
        }
        keep_download(&app, id, path);
    } else if state == COREWEBVIEW2_DOWNLOAD_STATE_INTERRUPTED {
        let mut why = COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON::default();
        unsafe { operation.InterruptReason(&mut why)? };
        if why == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_PAUSED {
            return Ok(());
        }
        let ended = [COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_CANCELED, COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_SHUTDOWN];
        if !ended.contains(&why) && yes(|v| unsafe { operation.CanResume(v) }) {
            with(|w| w.downloads.get_mut(&id).map(|d| d.paused = true));
            tell(json!({ "type": "download", "id": id, "state": "paused", "why": "The connection was lost." }));
        } else {
            drop_download(id, "The download stopped.");
        }
    }
    Ok(())
}

fn drop_download(id: u32, why: &str) {
    let Some((app, download)) = with(|w| Some((w.app.clone(), w.downloads.remove(&id)?))).flatten() else { return };
    download.stop();
    unused_soon(&app);
    remove_download(&download.path);
    tell(json!({ "type": "download", "id": id, "state": "failed", "why": why }));
}

/// Tries to fetch the file in several pieces. The browser's own download waits
/// meanwhile, and goes on if the website does not give the same file again.
fn speed_up(id: u32, name: String, size: u64, page: String) {
    let Some((operation, view, folder)) = with(|w| {
        let allowed = w.settings.fast && !(w.settings.reputation && fast::is_program(&name));
        let d = w.downloads.get(&id).filter(|d| allowed && !d.paused)?;
        Some((d.operation.clone()?, w.main.spaces.get(&d.account)?.keeper.as_ref()?.1.clone(), d.path.parent()?.join("fast")))
    })
    .flatten() else {
        return;
    };
    let url = text(|v| unsafe { operation.Uri(v) });
    if !is_web(&url) || unsafe { operation.Pause() }.is_err() {
        return;
    }
    let resume = operation.clone();
    let agent = || unsafe { view.Settings()?.cast::<ICoreWebView2Settings2>().map(|s| text(|v| s.UserAgent(v))) };
    let agent = agent().unwrap_or_default();
    let address = url.clone();
    let asked = view.cast::<ICoreWebView2_2>().and_then(|v| unsafe { v.CookieManager() }).and_then(|cookies| unsafe {
        cookies.GetCookies(
            &HSTRING::from(&address),
            &GetCookiesCompletedHandler::create(Box::new(move |_, list| {
                let referrer = fast::referrer(&page, &url);
                let job = fast::Job { url, name, folder, size, agent, cookies: cookie_line(list.as_ref()), referrer };
                // It may have been paused, or cancelled, in the meantime
                let go = with(|w| {
                    let d = w.downloads.get_mut(&id)?;
                    d.job = Some(job);
                    Some(!d.paused)
                });
                if go.flatten() == Some(true) {
                    run_fast(id);
                }
                Ok(())
            })),
        )
    });
    if asked.is_err() {
        let _ = unsafe { resume.Resume() };
    }
}

fn cookie_line(list: Option<&ICoreWebView2CookieList>) -> Option<String> {
    let list = list?;
    let mut count = 0;
    unsafe { list.Count(&mut count).ok()? };
    let cookies: Vec<String> = (0..count)
        .filter_map(|n| unsafe { list.GetValueAtIndex(n) }.ok())
        .map(|c| format!("{}={}", text(|v| unsafe { c.Name(v) }), text(|v| unsafe { c.Value(v) })))
        .collect();
    (!cookies.is_empty()).then(|| cookies.join("; "))
}

fn run_fast(id: u32) {
    let Some((app, job, taken, before, run)) = with(|w| {
        let d = w.downloads.get_mut(&id)?;
        d.run += 1;
        Some((w.app.clone(), d.job.clone()?, d.taken, d.task.take(), d.run))
    })
    .flatten() else {
        return;
    };
    let task = fast::start(job, taken, before, move |news| on_main(&app, move || fast_news(id, run, news)));
    with(|w| w.downloads.get_mut(&id).map(|d| d.task = Some(task)));
}

fn fast_news(id: u32, run: u32, news: fast::News) {
    let Some(Some((app, taken, paused))) = with(|w| {
        let d = w.downloads.get(&id).filter(|d| d.run == run)?;
        Some((w.app.clone(), d.taken, d.paused))
    }) else {
        return;
    };
    let let_go = || {
        let operation = with(|w| {
            let d = w.downloads.get_mut(&id)?;
            d.taken = true;
            d.operation.take()
        });
        if let Some(operation) = operation.flatten() {
            let _ = unsafe { operation.Cancel() };
        }
    };
    match news {
        fast::News::Taken => let_go(),
        fast::News::Moved(received) => {
            with(|w| w.download_news = Some(Instant::now()));
            tell(json!({ "type": "download", "id": id, "received": received, "state": "going", "fast": true }));
        }
        fast::News::Waiting => tell(json!({ "type": "download", "id": id, "state": "waiting" })),
        fast::News::Stuck => {
            with(|w| w.downloads.get_mut(&id).map(|d| d.paused = true));
            tell(json!({ "type": "download", "id": id, "state": "paused", "why": "The connection was lost." }));
        }
        fast::News::Done(path) => {
            let_go();
            keep_download(&app, id, path);
        }
        fast::News::Failed(why) if taken => drop_download(id, &why),
        // The browser still has its own download of it
        fast::News::Failed(_) => {
            let operation = with(|w| {
                let d = w.downloads.get_mut(&id)?;
                (d.job, d.task) = (None, None);
                d.operation.clone()
            });
            if let Some(operation) = operation.flatten().filter(|_| !paused) {
                let _ = unsafe { operation.Resume() };
            }
        }
    }
}

fn pause_download(id: u32, pause: bool) {
    let Some((operation, fast)) = with(|w| {
        let d = w.downloads.get_mut(&id).filter(|d| d.paused != pause)?;
        d.paused = pause;
        if pause {
            d.run += 1;
            if let Some(task) = &d.task {
                task.abort();
            }
        }
        Some((d.operation.clone(), d.job.is_some()))
    })
    .flatten() else {
        return;
    };
    if fast && !pause {
        run_fast(id);
    } else if let Some(operation) = operation.filter(|_| !fast) {
        let _ = unsafe { if pause { operation.Pause() } else { operation.Resume() } };
    }
    with(|w| w.download_news = Some(Instant::now()));
    tell(json!({ "type": "download", "id": id, "state": if pause { "paused" } else { "going" }, "why": null }));
}

/// The last Tor download may have been all that Tor was still needed for.
fn unused_soon(app: &AppHandle) {
    after_this(app, shut_tor_if_unused);
}

fn downloads_folder(app: &AppHandle) -> PathBuf {
    folder(app).join("downloads")
}

fn remove_download(path: &Path) {
    if let Some(folder) = path.parent().map(Path::to_owned) {
        std::thread::spawn(move || {
            for _ in 0..20 {
                if std::fs::remove_dir_all(&folder).is_ok() || !folder.exists() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(250));
            }
        });
    }
}

fn keep_download(app: &AppHandle, id: u32, path: PathBuf) {
    let Some(download) = with(|w| w.downloads.remove(&id)).flatten() else { return };
    unused_soon(app);
    tell(json!({ "type": "download", "id": id, "state": "locking" }));
    let app = app.clone();
    std::thread::spawn(move || {
        // Windows' virus scanner may hold a fresh file for a moment
        let mut result = Err(String::new());
        for _ in 0..20 {
            result = app.state::<App>().with(|v| v.add(&path, "Downloads", true));
            match &result {
                Err(e) if e.contains("Another program") => std::thread::sleep(Duration::from_millis(250)),
                _ => break,
            }
        }
        remove_download(&download.path);
        let message = match result {
            Ok(added) => json!({ "type": "download", "id": id, "state": "done", "file": added.entry.id, "name": added.entry.name }),
            Err(why) => json!({ "type": "download", "id": id, "state": "failed", "why": why }),
        };
        on_main(&app, move || tell(message));
    });
}

// ---------- Saving pages ----------

const SAVED: &str = "Saved pages";
/// The most that the viewer can show at once.
const MAX_SAVED: usize = 300 * 1024 * 1024;
/// Taller pictures come out broken, because graphics cards stop there.
const MAX_HEIGHT: f64 = 16_000.0;

#[derive(Deserialize, Clone, Copy, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Keep {
    /// As a PDF, with text that can be searched and copied.
    Page,
    /// A picture from top to bottom.
    Picture,
    /// A picture of the part on screen.
    Screen,
}

fn keep_failed(why: &str) {
    tell(json!({ "type": "kept", "why": why }));
}

/// Pictures further down often load only when someone scrolls there. This asks
/// for them now, and waits a little.
const LOAD_PICTURES: &str = "(async()=>{const p=[...document.images].filter(i=>!i.complete);for(const i of p)i.loading='eager';await Promise.race([Promise.all(p.map(i=>new Promise(r=>{i.addEventListener('load',r,{once:true});i.addEventListener('error',r,{once:true})}))),new Promise(r=>setTimeout(r,3000))])})()";

fn keep(id: u32, what: Keep, title: String) {
    let Some((app, view)) = with(|w| Some((w.app.clone(), w.tabs.get(&id)?.view.clone()))).flatten() else {
        return keep_failed("The page is not there any more.");
    };
    if what == Keep::Screen {
        return take_picture(&view, false, title);
    }
    let turn = with(|w| {
        w.next += 1;
        w.keeping = Some(w.next);
        w.next
    });
    let go_on = move || {
        // Whichever comes first: the pictures are there, or it took too long
        let first = with(|w| w.keeping == turn && w.keeping.take().is_some()) == Some(true);
        match view_of(id).filter(|_| first) {
            Some(view) if what == Keep::Page => print(&view, title),
            Some(view) => take_picture(&view, true, title),
            None if first => keep_failed("The page is not there any more."),
            None => {}
        }
    };
    let late = go_on.clone();
    later(&app, 4_000, late);
    devtools(&view, "Runtime.evaluate", &json!({ "expression": LOAD_PICTURES, "awaitPromise": true }), move |_| go_on());
}

fn print(view: &ICoreWebView2, title: String) {
    let visit = with(|w| w.main.visit);
    let begin = || -> Result<()> {
        unsafe {
            let env: ICoreWebView2Environment6 = view.cast::<ICoreWebView2_2>()?.Environment()?.cast()?;
            let settings = env.CreatePrintSettings()?;
            settings.SetShouldPrintBackgrounds(true)?;
            // Puts the date and the address on every sheet
            settings.SetShouldPrintHeaderAndFooter(true)?;
            view.cast::<ICoreWebView2_16>()?.PrintToPdfStream(
                &settings,
                &PrintToPdfStreamCompletedHandler::create(Box::new(move |result, stream| {
                    match stream.filter(|_| result.is_ok()).and_then(|s| read_all(&s)) {
                        Some(data) => lock_away(visit, move || Ok(data), title, "pdf", false),
                        None => keep_failed("This page cannot be saved. A picture of it may work."),
                    }
                    Ok(())
                })),
            )
        }
    };
    if begin().is_err() {
        keep_failed("This page cannot be saved. A picture of it may work.");
    }
}

fn read_all(stream: &IStream) -> Option<Vec<u8>> {
    let mut data = vec![];
    let mut part = vec![0u8; 1024 * 1024];
    loop {
        let mut read = 0u32;
        let result = unsafe { stream.Read(part.as_mut_ptr().cast(), part.len() as u32, Some(&mut read)) };
        if result.is_err() || data.len() > MAX_SAVED {
            return None;
        }
        if read == 0 {
            return (!data.is_empty()).then_some(data);
        }
        data.extend_from_slice(&part[..read as usize]);
    }
}

fn take_picture(view: &ICoreWebView2, whole: bool, title: String) {
    let visit = with(|w| w.main.visit);
    let to_shoot = view.clone();
    let shoot = move |options: Value, cut: bool| {
        devtools(&to_shoot, "Page.captureScreenshot", &options, move |answer| {
            let Some(Value::String(picture)) = answer.map(|mut a| a["data"].take()) else {
                return keep_failed("No picture could be taken of this page.");
            };
            let decode = move || BASE64_STANDARD.decode(picture).map_err(|e| e.to_string());
            lock_away(visit, decode, title, "png", cut);
        });
    };
    if !whole {
        return shoot(json!({ "format": "png" }), false);
    }
    devtools(view, "Page.getLayoutMetrics", &json!({}), move |answer| {
        let size = |key: &str, side: &str| answer.as_ref().and_then(|a| a[key][side].as_f64()).unwrap_or(0.0);
        let (width, height) = (size("cssContentSize", "width"), size("cssContentSize", "height"));
        if width < 1.0 || height < 1.0 {
            return keep_failed("No picture could be taken of this page.");
        }
        // How many screen dots one unit of the page takes
        let dots = (size("contentSize", "width") / width).max(1.0);
        let most = (MAX_HEIGHT / dots).floor();
        let clip = json!({ "x": 0, "y": 0, "width": width, "height": height.min(most), "scale": 1 });
        shoot(json!({ "format": "png", "captureBeyondViewport": true, "clip": clip }), height > most);
    });
}

/// Straight from memory into the vault. Dropped if the vault was locked since.
fn lock_away(
    visit: Option<u32>,
    data: impl FnOnce() -> std::result::Result<Vec<u8>, String> + Send + 'static,
    title: String,
    ending: &'static str,
    cut: bool,
) {
    let Some(app) = with(|w| (Some(w.main.visit) == visit).then(|| w.app.clone())).flatten() else { return };
    std::thread::spawn(move || {
        let name = crate::vault::tidy_name(&title, ending);
        let result = data().and_then(|data| app.state::<App>().with(|v| v.add_data(&name, SAVED, &data)));
        on_main(&app, move || match result {
            Ok(entry) => tell(json!({ "type": "kept", "file": entry.id, "name": entry.name, "cut": cut })),
            Err(why) => keep_failed(&why),
        });
    });
}

// ---------- Closing ----------

fn close(id: u32) {
    if with(|w| w.active == Some(id)) == Some(true) {
        fill_screen(id, false);
    }
    let tab = with(|w| {
        for space in w.main.spaces.values_mut().chain(w.tor.spaces.values_mut()) {
            space.waiting.retain(|(waiting, _)| *waiting != id);
        }
        let tab = w.tabs.remove(&id);
        if tab.is_none() {
            w.unwanted.insert(id);
        }
        tab
    });
    if let Some(tab) = tab.flatten() {
        let _ = unsafe { tab.controller.Close() };
    }
    shut_tor_if_unused();
}

/// A handle, not a number, so it can never point at another program later.
fn browser_process(view: &ICoreWebView2) -> Option<isize> {
    let mut id = 0u32;
    unsafe {
        view.BrowserProcessId(&mut id).ok()?;
        OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_TERMINATE, false, id).ok().map(|h| h.0 as isize)
    }
}

/// After some sites the closed browser stays for seconds, with its folder.
/// Nothing in it is needed any more, so it gets a moment and is then ended.
fn end(process: isize) {
    let process = HANDLE(process as *mut _);
    unsafe {
        if WaitForSingleObject(process, 600) != WAIT_OBJECT_0 {
            let _ = TerminateProcess(process, 0);
        }
        let _ = CloseHandle(process);
    }
}

/// The browser lets go of its files a moment after it closed.
fn delete(folders: &[PathBuf]) {
    for _ in 0..60 {
        if folders.iter().all(|path| std::fs::remove_dir_all(path).is_ok() || !path.exists()) {
            return;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// Closes every tab and forgets everything. `quiet` also stops messages to our
/// page, for when the vault is locked.
pub fn shut(quiet: bool) {
    fill_screen(0, false);
    shut_tor(true);
    let Some((app, tabs, asks, downloads, ui, keepers)) = with(|w| {
        let visit = w.main.visit + 1;
        let main = std::mem::replace(&mut w.main, Engine { visit, ..Engine::default() });
        w.saving_soon = false;
        w.unwanted.clear();
        w.active = None;
        w.panels.clear();
        w.video = false;
        w.focus_in_page = false;
        if quiet {
            w.channel = None;
            w.logins.clear();
            w.settings.remember.clear();
            w.settings.accounts.clear();
        }
        let (tabs, asks) = (std::mem::take(&mut w.tabs), std::mem::take(&mut w.asks));
        (w.app.clone(), tabs, asks, std::mem::take(&mut w.downloads), w.ui, main.keepers())
    }) else {
        return;
    };
    let process = keepers.first().and_then(|(_, view)| browser_process(view));
    unsafe {
        downloads.values().for_each(Download::stop);
        fast::forget();
        for (args, deferral) in asks.values() {
            let _ = args.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY);
            let _ = deferral.Complete();
        }
        for tab in tabs.values() {
            let _ = tab.controller.Close();
        }
        for (controller, _) in keepers {
            let _ = controller.Close();
        }
        SetWindowRgn(ui, None, true);
    }
    drop(tabs);
    let folder = folder(&app);
    let used: Vec<PathBuf> = std::fs::read_dir(&folder).map(|i| i.flatten().map(|i| i.path()).collect()).unwrap_or_default();
    std::thread::spawn(move || {
        if let Some(process) = process {
            end(process);
        }
        // Only what exists now. A new visit may start before this is done.
        delete(&used);
    });
}

/// Closes the browser before the vault locks, and saves the newest logins while
/// that is still possible. Must not run on the main thread.
pub fn close_down(app: &AppHandle) {
    let (done, waiting) = std::sync::mpsc::channel();
    on_main(app, move || {
        fill_screen(0, false);
        let views = with(|w| {
            w.channel = None;
            w.active = None;
            w.panels.clear();
            w.tabs.values().map(|t| t.view.clone()).collect::<Vec<_>>()
        });
        arrange();
        for view in views.unwrap_or_default() {
            let _ = view.cast::<ICoreWebView2_8>().and_then(|v| unsafe { v.SetIsMuted(true) });
        }
        collect_logins(move |_| {
            let _ = done.send(());
        });
    });
    // A stuck browser must not keep the vault open
    let _ = waiting.recv_timeout(Duration::from_millis(700));
    on_main(app, || shut(true));
    write_logins(app);
}

/// Waits a little for the browser to let go of its files before the app ends.
pub fn wait_until_clean(app: &AppHandle) {
    clean(folder(app), None, 12);
}

/// True while the tab on screen plays something, or a download moves on. One
/// that got stuck does not count.
pub fn is_working() -> bool {
    let state = with(|w| {
        let moving = !w.downloads.is_empty() && w.download_news.is_some_and(|t| t.elapsed() < Duration::from_secs(60));
        let view = w.active.and_then(|id| w.tabs.get(&id)).map(|t| t.view.clone());
        (moving || w.video, view)
    });
    let Some((working, view)) = state else { return false };
    working
        || view
            .and_then(|v| v.cast::<ICoreWebView2_8>().ok())
            .is_some_and(|v| yes(|playing| unsafe { v.IsDocumentPlayingAudio(playing) }))
}

// ---------- Commands from our own page ----------

fn unlocked(app: &State<App>) -> std::result::Result<(), String> {
    if app.is_open() { Ok(()) } else { Err("The vault is locked.".into()) }
}

#[tauri::command(async)]
pub fn web_connect(app: State<App>, handle: AppHandle, channel: Channel<Value>, settings: Settings) -> std::result::Result<(), String> {
    let [main, others] = LOGIN_FILES.map(|name| app.with(|v| v.load_data(name)));
    let logins = main.and_then(|main| unpack_logins(main, others?).map_err(|_| "The saved logins are damaged.".to_string()));
    let problem = logins.as_ref().err().cloned();
    // What was kept for a site or account that is gone is left out
    let logins = merge_logins(&HashMap::new(), logins.unwrap_or_default(), &settings);
    let to_load = handle.clone();
    std::thread::spawn(move || {
        let shield = to_load.state::<Shield>();
        if !shield.is_ready() {
            shield.load();
        }
        on_main(&to_load, open_waiting);
        if shield.is_stale() && crate::test_port().is_none() {
            let _ = shield.update();
        }
    });
    let window = handle.get_webview_window("main").ok_or("No window.")?;
    window
        .with_webview(move |ours| {
            let mut ui = HWND::default();
            let _ = unsafe { ours.controller().ParentWindow(&mut ui) };
            let Some(Ok(window)) = handle.get_webview_window("main").map(|w| w.hwnd()) else { return };
            let known = with(|w| {
                w.channel = Some(channel.clone());
                w.settings = settings.clone();
                w.logins = logins.clone();
            });
            WEB.with(|web| {
                if known.is_some() {
                    return;
                }
                *web.borrow_mut() = Some(Web {
                    app: handle.clone(),
                    window,
                    ui,
                    channel: Some(channel),
                    settings,
                    main: Engine::default(),
                    tor: Engine::default(),
                    tor_program: None,
                    tor_port: None,
                    tor_run: 0,
                    logins,
                    saving_soon: false,
                    tabs: HashMap::new(),
                    unwanted: HashSet::new(),
                    active: None,
                    top: 0,
                    left: 0,
                    panels: vec![],
                    video: false,
                    was_fullscreen: false,
                    focus_in_page: false,
                    asks: HashMap::new(),
                    downloads: HashMap::new(),
                    download_news: None,
                    keeping: None,
                    next: 0,
                })
            });
            if let Some(why) = problem {
                tell(json!({ "type": "problem", "why": why }));
            }
            // Ready before the first tab asks for it
            if with(|w| w.main.env.is_none() && !w.main.starting) == Some(true) && start_browser(false).is_err() {
                browser_died();
            }
        })
        .map_err(|e| e.to_string())
}

#[tauri::command(async)]
pub fn web_settings(handle: AppHandle, settings: Settings) {
    on_main(&handle, move || {
        let reputation = settings.reputation;
        let logins_changed = with(|w| w.settings.remember != settings.remember || w.settings.accounts != settings.accounts) == Some(true);
        let parts = with(|w| {
            w.settings = settings;
            // A removed account takes its logins with it. Our page closed its tabs.
            let accounts = &w.settings.accounts;
            let gone = w.main.spaces.extract_if(|id, _| *id != MAIN && !accounts.iter().any(|a| a.id == *id));
            let gone: Vec<_> = gone.filter_map(|(_, s)| s.keeper).collect();
            // Tor tabs never ask Microsoft
            (w.tabs.values().filter(|t| !t.tor).map(|t| t.view.clone()).collect::<Vec<_>>(), gone)
        });
        let (views, gone) = parts.unwrap_or_default();
        for (controller, _) in gone {
            let _ = unsafe { controller.Close() };
        }
        for view in views {
            if let Ok(settings) = unsafe { view.Settings() }.and_then(|s| s.cast::<ICoreWebView2Settings8>()) {
                let _ = unsafe { settings.SetIsReputationCheckingRequired(reputation) };
            }
        }
        if logins_changed {
            save_logins();
        }
    });
}

#[tauri::command(async)]
pub fn web_open(app: State<App>, handle: AppHandle, id: u32, url: String, tor: bool, account: u32) -> std::result::Result<(), String> {
    unlocked(&app)?;
    if !is_web(&url) || id >= SITE_TABS {
        return Err("That address cannot be opened here.".into());
    }
    on_main(&handle, move || open(id, url, tor, if tor { MAIN } else { account }));
    Ok(())
}

/// Which tab shows, how much room the toolbar and sidebar take, and where panels lie on the page.
/// All sizes are real pixels.
#[tauri::command(async)]
pub fn web_show(handle: AppHandle, id: Option<u32>, top: i32, left: i32, panels: Vec<[i32; 4]>, focus: bool) {
    let to_focus = handle.clone();
    on_main(&handle, move || {
        // A hidden website must not keep the keyboard
        let take_back = with(|w| id.is_none() && w.focus_in_page) == Some(true);
        let controller = with(|w| {
            w.active = id;
            w.top = top;
            w.left = left;
            w.panels = panels;
            if id.is_none() {
                w.focus_in_page = false;
            }
            id.and_then(|id| w.tabs.get(&id)).map(|t| t.controller.clone())
        });
        arrange();
        if let Some(window) = to_focus.get_webview_window("main").filter(|_| take_back) {
            let _ = AsRef::<tauri::Webview>::as_ref(&window).set_focus();
        }
        if let Some(controller) = controller.flatten().filter(|_| focus) {
            let _ = unsafe { controller.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC) };
        }
    });
}

#[tauri::command(async)]
pub fn web_go(app: State<App>, handle: AppHandle, id: u32, to: String) -> std::result::Result<(), String> {
    unlocked(&app)?;
    on_main(&handle, move || {
        let Some(view) = view_of(id) else {
            // Still being made, so it should start at the newer address
            with(|w| {
                let spaces = w.main.spaces.values_mut().chain(w.tor.spaces.values_mut());
                if let Some(waiting) = spaces.flat_map(|s| &mut s.waiting).find(|t| t.0 == id && is_web(&to)) {
                    waiting.1 = to;
                }
            });
            return;
        };
        let _ = unsafe {
            match to.as_str() {
                "back" => view.GoBack(),
                "forward" => view.GoForward(),
                "reload" => view.Reload(),
                "stop" => view.Stop(),
                "print" => {
                    let nothing = ExecuteScriptCompletedHandler::create(Box::new(|_, _| Ok(())));
                    view.ExecuteScript(&HSTRING::from("setTimeout(print)"), &nothing)
                }
                "tools" => view.OpenDevToolsWindow(),
                "mute" => view.cast::<ICoreWebView2_8>().and_then(|v| v.SetIsMuted(!yes(|m| v.IsMuted(m)))),
                url if is_web(url) => view.Navigate(&HSTRING::from(url)),
                _ => Ok(()),
            }
        };
    });
    Ok(())
}

/// Saves the page on screen in the vault.
#[tauri::command(async)]
pub fn web_keep(app: State<App>, handle: AppHandle, id: u32, what: Keep, title: String) -> std::result::Result<(), String> {
    unlocked(&app)?;
    on_main(&handle, move || keep(id, what, title));
    Ok(())
}

#[tauri::command(async)]
pub fn web_close(handle: AppHandle, id: u32) {
    on_main(&handle, move || close(id));
}

#[tauri::command(async)]
pub fn web_answer(handle: AppHandle, request: u32, allow: bool) {
    on_main(&handle, move || {
        if let Some((args, deferral)) = with(|w| w.asks.remove(&request)).flatten() {
            let state = if allow { COREWEBVIEW2_PERMISSION_STATE_ALLOW } else { COREWEBVIEW2_PERMISSION_STATE_DENY };
            unsafe {
                let _ = args.SetState(state);
                let _ = deferral.Complete();
            }
        }
    });
}

#[tauri::command(async)]
pub fn web_cancel_download(handle: AppHandle, id: u32) {
    on_main(&handle, move || drop_download(id, "The download stopped."));
}

#[tauri::command(async)]
pub fn web_pause_download(handle: AppHandle, id: u32, pause: bool) {
    on_main(&handle, move || pause_download(id, pause));
}

/// Closes all tabs and forgets every trace, without locking the vault.
#[tauri::command(async)]
pub fn web_clear(handle: AppHandle) {
    on_main(&handle, || {
        collect_logins(|changed| {
            if let Some(app) = with(|w| w.app.clone()) {
                after_this(&app.clone(), move || {
                    shut(false);
                    tell(json!({ "type": "cleared" }));
                    if changed {
                        std::thread::spawn(move || write_logins(&app));
                    }
                });
            }
        });
    });
}

/// Forgets the Tor tabs and connects again over other computers.
#[tauri::command(async)]
pub fn web_forget_tor(handle: AppHandle) {
    on_main(&handle, || {
        shut_tor(true);
        tell(json!({ "type": "tor", "state": "forgotten" }));
    });
}

#[tauri::command(async)]
pub fn web_fullscreen(handle: AppHandle) {
    if let Some(window) = handle.get_webview_window("main") {
        let _ = window.set_fullscreen(!window.is_fullscreen().unwrap_or(false));
    }
}

/// Daily sites and browser settings, kept encrypted in the vault.
#[tauri::command(async)]
pub fn web_load(app: State<App>) -> std::result::Result<Option<String>, String> {
    app.with(|v| v.load_data("browser"))?
        .map(|data| String::from_utf8(data).map_err(|_| "The saved sites are damaged.".into()))
        .transpose()
}

#[tauri::command(async)]
pub fn web_save(app: State<App>, data: String) -> std::result::Result<(), String> {
    app.with(|v| v.save_data("browser", data.as_bytes()))
}

#[tauri::command(async)]
pub fn shield_updated(shield: State<Shield>) -> Option<u64> {
    shield.updated()?.duration_since(std::time::UNIX_EPOCH).ok().map(|d| d.as_millis() as u64)
}

#[tauri::command(async)]
pub fn shield_update(shield: State<Shield>) -> std::result::Result<(), String> {
    shield.update()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses() {
        assert_eq!(site("https://www.example.com:8080/a?b"), "example.com");
        assert_eq!(site("https://shop.example.com/"), "shop.example.com");
        assert_eq!(site("nonsense"), "");
        for bad in ["file:///C:/secret.txt", "FILE:///C:/", "edge://settings", "chrome://flags"] {
            assert!(!may_visit(bad) && !is_web(bad), "{bad}");
        }
        assert!(may_visit("https://a.com/") && may_visit("about:blank"));
    }

    #[test]
    fn logins_belong_to_one_owner() {
        assert_eq!(root(".shop.example.co.uk"), "example.co.uk");
        assert_eq!(root("www.Example.com"), "example.com");
        // Everyone gets their own name under github.io
        assert_ne!(root("one.github.io"), root("two.github.io"));
        assert_eq!(root("localhost"), "localhost");
        let cookies = ["example.com", ".example.com", "a.example.com", "notexample.com", "example.com.evil.net", "github.io"];
        let cookies = cookies.iter().map(|d| json!({ "domain": d })).collect();
        assert_eq!(remembered(cookies, &HashSet::from(["example.com".into()])).len(), 3);
    }

    #[test]
    fn accounts_keep_their_own_logins() {
        let settings = |accounts| -> Settings {
            serde_json::from_value(json!({ "shield": true, "off": [], "reputation": true, "remember": ["a.com"], "accounts": accounts })).unwrap()
        };
        let cookies = |who: &str| vec![json!({ "domain": "a.com", "value": who }), json!({ "domain": "b.com", "value": who })];
        let both = settings(json!([{ "id": 1, "all": true }, { "id": 2, "all": false, "remember": ["b.com"] }]));
        let found = HashMap::from([(MAIN, cookies("main")), (1, cookies("one")), (2, cookies("two")), (3, cookies("gone"))]);
        let kept = merge_logins(&HashMap::new(), found, &both);
        assert_eq!(kept.len(), 3);
        assert_eq!((&kept[&MAIN], &kept[&1]), (&cookies("main")[..1].to_vec(), &cookies("one")));
        assert_eq!(kept[&2], cookies("two")[1..]);
        // An account that was not opened this time loses nothing
        let later = merge_logins(&kept, HashMap::from([(1, vec![])]), &both);
        assert!(!later.contains_key(&1) && later[&2] == kept[&2]);
        // A removed one does
        assert!(!merge_logins(&kept, HashMap::new(), &settings(json!([]))).contains_key(&2));
        let [main, others] = pack_logins(&kept).unwrap();
        assert_eq!(serde_json::from_slice::<Vec<Value>>(&main).unwrap(), kept[&MAIN]);
        assert_eq!(unpack_logins(Some(main), Some(others)).unwrap(), kept);
        assert!(unpack_logins(None, None).unwrap().is_empty());
    }

    #[test]
    fn cookies_keep_their_meaning() {
        let host = to_set(&json!({ "name": "__Host-a", "value": "1", "domain": "a.com", "path": "/", "secure": true, "httpOnly": true, "expires": -1, "session": true, "size": 9 }));
        assert_eq!(host, json!({ "url": "https://a.com/", "name": "__Host-a", "value": "1", "path": "/", "secure": true, "httpOnly": true }));
        let wide = to_set(&json!({ "name": "b", "value": "2", "domain": ".a.com", "path": "/x", "secure": false, "expires": 1.9e9, "sameSite": "Lax" }));
        assert_eq!((&wide["domain"], &wide["url"], &wide["expires"]), (&json!(".a.com"), &json!("http://a.com/x"), &json!(1.9e9)));
    }

    #[test]
    fn keys() {
        let key = |k: VIRTUAL_KEY, c, s, a| shortcut(k.0 as u32, c, s, a);
        assert_eq!(key(VK_T, true, false, false).as_deref(), Some("new"));
        assert_eq!(key(VK_T, true, true, false).as_deref(), Some("reopen"));
        assert_eq!(key(VK_S, true, false, false).as_deref(), Some("save"));
        assert_eq!(key(VK_S, true, true, false).as_deref(), Some("picture"));
        assert_eq!(key(VK_3, true, false, false).as_deref(), Some("tab3"));
        // Typing, copying, and AltGr letters must reach the page
        for (k, c, a) in [(VK_T, false, false), (VK_C, true, false), (VK_E, true, true), (VK_0, true, false)] {
            assert_eq!(key(k, c, false, a), None);
        }
    }
}
