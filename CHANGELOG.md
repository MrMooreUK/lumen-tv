# Changelog

## 1.7

### Upgrade note

- Xtream logins are now percent-encoded when the playlist and guide links are built (#1). A password that was saved already encoded to work around the old bug (for example `p%26x` for `p&x`) must be entered again as plain text in Settings > Playlists, or it is encoded twice and the login fails.

### Added

- Each stream remembers its own sound sync. Left and Right nudge it by 50 ms while Sound sync is open, and Down clears that stream. Settings → Player still sets the default.
- Episode titles and descriptions load from the provider when the playlist line is only "Episode 2".
- A film or a show opens with one Play button, plus From start when a place is saved. Back leaves the page. My list, Watch later and Mark watched stay on Hold OK.
- Remote digit keys type a channel number on Live TV and while watching live TV; it tunes after a short pause, on OK, or at the fourth digit (#6).
- The empty Live TV list says why it is empty: loading, playlist failed (with the reason), or no live channels (#4).
- Playlists over 256 MB and guides over 512 MB (after unpacking) are refused or cut off with a message instead of filling memory. Provider API replies (Xtream series list, Stalker channels) may be up to 64 MB, up from the library default of 10 MB.

### Fixed

- Xtream passwords with `&`, `#`, `+` or a space no longer break the playlist and guide links (#1).
- A bare `&` or a bad closing tag in a guide no longer drops every programme after it (#2).
- Playlist, guide and recording downloads time out when the server goes silent (#3).
- Guide times with an offset like `+01:00` keep their minutes, and odd text after the offset can no longer crash a guide load.
- Typing 10 or more digits at once on the remote can no longer overflow the channel number, and a half-typed number is dropped when a menu, keyboard or PIN pad opens.
- Logins are hidden in error messages, in the recordings list's failure text, and in the video and Android log lines (`user:pass@`, `username=`, `password=`, `token=`, `mac=` and `/live/USER/PASS/` links).

### Changed

- Screens share one set of corners, spacing and empty states. The guide control that moves a day is labelled Next day.
- Movies and TV Shows share their list between frames instead of copying it (#5).
