<p align="center"><img src="page/logo.svg" width="88" alt=""></p>
<h1 align="center">Hidden Room</h1>
<p align="center">A private, encrypted room on the Windows desktop, with its own browser.</p>

Hidden Room keeps private files in an encrypted vault and opens websites in a
browser that forgets what you did. It stays out of sight until you draw a secret
shape with the mouse.

> [!WARNING]
> This is a test version. No security expert has reviewed it. Only put **copies**
> of files in it, and keep the originals and a backup.

**[Download the latest test version](https://github.com/vansh6959/hidden-room/releases)**
for 64-bit Windows. It was only tried on one Windows 11 PC. The setup is not
signed, so Windows may show a warning.

## What it does

### Vault
- Encrypts files and folders, including their names.
- Opens photos, videos, sound, PDFs and text inside the app, without writing an
  unlocked copy to the disk.
- Checks every file after locking it. Originals are only deleted if you ask for it.
- Has a recovery key for when you forget the password.
- Makes encrypted backups and can bring back lost or damaged files.
- Locks itself when nobody is using the PC, and when Windows locks or sleeps.

### Secret knock
- Hold **Ctrl** and draw your shape over any app. The room opens and asks for the
  password. A wrong shape does nothing.
- A hide key, such as **Ctrl+Space**, makes it vanish and locks the vault.
- It can start hidden with Windows. It never reads what you type.

### Browser
- Blocks ads and trackers, with a switch for each site.
- Forgets tabs, history and logins when the vault locks. Logins you choose to keep
  are stored encrypted.
- Separate accounts, so one site can be open as two people.
- Tor tabs, which also open `.onion` sites. If Tor stops, they load nothing.
- Saves pages and downloads into the vault.

| Keys | |
|---|---|
| Ctrl+T, Ctrl+W, Ctrl+Shift+T | New tab, close tab, reopen tab |
| Ctrl+Shift+N | New Tor tab |
| Ctrl+Shift+M | Accounts |
| Ctrl+S, Ctrl+Shift+S | Save the page as a PDF, or as a picture |

## What it cannot do
- **It does not hide that it exists.** Task Manager, the list of installed apps and
  the vault's folder all show it. The password protects your files, not the shape.
- **It cannot open a vault without a key.** If you lose both the password and the
  recovery key, the files are gone.
- **It does not protect against a virus.** While the vault is open, a virus on the
  PC can see what is inside.
- **Deleted originals may be recoverable** from the disk.
- **Tor tabs are not as anonymous as [Tor Browser](https://www.torproject.org/).**
  Sites can still recognise this browser. If being identified could put you in
  danger, use Tor Browser.
- **It does not update itself**, and neither does the Tor program in it.
- Some sites may refuse logins, and some ads get through.

## Build it yourself
You need Windows, [Node.js](https://nodejs.org/), [Rust](https://rustup.rs/) and the
Microsoft C++ Build Tools. Building takes several GB of disk space.

```powershell
npm install
npm run app     # build and start it
npm test        # run the tests
npm run build   # make the setup
```

Set `HIDDEN_ROOM_DIR` to an empty folder to try it with a throwaway vault.

## How it is made
- [Tauri 2](https://tauri.app/): Rust, with a plain web page for the screens
- [age](https://github.com/str4d/rage) for all encryption
- WebView2, the browser engine that comes with Windows
- [Brave's ad-block engine](https://github.com/brave/adblock-rust) with lists from
  EasyList and uBlock Origin
- The official [Tor](https://www.torproject.org/) program
- The download engine of [DivinePulse](https://github.com/ParasWadkar/DivinePulse)

[PLAN.md](PLAN.md) explains how each part works, and why. Most of the code was
written with Claude Code, an AI coding tool.

## Licence
[GPL-3.0](LICENSE), without any warranty. Parts made by others are listed in
[THIRD-PARTY.md](THIRD-PARTY.md). Hidden Room is not made or endorsed by the Tor
Project.
