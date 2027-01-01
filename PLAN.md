# Hidden Room (working name)

A private room on a Windows desktop: private files, links to daily sites and a built-in browser, hidden until you open it.
Status, 30 December 2026: entrance and tech confirmed, all four steps (vault, entrance, browser, ad blocker) are built and tested with throwaway files. Keep using copies for now.

## What the user asked for
- A desktop app that keeps private files and links to the sites they use daily, "basically a hidden window".
- Files in the vault no longer show up in normal Windows folders.
- A built-in browser inside the vault.
- An ad blocker in that browser.
- No fake calculator: "too basic of a camouflage".

## Confirmed 30 December 2026
- **Entrance, the secret knock:** hold a key and draw a secret shape, over any app. The screen splits open like a curtain. A wrong shape does nothing. A hide key snaps it shut.
- The shape is only the door. A password unlocks the files. There must be a backup way in.
- Built with Tauri 2 (Rust + web page), like Planet Hunter.

## Vault
- Encrypt with a trusted, ready-made library. Never invent our own encryption.
- Adding a file: make the encrypted copy, check that it opens correctly, only then delete the original.
- "Take out" puts a file back in a normal folder.
- Vault files have random names. A recovery key exists, because a forgotten password means lost files.
- Test with copies only until it is proven safe. Losing a file is the one bug we cannot have.
- Photos, videos, PDFs and text open inside the app. Other types need a temporary normal copy, deleted afterwards.

### How it was built
- Encryption: the `age` library. The vault lives in `C:\Users\<you>\HiddenRoom`, outside OneDrive and AppData.
- No index file: each locked file carries its own encrypted name, so no list can be lost.
- The viewer decrypts in memory only. The window runs in private mode, so the browser part keeps nothing on disk.
- Files that cannot be shown inside (Word, HEIC photos, programs) must be taken out for now.
- Folders keep their subfolders, but empty folders are not kept.
- "Delete the originals" is off by default while we are testing.
- Start the app with `npm run app`, run the tests with `npm test`. Set `HIDDEN_ROOM_DIR` to use a throwaway vault.

### How backups work
- `vault/backup.rs`. A backup is a folder called "Hidden Room backup" with the same encrypted files, both key files, the daily sites, kept logins and the knock.
- Only new files are copied. Every file in the backup is opened to the last byte each time.
- A good copy in the backup is never replaced or deleted, not even when the vault's own copy is damaged or gone.
- It opens with the password and recovery key from the time of the backup.
- "Bring back lost files" compares the vault with the backup. Restoring the whole vault is only offered while there is none, on the first screen.
- Stopping in the middle is safe. The next backup goes on from there.
- The Files screen reminds when files are not backed up, or after 14 days. The app warns when the backup is on the same drive.

### How the automatic lock works
- `away.rs`. It locks after 5 minutes without mouse or keyboard in any app. The time can be changed, or switched off.
- It waits for a video or sound on screen, a download that moves on, and work on files.
- It locks at once when Windows is locked or goes to sleep. That stops a running backup.
- With a knock set, the room hides as well.

### How the entrance works
- Hold Ctrl and move the mouse in the shape, over any app, without clicking. Clicking cancels it. The room opens full screen at the password.
- Hide key: Ctrl+Space, Ctrl+Q or F9. It is only taken while the room is showing. Hiding also locks the vault, and so does the X.
- Forgot the shape: start the app again. It opens at the password.
- The app looks only at Ctrl and the mouse position. No keyboard hook, so it never sees other keys.
- The shape is stored unencrypted in `entrance.json`, because it is needed before the password. It protects nothing by itself.
- The knock works only while the app is running, so setting a knock also starts the app hidden with Windows. Each normal start checks that and repairs it. Windows lists the app by name under Startup apps.
- Someone who switches it off, on the knock screen or in Windows, is not overruled. Removing the knock switches it off too. It needs the installed app.

## Browser
- WebView2, separate from Chrome and Edge. Daily sites as tiles. Downloads go into the vault.
- Everything is forgotten when the vault locks, except logins of sites with "Stay logged in here" switched on, and logins of added accounts that stay logged in.
- Ad blocker: Brave's open-source Rust engine and public blocklists, with an on/off switch per site.

### How the browser works
- `web.rs` makes the tabs with WebView2 directly. Websites get no link to the app, the vault or files on the PC.
- The browser is one of the places in the sidebar, next to Files. It has its own tabs, which stay open when someone looks at the files. The sidebar shrinks to symbols there, so websites get the room.
- Our own page lies on top of the window with a hole cut into it where the website shows. Menus are drawn over the site.
- Tabs run in private mode in a folder that is deleted on every lock, hide and quit, and again at the next start in case the app was killed.
- Downloads are saved to that folder, locked into the vault's Downloads folder, checked, and then removed from the normal disk.
- Daily sites and browser settings are kept encrypted in `browser.age` in the vault. History is only kept in memory.
- Remembered logins: the cookies of those sites are kept encrypted in `logins.age`, saved after every page and once more before locking. Our own page never sees them. Sites that keep a login somewhere other than cookies (WhatsApp Web, Discord) still forget it.
- Accounts: a tab belongs to one account, shown by its colour. Each added account is a WebView2 profile of its own in private mode, so accounts share no cookies, storage or cache. A page never moves to another account; it is opened again in a new tab.
- An added account keeps all its cookies, or only those of chosen sites. They are in `accounts.age`. The main account stays in `logins.age`, which older versions can read. Removing an account deletes its cookies. Its number is never used again.
- An empty hidden page starts with the vault, so the first tab opens at once. It also reads and sets the cookies.
- Back is instant because of Chromium's BackForwardCache. That is not an official WebView2 setting, so an update may turn it off. Then Back loads the page again.
- After locking, the browser gets 0.6 seconds to end by itself and is then stopped, so its folder can be deleted.
- Tried for speed, no gain: looking up addresses early, a bigger cache (fixed at about 50 MB in private mode), switching off the checks for each request.
- Pages asking for notifications are refused silently. Camera, microphone, location and clipboard ask first.
- Microsoft SmartScreen (warns about dangerous sites) is on. It may send addresses to Microsoft, so there is a switch.

### How search engines work
- Normal tabs and Tor tabs each have their own default, picked in the browser settings. Both start with DuckDuckGo.
- Someone can add their own by pasting the address of a search for "test". The word is swapped for a marker, `%s`. Only https is allowed, or http for .onion sites.
- An .onion engine is only offered for Tor tabs. Removing an engine that is in use goes back to DuckDuckGo.

### How fast downloads work
- Files of 5 MB and more in normal tabs are fetched in up to 16 pieces at once by DivinePulse's engine (`fast.rs`, `vendor/divinepulse`, changes listed in its `CHANGES.md`). The browser's own download waits meanwhile. It goes on if the website does not give the file to the engine, and is cancelled once the engine has the first part.
- The browser keeps Tor tabs (the engine would go around Tor), small files, files without a known size, files that cannot be sent in parts, and programs while "Warn about dangerous sites" is on.
- The engine gets the cookies for that address, the browser's name and the page it came from. Cookies are not sent on to another site after a redirect.
- Pausing stops the connections and keeps the part that is there. A lost connection is tried again by itself for over a quarter of an hour, then the download is paused.
- Unfinished parts and the engine's notes lie unencrypted in the browser's folder, so they are deleted when the download ends and on every lock. A lock therefore ends unfinished downloads.
- The browser holds back programs its safety check does not know, and waits for a "keep or delete" answer that the app cannot give yet. The panel says so, and only Cancel is offered.
- Measured with a test server that allows 1.5 MB/s per connection: 60 MB in about 6 s, where one connection needs 40 s. Without such a limit there is little or no gain.

### How saving pages works
- Ctrl+S saves the page on screen as a PDF, Ctrl+Shift+S takes a picture of the whole page. The button in the toolbar also offers a picture of the visible part.
- The browser hands both over in memory, and they are locked from there. No normal copy touches the disk. The browser's own "Save as" is replaced by this.
- They go to the vault folder "Saved pages", named after the title and date. The PDF also has the date and title on each sheet.
- Pictures further down are asked for first, for at most 3 seconds. Whole-page pictures stop at 16,000 dots high, because higher ones come out broken.
- A PDF uses the site's print layout, so it can look different. A cookie pop-up that blocks scrolling also blocks the picture.

### How Tor tabs work
- `tor.rs` runs the official Tor program (`src-tauri/tor/tor.exe`, version 0.4.9.18 from the Tor Expert Bundle 16.0.4). The bundle's signature was checked against the Tor Browser Developers key EF6E 286D DA85 EA2A 4BA7 DE68 4E2C 6E87 9329 8290, and the bundle's SHA-256 is a604c095282582fb7a466a47c945715f0ea148cbe8bbfe71a070970c702dbbd9. The SHA-256 of `tor.exe` itself is 67a4e82af0ff88e04d0cda06d185ce9f140001f182d485295f6e0442925abf43.
- Tor tabs run in a second browser with its own folder, whose only way out is Tor. Names are looked up inside Tor too. If Tor stops, the tabs load nothing.
- Pop-ups, new windows, reopened tabs and sites saved from a Tor tab stay in Tor. Links to other apps are refused, because those would use the normal connection.
- An .onion address typed in a normal tab opens a Tor tab. A normal page linking to one only gets an offer.
- Switched off in Tor tabs: kept logins, location, video calls, Microsoft SmartScreen, suggestions in normal tabs. The time zone shows as UTC and the language as English. Searches use DuckDuckGo unless another engine is picked for Tor tabs.
- Closing the last Tor tab forgets them. "New Tor identity" also restarts Tor, for other computers along the way. Tor ends on every lock.
- Tor keeps a list of its computers in the app's own folder, for a faster start. It shows that Tor was used, not where to.
- Not the same as Tor Browser: sites can still recognise this browser by its screen, fonts and version. All Tor tabs share the same way through Tor.
- Tor does not update itself. Now and then, get the newest Expert Bundle, check its signature, replace `tor.exe` and build again.
- Networks that block Tor would need bridges, which are not included.

### How the ad blocker works
- `shield.rs` checks every request a page makes, hides ad boxes, and runs uBlock Origin's page scripts.
- Lists: EasyList, EasyPrivacy and four uBlock Origin lists. Copies come with the app and are updated after 4 days when the vault is opened.
- `popups.js` stops pop-ups inside the page. WebView2 lets requests through unchecked while it handles a new window, so blocking pop-ups any later would let ads in. A new window the user clicked for still has that short gap.
- `blocklists/make-resources.mjs` rebuilds `resources.json` from uBlock Origin's source.

### Licences, before ever sharing the app
- The uBlock Origin lists and scripts are GPLv3, EasyList and EasyPrivacy are GPLv3 or CC BY-SA 3.0, the engine is MPL 2.0. Tor's licences are next to `tor.exe`; this build of Tor is GPLv3. DivinePulse's download engine is MIT, its notice is installed with the app.
- Our own code is GPL-3.0-only, and the source is public. Anyone who gives the app to others must offer its source too, including that of `tor.exe`. See `THIRD-PARTY.md`.

### Installing
- `npm run build` makes an installer. The latest one is in `installer/`. It is not signed, so Windows may warn about it.

## Be honest about the limits
- Someone can still tell the app exists: Task Manager, installed apps, the vault's own files.
- Use a plain name, but never pretend to be part of Windows.
- Deleted originals may be recoverable. Copies in OneDrive, on a phone or in chats stay there. Windows may keep recent names and previews.
- A virus on the PC while the vault is open can see what is inside.
- The internet provider or Wi-Fi owner can still see which sites are visited in normal tabs. For Tor tabs they only see that Tor is used.
- Some sites, Google especially, may refuse logins. YouTube ads may get through.

## Build order
1. Vault: lock files, take them out safely, recovery key. **Built**, with folders and a viewer for photos, videos, sound, PDFs and text.
2. Entrance: the secret knock and the hide key. **Built.**
3. Browser with daily sites. **Built.**
4. Ad blocker. **Built.**
Then stop adding features and use it for a week. New ideas go on the list below.

## Not checked yet
- Backups to a real USB stick, and pulling it out halfway. Real sleep and Win+L: tested only by sending the app the same messages.
- Fast downloads from real websites. Only tested with our own test server.
- Google and other sign-ins, streaming with copy protection (Netflix), video calls, and long use with many tabs.
- Competitors: file vaults such as VeraCrypt and Folder Lock exist. No search done.

## Later list
- Asking whether to keep a program that the browser's safety check does not know
- Tor bridges, for networks that block Tor
- Logins that are not kept in cookies
