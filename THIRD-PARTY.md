# Parts made by others

Hidden Room's own code is Copyright (C) 2026-2027 vansh6959, licensed under the
GNU General Public License version 3 only (GPL-3.0-only). It comes without any
warranty. See `LICENSE`.

These files belong to their authors and keep their own licences.

| Part | Where | Licence | Source |
|---|---|---|---|
| Tor 0.4.9.18, from the Tor Expert Bundle 16.0.4, unchanged | `src-tauri/tor/` | GPL-3.0 for this build, other notices next to it | https://gitlab.torproject.org/tpo/core/tor and https://dist.torproject.org/ |
| EasyList and EasyPrivacy | `src-tauri/blocklists/` | GPL-3.0 or CC BY-SA 3.0 | https://easylist.to/ |
| uBlock Origin filter lists | `src-tauri/blocklists/ublock-*.txt` | GPL-3.0 | https://github.com/uBlockOrigin/uAssets |
| uBlock Origin page scripts | `src-tauri/blocklists/resources.json` | GPL-3.0 | https://github.com/gorhill/uBlock |
| DivinePulse download engine, trimmed | `src-tauri/vendor/divinepulse/` | MIT, see `LICENSE` and `CHANGES.md` there | https://github.com/ParasWadkar/DivinePulse |

The text of the GPL is in `LICENSE`. Libraries fetched while
building are listed in `src-tauri/Cargo.toml` and `package.json`.

Hidden Room is not made or endorsed by the Tor Project or any of the projects
above.
