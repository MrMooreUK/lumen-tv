# Changelog

## Unreleased

### Added

- Voice search: a Mic key on the search keyboard hands the request to the TV's built-in speech screen and searches for what it hears. It shows only on TVs that have one, and the app asks for no microphone permission.

### Fixed

- Search ignores case, accents and punctuation, and finds words in any order, so "greys anatomy", "amelie" and "spiderman" now find Grey's Anatomy, Amélie and Spider-Man.
- Search no longer lists channels you hid, or channels in a group you hid, and programmes that have ended drop out of the results.
- The on-screen keyboard has a Clear key that empties the text.
- An HLS playlist used for a recording now fails clearly if it is over 10 MB, instead of being silently cut short.
- Recordings stop at 8 GB so a long high-bitrate stream cannot fill the TV's storage. Reaching that size ends the recording instead of reconnecting. The partial file is closed and can still be played, and the recordings list says why it stopped.
- Logins in a TV-refused error shown on the update screen are hidden, same as in the log.
- Logins in `/Live/...` (any case), `/live/USER/PASS` with nothing after, and `#password=` fragments are hidden in error text.
- Also hidden: logins with percent-encoded separators (`live%2FUSER%2FPASS`, `password%3D...`), `#/password=` fragments, `access_token=`, and `/live/USER` with no password after it.
- A failed built-in player open is written to the log once, not on every status poll.

## 2.3.2

- Aurora is now the default theme on new installs. Existing installations keep their saved theme.

## 2.3.1

- A new Lumen TV logo, wordmark, launcher icon and TV banner.
- An animated startup screen and refreshed branding in navigation, Settings and first-time setup.
- A redesigned phone page for adding playlists.

## 2.3

- Try Aurora in Settings → Appearance → Theme. Press Right to reach the last swatch. Your current theme stays selected until you change it.
- Aurora adds translucent panels, new icons, a floating sidebar and smoother remote focus transitions. Channels and films without artwork get colourful placeholders.
- The theme picker fits all 18 choices on a TV screen. Aurora keeps guide actions separate from programme descriptions.
- Films and shows can use Wikidata ratings when your provider has none. Turn this off in Settings → Player → Ratings from Wikidata.
- Notifications no longer cover your position in long lists, and guide text wraps at word boundaries.

## 2.2.2

### Watching

- Up next: near the end of an episode a card shows the next one with a countdown. Play now starts it straight away; Cancel keeps watching. After three episodes in a row without touching the remote it asks "Still watching?" instead. Turn the countdown off in Settings → Player → Auto-play next episode.
- Live channels whose stream stalls reconnect on their own after 12 seconds without a new picture.
- Fixed dropped frames on some Sky channels.
- Stream info stays on through channel changes until you turn it off from the menu.
- Recordings reconnect when the stream drops instead of stopping.

### Films and shows

- Ratings on posters and in film details, from your provider where it supplies them (no extra accounts or paid services).
- The categories list folds away while you browse posters, giving the posters more room.

### Look and feel

- Icons on buttons (Watch, Record, Favorite, Delete and more) and in menus.
- Scroll bars on long lists, and list items no longer run underneath them.
- On/off switches instead of checkboxes in Settings.
- Menus open with a short rise, screens fade between each other, and spinners and progress bars animate smoothly.
- Menus always stay on screen.

### Fixes

- Playlists starting with a byte-order mark load correctly.
- Playlists added as short links can now reach the provider's film and series details.
- Adding a playlist from your phone is more secure and handles malformed requests.

## 2.2.1

- Live TV previews start on the first press of OK and keep playing while you browse. Going full screen reuses the stream.
- The Android renderer acquires the latest decoded picture on each render. Stream info reports the rate at which the renderer acquires those pictures.
- Stream info shows decoding and rendering rates side by side, with distinct messages for buffering, decoder drops and a stalled picture.
- Playlist refreshes preserve the playing channel and any pending parental PIN prompt.
- New recordings use distinct files when their titles and start times match.
- Downloaded updates no longer stay on the TV. The APK is deleted once it is handed to the installer, and any update file left from an earlier version or an interrupted download is removed when the app starts.

## 2.2

### Watching

- Live preview: in Live TV, OK plays the channel in the small picture beside the list. OK again goes full screen on the same stream, without reconnecting.
- Back from a full-screen channel returns to the list with the channel still playing in the preview.
- Channel list over the video: press OK while watching a channel. Up / Down to browse with what's on now, Left / Right to jump a page, OK to switch.
- Subtitles: Hold OK → Subtitles. Your choice stays on for every channel. Text subtitles only for now.
- Picture size: Hold OK → Picture size (Fit, Fill, Stretch, 16:9, 4:3).

### Organising channels

- Make your own lists: Hold OK on a channel → Add to list… They show under Favorites.
- Put groups, lists and channels in Favorites or a list in your own order: Hold OK → Move, then Up / Down.
- Hide a whole group: Hold OK on the group → Hide group. Settings → General shows hidden groups and channels again.

## 2.1

### Smoother playback

- Fixed live channels dropping most of their frames (low frame rate and stutter) on some TVs. Every new picture is now taken from the decoder, so it never has to wait.
- New: Settings → Player → Match frame rate. The TV switches to the channel's own rate (often 50 Hz) while you watch, so motion is even. Off by default.
- Saving no longer pauses the picture for a moment while you watch films and shows.

### Faster start

- The app opens as soon as your channels are loaded. The TV guide carries on downloading in the background.
- The splash screen is shorter.

### Easier to use

- Pressing Back while watching asks you to press it again before it stops the stream.
- Settings start with General, then Playlists, then Appearance.
- Settings → General scrolls down to show the remote control buttons.
- Removed the "No TV channels are included" note from Settings.

## 2.0

Everything from 1.8 and 1.9 (never released on their own) plus a redesign for the sofa. Details are under 2.0, 1.9 and 1.8 below.

### Upgrade note

- Favourites, history, blocks, reminders and saved places move to a new channel key the first time 2.0 starts. Going back to 1.7 afterwards loses them.

### Highlights

- Stream info while watching (Hold OK → Stream info) and a connection test (Settings → Player).
- Live channels that drop reconnect by themselves, up to six tries.
- The TV guide and playlists keep their last good copy when an update fails.
- Update check at start-up, with release notes and Skip this version.
- A clearer look: Roboto type on a fixed scale, keycap hints, one focus style, a calmer guide and player banner.
- Damaged saves are recovered from the previous copy; posters use less memory.

### Design

- Roboto (Regular, Medium, Bold) is bundled, and every size snaps to one scale (13, 15, 17, 20, 26, 34, 44 pt). Nothing is smaller than 13 pt.
- Only the row the remote is on is filled. The current group or settings tab keeps just its bar while you are elsewhere, and the main button of a screen fills only when it has focus.
- Remote hints are drawn as keycaps everywhere (player, error cards, sound sync, speed test, Settings → General).
- TV guide: the time buttons read ‹ Earlier · Now · Later › · Next day ›, left to right. The now line runs under programme titles instead of through them; what is on now has a progress strip instead of a blue fill.
- Player banner: a taller, softer fade, larger channel and programme names, start and end times under the progress bar, and the clock in the top-right corner.
- Continue watching cards are larger, generated posters use calmer colours, and the bell in Up next appears only on a set reminder or the row you are on.
- Reset buttons in Settings → General need a second press.

### Added

- Stream info while watching: Hold OK → Stream info moves between Off, Compact and Detailed. Compact is one line in the top-right corner (quality, codec, bitrate, buffer). Detailed adds the audio format, a minute of bitrate, the buffer as a bar, dropped frames and whether the TV's hardware decoder is in use, with Smooth / Struggling / Buffering in words. It never takes focus, so Up / Down still change channel; Back turns it off. The setting is remembered.
- Settings → Player → Test connection: downloads from speed.cloudflare.com for 10 seconds, then checks how fast your TV provider answers. The result says what it means ("Good for HD: HD plays smoothly. 4K may pause to buffer.") and what to try. Nothing about you or your playlists is sent.

### Fixed

- The "1 of 14" place in a list no longer covers the first row's time; it sits above the list.
- Times inside guide cells are no smaller than the rest of the text.
- A TV guide that fails to download keeps its programmes from the last update instead of emptying the guide for those channels until the next successful update.
- A playlist that fails to update still has the guide named inside it (`url-tvg`) refreshed.

## 1.9 (included in 2.0)

### Upgrade note

- Favourites, history, blocks, reminders and saved places are moved to a new channel key the first time 1.9 starts (and when a backup is restored). Going back to 1.8 afterwards loses them.

### Added

- A live channel that drops is opened again after 1, 2, 4 and 8 seconds (six tries), with "Reconnecting to … (try 2 of 6)" on screen, before the error card appears. Films and catch-up are not retried.

### Fixed

- A playlist that fails to update keeps its channels from the last update, with a message, instead of vanishing until the next update.
- A playlist load replaced by a newer one (a playlist added from the phone, Restore, a setting changed mid-load) can no longer overwrite the newer result.
- Favourites, history and blocks survive a changed Xtream password or server address, and links whose token changes on every update.
- Playback keeps going under the Assistant / voice overlay, the quick settings panel and the install prompt. It still stops when the app leaves the screen, and closing a picture-in-picture window now stops it too.

### Changed

- Easier to read from the sofa: no text below 12.5 pt, lighter secondary text, player hints at 14 pt, and hints, notices and the clock kept inside the title-safe area that some TVs crop.
- Notices are larger (15 pt, up to three lines) and stay longer when they are long, so errors are read in full.
- Plainer wording: "Reminder set", "Recording stopped", "Recording cancelled".

## 1.8 (included in 2.0)

### Added

- The app checks for an update in the background when it starts, at most once a day (Settings → General → Check when Lumen TV starts). A newer version gets a pop-up with its size and Update now, Later and Skip this version. Focus starts on Later and OK is ignored for a moment, so a press meant for the screen behind cannot start an update. Settings → General shows the release notes under What's new.
- CI runs the tests and compiles the TV build for both ARM kinds on every pull request. `android/publish.sh` refuses to publish with uncommitted changes or failing tests, and uses this changelog for the release notes.

### Fixed

- Posters and logos no longer pile up in graphics memory while browsing a large library. Past 32 MB (TVs under 3 GB of memory) or 96 MB, the ones not seen for longest are let go and reloaded from the disk cache when needed.
- A damaged save file is no longer silently replaced by an empty one. The previous good copy (`state.json.prev`) is restored, the damaged file is kept as `state.json.bad-<time>`, and the app says so after it starts. A file that cannot be opened is left alone and nothing is saved over it.
- Saved settings from an older or newer version load instead of counting as damaged: missing fields take defaults.
- Saves are flushed to storage before they replace the old file.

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
