# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## What this is

EasyIntroModder (shipped as **"Moonahs Mod Maker"** — GitHub repo
`Moonahuwu/MoonahsModMaker`; the local folder keeps the old name) is a local Tauri
desktop app for building custom Deadlock mods and compiling them into a
ready-to-install `.vpk`. It started as a music modder (match-intro,
urn/Idol, hero ability music) and has grown to cover most of the game's sound events
(map objectives, shop, UI/menu music, per-hero and per-item sounds), loose-file sound
replacement, hero/item image + wall-art (poster) replacement, a generated jumpscare/death
HUD mod (MoonahMasterUI, formerly DigiMaster), an experimental panorama UI editor with live preview (UI Master),
a gameplay config editor + randomizer, one-click custom-server hosting with an in-game
F8 mod menu, and an experimental VFX recolor tab. The core invariant for
sound-event edits is **MERGE, NEVER REPLACE**: the app splices *only the array entries it
owns* into the game's shared sound-event files and leaves the stock track and every other
mod's entries byte-for-byte intact.

## Build / run

All commands assume Rust, Node, the .NET SDK, and ffmpeg are installed. `cargo` is **not
on PATH in fresh shells** here — the dev `.bat` and VS Code tasks prepend it; if running
`cargo` directly fails, that's why.

```sh
# Dev app (hot reload). Run from app/. Uses fixed Vite port 1420.
cd app && npm install && npm run tauri dev

# Standalone release build -> repo-root target/release/app.exe (+ installers under
# target/release/bundle/). The standalone app.exe MUST NOT be running during a build
# (Windows "Access denied removing app.exe") — kill the `app` process first.
cd app && npm run tauri build

# Rust tests (workspace: kv3-core + the Tauri backend)
cargo test
cargo test -p kv3-core                 # just the KV3 merger
cargo test -p app --lib                # just the backend
# End-to-end real compile (ignored by default; needs the CSDK toolchain + ModFiles):
cargo test -p app --lib -- --ignored e2e_real_compile_to_vpk --nocapture

# C# VPK helper
cd tools/vpk-helper && dotnet build -c Release

# Frontend type-check / build
cd app && npx tsc --noEmit && npm run build
```

Convenience launchers exist: `Run EasyIntroModder (dev).bat` (double-click) and VS Code
tasks ("▶ Run app (dev, hot reload)" = Ctrl+Shift+B).

**OPS gotcha (WebView2 151+):** dev mode MUST use `127.0.0.1`, not `localhost`, on both
sides (`vite.config.ts` `server.host` + `tauri.conf.json` `devUrl`). Node binds
`localhost` to `[::1]` only here, and WebView2 151.0.4129 mis-handles the IPv6/IPv4
fallback for the dev URL: the window rendered a garbled response (`P<pointer bytes>HTTP/1.1
200 OK Access-Control-Allow-Origin...`) as plain text instead of the app. Release builds
(`tauri.localhost` protocol) were never affected. Diagnosed + fixed 2026-08-18.

**OPS gotcha:** `tauri dev` binds Vite port 1420. Killing a dev run can leave a stray
`node` (Vite) + `app.exe` holding 1420 → next launch fails "Port 1420 already in use".
Fix: kill the PID from `Get-NetTCPConnection -LocalPort 1420` plus stray `app` processes.

**Installer gotchas:** `productName` in `tauri.conf.json` must NOT contain an
apostrophe — NSIS wraps shortcut paths in single quotes, so `Moonah's` explodes a
COM macro's argument list ("NSISCOMCALL requires 4 parameters, passed 8"). It's
"Moonahs Mod Maker" for the installer; the window title / in-app branding keep the
apostrophe. Installers land in `target/release/bundle/{nsis,msi}/`. The NSIS wizard is
branded (installer icon + dark-theme sidebar/header BMPs wired in `tauri.conf.json` >
`bundle.windows.nsis`); the BMPs are generated from `icons/icon.png` by
`app/src-tauri/installer/make-installer-art.ps1` — re-run it after changing the icon.
The wizard is DARK-THEMED via a custom NSIS template
(`app/src-tauri/installer/installer.nsi`, wired by `bundle.windows.nsis.template`):
it's the stock tauri-cli v2.11.4 template plus the "EimDark" blocks (MUI_BGCOLOR,
DWM dark titlebar, per-page SetCtlColors sweeps). If `@tauri-apps/cli` is upgraded,
re-vendor the matching stock template and re-apply those blocks.

**One-stop setup / tools bundle:** users never need the 36GB CSDK. A trimmed
toolchain (proven sufficient by real audio + soundevents compiles) lives at
`../EIM_Tools/` (sibling of the repo) and ships as `../EIM_Tools_v1.zip` (~434MB:
`csdk/game/bin_tools` + `csdk/game/citadel/{bin,cfg,gameinfo,fgds}` + static
ffmpeg/ffprobe). It's uploaded as a GitHub release asset (tag `tools-v1`); the
first-run wizard's "Download the compile tools" button pulls it via the
`download_tools` command into app-data `tools/`. NOT needed in the bundle:
`game/core`, `game/citadel` content, `content/core`. If the CSDK updates, rebuild
the bundle and bump the tag + `TOOLS_BUNDLE_URL` (in `app/src/lib/settings.ts`).

## Architecture

Cargo workspace at the repo root (`Cargo.toml` members: `crates/kv3-core`,
`app/src-tauri`). Three cooperating layers:

### 1. `crates/kv3-core` — surgical `.vsndevts` merger
The reason this is hand-written instead of a real KV3 parse/serialize: the events file is
**shared by many mods**, so a full AST round-trip would reformat unrelated events and
produce noisy/destructive diffs. Instead it locates *only* the target event's array span
and `vsnd_duration` value **by byte offset** and splices in place; every other byte is
preserved (proven byte-identical against the real game file). Decoupled from path logic —
callers pass full reference strings (`sounds/music/match_intro/x.vsnd`); set membership is
plain string comparison. Key types: `EventMerge` (one array edit), `EventView` (read-only
pool view for the UI). Also `list_arrays` / `add_entries` for unioning other mods in.
A missing array is `ArrayNotFound` (the compile skips the slot as "drifted") UNLESS
`EventMerge.create_array` opts in - then `insert_array` writes a fresh `key = [ ... ]`
above the event's closing brace (sibling indentation, file line endings); `add_entries`
always creates a missing array when the pack defines one (faithful union).
When brace-scanning, scan must start **after** the `<!-- kv3 ... -->` header (the header
contains `{` braces).

### 2. `app/src-tauri` — Rust backend (Tauri 2)
- `paths.rs` — **the single source of truth for path derivation.** Nothing else may build
  these strings by hand. `derive()` emits the `.vsnd` reference, the `.vsnd_c` compiled
  output path, and the VPK-internal path together so they can only differ by extension
  (the easiest bug here is mixing `.vsnd` vs `.vsnd_c`).
- `project.rs` — the `project.json` data model: the source of truth for OUR entries (the
  on-disk events file is the source of truth for everyone else's). Events are generalized
  into **slots** = `(eventName, arrayKey, eventsRelpath)` grouped into **tabs/groups**;
  `Project::default_for_match_intro()` builds the default slot set (intro, urn, rift,
  midboss, powerups, teamobj, shop, ui; NO curated per-hero slots - hero sounds are
  dynamic `heroabil_<codename>_<event>` slots owned by the Heroes drill-in, and the
  old `hero_billy_blasted` default is migrated into its drill-in twin by
  `LEGACY_HERO_SLOTS` in App.tsx). Slots may be `stack_default` (`stack_slot(...)`):
  a soundstack-driven event whose array is an OPTIONAL override of the stack's
  built-in default file - the Rift in-capture loop `Music.Koth.Capture.Lp`, whose
  `soundstack_citadel_music_koth_capture` declares `vsnd_files` / `vsnd_files_blocked`
  / `vsnd_files_contest` / `vsnd_files_approach` as `soundevent_data = true` opvars
  read with `random_exclusive` selection. Vanilla ships the event with no arrays, so
  the merge CREATES the layer's array (`EventMerge.create_array`, `stock_entry` =
  the stack's default file, kept first) and each layer is a real random pool. Proven
  end-to-end vs the CSDK (`e2e_rift_layer_pool_compiles`). `direct_only` (track
  compiles AT the stock path as a loose-file override) is legacy: no default uses it
  any more, reconcile clears it. Loop tracks still need Looping toggled on.
  **Most used vs All (every sound event):** beyond the curated defaults, every sound
  tab lists the rest of its files' events under an "All" toggle (per-tab, localStorage
  `eim.soundShowAll`), as lazy rows (`SoundEventRows`, the hero "More sounds" pattern)
  that materialize `snd_<key>` slots on expand (`SOUND_SLOT_PREFIX`, keyed by
  `relpath::event::arrayKey`, persist only with content = `isDynamicSlot`). "Most
  used" = curated + pinned + anything with content. Pins: shipped baseline
  `app/src/data/soundBaseline.json` (authored IN-APP: pin sounds, then the dev-build-only
  "Save as shipped baseline" button calls `write_sound_baseline`, which writes the repo
  file via `CARGO_MANIFEST_DIR` and errors in release) + personal `settings.soundPins`
  (`null` = hide a shipped entry); `effectivePins()` (`lib/soundPins.ts`) is injected as
  default `snd_` slots before `reconcileProject` (`withPinnedDefaults`). The inventory
  (`list_sound_events` -> `kv3_core::list_sound_arrays`, which unlike `list_arrays` also
  sees `track_N.track_vsnd_files`; one row per (event, array)) loads once per session via
  `useSoundInventory` (`lib/soundInventory.ts`, shares the sweep-file filter with "Fix
  for new patch"); `soundevents/mods/*` (item sounds) are excluded. Misc tab = "Find a
  sound" (`SoundFinder`, every event across tabs, jump-to). Tab routing lives in
  `routeGroupFor`: Combat = damage/status_effects/player files, Gameplay =
  gameplay.vsndevts; every `SIDEBAR_ORDER` sound tab is always listed.
  Beyond slots, the project also carries
  override subsystems: `icon_mods` (also hero images + ability icons + SVG name logos:
  `.vsvg_c` targets are VECTORIZED - `raster_to_svg`: quantized colour runs merged
  into one `<path>` of `M H V Z` rects per colour, raster capped at
  `SVG_RASTER_MAX` 512. Panorama's own SVG parser (panorama.dll element table:
  defs/use/symbol/path/rect/circle/ellipse/line/polygon/polyline/gradients/clipPath)
  has no `<image>`/`<pattern>`, so the old `<image>`-wrapped PNG drew NOTHING -
  invisible logos on character select, 2026-10-20), `sound_overrides` (loose-file
  `.vsnd_c` replacements), `effect_overrides` (VFX recolor), `vdata_overrides` /
  `global_overrides` / `world_overrides` (gameplay config editor), `poster_overrides`
  (wall art), `digimod` (Jumpscares/Deaths config incl. the shared sound library +
  `merge_vpks`), `ui_overrides` (UI Master whole-file panorama edits), and
  `mod_texture_overrides` (texture swaps INSIDE bundled mod vpks: user art or a
  hue-shift recompiled as a `.vtex_c` at the mod's exact internal path -
  texture-level on purpose, no material recompile, so custom shaders can't break;
  `compile_mod_textures` stages them into the COMBINED variant only, after the
  mod's own extraction so ours wins).
- `compile.rs` — the one-button pipeline. **Direct replace ignores length
  (2026-11-09 report):** a slot swapping its only sound always compiles AT the
  stock path, because a file can be played by several events (hero-select lines
  are also in the pooled `Generated.<Hero>.Hero.Pick.VO`,
  `soundevents/generated_vo_hero_pick_vo.vsndevts`, plus `_death_vo`); a longer
  clip used to fall back to a merge under its own name, so those events kept the
  original. Outlasting the event only adds a duration-only edit
  (`directDurationBump` -> `EventCompile.extend_duration_to` ->
  `extend_event_duration`); the OTHER events' durations are not raised (whether
  a clip past the pool's own `vsnd_duration` gets cut is untested). E2E
  `e2e_long_voice_line_ships_at_the_stock_path`. **Merge base freshness:** a vanilla events
  copy that is MISSING or OLDER than `pak_path` (mtime, `older_than`) is re-decompiled
  from the live pak before the merge ("refreshed from the game pak" step) - a pre-patch
  copy ships without every event the patch added (they play nothing), e2e
  `e2e_stale_vanilla_events_refresh_from_pak`. Icon mods vs the live game: e2e
  `e2e_icon_mods_compile_to_vanilla_paths` (ability vtex_c, menu card, hero-name vsvg_c). `compile_project` is **async** and wraps the
  heavy work in `spawn_blocking` so the UI stays responsive (returns a `CompileReport`
  with panic-safe error handling). Per song: ffmpeg render → `resourcecompiler`
  (audio mp3/wav → `.vsnd_c`) → kv3-core merge of events → timestamped backup → write
  merged events into the game tree → compile events → stage produced `_c` files →
  folder or `pak01_dir.vpk`. Produces two variants under `outputDir`: `mine/` (your
  tracks only, always) and `combined/` (yours + imported mods, when any). `skip_compile`
  bypasses resourcecompiler for tests. `is_up_to_date()` skips unchanged songs via a hash.
  Every recorded step carries a `pct` (0..=99) computed from `estimate_steps()`'s step
  budget (drives the UI progress bar); per-item failures `soft_fail` and the run continues
  with a failure roll-up at the end.
- `audio.rs` — ffmpeg probe + render. Plain tracks keep the historical `-af` chain
  (`build_af`: trim/gain/fades, byte-identical renders); anything richer goes through
  `mix_graph` (`-filter_complex`): base + layers (each with its own window, fades,
  volume, fx, and a CONCATENATED leading silence for its timeline position - `adelay`
  silently loses the delay after whole-buffer filters like `areverse`/`afir`), a duck
  envelope (`volume=...:eval=frame`) on the base, `amix duration=longest` then an
  explicit `apad`/`atrim` to the bite (`RenderSpec.bite_mode` base|longest|custom,
  `start_offset` = silence before the base), the SONG fx chain on the finished bite
  (`fx_chain`: reverse, rubberband pitch (asetrate fallback), EQ presets, acrusher,
  chorus/flanger/tremolo, acompressor, reverb = `afir` with a synthetic pink-noise IR or
  `aecho` slapback; availability probed via `ffmpeg -filters`), fades, limiter.
  "Match loudness" is a second pass: render, `measure_loudness` (LUFS via loudnorm, or
  mean level when the clip is too short - `-inf`), then a gain pass. Unit tests in
  `fx_tests` + the real-ffmpeg `e2e_fx_render_real_ffmpeg`. Frontend preview: the
  song fx run LIVE through WebAudio (`lib/liveFx.ts`, same order/parameters) while
  Reverse/Match-loudness stay baked into the preview render; the compile is always ffmpeg.
- `digimod.rs` — the Jumpscares/Deaths (MoonahMasterUI, formerly DigiMaster; the
  `digimod` code names + serialized `digimod` project field keep the old name for
  compat) generator: proven HUD engine
  templates in `app/src-tauri/templates/digimod/` (base_hud hook + runtime-panel JS with
  CONFIG/LIBRARY injection markers), videos → VP9 webm (raw-shipped; panorama plays sound
  via generated `Moonah.*` events, one per shared library sound), PNGs → vtex via the
  panorama_image_list trick, base_hud compiles LAST (file:// refs resolve against the
  game tree). `merge_vpks` absorbs other base_hud UI mods (their panorama files ride
  raw; `inject_hooks` splices the engine hooks into THEIR base_hud). `import_from_vpk`
  adopts an installed MoonahMasterUI pak back into editable config (raw-extract the vjs_c:
  panorama resources embed source verbatim; VRF FileExtract can't do vjs_c); detection
  and import both fall back to the legacy `digi_master` stem / `Digi.*` prefix so old
  paks still work. Three runtime triggers in `moonah_master.js`: the RNG loop
  (`SCARES`), the death poller (`DEATHS`, polls the HUD `respawn_number` label), and
  the ability-miss poller (`MISSES`): it polls `Citadel_AbilityHUDElement_Progress`
  (class `ability_element_progress`, carries `active` + `hero_<code>` +
  `ability_<name>` classes while an ability window runs, e.g. `hero_astro` +
  `ability_gravity_lasso` for Holliday's Spirit Lasso, live-confirmed 2026-10-24 with
  the extra `supports_cancel_key lassoing` classes). The rule is TIME in two steps
  (live-confirmed: the bar shows ~0.52 s for the CAST whether it hits or misses, and a
  HIT brings it back for the pull): `active` dropping within the entry's `under`
  seconds (`missUnder` = "Miss window") = a cast that may have missed ->
  the poller waits `grace` seconds (`hitGrace` = "Hit grace") for a
  follow-up window with the same displayed name: one appears = hit (and that
  follow-up window is never judged itself) -> entries with `hit: true` (`onHit`,
  the card's "on hit" chip) play at once; none = miss -> `hit: false` entries play
  (`ability` = HUD class or displayed name, `hero` = hero class). The timings are
  PER ABILITY and live on the tab's `MISS_PRESETS` (the only source of tuned
  numbers; the Rust/JS 0.4/0.6 fallbacks are neutral placeholders): Holliday's
  Spirit Lasso = Miss window 0.55 / Hit grace 0.27 (live-tuned 2026-10-24: the pull
  window is back ~0.27 s after the cast window ends). The Watch dropdown offers ONLY
  the presets - no "Custom" / "Any ability" mode until that is fleshed out (the
  engine still matches `ability`/`hero` generically, so adding a hero = one preset
  row + its measured numbers). Both are per-entry `MISS_WINDOW_<i>` / `MISS_GRACE_<i>` ms
  steppers in the in-game mod menu and sit under each card's "Advanced" fold.
  The in-game menu is ANITA UI (bundled `anita_ui_core.js`/`anita_ui.css`, registered
  via `ClientUI_FireOutput` ANITA_REGISTER/HANDSHAKE), NOT our F8 RCON overlay: its
  gear button only exists while the Hud carries `ShowEscapeMenu` (still the game's
  class as of 2026-10-24), top-right of the ESC menu (our css copy lifts it from 0.28
  to 0.9 opacity). `MISS_CHANCE` compiles as 100 unless Settings
  `showAbilityChance` exposes the slider. **Esc-menu button + settings store
  (2026-10-26, learned from the moDL+ HUD mod):** `ensureMenuButton` appends a
  `Button.nav_menu_item.minor` + `Label.menuButtonLabel` ("Mods", id
  `MoonahMenuBtn`) to the row holding the stock `settings` button inside the
  native `EscapeMenu` panel (re-ensured every 1 s + on `CitadelToggleEscapeMenu`),
  which fires the Anita gear's Activated (fallback: `ANITA_TOGGLE` magic word our
  bundled anita core handles). Panorama has no persistent storage, so `Store`
  creates a hidden 2x2 `CitadelHTMLPanel` (the stock news-popup panel type) and
  loads `moonah_bridge.html`: requests go in the URL `#hash` (JSON `{id, op
  load|save|clear, key, data}`), replies come back as the page title via
  `$.RegisterEventHandler("HTMLTitle", ...)` (`MOONAH:READY` / `MOONAH:RES:<id>:<json>`),
  and the page keeps the JSON in its localStorage (key `moonah_ui:<title>`; CSP
  `default-src 'none'`, no network). `BRIDGE_URLS` tries the in-pak copy
  (`file://{resources}/moonah/moonah_bridge.html` = `BRIDGE_REL`, staged RAW
  like the webms) then the byte-identical GitHub Pages copy (`docs/bridge/`, Pages
  source = main `/docs`; test `bridge_page_hosted_copy_matches_template` pins
  them), 5 s each; Anita registration waits for `Store.settled`, and
  `buildMenuConfig()` runs then so steppers open on live values. Stored = only
  values differing from the compiled defaults, each with its `base`; on load a
  saved value applies only while its base still equals the compiled default
  ("most recent edit wins"). NOT yet confirmed in game: whether CEF opens the
  `file://{resources}` URL (console says `store: connected via <url>`), and the
  `HTMLTitle` event name (moDL+ v0.23 relies on both the panel type + event).
  `digimod_fingerprint` is `v8`: bump the tag whenever templates change, the
  stamp hashes only the config. **Death probe (2026-11-03, groundwork for a
  "killed by <hero>" trigger):** the Death media tab's "death probe log"
  (`deathDebug` -> `DEATH_DEBUG`, also an in-game toggle) makes the death
  poller call `runDeathProbe` on every death (even with no death entries):
  at t+0/0.6/2 s it logs `[MoonahUI] death-probe ...` for the stock death
  damage summary (`hud_damage_summary.xml`: `.hero_damage_summary` rows with
  `#hero_image`, `.damage_snippet` lines with `#ability_name`/hits/damage, the
  killing line `.isKillingBlow`) and the kill feed (`#EventFeed` >
  `CitadelHudInfoFeed`: `#KillerImage`/`#VictimImage` CitadelHeroImage,
  `#AbilityImage` (.is_item), `.killerInfo`/`.victimInfo` names, state classes
  teammateDied/enemyDied/killedSelf...), plus once per panel type every
  property name the panel exposes, and the script globals. `CONFIG.HEROES` =
  hero_<code> -> name from the loose hero-name localization
  (`probe_hero_names`, `_sort`/`_search` dropped; Sinclair = `hero_magician`)
  so `hero_<code>` classes show. Panorama has no class getter, so classes are
  tested by name. **Probe 1 results (live 2026-11-03, bot match):** the damage
  summary fills only for YOUR death (so it never needs a name); our feed entry
  is `teammateDied` or `killedSelf`, never `enemyDied`; the feed's victim
  label is upper-cased ("MOONAH") while a killedSelf killer label is not; a
  BOT killer's feed name is its hero name ("SINCLAIR"), a player's is their
  Steam name; hero images showed no hero class/attribute/property; gun lines
  read "Gun Damage" or the unlocalized `#Citadel_DamageType_CLASS_DAMAGETYPE_BULLET`
  (no hero in them); NO snippet carried `.isKillingBlow`; script globals
  Game/Players/Entities... are all undefined; the console CUTS a line at 2047
  chars (the CitadelHeroImage method list died at "SetHe..."). The game's own
  console line "Killer: hero_magician, Dying: hero_haze" is not script-visible.
  **Probe 2** (same flag): method lists only BEYOND a plain panel
  (`probeBaseKeys` = our context panel) in <1400-char chunks
  (`deathLogChunks`), every no-arg Get*/Is*/B*/Has* reader of those names
  called and logged (`probeReaders`, setters never), the killing-blow
  `.killing_blow` marker's visibility/size/label per snippet + ancestor
  `isKillingBlow`, and (was) a full-HUD name search. **Probe 2 results:**
  CitadelHeroImage only has SetHeroID (no getter: hero images are unreadable);
  the killing line DOES carry `.isKillingBlow`; the full-HUD walk visited 32k
  panels = a 120 ms JS frame spike (removed; `probeTopBar` + the verdict now);
  the TOP BAR pairs every player with their hero: `CitadelHudTopBarPlayer`
  rows (`citadel_hud_top_bar_player.xml`) with `.PlayerName` {s:player_name}
  and `.HeroName` {s:hero_name} labels (upper-cased, game language), classes
  `.LocalPlayer` / `.Dead` / `.SpectatorTarget`, under CitadelHudTopBarTeam
  `#TeamFriendly` / `#TeamEnemy`. **Killed by (built 2026-11-03):** death
  entries carry `killedBy` (hero codenames, the card's "Killed by" picker
  over the roster; empty = any killer). The compile resolves names per code
  (`hero_names_for`: the game language from Steam's
  `appmanifest_1422450.acf` `"language"` + English, from the loose
  `citadel_gc_hero_names_<lang>.txt`, lower-cased) and emits
  `kby: "<codes>", kbn: [<names>]` LAST in the entry object (importer reads
  `kby:`). Engine `playDeathMedia`: `resolveKiller` = your name from the
  `.LocalPlayer` row -> your newest unclaimed `teammateDied`/`killedSelf` feed
  entry (claimed with `SetAttributeString("moonah_seen")`, older ones too) ->
  killer name -> enemy top-bar row with that name (then any row; a bot's feed
  name IS its hero name as a fallback) -> `.HeroName`; entries whose `kbn`
  holds that hero win, else the entries without `killedBy`; suicide / NPC
  (`noKiller`) / no feed entry after 0.25+0.5 s retries -> generic. Not yet
  seen in game. Importer fix found on the way: `pos_y` must be read with
  `", y:"` (a bare `y:` hit the end of `ability:` and dropped every badge Y
  on import). Node harnesses in the session scratchpad mock the HUD. Every entry
  (all three lists) also carries an entrance style `anim` slide|fade|pop + `enter` /
  `exit` seconds (null = the preset's look: banner slides 2 s, fullscreen fades 0.1 s):
  `TriggerMedia` adds `moonah-in-<style>` and sets `style.transitionDuration` per
  phase (`jumpscare_overlay.css` holds the hidden poses). A third preset `badge`
  (chip "ability badge") is a small panel at an ABSOLUTE spot in the HUD's 1920x1080
  reference space (`posX`/`posY`/`size`, default 1042/970/100 = beside the ability 4
  icon; `applyBadgePlacement` sets `style.position`/width/height at trigger time, and
  the in-game menu has `BADGE_<X|Y|SIZE>_<LIST>_<i>` steppers for live nudging), and
  every entry can carry `motion` spin|orbit + `motionSecs` (a keyframe animation on
  transform, `moonah-motion-<m>`, `style.animationDuration` = one revolution; it owns
  transform so pair with the fade entrance), and `blink` + `blinkOn`/`blinkOff`
  (`scheduleBlink`: pre-scheduled `$.Schedule` ticks toggle `moonah-blink-off`, the
  LAST rule in the css so it beats `.moonah-show`; default 0.7 s on / 0.3 s off, capped
  at 400 ticks). Layers: `#MediaOverlayContainer` sits BEHIND the player HUD (z -1,
  the historical look for fullscreen scares) and `#MediaOverlayTopContainer` (z 1000,
  under the Anita anchor's 10000) ABOVE it; per-entry `aboveHud` (`top:` in the JS
  library, the card's "over HUD" chip) picks the container in `spawnPanel`, and
  `inject_hooks` adds the top container to older hooked huds too. New ability entries
  default to a spinning fade-in badge above the HUD.
  The poller searches from the TOP of the panel tree
  (walks GetParent to CitadelHud - the ability HUD is not under our panel's parent)
  at 20 Hz while elements exist, and RE-SEARCHES every 3 s while idle (`MISS_RESCAN_SECS`,
  skipped mid-window / mid-grace): the HUD is rebuilt per map load (lobby/hero-testing
  bars vs match/sandbox bars) and the old handles can stay IsValid while detached, so an
  IsValid-only cache watched dead bars forever with no log (2026-10-25). Every loop
  (`RunRngLoop` / `RunDeathPoller` / `RunAbilityPoller`) runs its step in try/catch
  and ALWAYS reschedules: a throw inside a `$.Schedule` callback ends that chain for
  good while the others keep running, which is how the ability poller died on map
  load with scares/deaths intact (`[MoonahUI] ... error (recovering)` in the console
  names the culprit); windows ending while the respawn label shows are
  ignored. `ABILITY_DEBUG` (tab checkbox `missDebug`) logs the search, every window
  start (with the panel's classes), end verdict, follow-up gap and grace expiry to the
  console. NOT yet confirmed in game: the gap between the cast window and the pull
  window on a hit (the 0.6 s default grace is a guess - read it off the debug log).
- `vpk.rs` — shells out to the C# helper.
- `install.rs` — one-click install into Deadlock's `game/citadel/addons`. Addons mount as
  `pakNN_dir.vpk` (NN = 01..99); a slot is "occupied" if any file there ends `pak<NN>_dir.vpk`
  (plain OR prefixed, e.g. `600744_pak07_dir.vpk`). `install()` picks the next free slot (or
  overwrites a caller-given one, backing up the occupant under `.eim_backups/`) and, when
  asked, adds the `citadel/addons` search path to the sibling `gameinfo.gi` if missing
  (with a `.gi.eim.bak`). Commands: `scan_addon_slots`, `install_to_game`.
  **gameinfo gotcha (2026-10-16 patch):** a BARE `Game citadel/addons` on top makes
  addons the MOD + DEFAULT_WRITE path (the engine takes both from the first Game
  entry), and since that patch the game then dies at launch with "FATAL ERROR: Unable
  to read default keybinding configuration (user_keys_default)!" (reproduced live, no
  addons loaded). `pin_mod_write` adds `Mod citadel` + `Write citadel` after our line
  (what other managers write); installs repair an older bare line, and
  `ensure_citadel_searchpath` (eim_dev) does the same. With addons as the write path
  the game's `console.log` lands in `citadel/addons/` instead of `citadel/`.
  **Deadlock Mod Manager:** with a DMM profile active, gameinfo mounts
  `Game citadel/addons/profile_<x>` (+ `citadel/addons<k>/profile_<x>` overflow
  shards) between "// Deadlock Mod Manager" markers and NEVER the addons root, so a
  pak in the root silently never loaded (support report 2026-10-20).
  `mounted_addons_dir` reads the actual `Game citadel/addons...` lines
  (`addons_mounts`; exact-line, not substring - the old `contains("citadel/addons")`
  check called a profile mount "already enabled"): no plain root mount + a deeper
  one = install + slot-scan go to the top-priority one, and gameinfo is left alone
  (DMM rewrites it every "Launch Modded"). DMM allocates its own `pakNN` names
  around occupied ones and leaves foreign files alone (its manual folder repair
  moves untracked paks to a backup).
  **Game updates RESET gameinfo.gi** (seen 2026-10-20: Steam wrote a vanilla file,
  installed paks stayed in addons but nothing mounted them). `scan_slots` reports
  `addons_mounted` (`Some(false)` = no `Game citadel/addons...` line at all) and the
  CompileBar shows an amber "Mods are not loading" banner with "Enable mods" ->
  `enable_addons` (cmd `enable_addons_searchpath`): `ensure_addons_searchpath` unless
  a manager's profile mount is active (left alone).
- `stalesounds.rs` — installed paks that HIDE new game sounds (2026-12-12 report:
  after the 6913 winter update the Christmas music / presents / hideout train / new
  UI sounds were silent; an October build in pak02 shipped 44 sound event files built
  from old vanilla, and a pak's copy replaces the game's wholesale). For each
  `soundevents/*.vsndevts` the LOWEST-slot pak shipping it wins (`install::slot_of`
  order); its top-level event names (`event_names`) are diffed against the game's
  file - game events it lacks are hidden. Helper `decompileall <vpk> <dir>
  soundevents/` (`vpk::decompile_all_under`), cached in app-data `stale_sounds/` per
  game-pak stamp and per pak `len|mtime` (first scan ~4 s, then ~0.3 s; stale cache
  dirs pruned). Cmd `stale_addon_sounds`; CompileBar runs it with every slot scan and
  shows an amber "N game sounds can't play" banner + per-pak/per-file details.
  Live check: the pre-install state reported 41 hidden in pak02 (+2 in the old pak01),
  0 after installing a fresh build into slot 1 (`e2e_stale_addon_sounds_live`,
  `EIM_ADDONS` = another folder). The fix-for-new-patch flow installs only when the
  compile fully succeeds, so a partial build leaves the old pak in place.
- `models.rs` — Model Replacement: custom skinned HERO models. CSDK12 CANNOT
  compile these (its DLLs lack the NmSkeletonList/AnimGraph2List classes -
  proven), so builds shell to **CS2 Workshop Tools'** headless resourcecompiler
  (settings `cs2Root`, autodetected across Steam libraries). Flow: helper
  `model` cmd decompiles the hero vmdl_c into an app-data Blender kit (vmdl +
  every mesh/anim DMX; bones parsed from vmdl, materials byte-scanned from the
  mesh DMX) → `preflight_fbx` (name/props-level binary-FBX scan, no vertex
  arrays: unknown/unrigged bones, un-applied transforms with Blender's
  unit/axis stamps whitelisted, `.001` names, spaces, vertex colors) →
  **unit check (2026-11-06 "spaghetti skeleton" report):** the glb export is
  METERS (VRF puts scale 0.0254 + a rotation on the armature object), so a
  glb -> Blender -> FBX round trip built at 1/39 size with import scale 0.01
  and every vertex collapsed onto its bone. Mesh-only transform checks never
  saw it (applied or not, it looks normal). `fbx_skeleton_scale` = median
  (FBX LimbNode Lcl Translation / kit bone `origin` length, `parse_bone_lengths`,
  workspace `boneLengths`) x armature-object scale / 100 (Blender's stamp);
  1.0 = right, `unit_scale_error` errors on ~0.0254 (meters) / ~2.54 (cm).
  Real files: hand-made doorman v4 = 1.0, applied/unapplied glb round trips =
  0.0254. **Auto-rig transfer (2026-11-27 Yamato report):** fits the user mesh to
  the BODY mesh only (the weight source; weapons/scabbards are skinned too and
  stick out in rest pose - Yamato's fit was 6% tall, 6u sunk, 5u sideways) and
  `fold_unusable_weights` moves weight off `$cloth*` (cloth-sim nodes, 387
  unparented on Yamato), root/root_motion, weapon* and *_IKTARGET bones onto the
  vertex's other bones or the nearest body bone. Self-rig score (de-rigged hero
  body re-rigged, body vertices on the same main bone at the same spot):
  Yamato 94.5% -> 99.8% (mean offset 2.35u -> 0), Abrams 97.2% -> 99.4% (8.6u -> 0). The clean pass (`eim_autorig.py`) now scales any glTF input x39.37
  unless it is already game-sized (the glb->FBX conversion has no reference,
  so it used to skip the unit fix). E2E `e2e_meter_glb_round_trip` →
  `preflight_fbx` also follows the FBX `Connections` table bone -> Cluster -> Skin ->
  Geometry -> Mesh (`weighted_unsimulated_bones`) and WARNS about weights on
  `root` / `root_motion` / `weapon*` (clusters with a non-empty `Indexes` array only):
  the ragdoll has no body there, so those vertices freeze on death and stretch
  (ragdoll reference gotcha 3); `stage_sources` ends with a ragdoll sanity note
  (shape/joint counts vs the cached vanilla PHYS, and a WARNING on >1 shape or
  joint list = explosion on spawn) →
  the kit caches the compiled PHYS block (`PHYS_CACHE` = eim_phys.kv3, via helper `modelblock`) because VRF's decompile reconstructs physics BODIES but never JOINTS (its vmdl writer has no joint export) - `stage_sources` regenerates a `PhysicsJointList` from it (`parse_phys` → `ragdoll_joint_nodes` → `insert_joint_list` after PhysicsShapeList; node schema mined from physicsbuilder.dll: PhysicsJointConical with enable_swing_limit/swing_limit/swing_offset_angle/enable_twist_limit/min_twist_angle/max_twist_angle; anchor_origin/anchor_angles = the joint frame in the PARENT body's space = compiled m_Frame1 verbatim, CS2 round-trip proven by `e2e_model_ragdoll_joints_round_trip`: 18/18 Haze joints, frames within 0.0002); `require_tools_content` gates ModelDoc + the particle editor on a FULL CSDK (game/core + citadel pak - the download bundle is compile-only); `stage_sources` copies the mesh under `safe_mesh_name` (plain identifier stem - the stem doubles as the RenderMeshFile node name and a name with SPACES fails to resolve in CS2, reproduced by `e2e_model_build_mesh_name_with_spaces`) → `generate_vmdl` (bracket-balanced splice: user mesh into RenderMeshList,
  single-LOD rewrite, bodygroups emptied, optional DefaultMaterialGroup;
  skeleton/attachments/cameras/Nm+AG2 refs untouched) → compile in the
  `eim_models` csgo_addon with auto-stubbed hard-error materials (bare FBX
  material names only WARN - success accepts the "WARNING: N compiled, 0
  failed" summary) → vmdl_c cached in app-data `model_cache/`. The app compile
  stages cached artifacts at vanilla paths in every variant
  (`project.model_overrides` / `ModelOverrideCompile`). **Game updates:** a
  kit is stamped with the game pak's `len|mtime` (`SOURCE_STAMP`,
  `eim_source.stamp`); `workspace()` re-decompiles a kit from another build
  (`refreshed_for_update`) and `build_with_feed` refreshes a stale kit before
  building - the 2026-10-16 patch rewrote every hero's pivot/aim attachments
  (standing_pivot/crouching_pivot -90 -90 0 -> 0 0 0, origin Z-up; 18
  attachments differ on Haze) and a cached kit would have rebuilt the OLD ones.
  `outdated_attachments` compares a BUILT artifact's MDAT attachments with the
  live hero's (rotation compared as matrices, so gimbal-equivalent angles
  match; cached per artifact+pak in `<artifact>.vmdl_c.eimcheck`): compile
  soft-fails "model outdated" per stale swap and the tab shows an "outdated -
  rebuild" badge (cmd `model_outdated`). E2E `e2e_pivot_update_live`.
  **Compiler watchdog (2026-10-28 support case: "stops on compiling via the
  Workshop Tools, tried many times"):** the CS2 compiler runs CREATE_NO_WINDOW,
  so a prompt it raises (Steam not running/signed in, another Workshop Tools
  instance) waits forever invisibly, and the old bare 40-min timeout killed only
  the parent - helpers kept the pipes open (unbounded reader join) and blocked
  retries. `run_watched` puts the tree in a Job Object (`procutil::ProcTree`,
  windows-sys; KILL_ON_JOB_CLOSE), calls it stuck after `COMPILER_IDLE_LIMIT` (5
  min) with no job CPU (`cpu_secs`, job accounting) AND no output, keeps the
  40-min hard cap, feeds a heartbeat every 20 s (feed only, not report steps),
  ends the whole tree on every exit path, and bounds output collection to 10 s.
  Output arrives in bursts when piped (probe 2026-10-28: all lines at exit on
  short builds), which is why idleness is judged by CPU, not output.
  `cs2_environment_warnings` notes Steam not running / CS2 open / leftover
  compilers; the tab asks to end leftovers before each hero build
  (`model_compiler_leftovers` / `end_model_compilers`, matched by the exact
  compiler image path). Tests `watched_run_*` drive real child processes. E2E: ignored test
  `e2e_model_build_via_cs2` + committed rigged-cube fixture
  (`testdata/eim_testcube.fbx`, generated headlessly by Blender).
- `dynpaint.rs` — Animated paintings (Dynamic Paintings technique + registry by
  goldenboy44/leonyarov, used with permission): gif/video -> ffmpeg frames
  (cover-cropped to the quad's aspect) -> POWER-OF-TWO grid texture (npot
  fails GenerateMips and kills the material compile) -> exact flipbook vmat
  (F_ENABLE_TEXTURE_TRANSFORMS + $ent_age DynamicParams expression - compiles
  to bytecode via the CSDK, e2e-proven) -> staged with the bundled per-panel quad model
  that OVERRIDES the host prop (expressions never tick on baked world
  geometry, so the art rides an entity-hosted quad): hideout ghost pianist
  (+ blackout textures at the stock portrait's hashed names) and, in Midtown,
  originally the church archway (11 sign panels, stock mesh+collision rebuilt
  in) and a trash can lid (5 panels) - ONE panel per host (they share the model
  path; guarded).
  **Midtown after the 2026-09-29 map rebuild** (audited 10-04): both original
  hosts became baked scenery - named only in `dl_midtown.vmap_c`'s dependency list,
  no entity in any lump, nothing at the old host origins - so their quads never
  draw. HIDDEN KING is RE-HOSTED (`Rehost` in dynpaint.rs) onto the plaza gate
  `models/architecture/arch_plaza_01/arch_plaza_01_gate_structure_01` (prop_dynamic
  at 5984 -2392 256, yaw 180.03302): the ONLY single-instance, this-map-only,
  un-animated prop_dynamic left in the map. Five surfaces survived at their exact
  old spots (cards 1,2,5,7,10 = Library Paintings #1-#4 + T2 Camp Painting); the
  bundled church-archway card models still supply the quads, `dmxsplit`'s rigid
  move (yaw + translation, BAKED into the vertices - the compiler ignores a vmdl
  mesh node's import_translation/import_rotation for DMX) carries each into the
  gate's space, and the gate's own mesh + collision come from the game pak at
  compile time (`ensure_stock_kit`, cached per pak build; `splice_render_meshes`
  adds the quads to the kit's vmdl). The e2e measures every quad against the map
  (0.01u). NOT yet seen in game: test pak builder `build_midtown_gate_test_pak`
  -> `output/midtown_gate_test/pak01_dir.vpk`. The six other Hidden King panels
  are `gone` in the frontend registry (hidden unless holding saved art, never
  built) and absent from the backend. ARCHMOTHER stays `offline`
  (`dynpaintTargets.ts`): that side's only single-instance prop is an animated
  statue globe. `liveDynpaints` drops offline hosts + gone panels from
  `buildCompileConfig` and the content counts. After any map patch re-check each
  host: decompile `maps/<map>/entities/*.vents_c` and confirm an entity with the
  host model at the registry pose; measure quads with helper `worldrects
  <pack-of-loose-models.vpk> <pak> out.json "models/" models.txt` (a world-less
  vpk is accepted when a model list is given).
  Fit modes cover/contain/stretch + crop position (`fit_filter`). Display registry
  (incl. per-panel cells + roomLight): `src/data/dynpaintTargets.ts`; models:
  `templates/dynpaint/`; animated-WebP media (Twitter/Discord, ffmpeg-undecodable: reproduced on 7.1.1/8.0.1/2026-master) routes via helper `webpframes` (SkiaSharp SKCodec frame loop, prints frames=N avg_ms=D; `is_animated_webp` byte-sniff RIFF+WEBP+ANIM) then ffmpeg only fits the PNGs; MULTI-SURFACE hosts (combo=true) rebuild the host model at
  compile time: bundled card vmdl_c -> scratch vpk -> helper `model` kit (cached in
  content .eim_dynpaint_kits) -> helper `dmxsplit` (Datamodel face-set filter; base
  card keeps stock mesh+its quad renamed, others become quad-only DMXes, each on a
  per-panel material via `panel_rel`) -> `combo_vmdl` + CSDK compile (compiler strips
  unreferenced verts: 2-panel combo ~= single-card size); per-surface max_tex is
  graduated (host_max_tex: 1-2 surfaces 8192, 3-4 4096, 5+ 2048 - adding/removing
  a surface changes the host ident so grids re-render at the new tier); UI =
  the sidebar WALL ART master's Animated Art tab -> `AnimatedArt.tsx`
  (aspect-true tiles, live fit/crop preview via object-fit/position, gif plays in
  tile, video hover-play via videoThumbs, hideout room-light multiply overlay,
  empty tiles show goldenboy44 location photos + host logo banners (public/dynpaint/,
  `panelPhoto`/`hostBanner` convention over <target>_<panel>.jpg / <target>_host.png);
  ONE selected-tile settings panel per host, click tile to open, "Apply look to
  all" copies fit/crop/speed/frames host-wide; the Wall Art master sits directly
  under the Sounds master).
  E2E `e2e_dynpaint_hideout` (compiles hideout + a midtown card).
- `cursors.rs` — Custom mouse cursors (the `cursors` tab, `CursorsTab.tsx`). Since
  the 2026-09-29 patch the game draws four cursors from LOOSE BMPs in
  `game/citadel/resource/cursors/` (`cursor.bmp` 48x58 pointer, `cursor_ping.bmp`
  48x58, `cursor_shop.bmp` 60x60, `cursor_commend.bmp` 88x88) + `cursor.res` (hot
  spots). Mined from the binaries: client.dll asks for `resource/cursors/<name>.bmp`
  and tier0 opens it with `SDL_IOFromFile` + `SDL_LoadBMP_IO` - a real DISK file,
  never the vpk filesystem, so a cursor CANNOT ride in a mod pak. The tab is
  therefore the one feature that is not compile-driven: `apply_cursors` renders
  each image (ffmpeg; BMP sources decode in-process, exact pixels) to the game's
  own layout (40-byte header, 32-bit BI_RGB BGRA, bottom-up, straight alpha - the
  module owns tiny BMP decode/encode + a stored-deflate PNG encoder for previews,
  there is no image crate) and writes it INTO the game folder. Safety model:
  whatever a write replaces that is not ours becomes `<file>.eim.bak` beside it,
  and `.eim_cursors.json` there records the hash of every file we wrote - so
  "yours" / "changed" (game update or Steam verify reset it) / "game" are told
  apart, re-applying after an update re-snapshots the NEW game file, and restore
  never copies a stale backup over a newer game file. Apply is declarative
  (un-set cursors go back to their backups; `cursor.res` is rebuilt from the
  game's text each time). Hot spots: `cursor.res` blocks keyed by the BMP's file
  stem (inferred from the stock `cursor_commend` block; `cursor_default` /
  `cursor_hand_open` are leftovers with no file) - NOT yet confirmed in game.
  Entries live in `project.cursors` (frontend-only field; click point stored as
  a 0..1 fraction, `height` 0 = the image's own size). Also `import_cursor_pack`
  (archive/folder of BMPs, one "look" per folder that holds cursor files) and
  `export_cursor_pack` (zip in the community shape). E2E (ignored):
  `e2e_cursors_real_ffmpeg`, `e2e_cursor_packs_real` (the two real packs the
  feature was built against). Untried alternative: loose files in a
  higher-priority search-path dir (`citadel/addons/resource/cursors/`) instead of
  overwriting the stock folder - needs an in-game test.
- `packsync.rs` — Shared Pack profile sync (two people, one modpack, transport =
  any shared folder, typically a GitHub clone). Export walks the profile JSON
  **schema-blind**: every string that is an absolute path to something that exists
  (songs, icons, digimod media, adopted-entry source vpks, pack cache DIRS) is
  copied into the pack folder's `assets/` (app-data files keep their relative
  layout for stable git diffs; collisions get a path-hash salt) and rewritten to
  `pack://` form; import reverses against the reader's own clone, so pulls need no
  re-copy. Composite strings embedding paths (`lastCompiledHash`) are skipped via
  invalid-path-char detection. Writes starter `.gitattributes` (Git LFS for big
  types) + README once. Commands `export_shared_pack`/`import_shared_pack`; UI =
  Settings > "Shared Pack" (folder + Save/Load, `settings.sharedPackDir`); import
  resets `installSlot` to auto and folds `modExcludes`/`modCredits` arrays back
  into the path-keyed settings maps.
- `host.rs` — one-click custom-game hosting (no SteamCMD): patches `gameinfo.gi` for P2P
  dedicated-server mode and relaunches the client with `-dedicated`. Commands:
  `host_status`, `setup_hosting`, `revert_hosting`, `launch_host`, `launch_game`,
  `read_server_log`, `host_connect_id`.
- `rcon.rs` — minimal Source RCON client (port 27015) driving the in-app admin panel and
  the F8 in-game mod-menu overlay. Commands: `rcon_exec`, `rcon_ready`.
- `commands.rs` + `lib.rs` — Tauri command surface (registered in `lib.rs`
  `invoke_handler!`). **All backend types serialize camelCase** to match the TS side.
  `autodetect_paths` also returns the addons dir; `validate_setup` checks the Setup paths by KIND (`resolve_pak_file`/`resolve_addons_dir` walk up from any folder inside the install; addon name must be a bare name, sound folder content-relative) and returns reason+fix per field - `setupFixes` in App.tsx (run by `autodetect` on every boot and by the Settings "Fix it" buttons) applies the fixes; `steam_libraries` falls back to a fixed-drive sweep of common library folders; `refresh_vanilla` refuses a non-file pak with the resolved suggestion (a pasted FOLDER was the #1 support case: the helper opens a dir as a file = ".NET Access to the path is denied"); `save_settings`/`load_settings` persist
  the (frontend-shaped) settings blob as `settings.json` in app-data. Notable command
  groups beyond the modules above: profiles (`list/save/load/delete/rename_profile`),
  custom-server config (`hero_roster`, `hero_detail`, `hero_config`, `item_config`,
  `global_config`, `world_config`, `randomize_config`), sound/particle browsing
  (`hero_voicelines`, `hero_sounds`, `browse_game_sounds`, `browse_particles`,
  `effect_preview`, `item_roster`, `item_detail`, `item_particles`), and the import /
  auto-discovery trio (`list_editable_events` — enumerate moddable events for
  "Fix for new patch" discovery; `import_pack_events` — scan a mod vpk for adoptable
  slots; `item_sound_index` — route imported item events to the Items tab).
  `download_tools` powers the wizard's one-click setup: downloads the prebuilt
  tools bundle (`TOOLS_BUNDLE_URL` in `lib/settings.ts`, a ~434MB zip of the
  **trimmed** CSDK — just `game/bin_tools` + `game/citadel/{bin,cfg,gameinfo,fgds}`,
  proven sufficient for audio + soundevents compiles — plus static ffmpeg/ffprobe)
  into app-data `tools/` via the System32-native curl+tar (bare names could hit
  MSYS/GNU tar, which chokes on `C:` paths). See "One-stop setup" under Build/run.
  Newer groups: digimod (`digimod_detected`/`list_ui_mods` — 4MB head-sniff of addon
  paks; NOTE a vpk dir tree stores ext/dir/stem as SEPARATE strings, so needles must be
  bare stems; `import_digimod`, `extract_video_audio`, `media_thumb` — ffmpeg thumbs
  disk-cached in app-data), UI Master (`list_ui_files`, `read_ui_file`,
  `push_ui_files`/`clear_pushed_ui` — compiles edits and drops them LOOSE into our own
  `citadel/eim_dev` dir mounted top-priority via `install::ensure_citadel_searchpath`;
  manifest-tracked for clean removal), and the one-click updater
  (`check_app_update`/`install_app_update` — GitHub latest release; numeric tags only,
  attach the NSIS `-setup.exe` asset to releases to light up "Install now").
  **Sync-command rule:** heavy commands MUST be `async` + `spawn_blocking` — sync Tauri
  commands run ON THE UI THREAD and freeze the window (this bit hero_detail/hero_images/
  list_ui_mods/check_app_update before they were wrapped).

#### The CSDK compile recipe (load-bearing, don't "fix" casually)
Headless compile uses the community **Reduced CSDK** toolchain via the content/game
**addon model**: sources go in `content/citadel_addons/<addon>/…`; resourcecompiler emits
`_c` to the parallel `game/citadel_addons/<addon>/…`; `-game` points at base
`game/citadel` (the dir containing `gameinfo.gi`, NOT the addon and NOT a file). The
invocation includes `-danger_mode_ignore_schema_mismatches` — **required** because the
CSDK tool DLLs mismatch the live game's particle schema and otherwise abort (benign for
audio/soundevents). Looping `_lp` sounds need an `encoding.txt` with a per-file `loop`
block in the same folder as the source wavs. Panorama inputs (panel js/css/xml,
panorama_image_list vdata) hard-need core's `panorama/panorama_config.txt`; the
download bundle lacks game/core entirely, and the failed panorama init FAILS EVERY
INPUT BATCHED AFTER the panorama ones ("4 compiled, 2 failed" with the cause mid-log,
the Jumpscares support case) - `ensure_panorama_config` self-heals it from the game's
core pak (compile_project + push_ui_files), and `compiler_error_detail` surfaces real
error lines (stdout carries them; stderr is ILocalize/device-creation noise).

### 3. `tools/vpk-helper` — C# CLI (net10.0)
Thin wrapper over **ValvePak** + **ValveResourceFormat** (VRF 20.1 / ValvePak
5.0.2 since 2026-10-16 - VRF 20.x pins ValvePak 5; ValvePak 6 renamed the
namespace and does not link). **Format-bump gotcha:** the 2026-10-16 patch
introduced binary KV3 types 26/27; VRF 20.0 died on every hero/ability vdata
and model block ("Unknown KVType for variable 'datatype': 26") - Heroes, Items
and Model Replacement all broke until VRF 20.1 (released the day before).
After a patch, the FIRST check is `vpk-helper decompile <pak>
scripts/heroes.vdata_c out.txt`; if it errors, bump VRF and republish
`dist/vpk-helper.exe`. **Shader gotcha:** the extracted vmat's texture
INPUT names come from the shader, and a game patch can ship a `.vcs` version VRF
cannot read yet (2026-09-29: vcs 72 vs "59 through 71") - that failed every
poster / hero-texture compile. `SafeShaderLoader` never lets a shader take the
extract down, and `material` takes an optional 4th arg (the COMPILER's
`gameinfo.gi`; Rust `material_from_vpk_with_shaders`) so input names come from
the CSDK's own shaders, which is what resourcecompiler accepts anyway: pbr.vfx
hero materials need the `TextureColor1` layer naming - the generic fallback
`TextureColor` compiles to DEFAULT textures (a recolor comes out vanilla).
Every compile-side extraction passes it; preview-only extractions don't need it.
Subcommands (see
`Program.cs` switch): `pack`, `extract`, `extractall`, `list`, `decode` (`.vsnd_c` →
playable audio, used for "compare to original" and downloads), `decompile`
(`.vsndevts_c` → KV3 text, used to import other mods and refresh vanilla data),
`texture` / `texturebatch` (`.vtex_c` decode, used for hero portraits and item icons),
`heroes` (hero roster/portrait queries).
Shipped **self-contained**: `npm run build:helper` (in `app/`) publishes a single-file
`tools/vpk-helper/dist/vpk-helper.exe` (~92MB, no .NET runtime needed); the tauri build
bundles it as a resource via `beforeBuildCommand: npm run build:bundle`. `vpk.rs` runs a
`.exe` directly or a `.dll` via `dotnet`. Path resolution prefers `dist/vpk-helper.exe`
(autodetect checks the bundled resource dir + a dev parent-walk).

### Frontend (`app/src`)
React 19 + Vite 7 + Tailwind v4 + `motion`. `lib/api.ts` is the typed wrapper around every
Tauri command; `types.ts` mirrors the Rust types (camelCase). State lives in `App.tsx`
(slots keyed by id, pools keyed by `eventName::arrayKey`); project state autosaves
(debounced) to the OS app-data dir via `save_state`/`load_state`; settings persist
durably via `save_settings`/`load_settings` (app-data `settings.json`) with a localStorage
cache for instant first paint (`lib/settings.ts`, with `buildCompileConfig` +
`installSrcVpk`).

**Tabs.** The sidebar is resizable (drag handle on its edge; dbl-click resets; width in
localStorage) and organizes into tinted sections: HEROES (mint #a7fff1) and
ITEMS (orange) buttons, plus two collapsible masters sharing one render path (navItems
`master` items, `tint` sky|violet skins): "WALL ART" (violet; nests `posters` "Static
Art" + `animatedart` "Animated Art" = `AnimatedArt.tsx`) and "SOUNDS" (sky) nesting the
`TAB_CATEGORIES` groups (Match / In-game / Game SFX) plus `ui`, `unsorted`, and
`replacesounds` (labeled "All Sounds") with animated collapse/expand. Slot groups:
(`intro`, `match`, `stingers`, `brawl`, `urn`, `rift`, `midboss`, `powerups`, `teamobj`,
`sinners` (the Sinner's Sacrifice soul vault - `soundevents/npc/neut_vaults.vsndevts`,
incl. `track_2.track_vsnd_files` scalar slots for the hit jingles), `shop`, `gameplay`,
`combat`, `mapsfx`, `ambience`, `npcs`, `ui`). Non-slot tabs: `items`
(Deadlock-style shop UI, per-item sound events, `ItemsTab`), `replacesounds` (loose-file
browser over ~79k game sounds, `SoundBrowser` + `OverrideEditor`), `unsorted`
(auto-discovered events from new patches; slots created dynamically with
`AUTO_SLOT_PREFIX`/`IMPORT_SLOT_PREFIX` ids), `customserver` (config editor + randomizer
+ hosting, `CustomServer`/`ServerLogPanel`/`lib/rconActions.ts`), `modcombiner`
(`ImportedMods` — behind `experimentalModCombiner`, but the tab stays visible while
mods are already bundled so nothing ships invisibly; bundled mods keep compiling
either way; each bundled mod card has a "retex" button opening `ModRetexture`:
pick any texture inside the vpk via `list_vpk_textures`, preview via
`decode_pak_texture`, drop art or hue-shift → `mod_texture_overrides`; imports
also accept a FOLDER of loose files in game layout — the whole vpk layer is
dir-transparent and `cache_pack` returns dirs as-is, so the folder is a LIVE
source re-read every compile; a dir without the `.eim_cache_v` marker is a
"live folder": `pack_scan` flags it, the build stamp fingerprints its whole
tree via `live_dir_ident` so in-folder edits dirty the stamp, and
`import_asset_dirs_listed`/`scan_pack_contents`/`pack_scan` drop `.`/`__`
housekeeping trees so `.git` never ships),
`posters` (replace in-world posters/signs/graffiti: `PostersTab` +
`src/data/posterManifest.json`, the atlas-rect index generated by
`tools/poster-manifest/` — v2 regions are GROUND TRUTH from the maps' UVs (helper
`worldrects` mines every map's world geometry; `curate_uv.py` merges/curates; since
2026-11-27 regions carry `tints` (each overlay placement's draw-call `m_vTintColor`:
the white graffiti sheets are only ever seen coloured, shown as dots + a multiply
preview in the tab) and `partOf` (inside a bigger placed rect = on the map, not
`unused`; the canvas draws big regions first so those stay clickable), and
`--matrefs` gives each sheet every material sharing its colour texture (the
posters_illum colour variants); recipe + findings in the tool's README; the old
trans-mask detector was wrong on gutterless text sheets: it fused sign rows and split
words per letter) — NOTE the four `hideout/*` sheets (category "hideout":
the hideout's painting atlases, MODEL materials under `models/hideout/materials/`)
are HAND-ADDED, a manifest regen must keep them, and `poster_sheet` accepts
`models/` material paths for them (and `vmat_color_ref` must keep accepting
models/ color refs - a materials/-only filter broke all four sheets); the 14
`signage/*` sheets (materials/signage/ posters/billboards/museum banner/hologram/
skybox neon, region-less: users draw custom regions; `signage/diner_01` added
2026-10-20 via `EXTRA_SHEETS`, mined regions) are hand-added the same way -
the generator only mines materials/overlays/, so regens must keep BOTH families — drop a PNG on a sheet region; compile decompiles the
`materials/overlays` material from the pak via the helper's `material` cmd, ffmpeg-
composites the art into the rect (+ white-fills the trans rect for cut-out posters),
strips VRF's "Compiled Textures" block, recompiles the `.vmat`, and stages the
`.vmat_c`+`.vtex_c` at vanilla paths - `poster_staged_rels` (shared with hero
textures) must ship the compiler-SYNTHESIZED `_vmat_g_*` textures too (and hero
textures carry an optional `look` = `MaterialLook` {tint, glow, outline}:
`apply_material_look` + `set_vmat_param` rewrite single `"key"\t"value"` lines of the
decompiled vmat text (replace in place, else add before the layer's closing brace;
`F_SELF_ILLUM` glow forces `TextureSelfIllumMask1` white when `whole_material`, since
the mask's imageless value is black = no glow; colours are written in gamma as picked,
the shader linearises); UI = `MaterialLookEditor` in HeroDetail, shader
defaults/ranges in `src/data/materialParams.ts`, a look-only override compiles with
vanilla art, proven vs the CSDK in `e2e_hero_texture`), found by
byte-scanning the compiled vmat_c's `.vtex` refs: a generated name vanilla
doesn't ship dangles and breaks the material in game, Ivy's black-eyes bug,
e2e `e2e_hero_texture_ivy_no_dangling_refs`), `jumpscares` / `deathmedia` / `abilitymisses` (three tabs under a red "UI mods" sidebar master, `UI_MODS_TABS`, all rendering `DigimodTab` with a `section` prop over the ONE shared `project.digimod` config — appears when
`digimod_detected` finds the engine in installed paks, the project configures it, or
the plain `enableJumpscares` Preferences toggle opts in (build your own from the blank
`DEFAULT_DIGIMOD` template, no installed mod needed);
video cards use disk-cached ffmpeg thumbnails + hover-to-play, adding a video
auto-extracts its audio into the shared sound library, sounds have a Waveform clip
editor), `uimaster` (`UiMasterTab` + `PanoramaPreview`/`lib/panorama.ts` — browse/edit
panorama layouts+styles with an approximate live HTML preview and a push-to-eim_dev
test loop; behind `experimentalUiMaster`), `customserver` (behind `experimentalServer`),
and `effects` (VFX recolor, `EffectsBrowser`/`EffectPreview` — behind
`settings.experimentalEffects`; experimental toggles are AUTHORITATIVE: hidden tabs'
overrides are also excluded from compiles). `menuart` (`MenuArtTab`, always visible) replaces the game's screen art:
curated play-page mode-card/portrait slots + any `panorama/images/` path by
hand; previews decode via `decode_pak_texture` (app-data cached) and entries
are plain `iconMods` (`menuart_` id prefix), so the icon pipeline compiles
them with zero extra machinery. `modelswap` (`ModelSwapTab`, always visible: "Model
Replacement") is the frontend of `models.rs`: hero picker (roster) → Blender
kit + checklist → FBX/DMX pick + preflight display → material override
dropdown → Build (CS2 compile feed) → `modelOverrides` entries with
enable/rebuild/remove; shows a CS2-setup banner until `cs2Root` is set.
`packbuilder` (`PackBuilderTab`, always visible)
organizes pack content into named modules (the future split points for
standalone releases): App.tsx flattens every subsystem into stable content keys
(`slot:<id>`, `icon:<id>`, `sound:/effect:/poster:/herotex:<id>`,
`ui:<targetRel>`, `mod:<vpk basename>`, units `digimod`/`gameplay` - machine
independent on purpose so modules survive Shared Pack sync) and membership
lives in `project.modules` (frontend-only field like `digimod`; profiles
persist untyped JSON so Rust needs no schema). "Sort Core by content type"
seeds kind buckets NON-destructively (only moves unassigned items). Phase 2
(built): "Export modules" compiles each selected module into its own
standalone `pak01_dir.vpk` under `<chosen>/<module name>/` - same pipeline via
`buildCompileConfig` with module-filtered arrays + module-scoped
importedMods/credits + `exportOnly: true` (no stamps/install), gameplay gated
identically to CompileBar; and a live conflict banner (warn, never block)
flags modules shipping the SAME output file (the lower-addon-slot-wins
clobber): events relpath for merge slots vs stock ref for direct-replace
slots (shared rule `slotNeedsEventsMerge` + `directReplaceTarget`), poster
SHEETS not regions, digimod↔UI-Master both claiming base_hud; bundled vpk
interiors are NOT inspected by the CONFLICT banner (noted in UI), but each
Bundled-mod row has a "contents" expander (`BundledContents`,
`scanPackContents`-backed, module-level scan cache) listing the vpk's files
by category with per-file/per-category excludes writing
`settings.importedModExcludes` - the same store Preview build's Save manages,
honored by compiles + module exports as-is. Phase 3 (built): "Package for
release" (on by default) zips each CLEAN module build (vpk + README, via the
`zip` crate: `packsync::package_release`, cmd `package_module_release`) and
writes a paste-ready `description.txt` (App.tsx `buildModuleReleaseText`:
what's-inside summary, install steps, module-scoped `buildCreditsText`
credits, tools-page plug); partial builds never get zipped; per-module Show
reveals the zip, "Copy text" copies the description. `particleguide` (`ParticleReference`,
always visible) is a read-only reference of every particle function class with
descriptions + the values vanilla ships; its data (`src/data/particleCatalog.json`)
is generated by `tools/particle-catalog/` (decompile sweep → `build-catalog.mjs` →
`build-app-data.mjs`; curated text lives in `annotations.mjs`; `build-graph.mjs`
adds `particleGraph.json` = parent/child graph + vdata owners) — regenerate after
game patches, the app never mines at runtime; classes absent from the previous
shipped JSON get a NEW badge. The effect Inspector (`ParticleOutline`, opened from
the Guide or an Effects row) outlines any particle via `read_particle_text` +
`lib/kv3.ts`, walks to the root system via the graph, deep-links functions into the
Guide, and `open_in_particle_editor` stages the source tree into the CSDK's
`eim_inspect` addon and launches `Deadlock_with_tools.exe -asset <vpcf>`. Effects
recolors support gradient drivers (age/noise/index/rope/time + custom stops) and
every effect source is header-normalized to vpcf63 before compiling
(`normalize_vpcf_header`: the CSDK hard-fails on vpcf64+ and silently strips
newer ops from vpcf61). The Heroes tab drills portrait grid (`HeroGrid`)
→ per-hero abilities/sounds/voicelines (`HeroDetail`, `HeroSoundsSection`,
`VoicelinesPanel`). `hero_detail` (cache `detail_v8_<code>.json`, core =
`hero_detail_at`, real-data test `e2e_hero_cards_fold_rules`) puts the vdata-referenced
events on each ability card, then FOLDS the rest of the hero's file in by four signals
(ref folder `a<N>`, `A<N>` name segment, event-name family of a vdata event, ability-name
prefix). Gun/foley events (`hero_sound_category` gunfire/movement) never fold via a
gun/foley-named family or a weak (first-segment-dropped) name key - they belong to the
"More sounds" Gunfire/Movement sections (Grey Talon's `Greytalon.Wpn.*` used to ride
Power Jump). Valve reuses other kits' files on some hero events (Billy's Blasted healing
= Rescue Beam's heal clip, Slork's invis = Haze smoke bomb): those rows carry a
`sharedNote` rendered under the slot instead of being hidden - they ARE the game data.
`ModMenuOverlay` is a separate always-on-top window (F8 in-game mod
menu / RCON admin).

**Game-update self-heal (2026-09-29):** every hero / item read goes through
`game_data_refresh_needed` (commands.rs): it compares `pak01_dir.vpk`'s
`len|mtime` stamp with app-data `game_pak.stamp` and, on a change, wipes every
pak-derived cache once (hero_portraits vdata + detail/vo/herosnd/roster json +
hero_images/ability_icons, hero_textures `mats_*`, items roster/details/icons,
`decoded/stock_*` previews) and forces that read to rebuild. Before this the
caches only rebuilt on an explicit `refresh` no UI path ever sent, so a patch
left Heroes/Items on the old roster. Sound events still go through "Fix for new
patch" (the compile bar's own stamp check).

**Chrome.** A ⚙ cog opens `SetupSection` as a modal (paths + toggles like
`includeUiSounds` and `experimentalEffects`); `ProfileSwitcher` in the top bar
switches/creates/renames named mod configs; sticky `CompileBar` drives compile **and
install** (Add-next-free vs Replace-slot-N, install-after-compile, patch-gameinfo, a
one-shot "Compile, Install & Launch", plus "Fix for new patch" = refresh vanilla +
rediscover events + recompile - hidden unless Settings > Experimental
`experimentalPatchFix` since 2026-11-27 (too buggy to push on everyone; compiles
still refresh stale vanilla events from the pak themselves) - and "Full merge" pack import). `FirstRunWizard` shows on
first launch (`firstRunDone`) and runs one-click setup (autodetect → import live game
music data). Waveform peaks are cached in-memory (`lib/peaksCache.ts`); `lib/songHash.ts`
fingerprints a song to skip unchanged recompiles. `lib/dataCache.ts` session-caches all
game-data reads and `preloadGameData` warms every hero's detail/sounds/images at boot
(HeroGrid shows the progress). The Backdrop renders the user's sigil (two inlined SVGs
from `app/public/backdrop/`, class names namespaced per file — inline SVG styles are
document-global) tinted by the active tab accent, with a JS spin driver that kicks on
category switches. A compile shows a 0-100% bar plus the "compile crew" sprites
(`app/public/loading/`). The sound clipboard (`lib/soundClipboard.ts`) copies a track +
its edits between slots.

### Adding a new tab / slot
Add the slot(s) with a new `group` + `events_relpath` in `project.rs`
`default_for_match_intro()`, add a `TAB_LABELS` entry and an `accentFor` color in
`App.tsx` (and add the group to `TAB_CATEGORIES` there if it belongs under a collapsible
category like "Map"). Note `reconcileProject()` in `App.tsx` merges saved state with the
current defaults, so new default slots appear for existing users automatically.

## Repo conventions / notes

- **Private notes (`docs/private/`, git-ignored, NOT in the public repo):** a friend's
  reference docs for Deadlock modding, kept as a separate PRIVATE git repo cloned into
  that folder (absent on a fresh public clone - never assume it exists; never copy its
  contents into tracked files or quote it in commits/changelogs). When present, read
  before touching the related code: `SHADING.md` + `DEADLOCK-PBR.md` (every `pbr.vfx`
  parameter with defaults/ranges/colour spaces read from the shader; measured NPR, tonemap
  and bloom; tints are authored in GAMMA and must be linearised before multiplying a
  linear texture; `.vmat_c` edits must stay surgical) for `compile.rs` hero textures /
  posters / any material writer; `source2-ragdolls-physics.md` (Deadlock's 19-body /
  18-conical-joint hero ragdoll reference, what the compiler bakes into PHYS, and the
  gotchas: two shape/joint lists = explosion, no body on `root_motion` so vertices or
  weapon bones weighted there stretch on death) for `models.rs`; `DEVELOPMENT.md` is
  the friend's own launcher project (GodHand/Hellcat), context only.
- Extracted Valve game content and tool binaries are **git-ignored** and not shared:
  `ModFiles/`, `sounds/`, `soundevents/`, `compilerstuff/`, `VanillaFiles/`, plus build
  output. Several tests read `ModFiles/soundevents/music.vsndevts`, so they require those
  files present locally (the e2e compile test additionally needs the CSDK toolchain).
  NOTE `ModFiles/soundevents/music.vsndevts` is deliberately the COMMUNITY-MERGED file
  (King = stock + kingintro + kingintro2, Mother = stock + 3): kv3-core's `real_file`
  tests assert those pools. Don't overwrite it with a vanilla decompile (a copy lives in
  app-data `packs/OldMegapack_*/MERGEDSoundevents/soundevents/`); the OTHER ModFiles
  soundevents are plain vanilla decompiles and can be refreshed freely.
- **After a Deadlock patch** (done 2026-11-27, ClientVersion 6880; before that
  10-20/6801 Nurse Harrow, 10-16/6790 and 09-29/6712). FIRST: `vpk-helper list <pak>`
  and diff against the previous listing, kept DURABLY as `VanillaFiles/paklist_<version>.txt`
  (git-ignored; `paklist_6880.txt` is the latest - older scratchpad copies got cleared,
  so 11-27 had no listing to diff) - it tells you which systems the patch touched;
  also check the user's `gameinfo.gi` (every update resets it to vanilla). 11-27 also
  refreshed `ModFiles/soundevents` (all but the community `music.vsndevts`) so the
  next event diff starts from 6880, and the particle corpus refresh now swaps in a
  fresh decompile (it used to keep systems the patch deleted). Then: decompile every
  `soundevents/*.vsndevts_c` from the new pak and diff event names against the last
  refresh, then check `project.rs` defaults + `soundBaseline.json` pins against them
  (dead events get remapped/retired, never left pointing at nothing); re-mine the
  poster manifest (helper `worldrects` on every `maps/*.vpk` -> `curate_uv.py`; regions
  only retired maps placed flip to `unused`); `refresh_corpus` + the particle-catalog
  build chain; re-measure `MenuArtTab` curated card dims from the pak; diff
  `scripts/heroes.vdata` hero keys (new/removed heroes need no code, the roster is
  data-driven; `experimental` = DISABLED only - Valve leaves `m_bInDevelopment` on
  playable heroes, e.g. Violet/Baba on 2026-10-16); run the ignored e2e tests (`e2e_real_compile_to_vpk`,
  `e2e_hero_cards_fold_rules`, `e2e_poster_replace`, `e2e_hero_texture*`,
  `e2e_dynpaint_hideout_compiles`) - a helper/VRF format bump shows up there first.
  **Wall Art manifest regen (recipe in `tools/poster-manifest/README.md`):**
  `map_models.py` (every model a map can show: vdata-defined props + the models
  inside the map package) -> `worldrects ... "materials/overlays/,models/hideout/
  materials/,materials/signage/" <map>_models.txt` (skin-aware: credits every
  material-group alternate) -> `curate_uv.py`. Geometry alone misses prop-shown art
  (subway advert posters, banners), and `load_maps` must clamp edge-overshooting
  quads (the fireplace Patron Portrait is u 0..1.031 - dropping it hid the sheet).
  New in-game sheets go in `EXTRA_SHEETS` (colour-textured only; mask-only sheets
  cannot be painted). `e2e_poster_sweep_live` compiles a replacement on EVERY sheet
  (`EIM_SHEET=a,b` to focus + assert).
  **New hero:** `EIM_HERO=<code> cargo test -p app --lib -- --ignored e2e_hero_smoke_live
  --nocapture` checks everything the Heroes tab derives for them from the LIVE pak
  (roster flags + card, ability cards + decoded icons, folded sound events, hero
  vsndevts, VO file, background + name logo); no `EIM_HERO` = sweep every released hero
  (report only). Hero data is fully data-driven, so a new hero needs no code - the
  smoke test is how you prove it (Ratking, 2026-10-02: 4 cards/4 icons/36 events).
  Display names come from the LOOSE localization file beside the pak
  (`resource/localization/citadel_gc_hero_names/citadel_gc_hero_names_english.txt`,
  `hero_<code>:n` + `hero_<code>_sort:n`, `hero_loc_names`); the logo-svg stem is only
  the fallback (it keeps dev codenames: deadpack = Deadman Danny). `e2e_hero_names_live`
  fails if a released hero has no localized name.
- Deadlock is installed at `D:\SteamLibrary\steamapps\common\Deadlock`; the CSDK toolchain
  used for verified compiles is `Reduced_CSDK_12`. Real paths are configured at runtime in
  the app's Setup panel (and auto-detected via `autodetect_paths`).
- **`app/src/App.css` must stay imported in App.tsx** (it silently wasn't for weeks —
  every animation was dead). It may contain ONLY eim-* animation/effect rules; never
  restyle bare elements (`button`, `input`, `:root`) globally — that fights Tailwind.
- **UI copy style: never use em-dashes ("— ") in user-visible text** (labels, hints,
  toasts, Rust step details). Use " - ", commas, colons. Also: no emoji in the UI —
  monochrome glyphs (✕ ▶ ⚙ ⧉) that inherit text color only.
- **Browser preview debugging:** with the dev server up, the real frontend renders in a
  normal browser at `localhost:1420` (a `__TAURI_INTERNALS__` guard skips native-only
  hooks; invoke-backed data just no-ops). Claude can drive Chrome against it to verify
  UI changes visually — use it instead of guessing at geometry/styling.
- **Icons:** window/taskbar icon comes from `app/src-tauri/icons/` (generated via
  `npx tauri icon <1024px png>`; the source art is `app/public/MMMIcon.svg`). Changing
  icon files does NOT trigger a rebuild — touch `build.rs`/`tauri.conf.json` so the exe
  re-embeds them; Windows may also cache stale icons (`ie4uinit.exe -show`).
- `citadel/grimoire` in the user's gameinfo.gi is NOT vanilla — the third-party GRIMOIRE
  launcher injected it. Our dev-push uses our own `citadel/eim_dev` instead.
- Vite serves `app/public/` case-SENSITIVELY even on Windows (logo 404'd over
  `MMMLogo.svg` vs `MMMlogo.svg`).
- The user's local `ModFiles` events file can be **stale** vs the installed game (stock
  refs drift); the helper `decode` has a fuzzy stem-prefix fallback for previews, and
  `refresh_vanilla` re-decompiles the live pak to fix drifted stock refs. The
  settings-side `knownSoundEvents` baseline (seeded on first "Fix for new patch") is
  what makes later fixes surface only *new* patch events in the Unsorted tab.
