# Feature-to-test map

Each major user-facing feature on `main`, where it lives, and the test files that cover it.
Verified against `main` at `5b9b76a334cb09526030c06335525d634fbedd8b`.

Lumen TV is a Rust app (egui). The TV app is `src/lib.rs` (`android_main`), packaged by
`android/build-apk.sh`. Screens are named by `Screen` in `src/app.rs`. There is no separate
test folder: every test is an inline `#[cfg(test)]` module in the `src/*.rs` file listed.
`None` means no test file covers that feature.

Coverage notes:

- `main_screens_draw_at_tv_size_with_a_loaded_playlist` in `src/app.rs` draws all seven main
  screens (TV, Guide, Movies, Shows, Search, Library, Settings) at 960x540 and checks each
  heading. It is a smoke test only: it does not check behaviour on the screen.
- "Partial" means the logic behind the feature is tested, but the screen or remote flow is not.

## Main screens

| Feature | Screen / entry files | Test files |
|---|---|---|
| Splash and start-up load | Splash overlay, `src/app.rs` (`splash_phase`, `paint_splash`); background loading `src/loader.rs` | `src/app.rs`, `src/loader.rs` |
| Live TV channel list, preview and empty states | Screen `Tv` ("Live TV"), `App::tv`, `detail`, `welcome` in `src/screens.rs` | `src/app.rs` (preview, Back from full screen, refresh), `src/screens.rs` (`empty_list_says_why`) |
| TV guide (XMLTV) | Screen `Guide` ("TV Guide"), `App::guide`, `guide_info` in `src/screens.rs`; parser `src/xmltv.rs` | `src/xmltv.rs`, `src/screens.rs` (`guide_time_labels_follow_the_remote`), `src/model.rs` (`a_failed_guide_keeps_the_old_programmes`), `src/app.rs` (smoke) |
| Movies | Screen `Movies`, `App::vod` in `src/screens.rs` | `src/screens.rs` (`vod_titles_group_episodes_and_filter`), `src/xtream.rs`, `src/app.rs` (smoke) |
| TV shows, seasons and episodes | Screen `Shows` ("TV Shows"), `series_page` in `src/screens.rs` | `src/screens.rs`, `src/model.rs` (episode titles), `src/xtream.rs`, `src/app.rs` (`next_episode_follows_season_order`, smoke) |
| Film and show details, ratings, artwork | `vod_detail` in `src/screens.rs`; `src/xtream.rs`, `src/wikidata.rs`, `src/art.rs` | `src/app.rs` (`film_details_and_poster_rating_fit_above_the_buttons`), `src/screens.rs`, `src/xtream.rs`, `src/wikidata.rs`, `src/art.rs` |
| Search | Screen `Search`, `App::search` in `src/screens.rs`; matching and results in `src/search.rs` | `src/search.rs` (case, accents, punctuation, word order, hidden channels and groups, ended programmes), `src/app.rs` (guide update, smoke) |
| Voice search (Mic key on the search keyboard; text cleaning is unit-tested, not yet verified on an Android TV) | `osk_rows_for`, `voice_*` in `src/nav.rs`, `src/overlays.rs`; `src/platform.rs`; `android/java/tv/lumen/player/MainActivity.java` | `src/search.rs` (`sanitise_voice_query`, voice result into search, stale results), `src/nav.rs` (Mic key layout) |
| Favourites, custom lists, moving and hiding groups and channels | Groups column on `Tv` and `Guide`, `Cat` in `src/app.rs`; Hold OK menu in `src/overlays.rs` | `src/nav.rs` (`moving_a_group_reorders_and_hiding_drops_it_and_its_channels`, `lists_keep_their_order_and_channels_move_inside_them`), `src/app.rs` (hidden channels skipped when zapping) |

## Library

Screen `Recordings` ("Library"), `App::library` in `src/pages.rs`.

| Feature | Tab / entry files | Test files |
|---|---|---|
| Continue watching (resume progress) | "Continue" tab, `continue_list`; progress in `src/store.rs`, `src/player_ui.rs` | `src/store.rs` (`progress_keeps_the_middle_of_a_film`), `src/app.rs` (smoke) |
| Recordings list and playback | "Recordings" tab, `recordings_list`; recorder in `src/player.rs` | `src/pages.rs` (`a_failed_recording_with_video_can_still_be_played`), `src/player.rs`, `src/app.rs` (`starting_a_new_recording_does_not_append_to_a_finished_one`, `a_size_cap_stop_is_visible_even_when_the_file_has_video`) |
| Reminders | "Reminders" tab, `reminders_list`; `App::remind` in `src/app.rs` | None |
| My list | "My list" tab, `my_list` | None |
| Watch later | "Later" tab, `watch_later` | None |
| Catch-up / watch from start | Hold OK menu, `src/m3u.rs` catch-up links | `src/m3u.rs` (`catchup_links`) only |

## Playback

Built-in player: `src/player_ui.rs` (screen and remote keys), `src/video.rs` (engine bridge),
`android/java/tv/lumen/player/VideoPlayer.java` (Media3 ExoPlayer).

| Feature | Screen / entry files | Test files |
|---|---|---|
| Built-in player, live preview, full screen and Back | `player_screen` in `src/player_ui.rs` | `src/app.rs` (preview surface, Back from full screen) |
| Channel zapping (Up / Down) | `zap` in `src/player_ui.rs` | `src/app.rs` (`zapping_filters_hidden_channels_from_the_cached_order_and_fallback`) |
| Channel list over the video | `channel_overlay` in `src/player_ui.rs` | None |
| Pause, seek, audio and subtitle tracks, picture size | `player_btn` in `src/player_ui.rs`, `src/video.rs` | None |
| Up next and auto-play next episode | `up_next_frame` in `src/player_ui.rs` | `src/app.rs` (`next_episode_follows_season_order`, picks the next episode only) |
| Multi-view (2 or 4 pictures) | `paint_panes` in `src/player_ui.rs` | None |
| Picture-in-picture | Hold OK menu (`MenuAct::Pip`), `enter_pip` in `src/video.rs` | None |
| Sound sync | Hold OK menu, `src/app.rs`, `src/store.rs` | `src/store.rs` (saved sync, nudge limit, sync label) |
| Stream info (Off, Compact, Detailed) | `src/stream_info.rs` | `src/stream_info.rs` |
| Sleep timer | Hold OK menu, `sleep_check` in `src/app.rs` | None |
| External player app (Just Player, MX Player, VLC) | `src/player.rs`, `src/platform.rs` | `src/player.rs` (`stream_types`, MIME type only) |
| Stalker / Ministra portal stream links | `src/stalker.rs` | `src/stalker.rs`; `src/app.rs` (`closing_playback_discards_an_inflight_portal_result`) |
| Hiding provider logins in errors and logs | `src/redact.rs` | `src/redact.rs` |

## Remote control

| Feature | Entry files | Test files |
|---|---|---|
| Channel number keys | `NumEntry` in `src/nav.rs` | `src/nav.rs` |
| Leaving the app (double Back, double tap) | `exit_step` in `src/nav.rs` | `src/nav.rs` |
| Hold OK options menu | `menu_overlay` in `src/overlays.rs` | None |
| On-screen keyboard | `osk_overlay` in `src/overlays.rs`, keys in `osk_rows` in `src/nav.rs` | `src/nav.rs` (Clear key, row widths) |
| PIN pad | `pin_overlay` in `src/overlays.rs` | `src/nav.rs`, `src/app.rs` (PIN prompt) |

## Settings

Screen `Settings`, `App::settings` in `src/pages.rs`. Tabs: `SETTINGS_TABS`.

| Feature | Tab / entry files | Test files |
|---|---|---|
| Playlists: add, enable, delete M3U, Xtream Codes, Stalker portal | "Playlists", `set_playlists`; `src/m3u.rs`, `src/xtream.rs`, `src/stalker.rs` | `src/m3u.rs`, `src/xtream.rs`, `src/stalker.rs`, `src/store.rs` (Xtream links) (parsing and links only, not the form) |
| Add a playlist from a phone (QR code, local web page) | "Playlists", `phone_card`; `src/phone.rs` | `src/phone.rs` (form decoding, connection cap, page branding) |
| TV guide sources and options | "TV guide", `set_guide` | `src/store.rs` (`xtream_guide_link_rule`) |
| Appearance: theme, colour palette, font size | "Appearance", `set_appearance`; `src/theme.rs` | `src/theme.rs`, `src/nav.rs` (theme by remote), `src/widgets.rs` (Aurora focus) |
| Player options and connection test | "Player", `set_player`; `src/speedtest.rs`, `src/overlays.rs` | `src/speedtest.rs` (verdict text, provider root) |
| Recording and reminder options | "Recordings & reminders", `set_recordings` | None |
| Parental controls: PIN, blocked and hidden channels | "Parental controls", `set_parental` | `src/nav.rs` (`typing_a_locked_channel_number_opens_the_pin_pad`), `src/app.rs` (`a_pin_prompt_preserves_the_requested_preview`) |
| General: history, clears, hidden groups, backup and restore | "General", `set_general` | None |
| Updates from GitHub releases | "General", `update_section`; `src/updater.rs` | `src/updater.rs` |

## Other

| Feature | Entry files | Test files |
|---|---|---|
| Saved state loads after damage or version changes | `src/store.rs` | `src/store.rs` |
| Product and install website | `docs/index.html`, `docs/lumen.js`, `docs/lumen.css` | None |

## How to run

Unit tests, as CI does (job `test` in `.github/workflows/ci.yml`):

```sh
cargo test --locked
```

The one ignored test needs the network:

```sh
cargo test --locked -- --ignored live_
```

Android compile check, as CI does (job `android`):

```sh
cargo check --locked --lib --target aarch64-linux-android
cargo check --locked --lib --target armv7-linux-androideabi
```

Preview window of the same screens, for build checks:

```sh
cargo run
cargo run -- --screenshot /tmp/lumen.png
```

Playback on a real TV is checked by hand with `android/playback-fixtures.py`; see
"Check playback on Android TV" in `README.md`.
