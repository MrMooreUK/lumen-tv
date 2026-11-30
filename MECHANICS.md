# Mechanics sheet

What the original IPTV player (Android TV app, package version 3.9.0) does, and the numbers this rebuild uses.
Every value below names where it was read. Values marked **estimated** were looked for and not found.

## Where the evidence comes from (decompiled)

* **Main program = DEX bytecode, not native code.** The APK was decompiled with JADX (engine installed via
  Craft Anything) into Java. Class names are obfuscated; each source is cited as
  `jadx class (original obfuscated name) method`.
* The app's core (`classes0.dex.dat`: playlist parser, EPG parser, guide grid, the prefs class
  `ar.tvplayer.core.data.prefs.ᵢᵢ` that holds the defaults) is **encrypted** by a commercial protector and
  cannot be decompiled. Settings screens, the PIN dialog, the guide appearance tables and the
  Xtream guide rule live in the readable `classes2/3.dex` and were read in full.
* **Native code** (`libffmpegJNI.so`, ARM64) was opened with core_target_open and read with
  native_function_pseudocode: `Java_…FfmpegAudioDecoder_ffmpegDecode` @ **0x29e6c** (ev_e8db2cb1) and
  `…_ffmpegInitialize` @ **0x29d8c** (ev_02855248); JNI name list ev_8c147de3. These are only the
  ExoPlayer ffmpeg *audio* decoder, with no app rules. This app hands playback to a player app on the TV
  (Just Player, MX Player or VLC), which carry their own decoders, so nothing from them is reimplemented.

## TV guide appearance — `p056.C2310.m5150` (`ʽʾ.ʻᴵ.ʻ()`), one table per font size level

Used through `theme::GUIDE_LOOK` (guide grid, groups list, info strip in `screens.rs`).

| Field (dp/sp) | Small | Medium | Large | Very large |
|---|---|---|---|---|
| group text | 15 | 16 | 18 | 20 |
| group row height | 34 | 36 | 40 | 44 |
| channel row height | 34 | **41** | 50 | 64 |
| channel name text | 13 | 14 | 16 | 18 |
| program title text (info strip) | 15 | 16 | 18 | 20 |
| program text (grid cell) | 13 | 15 | 17 | 20 |
| program description text | 12 | 13 | 14 | 16 |
| program icons | 14 | 14 | 16 | 17 |
| time-line height | 28 | 28 | 30 | 33 |
| time-line text | 14 | 14 | 16 | 16 |
| logo width × height | 41×27 | 47×31 | 51×34 | 54×36 |

The Medium column matches the static layout `res/2egdl6ep.xml` (41 dp row, 47×31 logo, 14 sp name): two
independent sources agree. Overall UI scale = level's channel text / 14 (`theme::font_scale`).

Info panel (`p056.C2355.m5240`, `ʽʾ.ʾˎ.ʻ()`): channel text 14/15/17/19, title 17/18/20/22,
description 13/14/16/18 sp → `INFO_*_TEXT`, used by the TV detail panel.

Other guide geometry: channel column 270 dp (dimen 0x7f070057), number text 24 sp / min width 30 dp
(layout `2egdl6ep.xml`), divider 1 dp (dimen 0x7f070099). **Width of 30 minutes = 230 dp, estimated** (the
grid's time scale is in the encrypted code).

## Channel list row — `p087.C3342` (row binder `mo5740`, lines 420-520)

Built from the same TvGuideAppearance: channel name text = channel text (`f8332`), programme title =
program title text (`f8333`), times / next = description text (`f8335`), status icon = program icons
(`f8336`), **logo = guide logo × 1.1** (`f8339 * 1.1d`, `f8340 * 1.1d`, rounded). Medium → 52 × 34 dp.
Used for the TV screen channel rows (`screens.rs`).

## Artwork (logos, posters, programme pictures)

* Logo loader `p051.C2210.m5010` (`ʽʽ.ʻʾ`): no logo → show the placeholder drawable directly; with a logo →
  Glide request with the placeholder shown while loading. Placeholder = `p056.C2310.C2311` /
  `C2310.m5151`: drawable 0x7f080124 (TV icon) **tinted 872415231 = 0x33FFFFFF** (white at 20 %).
  Rebuilt in `widgets::logo`. No channels are built in: everything comes from the person's own playlist.
* View fades `p051.C2210.m5000` (fade in) / `m5002` (fade out): **default 150 ms**. Used for a logo
  arriving (`art::FADE_LOGO_S`).
* Movie / show detail picture `p089.C3385.m5770`: picture = first image field, falling back to the second if
  absent (`str == null ? str2`), with the second as Glide fallback; two image views **cross-fade 500 ms**
  when it loads or fails (`m5757` → `m5000/m5002(view, 500L)`) → `art::FADE_DETAIL_S`.
* Link sources: playlist `tvg-logo` (channels, movies, shows), guide `<channel><icon src>` when the playlist
  has none, guide `<programme><icon src>` for the info strip picture (**estimated**: the M3U/EPG parsers
  are encrypted).
* Additions: up to 8 downloads at once, newest request first, pictures shrunk to 560 px and cached
  on disk (not in the original's readable code).

## Font size — `p072.SharedPreferencesOnSharedPreferenceChangeListenerC2831`

Four levels: Small, Medium, Large, Very large (strings 0x7f120256/55/54, 0x7f12035b). Default Medium
(**estimated**; the default lives in the encrypted prefs class).

## Parental control — PIN dialog `p056.C2345` (`ʽʾ.ˉˉ`)

* `m5231`: the PIN is checked automatically once **4 digits** are typed (`length() == 4`).
* `m5233`: if no PIN is stored, any entry passes; otherwise compare, and on mismatch call `m5234`.
* `m5234`: wrong tries are counted; after **5** (`i2 < 5`) the dialog locks for **60 000 ms**
  (`currentTimeMillis() + 60000`), with the countdown shown in seconds (`/1000`).
* Rule after unlocking, `p056.C2302.m5147` (`ʽʾ.ʻˋ.ˎ`), setting "Don't require PIN after unlocking":
  0 = always ask; 1 and 2 = no PIN while the unlock time is set (1 clears it when a non-blocked channel
  plays, 2 keeps it until the app restarts); 3/4/5/6 = no PIN for **10 min / 30 min / 1 h / 2 h** after
  unlocking (`now − unlockTime > limit` → ask again). Rebuilt in `App::pin_required`. Default mode 2
  (**estimated**).

## Option lists (settings pickers, read from the code that builds each list)

| Setting | Choices | Source |
|---|---|---|
| Channels sorting | By order in playlist, By name, By watch time | `p056.C2302.m5139` |
| Past days to keep EPG | 1 … 21 | `p084.C3210` (`ʾˈ.ˆ`) |
| EPG update interval, h | Manually, 2, 4, 8, 16, 24, 48, 72 | `p084.C3240` (`ʾˆ.ᵎ`) |
| Recent channel count | 0, 5, 10, 15, 20 | `p072.C2849` (`ʽᐧ.ˋ`) |
| Remind before start, min | 0, 1, 2, 3, 4, 5, 10, 15, 20, 30 | `p077.C3038` (ReminderTimeOffsetFragment) |
| Reminder popup timeout, s | None, 5, 10, 15, 20, 30, 60 | `p077.C3037` |
| Record before / after, min | 0, 1, 2, 3, 4, 5, 10, 15, 20, 30 | `p077.C3028` |
| Panels timeout, s (info banner over video) | 1 … 10, 15, 20, 25, 30 — built as `listOf(1..10)` + `[15, 20, 25, 30]`; title string 0x7f1202a1 | `p072.C2862` (`ʽᵔ.ﾞﾞ`) |
| Catch-up type (per playlist) | None, Auto, Xtream Codes, Flussonic | `p081.C3112` (`ʾʽ.ˋ`) |
| Don't require PIN after unlocking | the 7 modes above | `p056.C2302.m5147` |

Defaults chosen (all **estimated**, since the prefs class is encrypted): past days 1, interval 24 h, recent 10,
remind 2 min, popup None, record offsets 0/0, sort by playlist order, panels timeout 5 s (Settings → Player;
the getter `ᵢᵢ.ʾ.ʻʽ()` and key `ʻˎ.ٴ` sit in the DexProtector-encrypted `ar.tvplayer.core.data.prefs`).

## Playlists and guide links

* Xtream Codes playlist: `server/get.php?username=U&password=P&type=m3u_plus&output=ts`.
* **Guide link rule** `p079.C3048` (`ʾˋ.ʻ`) case 7, lines 389-403: if the playlist link contains
  `get.php?`, cut it at `&type=` and replace `get.php?` with `xmltv.php?`; that address is the guide.
  It applies to any M3U link of that form too (`store::xtream_epg_from_playlist`, unit-tested).
* Catch-up type: Auto = use each channel's `catchup*` attributes; None = off; Xtream Codes = provider
  timeshift path `server/timeshift/U/P/<minutes>/<YYYY-MM-DD:HH-MM>/<id>.ts`; Flussonic = archive path
  `…/index-<start>-<duration>.m3u8` or `…/timeshift_abs-<start>.ts`. The picker is decompiled; the URL
  formats are the public conventions of those servers (**estimated**, because the builder code is encrypted).
* M3U attributes read: `tvg-id`, `tvg-name`, `tvg-logo`, `tvg-chno`, `group-title`, `catchup`,
  `catchup-days`, `catchup-source`, `#EXTGRP`, `#EXTVLCOPT:http-user-agent`, header `url-tvg`/`x-tvg-url`
  (**estimated**: the parser is encrypted; these are the standard IPTV attributes). VOD: `/movie/` → Movies,
  `/series/` → Shows.
* Catch-up is offered only within the channel's catch-up days (`catchup-days`, 1 if absent, **estimated**).

## EPG

* XMLTV only (string "XMLTV format is only supported."). Gzip accepted. EPG time offset h:min in 30-minute
  steps (**estimated** step).
* Channel → guide matching: `tvg-id`, then `tvg-name`, then channel name (**estimated**, encrypted).
* Auto update when the chosen update interval has passed since the last load (meaning of the option list).

## Themes — colour table

Each theme = background, background dark, background light, accent, accent 30 %, accent 60 %, accent light, 90 % dark.

| Theme | bg | dark | light | accent | accent light |
|---|---|---|---|---|---|
| Amber | #58491d | #3a3113 | #756226 | #ffc107 | #ffe082 |
| Black | #000000 | #000000 | #000000 | #000000 (accent replaced by #9e9e9e, **estimated**) | — |
| Blue | #1f415c | #142b3d | #29577b | #2196f3 | #90caf9 |
| Blue grey | #2b383e | #1c2529 | #394a53 | #607d8b | #b0bec5 |
| Brown | #3f312c | #2a211d | #54413b | #795548 | #bcaaa4 |
| Cyan | #174247 | #0f2c2f | #1f585f | #00bcd4 | #80deea |
| Dark grey | #292929 | #161616 | #393939 | #757575 **estimated** | #bdbdbd **estimated** |
| Green | #194c1b | #103312 | #216624 | #4caf50 | #a5d6a7 |
| Grey | #474747 | #2f2f2f | #5e5e5e | #9e9e9e | #eeeeee |
| Indigo | #1f295f | #151b3f | #2a377f | #3f51b5 | #9fa8da |
| Lime | #575c1f | #3a3d14 | #747b29 | #cddc39 | #e6ee9c |
| Orange | #553e1c | #392912 | #725325 | #ff9800 | #ffcc80 |
| Pink | #642138 | #431625 | #862d4a | #e91e63 | #f48fb1 |
| Purple | #4e1d57 | #34133a | #692674 | #9c27b0 | #ce93d8 |
| Red | #6b2523 | #471817 | #8f312f | #f44336 | #ef9a9a |
| Teal | #12403a **est.** | #0c2b27 **est.** | #185550 **est.** | #009688 | #80cbc4 |
| Yellow | #5c5520 **est.** | #3d3915 **est.** | #7a722a **est.** | #ffeb3b **est.** | #fff59d **est.** |

Default theme: Blue (**estimated**). Accent 30 % = alpha 0x30, 60 % = alpha 0x60, panel scrim = dark at alpha 0x90.

## Player

* Playback speeds 0.25x, 0.5x, 0.75x, Normal, 1.25x, 1.5x, 2x (array 0x7f030000).
* **Built-in player (default).** The original plays inside the app on ExoPlayer: it ships
  `libffmpegJNI.so`, ExoPlayer's FFmpeg audio extension (`ffmpegDecode` 0x29e6c, `ffmpegInitialize` 0x29d8c).
  Lumen TV does the same with AndroidX Media3 ExoPlayer 1.5.1 (open source; `android/java/.../VideoPlayer.java`,
  fetched and checksum-pinned by `android/fetch-libs.py`, shrunk by R8). It plays live MPEG-TS over HTTP,
  HLS (TS and fMP4), DASH, SmoothStreaming, RTSP, UDP/RTP multicast, and MP4 / MKV / WebM on the TV's hardware
  video decoders (software video decoders are skipped). Frames go into a SurfaceTexture that `src/video.rs`
  draws full screen inside the UI with one shader (no frame copies, no second window), so the banner, menus
  and PIN prompt draw over live video. A new frame is latched only when the decoder has one.
  * Original's engine (decompiled): ExoPlayer 2 (`com.google.android.exoplayer2`, 380 classes). Its builder
    `p137/C4081.C4083` makes the load control `p137/C4133` with `new C4850(true, 65536)` (64 KB allocator) and
    `(minBufferMs 50000, maxBufferMs 50000, bufferForPlaybackMs 2500, bufferForPlaybackAfterRebufferMs 5000)`,
    and no other code replaces it. Live speed correction `C4130(0.97, 1.03, 1000 ms, …, 20 ms, 500 ms, 0.999)`
    = library defaults. HTTP source `upstream/C1121` builder: connect 8000 ms, read 8000 ms.
  * Lumen TV keeps the 64 KB allocator. Films still wait 2.5 s, then hold 30–50 s
    (`VideoPlayer.isFilm`: Xtream `/movie/` and `/series/` addresses, local files, .mp4/.mkv/.avi/.mov).
    Live channels start after 2 s (a 1 s start stalled on the first network hiccup) and hold 15–30 s.
    Time is preferred over the byte cap, so a high-bitrate channel is not left with a sliver of buffer.
    Connect timeout is 10 s, read timeout 20 s. A raw live stream that runs thin plays at 0.96× to refill
    without stopping; HLS and DASH sit 12 s behind the live edge and drift between 0.97× and 1.04× instead.
    A stall under half a second does not show the spinner.
  * Adaptive streams (HLS, DASH, SmoothStreaming) open on the highest rendition the screen and the
    hardware decoder can show. The first bandwidth guess is 25 Mb/s, kept and updated across channel
    changes; the picture steps up in about 4 s and steps down only when the buffer runs thin. There
    is no SD or bitrate cap. The screen's current mode is the resolution cap, so a 1080p mode does
    not decode a 4K rung it cannot display. Surround sound stays eligible when the television reports
    a stereo mixer. The shader samples the frame at high precision so a 1080p or 4K picture is not softened.
  * Sound decoders: the original ships `libffmpegJNI.so`, ExoPlayer's FFmpeg extension, loaded by the renderer
    factory `p137/C4138` ("Loaded FfmpegAudioRenderer"). Its decoders (`.dynstr`): aac, ac3, dca (DTS), eac3, mlp,
    mp3, truehd. `ffmpegInitialize` (0x29e6c) finds the decoder by name (logs "Codec not found." otherwise) and
    builds a context; `decodePacket` (0x2a248) sends a packet, receives every frame and converts each with
    swresample to the output layout / rate / sample format (errors: "Output buffer size (%d) too small…",
    "Expected no samples remaining after resampling…"). Lumen TV bundles the same open-source extension
    (Jellyfin's Media3 build, arm64 + armv7) with extension mode ON: the TV's chips decode first, FFmpeg takes
    over when a chip can't (so AC3 / E-AC3 / DTS channels have sound on every TV).
  * Live TS from IPTV panels: non-IDR keyframes allowed and access units detected so channels start mid-stream.
  * An address that is not plainly HLS but fails as a file is retried once as HLS. A live stream that falls
    behind its window jumps back to the live edge instead of failing.
  * Remote: channels from the TV list zap with Up / Down (wrapping, through the list they were opened from;
    blocked channels still ask for the PIN), OK shows the banner (5 s), hold OK = channel options. Films,
    episodes, catch-up and recordings: OK or Play/Pause pauses, Left / Right jump 10 s. Back closes.
  * Errors show a card with the reason (offline, refused login / too many devices, removed channel, provider
    busy, picture format the TV can't decode) and offer try again, other channels, or another player app.
  * Home button stops playback (no sound in the background); coming back restarts the same stream.
* Settings → Player can instead hand streams to a player app (Just Player, MX Player, VLC, or ask every time), like
  the original's "Use external player". The app is opened directly and told the stream type
  (`player::mime_for`) so it can pick its decoder without probing first.
* Recording copies the stream to a file: direct streams byte for byte; HLS (`.m3u8`, most IPTV services) by
  following the playlist, taking the best quality and joining its pieces (byte ranges and fMP4 init pieces
  included). Stop is immediate. A recording still running when the app closed carries on when it next opens.
  Record on a channel that is already recording stops it. Encrypted HLS can't be recorded.

## Changes (the person asked for faster/better)

* Everything loads on background threads, with playlists and guides fetched in parallel; lists and the guide draw
  only visible rows; schedules use binary search to find "now".

## Remote control (Google TV / Android TV) — see `src/nav.rs`
| Rule | Value | Source |
|---|---|---|
| OK keys | keycodes 23 (DPAD_CENTER), 66 (ENTER) | `C2210.m5011` |
| D-pad keys | keycodes 19–22 | `C2210.m5012` |
| OK fires on key **release** (so holding it can open options) | `getAction() == 1` | `C2210.m5019` |
| Hold OK → options menu (favourite, record, remind, block, catch-up…) | 500 ms, or the first key repeat | Android long-press default; `ViewOnKeyListenerC2341` |
| Hold Back → leave the app | 500 ms | `AbstractActivityC2281.onKeyLongPress` (keycode 4) |
| Held Up/Down keep moving through lists | key repeat | `AbstractC2928.m5554` |
| Back on the menu rail: first goes to Live TV, then "Press Back again to exit" within 2.5 s | 2.5 s | estimated |
| PIN entry | on-screen 3×4 number pad; checks at 4 digits | `C2345.m5231` |
| Text entry | on-screen keyboard (with `http://`, `https://`, `.m3u` keys) | new for TV |

Zones: rail → groups → channels → buttons → up next (TV); category chips ↔ grid (guide); categories → continue
watching → posters → details (movies/shows); search box → channels ↔ programmes; settings list → settings page
(Up/Down step through items in order). On a 960×540-point TV screen the TV and Movies screens show two columns at a time.

Polish rules (new): Settings / Library pages never wrap from the last item back to the first (or the reverse); Up
from the first item goes to the tabs; when the focused item is deleted, focus lands on the next one. Pickers open the
options pop-up with the current value ticked. The keyboard's Done moves on to the next field. A playlist's Delete
needs a second OK within 5 s. The colour palette is one stop (Left / Right change it live). PINs take digits only.
Reminders pop up as a Watch now / Dismiss choice the remote can answer. Toasts appear top-right (never over the
buttons being pressed) and slide in / fade out.

Smooth movement (new): each screen fades in over **220 ms** (ease-out cubic, 14 px rise); the focus ring glides to
its next item (exponential follow, rate **26 /s**, snaps if the jump is over 700 px); toasts slide in over 220 ms
and fade out over 250 ms.

## Repeated entries (new) — `loader::dedupe`
Messy playlists list the same thing many times. Each is shown once: the same stream link (in any playlist); a live
channel with the same name in the same group; a movie or episode with the same title. The first copy is kept and
takes any logo, guide id or catch-up the others had. Live channels without their own number are then numbered
1, 2, 3… with no gaps.

## Phone link (new) — `src/phone.rs`
Settings → Playlists shows a QR code. The TV serves a small form on the home network (ports 8090–8099, random
6-character code in the link, answers only private-network addresses). The phone sends name / M3U link or Xtream
server + login / EPG link; the playlist is added and loaded straight away.
