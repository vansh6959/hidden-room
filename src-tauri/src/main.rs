#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod away;
mod desktop;
mod entrance;
mod fast;
mod shield;
mod startup;
mod tor;
mod vault;
mod view;
mod web;

use desktop::Doorbell;
use entrance::{Entrance, Point};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Mutex, MutexGuard, TryLockError};
use std::time::Duration;
use tauri::ipc::{Channel, Response};
use tauri::{AppHandle, Manager, PhysicalPosition, State, WebviewWindow, WindowEvent};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};
use vault::backup::{self, BackedUp, Missing, Restored};
use vault::{Entry, Report, TakenOut, Vault};

pub struct App {
    dir: PathBuf,
    open: Mutex<Option<Vault>>,
    entrance: Mutex<Option<Entrance>>,
    shown: AtomicBool,
    /// Told when the page has painted its first screen after being hidden.
    painted: Mutex<Option<Sender<()>>>,
    /// Minutes without mouse and keyboard until the vault locks. 0 is never.
    away: AtomicU32,
    /// True while a video or sound from the vault plays.
    playing: AtomicBool,
    /// Tells a running backup to stop, because the vault should lock.
    stop: AtomicBool,
    /// Where the lost files are that the user was just asked about.
    lost: Mutex<Option<(PathBuf, Vec<Missing>)>>,
}

impl App {
    fn slot(&self) -> MutexGuard<'_, Option<Vault>> {
        self.open.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn entrance(&self) -> MutexGuard<'_, Option<Entrance>> {
        self.entrance.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Never waits, so browsing goes on while files are being added. A vault
    /// that is busy is an open one.
    fn is_open(&self) -> bool {
        match self.open.try_lock() {
            Ok(slot) => slot.is_some(),
            Err(TryLockError::Poisoned(slot)) => slot.into_inner().is_some(),
            Err(TryLockError::WouldBlock) => true,
        }
    }

    /// None while there is nothing to lock.
    fn away_minutes(&self) -> u32 {
        if self.is_open() { self.away.load(Ordering::SeqCst) } else { 0 }
    }

    /// Something that would be a pity to interrupt.
    fn is_working(&self) -> bool {
        self.playing.load(Ordering::SeqCst) || matches!(self.open.try_lock(), Err(TryLockError::WouldBlock))
    }

    /// Uses the freshly opened vault and its settings.
    fn opened(&self, slot: &mut Option<Vault>, vault: Vault) {
        let saved = vault.load_data(AWAY).ok().flatten().and_then(|d| String::from_utf8(d).ok()?.parse().ok());
        self.away.store(saved.filter(|m| away::CHOICES.contains(m)).unwrap_or(away::DEFAULT), Ordering::SeqCst);
        self.playing.store(false, Ordering::SeqCst);
        *slot = Some(vault);
    }

    /// Locks the vault and forgets what was read from it.
    fn close(&self) {
        *self.slot() = None;
        *self.lost.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    fn with<T>(&self, work: impl FnOnce(&Vault) -> Result<T, String>) -> Result<T, String> {
        work(self.slot().as_ref().ok_or("The vault is locked.")?)
    }
}

/// A file in the list, with how the viewer should show it.
#[derive(serde::Serialize)]
struct Row {
    #[serde(flatten)]
    entry: Entry,
    kind: Option<&'static str>,
}

#[derive(serde::Serialize)]
struct Rows {
    files: Vec<Row>,
    damaged: Vec<String>,
}

#[derive(serde::Serialize)]
struct FolderOut {
    path: PathBuf,
    report: Report,
}

/// The name under which the vault keeps the minutes.
const AWAY: &str = "away";

type Progress = Channel<(usize, usize)>;

#[tauri::command(async)]
fn vault_exists(app: State<App>) -> Result<bool, String> {
    vault::exists(&app.dir)
}

#[tauri::command(async)]
fn create_vault(app: State<App>, password: String) -> Result<String, String> {
    let mut slot = app.slot();
    let (vault, recovery) = vault::create(&app.dir, &password)?;
    app.opened(&mut slot, vault);
    Ok(recovery)
}

#[tauri::command(async)]
fn unlock(app: State<App>, password: String) -> Result<(), String> {
    let mut slot = app.slot();
    // Always checks the password, even if a hidden vault is still finishing up
    *slot = None;
    let vault = vault::unlock(&app.dir, &password)?;
    app.opened(&mut slot, vault);
    Ok(())
}

#[tauri::command(async)]
fn recover(app: State<App>, recovery: String, password: String) -> Result<(), String> {
    let mut slot = app.slot();
    *slot = None;
    let vault = vault::recover(&app.dir, &recovery, &password)?;
    app.opened(&mut slot, vault);
    Ok(())
}

#[tauri::command(async)]
fn lock(app: State<App>, handle: AppHandle) {
    app.stop.store(true, Ordering::SeqCst);
    web::close_down(&handle);
    app.close();
}

#[tauri::command(async)]
fn new_recovery_key(app: State<App>) -> Result<String, String> {
    app.with(|v| v.renew_recovery_key())
}

#[tauri::command(async)]
fn list_files(app: State<App>) -> Result<Rows, String> {
    let listing = app.with(|v| v.list())?;
    let row = |entry: Entry| Row { kind: view::kind(&entry.name).map(|k| k.0), entry };
    Ok(Rows { files: listing.files.into_iter().map(row).collect(), damaged: listing.damaged })
}

/// The page never names files on disk itself. Only the Windows picker does.
#[tauri::command(async)]
fn add(
    app: State<App>,
    window: WebviewWindow,
    folders: bool,
    into: String,
    remove_original: bool,
    progress: Progress,
) -> Result<Option<Report>, String> {
    let picker = window.dialog().file().set_parent(&window).set_title("Add to the vault");
    let picked = if folders { picker.blocking_pick_folders() } else { picker.blocking_pick_files() };
    let Some(picked) = picked else {
        return Ok(None);
    };
    let paths: Result<Vec<_>, _> = picked.into_iter().map(|p| p.into_path()).collect();
    let paths = paths.map_err(|e| e.to_string())?;
    app.with(|v| {
        v.add_all(&paths, &into, remove_original, &|n, all| {
            let _ = progress.send((n, all));
        })
    })
    .map(Some)
}

#[tauri::command(async)]
fn take_out_folder(
    app: State<App>,
    window: WebviewWindow,
    folder: String,
    progress: Progress,
) -> Result<Option<FolderOut>, String> {
    let picker = window.dialog().file().set_parent(&window).set_title("Take out to this folder");
    let Some(target) = picker.blocking_pick_folder() else {
        return Ok(None);
    };
    let target = target.into_path().map_err(|e| e.to_string())?;
    let (path, report) = app.with(|v| {
        v.take_out_folder(&folder, &target, &|n, all| {
            let _ = progress.send((n, all));
        })
    })?;
    Ok(Some(FolderOut { path, report }))
}

#[tauri::command(async)]
fn read_text(app: State<App>, id: String) -> Result<Response, String> {
    let (entry, contents) = app.with(|v| v.view(&id))?;
    view::text(&entry, contents).map(Response::new)
}

#[tauri::command(async)]
fn take_out(app: State<App>, window: WebviewWindow, id: String) -> Result<Option<TakenOut>, String> {
    let picker = window.dialog().file().set_parent(&window).set_title("Take out to this folder");
    let Some(folder) = picker.blocking_pick_folder() else {
        return Ok(None);
    };
    let folder = folder.into_path().map_err(|e| e.to_string())?;
    app.with(|v| v.take_out(&id, &folder)).map(Some)
}

// ---------- Safety ----------

#[derive(serde::Serialize)]
struct Safety {
    away: u32,
    choices: [u32; 6],
    /// When and where the last full backup was made.
    backup: Option<LastBackup>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct LastBackup {
    time: u64,
    place: PathBuf,
    /// True if that drive is plugged in now.
    #[serde(default)]
    here: bool,
}

fn last_backup(vault: &Vault) -> Option<LastBackup> {
    let mut last: LastBackup = serde_json::from_slice(&vault.load_data(backup::RECORD).ok()??).ok()?;
    last.here = last.place.is_dir() && vault.backup_place(&last.place).is_ok_and(|p| p == last.place);
    Some(last)
}

#[tauri::command(async)]
fn safety_info(app: State<App>) -> Result<Safety, String> {
    let backup = app.with(|v| Ok(last_backup(v)))?;
    Ok(Safety { away: app.away.load(Ordering::SeqCst), choices: away::CHOICES, backup })
}

#[tauri::command(async)]
fn set_away(app: State<App>, minutes: u32) -> Result<(), String> {
    if !away::CHOICES.contains(&minutes) {
        return Err("Unknown time.".into());
    }
    app.with(|v| v.save_data(AWAY, minutes.to_string().as_bytes()))?;
    app.away.store(minutes, Ordering::SeqCst);
    Ok(())
}

#[tauri::command(async)]
fn set_playing(app: State<App>, on: bool) {
    app.playing.store(on, Ordering::SeqCst);
}

fn pick_folder(window: &WebviewWindow, title: &str) -> Result<Option<PathBuf>, String> {
    if let Some(file) = test_setting("HIDDEN_ROOM_TEST_PICK") {
        return Ok(std::fs::read_to_string(file).ok().map(PathBuf::from));
    }
    let picker = window.dialog().file().set_parent(window).set_title(title);
    picker.blocking_pick_folder().map(|f| f.into_path().map_err(|e| e.to_string())).transpose()
}

/// Where the last backup is, or what the user picks.
fn backup_folder(app: &App, window: &WebviewWindow, pick: bool) -> Result<Option<PathBuf>, String> {
    if !pick {
        if let Some(last) = app.with(|v| Ok(last_backup(v)))?.filter(|l| l.here) {
            return Ok(Some(last.place));
        }
    }
    pick_folder(window, "Choose a USB stick, another drive or a cloud folder")
}

#[tauri::command(async)]
fn back_up(app: State<App>, window: WebviewWindow, pick: bool, progress: Progress) -> Result<Option<BackedUp>, String> {
    let Some(chosen) = backup_folder(&app, &window, pick)? else { return Ok(None) };
    app.with(|v| {
        app.stop.store(false, Ordering::SeqCst);
        v.back_up(&v.backup_place(&chosen)?, &app.stop, &|n, all| {
            let _ = progress.send((n, all));
        })
    })
    .map(Some)
}

/// Looks for files that only the backup still has. Nothing is changed yet.
#[tauri::command(async)]
fn find_lost(app: State<App>, window: WebviewWindow, progress: Progress) -> Result<Option<Vec<Missing>>, String> {
    let Some(chosen) = backup_folder(&app, &window, false)? else { return Ok(None) };
    let (place, files) = app.with(|v| {
        app.stop.store(false, Ordering::SeqCst);
        let place = v.backup_place(&chosen)?;
        let files = v.missing(&place, &app.stop, &|n, all| {
            let _ = progress.send((n, all));
        })?;
        Ok((place, files))
    })?;
    *app.lost.lock().unwrap_or_else(|e| e.into_inner()) = Some((place, files.clone()));
    Ok(Some(files))
}

#[tauri::command(async)]
fn bring_back(app: State<App>, progress: Progress) -> Result<Report, String> {
    let lost = app.lost.lock().unwrap_or_else(|e| e.into_inner()).take();
    let (place, files) = lost.ok_or("Look for lost files first.")?;
    app.with(|v| {
        app.stop.store(false, Ordering::SeqCst);
        v.bring_back(&place, &files, &app.stop, &|n, all| {
            let _ = progress.send((n, all));
        })
    })
}

/// Only works while there is no vault, so it can never replace one.
#[tauri::command(async)]
fn restore_vault(app: State<App>, handle: AppHandle, window: WebviewWindow, progress: Progress) -> Result<Option<Restored>, String> {
    let Some(chosen) = pick_folder(&window, "Choose the folder with the backup")? else { return Ok(None) };
    app.stop.store(false, Ordering::SeqCst);
    let restored = backup::restore(&app.dir, &chosen, &app.stop, &|n, all| {
        let _ = progress.send((n, all));
    })?;
    // The knock comes back too. If its key is taken, the X still hides.
    let entrance = Entrance::load(&app.dir);
    let _ = listen_for_hide_key(&handle, entrance.as_ref());
    *app.entrance() = entrance;
    Ok(Some(restored))
}

/// Locks an open vault by itself. With a knock the whole room hides.
fn lock_room(handle: &AppHandle, why: &str) {
    let app = handle.state::<App>();
    if !app.is_open() {
        return;
    }
    if app.entrance().is_some() {
        return hide_room(handle);
    }
    app.stop.store(true, Ordering::SeqCst);
    if let Some(window) = handle.get_webview_window("main") {
        if let Ok(main) = window.hwnd() {
            desktop::close_dialogs(main);
        }
        let _ = window.eval(format!("snapShut({})", serde_json::json!(why)));
    }
    let handle = handle.clone();
    std::thread::spawn(move || {
        web::close_down(&handle);
        handle.state::<App>().close();
    });
}

// ---------- Entrance ----------

#[derive(serde::Serialize)]
struct EntranceInfo {
    hide_key: Option<String>,
    hide_keys: [&'static str; 3],
    repeats: usize,
    /// None if this copy of the app cannot start with Windows.
    startup: Option<bool>,
}

#[tauri::command(async)]
fn entrance_info(app: State<App>) -> EntranceInfo {
    EntranceInfo {
        hide_key: app.entrance().as_ref().map(|e| e.hide_key.clone()),
        hide_keys: entrance::HIDE_KEYS,
        repeats: entrance::REPEATS,
        startup: startup::is_possible().then(startup::is_on),
    }
}

/// Starts the app with Windows, hidden. That needs a knock, or nobody could
/// tell that it is running.
#[tauri::command(async)]
fn set_startup(app: State<App>, on: bool) -> Result<(), String> {
    if !app.is_open() {
        return Err("The vault is locked.".into());
    }
    if on && (app.entrance().is_none() || !startup::is_possible()) {
        return Err("Set a knock in the installed app first.".into());
    }
    startup::set(on)?;
    let mut entrance = app.entrance();
    if let Some(entrance) = entrance.as_mut() {
        entrance.no_startup = !on;
        entrance.save(&app.dir)?;
    }
    Ok(())
}

/// Checks the drawings so far, and saves the knock once there are enough.
#[tauri::command(async)]
fn draw_knock(app: State<App>, handle: AppHandle, drawings: Vec<Vec<Point>>, hide_key: String) -> Result<bool, String> {
    app.with(|_| Ok(()))?;
    entrance::check(&drawings)?;
    if drawings.len() < entrance::REPEATS {
        return Ok(false);
    }
    let mut new = Entrance::new(&drawings, &hide_key)?;
    new.no_startup = app.entrance().as_ref().is_some_and(|old| old.no_startup);
    let keep_on = !new.no_startup;
    use_entrance(&handle, Some(new))?;
    if keep_on {
        startup::keep_on();
    }
    Ok(true)
}

#[tauri::command(async)]
fn set_hide_key(app: State<App>, handle: AppHandle, hide_key: String) -> Result<(), String> {
    app.with(|_| Ok(()))?;
    let mut entrance = app.entrance().clone().ok_or("There is no knock yet.")?;
    entrance.set_hide_key(&hide_key)?;
    use_entrance(&handle, Some(entrance))
}

#[tauri::command(async)]
fn remove_knock(app: State<App>, handle: AppHandle) -> Result<(), String> {
    app.with(|_| Ok(()))?;
    if startup::is_possible() {
        startup::set(false)?;
    }
    use_entrance(&handle, None)
}

/// Switches to another knock and hide key, or to none. If the key is taken or
/// saving fails, the old ones stay.
fn use_entrance(handle: &AppHandle, new: Option<Entrance>) -> Result<(), String> {
    let app = handle.state::<App>();
    listen_for_hide_key(handle, new.as_ref())
        .and_then(|_| match &new {
            Some(entrance) => entrance.save(&app.dir),
            None => Entrance::remove(&app.dir),
        })
        .inspect_err(|_| {
            let _ = listen_for_hide_key(handle, app.entrance().clone().as_ref());
        })?;
    *app.entrance() = new;
    Ok(())
}

/// The hide key is only taken while the window is showing, so it keeps its
/// normal job in other apps the rest of the time.
fn listen_for_hide_key(handle: &AppHandle, entrance: Option<&Entrance>) -> Result<(), String> {
    let keys = handle.global_shortcut();
    let _ = keys.unregister_all();
    let Some(entrance) = entrance else {
        return Ok(());
    };
    keys.on_shortcut(entrance.hide_key.as_str(), |handle, _, event| {
        if event.state == ShortcutState::Pressed {
            hide_room(handle);
        }
    })
    .map_err(|_| format!("Another app already uses {}. Pick a different hide key.", entrance.hide_key))
}

#[tauri::command(async)]
fn hide(handle: AppHandle) {
    hide_room(&handle);
}

#[tauri::command(async)]
fn quit(handle: AppHandle) {
    leave(&handle);
}

/// Ends the app once the browser's folder is gone. Never call this on the main
/// thread, because the browser needs that one to close.
fn leave(handle: &AppHandle) {
    handle.state::<App>().stop.store(true, Ordering::SeqCst);
    if let Some(window) = handle.get_webview_window("main") {
        let _ = window.hide();
    }
    web::close_down(handle);
    web::wait_until_clean(handle);
    handle.exit(0);
}

/// Takes the keyboard from a website to our own page.
#[tauri::command(async)]
fn focus_page(webview: tauri::Webview) {
    let _ = webview.set_focus();
}

#[tauri::command(async)]
fn painted(app: State<App>) {
    if let Some(waiting) = app.painted.lock().unwrap_or_else(|e| e.into_inner()).take() {
        let _ = waiting.send(());
    }
}

/// Hides first and tidies up after. Without a knock it does nothing, because
/// there would be no quick way back.
fn hide_room(handle: &AppHandle) {
    let app = handle.state::<App>();
    let Some(window) = handle.get_webview_window("main") else { return };
    if app.entrance().is_none() || !app.shown.swap(false, Ordering::SeqCst) {
        return;
    }
    app.stop.store(true, Ordering::SeqCst);
    let _ = window.hide();
    if let Ok(main) = window.hwnd() {
        desktop::close_dialogs(main);
    }
    // Takes everything private off our own page. The websites close below.
    let _ = window.eval("snapShut()");
    let _ = handle.global_shortcut().unregister_all();
    // Waits for a copy that is still being made, so it gets its own thread
    let handle = handle.clone();
    std::thread::spawn(move || {
        web::close_down(&handle);
        handle.state::<App>().close();
    });
}

/// Asks the page to paint its first screen and to say when that is done.
fn repaint(window: &WebviewWindow) -> Receiver<()> {
    let (done, waiting) = channel();
    let app = window.state::<App>();
    *app.painted.lock().unwrap_or_else(|e| e.into_inner()) = Some(done);
    let _ = window.eval("reopened()");
    waiting
}

fn bring_forward(window: &WebviewWindow) {
    let _ = window.unminimize();
    let _ = window.show();
    let _ = window.set_focus();
}

fn show_room(handle: &AppHandle, with_curtain: bool) {
    let app = handle.state::<App>();
    let Some(window) = handle.get_webview_window("main") else { return };
    if app.shown.swap(true, Ordering::SeqCst) {
        // Already open, but maybe behind another app
        return bring_forward(&window);
    }
    if with_curtain {
        let painted = repaint(&window);
        desktop::part_curtain(
            |corner| {
                if let Some((x, y)) = corner {
                    let _ = window.set_position(PhysicalPosition::new(x, y));
                }
                let _ = window.set_fullscreen(true);
                bring_forward(&window);
            },
            painted,
        );
    } else {
        let _ = window.set_fullscreen(false);
        let _ = window.center();
        let _ = repaint(&window).recv_timeout(Duration::from_millis(300));
        bring_forward(&window);
    }
    let entrance = app.entrance().clone();
    if let Err(problem) = listen_for_hide_key(handle, entrance.as_ref()) {
        let _ = window.eval(format!("say({}, true)", serde_json::json!(problem)));
    }
}

/// Where the browser parts keep their files. Tests use a folder of their own.
fn data_folder(handle: &AppHandle) -> PathBuf {
    match std::env::var_os("HIDDEN_ROOM_TEST_DATA") {
        Some(folder) if cfg!(debug_assertions) => PathBuf::from(folder),
        _ => handle.path().app_local_data_dir().unwrap_or_else(|_| std::env::temp_dir().join("hidden-room")),
    }
}

/// Lets tests look inside the pages. Never possible in the finished app.
fn test_port() -> Option<u16> {
    if !cfg!(debug_assertions) {
        return None;
    }
    std::env::var("HIDDEN_ROOM_TEST_PORT").ok()?.parse().ok()
}

/// A switch that only tests can use.
fn test_setting(name: &str) -> Option<PathBuf> {
    test_port().and(std::env::var_os(name)).map(PathBuf::from)
}

fn open_window(app: &tauri::App, visible: bool) -> tauri::Result<()> {
    let config = app.config().app.windows.first().expect("the window settings are missing");
    let mut window = tauri::WebviewWindowBuilder::from_config(app, config)?.visible(visible);
    if let Some(port) = test_port() {
        let arguments = config.additional_browser_args.clone().unwrap_or_default();
        window = window
            .additional_browser_args(&format!("{arguments} --remote-debugging-port={port}"))
            .data_directory(data_folder(app.handle()).join("own"));
        if std::env::var_os("HIDDEN_ROOM_TEST_AWAY").is_some() {
            // Out of sight, so tests do not disturb whoever uses the PC
            window = window.position(-6000.0, 0.0).focused(false);
        }
    }
    window.build()?;
    Ok(())
}

fn main() {
    // HIDDEN_ROOM_DIR lets tests use a throwaway vault. The real one is outside
    // AppData, so clean-up tools and uninstallers leave it alone.
    let dir = match std::env::var_os("HIDDEN_ROOM_DIR") {
        Some(dir) => PathBuf::from(dir),
        None => std::env::home_dir().expect("Windows gave no home folder").join("HiddenRoom"),
    };
    // Windows starts the app hidden. Without a knock nobody could open it then.
    let hidden = std::env::args().any(|a| a == startup::HIDDEN);
    if hidden && Entrance::load(&dir).is_none() {
        return;
    }
    // Starting the app again is the way in if the shape is forgotten
    let Some(bell) = Doorbell::install(&dir, !hidden).expect("the app could not start") else {
        return;
    };

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .on_window_event(|window, event| {
            match event {
                // With a knock set, the X hides. Without one it quits.
                WindowEvent::CloseRequested { api, .. } => {
                    api.prevent_close();
                    let handle = window.app_handle().clone();
                    if handle.state::<App>().entrance().is_some() {
                        hide_room(&handle);
                    } else {
                        std::thread::spawn(move || leave(&handle));
                    }
                }
                WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => web::resized(),
                WindowEvent::Focused(true) => web::window_focused(),
                _ => {}
            }
        })
        // Photos, videos and PDFs reach the page through here, straight from
        // memory. Only our own window may ask, never a website.
        .register_asynchronous_uri_scheme_protocol("vault", |ctx, request, responder| {
            let app = ctx.app_handle().clone();
            let allowed = ctx.webview_label() == "main";
            tauri::async_runtime::spawn_blocking(move || {
                let id = request.uri().path().trim_start_matches('/');
                let file = match allowed {
                    true => app.state::<App>().with(|v| v.view(id)),
                    false => Err("Not allowed.".into()),
                };
                let range = request.headers().get("range").and_then(|r| r.to_str().ok());
                responder.respond(view::respond(file, range));
            });
        })
        .setup(move |app| {
            let entrance = Entrance::load(&dir);
            app.manage(App {
                dir,
                open: Mutex::new(None),
                entrance: Mutex::new(entrance.clone()),
                shown: AtomicBool::new(!hidden),
                painted: Mutex::new(None),
                away: AtomicU32::new(away::DEFAULT),
                playing: AtomicBool::new(false),
                stop: AtomicBool::new(false),
                lost: Mutex::new(None),
            });
            let handle = app.handle().clone();
            app.manage(shield::Shield::new(shield::folder(&data_folder(&handle))));
            web::clean_leftovers(&handle);
            open_window(app, !hidden)?;
            if let Some(Ok(window)) = handle.get_webview_window("main").map(|w| w.hwnd()) {
                away::watch(&handle, window);
            }
            if !hidden {
                // If the key is taken, the Hide button and the X still work
                let _ = listen_for_hide_key(&handle, entrance.as_ref());
                if entrance.as_ref().is_some_and(|e| !e.no_startup) {
                    startup::keep_on();
                }
            }
            std::thread::spawn(move || {
                let app = handle.state::<App>();
                desktop::watch(
                    bell,
                    || show_room(&handle, false),
                    |drawing| {
                        let opens = app.entrance().as_ref().is_some_and(|e| e.opens_with(drawing));
                        if opens {
                            show_room(&handle, true);
                        }
                    },
                )
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            vault_exists, create_vault, unlock, recover, lock, new_recovery_key,
            list_files, add, take_out, take_out_folder, read_text,
            safety_info, set_away, set_playing, back_up, find_lost, bring_back, restore_vault,
            entrance_info, set_startup, draw_knock, set_hide_key, remove_knock, hide, quit, painted, focus_page,
            web::web_connect, web::web_settings, web::web_open, web::web_show, web::web_go,
            web::web_close, web::web_keep, web::web_answer, web::web_cancel_download, web::web_pause_download, web::web_clear, web::web_forget_tor,
            web::web_fullscreen, web::web_load, web::web_save, web::shield_updated, web::shield_update
        ])
        .run(tauri::generate_context!())
        .expect("the app could not start");
}
