# DivinePulse's download engine, trimmed for Hidden Room

From https://github.com/ParasWadkar/DivinePulse, version 0.8.4, commit
60f91c398e5fc8e4676a17d59ddd0658aa5c54e5. MIT licence, see LICENSE.

Only `idm-core` and `idm-net` are here. Changes are marked "Hidden Room" in the
code:

- Removed: FTP, SFTP, video streams, HTTP/3, checksum files, saved passwords and
  power settings, with their tests and tools.
- Encryption of connections is done by Windows instead of rustls.
- Cookies are not sent on when a download is redirected to another site.
- `only_in_parts` gives up when a server cannot send a file in parts.
- Connection shapes are only remembered when `learn_topology` is on.
- `edges::forget` clears the remembered addresses.
