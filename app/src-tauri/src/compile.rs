//! The one-button compile pipeline.
//!
//! Per the confirmed CSDK invocation, audio compiles DIRECTLY (mp3/wav ->
//! `.vsnd_c`) via `resourcecompiler -i <src> -game <gameDir> -f`, run from the
//! compiler's bin dir, with output mirroring the content path under the game
//! root. The events file is merged with kv3-core (owned entries only), backed
//! up, written into the game tree, compiled, then everything is staged and
//! optionally packed into a VPK.
//!
//! `skipCompile` lets the merge/backup/stage/pack path run without a working
//! resourcecompiler (used in tests and while the toolchain is being matched).

use crate::vpk;
use kv3_core::EventMerge;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SongCompile {
    pub sound_name: String,
    pub source_audio: String,
    pub trim_start: f64,
    pub trim_end: f64,
    pub gain_db: f64,
    #[serde(default)]
    pub fade_in: f64,
    #[serde(default)]
    pub fade_out: f64,
    #[serde(default)]
    pub looping: bool,
    /// Extra tracks mixed under this one at render time (ffmpeg amix). The
    /// events file never sees them - the output is still one audio file.
    #[serde(default)]
    pub layers: Vec<crate::audio::Layer>,
    /// Bite length + effect chain (flattened: biteMode/biteSeconds/fx).
    #[serde(default, flatten)]
    pub spec: crate::audio::RenderSpec,
    /// Hash of the current {source,trim,gain,fades,looping,name}. When this equals
    /// `last_compiled_hash` and the `.vsnd_c` already exists, render+compile are
    /// skipped. `None` disables the skip (always (re)compile).
    #[serde(default)]
    pub current_hash: Option<String>,
    /// Hash recorded after this song's last successful compile.
    #[serde(default)]
    pub last_compiled_hash: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EventCompile {
    pub event_name: String,
    #[serde(default = "default_array_key")]
    pub array_key: String,
    pub stock_entry: String,
    /// Where this event's tracks live in the content tree (and thus what their
    /// `.vsnd` refs start with) — each event's "respective" directory, usually
    /// derived from its stock sound. None/empty = the global `sound_folder`.
    #[serde(default)]
    pub sound_folder: Option<String>,
    /// "auto" or "manual"
    pub duration_mode: String,
    #[serde(default)]
    pub duration_manual: Option<f64>,
    #[serde(default)]
    pub previous_owned: Vec<String>,
    /// Stock/foreign reference strings the user disabled (dropped from output).
    #[serde(default)]
    pub excluded: Vec<String>,
    /// Which soundevent file this slot's event lives in (relative).
    #[serde(default = "default_events_relpath")]
    pub events_relpath: String,
    /// Entries adopted from other mods (kept at original quality): their refs go
    /// into the array and their `.vsnd_c` is extracted from `source_vpk`.
    #[serde(default)]
    pub adopted: Vec<AdoptedRef>,
    pub songs: Vec<SongCompile>,
    /// Scalar event attributes to override (volume, pitch, team offsets, custom
    /// keys). Spliced into the event right after the array merge.
    #[serde(default)]
    pub attributes: Vec<AttrCompile>,
    /// The vanilla event may lack `array_key` entirely (a soundstack default
    /// the event can optionally override): write the array fresh instead of
    /// skipping the slot as "not in game". See `EventMerge::create_array`.
    #[serde(default)]
    pub create_array: bool,
    /// Duration-only edit: the slot's audio ships at the stock path (direct
    /// replace) and is longer than the event's `vsnd_duration`, so this event
    /// only needs that value raised to this many seconds. The array, the
    /// scalar `vsnd_files` form and every other byte stay exactly as shipped.
    #[serde(default)]
    pub extend_duration_to: Option<f64>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AttrCompile {
    pub key: String,
    /// JSON number, bool, or string; rendered to KV3 text at apply time.
    pub value: serde_json::Value,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AdoptedRef {
    pub reference: String,
    pub source_vpk: String,
}

fn default_events_relpath() -> String {
    "soundevents/music.vsndevts".to_string()
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CompileConfig {
    /// Addon CONTENT root where sources are written, e.g.
    /// `<csdk>/content/citadel_addons/<addon>`.
    pub content_root: String,
    /// Addon GAME root where resourcecompiler emits `_c` files (derived from the
    /// content path), e.g. `<csdk>/game/citadel_addons/<addon>`. Used to locate
    /// compiled outputs for staging.
    pub compiled_root: String,
    /// The `-game` argument: directory containing `gameinfo.gi` (the base mod),
    /// e.g. `<csdk>/game/citadel`. NOTE: distinct from `compiled_root`.
    pub game_info_dir: String,
    pub sound_folder: String,
    pub resource_compiler: String,
    #[serde(default)]
    pub ffmpeg_path: Option<String>,
    #[serde(default)]
    pub vpk_helper_path: Option<String>,
    /// Root dir containing the live vanilla/community `soundevents/` tree to read
    /// & merge into (has all other mods' entries). Each slot's events file is
    /// `<vanilla_root>/<events_relpath>`.
    pub vanilla_root: String,
    /// The live game pak. Used to auto-decompile a missing vanilla events file
    /// (e.g. a soundevents file not pulled by an earlier refresh) on demand.
    #[serde(default)]
    pub pak_path: Option<String>,
    pub output_dir: String,
    /// "folder" or "vpk"
    pub output_mode: String,
    #[serde(default = "default_vpk_name")]
    pub vpk_name: String,
    /// Also write a ready-to-share `<vpk stem>.zip` next to each packed
    /// variant vpk (combined zips carry credits.txt too). Off = stale zips
    /// are removed so an old artifact can't be uploaded by mistake.
    #[serde(default)]
    pub zip_output: bool,
    /// Write a `sounds/encoding.txt` (mp3 compress) into the content tree so the
    /// compiled audio is compressed like the community templates.
    #[serde(default = "default_true")]
    pub write_encoding_txt: bool,
    #[serde(default)]
    pub skip_compile: bool,
    /// Other mods' `pak01_dir.vpk` paths to merge in (their sounds + soundevents
    /// are unioned with ours; nothing of ours is removed).
    #[serde(default)]
    pub imported_mods: Vec<String>,
    /// Per-mod files the user DESELECTED in the import review: mod vpk path →
    /// raw internal paths (e.g. `sounds/x.vsnd_c`) to drop from the combined
    /// stage after the pack's asset dirs are extracted. BTreeMap on purpose:
    /// the whole-variant build stamp fingerprints `{cfg:?}`, and a HashMap's
    /// random iteration order would mismatch the stamp on every run.
    #[serde(default)]
    pub imported_mod_excludes: std::collections::BTreeMap<String, Vec<String>>,
    pub events: Vec<EventCompile>,
    /// Custom icon overrides: scaled + compiled to `.vtex_c` and staged so they
    /// override the game's icons.
    #[serde(default)]
    pub icon_mods: Vec<IconCompile>,
    /// Loose-file sound overrides: render + compile the user's audio to a
    /// `.vsnd_c` staged at the game's own path (no soundevent merge).
    #[serde(default)]
    pub sound_overrides: Vec<SoundOverrideCompile>,
    /// VFX recolor overrides: decompile a game particle, hue/sat-shift its colors,
    /// recompile to `.vpcf_c` and stage at the game's own path (whole-file override).
    #[serde(default)]
    pub effect_overrides: Vec<EffectCompile>,
    /// Gameplay config edits: rewrite ability property values in
    /// `scripts/abilities.vdata`, recompile to `abilities.vdata_c`, and stage it
    /// at the game's own path (whole-file override). Custom Server tab.
    #[serde(default)]
    pub vdata_overrides: Vec<VdataCompile>,
    /// Global match-wide edits: rewrite fields in `scripts/generic_data.vdata`,
    /// recompile, and stage. Custom Server → Global stats.
    #[serde(default)]
    pub global_overrides: Vec<GlobalCompile>,
    /// World-entity edits (minions/boxes/powerups): rewrite flat fields in
    /// npc_units.vdata / misc.vdata, recompile, and stage.
    #[serde(default)]
    pub world_overrides: Vec<WorldCompile>,
    /// Jumpscares/Deaths HUD mod (MoonahMasterUI): generated from templates +
    /// this config; media converted/compiled and staged into the vpk.
    #[serde(default)]
    pub digimod: Option<DigimodCompile>,
    /// Poster art replacements: decompile the atlas material from the pak,
    /// composite user art into pixel rects, recompile the `.vmat`, and stage
    /// the `.vmat_c` + `.vtex_c` at the vanilla paths (whole-material override).
    #[serde(default)]
    pub poster_overrides: Vec<PosterCompile>,
    /// Hero skin-texture overrides: decompile a hero material from the pak,
    /// swap/hue-rotate its color map, recompile the `.vmat`, and stage the
    /// `.vmat_c` + `.vtex_c` at the vanilla paths (whole-material override).
    #[serde(default)]
    pub hero_textures: Vec<HeroTexCompile>,
    /// Animated paintings (Dynamic Paintings technique by goldenboy44, used
    /// with permission): frames from a gif/video tiled into a grid texture +
    /// an exact flipbook material + the host quad model + blackouts.
    #[serde(default)]
    pub dynpaints: Vec<crate::dynpaint::DynpaintCompile>,
    /// Texture swaps inside bundled mod vpks (combined variant only).
    #[serde(default)]
    pub mod_textures: Vec<ModTextureCompile>,
    /// Custom hero models: pre-built vmdl_c artifacts (compiled via CS2
    /// Workshop Tools in the Model Replacement tab) staged at vanilla paths.
    #[serde(default)]
    pub model_overrides: Vec<ModelOverrideCompile>,
    /// UI Master: edited panorama layout/style sources, compiled and staged
    /// at the game's own paths (whole-file overrides). Experimental.
    #[serde(default)]
    pub ui_overrides: Vec<UiFileCompile>,
    /// Attribution for the bundled mods (GameBanana credits), written next to
    /// the combined artifact as `credits.txt` so a release can ship or paste
    /// it. None or blank = no file.
    #[serde(default)]
    pub credits_text: Option<String>,
    /// One-off subset export into a user-chosen folder (Options → Export…):
    /// skips the housekeeping a real compile does around its own output dir -
    /// above all "no imports → delete stale combined/", which would destroy an
    /// unrelated combined/ build in the chosen folder - and writes no build
    /// stamps (an export must never mark the real output up to date).
    #[serde(default)]
    pub export_only: bool,
}

/// One edited panorama file (UI Master): the compiled internal path it
/// shadows + the user's edited source text.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UiFileCompile {
    /// Compiled path in the vpk, e.g. `panorama/styles/hud_paused.vcss_c`.
    pub target_rel: String,
    /// Edited source (XML for vxml_c, CSS for vcss_c).
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GlobalCompile {
    /// Field name in generic_data.vdata, e.g. `m_nTier1GoldKill`.
    pub key: String,
    /// New value (bare number).
    pub value: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorldCompile {
    /// Source file, e.g. `scripts/npc_units.vdata`.
    pub file: String,
    /// Entity key, e.g. `trooper_normal`.
    pub entity: String,
    /// Field name, e.g. `m_nMaxHealth`.
    pub field: String,
    /// New value.
    pub value: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VdataCompile {
    /// Ability entity key, e.g. `ability_incendiary_projectile`.
    pub ability_key: String,
    /// Property key inside `m_mapAbilityProperties`.
    pub prop_key: String,
    /// New value (string; keeps unit suffixes like `20m`).
    pub value: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SoundOverrideCompile {
    /// The vanilla `.vsnd` path to shadow (drives output + staging paths).
    pub target_ref: String,
    pub source_audio: String,
    /// Extra tracks mixed under this one at render (the direct-replace path
    /// carries a slot track's layers through).
    #[serde(default)]
    pub layers: Vec<crate::audio::Layer>,
    /// Bite length + effect chain (flattened), same as SongCompile.
    #[serde(default, flatten)]
    pub spec: crate::audio::RenderSpec,
    #[serde(default)]
    pub trim_start: f64,
    #[serde(default)]
    pub trim_end: f64,
    #[serde(default)]
    pub gain_db: f64,
    #[serde(default)]
    pub fade_in: f64,
    #[serde(default)]
    pub fade_out: f64,
    #[serde(default)]
    pub looping: bool,
    #[serde(default)]
    pub current_hash: Option<String>,
    #[serde(default)]
    pub last_compiled_hash: Option<String>,
    /// Content-relative `.vsnd_c` of a previous identical render at a
    /// DIFFERENT path: the slot's merge-path output from before it qualified
    /// for direct replace. When the params are unchanged but the stock path
    /// was never compiled, that file is copied instead of re-rendering - the
    /// source audio may be long gone (temp-cache decodes get cleaned up).
    #[serde(default)]
    pub reuse_from: Option<String>,
}

impl SoundOverrideCompile {
    /// content/game-relative folder + stem the compiled file lands at, derived
    /// from `target_ref` (e.g. `sounds/vo/atlas/x.vsnd` -> `("sounds/vo/atlas", "x")`).
    fn folder_stem(&self) -> (String, String) {
        let rel = self.target_ref.trim_matches('/');
        let rel = rel.strip_suffix(".vsnd").unwrap_or(rel);
        match rel.rsplit_once('/') {
            Some((dir, stem)) => (dir.to_string(), stem.to_string()),
            None => (String::new(), rel.to_string()),
        }
    }
    /// content-relative `.vsnd_c` path (the staging + override target).
    fn vsnd_c_rel(&self) -> String {
        let (dir, stem) = self.folder_stem();
        if dir.is_empty() {
            format!("{stem}.vsnd_c")
        } else {
            format!("{dir}/{stem}.vsnd_c")
        }
    }
    fn up_to_date(&self, skip_compile: bool, compiled_exists: bool) -> bool {
        !skip_compile
            && self.current_hash.is_some()
            && self.current_hash == self.last_compiled_hash
            && compiled_exists
    }
    /// Whether a missing compiled target can adopt `reuse_from` instead of
    /// re-rendering: the params are unchanged since the last good compile,
    /// the render just never happened AT THIS PATH (the slot switched from a
    /// merge to direct replace, which moved the output to the stock path).
    fn can_reuse_prev(&self, skip_compile: bool, compiled_exists: bool) -> bool {
        !skip_compile
            && !compiled_exists
            && self.reuse_from.is_some()
            && self.current_hash.is_some()
            && self.current_hash == self.last_compiled_hash
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EffectCompile {
    /// The vanilla `.vpcf` path to shadow (drives output + staging paths).
    pub target_ref: String,
    /// Hue rotation in degrees applied to every color literal (phase for animated).
    #[serde(default)]
    pub hue: f32,
    /// Saturation multiplier (1.0 = unchanged).
    #[serde(default = "default_one")]
    pub saturation: f32,
    /// "static" | "rainbow" | "pulse".
    #[serde(default = "default_static")]
    pub mode: String,
    /// Gradient sampling driver: "age" | "noise" | "index" | "rope" | "time".
    /// None = "age" (normalized particle lifetime).
    #[serde(default)]
    pub driver: Option<String>,
    /// Custom gradient stops; None = built-in rainbow wheel / pulse pair.
    #[serde(default)]
    pub gradient_stops: Option<Vec<crate::project::GradientStop>>,
    /// Loop period in seconds for the "time" driver (effective default 3.0).
    #[serde(default)]
    pub cycle_secs: Option<f32>,
    #[serde(default)]
    pub current_hash: Option<String>,
    #[serde(default)]
    pub last_compiled_hash: Option<String>,
}

fn default_one() -> f32 {
    1.0
}

fn default_static() -> String {
    "static".to_string()
}

impl EffectCompile {
    /// content-relative `.vpcf` source path (where we write the recolored source).
    fn vpcf_rel(&self) -> String {
        self.target_ref.trim_matches('/').to_string()
    }
    /// content-relative `.vpcf_c` path (the staging + override target).
    fn vpcf_c_rel(&self) -> String {
        format!("{}_c", self.vpcf_rel())
    }
    fn stem(&self) -> String {
        let r = self.vpcf_rel();
        r.rsplit('/').next().unwrap_or(&r).trim_end_matches(".vpcf").to_string()
    }
    fn up_to_date(&self, skip_compile: bool, compiled_exists: bool) -> bool {
        !skip_compile
            && self.current_hash.is_some()
            && self.current_hash == self.last_compiled_hash
            && compiled_exists
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DigimodCompile {
    /// Custom in-game F8 menu title; None/empty = the stock
    /// "MoonahMasterUI (Mod Maker)".
    #[serde(default)]
    pub title: Option<String>,
    pub rng_interval: u32,
    pub scare_chance: u32,
    pub death_chance: u32,
    pub scares: Vec<DigiEntry>,
    pub deaths: Vec<DigiEntry>,
    /// Ability-miss entries: play when a watched ability's HUD progress bar
    /// ends early (the cast was wasted). Each entry names the ability (HUD
    /// class or displayed name) and optionally the hero.
    #[serde(default)]
    pub misses: Vec<DigiEntry>,
    /// Chance (0-100) an ability miss plays a video.
    #[serde(default = "default_miss_chance")]
    pub miss_chance: u32,
    /// Log every watched ability window to the in-game console
    /// (`[MoonahUI] ability ...`) so the miss rule can be tuned live.
    #[serde(default)]
    pub miss_debug: bool,
    /// Death probe: on every death, log what the HUD says about the killer
    /// (death damage summary + kill feed) to the in-game console
    /// (`[MoonahUI] death-probe ...`) - groundwork for a "killed by hero"
    /// trigger.
    #[serde(default)]
    pub death_debug: bool,
    /// The sound library: each becomes a `Moonah.<id>` sound event, shareable
    /// across any number of entries (like the user's original mod, where
    /// several death videos played the same event).
    #[serde(default)]
    pub sounds: Vec<DigiSound>,
    /// Other base_hud-overriding UI mod vpks to merge in: their panorama
    /// files ride along raw and the digi hooks are injected into THEIR
    /// base_hud (two HUD mods can't coexist as separate paks).
    #[serde(default)]
    pub merge_vpks: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DigiSound {
    pub id: String,
    /// User's source audio file (any format — rendered to wav for the compiler).
    pub source_audio: String,
    /// Soundevent volume (Base.UI scale; the original mod used 0.1-5).
    #[serde(default = "default_digi_volume")]
    pub volume: f64,
    /// Clip: seconds trimmed off the front.
    #[serde(default)]
    pub trim_start: f64,
    /// Clip end (seconds into the source); <= trim_start means "to the end".
    #[serde(default)]
    pub trim_end: f64,
    /// Gain in dB applied at render (separate from the soundevent volume).
    #[serde(default)]
    pub gain_db: f64,
    #[serde(default)]
    pub fade_in: f64,
    #[serde(default)]
    pub fade_out: f64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DigiEntry {
    /// Stable id (sanitized into file stems + Moonah.* event names).
    pub id: String,
    /// Display name (report steps + in-game test buttons).
    pub name: String,
    /// "video" | "image".
    pub kind: String,
    /// User's source file (any video format, or a PNG for images).
    pub source_media: String,
    /// Seconds on screen.
    pub show: f64,
    /// "fullscreen" | "banner".
    pub preset: String,
    /// Optional sound-library id played alongside (see `DigimodCompile::sounds`).
    #[serde(default)]
    pub sound_id: Option<String>,
    /// Ability-miss entries only: the HUD class of the watched ability
    /// (`ability_gravity_lasso`) or its displayed name ("Spirit Lasso").
    /// Empty = any ability.
    #[serde(default)]
    pub ability: Option<String>,
    /// Ability-miss entries only: the hero's HUD class (`hero_astro`).
    /// Empty = any hero.
    #[serde(default)]
    pub hero: Option<String>,
    /// Ability-miss entries only: the window length (seconds) under which
    /// the cast counts as a miss. The HUD bar dropping `active` before this
    /// many seconds = wasted cast.
    #[serde(default = "default_miss_under")]
    pub miss_under: f64,
    /// Ability-miss entries only: after a short (miss-length) window ends,
    /// how long to wait for a FOLLOW-UP window before calling it a miss. A
    /// hit brings the bar back (Spirit Lasso: cast window, then the pull);
    /// a window reappearing within this grace = hit, nothing plays.
    #[serde(default = "default_hit_grace")]
    pub hit_grace: f64,
    /// Ability-miss entries only: play on the HIT instead (the moment the
    /// follow-up window appears) rather than on the miss.
    #[serde(default)]
    pub on_hit: bool,
    /// Entrance style: "slide" (in from the left), "fade" or "pop" (scale
    /// up). None = the preset's own (banner slides, fullscreen fades).
    #[serde(default)]
    pub anim: Option<String>,
    /// Entrance / exit transition lengths in seconds. None = the preset's
    /// own (banner 2.0 / fullscreen 0.1; exit defaults to the entrance).
    #[serde(default)]
    pub enter_secs: Option<f64>,
    #[serde(default)]
    pub exit_secs: Option<f64>,
    /// Continuous motion while shown: "none", "spin" (rotate in place) or
    /// "orbit" (circle the spot). None = none.
    #[serde(default)]
    pub motion: Option<String>,
    /// Seconds per revolution of the motion. None = 2.
    #[serde(default)]
    pub motion_secs: Option<f64>,
    /// "badge" preset only: top-left position + size in the HUD's 1920x1080
    /// reference space (None = beside ability 4: 1042, 970, 100).
    #[serde(default)]
    pub pos_x: Option<f64>,
    #[serde(default)]
    pub pos_y: Option<f64>,
    #[serde(default)]
    pub size: Option<f64>,
    /// Blink while shown: visible `blink_on` s, hidden `blink_off` s, repeat
    /// for the whole show time (None = 0.7 / 0.3).
    #[serde(default)]
    pub blink: bool,
    #[serde(default)]
    pub blink_on: Option<f64>,
    #[serde(default)]
    pub blink_off: Option<f64>,
    /// Draw ABOVE the player HUD (ability bar, health) instead of behind it.
    /// The behind-HUD layer is the historical default for fullscreen scares.
    #[serde(default)]
    pub above_hud: bool,
    /// Death entries: play only when one of these heroes killed you (hero
    /// codenames, e.g. "magician" = Sinclair). Empty = any other death.
    #[serde(default)]
    pub killed_by: Vec<String>,
}

fn default_hit_grace() -> f64 {
    0.6
}

/// Generic fallbacks only (an entry always arrives with explicit values from
/// the app). The tuned per-hero numbers live on the frontend's presets:
/// Holliday's Spirit Lasso = 0.55 s window / 0.27 s grace, NOT these.
fn default_miss_under() -> f64 {
    0.4
}

fn default_digi_volume() -> f64 {
    3.0
}

fn default_miss_chance() -> u32 {
    100
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PosterCompile {
    /// Manifest sheet id (unique per color texture), e.g. `posters_bodega_comp1`.
    pub sheet_id: String,
    /// Every `.vmat` sampling this sheet (all are decompiled + recompiled so no
    /// surface keeps the vanilla art), e.g.
    /// `["materials/overlays/posters_bodega_comp1.vmat"]`.
    pub materials: Vec<String>,
    /// Friendly label for report steps.
    pub label: String,
    /// Pixel rect inside the sheet's color texture.
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
    /// Opaque fraction of the vanilla trans mask inside the rect; below ~0.98
    /// the trans texture gets the rect painted white so full-frame art isn't
    /// clipped to the old cut-out silhouette.
    #[serde(default = "default_one")]
    pub alpha_coverage: f32,
    /// Absolute path to the user's source image.
    pub source_image: String,
    /// "cover" | "contain" | "stretch".
    #[serde(default = "default_cover")]
    pub fit: String,
    /// Clockwise rotation applied before fitting: 0 | 90 | 180 | 270.
    #[serde(default)]
    pub rotation: u32,
    /// Erase mode: blank the region's trans mask instead of compositing art.
    #[serde(default)]
    pub erase: bool,
    #[serde(default)]
    pub current_hash: Option<String>,
    #[serde(default)]
    pub last_compiled_hash: Option<String>,
}

fn default_cover() -> String {
    "cover".to_string()
}

impl PosterCompile {
    fn up_to_date(&self, skip_compile: bool, compiled_exists: bool) -> bool {
        !skip_compile
            && self.current_hash.is_some()
            && self.current_hash == self.last_compiled_hash
            && compiled_exists
    }
}

/// One hero skin-texture override: swap the material's color map for user art
/// (stretched to the vanilla map's size so the UVs line up) and/or hue-rotate
/// it, then recompile the material at the vanilla path.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HeroTexCompile {
    /// Vanilla material path (no `_c`), e.g.
    /// `models/heroes_wip/abrams/materials/abrams_upper_body.vmat`.
    pub vmat: String,
    /// Friendly label for report steps, e.g. `Abrams - Upper Body`.
    pub label: String,
    /// Absolute path to the user's art. None = vanilla art (hue-only recolor).
    #[serde(default)]
    pub source_image: Option<String>,
    /// Hue rotation in degrees (-180..180, 0 = none).
    #[serde(default)]
    pub hue: f32,
    /// Material parameters written into the recompiled vmat (tint, glow,
    /// outline). None = the vanilla material's own values.
    #[serde(default)]
    pub look: Option<MaterialLook>,
    #[serde(default)]
    pub current_hash: Option<String>,
    #[serde(default)]
    pub last_compiled_hash: Option<String>,
}

/// The few `pbr.vfx` parameters the Material panel edits. Names, defaults and
/// ranges are the shader's own (its feature block): a parameter only acts
/// when its `F_*` switch is on, and a colour is written the way an artist
/// picks it (gamma) - the shader linearises it itself.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MaterialLook {
    /// `g_vColorTint1`: multiplied into the colour map (default 1 1 1).
    #[serde(default)]
    pub tint: Option<[f32; 3]>,
    #[serde(default)]
    pub glow: Option<GlowLook>,
    #[serde(default)]
    pub outline: Option<OutlineLook>,
}

/// Self-illum glow: `F_SELF_ILLUM 1` + `g_flSelfIllumScale1` (0..10) +
/// `g_vSelfIllumTint1`. The shader masks glow with `TextureSelfIllumMask1`,
/// whose value without an image is black (= nothing glows), so a whole-
/// material glow sets that mask to white.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GlowLook {
    pub scale: f32,
    pub tint: [f32; 3],
    /// true = glow everywhere (mask forced white); false = keep the
    /// material's own mask (eyes, runes), which only works when it has one.
    #[serde(default = "default_true")]
    pub whole_material: bool,
}

/// Solid-colour outline: `F_SOLID_COLOR_OUTLINE 1` + `g_vSolidOutlineTint`,
/// plus the optional thickness override (`F_OVERRIDE_NPR_OUTLINE 1` +
/// `g_flOverrideNprOutlineThickness`, 0..2, shader default 0.2).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct OutlineLook {
    pub color: [f32; 3],
    #[serde(default)]
    pub thickness: Option<f32>,
}

impl MaterialLook {
    /// Anything to write at all?
    pub fn is_empty(&self) -> bool {
        self.tint.is_none() && self.glow.is_none() && self.outline.is_none()
    }
}

fn vmat_vec3(v: [f32; 3]) -> String {
    format!(
        "[{:.6} {:.6} {:.6} 0.000000]",
        v[0].clamp(0.0, 1.0),
        v[1].clamp(0.0, 1.0),
        v[2].clamp(0.0, 1.0)
    )
}

/// Set one `"key"\t"value"` line in a decompiled vmat (the helper's KeyValues
/// text form): replace it where it already exists, else add it at the end
/// of the layer block. Everything else is left byte for byte.
pub(crate) fn set_vmat_param(text: &str, key: &str, value: &str) -> String {
    let nl = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let quoted_key = format!("\"{key}\"");
    let mut lines: Vec<String> = text.split('\n').map(|l| l.trim_end_matches('\r').to_string()).collect();
    let line = format!("\t{quoted_key}\t\"{value}\"");
    if let Some(i) = lines.iter().position(|l| {
        let t = l.trim_start();
        t.starts_with(&quoted_key) && t[quoted_key.len()..].starts_with(|c: char| c == '\t' || c == ' ')
    }) {
        lines[i] = line;
    } else {
        // Before the last closing brace (the Layer0 block's end).
        match lines.iter().rposition(|l| l.trim() == "}") {
            Some(i) => lines.insert(i, line),
            None => lines.push(line),
        }
    }
    lines.join(nl)
}

/// Write a MaterialLook into a decompiled vmat's text.
pub(crate) fn apply_material_look(text: &str, look: &MaterialLook) -> String {
    let mut out = text.to_string();
    if let Some(t) = look.tint {
        out = set_vmat_param(&out, "g_vColorTint1", &vmat_vec3(t));
    }
    if let Some(g) = &look.glow {
        out = set_vmat_param(&out, "F_SELF_ILLUM", "1");
        out = set_vmat_param(&out, "g_flSelfIllumScale1", &format!("{:.3}", g.scale.clamp(0.0, 10.0)));
        out = set_vmat_param(&out, "g_vSelfIllumTint1", &vmat_vec3(g.tint));
        if g.whole_material {
            out = set_vmat_param(&out, "TextureSelfIllumMask1", "[1.000000 1.000000 1.000000 0.000000]");
        }
    }
    if let Some(o) = &look.outline {
        out = set_vmat_param(&out, "F_SOLID_COLOR_OUTLINE", "1");
        out = set_vmat_param(&out, "g_vSolidOutlineTint", &vmat_vec3(o.color));
        if let Some(th) = o.thickness {
            out = set_vmat_param(&out, "F_OVERRIDE_NPR_OUTLINE", "1");
            out = set_vmat_param(&out, "g_flOverrideNprOutlineThickness", &format!("{:.3}", th.clamp(0.0, 2.0)));
        }
    }
    out
}

impl HeroTexCompile {
    fn up_to_date(&self, skip_compile: bool, compiled_exists: bool) -> bool {
        !skip_compile
            && self.current_hash.is_some()
            && self.current_hash == self.last_compiled_hash
            && compiled_exists
    }
}

/// One texture override INSIDE a bundled mod vpk: recompile the user's art (or
/// a hue-rotated copy of the mod's own texture) as a `.vtex_c` at the exact
/// internal path the mod's material references, so it replaces the mod's copy
/// in the combined build. Texture-level on purpose - no material recompile, so
/// arbitrary custom shaders/refs in other people's mods can't break the build.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModTextureCompile {
    /// The bundled vpk this texture lives in (an `imported_mods` entry).
    pub mod_vpk: String,
    /// Compiled internal path inside the vpk, e.g.
    /// `models/x/materials/x_color_png_1234.vtex_c`.
    pub internal_path: String,
    /// Friendly label for report steps.
    pub label: String,
    /// Absolute path to the user's art. None = mod's art (hue-only recolor).
    #[serde(default)]
    pub source_image: Option<String>,
    /// Hue rotation in degrees (-180..180, 0 = none).
    #[serde(default)]
    pub hue: f32,
    #[serde(default)]
    pub current_hash: Option<String>,
    #[serde(default)]
    pub last_compiled_hash: Option<String>,
}

impl ModTextureCompile {
    fn up_to_date(&self, skip_compile: bool, compiled_exists: bool) -> bool {
        !skip_compile
            && self.current_hash.is_some()
            && self.current_hash == self.last_compiled_hash
            && compiled_exists
    }
}

/// One custom hero model: the ARTIFACT is already compiled (CS2 Workshop
/// Tools, via the Model Replacement tab) - the compile only stages the file
/// at the hero's vanilla path in every variant.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelOverrideCompile {
    /// Vanilla compiled path, e.g. `models/heroes_staging/haze/haze.vmdl_c`.
    pub target_rel: String,
    /// Absolute path of the cached compiled artifact.
    pub artifact: String,
    /// Friendly label for report steps.
    pub label: String,
    /// Custom-material files that ship WITH the model (compiled pbr.vfx
    /// vmat_c + their generated vtex_c) - staged at their own VPK paths.
    #[serde(default)]
    pub materials: Vec<ModelMaterialFile>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelMaterialFile {
    /// VPK-internal path (root-level `<name>.vmat_c` or a vtex under it).
    pub target_rel: String,
    /// Absolute path of the cached compiled file.
    pub artifact: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IconCompile {
    /// Absolute path to the user's source PNG/JPG.
    pub source_image: String,
    /// The compiled `.vtex_c` path the game references (override target in VPK),
    /// e.g. `panorama/images/items/weapon/alchemical_fire_psd.vtex_c`.
    pub target_vtexc: String,
    pub width: u32,
    pub height: u32,
    /// Hue rotation in degrees applied during the ffmpeg scale pass (0 = none).
    #[serde(default)]
    pub hue: f32,
}

fn default_true() -> bool {
    true
}

const ENCODING_HEADER: &str = "<!-- kv3 encoding:text:version{e21c7f3c-8a33-41c5-9977-a76d3a32aa0d} format:generic:version{7412167c-06e9-4698-aff2-e63eb59037e7} -->\n";

/// Build one folder's `encoding.txt`: an mp3 `compress` block plus a `loop`
/// block per song that should loop (required for `_lp` tracks to loop in-game).
/// `songs` are the songs whose wavs land in that folder.
fn build_encoding_txt(songs: &[&SongCompile]) -> String {
    let mut s = String::from(ENCODING_HEADER);
    s.push_str("{\n\tcompress = \n\t{\n\t\tformat = \"mp3\"\n\t\tminbitrate = 128\n\t\tmaxbitrate = 320\n\t\tvbr = 1\n\t}\n");

    let mut files = String::new();
    for song in songs {
        if song.looping {
            let dur = (song.trim_end - song.trim_start).max(0.01);
            files.push_str(&format!(
                "\t\t{{ fileName = \"{}.wav\" loop = {{ loop_start_time = 0.0 loop_end_time = {:.6} }} }},\n",
                song.sound_name, dur,
            ));
        }
    }
    if !files.is_empty() {
        s.push_str("\tfiles = \n\t[\n");
        s.push_str(&files);
        s.push_str("\t]\n");
    }
    s.push_str("}\n");
    s
}

/// Same as `build_encoding_txt` but for loose-file sound overrides (keyed by the
/// target file stem, since overrides aren't grouped into events).
fn build_override_encoding_txt(overrides: &[&SoundOverrideCompile]) -> String {
    let mut s = String::from(ENCODING_HEADER);
    s.push_str("{\n\tcompress = \n\t{\n\t\tformat = \"mp3\"\n\t\tminbitrate = 128\n\t\tmaxbitrate = 320\n\t\tvbr = 1\n\t}\n");
    let mut files = String::new();
    for ov in overrides {
        if ov.looping {
            let dur = (ov.trim_end - ov.trim_start).max(0.01);
            let stem = ov.folder_stem().1;
            files.push_str(&format!(
                "\t\t{{ fileName = \"{stem}.wav\" loop = {{ loop_start_time = 0.0 loop_end_time = {dur:.6} }} }},\n",
            ));
        }
    }
    if !files.is_empty() {
        s.push_str("\tfiles = \n\t[\n");
        s.push_str(&files);
        s.push_str("\t]\n");
    }
    s.push_str("}\n");
    s
}

fn default_vpk_name() -> String {
    "pak01_dir.vpk".to_string()
}

fn default_array_key() -> String {
    "vsnd_files".to_string()
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StepResult {
    pub name: String,
    pub ok: bool,
    pub detail: String,
    /// Overall pipeline progress 0..=99 when this step was recorded (from the
    /// step budget forecast — None when no budget was set). Drives the UI's
    /// compile progress bar; 100 is only ever shown by the UI on completion.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pct: Option<u32>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompileReport {
    pub ok: bool,
    pub steps: Vec<StepResult>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output_path: Option<String>,
    /// Live-progress sink: every recorded step is also sent here as it happens
    /// (the command layer forwards them to the UI as `compile://progress`
    /// events). Deliberately a plain channel, NOT a tauri::AppHandle — pulling
    /// tauri's event system into this module links the whole windowing stack
    /// (comctl32 v6's TaskDialogIndirect) into the cargo TEST binary, which has
    /// no v6 manifest and then fails to even load (STATUS_ENTRYPOINT_NOT_FOUND).
    #[serde(skip)]
    pub(crate) progress: Option<std::sync::mpsc::Sender<StepResult>>,
    /// Forecast of how many steps this run will record (see `estimate_steps`);
    /// 0 = unknown → steps carry no pct and the UI shows an indeterminate bar.
    #[serde(skip)]
    pub(crate) est_total: usize,
}

impl CompileReport {
    pub(crate) fn new() -> Self {
        CompileReport { ok: true, steps: vec![], output_path: None, progress: None, est_total: 0 }
    }
    fn emit_last(&self) {
        if let (Some(tx), Some(step)) = (&self.progress, self.steps.last()) {
            let _ = tx.send(step.clone());
        }
    }
    /// Progress fraction for the step being recorded now. The budget is a
    /// forecast, so this saturates at 99 — the UI shows 100 on completion.
    fn next_pct(&self) -> Option<u32> {
        if self.est_total == 0 {
            return None;
        }
        let done = self.steps.len() + 1;
        Some(((done * 100 / self.est_total.max(done + 1)) as u32).min(99))
    }
    pub(crate) fn ok_step(&mut self, name: impl Into<String>, detail: impl Into<String>) {
        let pct = self.next_pct();
        self.steps.push(StepResult { name: name.into(), ok: true, detail: detail.into(), pct });
        self.emit_last();
    }
    /// Record a failure and return Err to short-circuit the pipeline.
    fn fail(&mut self, name: impl Into<String>, detail: impl Into<String>) -> Result<(), ()> {
        self.ok = false;
        let pct = self.next_pct();
        self.steps.push(StepResult { name: name.into(), ok: false, detail: detail.into(), pct });
        self.emit_last();
        Err(())
    }
    /// Record a failure but keep the pipeline going: one bad track/poster/
    /// effect shouldn't hold everything else up. The report ends not-ok (so
    /// nothing gets hash-stamped as compiled), but an artifact is still
    /// produced and a summary of failures is appended at the end.
    pub(crate) fn soft_fail(&mut self, name: impl Into<String>, detail: impl Into<String>) {
        self.ok = false;
        let pct = self.next_pct();
        self.steps.push(StepResult { name: name.into(), ok: false, detail: detail.into(), pct });
        self.emit_last();
    }
}

/// Whether a song's compile can be skipped: its params are unchanged since the
/// last successful compile AND the compiled `.vsnd_c` is still present. A `None`
/// `current_hash` (or global `skip_compile`) never qualifies.
fn is_up_to_date(song: &SongCompile, skip_compile: bool, compiled_exists: bool) -> bool {
    !skip_compile
        && song.current_hash.is_some()
        && song.current_hash == song.last_compiled_hash
        && compiled_exists
}

/// content-relative path for a song's compiled file, e.g.
/// `sounds/music/match_intro/mysong.vsnd_c`.
fn vsnd_c_relpath(sound_folder: &str, sound_name: &str) -> String {
    format!("{}/{}.vsnd_c", sound_folder.trim_matches('/'), sound_name)
}

/// The `.vsnd` reference string written into the array.
fn vsnd_ref(sound_folder: &str, sound_name: &str) -> String {
    format!("{}/{}.vsnd", sound_folder.trim_matches('/'), sound_name)
}

/// Render a JSON attribute value as KV3 scalar text. Numbers keep a decimal
/// point (the game's files always write `3.0`, not `3`), bools are bare,
/// strings are quoted (embedded quotes dropped - KV3 text has no escape for
/// them worth risking). Null/array/object are not representable.
fn render_kv3_scalar(v: &serde_json::Value) -> Option<String> {
    match v {
        serde_json::Value::Number(n) => n.as_f64().map(|f| {
            if f.fract() == 0.0 {
                format!("{f:.1}")
            } else {
                format!("{f}")
            }
        }),
        serde_json::Value::Bool(b) => Some(b.to_string()),
        serde_json::Value::String(s) => Some(format!("\"{}\"", s.replace(['"', '\n', '\r'], ""))),
        _ => None,
    }
}

/// The folder an event's tracks compile into: its own `sound_folder` when set
/// (the event's "respective" directory), else the global one.
fn folder_for<'a>(cfg: &'a CompileConfig, ev: &'a EventCompile) -> &'a str {
    ev.sound_folder
        .as_deref()
        .filter(|s| !s.trim_matches('/').is_empty())
        .unwrap_or(&cfg.sound_folder)
}

fn events_c_relpath(events_game_relpath: &str) -> String {
    format!("{}_c", events_game_relpath.trim_matches('/'))
}

/// Raise an event's `vsnd_duration` to `seconds`, never lowering it. See
/// `EventCompile::extend_duration_to`.
fn extend_event_duration(text: &str, event_name: &str, seconds: f64) -> Result<String, kv3_core::Kv3Error> {
    let current = kv3_core::read_duration(text, event_name)?.unwrap_or(0.0);
    if seconds > current {
        kv3_core::set_duration(text, event_name, seconds)
    } else {
        Ok(text.to_string())
    }
}

/// Build the kv3-core merge for one event, and the new auto/manual duration.
fn event_merge(ev: &EventCompile, sound_folder: &str, current_duration: Option<f64>) -> EventMerge {
    let song_refs: Vec<String> = ev
        .songs
        .iter()
        .map(|s| vsnd_ref(sound_folder, &s.sound_name))
        .collect();
    let mut owned_in_order = song_refs.clone();
    // Adopted entries (from other mods) are also "ours" — include their refs.
    owned_in_order.extend(ev.adopted.iter().map(|a| a.reference.clone()));
    // A track named after a stock sound that compiles into the stock folder
    // (imported stock-path replacements do exactly this) lands on the ORIGINAL's
    // reference string. The exclusion recorded to silence that original must not
    // also silence our replacement — otherwise the merge empties the array and
    // the event plays NOTHING in-game. Adopted-entry exclusions still stand:
    // that's the mechanism that toggles a bundled mod's sound off.
    let excluded: Vec<String> = ev
        .excluded
        .iter()
        .filter(|r| !song_refs.contains(r))
        .cloned()
        .collect();

    // vsnd_duration is per-event (shared by all its arrays), so only the primary
    // `vsnd_files` slot manages it — secondary arrays (e.g. opponent control)
    // never rewrite it, avoiding two slots fighting over one value.
    let new_duration = if ev.array_key != "vsnd_files" {
        None
    } else if ev.duration_mode == "manual" {
        ev.duration_manual
    } else {
        // auto: cover the longest of our trimmed clips, but never shrink below
        // the file's existing duration (we can't measure foreign clips).
        let our_max = ev
            .songs
            .iter()
            .map(|s| (s.trim_end - s.trim_start).max(0.0))
            .fold(0.0_f64, f64::max);
        Some(current_duration.unwrap_or(0.0).max(our_max))
    };

    EventMerge {
        event_name: ev.event_name.clone(),
        array_key: ev.array_key.clone(),
        stock_entry: ev.stock_entry.clone(),
        owned_in_order,
        previous_owned: ev.previous_owned.clone(),
        new_duration,
        excluded,
        create_array: ev.create_array,
    }
}

pub(crate) fn run_resource_compiler(cfg: &CompileConfig, input_abs: &str) -> Result<String, String> {
    run_resource_compiler_multi(cfg, std::slice::from_ref(&input_abs.to_string()))
}

/// One resourcecompiler invocation over several inputs (repeated `-i`). Process
/// startup dominates audio compiles, so batching N files into one call is far
/// faster than N calls — verified against the real CSDK ("OK: 2 compiled").
pub(crate) fn run_resource_compiler_multi(cfg: &CompileConfig, inputs: &[String]) -> Result<String, String> {
    run_compiler_raw(&cfg.resource_compiler, &cfg.game_info_dir, inputs)
}

/// The bare invocation (Easy Compile has no CompileConfig to hand over).
pub(crate) fn run_compiler_raw(
    resource_compiler: &str,
    game_info_dir: &str,
    inputs: &[String],
) -> Result<String, String> {
    let exe = Path::new(resource_compiler);
    let mut cmd = crate::procutil::quiet(exe);
    if let Some(dir) = exe.parent() {
        if !dir.as_os_str().is_empty() {
            cmd.current_dir(dir); // binlaunch needs to run from the bin dir
        }
    }
    // `-danger_mode_ignore_schema_mismatches` is required for headless compiles
    // against a CSDK whose tool DLLs differ from the live game build (a benign
    // particle-schema mismatch that otherwise aborts). This is how the community
    // tools (e.g. DeadPacker) drive resourcecompiler.
    for input in inputs {
        cmd.args(["-i", input]);
    }
    cmd.args([
        "-game",
        game_info_dir,
        "-f",
        "-danger_mode_ignore_schema_mismatches",
    ]);
    let out = cmd
        .output()
        .map_err(|e| format!("launching resourcecompiler: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    if out.status.success() {
        Ok(stdout.lines().rev().take(3).collect::<Vec<_>>().join(" | "))
    } else {
        Err(format!(
            "resourcecompiler exit {}: {}",
            out.status.code().unwrap_or(-1),
            compiler_error_detail(&stdout, &stderr)
        ))
    }
}

/// Self-heal for panorama compiles on the compile-only tools bundle: make
/// sure `<tools>/game/core/panorama/panorama_config.txt` exists, extracting
/// it from the game's own core pak (sibling of the citadel pak) when it
/// doesn't. A full CSDK ships the file loose, so this is a no-op there.
/// Proven on the real bundle: the digimod source batch went from "4
/// compiled, 2 failed" to "6 compiled, 0 failed". Best-effort: None means
/// nothing was staged (already there, or no game pak to take it from - the
/// compile then fails with the REAL error line, which now surfaces).
pub(crate) fn ensure_panorama_config(cfg: &CompileConfig) -> Option<String> {
    let dest = Path::new(&cfg.game_info_dir)
        .parent()?
        .join("core")
        .join("panorama")
        .join("panorama_config.txt");
    if dest.exists() {
        return None;
    }
    let helper = cfg.vpk_helper_path.as_deref().filter(|h| !h.is_empty())?;
    let pak = cfg.pak_path.as_deref().filter(|p| !p.is_empty())?;
    // <game>/game/citadel/pak01_dir.vpk -> <game>/game/core/pak01_dir.vpk
    let core_pak = Path::new(pak).parent()?.parent()?.join("core").join("pak01_dir.vpk");
    if !core_pak.exists() {
        return None;
    }
    crate::vpk::extract(
        helper,
        &core_pak.to_string_lossy(),
        "panorama/panorama_config.txt",
        &dest.to_string_lossy(),
    )
    .ok()?;
    Some(
        "staged core's panorama_config.txt into the compile tools (the download bundle lacks it; taken from the game files)"
            .into(),
    )
}

/// The lines worth showing from a failed resourcecompiler run. The REAL
/// errors go to STDOUT; stderr carries boot noise (ILocalize localization
/// warnings - which even contain the words "failed to load" - and graphics
/// device creation). Showing whole-stderr buried the cause behind that noise
/// (a real support case: the report ended at the ILocalize lines). Pick every
/// error-looking line from both streams minus the known noise, else fall
/// back to the streams' tails.
pub(crate) fn compiler_error_detail(stdout: &str, stderr: &str) -> String {
    let noise = |t: &str| {
        t.contains("ILocalize::")
            || t.starts_with("Creating device for graphics adapter")
            || t.starts_with("Loaded ")
    };
    fn push(t: &str, picked: &mut Vec<String>) {
        if !t.is_empty() && picked.len() < 12 && !picked.iter().any(|p| p == t) {
            picked.push(t.to_string());
        }
    }
    let mut picked: Vec<String> = Vec::new();
    for stream in [stdout, stderr] {
        for l in stream.lines() {
            let t = l.trim();
            if noise(t) {
                continue;
            }
            let lower = t.to_ascii_lowercase();
            if lower.contains("error") || lower.contains("failed") || lower.contains("exception") {
                push(t, &mut picked);
            }
        }
    }
    if picked.is_empty() {
        for stream in [stdout, stderr] {
            let tail: Vec<&str> =
                stream.lines().map(str::trim).filter(|l| !l.is_empty() && !noise(l)).collect();
            for t in tail.iter().rev().take(4).rev() {
                push(t, &mut picked);
            }
        }
    }
    if picked.is_empty() {
        "(no output)".into()
    } else {
        picked.join(" | ")
    }
}

fn timestamp() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Stable content fingerprint (FNV-1a 64) for the compile-skip stamps. Written
/// only AFTER a step succeeds, so a stamp mismatch (or absence) means the last
/// run didn't finish that step from this exact input — never skip then.
pub(crate) fn fingerprint(text: &str) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in text.as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

/// Content identity of a LIVE imported folder (a user-managed mod dir, not an
/// app cache): every file's relpath + len + mtime, deterministically ordered.
/// Cache dirs are covered by their `.eim_cache_v` marker probe instead - this
/// walk exists so edits anywhere inside a linked folder dirty the build stamp
/// (the whole point of a live import is that a recompile picks them up).
pub(crate) fn live_dir_ident(root: &Path) -> String {
    fn walk(dir: &Path, root: &Path, acc: &mut Vec<String>) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        let mut entries: Vec<_> = rd.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let p = e.path();
            if p.is_dir() {
                walk(&p, root, acc);
            } else if let Ok(meta) = e.metadata() {
                let rel = p
                    .strip_prefix(root)
                    .unwrap_or(&p)
                    .to_string_lossy()
                    .replace('\\', "/");
                let mtime = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                acc.push(format!("{rel}|{}|{mtime}", meta.len()));
            }
        }
    }
    let mut acc = Vec::new();
    walk(root, root, &mut acc);
    fingerprint(&acc.join(";"))
}

/// Identity of the live game pak (path + size + mtime): folded into the
/// whole-file vdata stamps so a game patch forces a fresh decompile.
fn pak_identity(cfg: &CompileConfig) -> String {
    let p = cfg.pak_path.as_deref().unwrap_or("");
    let meta = std::fs::metadata(p).ok();
    let len = meta.as_ref().map(|m| m.len()).unwrap_or(0);
    let mtime = meta
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format!("{p}|{len}|{mtime}")
}

/// True when `stamp_path` holds exactly `want` (the success stamp matches).
pub(crate) fn stamp_matches(stamp_path: &Path, want: &str) -> bool {
    std::fs::read_to_string(stamp_path)
        .map(|s| s.trim() == want)
        .unwrap_or(false)
}

/// Recursively copy a directory tree (stages cached mod extractions — plain
/// file copies are far faster than re-unpacking a vpk every rebuild).
fn copy_tree(src: &Path, dest: &Path) -> std::io::Result<usize> {
    let mut copied = 0;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let from = entry.path();
        let to = dest.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            std::fs::create_dir_all(&to)?;
            copied += copy_tree(&from, &to)?;
        } else {
            if let Some(parent) = to.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::copy(&from, &to)?;
            copied += 1;
        }
    }
    Ok(copied)
}

fn copy_into(src: &Path, dest_root: &Path, relpath: &str) -> std::io::Result<PathBuf> {
    let dest = dest_root.join(relpath);
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::copy(src, &dest)?;
    Ok(dest)
}

/// The CSS `hue-rotate(deg)` color matrix as an ffmpeg `colorchannelmixer`
/// filter, so the compiled icon matches the in-app CSS preview exactly. Uses the
/// W3C luma-preserving rotation (Rec.709 weights 0.213/0.715/0.072) — NOT ffmpeg's
/// `hue` filter, which rotates in YUV and diverges on saturated colors.
fn hue_rotate_mixer(hue_deg: f32) -> String {
    let a = hue_deg.to_radians();
    let (c, s) = (a.cos(), a.sin());
    let rr = 0.213 + c * 0.787 - s * 0.213;
    let rg = 0.715 - c * 0.715 - s * 0.715;
    let rb = 0.072 - c * 0.072 + s * 0.928;
    let gr = 0.213 - c * 0.213 + s * 0.143;
    let gg = 0.715 + c * 0.285 + s * 0.140;
    let gb = 0.072 - c * 0.072 - s * 0.283;
    let br = 0.213 - c * 0.213 - s * 0.787;
    let bg = 0.715 - c * 0.715 + s * 0.715;
    let bb = 0.072 + c * 0.928 + s * 0.072;
    // alpha row left at default (aa=1), so transparency is preserved.
    format!("colorchannelmixer=rr={rr}:rg={rg}:rb={rb}:gr={gr}:gg={gg}:gb={gb}:br={br}:bg={bg}:bb={bb}")
}

/// Scale a source image to `w`x`h` PNG via ffmpeg (preserves alpha). `hue` is a
/// rotation in degrees applied after scaling (0 = leave colors untouched).
fn render_icon(ffmpeg: Option<&str>, src: &str, w: u32, h: u32, hue: f32, out_png: &str) -> Result<(), String> {
    let exe = ffmpeg.unwrap_or("ffmpeg");
    let mut vf = format!("scale={w}:{h}:flags=lanczos");
    if hue.abs() > 0.01 {
        vf.push(',');
        vf.push_str(&hue_rotate_mixer(hue));
    }
    let out = crate::procutil::quiet(exe)
        .args([
            "-y",
            "-i",
            src,
            "-vf",
            &vf,
            "-frames:v",
            "1",
            out_png,
        ])
        .output()
        .map_err(|e| format!("launching ffmpeg: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).lines().rev().take(2).collect::<Vec<_>>().join(" | "))
    }
}

/// Longest side a raster is vectorized at for `.vsvg_c` targets. Logos show
/// at a few hundred pixels at most; this keeps the path count sane.
const SVG_RASTER_MAX: u32 = 512;

/// Decode an image to straight RGBA bytes (`w*h*4`) via ffmpeg.
fn rgba_pixels(ffmpeg: Option<&str>, png: &str, w: u32, h: u32) -> Result<Vec<u8>, String> {
    let out = crate::procutil::quiet(ffmpeg.unwrap_or("ffmpeg"))
        .args(["-v", "error", "-i", png, "-f", "rawvideo", "-pix_fmt", "rgba", "-"])
        .output()
        .map_err(|e| format!("launching ffmpeg: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).lines().rev().take(2).collect::<Vec<_>>().join(" | "));
    }
    if out.stdout.len() != (w * h * 4) as usize {
        return Err(format!("expected {}x{} pixels, ffmpeg gave {} bytes", w, h, out.stdout.len()));
    }
    Ok(out.stdout)
}

/// Vectorize an RGBA raster into an SVG panorama can draw. Panorama's own SVG
/// parser (panorama.dll) knows defs/use/symbol/path/rect/circle/ellipse/line/
/// polygon/polyline/gradients/clipPath - no `<image>`, no `<pattern>` - so a
/// PNG wrapped in an svg renders NOTHING (the invisible name logo report,
/// 2026-10-20). Colours are quantized (5 bits per channel, 16 alpha levels),
/// each row is run-length split, identical runs merge down the columns, and
/// every colour becomes one `<path>` of absolute `M H V Z` rectangles (the
/// commands Valve's own logos use).
fn raster_to_svg(rgba: &[u8], w: u32, h: u32) -> String {
    use std::collections::{BTreeMap, HashMap};
    let q5 = |v: u8| {
        let c = v >> 3;
        (c << 3) | (c >> 2)
    };
    let key = |i: usize| -> u32 {
        let a = ((rgba[i + 3] as u32) + 8) / 17; // 0..=15
        if a == 0 {
            return 0;
        }
        (q5(rgba[i]) as u32) << 24 | (q5(rgba[i + 1]) as u32) << 16 | (q5(rgba[i + 2]) as u32) << 8 | a
    };
    let mut paths: BTreeMap<u32, String> = BTreeMap::new();
    let mut emit = |x: u32, y: u32, len: u32, hh: u32, k: u32| {
        let d = paths.entry(k).or_default();
        d.push_str(&format!("M{x} {y}H{}V{}H{x}Z", x + len, y + hh));
    };
    // Open rects: (x, len, colour) -> first row.
    let mut open: HashMap<(u32, u32, u32), u32> = HashMap::new();
    for y in 0..h {
        let mut row = HashMap::new();
        let mut x = 0;
        while x < w {
            let k = key(((y * w + x) * 4) as usize);
            let mut len = 1;
            while x + len < w && key(((y * w + x + len) * 4) as usize) == k {
                len += 1;
            }
            if k != 0 {
                let y0 = open.remove(&(x, len, k)).unwrap_or(y);
                row.insert((x, len, k), y0);
            }
            x += len;
        }
        for ((x, len, k), y0) in open.drain() {
            emit(x, y0, len, y - y0, k);
        }
        open = row;
    }
    for ((x, len, k), y0) in open.drain() {
        emit(x, y0, len, h - y0, k);
    }
    let mut svg = format!(
        "<svg width=\"{w}\" height=\"{h}\" viewBox=\"0 0 {w} {h}\" fill=\"none\" xmlns=\"http://www.w3.org/2000/svg\">\n"
    );
    for (k, d) in paths {
        let a = (k & 0xff) * 17;
        svg.push_str(&format!("<path d=\"{d}\" fill=\"#{:06x}\"", k >> 8));
        if a < 255 {
            svg.push_str(&format!(" fill-opacity=\"{:.3}\"", a as f32 / 255.0));
        }
        svg.push_str("/>\n");
    }
    svg.push_str("</svg>\n");
    svg
}

// ---- Particle (VFX) recolor -------------------------------------------------

fn rgb_to_hsl(r: u8, g: u8, b: u8) -> (f32, f32, f32) {
    let (r, g, b) = (r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) / 2.0;
    if (max - min).abs() < 1e-6 {
        return (0.0, 0.0, l);
    }
    let d = max - min;
    let s = if l > 0.5 { d / (2.0 - max - min) } else { d / (max + min) };
    let h = if max == r {
        (g - b) / d + if g < b { 6.0 } else { 0.0 }
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    (h * 60.0, s, l)
}

fn hsl_to_rgb(h: f32, s: f32, l: f32) -> (u8, u8, u8) {
    if s.abs() < 1e-6 {
        let v = (l * 255.0).round() as u8;
        return (v, v, v);
    }
    let q = if l < 0.5 { l * (1.0 + s) } else { l + s - l * s };
    let p = 2.0 * l - q;
    let hk = (h / 360.0).rem_euclid(1.0);
    let t = |mut t: f32| {
        if t < 0.0 {
            t += 1.0;
        }
        if t > 1.0 {
            t -= 1.0;
        }
        if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        }
    };
    (
        (t(hk + 1.0 / 3.0) * 255.0).round() as u8,
        (t(hk) * 255.0).round() as u8,
        (t(hk - 1.0 / 3.0) * 255.0).round() as u8,
    )
}

/// Apply a hue rotation + saturation multiply to one RGB triple.
fn recolor_rgb(r: u8, g: u8, b: u8, hue_deg: f32, sat: f32) -> (u8, u8, u8) {
    let (h, s, l) = rgb_to_hsl(r, g, b);
    hsl_to_rgb(h + hue_deg, (s * sat).clamp(0.0, 1.0), l)
}

/// A vpcf key that holds a recolorable RGB(A) color literal.
fn is_particle_color_key(key: &str) -> bool {
    key.starts_with("m_") && key.contains("Color") && !key.contains("Scale") && !key.contains("Blend")
}

/// Recolor a single `m_*Color* = [ r, g, b(, a) ]` line in place, preserving its
/// indentation, key, and bracket style. Returns None for non-color lines.
fn recolor_line(line: &str, hue: f32, sat: f32) -> Option<String> {
    let eq = line.find('=')?;
    let key = line[..eq].trim();
    if !is_particle_color_key(key) {
        return None;
    }
    let open = line[eq..].find('[')? + eq;
    let close = line.rfind(']')?;
    if close <= open {
        return None;
    }
    let nums: Vec<u32> = line[open + 1..close]
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.parse::<u32>())
        .collect::<Result<_, _>>()
        .ok()?;
    if nums.len() < 3 || nums.len() > 4 || nums.iter().any(|n| *n > 255) {
        return None;
    }
    let (r, g, b) = recolor_rgb(nums[0] as u8, nums[1] as u8, nums[2] as u8, hue, sat);
    let inner = if nums.len() == 4 {
        format!(" {r}, {g}, {b}, {} ", nums[3])
    } else {
        format!(" {r}, {g}, {b} ")
    };
    Some(format!("{}[{}]{}", &line[..open], inner, &line[close + 1..]))
}

/// The vpcf63 header segment the CSDK toolchain is happy with. resourcecompiler
/// HARD-FAILS on vpcf64+ sources ("No valid format conversion") and SILENTLY
/// STRIPS newer operators (e.g. C_OP_CycleScalar) from vpcf61 sources; vpcf63
/// is the proven sweet spot.
const VPCF63_SEGMENT: &str = "format:vpcf63:version{a6e6a69e-52d3-4527-8b9c-ff3bb91aca3e}";

/// Rewrite the `format:vpcfNN:version{...}` segment of a decompiled particle's
/// kv3 header line to vpcf63 (see `VPCF63_SEGMENT`). First line only; sources
/// without a vpcf format segment pass through untouched.
pub(crate) fn normalize_vpcf_header(text: &str) -> String {
    let line_end = text.find('\n').unwrap_or(text.len());
    let header = &text[..line_end];
    let Some(start) = header.find("format:vpcf") else {
        return text.to_string();
    };
    let Some(ver_rel) = header[start..].find("version{") else {
        return text.to_string();
    };
    let Some(close_rel) = header[start + ver_rel..].find('}') else {
        return text.to_string();
    };
    let end = start + ver_rel + close_rel + 1;
    format!("{}{}{}", &header[..start], VPCF63_SEGMENT, &text[end..])
}

/// The identity-curve age driver: gradient position = normalized particle age.
const AGE_INTERP: &str = concat!(
    "\t\t\t\t{\n",
    "\t\t\t\t\tm_nType = \"PF_TYPE_PARTICLE_AGE_NORMALIZED\"\n",
    "\t\t\t\t\tm_flInput0 = 0.0\n",
    "\t\t\t\t\tm_flInput1 = 1.0\n",
    "\t\t\t\t\tm_flOutput0 = 0.0\n",
    "\t\t\t\t\tm_flOutput1 = 1.0\n",
    "\t\t\t\t\tm_Curve = \n",
    "\t\t\t\t\t{\n",
    "\t\t\t\t\t\tm_spline = \n",
    "\t\t\t\t\t\t[\n",
    "\t\t\t\t\t\t\t{\n\t\t\t\t\t\t\t\tx = 0.0\n\t\t\t\t\t\t\t\ty = 0.0\n\t\t\t\t\t\t\t\tm_flSlopeIncoming = 1.0\n\t\t\t\t\t\t\t\tm_flSlopeOutgoing = 1.0\n\t\t\t\t\t\t\t},\n",
    "\t\t\t\t\t\t\t{\n\t\t\t\t\t\t\t\tx = 1.0\n\t\t\t\t\t\t\t\ty = 1.0\n\t\t\t\t\t\t\t\tm_flSlopeIncoming = 1.0\n\t\t\t\t\t\t\t\tm_flSlopeOutgoing = 1.0\n\t\t\t\t\t\t\t},\n",
    "\t\t\t\t\t\t]\n",
    "\t\t\t\t\t\tm_tangents = \n",
    "\t\t\t\t\t\t[\n",
    "\t\t\t\t\t\t\t{\n\t\t\t\t\t\t\t\tm_nIncomingTangent = \"CURVE_TANGENT_SPLINE\"\n\t\t\t\t\t\t\t\tm_nOutgoingTangent = \"CURVE_TANGENT_SPLINE\"\n\t\t\t\t\t\t\t},\n",
    "\t\t\t\t\t\t\t{\n\t\t\t\t\t\t\t\tm_nIncomingTangent = \"CURVE_TANGENT_SPLINE\"\n\t\t\t\t\t\t\t\tm_nOutgoingTangent = \"CURVE_TANGENT_SPLINE\"\n\t\t\t\t\t\t\t},\n",
    "\t\t\t\t\t\t]\n",
    "\t\t\t\t\t\tm_vDomainMins = [ 0.0, 0.0 ]\n",
    "\t\t\t\t\t\tm_vDomainMaxs = [ 1.0, 1.0 ]\n",
    "\t\t\t\t\t}\n",
    "\t\t\t\t}\n",
);

/// The looping-time driver reads per-particle scalar field 18, kept cycling
/// 0..1 by a C_OP_CycleScalar op. (PF_INPUT_MODE_LOOPED on COLLECTION_AGE does
/// NOT loop at runtime - never use it.)
const TIME_INTERP: &str = concat!(
    "\t\t\t\t{\n",
    "\t\t\t\t\tm_nType = \"PF_TYPE_PARTICLE_FLOAT\"\n",
    "\t\t\t\t\tm_nScalarAttribute = 18\n",
    "\t\t\t\t\tm_flInput0 = 0.0\n",
    "\t\t\t\t\tm_flInput1 = 1.0\n",
    "\t\t\t\t\tm_flOutput0 = 0.0\n",
    "\t\t\t\t\tm_flOutput1 = 1.0\n",
    "\t\t\t\t}\n",
);

/// Per-particle spatial noise driver (shimmering, non-uniform color).
const NOISE_INTERP: &str = concat!(
    "\t\t\t\t{\n",
    "\t\t\t\t\tm_nType = \"PF_TYPE_PARTICLE_NOISE\"\n",
    "\t\t\t\t\tm_flNoiseOutputMin = 0.0\n",
    "\t\t\t\t\tm_flNoiseOutputMax = 1.0\n",
    "\t\t\t\t\tm_flNoiseScale = 0.005\n",
    "\t\t\t\t\tm_vecNoiseOffsetRate = [ 0.0, 0.0, 250.0 ]\n",
    "\t\t\t\t}\n",
);

/// Build the color-animation operator(s): one `C_OP_SetVec` writing the tint
/// attribute (field 6) through a multi-stop color gradient, sampled by the
/// override's driver (particle age by default). Chained `C_OP_ColorInterpolate`
/// ops do NOT compose - each lerps initial->target with a clamped window every
/// frame, so the last op in the list wins and the chain shows nothing. The
/// gradient input is the mechanism vanilla rainbow effects (unicorn flux) use.
/// The "time" driver additionally emits a C_OP_CycleScalar BEFORE the SetVec.
fn color_animation_ops(ov: &EffectCompile) -> String {
    let s = ov.saturation.clamp(0.0, 1.0);
    // (position, rgb) gradient stops tiled across the driver's [0,1] range:
    // the user's custom stops when at least two are given, else the built-ins.
    let mut stops: Vec<(f32, (u8, u8, u8))> = match ov.gradient_stops.as_deref() {
        Some(gs) if gs.len() >= 2 => gs
            .iter()
            .map(|g| (g.pos.clamp(0.0, 1.0), (g.color[0], g.color[1], g.color[2])))
            .collect(),
        _ if ov.mode == "pulse" => {
            let bright = hsl_to_rgb(ov.hue, s.max(0.2), 0.6);
            let dim = hsl_to_rgb(ov.hue, s.max(0.2), 0.12);
            vec![(0.0, bright), (0.25, dim), (0.5, bright), (0.75, dim), (1.0, bright)]
        }
        // rainbow: 6 hue steps around the wheel (+ closing the loop = 7 stops).
        _ => (0..=6)
            .map(|i| (i as f32 / 6.0, hsl_to_rgb(ov.hue + i as f32 * 60.0, s.max(0.6), 0.5)))
            .collect(),
    };
    stops.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    let stops_text: String = stops
        .iter()
        .map(|(pos, (r, g, b))| {
            format!(
                "\t\t\t\t\t\t{{\n\t\t\t\t\t\t\tm_flPosition = {pos:.4}\n\t\t\t\t\t\t\tm_Color = [ {r}, {g}, {b} ]\n\t\t\t\t\t\t}},\n"
            )
        })
        .collect();
    let driver = ov.driver.as_deref().unwrap_or("age");
    let interp: String = match driver {
        "time" => TIME_INTERP.to_string(),
        "noise" => NOISE_INTERP.to_string(),
        "index" | "rope" => {
            let ty = if driver == "rope" {
                "PF_TYPE_PARTICLE_ROPE_SEGMENT_NORMALIZED"
            } else {
                "PF_TYPE_PARTICLE_NUMBER_NORMALIZED"
            };
            format!(
                concat!(
                    "\t\t\t\t{{\n",
                    "\t\t\t\t\tm_nType = \"{ty}\"\n",
                    "\t\t\t\t\tm_flInput0 = 0.0\n",
                    "\t\t\t\t\tm_flInput1 = 1.0\n",
                    "\t\t\t\t\tm_flOutput0 = 0.0\n",
                    "\t\t\t\t\tm_flOutput1 = 1.0\n",
                    "\t\t\t\t}}\n",
                ),
                ty = ty
            )
        }
        _ => AGE_INTERP.to_string(),
    };
    let set_vec = format!(
        concat!(
            "\t\t{{\n",
            "\t\t\t_class = \"C_OP_SetVec\"\n",
            "\t\t\tm_nOutputField = 6\n",
            "\t\t\tm_nSetMethod = \"PARTICLE_SET_REPLACE_VALUE\"\n",
            "\t\t\tm_InputValue = \n",
            "\t\t\t{{\n",
            "\t\t\t\tm_nType = \"PVEC_TYPE_FLOAT_INTERP_GRADIENT\"\n",
            "\t\t\t\tm_FloatInterp = \n",
            "{interp}",
            "\t\t\t\tm_flInterpInput0 = 0.0\n",
            "\t\t\t\tm_flInterpInput1 = 1.0\n",
            "\t\t\t\tm_vInterpOutput0 = [ 0.0, 0.0, 0.0 ]\n",
            "\t\t\t\tm_vInterpOutput1 = [ 1.0, 1.0, 1.0 ]\n",
            "\t\t\t\tm_Gradient = \n",
            "\t\t\t\t{{\n",
            "\t\t\t\t\tm_Stops = \n",
            "\t\t\t\t\t[\n",
            "{stops}",
            "\t\t\t\t\t]\n",
            "\t\t\t\t}}\n",
            "\t\t\t}}\n",
            "\t\t}},\n",
        ),
        interp = interp,
        stops = stops_text
    );
    if driver == "time" {
        let cycle = ov.cycle_secs.unwrap_or(3.0);
        let cycler = format!(
            concat!(
                "\t\t{{\n",
                "\t\t\t_class = \"C_OP_CycleScalar\"\n",
                "\t\t\tm_flStartValue = 0.0\n",
                "\t\t\tm_flEndValue = 1.0\n",
                "\t\t\tm_flCycleTime = {cycle:.4}\n",
                "\t\t\tm_nDestField = 18\n",
                "\t\t}},\n",
            ),
            cycle = cycle
        );
        format!("{cycler}{set_vec}")
    } else {
        set_vec
    }
}

/// Inject the color-animation operator into a vpcf's `m_Operators` array.
/// Appended at the END of the array: the tint write must run after the
/// effect's own color operators, or they overwrite it again next frame.
/// Falls back to a static recolor when there is no operators array to extend.
fn animate_particle_source(text: &str, ov: &EffectCompile) -> String {
    let ops = color_animation_ops(ov);
    if let Some(k) = text.find("m_Operators") {
        if let Some(rel) = text[k..].find('[') {
            let open = k + rel;
            // Matching close bracket of the array (string-aware depth scan).
            let bytes = text.as_bytes();
            let mut depth = 0i32;
            let mut in_str = false;
            let mut close = None;
            let mut i = open;
            while i < bytes.len() {
                match bytes[i] {
                    b'\\' if in_str => i += 1,
                    b'"' => in_str = !in_str,
                    b'[' | b'{' if !in_str => depth += 1,
                    b']' | b'}' if !in_str => {
                        depth -= 1;
                        if depth == 0 {
                            close = Some(i);
                            break;
                        }
                    }
                    _ => {}
                }
                i += 1;
            }
            if let Some(close) = close {
                let before = &text[..close];
                let glue = if before.ends_with('\n') || before.ends_with('\t') { "" } else { "\n" };
                return format!("{before}{glue}{ops}\t{}", &text[close..]);
            }
        }
    }
    // No operators array — animation can't be injected; recolor statically.
    recolor_particle_source(text, ov.hue, ov.saturation)
}

/// Hue/sat-shift every color literal in a vpcf source, leaving all else intact.
fn recolor_particle_source(text: &str, hue: f32, sat: f32) -> String {
    if hue.abs() < 0.01 && (sat - 1.0).abs() < 0.01 {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        let nl = line.ends_with('\n');
        let body = line.strip_suffix('\n').unwrap_or(line);
        match recolor_line(body, hue, sat) {
            Some(new) => out.push_str(&new),
            None => out.push_str(body),
        }
        if nl {
            out.push('\n');
        }
    }
    out
}

/// Decompile each VFX override's vanilla particle, hue/sat-shift its colors,
/// and recompile to a `.vpcf_c` that shadows the game's own particle.
fn compile_effect_overrides(
    cfg: &CompileConfig,
    content_root: &Path,
    compiled_root: &Path,
    report: &mut CompileReport,
) -> Result<bool, ()> {
    if cfg.effect_overrides.is_empty() {
        return Ok(false);
    }
    let mut dirty = false;
    let helper = match cfg.vpk_helper_path.as_deref() {
        Some(h) => h,
        None => {
            report.soft_fail("recolor effects", "vpkHelperPath not set");
            return Ok(true);
        }
    };
    let pak = match cfg.pak_path.as_deref() {
        Some(p) => p,
        None => {
            report.soft_fail("recolor effects", "pakPath not set (needed to read the vanilla particle)");
            return Ok(true);
        }
    };
    // Per-effect failures are soft: one broken recolor shouldn't sink the build.
    for ov in &cfg.effect_overrides {
        let rel = ov.vpcf_rel();
        let rel_c = ov.vpcf_c_rel();
        let stem = ov.stem();
        let compiled = compiled_root.join(&rel_c);
        if ov.up_to_date(cfg.skip_compile, compiled.exists()) {
            report.ok_step(format!("up to date: {stem}"), "unchanged - skipped");
            continue;
        }
        dirty = true;
        // Decompile the vanilla particle source into the content tree.
        let content_vpcf = content_root.join(&rel);
        if let Some(parent) = content_vpcf.parent() {
            if let Err(e) = std::fs::create_dir_all(parent) {
                report.soft_fail("prepare effect dir", e.to_string());
                continue;
            }
        }
        if let Err(e) =
            crate::vpk::decompile_from_vpk(helper, pak, &rel_c, &content_vpcf.to_string_lossy())
        {
            report.soft_fail(format!("decompile particle: {stem}"), e);
            continue;
        }
        // Recolor in place.
        let text = match std::fs::read_to_string(&content_vpcf) {
            Ok(t) => t,
            Err(e) => {
                report.soft_fail(format!("read particle: {stem}"), e.to_string());
                continue;
            }
        };
        // Newer effects decompile as vpcf64+ which the CSDK compiler rejects
        // outright (and vpcf61 silently drops newer ops) - pin every source,
        // static recolors included, to the proven vpcf63 header.
        let text = normalize_vpcf_header(&text);
        let transformed = match ov.mode.as_str() {
            "rainbow" | "pulse" => animate_particle_source(&text, ov),
            _ => recolor_particle_source(&text, ov.hue, ov.saturation),
        };
        if let Err(e) = std::fs::write(&content_vpcf, transformed) {
            report.soft_fail(format!("write particle: {stem}"), e.to_string());
            continue;
        }
        let detail = match ov.mode.as_str() {
            "rainbow" => "rainbow".to_string(),
            "pulse" => "pulse".to_string(),
            _ => format!("hue {:+.0}° sat {:.2}", ov.hue, ov.saturation),
        };
        report.ok_step(format!("recolor: {stem}"), detail);
        if cfg.skip_compile {
            continue;
        }
        match run_resource_compiler(cfg, &content_vpcf.to_string_lossy()) {
            Ok(detail) => report.ok_step(format!("compile (effect): {stem}"), detail),
            Err(e) => report.soft_fail(format!("compile (effect): {stem}"), e),
        }
    }
    Ok(dirty)
}

// ---- Poster art replacement -------------------------------------------------

/// Parse `"Texture<Param>" "materials/....png|tga"` references out of a
/// decompiled `.vmat` (layered params like `TextureColor1` included). Returns
/// (param, content-relative path) pairs in file order. Hero materials keep
/// their textures next to the model (`models/heroes_*/...`), so both content
/// roots count as a path (vector literals like `"[0.0 0.0 0.0]"` don't match).
pub(crate) fn vmat_texture_refs(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for line in text.lines() {
        let t = line.trim();
        let Some(rest) = t.strip_prefix("\"Texture") else { continue };
        let Some(q) = rest.find('"') else { continue };
        let param = format!("Texture{}", &rest[..q]);
        let Some(vstart) = rest[q + 1..].find('"') else { continue };
        let vrest = &rest[q + 1 + vstart + 1..];
        let Some(vend) = vrest.find('"') else { continue };
        let val = &vrest[..vend];
        if val.starts_with("materials/") || val.starts_with("models/") {
            out.push((param, val.to_string()));
        }
    }
    out
}

/// Strip the VRF-emitted `"Compiled Textures" { ... }` block from a decompiled
/// vmat so resourcecompiler only sees source parameters.
pub(crate) fn strip_compiled_textures(text: &str) -> String {
    let Some(start) = text.find("\"Compiled Textures\"") else {
        return text.to_string();
    };
    let Some(open_off) = text[start..].find('{') else {
        return text.to_string();
    };
    let open = start + open_off;
    let mut depth = 0usize;
    for (i, ch) in text[open..].char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    let end = open + i + 1;
                    let mut s = String::with_capacity(text.len());
                    s.push_str(text[..start].trim_end_matches([' ', '\t']));
                    s.push_str(text[end..].trim_start_matches(['\r', '\n']));
                    return s;
                }
            }
            _ => {}
        }
    }
    text.to_string()
}

/// Composite `src` into the `(x,y,w,h)` rect of `sheet_png` (in place) via
/// ffmpeg. `fit`: "cover" scale+crop (default) | "contain" letterbox over the
/// original art | "stretch".
#[allow(clippy::too_many_arguments)]
fn composite_poster(
    ffmpeg: Option<&str>,
    sheet_png: &Path,
    src: &str,
    x: u32,
    y: u32,
    w: u32,
    h: u32,
    fit: &str,
    rotation: u32,
    clear_first: bool,
) -> Result<(), String> {
    let exe = ffmpeg.unwrap_or("ffmpeg");
    // Clockwise rotation of the source art before fitting (sideways posters).
    let rot = match rotation % 360 {
        90 => "transpose=1,",
        180 => "hflip,vflip,",
        270 => "transpose=2,",
        _ => "",
    };
    // Shape-cut regions (graffiti etc.) blank the rect first: the trans mask
    // becomes the user art's alpha, so nothing of the original may survive in
    // the color layer — otherwise transparent/soft-edge areas of the new art
    // would blend with the old decal's pixels.
    let base = if clear_first {
        format!("[0:v]drawbox=x={x}:y={y}:w={w}:h={h}:color=black@1:t=fill[bg];")
    } else {
        String::new()
    };
    let bg = if clear_first { "[bg]" } else { "[0:v]" };
    let filter = match fit {
        "stretch" => {
            format!("{base}[1:v]{rot}scale={w}:{h}:flags=lanczos[a];{bg}[a]overlay={x}:{y}")
        }
        "contain" => format!(
            "{base}[1:v]{rot}scale={w}:{h}:force_original_aspect_ratio=decrease:flags=lanczos[a];{bg}[a]overlay={x}+({w}-w)/2:{y}+({h}-h)/2"
        ),
        _ => format!(
            "{base}[1:v]{rot}scale={w}:{h}:force_original_aspect_ratio=increase:flags=lanczos,crop={w}:{h}[a];{bg}[a]overlay={x}:{y}"
        ),
    };
    let tmp = sheet_png.with_extension("eim_tmp.png");
    let out = crate::procutil::quiet(exe)
        .args([
            "-y",
            "-i",
            &sheet_png.to_string_lossy(),
            "-i",
            src,
            "-filter_complex",
            &filter,
            "-frames:v",
            "1",
            &tmp.to_string_lossy(),
        ])
        .output()
        .map_err(|e| format!("launching ffmpeg: {e}"))?;
    if !out.status.success() {
        let _ = std::fs::remove_file(&tmp);
        return Err(String::from_utf8_lossy(&out.stderr).lines().rev().take(2).collect::<Vec<_>>().join(" | "));
    }
    std::fs::rename(&tmp, sheet_png).map_err(|e| e.to_string())
}

/// Blank the rect in the trans mask (in place): the decal becomes fully
/// transparent in-game. Used by "erase" overrides to hide vanilla decals
/// (e.g. a tag stamped over the user's own replacement on the same wall).
fn erase_trans_rect(
    ffmpeg: Option<&str>,
    trans_png: &Path,
    x: u32,
    y: u32,
    w: u32,
    h: u32,
) -> Result<(), String> {
    let exe = ffmpeg.unwrap_or("ffmpeg");
    let tmp = trans_png.with_extension("eim_tmp.png");
    let vf = format!("drawbox=x={x}:y={y}:w={w}:h={h}:color=black@1:t=fill");
    let out = crate::procutil::quiet(exe)
        .args([
            "-y",
            "-i",
            &trans_png.to_string_lossy(),
            "-vf",
            &vf,
            "-frames:v",
            "1",
            &tmp.to_string_lossy(),
        ])
        .output()
        .map_err(|e| format!("launching ffmpeg: {e}"))?;
    if !out.status.success() {
        let _ = std::fs::remove_file(&tmp);
        return Err(String::from_utf8_lossy(&out.stderr).lines().rev().take(2).collect::<Vec<_>>().join(" | "));
    }
    std::fs::rename(&tmp, trans_png).map_err(|e| e.to_string())
}

/// Write the USER ART'S OWN alpha channel into the rect of the trans mask
/// (in place), fitted/rotated exactly like the color composite. A shaped PNG
/// (transparent background) becomes a shaped decal in-game — graffiti stays
/// graffiti; a fully-opaque image fills the rect solid (alphaextract of an
/// opaque source is plain white), which un-clips the vanilla cut-out.
#[allow(clippy::too_many_arguments)]
fn composite_trans_alpha(
    ffmpeg: Option<&str>,
    trans_png: &Path,
    src: &str,
    x: u32,
    y: u32,
    w: u32,
    h: u32,
    fit: &str,
    rotation: u32,
) -> Result<(), String> {
    let exe = ffmpeg.unwrap_or("ffmpeg");
    let rot = match rotation % 360 {
        90 => "transpose=1,",
        180 => "hflip,vflip,",
        270 => "transpose=2,",
        _ => "",
    };
    // Same fit chain as the color pass, applied to the art's alpha plane.
    let fit_chain = match fit {
        "stretch" => format!("scale={w}:{h}:flags=lanczos"),
        "contain" => format!("scale={w}:{h}:force_original_aspect_ratio=decrease:flags=lanczos"),
        _ => format!(
            "scale={w}:{h}:force_original_aspect_ratio=increase:flags=lanczos,crop={w}:{h}"
        ),
    };
    let pos = if fit == "contain" {
        format!("{x}+({w}-w)/2:{y}+({h}-h)/2")
    } else {
        format!("{x}:{y}")
    };
    let filter = format!(
        "[0:v]format=rgb24[b];[1:v]{rot}format=rgba,alphaextract,{fit_chain}[a];[b][a]overlay={pos}"
    );
    let tmp = trans_png.with_extension("eim_tmp.png");
    let out = crate::procutil::quiet(exe)
        .args([
            "-y",
            "-i",
            &trans_png.to_string_lossy(),
            "-i",
            src,
            "-filter_complex",
            &filter,
            "-frames:v",
            "1",
            &tmp.to_string_lossy(),
        ])
        .output()
        .map_err(|e| format!("launching ffmpeg: {e}"))?;
    if !out.status.success() {
        let _ = std::fs::remove_file(&tmp);
        return Err(String::from_utf8_lossy(&out.stderr).lines().rev().take(2).collect::<Vec<_>>().join(" | "));
    }
    std::fs::rename(&tmp, trans_png).map_err(|e| e.to_string())
}

/// Compiled-root-relative `_c` files produced for one poster material: the
/// `.vmat_c` plus, for every source texture the vmat references, the
/// `<stem>_<ext>_<hash>.vtex_c` files the compiler emitted next to it.
/// Source refs alone are NOT enough: resourcecompiler also SYNTHESIZES
/// textures for constant-valued params (`<mat>_vmat_g_<param>_<hash>.vtex_c`)
/// that no source ref names. When the synthesized name happens to match a
/// file vanilla ships, a missing one resolves from the pak by luck - but when
/// vanilla wired the param to a SHARED default texture instead (Ivy's gear:
/// vanilla's g_tNprTransmissiveColor is default_black_mask, our recompile
/// generates ivy_gearv3_vmat_g_tnprtransmissivecolor_<hash>), the shipped
/// vmat_c references a texture that exists nowhere and the material breaks in
/// game - Ivy's hollow-black-eyes bug (her eye whites live in the gear
/// material). So ALSO byte-scan the compiled vmat_c for every `.vtex` it
/// actually references and stage whichever the compiler emitted.
/// Proven end-to-end vs the CSDK: `e2e_hero_texture_ivy_no_dangling_refs`.
pub(crate) fn poster_staged_rels(compiled_root: &Path, vmat_rel: &str, texture_refs: &[(String, String)]) -> Vec<String> {
    let mut rels = Vec::new();
    let vmat_c = format!("{vmat_rel}_c");
    let vmat_c_abs = compiled_root.join(&vmat_c);
    if vmat_c_abs.exists() {
        rels.push(vmat_c);
    }
    for (_, tex_rel) in texture_refs {
        let (dir, file) = match tex_rel.rsplit_once('/') {
            Some((d, f)) => (d, f),
            None => ("", tex_rel.as_str()),
        };
        let (stem, ext) = match file.rsplit_once('.') {
            Some((s, e)) => (s, e),
            None => (file, ""),
        };
        let prefix = format!("{stem}_{ext}_");
        let abs_dir = compiled_root.join(dir);
        let Ok(entries) = std::fs::read_dir(&abs_dir) else { continue };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with(&prefix) && name.ends_with(".vtex_c") {
                let rel = if dir.is_empty() { name } else { format!("{dir}/{name}") };
                if !rels.contains(&rel) {
                    rels.push(rel);
                }
            }
        }
    }
    // Generated textures: whatever the compiled material actually references
    // that the compiler emitted this run. Refs absent from compiled_root came
    // from the pak and resolve there; same-named duplicates of vanilla files
    // are harmless (the hash names identical content).
    if let Ok(bytes) = std::fs::read(&vmat_c_abs) {
        for tex in crate::models::scan_resource_refs(&bytes, b".vtex") {
            let rel = format!("{}_c", tex.trim_start_matches('/'));
            if compiled_root.join(&rel).exists() && !rels.contains(&rel) {
                rels.push(rel);
            }
        }
    }
    rels
}

// ---- Hero skin textures -----------------------------------------------------

/// Hero materials reference a few stock helper textures outside their own
/// folder (e.g. `materials/default/default_mask.tga`) that `material` doesn't
/// reconstruct - resourcecompiler would abort on the missing sources. Decode
/// each missing ref's compiled `.vtex_c` from the pak to a PNG at the same
/// stem and point the vmat at it.
fn resolve_missing_texture_refs(
    helper: &str,
    pak: &str,
    content_root: &Path,
    vmat_abs: &Path,
) -> Result<(), String> {
    let text = std::fs::read_to_string(vmat_abs).map_err(|e| e.to_string())?;
    let mut out = text.clone();
    for (_, tex_rel) in vmat_texture_refs(&text) {
        if content_root.join(&tex_rel).exists() {
            continue;
        }
        let (dir, file) = tex_rel.rsplit_once('/').unwrap_or(("", tex_rel.as_str()));
        let (stem, ext) = file.rsplit_once('.').unwrap_or((file, ""));
        let new_rel = if dir.is_empty() { format!("{stem}.png") } else { format!("{dir}/{stem}.png") };
        let new_abs = content_root.join(&new_rel);
        // Shared refs (default masks) decode once per run; later materials
        // just repoint at the already-decoded PNG.
        if !new_abs.exists() {
            // Compiled textures live at `<dir>/<stem>_<ext>_<hash>.vtex_c`.
            let prefix = if dir.is_empty() {
                format!("{stem}_{ext}_")
            } else {
                format!("{dir}/{stem}_{ext}_")
            };
            let vtex = crate::vpk::list(helper, pak, Some(&prefix))?
                .into_iter()
                .find(|p| p.ends_with(".vtex_c"))
                .ok_or_else(|| format!("no compiled texture in the pak for {tex_rel}"))?;
            let dest_dir = content_root.join(dir);
            std::fs::create_dir_all(&dest_dir).map_err(|e| e.to_string())?;
            let decoded =
                crate::vpk::texture_batch(helper, pak, &dest_dir.to_string_lossy(), &[vtex.clone()])?;
            let png = decoded
                .first()
                .map(|(_, p)| p.clone())
                .ok_or_else(|| format!("decoding {vtex} produced nothing"))?;
            if Path::new(&png) != new_abs {
                std::fs::rename(&png, &new_abs).map_err(|e| e.to_string())?;
            }
        }
        out = out.replace(&format!("\"{tex_rel}\""), &format!("\"{new_rel}\""));
    }
    if out != text {
        std::fs::write(vmat_abs, out).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Swap/recolor each hero material's color map and recompile the material at
/// its vanilla path (the model is never touched, so the UVs stay put).
/// Returns compiled-root-relative `_c` paths to stage.
/// True when `file` was written before `reference` was last modified - the
/// "this decompiled copy predates the game pak" test behind the vanilla
/// self-refresh. Unreadable metadata on either side counts as not stale (never
/// re-fetch on a guess).
fn older_than(file: &Path, reference: &Path) -> bool {
    match (std::fs::metadata(file).and_then(|m| m.modified()), std::fs::metadata(reference).and_then(|m| m.modified())) {
        (Ok(f), Ok(r)) => f < r,
        _ => false,
    }
}

/// The compiler's `gameinfo.gi` (`<csdk>/game/citadel/gameinfo.gi`): handed to
/// the helper so material extraction reads the CSDK's own shaders - see
/// `vpk::material_from_vpk_with_shaders`.
fn compiler_gameinfo(cfg: &CompileConfig) -> String {
    Path::new(&cfg.game_info_dir)
        .join("gameinfo.gi")
        .to_string_lossy()
        .into_owned()
}

fn compile_hero_textures(
    cfg: &CompileConfig,
    content_root: &Path,
    compiled_root: &Path,
    report: &mut CompileReport,
) -> Result<(Vec<String>, bool), ()> {
    let mut staged: Vec<String> = Vec::new();
    let mut dirty = false;
    if cfg.hero_textures.is_empty() {
        return Ok((staged, false));
    }
    let helper = match cfg.vpk_helper_path.as_deref() {
        Some(h) => h,
        None => {
            report.soft_fail("hero textures", "vpkHelperPath not set");
            return Ok((staged, true));
        }
    };
    let pak = match cfg.pak_path.as_deref() {
        Some(p) => p,
        None => {
            report.soft_fail("hero textures", "pakPath not set (needed to read the vanilla material)");
            return Ok((staged, true));
        }
    };
    let ffmpeg = cfg.ffmpeg_path.as_deref();

    // Per-material failures are soft: one broken skin shouldn't sink the build.
    'overrides: for ov in &cfg.hero_textures {
        let vmat_rel = ov.vmat.trim_matches('/').to_string();
        let vmat_abs = content_root.join(&vmat_rel);
        let compiled_ok = compiled_root.join(format!("{vmat_rel}_c")).exists();
        if vmat_abs.exists() && ov.up_to_date(cfg.skip_compile, compiled_ok) {
            if let Ok(text) = std::fs::read_to_string(&vmat_abs) {
                staged.extend(poster_staged_rels(compiled_root, &vmat_rel, &vmat_texture_refs(&text)));
                report.ok_step(
                    format!("hero texture up to date: {}", ov.label),
                    "unchanged - skipped",
                );
                continue;
            }
        }

        dirty = true;
        // Fresh vanilla decompile so a removed/changed edit never lingers in
        // the previously-composited art.
        if let Err(e) = crate::vpk::material_from_vpk_with_shaders(
            helper,
            pak,
            &format!("{vmat_rel}_c"),
            &content_root.to_string_lossy(),
            Some(&compiler_gameinfo(cfg)),
        ) {
            report.soft_fail(format!("decompile material: {}", ov.label), e);
            continue 'overrides;
        }
        if let Err(e) = resolve_missing_texture_refs(helper, pak, content_root, &vmat_abs) {
            report.soft_fail(format!("hero texture: {}", ov.label), e);
            continue 'overrides;
        }
        let text = match std::fs::read_to_string(&vmat_abs) {
            Ok(t) => t,
            Err(e) => {
                report.soft_fail(format!("read material: {vmat_rel}"), e.to_string());
                continue 'overrides;
            }
        };
        let refs = vmat_texture_refs(&text);
        let color_rel = refs
            .iter()
            .find(|(p, _)| p.starts_with("TextureColor"))
            .map(|(_, v)| v.clone());
        let Some(color_rel) = color_rel else {
            report.soft_fail(format!("hero texture: {}", ov.label), "material has no color texture");
            continue 'overrides;
        };
        let color_abs = content_root.join(&color_rel);
        let (w, h) = match crate::commands::png_dimensions(&color_abs) {
            Ok(d) => d,
            Err(e) => {
                report.soft_fail(format!("hero texture: {}", ov.label), e);
                continue 'overrides;
            }
        };

        // Swap in the user's art (stretched to the vanilla map's size - UVs
        // address the full frame) and/or hue-rotate the vanilla art.
        if let Some(src) = ov.source_image.as_deref().filter(|s| !s.is_empty()) {
            if let Err(e) = render_icon(ffmpeg, src, w, h, ov.hue, &color_abs.to_string_lossy()) {
                report.soft_fail(format!("hero texture art: {}", ov.label), e);
                continue 'overrides;
            }
            let hue_note = if ov.hue.abs() > 0.01 {
                format!(", hue {:+.0}", ov.hue)
            } else {
                String::new()
            };
            report.ok_step(
                format!("hero texture: {}", ov.label),
                format!("custom art {w}x{h}{hue_note}"),
            );
        } else if ov.hue.abs() > 0.01 {
            let tmp = color_abs.with_extension("eim_tmp.png");
            if let Err(e) =
                render_icon(ffmpeg, &color_abs.to_string_lossy(), w, h, ov.hue, &tmp.to_string_lossy())
            {
                report.soft_fail(format!("hero texture hue: {}", ov.label), e);
                continue 'overrides;
            }
            if let Err(e) = std::fs::rename(&tmp, &color_abs) {
                report.soft_fail(format!("hero texture hue: {}", ov.label), e.to_string());
                continue 'overrides;
            }
            report.ok_step(format!("hero texture: {}", ov.label), format!("hue {:+.0}", ov.hue));
        } else if ov.look.as_ref().map_or(false, |l| !l.is_empty()) {
            report.ok_step(format!("hero texture: {}", ov.label), "vanilla art, material look only");
        } else {
            report.soft_fail(
                format!("hero texture: {}", ov.label),
                "no art, no hue change and no material look - nothing to apply",
            );
            continue 'overrides;
        }

        // Material look (tint / glow / outline): parameters written into the
        // decompiled text, everything else untouched. resourcecompiler must
        // only see source params, so the compiled-textures block goes too.
        if let Ok(t) = std::fs::read_to_string(&vmat_abs) {
            let mut out = strip_compiled_textures(&t);
            if let Some(look) = ov.look.as_ref().filter(|l| !l.is_empty()) {
                out = apply_material_look(&out, look);
                let mut what: Vec<&str> = Vec::new();
                if look.tint.is_some() { what.push("tint"); }
                if look.glow.is_some() { what.push("glow"); }
                if look.outline.is_some() { what.push("outline"); }
                report.ok_step(format!("material look: {}", ov.label), what.join(" + "));
            }
            let _ = std::fs::write(&vmat_abs, out);
        }
        if cfg.skip_compile {
            continue;
        }
        match run_resource_compiler(cfg, &vmat_abs.to_string_lossy()) {
            Ok(detail) => report.ok_step(format!("compile (hero texture): {vmat_rel}"), detail),
            Err(e) => {
                report.soft_fail(format!("compile (hero texture): {vmat_rel}"), e);
                continue 'overrides;
            }
        }
        staged.extend(poster_staged_rels(compiled_root, &vmat_rel, &refs));
    }
    staged.sort();
    staged.dedup();
    Ok((staged, dirty))
}

/// Compile texture swaps inside bundled mod vpks: the user's art (or the mod's
/// own texture hue-rotated) becomes a fresh `.vtex_c` at the mod's exact
/// internal path, replacing the mod's copy in the combined build (staged after
/// the mod's own extraction, so ours wins). Texture-level on purpose: no
/// material recompile, so custom shaders/refs in other people's mods can't
/// break the build. Returns compiled-root-relative rels (combined-only).
fn compile_mod_textures(
    cfg: &CompileConfig,
    content_root: &Path,
    compiled_root: &Path,
    report: &mut CompileReport,
) -> Result<(Vec<String>, bool), ()> {
    let mut staged: Vec<String> = Vec::new();
    let mut dirty = false;
    if cfg.mod_textures.is_empty() {
        return Ok((staged, false));
    }
    let helper = match cfg.vpk_helper_path.as_deref() {
        Some(h) => h,
        None => {
            report.soft_fail("mod textures", "vpkHelperPath not set");
            return Ok((staged, true));
        }
    };
    let ffmpeg = cfg.ffmpeg_path.as_deref();
    let tmp_dir = content_root.join("eim_modtex_tmp");

    'overrides: for ov in &cfg.mod_textures {
        // Only meaningful when the mod actually rides in this build.
        if !cfg.imported_mods.iter().any(|m| m == &ov.mod_vpk) {
            report.ok_step(
                format!("mod texture: {}", ov.label),
                "its mod isn't bundled - skipped",
            );
            continue;
        }
        let rel_c = ov.internal_path.replace('\\', "/").trim_matches('/').to_string();
        if !rel_c.ends_with(".vtex_c") {
            report.soft_fail(format!("mod texture: {}", ov.label), "not a .vtex_c path");
            continue;
        }
        let rel_vtex = rel_c.trim_end_matches("_c").to_string();
        let rel_png = format!("{}.png", rel_vtex.trim_end_matches(".vtex"));
        let compiled_ok = compiled_root.join(&rel_c).exists();
        if ov.up_to_date(cfg.skip_compile, compiled_ok) {
            staged.push(rel_c);
            report.ok_step(
                format!("mod texture up to date: {}", ov.label),
                "unchanged - skipped",
            );
            continue;
        }
        dirty = true;

        // The mod's own texture: dimension reference always, art base for
        // hue-only recolors.
        let _ = std::fs::create_dir_all(&tmp_dir);
        let decoded = match crate::vpk::texture_batch(
            helper,
            &ov.mod_vpk,
            &tmp_dir.to_string_lossy(),
            &[rel_c.clone()],
        ) {
            Ok(v) if !v.is_empty() => v[0].1.clone(),
            Ok(_) => {
                report.soft_fail(
                    format!("mod texture: {}", ov.label),
                    format!("texture not found in the mod: {rel_c}"),
                );
                continue 'overrides;
            }
            Err(e) => {
                report.soft_fail(format!("mod texture: {}", ov.label), e);
                continue 'overrides;
            }
        };
        let (w, h) = match crate::commands::png_dimensions(Path::new(&decoded)) {
            Ok(d) => d,
            Err(e) => {
                report.soft_fail(format!("mod texture: {}", ov.label), e);
                continue 'overrides;
            }
        };
        // Compiled textures are pow2 already; snap anyway so a weird source
        // can't hard-fail GenerateMips.
        let (w, h) = (nearest_pow2(w), nearest_pow2(h));

        let png_abs = content_root.join(&rel_png);
        if let Some(parent) = png_abs.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let outcome = if let Some(src) = ov.source_image.as_deref().filter(|s| !s.is_empty()) {
            render_icon(ffmpeg, src, w, h, ov.hue, &png_abs.to_string_lossy()).map(|_| {
                let hue_note = if ov.hue.abs() > 0.01 {
                    format!(", hue {:+.0}", ov.hue)
                } else {
                    String::new()
                };
                format!("custom art {w}x{h}{hue_note}")
            })
        } else if ov.hue.abs() > 0.01 {
            render_icon(ffmpeg, &decoded, w, h, ov.hue, &png_abs.to_string_lossy())
                .map(|_| format!("hue {:+.0}", ov.hue))
        } else {
            report.soft_fail(
                format!("mod texture: {}", ov.label),
                "no art and no hue change - nothing to apply",
            );
            continue 'overrides;
        };
        match outcome {
            Ok(detail) => report.ok_step(format!("mod texture: {}", ov.label), detail),
            Err(e) => {
                report.soft_fail(format!("mod texture: {}", ov.label), e);
                continue 'overrides;
            }
        }

        let vtex_abs = content_root.join(&rel_vtex);
        if let Err(e) = write_vtex_source(&vtex_abs, &rel_png) {
            report.soft_fail(format!("mod texture: {}", ov.label), e.to_string());
            continue 'overrides;
        }
        if cfg.skip_compile {
            staged.push(rel_c);
            continue;
        }
        match run_resource_compiler(cfg, &vtex_abs.to_string_lossy()) {
            Ok(detail) => report.ok_step(format!("compile (mod texture): {rel_c}"), detail),
            Err(e) => {
                report.soft_fail(format!("compile (mod texture): {rel_c}"), e);
                continue 'overrides;
            }
        }
        staged.push(rel_c);
    }
    let _ = std::fs::remove_dir_all(&tmp_dir);
    staged.sort();
    staged.dedup();
    Ok((staged, dirty))
}

/// Composite every poster override into its atlas sheet and recompile the
/// sheet's material(s). Returns compiled-root-relative `_c` paths to stage.
fn compile_posters(
    cfg: &CompileConfig,
    content_root: &Path,
    compiled_root: &Path,
    report: &mut CompileReport,
) -> Result<(Vec<String>, bool), ()> {
    let mut staged: Vec<String> = Vec::new();
    let mut dirty = false;
    if cfg.poster_overrides.is_empty() {
        return Ok((staged, false));
    }
    let helper = match cfg.vpk_helper_path.as_deref() {
        Some(h) => h,
        None => {
            report.soft_fail("posters", "vpkHelperPath not set");
            return Ok((staged, true));
        }
    };
    let pak = match cfg.pak_path.as_deref() {
        Some(p) => p,
        None => {
            report.soft_fail("posters", "pakPath not set (needed to read the vanilla atlas)");
            return Ok((staged, true));
        }
    };
    let ffmpeg = cfg.ffmpeg_path.as_deref();

    let mut by_sheet: std::collections::BTreeMap<&str, Vec<&PosterCompile>> = Default::default();
    for ov in &cfg.poster_overrides {
        by_sheet.entry(ov.sheet_id.as_str()).or_default().push(ov);
    }
    // Composite biggest-first so a whole-sheet replacement goes under any
    // per-region art on the same sheet (matches the UI preview's layering).
    for ovs in by_sheet.values_mut() {
        ovs.sort_by_key(|o| std::cmp::Reverse(u64::from(o.w) * u64::from(o.h)));
    }

    // Per-sheet failures are soft: one broken sheet shouldn't sink the build.
    'sheets: for (sheet_id, ovs) in by_sheet {
        let materials: Vec<String> = ovs[0]
            .materials
            .iter()
            .map(|m| m.trim_matches('/').to_string())
            .collect();
        if materials.is_empty() {
            report.soft_fail(format!("posters: {sheet_id}"), "no materials listed");
            continue 'sheets;
        }
        let primary_rel = &materials[0];
        let primary_vmat = content_root.join(primary_rel);
        let compiled_ok = compiled_root.join(format!("{primary_rel}_c")).exists();
        // The content vmat is the staging source of truth for texture stems, so
        // its absence forces a fresh decompile even when hashes match.
        if primary_vmat.exists()
            && ovs.iter().all(|o| o.up_to_date(cfg.skip_compile, compiled_ok))
        {
            if let Ok(text) = std::fs::read_to_string(&primary_vmat) {
                for mat in &materials {
                    let refs = vmat_texture_refs(&text);
                    staged.extend(poster_staged_rels(compiled_root, mat, &refs));
                }
                report.ok_step(format!("posters up to date: {sheet_id}"), "unchanged - skipped");
                continue;
            }
        }

        dirty = true;
        // Fresh vanilla decompile of every material sampling this sheet (also
        // resets the sheet textures so removed overrides don't linger).
        for mat in &materials {
            let mat_c = format!("{mat}_c");
            if let Err(e) = crate::vpk::material_from_vpk_with_shaders(
                helper,
                pak,
                &mat_c,
                &content_root.to_string_lossy(),
                Some(&compiler_gameinfo(cfg)),
            ) {
                report.soft_fail(format!("decompile material: {mat}"), e);
                continue 'sheets;
            }
        }
        let text = match std::fs::read_to_string(&primary_vmat) {
            Ok(t) => t,
            Err(e) => {
                report.soft_fail(format!("read material: {primary_rel}"), e.to_string());
                continue 'sheets;
            }
        };
        let refs = vmat_texture_refs(&text);
        let color_rel = refs
            .iter()
            .find(|(p, _)| p.starts_with("TextureColor"))
            .map(|(_, v)| v.clone());
        let trans_rel = refs
            .iter()
            .find(|(p, _)| p.starts_with("TextureTranslucency"))
            .map(|(_, v)| v.clone());
        let Some(color_rel) = color_rel else {
            report.soft_fail(format!("posters: {sheet_id}"), "material has no color texture");
            continue 'sheets;
        };
        // resourcecompiler must only see source params.
        for mat in &materials {
            let p = content_root.join(mat);
            if let Ok(t) = std::fs::read_to_string(&p) {
                let _ = std::fs::write(&p, strip_compiled_textures(&t));
            }
        }

        let color_abs = content_root.join(&color_rel);
        for ov in ovs.iter() {
            // Erase overrides carry no art: blank the trans rect so the decal
            // disappears in-game, and skip the color composite entirely.
            if ov.erase {
                match &trans_rel {
                    Some(trans) if content_root.join(trans).exists() => {
                        let trans_abs = content_root.join(trans);
                        if let Err(e) =
                            erase_trans_rect(ffmpeg, &trans_abs, ov.x, ov.y, ov.w, ov.h)
                        {
                            report.soft_fail(format!("erase decal: {}", ov.label), e);
                            continue 'sheets;
                        }
                        report.ok_step(
                            format!("erase decal: {}", ov.label),
                            format!("{}x{} at ({},{})", ov.w, ov.h, ov.x, ov.y),
                        );
                    }
                    _ => {
                        report.soft_fail(
                            format!("erase decal: {}", ov.label),
                            "this sheet has no trans mask - the decal can't be hidden",
                        );
                        continue 'sheets;
                    }
                }
                continue;
            }
            if let Err(e) = composite_poster(
                ffmpeg,
                &color_abs,
                &ov.source_image,
                ov.x,
                ov.y,
                ov.w,
                ov.h,
                &ov.fit,
                ov.rotation,
                ov.alpha_coverage < 0.98,
            ) {
                report.soft_fail(format!("poster art: {}", ov.label), e);
                continue 'sheets;
            }
            if ov.alpha_coverage < 0.98 {
                if let Some(trans) = &trans_rel {
                    let trans_abs = content_root.join(trans);
                    if trans_abs.exists() {
                        if let Err(e) = composite_trans_alpha(
                            ffmpeg,
                            &trans_abs,
                            &ov.source_image,
                            ov.x,
                            ov.y,
                            ov.w,
                            ov.h,
                            &ov.fit,
                            ov.rotation,
                        ) {
                            report.soft_fail(format!("poster trans: {}", ov.label), e);
                            continue 'sheets;
                        }
                    }
                }
            }
            report.ok_step(
                format!("poster: {}", ov.label),
                format!("{}x{} at ({},{}) {}", ov.w, ov.h, ov.x, ov.y, ov.fit),
            );
        }
        if cfg.skip_compile {
            continue;
        }
        for mat in &materials {
            let p = content_root.join(mat);
            match run_resource_compiler(cfg, &p.to_string_lossy()) {
                Ok(detail) => report.ok_step(format!("compile (poster): {mat}"), detail),
                Err(e) => {
                    report.soft_fail(format!("compile (poster): {mat}"), e);
                    continue 'sheets;
                }
            }
            staged.extend(poster_staged_rels(compiled_root, mat, &refs));
        }
    }
    staged.sort();
    staged.dedup();
    Ok((staged, dirty))
}

/// Path inside the game tree that `abilities.vdata` compiles/stages to.
const ABILITIES_VDATA_REL: &str = "scripts/abilities.vdata";
const ABILITIES_VDATA_C_REL: &str = "scripts/abilities.vdata_c";

/// A value safe to emit UNQUOTED in vdata: a plain number. Anything with a unit
/// or other characters (e.g. `34m`, `1.5s`, `50%`) MUST be quoted or the
/// resourcecompiler rejects it ("Invalid value"). Vanilla stores unit-bearing
/// bonuses quoted already (`m_strBonus = "10m"`), so quoting matches its style.
fn is_bare_number(v: &str) -> bool {
    let v = v.trim();
    !v.is_empty()
        && v.chars().any(|c| c.is_ascii_digit())
        && v
            .chars()
            .all(|c| c.is_ascii_digit() || matches!(c, '.' | '-' | '+' | 'e' | 'E'))
}

/// Rewrite each override in the decompiled `abilities.vdata`, leaving every other
/// byte intact. A normal `prop_key` rewrites the matching `m_mapAbilityProperties`
/// `m_strValue`; a `@upgrade:N` key rewrites the Nth `m_strBonus` (T1/T2/T3 ability
/// upgrade) within that ability. Quote style is preserved for numeric values, but
/// a non-numeric value (a unit like `34m`) is always quoted so the compile
/// doesn't choke when it lands on a bare-number field (e.g. after a patch shifts
/// the layout the randomizer cached).
fn apply_vdata_overrides(text: &str, overrides: &[VdataCompile]) -> String {
    use std::collections::HashMap;
    let mut want: HashMap<&str, HashMap<&str, &str>> = HashMap::new();
    let mut want_upg: HashMap<&str, HashMap<usize, &str>> = HashMap::new();
    // `@weapon:<field>` → rewrite a flat numeric field inside the entry's
    // `m_WeaponInfo` block (gun stats: bullet damage, clip size, cycle time…).
    let mut want_weapon: HashMap<&str, HashMap<&str, &str>> = HashMap::new();
    // `@tier` → rewrite an item's `m_iItemTier` (`EModTier_N`). The game derives
    // shop cost from the tier, so this re-tiers and re-prices the item.
    let mut want_tier: HashMap<&str, &str> = HashMap::new();
    for ov in overrides {
        if let Some(field) = ov.prop_key.strip_prefix("@weapon:") {
            want_weapon.entry(ov.ability_key.as_str()).or_default().insert(field, ov.value.as_str());
        } else if ov.prop_key == "@tier" {
            want_tier.insert(ov.ability_key.as_str(), ov.value.as_str());
        } else if let Some(idx) = ov.prop_key.strip_prefix("@upgrade:").and_then(|s| s.parse::<usize>().ok()) {
            want_upg.entry(ov.ability_key.as_str()).or_default().insert(idx, ov.value.as_str());
        } else {
            want.entry(ov.ability_key.as_str()).or_default().insert(ov.prop_key.as_str(), ov.value.as_str());
        }
    }
    let mut out = String::with_capacity(text.len() + 64);
    let mut in_wanted = false;
    let mut in_wanted_upg = false;
    let mut in_wanted_weapon = false;
    let mut in_wanted_tier = false;
    let mut weapon_info_depth: Option<usize> = None; // depth of the m_WeaponInfo block
    let mut cur_ability: Option<&str> = None;
    let mut props_depth: Option<usize> = None;
    let mut pending: Option<&str> = None; // value to write at the next m_strValue
    let mut bonus_idx: usize = 0; // m_strBonus occurrence counter within the ability
    for line in text.split_inclusive('\n') {
        let nl = line.ends_with('\n');
        let body = line.strip_suffix('\n').unwrap_or(line);
        let depth = body.chars().take_while(|&c| c == '\t').count();
        let t = body.trim();
        let top_level = body.starts_with('\t') && !body.starts_with("\t\t");

        // Top-level ability block opener resets all per-block state.
        if top_level {
            if let Some(k) = t.strip_suffix('=').map(str::trim) {
                if !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                    cur_ability = Some(k);
                    in_wanted = want.contains_key(k);
                    in_wanted_upg = want_upg.contains_key(k);
                    in_wanted_weapon = want_weapon.contains_key(k);
                    in_wanted_tier = want_tier.contains_key(k);
                    props_depth = None;
                    weapon_info_depth = None;
                    pending = None;
                    bonus_idx = 0;
                    out.push_str(line);
                    continue;
                }
            }
        }

        // Rewrite a base property value when one is pending.
        if pending.is_some() && t.starts_with("m_strValue") {
            if let (Some(a), Some(b)) = (body.find('"'), body.rfind('"')) {
                if b > a {
                    out.push_str(&body[..=a]);
                    out.push_str(pending.unwrap());
                    out.push_str(&body[b..]);
                    if nl {
                        out.push('\n');
                    }
                    pending = None;
                    continue;
                }
            }
        }

        // Rewrite an upgrade bonus by occurrence index (preserve quote style).
        if in_wanted_upg && t.starts_with("m_strBonus") {
            let this = bonus_idx;
            bonus_idx += 1;
            if let Some(v) = cur_ability.and_then(|a| want_upg.get(a)).and_then(|m| m.get(&this)) {
                if let Some(eq) = body.find(" = ") {
                    // Quote if the original was quoted OR the value isn't a plain
                    // number (a unit like `34m` must be quoted to be valid).
                    let quoted = body[eq + 3..].trim_start().starts_with('"') || !is_bare_number(v);
                    out.push_str(&body[..eq + 3]);
                    if quoted {
                        out.push('"');
                        out.push_str(v);
                        out.push('"');
                    } else {
                        out.push_str(v);
                    }
                    if nl {
                        out.push('\n');
                    }
                    continue;
                }
            }
        }

        // Rewrite a weapon-info field (gun stats) — flat `field = value` at one
        // level inside the entry's m_WeaponInfo block, preserving quote style.
        if in_wanted_weapon {
            if let Some(wd) = weapon_info_depth {
                if depth <= wd && t == "}" {
                    weapon_info_depth = None;
                } else if depth == wd + 1 {
                    if let Some(eq) = t.find(" = ") {
                        let field = &t[..eq];
                        if let Some(v) = cur_ability.and_then(|a| want_weapon.get(a)).and_then(|m| m.get(field)) {
                            if let Some(beq) = body.find(" = ") {
                                let quoted = body[beq + 3..].trim_start().starts_with('"') || !is_bare_number(v);
                                out.push_str(&body[..beq + 3]);
                                if quoted {
                                    out.push('"');
                                    out.push_str(v);
                                    out.push('"');
                                } else {
                                    out.push_str(v);
                                }
                                if nl {
                                    out.push('\n');
                                }
                                continue;
                            }
                        }
                    }
                }
            } else if t.starts_with("m_WeaponInfo") && t.ends_with('=') {
                weapon_info_depth = Some(depth);
            }
        }

        // Rewrite an item's tier token (`m_iItemTier = "EModTier_N"`) in place,
        // preserving the quotes. A direct field of the item block (not nested).
        if in_wanted_tier && t.starts_with("m_iItemTier") {
            if let (Some(a), Some(b)) = (body.find('"'), body.rfind('"')) {
                if b > a {
                    if let Some(v) = cur_ability.and_then(|c| want_tier.get(c)) {
                        out.push_str(&body[..=a]);
                        out.push_str(v);
                        out.push_str(&body[b..]);
                        if nl {
                            out.push('\n');
                        }
                        continue;
                    }
                }
            }
        }

        if in_wanted {
            if let Some(pd) = props_depth {
                if depth <= pd && t == "}" {
                    props_depth = None;
                    pending = None;
                } else if depth == pd + 1 {
                    if let Some(k) = t.strip_suffix('=').map(str::trim) {
                        if !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                            pending = cur_ability
                                .and_then(|a| want.get(a))
                                .and_then(|m| m.get(k))
                                .copied();
                        }
                    }
                }
            } else if t.starts_with("m_mapAbilityProperties") && t.ends_with('=') {
                props_depth = Some(depth);
            }
        }
        out.push_str(line);
    }
    out
}

/// Drop the top-level `_include = [ … ]` array. The decompiled file already
/// inlines the resolved data, so the includes are redundant — and the
/// resourcecompiler aborts on the missing `.vdata_inc` source files if they
/// remain. (See the vdata spike: stripping this is what makes the recompile work.)
fn strip_vdata_includes(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut skipping = false;
    for line in text.split_inclusive('\n') {
        let body = line.strip_suffix('\n').unwrap_or(line);
        let depth = body.chars().take_while(|&c| c == '\t').count();
        let t = body.trim();
        if skipping {
            if depth == 1 && t == "]" {
                skipping = false;
            }
            continue; // drop every line of the include block, brackets included
        }
        if depth == 1 && t == "_include =" {
            skipping = true;
            continue;
        }
        out.push_str(line);
    }
    out
}

/// Apply all gameplay-config edits: decompile the vanilla `abilities.vdata`,
/// rewrite the edited property values, strip `_include`, and recompile to
/// `abilities.vdata_c`. Returns Ok(()) (the produced `_c` is staged in the
/// per-variant loop, like icons/effects).
fn compile_vdata_overrides(
    cfg: &CompileConfig,
    content_root: &Path,
    compiled_root: &Path,
    report: &mut CompileReport,
) -> Result<bool, ()> {
    if cfg.vdata_overrides.is_empty() {
        return Ok(false);
    }
    // Up-to-date skip: same edits against the same game pak, output on disk.
    let stamp = content_root.join("scripts/.eim_abilities_stamp");
    let key = fingerprint(&format!("{:?}|{}", cfg.vdata_overrides, pak_identity(cfg)));
    if !cfg.skip_compile
        && compiled_root.join(ABILITIES_VDATA_C_REL).exists()
        && stamp_matches(&stamp, &key)
    {
        report.ok_step("config edits up to date", "unchanged - skipped");
        return Ok(false);
    }
    let _ = std::fs::remove_file(&stamp);
    let helper = match cfg.vpk_helper_path.as_deref() {
        Some(h) => h,
        None => {
            report.soft_fail("config edits", "vpkHelperPath not set");
            return Ok(true);
        }
    };
    let pak = match cfg.pak_path.as_deref() {
        Some(p) => p,
        None => {
            report.soft_fail("config edits", "pakPath not set (needed to read vanilla abilities.vdata)");
            return Ok(true);
        }
    };
    let content_vdata = content_root.join(ABILITIES_VDATA_REL);
    if let Some(parent) = content_vdata.parent() {
        if let Err(e) = std::fs::create_dir_all(parent) {
            {
            report.soft_fail("prepare config dir", e.to_string());
            return Ok(true);
        }
        }
    }
    if let Err(e) =
        crate::vpk::decompile_from_vpk(helper, pak, ABILITIES_VDATA_C_REL, &content_vdata.to_string_lossy())
    {
        {
            report.soft_fail("decompile abilities.vdata", e);
            return Ok(true);
        }
    }
    let text = match std::fs::read_to_string(&content_vdata) {
        Ok(t) => t,
        Err(e) => {
            report.soft_fail("read abilities.vdata", e.to_string());
            return Ok(true);
        }
    };
    let edited = apply_vdata_overrides(&text, &cfg.vdata_overrides);
    let stripped = strip_vdata_includes(&edited);
    if let Err(e) = std::fs::write(&content_vdata, stripped) {
        {
            report.soft_fail("write abilities.vdata", e.to_string());
            return Ok(true);
        }
    }
    report.ok_step("config edits", format!("{} value(s)", cfg.vdata_overrides.len()));
    if cfg.skip_compile {
        return Ok(true);
    }
    match run_resource_compiler(cfg, &content_vdata.to_string_lossy()) {
        Ok(detail) => {
            report.ok_step("compile (config)", detail);
            let _ = std::fs::write(&stamp, &key);
        }
        Err(e) => {
            report.soft_fail("compile (config)", e);
            return Ok(true);
        }
    }
    Ok(true)
}

const GENERIC_DATA_REL: &str = "scripts/generic_data.vdata";
const GENERIC_DATA_C_REL: &str = "scripts/generic_data.vdata_c";

/// Rewrite the first `<key> = <value>` occurrence for each global override,
/// preserving indentation and every other byte.
fn apply_global_overrides(text: &str, overrides: &[GlobalCompile]) -> String {
    use std::collections::HashMap;
    let mut want: HashMap<&str, &str> = HashMap::new();
    for ov in overrides {
        want.entry(ov.key.as_str()).or_insert(ov.value.as_str());
    }
    let mut done: std::collections::HashSet<&str> = std::collections::HashSet::new();
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        let nl = line.ends_with('\n');
        let body = line.strip_suffix('\n').unwrap_or(line);
        let t = body.trim_start();
        let indent = &body[..body.len() - t.len()];
        if let Some((k, _)) = t.split_once(" = ") {
            if !done.contains(k) {
                if let Some(v) = want.get(k) {
                    out.push_str(indent);
                    out.push_str(k);
                    out.push_str(" = ");
                    out.push_str(v);
                    if nl {
                        out.push('\n');
                    }
                    done.insert(k);
                    continue;
                }
            }
        }
        out.push_str(line);
    }
    out
}

/// Decompile `generic_data.vdata`, rewrite the edited global fields, and
/// recompile to `generic_data.vdata_c` (no `_include` block in this file).
fn compile_global_overrides(
    cfg: &CompileConfig,
    content_root: &Path,
    compiled_root: &Path,
    report: &mut CompileReport,
) -> Result<bool, ()> {
    if cfg.global_overrides.is_empty() {
        return Ok(false);
    }
    // Up-to-date skip: same edits against the same game pak, output on disk.
    let stamp = content_root.join("scripts/.eim_generic_stamp");
    let key = fingerprint(&format!("{:?}|{}", cfg.global_overrides, pak_identity(cfg)));
    if !cfg.skip_compile
        && compiled_root.join(GENERIC_DATA_C_REL).exists()
        && stamp_matches(&stamp, &key)
    {
        report.ok_step("global stats up to date", "unchanged - skipped");
        return Ok(false);
    }
    let _ = std::fs::remove_file(&stamp);
    let helper = match cfg.vpk_helper_path.as_deref() {
        Some(h) => h,
        None => {
            report.soft_fail("global stats", "vpkHelperPath not set");
            return Ok(true);
        }
    };
    let pak = match cfg.pak_path.as_deref() {
        Some(p) => p,
        None => {
            report.soft_fail("global stats", "pakPath not set (needed to read vanilla generic_data.vdata)");
            return Ok(true);
        }
    };
    let content_gd = content_root.join(GENERIC_DATA_REL);
    if let Some(parent) = content_gd.parent() {
        if let Err(e) = std::fs::create_dir_all(parent) {
            {
            report.soft_fail("prepare global dir", e.to_string());
            return Ok(true);
        }
        }
    }
    if let Err(e) =
        crate::vpk::decompile_from_vpk(helper, pak, GENERIC_DATA_C_REL, &content_gd.to_string_lossy())
    {
        {
            report.soft_fail("decompile generic_data.vdata", e);
            return Ok(true);
        }
    }
    let text = match std::fs::read_to_string(&content_gd) {
        Ok(t) => t,
        Err(e) => {
            report.soft_fail("read generic_data.vdata", e.to_string());
            return Ok(true);
        }
    };
    let edited = apply_global_overrides(&text, &cfg.global_overrides);
    if let Err(e) = std::fs::write(&content_gd, edited) {
        {
            report.soft_fail("write generic_data.vdata", e.to_string());
            return Ok(true);
        }
    }
    report.ok_step("global stats", format!("{} value(s)", cfg.global_overrides.len()));
    if cfg.skip_compile {
        return Ok(true);
    }
    match run_resource_compiler(cfg, &content_gd.to_string_lossy()) {
        Ok(detail) => {
            report.ok_step("compile (global)", detail);
            let _ = std::fs::write(&stamp, &key);
        }
        Err(e) => {
            report.soft_fail("compile (global)", e);
            return Ok(true);
        }
    }
    Ok(true)
}

/// Rewrite each `(entity, field)` override's value within its entity block,
/// matching the field at the entity's top level (depth 2). Preserves quote style.
fn apply_world_overrides(text: &str, overrides: &[WorldCompile]) -> String {
    use std::collections::HashMap;
    // entity -> {field -> value}
    let mut want: HashMap<&str, HashMap<&str, &str>> = HashMap::new();
    for ov in overrides {
        want.entry(ov.entity.as_str()).or_default().insert(ov.field.as_str(), ov.value.as_str());
    }
    let mut out = String::with_capacity(text.len() + 64);
    let mut cur_fields: Option<&HashMap<&str, &str>> = None;
    // Name of the depth-2 sub-map we're currently inside (e.g. `m_mapStartingStats`),
    // so a field key written as `m_mapStartingStats::EMaxHealth` can be rewritten at
    // depth 3 without colliding with same-named keys in other sub-maps.
    let mut cur_submap: Option<&str> = None;
    // Rewrite the value portion of `body` (after ` = `) with `v`, preserving the
    // original quote style and trailing newline.
    let rewrite = |out: &mut String, body: &str, v: &str, nl: bool| -> bool {
        if let Some(eq) = body.find(" = ") {
            let quoted = body[eq + 3..].trim_start().starts_with('"');
            out.push_str(&body[..eq + 3]);
            if quoted {
                out.push('"');
                out.push_str(v);
                out.push('"');
            } else {
                out.push_str(v);
            }
            if nl {
                out.push('\n');
            }
            return true;
        }
        false
    };
    for line in text.split_inclusive('\n') {
        let nl = line.ends_with('\n');
        let body = line.strip_suffix('\n').unwrap_or(line);
        let depth = body.chars().take_while(|&c| c == '\t').count();
        let t = body.trim();
        let top_level = body.starts_with('\t') && !body.starts_with("\t\t");
        if top_level {
            if let Some(k) = t.strip_suffix('=').map(str::trim) {
                if !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                    cur_fields = want.get(k);
                    cur_submap = None;
                    out.push_str(line);
                    continue;
                }
            }
        }
        if depth == 2 {
            // Track entering/leaving a depth-2 sub-map block.
            if t == "}" {
                cur_submap = None;
            } else if let Some(k) = t.strip_suffix('=').map(str::trim) {
                if !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                    cur_submap = Some(k);
                }
            }
            // Rewrite a direct field (depth 2) of a wanted entity. Field names are
            // unique at the entity's top level, so this hits each at most once.
            if let (Some(fields), Some((k, _))) = (cur_fields, t.split_once(" = ")) {
                if let Some(v) = fields.get(k) {
                    if rewrite(&mut out, body, v, nl) {
                        continue;
                    }
                }
            }
        } else if depth == 3 {
            // Rewrite a sub-map-scoped field (`<submap>::<leaf>`) of a wanted entity.
            if let (Some(fields), Some(sm), Some((leaf, _))) = (cur_fields, cur_submap, t.split_once(" = ")) {
                let key = format!("{sm}::{leaf}");
                if let Some(v) = fields.get(key.as_str()) {
                    if rewrite(&mut out, body, v, nl) {
                        continue;
                    }
                }
            }
        }
        out.push_str(line);
    }
    out
}

/// Apply world-entity edits: group overrides by source file, then per file
/// decompile → rewrite fields → strip `_include` (no-op if absent) → recompile.
/// Returns the list of produced `<file>_c` rels to stage.
fn compile_world_overrides(
    cfg: &CompileConfig,
    content_root: &Path,
    compiled_root: &Path,
    report: &mut CompileReport,
) -> Result<(Vec<String>, bool), ()> {
    if cfg.world_overrides.is_empty() {
        return Ok((vec![], false));
    }
    // Up-to-date skip: same edits against the same game pak, outputs on disk.
    let stamp = content_root.join("scripts/.eim_world_stamp");
    let key = fingerprint(&format!("{:?}|{}", cfg.world_overrides, pak_identity(cfg)));
    {
        let mut files: Vec<&str> = cfg.world_overrides.iter().map(|o| o.file.as_str()).collect();
        files.sort();
        files.dedup();
        if !cfg.skip_compile
            && stamp_matches(&stamp, &key)
            && files.iter().all(|f| compiled_root.join(format!("{f}_c")).exists())
        {
            report.ok_step("world edits up to date", "unchanged - skipped");
            return Ok((files.iter().map(|f| format!("{f}_c")).collect(), false));
        }
    }
    let _ = std::fs::remove_file(&stamp);
    let helper = match cfg.vpk_helper_path.as_deref() {
        Some(h) => h,
        None => {
            report.soft_fail("world entities", "vpkHelperPath not set");
            return Ok((vec![], true));
        }
    };
    let pak = match cfg.pak_path.as_deref() {
        Some(p) => p,
        None => {
            report.soft_fail("world entities", "pakPath not set");
            return Ok((vec![], true));
        }
    };
    use std::collections::BTreeMap;
    let mut by_file: BTreeMap<&str, Vec<&WorldCompile>> = BTreeMap::new();
    for ov in &cfg.world_overrides {
        by_file.entry(ov.file.as_str()).or_default().push(ov);
    }
    let mut produced = Vec::new();
    for (file, ovs) in by_file {
        let rel_c = format!("{file}_c");
        let content_src = content_root.join(file);
        if let Some(parent) = content_src.parent() {
            if let Err(e) = std::fs::create_dir_all(parent) {
                {
            report.soft_fail("prepare world dir", e.to_string());
            return Ok((produced, true));
        }
            }
        }
        if let Err(e) = crate::vpk::decompile_from_vpk(helper, pak, &rel_c, &content_src.to_string_lossy()) {
            {
            report.soft_fail(format!("decompile {file}"), e);
            return Ok((produced, true));
        }
        }
        let text = match std::fs::read_to_string(&content_src) {
            Ok(t) => t,
            Err(e) => {
            report.soft_fail(format!("read {file}"), e.to_string());
            return Ok((produced, true));
        }
        };
        let owned: Vec<WorldCompile> = ovs.iter().map(|o| (*o).clone()).collect();
        let edited = apply_world_overrides(&text, &owned);
        let stripped = strip_vdata_includes(&edited);
        if let Err(e) = std::fs::write(&content_src, stripped) {
            {
            report.soft_fail(format!("write {file}"), e.to_string());
            return Ok((produced, true));
        }
        }
        report.ok_step(format!("world edits: {}", file.rsplit('/').next().unwrap_or(file)), format!("{} value(s)", ovs.len()));
        if !cfg.skip_compile {
            match run_resource_compiler(cfg, &content_src.to_string_lossy()) {
                Ok(detail) => report.ok_step(format!("compile (world): {}", file.rsplit('/').next().unwrap_or(file)), detail),
                Err(e) => {
            report.soft_fail(format!("compile (world): {file}"), e);
            return Ok((produced, true));
        }
            }
        }
        produced.push(rel_c);
    }
    if !cfg.skip_compile {
        let _ = std::fs::write(&stamp, &key);
    }
    Ok((produced, true))
}

/// Scale + compile all icon mods in one resourcecompiler pass. Returns
/// `(target_vtexc, produced_vtex_c_abs_path)` pairs for staging. Sources are
/// written under `panorama/images/eim_icons/` in the content tree and listed in a
/// `panorama_image_list` vdata (the headless equivalent of the Asset Browser's
/// "Recompile"); the compiler emits `<n>_png.vtex_c`, which we stage at the
/// game's `_psd.vtex_c` path so it overrides (the suffix is just naming).
/// Fingerprint of everything that affects the compiled icons: each source
/// file's identity (path/len/mtime) + the scale/hue params. Matches = the
/// existing outputs are current and the whole pass can be skipped.
fn icons_fingerprint(cfg: &CompileConfig) -> String {
    // Bumped when the svg-target encoding changes (svgvec1: vectorized paths
    // replaced the <image>-wrapped PNG panorama never drew), so existing logo
    // swaps rebuild instead of shipping the stale output.
    let mut key = String::from("svgvec1\n");
    for m in &cfg.icon_mods {
        let meta = std::fs::metadata(&m.source_image).ok();
        let len = meta.as_ref().map(|x| x.len()).unwrap_or(0);
        let mtime = meta
            .and_then(|x| x.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);
        key.push_str(&format!(
            "{}|{len}|{mtime}|{}|{}|{}|{}\n",
            m.source_image, m.target_vtexc, m.width, m.height, m.hue
        ));
    }
    fingerprint(&key)
}

/// Compiled-output rel for icon slot `i`: svg targets compile `icon_i.svg` →
/// `icon_i.vsvg_c`; raster targets ride the png list → `icon_i_png.vtex_c`.
fn icon_out_rel(i: usize, target: &str) -> String {
    if target.ends_with(".vsvg_c") {
        format!("panorama/images/eim_icons/icon_{i}.vsvg_c")
    } else {
        format!("panorama/images/eim_icons/icon_{i}_png.vtex_c")
    }
}

/// Returns the staging list + whether any real work happened (false = the
/// stamp matched and everything was skipped).
fn compile_icon_mods(
    cfg: &CompileConfig,
    content_root: &Path,
    compiled_root: &Path,
    report: &mut CompileReport,
) -> Result<(Vec<(String, PathBuf)>, bool), ()> {
    if cfg.icon_mods.is_empty() {
        return Ok((vec![], false));
    }
    let icons_dir = content_root.join("panorama/images/eim_icons");
    if let Err(e) = std::fs::create_dir_all(&icons_dir) {
        report.soft_fail("prepare icons dir", e.to_string());
        return Ok((vec![], true));
    }

    // Up-to-date skip: unchanged sources + params and outputs still on disk.
    let stamp_file = icons_dir.join(".eim_iconstamp");
    let want = icons_fingerprint(cfg);
    if !cfg.skip_compile && stamp_matches(&stamp_file, &want) {
        let produced: Vec<(String, PathBuf)> = cfg
            .icon_mods
            .iter()
            .enumerate()
            .map(|(i, m)| {
                let rel = m.target_vtexc.trim_matches('/').to_string();
                let out = compiled_root.join(icon_out_rel(i, &rel));
                (rel, out)
            })
            .collect();
        if produced.iter().all(|(_, p)| p.exists()) {
            report.ok_step("icons up to date", "unchanged - skipped");
            return Ok((produced, false));
        }
    }
    let _ = std::fs::remove_file(&stamp_file);

    let mut list = String::new();
    let mut produced: Vec<(String, PathBuf)> = Vec::new();
    let mut all_ok = true;
    for (i, m) in cfg.icon_mods.iter().enumerate() {
        let mut w = m.width.clamp(1, 4096);
        let mut h = m.height.clamp(1, 4096);
        let is_svg = m.target_vtexc.trim_matches('/').ends_with(".vsvg_c");
        if is_svg && w.max(h) > SVG_RASTER_MAX {
            // Vectorized below: cap the raster, keep the aspect.
            let s = SVG_RASTER_MAX as f64 / w.max(h) as f64;
            w = ((w as f64 * s).round() as u32).max(1);
            h = ((h as f64 * s).round() as u32).max(1);
        }
        let png = icons_dir.join(format!("icon_{i}.png"));
        let label = m.target_vtexc.rsplit('/').next().unwrap_or(&m.target_vtexc);
        // A bad source image skips just this icon, not the whole build.
        if let Err(e) = render_icon(cfg.ffmpeg_path.as_deref(), &m.source_image, w, h, m.hue, &png.to_string_lossy()) {
            report.soft_fail(format!("scale icon: {label}"), e);
            all_ok = false;
            continue;
        }
        let rel = m.target_vtexc.trim_matches('/').to_string();
        if is_svg {
            // SVG target (hero name logo): panorama's svg renderer can't draw
            // an embedded raster, so vectorize the rendered art into paths;
            // the image list compiles .svg straight to .vsvg_c.
            let svg = match rgba_pixels(cfg.ffmpeg_path.as_deref(), &png.to_string_lossy(), w, h) {
                Ok(px) => raster_to_svg(&px, w, h),
                Err(e) => {
                    report.soft_fail(format!("read icon: {label}"), e);
                    all_ok = false;
                    continue;
                }
            };
            if let Err(e) = std::fs::write(icons_dir.join(format!("icon_{i}.svg")), svg) {
                report.soft_fail(format!("write icon svg: {label}"), e.to_string());
                all_ok = false;
                continue;
            }
            list.push_str(&format!("\t\tpanorama:\"file://{{images}}/eim_icons/icon_{i}.svg\",\n"));
        } else {
            list.push_str(&format!("\t\tpanorama:\"file://{{images}}/eim_icons/icon_{i}.png\",\n"));
        }
        produced.push((rel.clone(), compiled_root.join(icon_out_rel(i, &rel))));
    }
    report.ok_step("scale icons", format!("{} icon(s)", produced.len()));

    if cfg.skip_compile {
        return Ok((produced, true));
    }

    let vdata = content_root.join("eim_icons.vdata");
    let body = format!(
        "{ENCODING_HEADER}{{\n\tgeneric_data_type = \"panorama_image_list\"\n\timage_list =\n\t[\n{list}\t]\n}}\n"
    );
    if let Err(e) = std::fs::write(&vdata, body) {
        report.soft_fail("write icon vdata", e.to_string());
        return Ok((vec![], true));
    }
    match run_resource_compiler(cfg, &vdata.to_string_lossy()) {
        Ok(detail) => report.ok_step("compile icons", detail),
        Err(e) => {
            report.soft_fail("compile icons", e);
            return Ok((vec![], true));
        }
    }
    // Stamp only fully-clean passes so a partial failure always retries.
    if all_ok && produced.iter().all(|(_, p)| p.exists()) {
        let _ = std::fs::write(&stamp_file, icons_fingerprint(cfg));
    }
    Ok((produced, true))
}

/// Run the full pipeline. Returns a per-step report (never panics; failures are
/// recorded and stop subsequent steps). Kept for tests/headless use — the app
/// itself goes through [`run_with_progress`].
#[cfg_attr(not(test), allow(dead_code))]
pub fn run(cfg: &CompileConfig) -> CompileReport {
    run_with_progress(cfg, None)
}

/// Like [`run`], but each step is also sent to `progress` as it happens
/// (drives the UI's live compile feed via the command layer).
pub fn run_with_progress(
    cfg: &CompileConfig,
    progress: Option<std::sync::mpsc::Sender<StepResult>>,
) -> CompileReport {
    let mut report = CompileReport::new();
    report.progress = progress;
    if internal_run(cfg, &mut report).is_err() {
        report.ok = false;
    }
    // Failure roll-up: soft failures kept the pipeline going, so list what
    // broke in one place instead of making the user scan the whole feed.
    let failed: Vec<String> = report
        .steps
        .iter()
        .filter(|s| !s.ok)
        .map(|s| s.name.clone())
        .collect();
    if !failed.is_empty() {
        let mut list = failed.join(" · ");
        if list.len() > 600 {
            list.truncate(600);
            list.push_str(" …");
        }
        report.steps.push(StepResult {
            name: format!("⚠ {} item(s) failed", failed.len()),
            ok: false,
            detail: list,
            pct: None,
        });
        report.emit_last();
    }
    report
}

/// UI Master: write each edited panorama source into the content tree,
/// compile the batch, and hand back the compiled rels to stage (whole-file
/// overrides at the game's own paths). Returns (rels, dirty).
pub(crate) fn compile_ui_overrides(
    cfg: &CompileConfig,
    content_root: &Path,
    compiled_root: &Path,
    report: &mut CompileReport,
) -> Result<(Vec<String>, bool), ()> {
    if cfg.ui_overrides.is_empty() {
        return Ok((vec![], false));
    }
    let rels: Vec<String> = cfg.ui_overrides.iter().map(|u| u.target_rel.clone()).collect();

    // Up-to-date skip: the texts themselves are the fingerprint.
    let stamp = content_root.join(".eim_uistamp");
    let key = {
        let mut k = String::from("v1\n");
        for u in &cfg.ui_overrides {
            k.push_str(&format!("{}|{}\n", u.target_rel, fingerprint(&u.text)));
        }
        fingerprint(&k)
    };
    if !cfg.skip_compile
        && stamp_matches(&stamp, &key)
        && rels.iter().all(|r| compiled_root.join(r).exists())
    {
        report.ok_step("UI files up to date", "unchanged - skipped");
        return Ok((rels, false));
    }
    let _ = std::fs::remove_file(&stamp);

    // Compiled path -> source path: panorama sources use plain extensions
    // (`.vcss_c` compiles from `.css`, `.vxml_c` from `.xml`).
    let mut sources: Vec<String> = Vec::new();
    let mut all_ok = true;
    for u in &cfg.ui_overrides {
        let src_rel = u
            .target_rel
            .replace(".vcss_c", ".css")
            .replace(".vxml_c", ".xml");
        let path = content_root.join(&src_rel);
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        match std::fs::write(&path, &u.text) {
            Ok(()) => sources.push(path.to_string_lossy().into_owned()),
            Err(e) => {
                report.soft_fail(format!("UI file: {}", u.target_rel), e.to_string());
                all_ok = false;
            }
        }
    }
    if !sources.is_empty() && !cfg.skip_compile {
        match run_resource_compiler_multi(cfg, &sources) {
            Ok(_) => report.ok_step("UI files", format!("{} file(s) compiled", sources.len())),
            Err(e) => {
                report.soft_fail("UI files: compile", e);
                return Ok((vec![], true));
            }
        }
    }
    if all_ok && !cfg.skip_compile {
        let _ = std::fs::write(&stamp, &key);
    }
    Ok((rels, true))
}

/// Step budget for the progress bar: a rough forecast of how many steps this
/// run will record. Only the bar's pacing depends on it (pct saturates at 99
/// until the run truly ends), so close-enough beats exact.
fn estimate_steps(cfg: &CompileConfig) -> usize {
    let mut est = 8; // fixed overhead: setup, events compile, stage, pack, summary
    let mut relpaths: std::collections::HashSet<&str> = std::collections::HashSet::new();
    for ev in &cfg.events {
        if !ev.songs.is_empty() {
            relpaths.insert(ev.events_relpath.as_str());
        }
        for s in &ev.songs {
            est += 1; // every song records at least an up-to-date/skip step
            if !(s.current_hash.is_some() && s.current_hash == s.last_compiled_hash) {
                est += 1; // changed songs render + compile
            }
        }
    }
    est += 2 * relpaths.len(); // merge + compile per touched events file
    est += cfg.icon_mods.len();
    est += 2 * cfg.sound_overrides.len();
    est += 2 * cfg.effect_overrides.len();
    est += 2 * cfg
        .poster_overrides
        .iter()
        .map(|p| p.sheet_id.as_str())
        .collect::<std::collections::HashSet<_>>()
        .len();
    est += 2 * cfg.hero_textures.len();
    est += 3 * cfg.dynpaints.len();
    est += 2 * cfg.mod_textures.len();
    est += cfg.model_overrides.len();
    if let Some(dm) = &cfg.digimod {
        est += 3
            + dm.scares.len()
            + dm.deaths.len()
            + dm.misses.len()
            + dm.sounds.len()
            + 2 * dm.merge_vpks.len();
    }
    if !cfg.vdata_overrides.is_empty() {
        est += 2;
    }
    if !cfg.global_overrides.is_empty() {
        est += 1;
    }
    if !cfg.world_overrides.is_empty() {
        est += 2;
    }
    est += 2 * cfg.imported_mods.len();
    if !cfg.imported_mods.is_empty() {
        est += 3; // the combined/ variant stages + packs too
    }
    if cfg.zip_output && cfg.output_mode == "vpk" && !cfg.export_only {
        est += if cfg.imported_mods.is_empty() { 1 } else { 2 }; // one zip per variant
    }
    if !cfg.ui_overrides.is_empty() {
        est += 2; // write batch + compile batch
    }
    est
}

fn internal_run(cfg: &CompileConfig, report: &mut CompileReport) -> Result<(), ()> {
    report.est_total = estimate_steps(cfg);
    let content_root = Path::new(&cfg.content_root);
    let compiled_root = Path::new(&cfg.compiled_root);
    let ffmpeg = cfg.ffmpeg_path.as_deref();

    // Names become game file paths + soundevent refs — enforce the rule up
    // front with a clear error instead of a cryptic compiler/in-game failure.
    // (The UI sanitizes on entry and migrates old data; this is the backstop.)
    for ev in &cfg.events {
        for song in &ev.songs {
            let valid = !song.sound_name.is_empty()
                && song
                    .sound_name
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
            if !valid {
                return report.fail(
                    "validate track names",
                    format!(
                        "'{}' - track names must be lowercase letters, numbers or _ only; rename the track and recompile",
                        song.sound_name
                    ),
                );
            }
        }
    }

    // 0. Write an encoding.txt alongside the source wavs of EVERY folder songs
    //    compile into, so the compiler picks up mp3 compression AND per-file
    //    loop points (_lp tracks) everywhere.
    // The trimmed tools bundle has no `game/core` content, and the compiler
    // hard-needs core's `panorama/panorama_config.txt` the moment ANY panorama
    // input (panel js/css/xml, a panorama_image_list vdata) is in a batch -
    // the init failure fails every input AFTER the panorama ones (the
    // Jumpscares support case: "ERROR: 4 compiled, 2 failed" with the cause
    // buried mid-log). The game ships the file in its core pak - stage it
    // into the toolchain once (222 bytes) and the whole batch compiles.
    if let Some(note) = ensure_panorama_config(cfg) {
        report.ok_step("panorama config", note);
    }

    if cfg.write_encoding_txt {
        use std::collections::BTreeMap;
        let mut songs_by_folder: BTreeMap<&str, Vec<&SongCompile>> = BTreeMap::new();
        for ev in &cfg.events {
            for song in &ev.songs {
                songs_by_folder.entry(folder_for(cfg, ev)).or_default().push(song);
            }
        }
        for (folder, songs) in &songs_by_folder {
            let enc = content_root.join(folder.trim_matches('/')).join("encoding.txt");
            if let Some(parent) = enc.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            if let Err(e) = std::fs::write(&enc, build_encoding_txt(songs)) {
                return report.fail("write encoding.txt", e.to_string());
            }
        }
        report.ok_step(
            "write encoding.txt",
            format!("{} folder(s)", songs_by_folder.len()),
        );
    }

    // Tracks whether any real compile work happened this run (a song or override
    // was (re)rendered/compiled, or an events file was recompiled). Drives the
    // per-variant "nothing changed → skip stage+pack" short-circuit below.
    let mut compiled_any = false;

    // 1+2. Audio pipeline (songs + loose-file overrides): render every pending
    // clip with ffmpeg IN PARALLEL, then compile them all with a few batched
    // resourcecompiler invocations — process startup dominates per-file audio
    // compiles, so batching is the big win. Every expected output is verified;
    // stragglers are retried one-by-one so a bad clip gets a precise error.
    struct AudioJob {
        label: String,
        /// Step-name suffix: "" for songs, " (override)" for loose overrides.
        kind: &'static str,
        source: String,
        trim_start: f64,
        trim_end: f64,
        gain_db: f64,
        fade_in: f64,
        fade_out: f64,
        layers: Vec<crate::audio::Layer>,
        spec: crate::audio::RenderSpec,
        wav: PathBuf,
        compiled: PathBuf,
    }
    let mut jobs: Vec<AudioJob> = Vec::new();
    for ev in &cfg.events {
        for song in &ev.songs {
            // Skip-unchanged: if the song's params match its last successful
            // compile AND the compiled `.vsnd_c` is still on disk, reuse it
            // (avoids the expensive ffmpeg + resourcecompiler round-trip).
            let folder = folder_for(cfg, ev);
            let compiled = compiled_root.join(vsnd_c_relpath(folder, &song.sound_name));
            if is_up_to_date(song, cfg.skip_compile, compiled.exists()) {
                report.ok_step(format!("up to date: {}", song.sound_name), "unchanged - skipped");
                continue;
            }
            jobs.push(AudioJob {
                label: song.sound_name.clone(),
                kind: "",
                source: song.source_audio.clone(),
                trim_start: song.trim_start,
                trim_end: song.trim_end,
                gain_db: song.gain_db,
                fade_in: song.fade_in,
                fade_out: song.fade_out,
                layers: song.layers.clone(),
                spec: song.spec.clone(),
                wav: content_root
                    .join(folder.trim_matches('/'))
                    .join(format!("{}.wav", song.sound_name)),
                compiled,
            });
        }
    }

    // Loose-file sound overrides join the same pipeline: rendered at the game's
    // OWN path (their compiled .vsnd_c shadows the vanilla file — no
    // soundevents), with a per-folder encoding.txt (mp3 + loop) written first.
    if !cfg.sound_overrides.is_empty() {
        use std::collections::BTreeMap;
        // Group by folder so each folder gets one encoding.txt covering its files.
        let mut by_folder: BTreeMap<String, Vec<&SoundOverrideCompile>> = BTreeMap::new();
        for ov in &cfg.sound_overrides {
            by_folder.entry(ov.folder_stem().0).or_default().push(ov);
        }
        if cfg.write_encoding_txt {
            for (folder, ovs) in &by_folder {
                let enc = content_root.join(folder.trim_matches('/')).join("encoding.txt");
                if let Some(parent) = enc.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                if let Err(e) = std::fs::write(&enc, build_override_encoding_txt(ovs)) {
                    return report.fail("write encoding.txt (overrides)", e.to_string());
                }
            }
        }
        for ov in &cfg.sound_overrides {
            let (folder, stem) = ov.folder_stem();
            let compiled = compiled_root.join(ov.vsnd_c_rel());
            if ov.up_to_date(cfg.skip_compile, compiled.exists()) {
                report.ok_step(format!("up to date: {stem}"), "unchanged - skipped");
                continue;
            }
            // Unchanged render that only moved (merge slot -> direct replace):
            // copy the previous compile to the stock path instead of
            // re-rendering, so the original source audio is never needed.
            if ov.can_reuse_prev(cfg.skip_compile, compiled.exists()) {
                let prev = compiled_root.join(ov.reuse_from.as_deref().unwrap_or_default());
                if prev.is_file() {
                    let copied = compiled
                        .parent()
                        .is_some_and(|d| std::fs::create_dir_all(d).is_ok())
                        && std::fs::copy(&prev, &compiled).is_ok();
                    if copied {
                        compiled_any = true;
                        report.ok_step(
                            format!("reuse compile: {stem}"),
                            "unchanged - previous render adopted at the stock path",
                        );
                        continue;
                    }
                }
            }
            jobs.push(AudioJob {
                label: stem.clone(),
                kind: " (override)",
                source: ov.source_audio.clone(),
                trim_start: ov.trim_start,
                trim_end: ov.trim_end,
                gain_db: ov.gain_db,
                fade_in: ov.fade_in,
                fade_out: ov.fade_out,
                layers: ov.layers.clone(),
                spec: ov.spec.clone(),
                wav: content_root
                    .join(folder.trim_matches('/'))
                    .join(format!("{stem}.wav")),
                compiled,
            });
        }
    }

    if !jobs.is_empty() {
        for j in &jobs {
            if let Some(parent) = j.wav.parent() {
                if let Err(e) = std::fs::create_dir_all(parent) {
                    return report.fail("prepare content dir", e.to_string());
                }
            }
        }

        // Parallel ffmpeg renders: a small worker pool over the job list.
        // Workers stream their step to the live feed directly; the report
        // records the same steps (quietly) after the join, in job order.
        let workers = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4)
            .clamp(1, 4)
            .min(jobs.len());
        let next = std::sync::atomic::AtomicUsize::new(0);
        let results: Vec<std::sync::Mutex<Option<Result<(), String>>>> =
            jobs.iter().map(|_| std::sync::Mutex::new(None)).collect();
        let live = report.progress.clone();
        std::thread::scope(|scope| {
            for _ in 0..workers {
                scope.spawn(|| loop {
                    let i = next.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    if i >= jobs.len() {
                        break;
                    }
                    let j = &jobs[i];
                    let r = crate::audio::render_spec_to(
                        ffmpeg,
                        &j.source,
                        j.trim_start,
                        j.trim_end,
                        j.gain_db,
                        j.fade_in,
                        j.fade_out,
                        &j.layers,
                        &j.spec,
                        &j.wav.to_string_lossy(),
                    );
                    if let Some(tx) = &live {
                        let _ = tx.send(StepResult {
                            name: format!("ffmpeg{}: {}", j.kind, j.label),
                            ok: r.is_ok(),
                            detail: match &r {
                                Ok(()) => j.wav.to_string_lossy().into_owned(),
                                Err(e) => e.clone(),
                            },
                            pct: None,
                        });
                    }
                    *results[i].lock().unwrap() = Some(r);
                });
            }
        });
        let mut failed_jobs: std::collections::HashSet<usize> = Default::default();
        for (i, j) in jobs.iter().enumerate() {
            let r = results[i]
                .lock()
                .unwrap()
                .take()
                .unwrap_or_else(|| Err("render did not run".into()));
            match r {
                // Recorded directly (not via ok_step) — the worker already
                // emitted this step to the live feed.
                Ok(()) => {
                    let pct = report.next_pct();
                    report.steps.push(StepResult {
                        name: format!("ffmpeg{}: {}", j.kind, j.label),
                        ok: true,
                        detail: j.wav.to_string_lossy().into_owned(),
                        pct,
                    })
                }
                // One bad source file shouldn't sink the build — note it,
                // skip its compile, and keep going.
                Err(e) => {
                    report.ok = false;
                    let pct = report.next_pct();
                    report.steps.push(StepResult {
                        name: format!("ffmpeg{}: {}", j.kind, j.label),
                        ok: false,
                        detail: e,
                        pct,
                    });
                    failed_jobs.insert(i);
                }
            }
        }
        let live_jobs: Vec<&AudioJob> = jobs
            .iter()
            .enumerate()
            .filter(|(i, _)| !failed_jobs.contains(i))
            .map(|(_, j)| j)
            .collect();

        if cfg.skip_compile {
            for j in &live_jobs {
                report.ok_step(format!("compile (skipped): {}", j.label), "skipCompile");
            }
        } else {
            // Freshness check: the wav was JUST rendered, so a compiled output
            // older than it is stale (e.g. left over from an earlier run).
            let fresh = |j: &AudioJob| -> bool {
                let (Ok(cm), Ok(wm)) = (
                    std::fs::metadata(&j.compiled).and_then(|m| m.modified()),
                    std::fs::metadata(&j.wav).and_then(|m| m.modified()),
                ) else {
                    return false;
                };
                cm >= wm
            };
            for chunk in live_jobs.chunks(48) {
                let inputs: Vec<String> =
                    chunk.iter().map(|j| j.wav.to_string_lossy().into_owned()).collect();
                match run_resource_compiler_multi(cfg, &inputs) {
                    Ok(detail) => {
                        compiled_any = true;
                        report.ok_step(format!("compile audio ×{}", chunk.len()), detail);
                    }
                    Err(e) => {
                        report.ok_step(
                            "compile audio (batch)",
                            format!("batch failed - retrying per file: {e}"),
                        );
                    }
                }
                for j in chunk {
                    if fresh(j) {
                        continue;
                    }
                    match run_resource_compiler(cfg, &j.wav.to_string_lossy()) {
                        Ok(detail) => {
                            compiled_any = true;
                            report.ok_step(format!("compile{}: {}", j.kind, j.label), detail);
                        }
                        Err(e) => {
                            report.soft_fail(format!("compile{}: {}", j.kind, j.label), e);
                            continue;
                        }
                    }
                    if !fresh(j) {
                        report.soft_fail(
                            format!("compile{}: {}", j.kind, j.label),
                            "resourcecompiler reported success but produced no output",
                        );
                    }
                }
            }
        }
    }

    // VFX recolor overrides: decompile + recolor + recompile once (staged into
    // every variant, like icons).
    let effects_dirty = compile_effect_overrides(cfg, content_root, compiled_root, report)?;

    // Poster art replacements: decompile atlas materials, composite user art,
    // recompile once (staged into every variant, like icons).
    let (poster_outputs, posters_dirty) = compile_posters(cfg, content_root, compiled_root, report)?;

    // Animated paintings: frames -> grid texture + exact flipbook material +
    // host quad (Dynamic Paintings technique by goldenboy44, with permission).
    let (dynpaint_outputs, dynpaint_dirty) =
        crate::dynpaint::compile_dynpaints(cfg, content_root, compiled_root, report);

    // Hero skin textures: decompile hero materials, swap/hue-rotate the color
    // map, recompile once (staged into every variant, like posters).
    let (herotex_outputs, herotex_dirty) =
        compile_hero_textures(cfg, content_root, compiled_root, report)?;
    let (modtex_outputs, modtex_dirty) =
        compile_mod_textures(cfg, content_root, compiled_root, report)?;

    // Gameplay config edits: rewrite abilities.vdata once (staged into every
    // variant). Custom Server tab.
    let vdata_dirty = compile_vdata_overrides(cfg, content_root, compiled_root, report)?;

    // Global match-wide edits: rewrite generic_data.vdata once. Custom Server.
    let global_dirty = compile_global_overrides(cfg, content_root, compiled_root, report)?;

    // World entities (minions/boxes/powerups): rewrite npc_units/misc once.
    let (world_outputs, world_dirty) = compile_world_overrides(cfg, content_root, compiled_root, report)?;

    // Custom icon overrides: scale + compile once (staged into every variant).
    let (icon_outputs, icons_dirty) = compile_icon_mods(cfg, content_root, compiled_root, report)?;

    // UI Master: edited panorama files compile once. Runs BEFORE digimod so
    // a digimod build's base_hud (with the digi hooks) wins on collision.
    let (ui_outputs, ui_dirty) = compile_ui_overrides(cfg, content_root, compiled_root, report)?;

    // Jumpscares/Deaths HUD mod: generate + compile once (staged everywhere).
    let (digimod_outputs, digimod_dirty) =
        crate::digimod::compile_digimod(cfg, content_root, compiled_root, report)?;

    // "Did any override subsystem actually produce new output this run?" —
    // when everything hit its up-to-date skip, the per-variant stage/pack can
    // skip too (the build stamp guards config changes like removals/toggles).
    let overrides_dirty = effects_dirty
        || posters_dirty
        || dynpaint_dirty
        || herotex_dirty
        || modtex_dirty
        || vdata_dirty
        || global_dirty
        || world_dirty
        || icons_dirty
        || ui_dirty
        || digimod_dirty;

    // Group our slots by their events file.
    use std::collections::{BTreeMap, BTreeSet};
    let mut by_file: BTreeMap<&str, Vec<&EventCompile>> = BTreeMap::new();
    for ev in &cfg.events {
        by_file.entry(ev.events_relpath.as_str()).or_default().push(ev);
    }
    let output_dir = Path::new(&cfg.output_dir);
    let helper_opt = cfg.vpk_helper_path.as_deref().filter(|h| !h.is_empty());

    // 3. Read imported mods' soundevents (decompiled) once, keyed by relpath.
    //    Each text carries its pack source so per-pack excludes can be applied.
    let mut imported_texts: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    if !cfg.imported_mods.is_empty() {
        let helper = match helper_opt {
            Some(h) => h,
            None => return report.fail("import mods", "vpkHelperPath not set"),
        };
        let tmp_dir = std::env::temp_dir().join("deadlock-intro-tool").join("import");
        let _ = std::fs::create_dir_all(&tmp_dir);
        for (mi, mod_vpk) in cfg.imported_mods.iter().enumerate() {
            let files = vpk::list(helper, mod_vpk, Some("soundevents/")).unwrap_or_default();
            let src_dir = Path::new(mod_vpk);
            let cached = src_dir.is_dir();
            for f in files.iter() {
                // ONLY true top-level soundevents files. The listing is a
                // substring match, so a pack's working copies (NEWSoundevents/,
                // MERGEDSoundevents/, backups) would otherwise be merged,
                // compiled and STAGED — junk folders in the output vpk.
                let lower = f.to_lowercase();
                if !lower.starts_with("soundevents/") || junk_soundevents_path(&lower) {
                    continue;
                }
                let relpath = f.trim_end_matches("_c").to_string();
                if f.ends_with(".vsndevts") {
                    // Cached packs store soundevents as decompiled text — read
                    // direct. Old raw packs bundle text sources too — extract.
                    if cached {
                        if let Ok(text) = std::fs::read_to_string(src_dir.join(f.as_str())) {
                            imported_texts.entry(relpath).or_default().push((mod_vpk.clone(), text));
                        }
                    } else {
                        let tmp = tmp_dir.join(format!("m{mi}_{}", f.replace('/', "_")));
                        if vpk::extract(helper, mod_vpk, f, &tmp.to_string_lossy()).is_ok() {
                            if let Ok(text) = std::fs::read_to_string(&tmp) {
                                imported_texts.entry(relpath).or_default().push((mod_vpk.clone(), text));
                            }
                        }
                    }
                    continue;
                }
                if !f.ends_with(".vsndevts_c") {
                    continue;
                }
                if files.iter().any(|t| t.as_str() == relpath) {
                    continue; // the text twin covers it
                }
                let tmp = tmp_dir.join(format!("m{mi}_{}", f.replace('/', "_")));
                if vpk::decompile_from_vpk(helper, mod_vpk, f, &tmp.to_string_lossy()).is_ok() {
                    if let Ok(text) = std::fs::read_to_string(&tmp) {
                        imported_texts.entry(relpath).or_default().push((mod_vpk.clone(), text));
                    }
                }
            }
        }
        report.ok_step("read imported mods", format!("{} mod(s)", cfg.imported_mods.len()));
    }

    // Built hero models from before a game update keep that build's camera /
    // aim attachments (2026-10-16 rewrote every hero's pivots): say so,
    // once per model, so the user rebuilds instead of shipping a wrong camera.
    // The model still ships - the rest of it is fine.
    if let (Some(helper), Some(pak)) = (
        cfg.vpk_helper_path.as_deref().filter(|h| !h.is_empty()),
        cfg.pak_path.as_deref().filter(|p| !p.is_empty()),
    ) {
        for ov in &cfg.model_overrides {
            let artifact = Path::new(&ov.artifact);
            if !artifact.is_file() || !ov.target_rel.starts_with("models/heroes") {
                continue;
            }
            match crate::models::outdated_attachments(helper, pak, &ov.target_rel, artifact) {
                Ok(changed) if !changed.is_empty() => report.soft_fail(
                    format!("model outdated: {}", ov.label),
                    format!(
                        "built for an older game version - the game moved {} since. Its camera will sit wrong in game: Rebuild it in Model Replacement",
                        changed.join(", ")
                    ),
                ),
                Ok(_) => {}
                Err(e) => report.ok_step(
                    format!("model check: {}", ov.label),
                    format!("could not compare with the game's model ({e})"),
                ),
            }
        }
    }

    // 4. Produce variants in their own folders under output_dir:
    //    - "mine"     = your tracks only (a clean backup of just your mod)
    //    - "combined" = yours + the imported mods (only when mods are imported)
    struct Variant {
        name: &'static str,
        with_imported: bool,
    }
    let mut variants = vec![Variant { name: "mine", with_imported: false }];
    if !cfg.imported_mods.is_empty() {
        variants.push(Variant { name: "combined", with_imported: true });
    }


    for v in &variants {
        let stage = output_dir.join(v.name).join("_staging");
        // (vpk-internal rel, absolute source to stage from) - the source is a
        // per-variant sidecar `_c`, not the shared compiled-tree file.
        let mut events_c_rels: Vec<(String, PathBuf)> = Vec::new();
        // Set once any events file for this variant is actually (re)written +
        // compiled this run (i.e. Opt A below did NOT skip it). Combined with the
        // run-level `compiled_any`, this drives the whole-variant skip.
        let mut events_dirty = false;

        let mut relpaths: BTreeSet<String> = by_file.keys().map(|s| s.to_string()).collect();
        if v.with_imported {
            for k in imported_texts.keys() {
                relpaths.insert(k.clone());
            }
        }

        'relpaths: for relpath in &relpaths {
            let rel = relpath.trim_matches('/');
            let vanilla = Path::new(&cfg.vanilla_root).join(rel);
            let mod_texts = if v.with_imported { imported_texts.get(rel) } else { None };

            // If the vanilla base is missing this events file (e.g. a soundevents
            // file referenced by a slot but not pulled by an earlier refresh),
            // decompile it straight from the live pak so compile self-heals.
            // Same when the copy PREDATES the game pak: a patch rewrites these
            // shared files (2026-09-29 renamed whole hero kits and added
            // events), and merging into the old copy ships a file that lacks
            // every event the patch added - those play NOTHING in game. The
            // merge base must always be the live game's file.
            let stale = cfg
                .pak_path
                .as_deref()
                .filter(|p| !p.is_empty())
                .map(|pak| vanilla.exists() && older_than(&vanilla, Path::new(pak)))
                .unwrap_or(false);
            if !vanilla.exists() || stale {
                if let (Some(helper), Some(pak)) =
                    (helper_opt, cfg.pak_path.as_deref().filter(|p| !p.is_empty()))
                {
                    if let Some(parent) = vanilla.parent() {
                        let _ = std::fs::create_dir_all(parent);
                    }
                    let internal = format!("{rel}_c");
                    match vpk::decompile_from_vpk(helper, pak, &internal, &vanilla.to_string_lossy())
                    {
                        Ok(_) => report.ok_step(
                            format!("[{}] fetch vanilla {rel}", v.name),
                            if stale {
                                "refreshed from the game pak (the game updated since this copy)".to_string()
                            } else {
                                "from game pak".to_string()
                            },
                        ),
                        // A pack-only NEW file legitimately isn't in the pak;
                        // only a slot-referenced file failing to fetch is a
                        // problem (the pack-snapshot fallback below would
                        // wholesale-replace a shared game file).
                        Err(e) => {
                            if by_file.contains_key(rel) {
                                report.soft_fail(format!("[{}] fetch vanilla {rel}", v.name), e);
                            }
                        }
                    }
                }
            }

            let (mut text, additions): (String, &[(String, String)]) = if vanilla.exists() {
                match std::fs::read_to_string(&vanilla) {
                    Ok(t) => (t, mod_texts.map(|v| v.as_slice()).unwrap_or(&[])),
                    Err(e) => {
                        report.soft_fail(format!("read {rel}"), e.to_string());
                        continue 'relpaths;
                    }
                }
            } else if let Some(mt) = mod_texts {
                (mt[0].1.clone(), &mt[1..])
            } else {
                report.soft_fail(format!("read {rel}"), "no vanilla base or imported source");
                continue 'relpaths;
            };

            let mut added = 0;
            let mut union_skipped: Vec<String> = Vec::new();
            for (src, mt) in additions {
                // Refs the user excluded for this pack must not enter the
                // merged events - their files are removed from the stage, so
                // a merged entry would point at a missing sound in-game.
                let excl: std::collections::HashSet<String> = cfg
                    .imported_mod_excludes
                    .get(src)
                    .map(|v| v.iter().map(|e| e.trim_end_matches("_c").to_string()).collect())
                    .unwrap_or_default();
                match kv3_core::list_arrays(mt) {
                    Ok(arrays) => {
                        for a in arrays {
                            let entries: Vec<String> =
                                a.entries.iter().filter(|e| !excl.contains(*e)).cloned().collect();
                            if entries.is_empty() {
                                continue;
                            }
                            match kv3_core::add_entries(&text, &a.event_name, &a.array_key, &entries)
                            {
                                Ok(t) => {
                                    text = t;
                                    added += 1;
                                }
                                // The pack ADDED this event (it's not in the
                                // vanilla base) - copy its whole block so it
                                // doesn't silently vanish from the combined mod.
                                Err(kv3_core::Kv3Error::EventNotFound(_)) => {
                                    match kv3_core::copy_event(&text, mt, &a.event_name) {
                                        Ok(t) => {
                                            text = t;
                                            added += 1;
                                        }
                                        Err(e) => union_skipped.push(format!("{}: {e}", a.event_name)),
                                    }
                                }
                                Err(e) => union_skipped.push(format!("{}: {e}", a.event_name)),
                            }
                            // A pack's longer vsnd_duration must survive the
                            // union or its track is cut off at vanilla length.
                            if let (Ok(Some(theirs)), Ok(Some(base))) = (
                                kv3_core::read_duration(mt, &a.event_name),
                                kv3_core::read_duration(&text, &a.event_name),
                            ) {
                                if theirs > base {
                                    if let Ok(t) = kv3_core::set_duration(&text, &a.event_name, theirs)
                                    {
                                        text = t;
                                    }
                                }
                            }
                        }
                    }
                    Err(e) => union_skipped.push(format!("parse: {e}")),
                }
            }
            if v.with_imported && !additions.is_empty() {
                let detail = if union_skipped.is_empty() {
                    format!("{added} array(s)")
                } else {
                    union_skipped.truncate(3);
                    format!(
                        "{added} array(s), some skipped: {}",
                        union_skipped.join(", ")
                    )
                };
                report.ok_step(format!("[{}] combine {rel}", v.name), detail);
            }

            if let Some(slots) = by_file.get(rel) {
                let mut applied = 0;
                let mut skipped: Vec<String> = Vec::new();
                for ev in slots {
                    if let Some(seconds) = ev.extend_duration_to {
                        match extend_event_duration(&text, &ev.event_name, seconds) {
                            Ok(t) => {
                                text = t;
                                applied += 1;
                            }
                            Err(_) => skipped.push(ev.event_name.clone()),
                        }
                        continue;
                    }
                    let current = kv3_core::read_event_array(&text, &ev.event_name, &ev.array_key)
                        .ok()
                        .and_then(|x| x.vsnd_duration);
                    let merge = event_merge(ev, folder_for(cfg, ev), current);
                    match kv3_core::apply_merge(&text, &merge) {
                        Ok(t) => {
                            text = t;
                            applied += 1;
                            // Attribute overrides ride the same slot: splice
                            // them right after the array merge so the stamp
                            // fingerprint below sees the final text (a changed
                            // attribute re-compiles the file for free).
                            if !ev.attributes.is_empty() {
                                let edits: Vec<kv3_core::ScalarEdit> = ev
                                    .attributes
                                    .iter()
                                    .filter_map(|a| {
                                        render_kv3_scalar(&a.value).map(|value| {
                                            kv3_core::ScalarEdit { key: a.key.clone(), value }
                                        })
                                    })
                                    .collect();
                                match kv3_core::apply_scalars(&text, &ev.event_name, &edits) {
                                    Ok(t) => text = t,
                                    Err(e) => report.soft_fail(
                                        format!("[{}] attributes {}", v.name, ev.event_name),
                                        e.to_string(),
                                    ),
                                }
                            }
                        }
                        // The game drifts between patches — an event/array we own may
                        // have been removed or renamed. We can't merge into what's
                        // gone, so skip that slot with a note instead of aborting the
                        // whole compile (MERGE, NEVER REPLACE).
                        Err(kv3_core::Kv3Error::EventNotFound(_))
                        | Err(kv3_core::Kv3Error::ArrayNotFound(_)) => {
                            let label = if ev.array_key == "vsnd_files" {
                                ev.event_name.clone()
                            } else {
                                format!("{}.{}", ev.event_name, ev.array_key)
                            };
                            skipped.push(label);
                        }
                        Err(e) => {
                            report.soft_fail(format!("[{}] merge {rel}", v.name), e.to_string());
                            continue 'relpaths;
                        }
                    }
                }
                let detail = if skipped.is_empty() {
                    format!("{applied} slot(s)")
                } else {
                    format!(
                        "{applied} slot(s); skipped {} not in game: {}",
                        skipped.len(),
                        skipped.join(", ")
                    )
                };
                report.ok_step(format!("[{}] merge {rel}", v.name), detail);
            }

            let events_dest = content_root.join(rel);
            let events_c_abs = compiled_root.join(events_c_relpath(rel));
            // Success stamp: fingerprint of the text the last SUCCESSFUL compile
            // ran on. The text is written to the content tree before the
            // compiler runs, so text-equality alone can't prove the existing
            // `.vsndevts_c` is current — a failed run leaves the new text with
            // the old `_c`. The stamp is only written after the compiler
            // succeeds, closing that gap.
            //
            // Both stamp and compiled output are PER-VARIANT: mine and combined
            // share the content path, so a shared stamp/output made the two
            // variants ping-pong (every compile rewrote + recompiled + .bak'd
            // both), and staging the shared `_c` after a skip could ship the
            // OTHER variant's events. Each variant keeps its own `_c` sidecar
            // and stages from that.
            let events_stamp = events_dest.with_extension(format!("vsndevts.eimstamp_{}", v.name));
            let events_c_sidecar =
                events_c_abs.with_extension(format!("vsndevts_c_{}", v.name));
            // Opt A: if the freshly-merged text is byte-identical to what this
            // variant's last successful compile ran on AND its sidecar `_c`
            // still exists, the resourcecompiler pass would just reproduce the
            // same output — skip its multi-second cold start.
            let unchanged = !cfg.skip_compile
                && events_c_sidecar.exists()
                && stamp_matches(&events_stamp, &fingerprint(&text));
            if unchanged {
                report.ok_step(format!("[{}] up to date {rel}", v.name), "unchanged - skipped");
                events_c_rels.push((events_c_relpath(rel), events_c_sidecar.clone()));
                continue;
            }
            if let Some(parent) = events_dest.parent() {
                if let Err(e) = std::fs::create_dir_all(parent) {
                    report.soft_fail("prepare events dir", e.to_string());
                    continue 'relpaths;
                }
            }
            // Back up only a file we're actually about to change - the two
            // variants rewrite this path every run, and identical-content
            // backups grew .bak/ without bound.
            let on_disk = std::fs::read_to_string(&events_dest).ok();
            if events_dest.exists() && on_disk.as_deref() != Some(text.as_str()) {
                if let Some(parent) = events_dest.parent() {
                    let bak_dir = parent.join(".bak");
                    let _ = std::fs::create_dir_all(&bak_dir);
                    let stem = events_dest
                        .file_name()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_else(|| "events".into());
                    let bak = bak_dir.join(format!("{stem}.{}.bak", timestamp()));
                    let _ = std::fs::copy(&events_dest, &bak);
                }
            }
            if on_disk.as_deref() != Some(text.as_str()) {
                if let Err(e) = std::fs::write(&events_dest, &text) {
                    report.soft_fail(format!("write {rel}"), e.to_string());
                    continue 'relpaths;
                }
            }
            if !cfg.skip_compile {
                // A stale stamp must never survive into a failed run: clear it
                // before compiling, write it back only on success.
                let _ = std::fs::remove_file(&events_stamp);
                match run_resource_compiler(cfg, &events_dest.to_string_lossy()) {
                    Ok(detail) => {
                        events_dirty = true;
                        match std::fs::copy(&events_c_abs, &events_c_sidecar) {
                            Ok(_) => {
                                let _ = std::fs::write(&events_stamp, fingerprint(&text));
                            }
                            Err(e) => {
                                report.soft_fail(
                                    format!("[{}] cache compiled {rel}", v.name),
                                    e.to_string(),
                                );
                                continue 'relpaths;
                            }
                        }
                        report.ok_step(format!("[{}] compile {rel}", v.name), detail);
                    }
                    Err(e) => {
                        report.soft_fail(format!("[{}] compile {rel}", v.name), e);
                        continue 'relpaths;
                    }
                }
                events_c_rels.push((events_c_relpath(rel), events_c_sidecar));
            } else {
                events_dirty = true;
                events_c_rels.push((events_c_relpath(rel), events_c_abs.clone()));
            }
        }

        // Whole-variant skip: if nothing was (re)compiled this run, every
        // events file was unchanged, AND the existing output was built from
        // this exact config (the build stamp matches), the output already
        // reflects the current project — skip the wipe → stage → pack entirely
        // (the slow part). The stamp fingerprints the whole config + variant,
        // so changes that never dirty an events file — a removed override, a
        // dropped events file, toggles, changed imports — still rebuild.
        // STAGE_FORMAT bumps when the staging semantics themselves change, so
        // an app update rebuilds outputs even though the config didn't move
        // (v2 = imports stage every pack dir, not a whitelist).
        const STAGE_FORMAT: &str = "v2";
        // Pack paths alone can't detect an updated pack (re-download to the
        // same path, in-place cache refresh) - fold each pack's identity in.
        let packs_ident: String = cfg
            .imported_mods
            .iter()
            .map(|m| {
                let p = Path::new(m);
                // A cache dir's marker files are rewritten on every refresh;
                // a raw vpk carries its own len+mtime. A LIVE folder (user
                // import, no marker) has neither - fingerprint its whole tree
                // so edits anywhere inside dirty the stamp.
                if p.is_dir() && !p.join(".eim_cache_v").exists() {
                    return format!("{m}|live|{};", live_dir_ident(p));
                }
                let probe = if p.is_dir() { p.join(".eim_cache_v") } else { p.to_path_buf() };
                let meta = std::fs::metadata(&probe).ok();
                format!(
                    "{m}|{}|{};",
                    meta.as_ref().map(|x| x.len()).unwrap_or(0),
                    meta.and_then(|x| x.modified().ok())
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|d| d.as_secs())
                        .unwrap_or(0)
                )
            })
            .collect();
        // Model artifacts (and their custom-material files) are rebuilt IN
        // PLACE (same cache paths) by the Model Replacement tab, so the config
        // alone can't see a rebuild - fold each file's len+mtime into the stamp.
        let file_ident = |path: &str| {
            let meta = std::fs::metadata(path).ok();
            format!(
                "{}|{}|{};",
                path,
                meta.as_ref().map(|x| x.len()).unwrap_or(0),
                meta.and_then(|x| x.modified().ok())
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_secs())
                    .unwrap_or(0)
            )
        };
        let models_ident: String = cfg
            .model_overrides
            .iter()
            .flat_map(|m| {
                std::iter::once(file_ident(&m.artifact))
                    .chain(m.materials.iter().map(|f| file_ident(&f.artifact)))
            })
            .collect();
        let build_stamp = fingerprint(&format!(
            "{STAGE_FORMAT}|{cfg:?}|imported:{}|packs:{packs_ident}|models:{models_ident}",
            v.with_imported
        ));
        let stamp_file = output_dir.join(v.name).join(".eim_buildstamp");
        let out_artifact = if cfg.output_mode == "vpk" {
            output_dir.join(v.name).join(&cfg.vpk_name)
        } else {
            stage.clone()
        };
        // `report.ok` guards the case where a subsystem soft-failed: its steps
        // are red but nothing got dirtied, and skipping would hide the problem
        // behind a stale artifact.
        if !compiled_any
            && !events_dirty
            && !overrides_dirty
            && report.ok
            && out_artifact.exists()
            && stamp_matches(&stamp_file, &build_stamp)
        {
            report.ok_step(format!("[{}] up to date", v.name), "nothing changed - skipped");
            continue;
        }
        // Building (or rebuilding) below: drop the old stamp now so a failed
        // run can't leave a stamp claiming the partial output is current.
        let _ = std::fs::remove_file(&stamp_file);

        // (Re)build: reset staging fresh, then extract imported assets + stage.
        let _ = std::fs::remove_dir_all(&stage);
        if let Err(e) = std::fs::create_dir_all(&stage) {
            return report.fail("prepare staging", e.to_string());
        }
        let mut staged = 0;

        // Imported assets go only into the combined variant. Full vpk merge:
        // stage EVERY top-level tree the pack actually contains — a mod can
        // reference its own custom dirs (e.g. particles pointing at an
        // enderpearl/ folder), so the old fixed whitelist silently dropped
        // those and broke the mod. Held back: soundevents trees (merged via
        // array-union above — clobbering the live shared events files would
        // revert other mods + the current patch; working copies like
        // MYSoundevents/NEWSoundevents match the same filter) and obvious
        // backup junk.
        if v.with_imported {
            if let Some(helper) = helper_opt {
                for mod_vpk in &cfg.imported_mods {
                    let mut copied = 0usize;
                    let mut errs: Vec<String> = Vec::new();
                    let (asset_dirs, dirs_listed) = import_asset_dirs_listed(helper, mod_vpk);
                    let src_path = Path::new(mod_vpk);
                    if src_path.is_file() {
                        // Raw .vpk: unpack ONCE into a persistent cache keyed by
                        // the file's identity, then stage with plain copies —
                        // big packs stop paying the vpk-unpack cost every build.
                        // "v2" invalidates caches from the whitelist era (they
                        // lack the pack's custom dirs). The dir list rides the
                        // identity so a differently-shaped listing refills.
                        let meta = std::fs::metadata(src_path).ok();
                        let ident = format!(
                            "v2|{mod_vpk}|{}|{}|{}",
                            meta.as_ref().map(|m| m.len()).unwrap_or(0),
                            meta.and_then(|m| m.modified().ok())
                                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                                .map(|d| d.as_secs())
                                .unwrap_or(0),
                            asset_dirs.join(",")
                        );
                        let cache = output_dir.join(".modcache").join(fingerprint(&ident));
                        let ready = cache.join(".eim_complete");
                        if !ready.exists() {
                            let _ = std::fs::remove_dir_all(&cache);
                            let _ = std::fs::create_dir_all(&cache);
                            let mut ok = true;
                            for dir in &asset_dirs {
                                if let Err(e) = vpk::extract_all(
                                    helper,
                                    mod_vpk,
                                    &cache.to_string_lossy(),
                                    Some(dir),
                                ) {
                                    errs.push(format!("{dir}: {e}"));
                                    ok = false;
                                }
                            }
                            // A whitelist-fallback extraction (listing failed)
                            // must stay unstamped: it may lack the pack's
                            // custom dirs, and the marker would make that
                            // permanent until the vpk's identity changes.
                            if ok && dirs_listed {
                                let _ = std::fs::write(&ready, "1");
                            }
                        }
                        match copy_tree(&cache, &stage) {
                            Ok(n) => copied += n.saturating_sub(1), // minus the marker
                            Err(e) => errs.push(format!("stage from cache: {e}")),
                        }
                        let _ = std::fs::remove_file(stage.join(".eim_complete"));
                    } else {
                        // Cached-pack dirs are already extracted — prefix copies.
                        for dir in &asset_dirs {
                            match vpk::extract_all(helper, mod_vpk, &stage.to_string_lossy(), Some(dir)) {
                                Ok(detail) => {
                                    if let Some(n) =
                                        detail.split_whitespace().find_map(|w| w.parse::<usize>().ok())
                                    {
                                        copied += n;
                                    }
                                }
                                Err(e) => errs.push(format!("{dir}: {e}")),
                            }
                        }
                    }
                    let name = Path::new(mod_vpk)
                        .file_name()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_else(|| mod_vpk.clone());
                    if errs.is_empty() {
                        report.ok_step(
                            format!("[{}] merge assets: {name}", v.name),
                            format!("{copied} file(s)"),
                        );
                    } else {
                        report.soft_fail(
                            format!("[{}] merge assets: {name}", v.name),
                            errs.join(" | "),
                        );
                    }
                }
                // Drop the files the user deselected in this pack's import
                // review (they were just extracted wholesale above).
                let mut excluded = 0;
                for mod_vpk in &cfg.imported_mods {
                    if let Some(excludes) = cfg.imported_mod_excludes.get(mod_vpk) {
                        for rel in excludes {
                            if std::fs::remove_file(stage.join(rel)).is_ok() {
                                excluded += 1;
                            }
                        }
                    }
                }
                if excluded > 0 {
                    report.ok_step(
                        format!("[{}] exclude deselected", v.name),
                        format!("{excluded} file(s) dropped"),
                    );
                }
            }
        }

        // Stage our song .vsnd_c + each events .vsndevts_c into this variant.
        for ev in &cfg.events {
            for song in &ev.songs {
                let rel = vsnd_c_relpath(folder_for(cfg, ev), &song.sound_name);
                let src = compiled_root.join(&rel);
                if cfg.skip_compile && !src.exists() {
                    continue;
                }
                match copy_into(&src, &stage, &rel) {
                    Ok(_) => staged += 1,
                    Err(e) => report.soft_fail(format!("stage: {rel}"), e.to_string()),
                }
            }
            // Adopted entries: extract their compiled .vsnd_c from the source mod.
            for a in &ev.adopted {
                if ev.excluded.contains(&a.reference) {
                    continue;
                }
                let internal = a
                    .reference
                    .strip_suffix(".vsnd")
                    .map(|s| format!("{s}.vsnd_c"))
                    .unwrap_or_else(|| a.reference.clone());
                let dest = stage.join(&internal);
                if let Some(helper) = helper_opt {
                    match vpk::extract(helper, &a.source_vpk, &internal, &dest.to_string_lossy()) {
                        Ok(_) => staged += 1,
                        // soft_fail, not a green step: the merged events file
                        // references this sound, so shipping without it means
                        // a dead array entry in-game (and a green run would
                        // stamp the broken build "up to date").
                        Err(e) => {
                            report.soft_fail(format!("adopt {internal}"), e);
                        }
                    }
                }
            }
        }
        for (rel, src) in &events_c_rels {
            if src.exists() {
                match copy_into(src, &stage, rel) {
                    Ok(_) => staged += 1,
                    Err(e) => report.soft_fail(format!("stage: {rel}"), e.to_string()),
                }
            }
        }
        // Stage custom icon overrides (the compiled vtex_c staged at the game's
        // referenced `_psd.vtex_c` path).
        for (target, src) in &icon_outputs {
            if cfg.skip_compile && !src.exists() {
                continue;
            }
            match copy_into(src, &stage, target) {
                Ok(_) => staged += 1,
                Err(e) => report.soft_fail(format!("stage icon: {target}"), e.to_string()),
            }
        }
        // Stage loose-file sound overrides (compiled .vsnd_c at the game's path).
        for ov in &cfg.sound_overrides {
            let rel = ov.vsnd_c_rel();
            let src = compiled_root.join(&rel);
            if cfg.skip_compile && !src.exists() {
                continue;
            }
            match copy_into(&src, &stage, &rel) {
                Ok(_) => staged += 1,
                Err(e) => report.soft_fail(format!("stage override: {rel}"), e.to_string()),
            }
        }
        // Stage VFX recolor overrides (recompiled .vpcf_c at the game's path).
        for ov in &cfg.effect_overrides {
            let rel = ov.vpcf_c_rel();
            let src = compiled_root.join(&rel);
            if cfg.skip_compile && !src.exists() {
                continue;
            }
            match copy_into(&src, &stage, &rel) {
                Ok(_) => staged += 1,
                Err(e) => report.soft_fail(format!("stage effect: {rel}"), e.to_string()),
            }
        }
        // Stage UI Master's edited panorama files (before digimod so a
        // digimod base_hud overwrites a plain edit of the same file).
        for rel in &ui_outputs {
            let src = compiled_root.join(rel);
            if cfg.skip_compile && !src.exists() {
                continue;
            }
            match copy_into(&src, &stage, rel) {
                Ok(_) => staged += 1,
                Err(e) => report.soft_fail(format!("stage UI file: {rel}"), e.to_string()),
            }
        }
        // Stage the jumpscares/deaths mod outputs (panorama + sounds + webms).
        for rel in &digimod_outputs {
            let src = compiled_root.join(rel);
            if cfg.skip_compile && !src.exists() {
                continue;
            }
            match copy_into(&src, &stage, rel) {
                Ok(_) => staged += 1,
                Err(e) => report.soft_fail(format!("stage jumpscares: {rel}"), e.to_string()),
            }
        }
        // Stage poster overrides (recompiled .vmat_c + .vtex_c at the game's paths).
        for rel in &poster_outputs {
            let src = compiled_root.join(rel);
            if cfg.skip_compile && !src.exists() {
                continue;
            }
            match copy_into(&src, &stage, rel) {
                Ok(_) => staged += 1,
                Err(e) => report.soft_fail(format!("stage poster: {rel}"), e.to_string()),
            }
        }
        // Stage animated paintings (material + grid texture + quad + blackouts).
        for rel in &dynpaint_outputs {
            let src = compiled_root.join(rel);
            if cfg.skip_compile && !src.exists() {
                continue;
            }
            match copy_into(&src, &stage, rel) {
                Ok(_) => staged += 1,
                Err(e) => report.soft_fail(format!("stage animated: {rel}"), e.to_string()),
            }
        }
        // Stage hero skin textures (recompiled .vmat_c + .vtex_c at the game's paths).
        for rel in &herotex_outputs {
            let src = compiled_root.join(rel);
            if cfg.skip_compile && !src.exists() {
                continue;
            }
            match copy_into(&src, &stage, rel) {
                Ok(_) => staged += 1,
                Err(e) => report.soft_fail(format!("stage hero texture: {rel}"), e.to_string()),
            }
        }
        // Stage bundled-mod texture swaps: combined only (the mod itself only
        // rides there), copied AFTER the mod's extraction above so ours wins.
        if v.with_imported {
            for rel in &modtex_outputs {
                let src = compiled_root.join(rel);
                if cfg.skip_compile && !src.exists() {
                    continue;
                }
                match copy_into(&src, &stage, rel) {
                    Ok(_) => staged += 1,
                    Err(e) => report.soft_fail(format!("stage mod texture: {rel}"), e.to_string()),
                }
            }
        }
        // Stage custom hero models: pre-built artifacts (CS2 Workshop Tools)
        // copied to the vanilla model path. A missing artifact soft-fails so
        // the rest of the build survives (e.g. profile synced to a machine
        // that hasn't pulled the pack's files yet).
        for ov in &cfg.model_overrides {
            let src = Path::new(&ov.artifact);
            if !src.exists() {
                report.soft_fail(
                    format!("stage model: {}", ov.label),
                    format!("artifact missing: {} - rebuild it in Model Replacement", ov.artifact),
                );
                continue;
            }
            match copy_into(src, &stage, &ov.target_rel) {
                Ok(_) => {
                    staged += 1;
                    report.ok_step(
                        format!("[{}] stage model: {}", v.name, ov.label),
                        ov.target_rel.clone(),
                    );
                }
                Err(e) => report.soft_fail(format!("stage model: {}", ov.label), e.to_string()),
            }
            // The model's custom materials ride along at their own paths
            // (vmat_c at the VPK root named after the Blender materials, plus
            // the generated textures they reference).
            let mut mats = 0usize;
            for f in &ov.materials {
                let msrc = Path::new(&f.artifact);
                if !msrc.exists() {
                    report.soft_fail(
                        format!("stage model material: {}", f.target_rel),
                        format!("file missing: {} - rebuild in Model Replacement", f.artifact),
                    );
                    continue;
                }
                match copy_into(msrc, &stage, &f.target_rel) {
                    Ok(_) => {
                        staged += 1;
                        mats += 1;
                    }
                    Err(e) => {
                        report.soft_fail(format!("stage model material: {}", f.target_rel), e.to_string())
                    }
                }
            }
            if mats > 0 {
                report.ok_step(
                    format!("[{}] stage model materials: {}", v.name, ov.label),
                    format!("{mats} file(s)"),
                );
            }
        }
        // Stage the gameplay-config override (recompiled abilities.vdata_c).
        if !cfg.vdata_overrides.is_empty() {
            let src = compiled_root.join(ABILITIES_VDATA_C_REL);
            if !(cfg.skip_compile && !src.exists()) {
                match copy_into(&src, &stage, ABILITIES_VDATA_C_REL) {
                    Ok(_) => staged += 1,
                    Err(e) => report.soft_fail("stage config", e.to_string()),
                }
            }
        }
        // Stage the global-stats override (recompiled generic_data.vdata_c).
        if !cfg.global_overrides.is_empty() {
            let src = compiled_root.join(GENERIC_DATA_C_REL);
            if !(cfg.skip_compile && !src.exists()) {
                match copy_into(&src, &stage, GENERIC_DATA_C_REL) {
                    Ok(_) => staged += 1,
                    Err(e) => report.soft_fail("stage global", e.to_string()),
                }
            }
        }
        // Stage world-entity overrides (recompiled npc_units/misc .vdata_c).
        for rel_c in &world_outputs {
            let src = compiled_root.join(rel_c);
            if cfg.skip_compile && !src.exists() {
                continue;
            }
            match copy_into(&src, &stage, rel_c) {
                Ok(_) => staged += 1,
                Err(e) => report.soft_fail(format!("stage world: {rel_c}"), e.to_string()),
            }
        }
        report.ok_step(format!("[{}] stage", v.name), format!("{staged} file(s)"));

        if cfg.output_mode == "vpk" {
            let helper = match helper_opt {
                Some(h) => h,
                None => return report.fail("pack vpk", "vpkHelperPath not set"),
            };
            let out_vpk = output_dir.join(v.name).join(&cfg.vpk_name);
            match vpk::pack(helper, &stage.to_string_lossy(), &out_vpk.to_string_lossy()) {
                Ok(detail) => report.ok_step(format!("[{}] pack vpk", v.name), detail),
                Err(e) => return report.fail(format!("[{}] pack vpk", v.name), e),
            }
        }
        // Attribution rides NEXT TO the combined artifact, not inside the vpk:
        // it's for the human uploading the pack, not the game. Kept in sync
        // even on removal so a stale credits.txt can't misattribute.
        if v.with_imported {
            let credits_file = output_dir.join(v.name).join("credits.txt");
            match cfg.credits_text.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
                Some(t) => {
                    if let Err(e) = std::fs::write(&credits_file, format!("{t}\n")) {
                        report.soft_fail("write credits.txt", e.to_string());
                    }
                }
                None => {
                    let _ = std::fs::remove_file(&credits_file);
                }
            }
        }
        // Variant fully built — record what it was built from so the next
        // run's whole-variant skip can trust it. ONLY on a fully-green run:
        // a soft-failed staging packed an incomplete vpk, and a stamp would
        // declare it current forever (the next run starts with a fresh
        // report, so the in-run `report.ok` skip guard can't catch it).
        // Exports never stamp - their subset config isn't "the" build.
        if report.ok && !cfg.export_only {
            let _ = std::fs::write(&stamp_file, &build_stamp);
        }
    }

    // The combined variant stops being built once the last imported mod is
    // removed — clear the leftover artifact (vpk + credits.txt) so a stale
    // build can't be installed or its credits misattributed. Never on an
    // export: its config always has no imports, and the user-chosen folder
    // may well BE the normal output dir with a real combined/ build in it.
    if cfg.imported_mods.is_empty() && !cfg.export_only {
        let stale = output_dir.join("combined");
        if stale.exists() {
            match std::fs::remove_dir_all(&stale) {
                Ok(()) => report.ok_step(
                    "clear stale combined/",
                    "no mods bundled anymore - removed the old combined build",
                ),
                Err(e) => report.soft_fail("clear stale combined/", e.to_string()),
            }
        }
    }

    // Optional share zip: `<vpk stem>.zip` next to each packed variant vpk
    // (combined zips carry credits.txt too, so attribution ships with the
    // pack). Freshness is checked HERE, not via the build stamp, so a
    // hand-deleted zip comes back even on an otherwise-skipped compile.
    // With the option off, stale zips are removed - same keep-in-sync rule
    // as credits.txt, so an old artifact can't be uploaded by mistake.
    // Never on exports: the user-chosen folder isn't ours to clean.
    if cfg.output_mode == "vpk" && !cfg.export_only {
        for v in &variants {
            let vpk_path = output_dir.join(v.name).join(&cfg.vpk_name);
            let zip_path = vpk_path.with_extension("zip");
            if !cfg.zip_output {
                let _ = std::fs::remove_file(&zip_path);
                continue;
            }
            if !vpk_path.exists() {
                continue;
            }
            let zip_current = match (
                std::fs::metadata(&zip_path).and_then(|m| m.modified()),
                std::fs::metadata(&vpk_path).and_then(|m| m.modified()),
            ) {
                (Ok(z), Ok(p)) => z >= p,
                _ => false,
            };
            if zip_current {
                report.ok_step(format!("[{}] zip", v.name), "unchanged - skipped");
                continue;
            }
            let credits = output_dir.join(v.name).join("credits.txt");
            let mut files: Vec<&Path> = vec![&vpk_path];
            if v.with_imported && credits.exists() {
                files.push(&credits);
            }
            match crate::packsync::zip_paths(&zip_path, &files) {
                Ok(bytes) => report.ok_step(
                    format!("[{}] zip", v.name),
                    format!(
                        "{} ({:.1} MB){}",
                        zip_path
                            .file_name()
                            .map(|f| f.to_string_lossy().into_owned())
                            .unwrap_or_default(),
                        bytes as f64 / 1_048_576.0,
                        if files.len() > 1 { " - includes credits.txt" } else { "" },
                    ),
                ),
                Err(e) => report.soft_fail(format!("[{}] zip", v.name), e),
            }
        }
    }

    // Report the output dir (contains mine/ and, if combined, combined/).
    report.output_path = Some(output_dir.to_string_lossy().into_owned());

    Ok(())
}

/// The top-level dirs of an imported pack that ride into the combined build:
/// everything the pack contains, EXCEPT soundevents trees (merged via
/// array-union, never staged wholesale - this also catches working copies
/// like MYSoundevents/NEWSoundevents), obvious backup junk, and ENGINE
/// CONFIG (`cfg/`, `bin/`): a pack shipping `cfg/user_keys_default.vcfg`
/// shadows the game's own keybinding config and the client dies at boot with
/// "FATAL ERROR: Unable to read default keybinding configuration" (real
/// crash report, 2026-07-28). Falls back to
/// the classic game-content set if the pack can't be listed, so a transient
/// helper failure can't produce an empty combined build. The bool says
/// whether the dirs came from a REAL listing (`true`) or the fixed fallback
/// whitelist after a listing failure (`false`) - callers that persist
/// completeness markers must not stamp a whitelist-based extraction as done,
/// or the pack's custom dirs stay missing until the vpk's identity changes.
pub(crate) fn import_asset_dirs_listed(helper: &str, mod_vpk: &str) -> (Vec<String>, bool) {
    let mut dirs: std::collections::BTreeSet<String> = Default::default();
    let mut listed = false;
    if let Ok(entries) = vpk::list(helper, mod_vpk, None) {
        listed = true;
        for e in entries {
            if let Some((top, _)) = e.replace('\\', "/").split_once('/') {
                let t = top.to_lowercase();
                if t.is_empty()
                    || t.contains("soundevent")
                    || t.contains("backup")
                    || t.ends_with(".bak")
                    || t.ends_with("_old")
                    || t == "cfg"
                    || t == "bin"
                    // Housekeeping trees a LIVE folder import can carry
                    // (.git, .vscode, __MACOSX) must never ship in the vpk.
                    || t.starts_with('.')
                    || t.starts_with("__")
                {
                    continue;
                }
                dirs.insert(format!("{t}/"));
            }
        }
    }
    if dirs.is_empty() {
        return (
            [
                "sounds/", "models/", "particles/", "materials/", "panorama/", "resource/",
                "scripts/",
            ]
            .iter()
            .map(|s| s.to_string())
            .collect(),
            false,
        );
    }
    (dirs.into_iter().collect(), listed)
}

/// Junk soundevents a pack may bundle (vanilla snapshots, merge scratch),
/// matched by PATH SEGMENT: a substring test would also drop an author's
/// legit `soundevents/merged_music_pack.vsndevts`. Expects a lowercased path.
pub(crate) fn junk_soundevents_path(lower: &str) -> bool {
    lower.split('/').any(|seg| {
        seg.contains("backup")
            || seg.starts_with("newsoundevents")
            || seg.starts_with("mergedsoundevents")
            || seg.starts_with("mysoundevents")
    })
}

// ---------------- Easy Compile (experimental) ----------------

/// One-off "compile anything" (experimental): auto-detect each file by
/// extension, run it through the CSDK recipe, and drop the produced `_c`
/// into a folder of the user's choice. Images ride the same
/// `panorama_image_list` trick as the icon pipeline (the community's
/// documented method for UI vtex).
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EasyCompileReq {
    pub content_root: String,
    pub compiled_root: String,
    pub game_info_dir: String,
    pub resource_compiler: String,
    #[serde(default)]
    pub ffmpeg_path: Option<String>,
    pub files: Vec<String>,
    pub out_dir: String,
    /// Images: compile as WORLD textures - a real `.vtex` source next to the
    /// staged png, compiled to `.vtex_c` - instead of the panorama UI route.
    /// The `.vtex` + `.png` sources are copied to the output folder too:
    /// they're what CSDK content trees and particle `resource:` refs want.
    #[serde(default)]
    pub vtex_source: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EasyCompiled {
    pub input: String,
    /// Where the compiled file landed in the output folder (None on failure).
    pub output: Option<String>,
    pub error: Option<String>,
    /// Source files copied beside the output (the `.vtex` + `.png` in
    /// vtex-source mode; empty otherwise).
    pub extras: Vec<String>,
}

const EASY_RASTER: &[&str] = &["png", "jpg", "jpeg", "webp", "bmp", "tga"];
const EASY_AUDIO: &[&str] = &["wav", "mp3", "flac", "ogg", "m4a", "aac"];
const EASY_PANORAMA: &[&str] = &["xml", "css", "js"];
const EASY_DIRECT: &[&str] = &["vsndevts", "vmat", "vpcf", "vdata"];

/// Source 2 wants tame file names; also dedupes collisions across inputs.
fn easy_stem(raw: &str, used: &mut std::collections::HashSet<String>) -> String {
    let base: String = raw
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    let base = if base.is_empty() { "file".to_string() } else { base };
    let mut stem = base.clone();
    let mut n = 2;
    while !used.insert(stem.clone()) {
        stem = format!("{base}_{n}");
        n += 1;
    }
    stem
}

/// Stage `src` at `dest` as a REAL png. Files named `.png` are often actually
/// JPEG or WebP (Twitter/Discord saves keep the wrong extension) and
/// resourcecompiler's LoadFromPNG hard-fails on them, so anything whose magic
/// bytes aren't PNG routes through ffmpeg instead of a raw copy. `dest` must
/// end in `.png` (it picks ffmpeg's output format). Returns true when a
/// conversion happened (false = it really was a png, copied as-is).
pub(crate) fn stage_as_png(ffmpeg: Option<&str>, src: &str, dest: &Path) -> Result<bool, String> {
    const PNG_MAGIC: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    let mut head = [0u8; 8];
    let is_png = {
        use std::io::Read;
        let mut f = std::fs::File::open(src).map_err(|e| e.to_string())?;
        f.read_exact(&mut head).is_ok() && head == PNG_MAGIC
    };
    if is_png {
        std::fs::copy(src, dest).map_err(|e| e.to_string())?;
        return Ok(false);
    }
    // -frames:v 1 guards animated inputs (gif/webp) - panorama images are stills.
    let exe = ffmpeg.unwrap_or("ffmpeg");
    let out = crate::procutil::quiet(exe)
        .args(["-y", "-i", src, "-frames:v", "1"])
        .arg(dest)
        .output()
        .map_err(|e| format!("running ffmpeg: {e}"))?;
    if out.status.success() && dest.is_file() {
        Ok(true)
    } else {
        Err(format!(
            "not a decodable image: {}",
            String::from_utf8_lossy(&out.stderr)
                .trim()
                .lines()
                .last()
                .unwrap_or("ffmpeg failed")
        ))
    }
}

fn easy_ffmpeg_convert(ffmpeg: Option<&str>, src: &str, dest: &Path) -> Result<(), String> {
    let exe = ffmpeg.unwrap_or("ffmpeg");
    let out = crate::procutil::quiet(exe)
        .args(["-y", "-i", src])
        .arg(dest)
        .output()
        .map_err(|e| format!("running ffmpeg: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr)
            .trim()
            .lines()
            .last()
            .unwrap_or("ffmpeg failed")
            .to_string())
    }
}

/// Width/height from a PNG's IHDR (the file must really be a png - staged
/// images always are).
fn png_dims(p: &Path) -> Option<(u32, u32)> {
    let b = std::fs::read(p).ok()?;
    if b.len() < 24 || b[..8] != [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A] {
        return None;
    }
    let w = u32::from_be_bytes(b[16..20].try_into().ok()?);
    let h = u32::from_be_bytes(b[20..24].try_into().ok()?);
    Some((w, h))
}

/// Nearest power of two in [1, 4096]. World textures require pow2 dims -
/// GenerateMips hard-fails on anything else.
fn nearest_pow2(n: u32) -> u32 {
    let n = n.clamp(1, 4096);
    let lo = 1u32 << (31 - n.leading_zeros());
    let hi = (lo << 1).min(4096);
    if n - lo <= hi - n { lo } else { hi }
}

/// A minimal CDmeVtex source: one 2D srgb input png, DXT5 output, box mips.
/// This is the standalone-texture source format resourcecompiler ships
/// (world / particle / model textures - panorama UI textures ride the
/// image-list vdata instead). Verified against the real CSDK compiler.
fn write_vtex_source(dest: &Path, png_relpath: &str) -> std::io::Result<()> {
    let body = format!(
        r#"<!-- dmx encoding keyvalues2_noids 1 format vtex 1 -->
"CDmeVtex"
{{
	"m_inputTextureArray" "element_array"
	[
		"CDmeInputTexture"
		{{
			"m_name" "string" "0"
			"m_fileName" "string" "{png_relpath}"
			"m_colorSpace" "string" "srgb"
			"m_typeString" "string" "2D"
			"m_imageProcessorArray" "element_array"
			[
				"CDmeImageProcessor"
				{{
					"m_algorithm" "string" "None"
					"m_stringArg" "string" ""
					"m_vFloat4Arg" "vector4" "0 0 0 0"
				}}
			]
		}}
	]
	"m_outputTypeString" "string" "2D"
	"m_outputFormat" "string" "DXT5"
	"m_textureOutputChannelArray" "element_array"
	[
		"CDmeTextureOutputChannel"
		{{
			"m_inputTextureArray" "string_array" ["0"]
			"m_srcChannels" "string" "rgba"
			"m_dstChannels" "string" "rgba"
			"m_mipAlgorithm" "CDmeImageProcessor"
			{{
				"m_algorithm" "string" "Box"
				"m_stringArg" "string" ""
				"m_vFloat4Arg" "vector4" "0 0 0 0"
			}}
			"m_outputColorSpace" "string" "srgb"
		}}
	]
}}
"#
    );
    std::fs::write(dest, body)
}

pub fn easy_compile_blocking(req: &EasyCompileReq) -> Result<Vec<EasyCompiled>, String> {
    let content_root = Path::new(&req.content_root);
    let compiled_root = Path::new(&req.compiled_root);
    std::fs::create_dir_all(&req.out_dir).map_err(|e| format!("output folder: {e}"))?;

    // Fresh workspace both sides, so stale outputs can't pose as this run's.
    let img_dir = content_root.join("panorama/images/eim_easy");
    let pano_dir = content_root.join("panorama/eim_easy");
    let misc_dir = content_root.join("eim_easy");
    for d in ["panorama/images/eim_easy", "panorama/eim_easy", "eim_easy"] {
        let _ = std::fs::remove_dir_all(content_root.join(d));
        let _ = std::fs::remove_dir_all(compiled_root.join(d));
    }
    for d in [&img_dir, &pano_dir, &misc_dir] {
        std::fs::create_dir_all(d).map_err(|e| format!("preparing workspace: {e}"))?;
    }

    let mut results: Vec<EasyCompiled> = req
        .files
        .iter()
        .map(|f| EasyCompiled { input: f.clone(), output: None, error: None, extras: Vec::new() })
        .collect();
    let mut used = std::collections::HashSet::new();
    let mut image_list = String::new();
    // result idx -> the compiled file the run should produce.
    let mut expect: Vec<(usize, PathBuf)> = Vec::new();
    // result idx -> source files to copy beside the output (vtex-source mode).
    let mut source_files: std::collections::HashMap<usize, Vec<PathBuf>> =
        std::collections::HashMap::new();
    // Staged sources compiled directly (result idx tags per-file retry errors).
    let mut direct: Vec<(usize, String)> = Vec::new();
    let mut any_images = false;

    for (idx, f) in req.files.iter().enumerate() {
        let p = Path::new(f);
        if !p.is_file() {
            results[idx].error = Some("file not found".into());
            continue;
        }
        let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        let raw_stem = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let stem = easy_stem(&raw_stem, &mut used);

        if EASY_RASTER.contains(&ext.as_str()) && req.vtex_source {
            // World-texture route: stage the png + author a CDmeVtex source
            // referencing it, and compile THAT. Yields a real .vtex usable in
            // CSDK content trees / particle refs, plus the .vtex_c.
            let png = misc_dir.join(format!("{stem}.png"));
            let staged = if ext == "png" {
                stage_as_png(req.ffmpeg_path.as_deref(), f, &png).map(|_| ())
            } else {
                easy_ffmpeg_convert(req.ffmpeg_path.as_deref(), f, &png)
            };
            if let Err(e) = staged {
                results[idx].error = Some(e);
                continue;
            }
            // Mips require power-of-two dims; scale to the nearest pow2.
            if let Some((w, h)) = png_dims(&png) {
                let (tw, th) = (nearest_pow2(w), nearest_pow2(h));
                if (tw, th) != (w, h) {
                    let scaled = misc_dir.join(format!("{stem}_pow2.png"));
                    let exe = req.ffmpeg_path.as_deref().unwrap_or("ffmpeg");
                    let ok = crate::procutil::quiet(exe)
                        .args(["-y", "-i"])
                        .arg(&png)
                        .args(["-vf", &format!("scale={tw}:{th}:flags=lanczos")])
                        .arg(&scaled)
                        .output()
                        .map(|o| o.status.success() && scaled.is_file())
                        .unwrap_or(false);
                    if !ok {
                        results[idx].error = Some(format!(
                            "world textures need power-of-two sizes and the resize {w}x{h} to {tw}x{th} failed - is ffmpeg set up?"
                        ));
                        continue;
                    }
                    let _ = std::fs::remove_file(&png);
                    if let Err(e) = std::fs::rename(&scaled, &png) {
                        results[idx].error = Some(e.to_string());
                        continue;
                    }
                }
            }
            let vtex = misc_dir.join(format!("{stem}.vtex"));
            if let Err(e) = write_vtex_source(&vtex, &format!("eim_easy/{stem}.png")) {
                results[idx].error = Some(e.to_string());
                continue;
            }
            direct.push((idx, vtex.to_string_lossy().into_owned()));
            expect.push((idx, compiled_root.join(format!("eim_easy/{stem}.vtex_c"))));
            source_files.insert(idx, vec![vtex, png]);
        } else if EASY_RASTER.contains(&ext.as_str()) {
            let dest = img_dir.join(format!("{stem}.png"));
            let staged = if ext == "png" {
                // Sniff-and-convert: "png"s that are really JPEG/WebP would
                // fail the whole CompileImages run with LoadFromPNG.
                stage_as_png(req.ffmpeg_path.as_deref(), f, &dest).map(|_| ())
            } else {
                easy_ffmpeg_convert(req.ffmpeg_path.as_deref(), f, &dest)
            };
            if let Err(e) = staged {
                results[idx].error = Some(e);
                continue;
            }
            image_list.push_str(&format!(
                "\t\tpanorama:\"file://{{images}}/eim_easy/{stem}.png\",\n"
            ));
            any_images = true;
            expect.push((idx, compiled_root.join(format!("panorama/images/eim_easy/{stem}_png.vtex_c"))));
        } else if ext == "svg" {
            let dest = img_dir.join(format!("{stem}.svg"));
            if let Err(e) = std::fs::copy(p, &dest) {
                results[idx].error = Some(e.to_string());
                continue;
            }
            image_list.push_str(&format!(
                "\t\tpanorama:\"file://{{images}}/eim_easy/{stem}.svg\",\n"
            ));
            any_images = true;
            expect.push((idx, compiled_root.join(format!("panorama/images/eim_easy/{stem}.vsvg_c"))));
        } else if EASY_AUDIO.contains(&ext.as_str()) {
            // wav/mp3 compile as-is; anything else converts to wav first.
            let direct_ok = ext == "wav" || ext == "mp3";
            let dest = misc_dir.join(format!("{stem}.{}", if direct_ok { ext.as_str() } else { "wav" }));
            let staged = if direct_ok {
                std::fs::copy(p, &dest).map(|_| ()).map_err(|e| e.to_string())
            } else {
                easy_ffmpeg_convert(req.ffmpeg_path.as_deref(), f, &dest)
            };
            if let Err(e) = staged {
                results[idx].error = Some(e);
                continue;
            }
            direct.push((idx, dest.to_string_lossy().into_owned()));
            expect.push((idx, compiled_root.join(format!("eim_easy/{stem}.vsnd_c"))));
        } else if EASY_PANORAMA.contains(&ext.as_str()) {
            let dest = pano_dir.join(format!("{stem}.{ext}"));
            if let Err(e) = std::fs::copy(p, &dest) {
                results[idx].error = Some(e.to_string());
                continue;
            }
            let cext = match ext.as_str() {
                "xml" => "vxml_c",
                "css" => "vcss_c",
                _ => "vjs_c",
            };
            direct.push((idx, dest.to_string_lossy().into_owned()));
            expect.push((idx, compiled_root.join(format!("panorama/eim_easy/{stem}.{cext}"))));
        } else if EASY_DIRECT.contains(&ext.as_str()) {
            let dest = misc_dir.join(format!("{stem}.{ext}"));
            if let Err(e) = std::fs::copy(p, &dest) {
                results[idx].error = Some(e.to_string());
                continue;
            }
            direct.push((idx, dest.to_string_lossy().into_owned()));
            expect.push((idx, compiled_root.join(format!("eim_easy/{stem}.{ext}_c"))));
        } else {
            results[idx].error = Some(format!(
                "can't compile .{ext} files (images, audio, panorama xml/css/js, vsndevts, vmat, vpcf, vdata)"
            ));
        }
    }

    // Images compile through ONE panorama_image_list vdata (the documented
    // way to make UI vtex; same trick the icon pipeline uses).
    if any_images {
        let vdata = content_root.join("eim_easy_images.vdata");
        let body = format!(
            "{ENCODING_HEADER}{{\n\tgeneric_data_type = \"panorama_image_list\"\n\timage_list =\n\t[\n{image_list}\t]\n}}\n"
        );
        let run = std::fs::write(&vdata, body).map_err(|e| e.to_string()).and_then(|()| {
            run_compiler_raw(&req.resource_compiler, &req.game_info_dir, &[vdata
                .to_string_lossy()
                .into_owned()])
        });
        if let Err(e) = run {
            for (idx, produced) in &expect {
                if produced.starts_with(compiled_root.join("panorama/images/eim_easy"))
                    && results[*idx].error.is_none()
                {
                    results[*idx].error = Some(format!("image compile failed: {e}"));
                }
            }
        }
    }

    // Everything else batches into one invocation; a failed batch retries
    // one-by-one so each bad file gets its own precise error.
    if !direct.is_empty() {
        let inputs: Vec<String> = direct.iter().map(|(_, p)| p.clone()).collect();
        if run_compiler_raw(&req.resource_compiler, &req.game_info_dir, &inputs).is_err() {
            for (idx, staged) in &direct {
                if let Err(e) = run_compiler_raw(
                    &req.resource_compiler,
                    &req.game_info_dir,
                    std::slice::from_ref(staged),
                ) {
                    results[*idx].error = Some(e);
                }
            }
        }
    }

    // Collect what the runs produced into the output folder.
    for (idx, produced) in &expect {
        if results[*idx].error.is_some() {
            continue;
        }
        if produced.exists() {
            let name = produced.file_name().map(|n| n.to_string_lossy().into_owned());
            match name {
                Some(n) => {
                    let out = Path::new(&req.out_dir).join(&n);
                    match std::fs::copy(produced, &out) {
                        Ok(_) => {
                            results[*idx].output = Some(out.to_string_lossy().into_owned());
                            // Vtex-source mode: the .vtex + .png sources ride
                            // along - they're half the point of the mode.
                            for src in source_files.get(idx).into_iter().flatten() {
                                let Some(name) = src.file_name() else { continue };
                                let dst = Path::new(&req.out_dir).join(name);
                                if std::fs::copy(src, &dst).is_ok() {
                                    results[*idx].extras.push(dst.to_string_lossy().into_owned());
                                }
                            }
                        }
                        Err(e) => results[*idx].error = Some(format!("copying result: {e}")),
                    }
                }
                None => results[*idx].error = Some("no output name".into()),
            }
        } else {
            results[*idx].error =
                Some("the compiler produced no output for this file (bad content?)".into());
        }
    }
    Ok(results)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stage_as_png_copies_real_pngs_and_rejects_junk() {
        let dir = std::env::temp_dir().join("eim_stage_png_test");
        std::fs::create_dir_all(&dir).unwrap();
        // 8-byte magic + junk body is enough for the sniff-copy path.
        let src = dir.join("real.png");
        std::fs::write(&src, [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 1, 2, 3]).unwrap();
        let dest = dir.join("out.png");
        assert_eq!(stage_as_png(None, &src.to_string_lossy(), &dest), Ok(false));
        assert!(dest.is_file());
        // A text file wearing a .png name must never be copied through raw:
        // it goes to ffmpeg, which can't decode it -> Err either way (ffmpeg
        // missing from PATH also lands in Err).
        let bad = dir.join("bad.png");
        std::fs::write(&bad, b"not an image at all").unwrap();
        assert!(stage_as_png(None, &bad.to_string_lossy(), &dir.join("out2.png")).is_err());
    }

    const VDATA_SAMPLE: &str = "\
<!-- kv3 -->
{
\tgeneric_data_type = \"CitadelAbilityVData\"
\t_include =
\t[
\t\tresource_name:\"scripts/abilities/inferno.vdata_inc\",
\t\tresource_name:\"scripts/abilities/haze.vdata_inc\",
\t]
\tability_incendiary_projectile =
\t{
\t\t_class = \"citadel_ability\"
\t\tm_mapAbilityProperties =
\t\t{
\t\t\tAbilityCooldownBetweenCharge =
\t\t\t{
\t\t\t\tm_strValue = \"6\"
\t\t\t\tm_strDisableValue = \"0\"
\t\t\t}
\t\t\tAbilityCastRange =
\t\t\t{
\t\t\t\tm_strValue = \"20m\"
\t\t\t}
\t\t}
\t}
\tability_other =
\t{
\t\tm_mapAbilityProperties =
\t\t{
\t\t\tAbilityCastRange =
\t\t\t{
\t\t\t\tm_strValue = \"99\"
\t\t\t}
\t\t}
\t}
}
";

    #[test]
    fn vdata_override_rewrites_only_target_prop() {
        let ovs = vec![
            VdataCompile {
                ability_key: "ability_incendiary_projectile".into(),
                prop_key: "AbilityCooldownBetweenCharge".into(),
                value: "2.5".into(),
            },
            VdataCompile {
                ability_key: "ability_incendiary_projectile".into(),
                prop_key: "AbilityCastRange".into(),
                value: "30m".into(),
            },
        ];
        let out = apply_vdata_overrides(VDATA_SAMPLE, &ovs);
        // Targeted values changed.
        assert!(out.contains("m_strValue = \"2.5\""));
        assert!(out.contains("m_strValue = \"30m\""));
        // The disable value sitting right after the cooldown is untouched.
        assert!(out.contains("m_strDisableValue = \"0\""));
        // The SAME prop name on a different ability is NOT touched.
        assert!(out.contains("m_strValue = \"99\""));
        // The original cooldown value is gone.
        assert!(!out.contains("m_strValue = \"6\""));
    }

    #[test]
    fn vdata_strip_includes_removes_block() {
        let out = strip_vdata_includes(VDATA_SAMPLE);
        assert!(!out.contains("_include"));
        assert!(!out.contains("vdata_inc"));
        // Real data survives.
        assert!(out.contains("ability_incendiary_projectile"));
        assert!(out.contains("m_strValue = \"20m\""));
        // generic_data_type line before the include is kept.
        assert!(out.contains("CitadelAbilityVData"));
    }

    #[test]
    fn world_override_rewrites_field_in_entity_only() {
        let src = "\
\ttrooper_normal =
\t{
\t\tm_nMaxHealth = 300
\t\tm_flWalkSpeed = 248
\t}
\ttrooper_medic =
\t{
\t\tm_nMaxHealth = 300
\t}
";
        let ovs = vec![
            WorldCompile { file: "scripts/npc_units.vdata".into(), entity: "trooper_normal".into(), field: "m_nMaxHealth".into(), value: "9000".into() },
            WorldCompile { file: "scripts/npc_units.vdata".into(), entity: "trooper_normal".into(), field: "m_flWalkSpeed".into(), value: "600".into() },
        ];
        let out = apply_world_overrides(src, &ovs);
        assert!(out.contains("\t\tm_nMaxHealth = 9000"));
        assert!(out.contains("\t\tm_flWalkSpeed = 600"));
        // The SAME field on a different entity is untouched.
        assert!(out.contains("\ttrooper_medic =\n\t{\n\t\tm_nMaxHealth = 300"));
    }

    #[test]
    fn world_override_rewrites_submap_scoped_field() {
        // Hero stats live one level deep, inside named sub-maps. Same leaf name
        // (`EWeaponPower`) appears in two sub-maps; the `submap::leaf` key must
        // only hit the targeted one.
        let src = "\
\thero_inferno =
\t{
\t\tm_strUIShoppingMap = \"x.vmap\"
\t\tm_mapStartingStats =
\t\t{
\t\t\tEMaxHealth = 830.0
\t\t\tEWeaponPower = 0
\t\t}
\t\tm_mapStandardLevelUpUpgrades =
\t\t{
\t\t\tMODIFIER_VALUE_BASE_HEALTH_FROM_LEVEL = 41.0
\t\t\tEWeaponPower = 5
\t\t}
\t}
";
        let ovs = vec![
            WorldCompile { file: "scripts/heroes.vdata".into(), entity: "hero_inferno".into(), field: "m_mapStartingStats::EMaxHealth".into(), value: "2500".into() },
            WorldCompile { file: "scripts/heroes.vdata".into(), entity: "hero_inferno".into(), field: "m_mapStandardLevelUpUpgrades::MODIFIER_VALUE_BASE_HEALTH_FROM_LEVEL".into(), value: "120".into() },
            WorldCompile { file: "scripts/heroes.vdata".into(), entity: "hero_inferno".into(), field: "m_mapStartingStats::EWeaponPower".into(), value: "99".into() },
        ];
        let out = apply_world_overrides(src, &ovs);
        assert!(out.contains("\t\t\tEMaxHealth = 2500"));
        assert!(out.contains("\t\t\tMODIFIER_VALUE_BASE_HEALTH_FROM_LEVEL = 120"));
        // Only the StartingStats EWeaponPower is rewritten; the level-up one stays.
        assert!(out.contains("m_mapStartingStats =\n\t{") || out.contains("EWeaponPower = 99"));
        assert!(out.contains("\t\t\tEWeaponPower = 99"));
        assert!(out.contains("\t\t\tEWeaponPower = 5"));
        // The plain direct field is untouched (no flat override for it).
        assert!(out.contains("m_strUIShoppingMap = \"x.vmap\""));
    }

    #[test]
    fn global_override_rewrites_first_match_only() {
        let src = "{\n\tm_nTier1GoldKill = 1500\n\tnested =\n\t{\n\t\tm_flScoringTime = 6\n\t}\n\tm_nTier1GoldKill = 9999\n}\n";
        let ovs = vec![
            GlobalCompile { key: "m_nTier1GoldKill".into(), value: "4242".into() },
            GlobalCompile { key: "m_flScoringTime".into(), value: "12".into() },
        ];
        let out = apply_global_overrides(src, &ovs);
        // First occurrence rewritten, indentation preserved.
        assert!(out.contains("\tm_nTier1GoldKill = 4242"));
        // Nested value rewritten with its deeper indent intact.
        assert!(out.contains("\t\tm_flScoringTime = 12"));
        // The SECOND occurrence of the same key is left as-is.
        assert!(out.contains("\tm_nTier1GoldKill = 9999"));
    }

    #[test]
    fn vdata_override_rewrites_upgrade_bonus_by_index() {
        let src = "\
\tability_x =
\t{
\t\tm_mapAbilityProperties =
\t\t{
\t\t\tAbilityCooldown =
\t\t\t{
\t\t\t\tm_strValue = \"6\"
\t\t\t}
\t\t}
\t\tm_vecAbilityUpgrades =
\t\t[
\t\t\t{
\t\t\t\tm_vecPropertyUpgrades =
\t\t\t\t[
\t\t\t\t\t{
\t\t\t\t\t\tm_strPropertyName = \"AbilityCooldown\"
\t\t\t\t\t\tm_strBonus = -12.0
\t\t\t\t\t},
\t\t\t\t]
\t\t\t},
\t\t\t{
\t\t\t\tm_vecPropertyUpgrades =
\t\t\t\t[
\t\t\t\t\t{
\t\t\t\t\t\tm_strPropertyName = \"AbilityCharges\"
\t\t\t\t\t\tm_strBonus = \"2\"
\t\t\t\t\t},
\t\t\t\t]
\t\t\t},
\t\t]
\t}
";
        let ovs = vec![
            VdataCompile { ability_key: "ability_x".into(), prop_key: "@upgrade:0".into(), value: "-30".into() },
            VdataCompile { ability_key: "ability_x".into(), prop_key: "@upgrade:1".into(), value: "5".into() },
            VdataCompile { ability_key: "ability_x".into(), prop_key: "AbilityCooldown".into(), value: "3".into() },
        ];
        let out = apply_vdata_overrides(src, &ovs);
        // Bare bonus stays bare; quoted bonus stays quoted.
        assert!(out.contains("m_strBonus = -30"));
        assert!(out.contains("m_strBonus = \"5\""));
        // Base prop still edited independently.
        assert!(out.contains("m_strValue = \"3\""));
        // Originals gone.
        assert!(!out.contains("-12.0"));
        assert!(!out.contains("m_strBonus = \"2\""));
    }

    #[test]
    fn vdata_override_quotes_unit_value_on_bare_field() {
        // A unit-bearing value (e.g. "34m" from a stale randomizer cache) landing
        // on a bare-number bonus must be QUOTED, else the compile fails on `34m`.
        let src = "\
\tability_x =
\t{
\t\tm_vecAbilityUpgrades =
\t\t[
\t\t\t{
\t\t\t\tm_vecPropertyUpgrades =
\t\t\t\t[
\t\t\t\t\t{
\t\t\t\t\t\tm_strPropertyName = \"DPS\"
\t\t\t\t\t\tm_strBonus = 65.0
\t\t\t\t\t},
\t\t\t\t]
\t\t\t},
\t\t]
\t}
";
        let ovs = vec![VdataCompile {
            ability_key: "ability_x".into(),
            prop_key: "@upgrade:0".into(),
            value: "34m".into(),
        }];
        let out = apply_vdata_overrides(src, &ovs);
        assert!(out.contains("m_strBonus = \"34m\""), "unit value must be quoted:\n{out}");
        assert!(!out.contains("m_strBonus = 34m"), "must not emit a bare unit value");
    }

    #[test]
    fn vdata_override_rewrites_weapon_info_field() {
        let src = "\
\tcitadel_weapon_bull_set =
\t{
\t\tm_WeaponInfo =
\t\t{
\t\t\tm_flBulletSpeed = 24000.0
\t\t\tm_VerticallRecoil =
\t\t\t{
\t\t\t\tm_flBulletDamage = 999
\t\t\t}
\t\t\tm_iClipSize = 9
\t\t\tm_flBulletDamage = 3.6
\t\t\tm_flReloadMoveSpeed = \"10000\"
\t\t}
\t}
";
        let ovs = vec![
            VdataCompile { ability_key: "citadel_weapon_bull_set".into(), prop_key: "@weapon:m_flBulletDamage".into(), value: "50".into() },
            VdataCompile { ability_key: "citadel_weapon_bull_set".into(), prop_key: "@weapon:m_iClipSize".into(), value: "30".into() },
            VdataCompile { ability_key: "citadel_weapon_bull_set".into(), prop_key: "@weapon:m_flReloadMoveSpeed".into(), value: "5000".into() },
        ];
        let out = apply_vdata_overrides(src, &ovs);
        // Direct m_WeaponInfo child is rewritten; the value style is preserved.
        assert!(out.contains("\t\t\tm_flBulletDamage = 50"));
        assert!(out.contains("\t\t\tm_iClipSize = 30"));
        assert!(out.contains("m_flReloadMoveSpeed = \"5000\"")); // quoted stays quoted
        // The same-named field nested in the recoil sub-block is NOT touched.
        assert!(out.contains("m_flBulletDamage = 999"));
        assert!(!out.contains("m_flBulletDamage = 3.6"));
    }

    #[test]
    fn vdata_override_rewrites_item_tier() {
        let src = "\
\tupgrade_clip_size =
\t{
\t\tm_mapAbilityProperties =
\t\t{
\t\t\tBonusClipSizePercent =
\t\t\t{
\t\t\t\tm_strValue = \"30\"
\t\t\t}
\t\t}
\t\tm_eItemSlotType = \"EItemSlotType_WeaponMod\"
\t\tm_iItemTier = \"EModTier_1\"
\t}
";
        let ovs = vec![
            VdataCompile { ability_key: "upgrade_clip_size".into(), prop_key: "@tier".into(), value: "EModTier_4".into() },
            VdataCompile { ability_key: "upgrade_clip_size".into(), prop_key: "BonusClipSizePercent".into(), value: "120".into() },
        ];
        let out = apply_vdata_overrides(src, &ovs);
        // Tier token swapped, quotes preserved; the slot-type line is untouched.
        assert!(out.contains("m_iItemTier = \"EModTier_4\""));
        assert!(!out.contains("EModTier_1"));
        assert!(out.contains("m_eItemSlotType = \"EItemSlotType_WeaponMod\""));
        // The item's stat got scaled in the same pass.
        assert!(out.contains("m_strValue = \"120\""));
    }

    #[test]
    fn vdata_override_noop_for_unknown_keys() {
        let ovs = vec![VdataCompile {
            ability_key: "nope".into(),
            prop_key: "AbilityCastRange".into(),
            value: "1".into(),
        }];
        let out = apply_vdata_overrides(VDATA_SAMPLE, &ovs);
        assert_eq!(out, VDATA_SAMPLE);
    }

    #[test]
    fn recolor_shifts_color_lines_only() {
        let src = "\
\tm_ConstantColor = [ 255, 0, 0, 255 ]
\t\tm_LiteralColor = [ 93, 135, 187 ]
\t\tm_flConstantRadius = 0.9
\t\tm_ColorFade = [ 60, 60, 60, 255 ]
\t\tm_vecColorScale = \n";
        let out = recolor_particle_source(src, 120.0, 1.0);
        let lines: Vec<&str> = out.lines().collect();
        // Pure red rotated +120° -> pure green; alpha + style preserved.
        assert_eq!(lines[0], "\tm_ConstantColor = [ 0, 255, 0, 255 ]");
        // The blue literal shifts hue but stays a 3-tuple.
        assert!(lines[1].starts_with("\t\tm_LiteralColor = [ ") && lines[1].matches(',').count() == 2);
        // Non-color line untouched.
        assert_eq!(lines[2], "\t\tm_flConstantRadius = 0.9");
        // Grayscale (s=0) is unchanged by a hue rotation.
        assert_eq!(lines[3], "\t\tm_ColorFade = [ 60, 60, 60, 255 ]");
        // A color-ish key whose value isn't a literal array is left alone.
        assert_eq!(lines[4], "\t\tm_vecColorScale = ");
    }

    #[test]
    fn recolor_noop_when_neutral() {
        let src = "\tm_ConstantColor = [ 10, 20, 30, 255 ]\n";
        assert_eq!(recolor_particle_source(src, 0.0, 1.0), src);
    }

    /// Test-fixture EffectCompile with the animation knobs defaulted.
    fn fx(mode: &str, hue: f32, sat: f32) -> EffectCompile {
        EffectCompile {
            target_ref: "particles/test.vpcf".into(),
            hue,
            saturation: sat,
            mode: mode.into(),
            driver: None,
            gradient_stops: None,
            cycle_secs: None,
            current_hash: None,
            last_compiled_hash: None,
        }
    }

    #[test]
    fn rainbow_injects_gradient_color_op() {
        let src = "{\n\tm_Operators = \n\t[\n\t\t{\n\t\t\t_class = \"C_OP_BasicMovement\"\n\t\t},\n\t]\n}\n";
        let out = animate_particle_source(src, &fx("rainbow", 0.0, 1.0));
        // One gradient Set Vec driving tint over normalized age, with the full
        // hue wheel as stops.
        assert_eq!(out.matches("C_OP_SetVec").count(), 1);
        assert!(out.contains("PVEC_TYPE_FLOAT_INTERP_GRADIENT"));
        assert!(out.contains("PF_TYPE_PARTICLE_AGE_NORMALIZED"));
        assert_eq!(out.matches("m_flPosition").count(), 7);
        // Appended AFTER existing ops (still inside the array) so its tint
        // write wins the frame.
        let sv = out.find("C_OP_SetVec").unwrap();
        let bm = out.find("C_OP_BasicMovement").unwrap();
        assert!(bm < sv, "gradient op must come after existing ops");
        let arr_close = out.rfind("\t]").unwrap();
        assert!(sv < arr_close, "gradient op must sit inside m_Operators");
    }

    #[test]
    fn animate_falls_back_to_recolor_without_operators() {
        // No m_Operators array → static recolor instead of a broken injection.
        let src = "\tm_ConstantColor = [ 255, 0, 0, 255 ]\n";
        let out = animate_particle_source(src, &fx("rainbow", 120.0, 1.0));
        assert_eq!(out, "\tm_ConstantColor = [ 0, 255, 0, 255 ]\n");
    }

    #[test]
    fn header_normalizes_vpcf61_and_vpcf64_to_vpcf63() {
        let want = "format:vpcf63:version{a6e6a69e-52d3-4527-8b9c-ff3bb91aca3e}";
        for n in ["61", "64"] {
            let src = format!(
                "<!-- kv3 encoding:text:version{{e21c7f3c-8a33-41c5-9977-a76d3a32aa0d}} format:vpcf{n}:version{{deadbeef-0000-0000-0000-000000000000}} -->\n{{\n\tm_Operators = \n\t[\n\t]\n}}\n"
            );
            let out = normalize_vpcf_header(&src);
            assert!(out.contains(want), "vpcf{n} header must be rewritten");
            assert!(!out.contains(&format!("format:vpcf{n}:")));
            // Encoding segment + body ride through byte-identical.
            assert!(out.starts_with("<!-- kv3 encoding:text:version{e21c7f3c-8a33-41c5-9977-a76d3a32aa0d} format:vpcf63:"));
            assert!(out.ends_with(" -->\n{\n\tm_Operators = \n\t[\n\t]\n}\n"));
        }
        // Non-vpcf headers pass through untouched.
        let other = "<!-- kv3 encoding:text:version{x} format:generic:version{y} -->\n{\n}\n";
        assert_eq!(normalize_vpcf_header(other), other);
    }

    #[test]
    fn time_driver_emits_cycle_scalar_before_set_vec() {
        let mut ov = fx("rainbow", 0.0, 1.0);
        ov.driver = Some("time".into());
        ov.cycle_secs = Some(2.5);
        let out = color_animation_ops(&ov);
        assert!(out.contains("C_OP_CycleScalar"));
        assert!(out.contains("m_flStartValue = 0.0"));
        assert!(out.contains("m_flEndValue = 1.0"));
        assert!(out.contains("m_flCycleTime = 2.5000"));
        assert!(out.contains("m_nDestField = 18"));
        // The SetVec samples the cycled per-particle scalar field 18.
        assert!(out.contains("PF_TYPE_PARTICLE_FLOAT"));
        assert!(out.contains("m_nScalarAttribute = 18"));
        let cyc = out.find("C_OP_CycleScalar").unwrap();
        let sv = out.find("C_OP_SetVec").unwrap();
        assert!(cyc < sv, "cycler must precede the SetVec");
        // Default period when cycle_secs is unset.
        ov.cycle_secs = None;
        assert!(color_animation_ops(&ov).contains("m_flCycleTime = 3.0000"));
    }

    #[test]
    fn noise_driver_emits_particle_noise_interp() {
        let mut ov = fx("rainbow", 0.0, 1.0);
        ov.driver = Some("noise".into());
        let out = color_animation_ops(&ov);
        assert!(out.contains("PF_TYPE_PARTICLE_NOISE"));
        assert!(out.contains("m_flNoiseOutputMin = 0.0"));
        assert!(out.contains("m_flNoiseOutputMax = 1.0"));
        assert!(out.contains("m_flNoiseScale = 0.005"));
        assert!(out.contains("m_vecNoiseOffsetRate = [ 0.0, 0.0, 250.0 ]"));
        // No cycler for a non-time driver.
        assert!(!out.contains("C_OP_CycleScalar"));
    }

    #[test]
    fn index_and_rope_drivers_emit_their_pf_types() {
        let mut ov = fx("rainbow", 0.0, 1.0);
        ov.driver = Some("index".into());
        assert!(color_animation_ops(&ov).contains("PF_TYPE_PARTICLE_NUMBER_NORMALIZED"));
        ov.driver = Some("rope".into());
        assert!(color_animation_ops(&ov).contains("PF_TYPE_PARTICLE_ROPE_SEGMENT_NORMALIZED"));
    }

    #[test]
    fn custom_gradient_stops_are_used_and_sorted() {
        use crate::project::GradientStop;
        let mut ov = fx("rainbow", 0.0, 1.0);
        ov.gradient_stops = Some(vec![
            GradientStop { pos: 0.8, color: [1, 2, 3] },
            GradientStop { pos: 0.2, color: [9, 8, 7] },
            GradientStop { pos: 1.5, color: [4, 5, 6] }, // clamped to 1.0
        ]);
        let out = color_animation_ops(&ov);
        assert!(out.contains("m_Color = [ 1, 2, 3 ]"));
        assert!(out.contains("m_Color = [ 9, 8, 7 ]"));
        assert!(out.contains("m_flPosition = 1.0000"));
        // Sorted by position: 0.2 stop first even though it was listed second.
        let a = out.find("m_Color = [ 9, 8, 7 ]").unwrap();
        let b = out.find("m_Color = [ 1, 2, 3 ]").unwrap();
        assert!(a < b, "stops must be sorted by position");
        assert_eq!(out.matches("m_flPosition").count(), 3);
        // A single stop is not a gradient: fall back to the built-in wheel.
        ov.gradient_stops = Some(vec![GradientStop { pos: 0.0, color: [1, 2, 3] }]);
        assert_eq!(color_animation_ops(&ov).matches("m_flPosition").count(), 7);
    }

    #[test]
    fn auto_duration_never_shrinks_below_current() {
        let ev = EventCompile {
            event_name: "E".into(),
            array_key: "vsnd_files".into(),
            stock_entry: "a/stock.vsnd".into(),
            sound_folder: None,
            duration_mode: "auto".into(),
            duration_manual: None,
            previous_owned: vec![],
            excluded: vec![],
            events_relpath: "soundevents/music.vsndevts".into(),
            adopted: vec![],
            attributes: vec![],
            create_array: false,
            extend_duration_to: None,
            songs: vec![SongCompile {
                sound_name: "x".into(),
                source_audio: "x.mp3".into(),
                trim_start: 0.0,
                trim_end: 10.0,
                gain_db: 0.0,
                fade_in: 0.0,
                fade_out: 0.0,
                looping: false,
                layers: vec![],
                spec: Default::default(),
                current_hash: None,
                last_compiled_hash: None,
            }],
        };
        // current 27 -> stays 27 (our clip is shorter)
        let m = event_merge(&ev, "sounds/music/match_intro", Some(27.0));
        assert_eq!(m.new_duration, Some(27.0));
        assert_eq!(m.owned_in_order, vec!["sounds/music/match_intro/x.vsnd"]);
    }

    #[test]
    fn kv3_scalar_rendering_matches_game_style() {
        use serde_json::json;
        assert_eq!(render_kv3_scalar(&json!(3)).as_deref(), Some("3.0"));
        assert_eq!(render_kv3_scalar(&json!(-4.5)).as_deref(), Some("-4.5"));
        assert_eq!(render_kv3_scalar(&json!(true)).as_deref(), Some("true"));
        assert_eq!(
            render_kv3_scalar(&json!("MusicMixgroup")).as_deref(),
            Some("\"MusicMixgroup\"")
        );
        // Quote-smuggling is stripped, not escaped.
        assert_eq!(
            render_kv3_scalar(&json!("a\"b")).as_deref(),
            Some("\"ab\"")
        );
        assert_eq!(render_kv3_scalar(&serde_json::Value::Null), None);
    }

    #[test]
    fn stock_path_replacement_track_survives_its_own_exclusion() {
        // An imported stock-path replacement: the track keeps the stock name,
        // the slot's folder IS the stock dir, and the import recorded the
        // original's ref in excluded so it doesn't double-play. The merge must
        // keep OUR entry (same string) and only drop truly-foreign exclusions -
        // this used to empty the array and the event played nothing in-game.
        let ev = EventCompile {
            event_name: "VampireBat.Rake.Cast".into(),
            array_key: "vsnd_files".into(),
            stock_entry: "sounds/abilities/x/rake_01.vsnd".into(),
            sound_folder: Some("sounds/abilities/x".into()),
            duration_mode: "auto".into(),
            duration_manual: None,
            previous_owned: vec![],
            excluded: vec![
                "sounds/abilities/x/rake_01.vsnd".into(),
                "sounds/abilities/x/rake_02.vsnd".into(),
                "sounds/abilities/x/other_stock.vsnd".into(),
            ],
            events_relpath: "soundevents/hero/x.vsndevts".into(),
            adopted: vec![AdoptedRef {
                reference: "sounds/abilities/x/rake_02.vsnd".into(),
                source_vpk: "pack".into(),
            }],
            attributes: vec![],
            create_array: false,
            extend_duration_to: None,
            songs: vec![SongCompile {
                sound_name: "rake_01".into(),
                source_audio: "x.mp3".into(),
                trim_start: 0.0,
                trim_end: 1.0,
                gain_db: 0.0,
                fade_in: 0.0,
                fade_out: 0.0,
                looping: false,
                layers: vec![],
                spec: Default::default(),
                current_hash: None,
                last_compiled_hash: None,
            }],
        };
        let m = event_merge(&ev, "sounds/abilities/x", None);
        // The song's own ref is no longer excluded; the adopted entry's
        // exclusion (its disable mechanism) and the foreign one both stand.
        assert_eq!(
            m.excluded,
            vec![
                "sounds/abilities/x/rake_02.vsnd".to_string(),
                "sounds/abilities/x/other_stock.vsnd".to_string()
            ]
        );
        assert_eq!(
            m.owned_in_order,
            vec![
                "sounds/abilities/x/rake_01.vsnd".to_string(),
                "sounds/abilities/x/rake_02.vsnd".to_string()
            ]
        );
    }

    /// A longer replacement ships at the stock path, so its event only needs
    /// the duration raised. The real VO event shape: scalar `vsnd_files`.
    #[test]
    fn duration_extension_touches_only_the_value() {
        let text = "<!-- kv3 encoding:text:version{x} format:generic:version{y} -->\n{\n\tchrono_select_09_hero_3d = \n\t{\n\t\tcontext_name = \"hero_chrono\"\n\t\tbase = \"Base.Hero.VO\"\n\t\tvsnd_files = \"sounds/vo/chrono/chrono_select_09.vsnd\"\n\t\tvsnd_duration = 3.094263\n\t}\n}\n";
        let out = extend_event_duration(text, "chrono_select_09_hero_3d", 4.226).unwrap();
        assert_eq!(kv3_core::read_duration(&out, "chrono_select_09_hero_3d").unwrap(), Some(4.226));
        assert!(out.contains("vsnd_files = \"sounds/vo/chrono/chrono_select_09.vsnd\"\n"), "{out}");
        assert_eq!(out.len() as i64 - text.len() as i64, "4.226".len() as i64 - "3.094263".len() as i64, "{out}");
        // Never shrinks, and a shorter clip leaves the file untouched.
        assert_eq!(extend_event_duration(text, "chrono_select_09_hero_3d", 1.0).unwrap(), text);
        assert!(extend_event_duration(text, "gone_event", 9.0).is_err());
    }

    #[test]
    fn manual_duration_used_verbatim() {
        let ev = EventCompile {
            event_name: "E".into(),
            array_key: "vsnd_files".into(),
            stock_entry: "a/stock.vsnd".into(),
            sound_folder: None,
            duration_mode: "manual".into(),
            duration_manual: Some(42.5),
            previous_owned: vec![],
            excluded: vec![],
            events_relpath: "soundevents/music.vsndevts".into(),
            adopted: vec![],
            attributes: vec![],
            create_array: false,
            extend_duration_to: None,
            songs: vec![],
        };
        let m = event_merge(&ev, "sounds/music/match_intro", Some(27.0));
        assert_eq!(m.new_duration, Some(42.5));
    }

    /// UI Master round-trip against the real toolchain: VRF-decompile a
    /// panorama style from the live pak, edit it, recompile via
    /// compile_ui_overrides. Proves decompiled sources survive
    /// resourcecompiler. Run with:
    ///   cargo test -p app --lib -- --ignored e2e_ui_override_roundtrip --nocapture
    #[test]
    #[ignore]
    fn e2e_ui_override_roundtrip() {
        let csdk = r"C:\Users\ethob\Desktop\DeadlockModding\Reduced_CSDK_12";
        let helper = r"C:\Users\ethob\Desktop\DeadlockModding\EasyIntroModder\tools\vpk-helper\dist\vpk-helper.exe";
        let pak = r"D:\SteamLibrary\steamapps\common\Deadlock\game\citadel\pak01_dir.vpk";
        if !Path::new(helper).exists() || !Path::new(pak).exists() {
            eprintln!("skipping: helper or pak missing");
            return;
        }
        let addon = "eim_ui_e2e";
        let content_root = format!(r"{csdk}\content\citadel_addons\{addon}");
        let compiled_root = format!(r"{csdk}\game\citadel_addons\{addon}");
        let _ = std::fs::remove_dir_all(&content_root);
        let _ = std::fs::remove_dir_all(&compiled_root);

        // Decompile a real style + a real layout from the live pak.
        let tmp = std::env::temp_dir().join("eim_ui_e2e_src");
        let _ = std::fs::create_dir_all(&tmp);
        let mut ui = vec![];
        for rel in ["panorama/styles/hud_paused.vcss_c", "panorama/layout/hud_paused.vxml_c"] {
            let out = tmp.join(rel.replace('/', "_"));
            crate::vpk::decompile_from_vpk(helper, pak, rel, &out.to_string_lossy())
                .expect("decompile failed");
            let mut text = std::fs::read_to_string(&out).expect("read failed");
            if rel.ends_with(".vcss_c") {
                text.push_str("\n/* eim ui e2e marker */\n");
            }
            ui.push(UiFileCompile { target_rel: rel.into(), text });
        }

        let cfg = CompileConfig {
            content_root: content_root.clone(),
            compiled_root: compiled_root.clone(),
            game_info_dir: format!(r"{csdk}\game\citadel"),
            sound_folder: "sounds/music/match_intro".into(),
            resource_compiler: format!(r"{csdk}\game\bin_tools\win64\resourcecompiler.exe"),
            ffmpeg_path: None,
            vpk_helper_path: Some(helper.into()),
            vanilla_root: r"C:\Users\ethob\Desktop\DeadlockModding\EasyIntroModder\ModFiles".into(),
            pak_path: None,
            output_dir: std::env::temp_dir().join("eim_ui_e2e_out").to_string_lossy().into_owned(),
            output_mode: "vpk".into(),
            vpk_name: "pak01_dir.vpk".into(),
            zip_output: false,
            write_encoding_txt: false,
            skip_compile: false,
            imported_mods: vec![],
            imported_mod_excludes: Default::default(),
            dynpaints: vec![],
            events: vec![],
            icon_mods: vec![],
            sound_overrides: vec![],
            effect_overrides: vec![],
            vdata_overrides: vec![],
            global_overrides: vec![],
            world_overrides: vec![],
            poster_overrides: vec![],
            hero_textures: vec![],
            mod_textures: vec![],
            model_overrides: vec![],
            digimod: None,
            ui_overrides: ui,
            credits_text: None,
            export_only: false,
        };
        let mut report = CompileReport::new();
        let (rels, dirty) =
            compile_ui_overrides(&cfg, Path::new(&content_root), Path::new(&compiled_root), &mut report)
                .expect("hard fail");
        for s in &report.steps {
            eprintln!("[{}] {} :: {}", if s.ok { "OK" } else { "FAIL" }, s.name, s.detail);
        }
        assert!(report.ok, "ui compile reported failure");
        assert!(dirty);
        assert_eq!(rels.len(), 2);
        for rel in &rels {
            assert!(Path::new(&compiled_root).join(rel).exists(), "missing {rel}");
        }
        eprintln!("both files recompiled OK");
    }

    fn e2e_base_cfg(addon: &str, out_name: &str) -> CompileConfig {
        let csdk = r"C:\Users\ethob\Desktop\DeadlockModding\Reduced_CSDK_12";
        let content_root = format!(r"{csdk}\content\citadel_addons\{addon}");
        let compiled_root = format!(r"{csdk}\game\citadel_addons\{addon}");
        let out = std::env::temp_dir().join(out_name);
        let _ = std::fs::remove_dir_all(&out);
        let _ = std::fs::remove_dir_all(&content_root);
        let _ = std::fs::remove_dir_all(&compiled_root);
        CompileConfig {
            content_root,
            compiled_root,
            game_info_dir: format!(r"{csdk}\game\citadel"),
            sound_folder: "sounds/music/match_intro".into(),
            resource_compiler: format!(r"{csdk}\game\bin_tools\win64\resourcecompiler.exe"),
            ffmpeg_path: None,
            vpk_helper_path: Some(
                r"C:\Users\ethob\Desktop\DeadlockModding\EasyIntroModder\tools\vpk-helper\dist\vpk-helper.exe".into(),
            ),
            vanilla_root: r"C:\Users\ethob\Desktop\DeadlockModding\EasyIntroModder\ModFiles".into(),
            pak_path: Some(r"D:\SteamLibrary\steamapps\common\Deadlock\game\citadel\pak01_dir.vpk".into()),
            output_dir: out.to_string_lossy().into_owned(),
            output_mode: "vpk".into(),
            vpk_name: "pak01_dir.vpk".into(),
            zip_output: false,
            write_encoding_txt: true,
            skip_compile: false,
            imported_mods: vec![],
            imported_mod_excludes: Default::default(),
            dynpaints: vec![],
            events: vec![],
            icon_mods: vec![],
            sound_overrides: vec![],
            effect_overrides: vec![],
            vdata_overrides: vec![],
            global_overrides: vec![],
            world_overrides: vec![],
            poster_overrides: vec![],
            hero_textures: vec![],
            mod_textures: vec![],
            model_overrides: vec![],
            digimod: None,
            ui_overrides: vec![],
            credits_text: None,
            export_only: false,
        }
    }

    /// Icon replacements against the LIVE game: an ability icon and a menu
    /// card (raster -> vtex_c) plus a hero name logo (-> vsvg_c) must land at
    /// their vanilla paths in the built vpk. Run after a game patch.
    #[test]
    #[ignore]
    fn e2e_icon_mods_compile_to_vanilla_paths() {
        let mut cfg = e2e_base_cfg("eim_icons_e2e_addon", "eim_icons_e2e_out");
        let png = concat!(env!("CARGO_MANIFEST_DIR"), "/icons/128x128.png");
        let targets = [
            ("panorama/images/hud/abilities/bull_charge_psd.vtex_c", 128u32, 128u32),
            ("panorama/images/main_menu/play/card_play_psd.vtex_c", 512, 512),
            ("panorama/images/heroes/hero_names/abrams.vsvg_c", 256, 128),
        ];
        cfg.icon_mods = targets
            .iter()
            .enumerate()
            .map(|(i, (t, w, h))| IconCompile {
                source_image: png.into(),
                target_vtexc: t.to_string(),
                width: *w,
                height: *h,
                hue: if i == 0 { 90.0 } else { 0.0 },
            })
            .collect();
        let report = run(&cfg);
        for s in &report.steps {
            println!("[{}] {} :: {}", if s.ok { "OK" } else { "FAIL" }, s.name, s.detail);
        }
        assert!(report.ok, "icon pipeline failed");
        let staging = Path::new(&cfg.output_dir).join("mine").join("_staging");
        for (t, _, _) in targets {
            let p = staging.join(t.replace('/', std::path::MAIN_SEPARATOR_STR));
            assert!(p.is_file(), "{t} not staged at its vanilla path ({})", p.display());
            assert!(std::fs::metadata(&p).unwrap().len() > 100, "{t} is empty");
        }
        assert!(Path::new(&cfg.output_dir).join("mine").join("pak01_dir.vpk").exists(), "vpk not produced");
    }

    /// A vanilla events copy that PREDATES the game pak is re-fetched before
    /// the merge (the 2026-09-29 "bell plays nothing" hunt found the app
    /// merging into pre-patch copies, which ship without every event the
    /// patch added). The stale copy here lacks ChinatownBell.Ring entirely;
    /// after the compile the merged file must carry it plus our track.
    #[test]
    #[ignore]
    fn e2e_stale_vanilla_events_refresh_from_pak() {
        let mut cfg = e2e_base_cfg("eim_stale_e2e_addon", "eim_stale_e2e_out");
        let csdk = r"C:\Users\ethob\Desktop\DeadlockModding\Reduced_CSDK_12";
        // Temp vanilla root: the live gameplay.vsndevts with the bell block cut
        // out, dated 2020 so it is older than any game pak.
        let vroot = std::env::temp_dir().join("eim_stale_e2e_vanilla");
        let _ = std::fs::remove_dir_all(&vroot);
        std::fs::create_dir_all(vroot.join("soundevents")).unwrap();
        let live = std::fs::read_to_string(
            concat!(env!("CARGO_MANIFEST_DIR"), "/../../ModFiles/soundevents/gameplay.vsndevts"),
        )
        .unwrap();
        let start = live.find("\tChinatownBell.Ring = ").expect("live file has the bell");
        let end = start + live[start..].find("\n\t}\n").unwrap() + 4;
        let stale_text = format!("{}{}", &live[..start], &live[end..]);
        assert!(!stale_text.contains("ChinatownBell.Ring"));
        let stale = vroot.join("soundevents").join("gameplay.vsndevts");
        std::fs::write(&stale, &stale_text).unwrap();
        let old = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_577_836_800);
        std::fs::File::options().write(true).open(&stale).unwrap().set_modified(old).unwrap();
        cfg.vanilla_root = vroot.to_string_lossy().into_owned();
        cfg.events = vec![EventCompile {
            event_name: "ChinatownBell.Ring".into(),
            array_key: "vsnd_files".into(),
            stock_entry: "sounds/gameplay/chinatown_bell_ring_01.vsnd".into(),
            sound_folder: Some("sounds/gameplay".into()),
            duration_mode: "auto".into(),
            duration_manual: None,
            previous_owned: vec![],
            excluded: vec![],
            events_relpath: "soundevents/gameplay.vsndevts".into(),
            adopted: vec![],
            attributes: vec![],
            create_array: false,
            extend_duration_to: None,
            songs: vec![SongCompile {
                sound_name: "eim_bell_e2e".into(),
                source_audio: format!(r"{csdk}\content\citadel\wunderwaffe\wunderwaffeshoot1.mp3"),
                trim_start: 0.0,
                trim_end: 1.0,
                gain_db: 0.0,
                fade_in: 0.0,
                fade_out: 0.2,
                looping: false,
                layers: vec![],
                spec: Default::default(),
                current_hash: None,
                last_compiled_hash: None,
            }],
        }];
        let report = run(&cfg);
        for s in &report.steps {
            println!("[{}] {} :: {}", if s.ok { "OK" } else { "FAIL" }, s.name, s.detail);
        }
        assert!(report.ok, "compile failed");
        assert!(
            report.steps.iter().any(|s| s.name.contains("fetch vanilla soundevents/gameplay.vsndevts") && s.detail.contains("refreshed")),
            "the stale vanilla copy was not refreshed from the pak"
        );
        let merged = std::fs::read_to_string(Path::new(&cfg.content_root).join("soundevents").join("gameplay.vsndevts")).unwrap();
        assert!(merged.contains("ChinatownBell.Ring"), "merged file lacks the bell event");
        assert!(merged.contains("eim_bell_e2e.vsnd"), "merged file lacks our track:\n{merged}");
        assert!(!report.steps.iter().any(|s| s.detail.contains("not in game")), "slot was skipped as drifted");
        // The refreshed copy is now newer than the pak: a second run must not re-fetch.
        let report2 = run(&cfg);
        assert!(report2.ok);
        assert!(!report2.steps.iter().any(|s| s.detail.contains("refreshed from the game pak")), "re-fetched although fresh");
    }

    /// The 2026-11-09 report: a voice line replaced by a clip LONGER than the
    /// original kept playing the original. Hero-select lines are also played
    /// by a pooled event in a different file (Generated.<Hero>.Hero.Pick.VO)
    /// that names the stock file, so the replacement must land AT the stock
    /// path whatever its length. The event file only gets its duration raised.
    /// Ignored: needs the CSDK toolchain, ffmpeg and the live game pak.
    ///   cargo test -p app --lib -- --ignored e2e_long_voice_line --nocapture
    #[test]
    #[ignore]
    fn e2e_long_voice_line_ships_at_the_stock_path() {
        let mut cfg = e2e_base_cfg("eim_longvo_e2e_addon", "eim_longvo_e2e_out");
        let src = std::env::temp_dir().join("eim_longvo_e2e.wav");
        let made = std::process::Command::new("ffmpeg")
            .args(["-y", "-f", "lavfi", "-i", "sine=frequency=330:duration=5"])
            .arg(&src)
            .output()
            .expect("ffmpeg");
        assert!(made.status.success(), "ffmpeg failed");
        let event = "chrono_select_09_hero_3d";
        let relpath = "soundevents/vo/generated_vo_hero_chrono.vsndevts";
        let target = "sounds/vo/chrono/chrono_select_09.vsnd";
        let vroot = std::env::temp_dir().join("eim_longvo_e2e_vanilla");
        let _ = std::fs::remove_dir_all(&vroot);
        std::fs::create_dir_all(&vroot).unwrap();
        cfg.vanilla_root = vroot.to_string_lossy().into_owned();
        cfg.sound_overrides = vec![serde_json::from_value(serde_json::json!({
            "targetRef": target,
            "sourceAudio": src.to_string_lossy(),
            "trimStart": 0.0,
            "trimEnd": 4.226,
        }))
        .expect("override config")];
        cfg.events = vec![EventCompile {
            event_name: event.into(),
            array_key: "vsnd_files".into(),
            stock_entry: String::new(),
            sound_folder: Some("sounds/vo/chrono".into()),
            duration_mode: "auto".into(),
            duration_manual: None,
            previous_owned: vec![],
            excluded: vec![],
            events_relpath: relpath.into(),
            adopted: vec![],
            attributes: vec![],
            create_array: false,
            extend_duration_to: Some(4.226),
            songs: vec![],
        }];
        let report = run(&cfg);
        for s in &report.steps {
            println!("[{}] {} :: {}", if s.ok { "OK" } else { "FAIL" }, s.name, s.detail);
        }
        assert!(report.ok, "compile failed");
        assert!(!report.steps.iter().any(|s| s.detail.contains("not in game")), "event skipped");
        let events = std::fs::read_to_string(Path::new(&cfg.content_root).join(relpath)).unwrap();
        assert_eq!(kv3_core::read_duration(&events, event).unwrap(), Some(4.226));
        assert!(events.contains(&format!("vsnd_files = \"{target}\"\n")) || events.contains(&format!("vsnd_files = \"{target}\"\r\n")), "the stock reference must stay as shipped");
        let vpk = Path::new(&cfg.output_dir).join("mine").join("pak01_dir.vpk");
        let listed = std::process::Command::new(cfg.vpk_helper_path.as_deref().unwrap())
            .arg("list")
            .arg(&vpk)
            .output()
            .expect("helper list");
        let listing = String::from_utf8_lossy(&listed.stdout).into_owned();
        println!("{listing}");
        assert!(listing.contains("sounds/vo/chrono/chrono_select_09.vsnd_c"), "audio not at the stock path");
        assert!(listing.contains("soundevents/vo/generated_vo_hero_chrono.vsndevts_c"), "event file not shipped");
    }

    /// Builds the "rainbow shield" HUD mod (2026-09-30 request, extended
    /// 10-01): the shield fill inside the health bar, the small shield bar and
    /// the shielded health / shield numbers flow through a soft rainbow; the
    /// health bar FRAME tints along while shielded (the health fill itself
    /// stays vanilla so health reads distinctly); the over-the-head shield
    /// segment on every hero carries the same rainbow; the Rejuvenator badge
    /// rocks and glows; a NEW barrier squeezes in - the segment scales up
    /// from its bottom edge, the boundary between current health and the
    /// empty bar - stacked with the rainbow flow (the game stacks animations
    /// the same way: `animation-name: KillAppear, Groove1`); shield fills
    /// ease briefly when they shrink. (A shatter flash was tried and dropped.)
    /// Readability on OTHER heroes' bars (10-01): an always-on / critical-pop
    /// HP number was tried and SCRAPPED - the engine anchors the floating
    /// damage numbers to that label (`#UnitHealthbarValue`), so any move of
    /// it drags the damage readout along, and vanilla's own hit fade-in made
    /// it noisy. Nothing in either pak touches that label now. The bar's
    /// own tick lines (`#UnitHealthbarLines .line_large/.line_small`, placed
    /// by the game at FIXED health intervals - the absolute-HP segmentation a
    /// stylesheet could never compute) are drawn bold instead of near
    /// invisible, so a tank's remaining chunks read from range.
    /// Pure panorama CSS (whole-file UI overrides of the live game's
    /// stylesheets), no textures.
    ///
    /// What Panorama actually animates smoothly, learned in game:
    /// - gradient values in keyframes do NOT interpolate (they switch);
    /// - `hue-rotation` in keyframes does not animate in the HUD;
    /// - solid `background-color`, `color`, `wash-color`, `brightness`,
    ///   transforms and `pre-transform-scale2d` interpolate per frame.
    /// So every moving colour here is a solid value: fills keep a STATIC soft
    /// shading (white tip -> light grey base) coloured by an animated
    /// `wash-color`; numbers animate solid `color` on the same timeline, so a
    /// fill's tip (white x wash) always equals the number's colour.
    /// Two paks: <repo>/output/rainbow_shield/mine/pak01_dir.vpk (shield only)
    /// and <repo>/output/rainbow_shield_hp/mine/pak01_dir.vpk (shield + the
    /// enemy-bar readability). Run with:
    ///   cargo test -p app --lib -- --ignored build_rainbow_shield_mod --nocapture
    #[test]
    #[ignore]
    fn build_rainbow_shield_mod() {
        let tmp = std::env::temp_dir().join("eim_rainbow_shield_src");
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();

        // Soft pastels around the vanilla shield cyan (fills + numbers) and a
        // deeper set of the same hues for the frame so it stays an outline.
        let pastel = ["#7ff0ff", "#9fb6ff", "#f2a8ff", "#ffb8c8", "#a8ffd4", "#7ff0ff"];
        let deep = ["#2a8a99", "#3d55a8", "#8c3d99", "#a04a60", "#3d9970", "#2a8a99"];
        let cycle = |name: &str, prop: &str, colors: &[&str]| {
            let mut out = format!("@keyframes '{name}'{{");
            let last = colors.len() - 1;
            for (i, c) in colors.iter().enumerate() {
                out.push_str(&format!("{}%{{{prop}: {c};}}", i * 100 / last));
            }
            out.push('}');
            out
        };
        let flow = |name: &str| {
            format!("animation-name: {name};animation-duration: 2.4s;animation-timing-function: ease-in-out;animation-iteration-count: infinite;")
        };
        let wash_kf = cycle("eim_rainbow_wash", "wash-color", &pastel);
        let text_kf = cycle("eim_rainbow_text", "color", &pastel);
        let frame_kf = cycle("eim_rainbow_frame", "wash-color", &deep);
        // New barrier: the segment squeezes in, scaling up from its bottom edge
        // (transform-origin 50% 100% = the top of current health), stacked
        // with the endless rainbow wash on the same panel.
        let shield_in_kf = "@keyframes 'eim_shield_in'{0%{transform: scaleY(0.05);}100%{transform: scaleY(1);}}";
        let squeeze_and_flow = "transform-origin: 50% 100%;animation-name: eim_shield_in, eim_rainbow_wash;animation-duration: 0.18s, 2.4s;animation-timing-function: ease-out, ease-in-out;animation-iteration-count: 1, infinite;";
        // Rejuvenator badge: a slow rock with a glow.
        let rejuv_kf = "@keyframes 'eim_rejuv'{0%{transform: rotateZ(-8deg);brightness: 1;}50%{transform: rotateZ(8deg);brightness: 1.7;}100%{transform: rotateZ(-8deg);brightness: 1;}}";
        // Static shading the wash colours (vertical bars: tip white; the
        // over-the-head bar is horizontal: left white).
        let shade_v = "background-color: gradient( linear, 0% 0%, 0% 100%, from( #ffffff ), to( #c9d3d8 ) );";
        let shade_h = "background-color: gradient( linear, 0% 0%, 100% 0%, from( #ffffff ), to( #c9d3d8 ) );";
        // Shield fills ease when their value changes. Short on purpose: a
        // barrier appears instantly in game, so a gain must read as instant
        // while a loss still slides down briefly (a transition cannot run
        // at different speeds per direction). A shatter from damage adds the
        // break flash on top, so expiry and shatter still read differently.
        let ease_size = "transition-property: height, width;transition-duration: 0.12s;transition-timing-function: ease-out;";

        let health_extra = format!(
            "\n/* Moonahs Mod Maker: rainbow shield v6 */\n{wash_kf}{text_kf}{frame_kf}{shield_in_kf}{rejuv_kf}\
             #shield_bar_2 .ProgressBarMiddle{{{shade_v}wash-color: #7ff0ff;{ease_size}{}}}\
             #shield_bar .ProgressBarLeft{{{shade_v}wash-color: #7ff0ff;{ease_size}{}}}\
             .HasBulletShield #shield_bar_2 .ProgressBarMiddle,.HasTechShield #shield_bar_2 .ProgressBarMiddle,.shieldActive #shield_bar_2 .ProgressBarMiddle{{{squeeze_and_flow}}}\
             .HasBulletShield #shield_bar .ProgressBarLeft,.HasTechShield #shield_bar .ProgressBarLeft,.shieldActive #shield_bar .ProgressBarLeft{{{squeeze_and_flow}}}\
             #shield_bar .progress_bar_current{{color: #7ff0ff;{}}}\
             .HasBulletShield #health_bar_frame,.HasTechShield #health_bar_frame,.shieldActive #health_bar_frame{{{}}}\
             .healthLow #health_bar_frame{{animation-name: none;}}\
             .HasRejuvenator #RejuvenatorContainer{{transform-origin: 50% 50%;{}}}\n",
            flow("eim_rainbow_wash"),
            flow("eim_rainbow_wash"),
            flow("eim_rainbow_text"),
            flow("eim_rainbow_frame"),
            flow("eim_rejuv")
        );
        let container_extra = format!(
            "\n/* Moonahs Mod Maker: rainbow shield v6 */\n{text_kf}\
             .HasBulletShield .currentHealthLabel,.HasTechShield .currentHealthLabel,.shieldActive .currentHealthLabel{{color: #7ff0ff;{}}}\
             #BulletShieldNumbers .progress_bar_current,#TechShieldNumbers .progress_bar_current{{{}}}\n",
            flow("eim_rainbow_text"),
            flow("eim_rainbow_text")
        );
        // Over-the-head bars: the shield segment on every hero. The team /
        // enemy / friend colour rules outrank a bare id, so match them too.
        let unit_shield_extra = format!(
            "\n/* Moonahs Mod Maker: rainbow shield v8 */\n{wash_kf}\
             #unit_healthbar_bullet_shield,.team1 #unit_healthbar_bullet_shield,.team2 #unit_healthbar_bullet_shield,.enemy #unit_healthbar_bullet_shield,.friend #unit_healthbar_bullet_shield{{{shade_h}wash-color: #7ff0ff;transition-property: width;transition-duration: 0.12s;transition-timing-function: ease-out;{}}}\n",
            flow("eim_rainbow_wash")
        );
        // Enemy-bar readability = only the bold tick marks (the game places
        // them at fixed health intervals; vanilla draws them nearly invisible).
        let unit_hp_extra = "/* enemy-bar readability: bold health ticks */\
             .enemy #UnitHealthbarLines .line_large{width: 3px;opacity: 1;wash-color: rgb(20, 0, 0);}\
             .enemy #UnitHealthbarLines .line_small{opacity: 0.85;wash-color: rgb(40, 0, 0);}\
             .friend #UnitHealthbarLines .line_large,.team_neutral #UnitHealthbarLines .line_large{width: 3px;opacity: 1;}\
             .friend #UnitHealthbarLines .line_small,.team_neutral #UnitHealthbarLines .line_small{opacity: 0.9;}\n".to_string();

        for (out_name, with_hp) in [("rainbow_shield", false), ("rainbow_shield_hp", true)] {
            let mut cfg = e2e_base_cfg("eim_rainbow_shield_addon", "eim_rainbow_shield_tmp");
            cfg.output_dir = format!("{}/../../output/{out_name}", env!("CARGO_MANIFEST_DIR"));
            let _ = std::fs::remove_dir_all(&cfg.output_dir);
            let helper = cfg.vpk_helper_path.clone().unwrap();
            let pak = cfg.pak_path.clone().unwrap();
            let unit_extra = if with_hp { format!("{unit_shield_extra}{unit_hp_extra}") } else { unit_shield_extra.clone() };
            let mut ui = Vec::new();
            for (rel, extra, probe) in [
                ("panorama/styles/hud_health.vcss_c", &health_extra, "#shield_bar"),
                ("panorama/styles/hud_health_container.vcss_c", &container_extra, "currentHealthLabel"),
                ("panorama/styles/unit_status_v2.vcss_c", &unit_extra, "unit_healthbar_bullet_shield"),
            ] {
                let out = tmp.join(rel.trim_end_matches("_c").replace('/', "_"));
                crate::vpk::decompile_from_vpk(&helper, &pak, rel, &out.to_string_lossy()).expect("decompile vanilla css");
                let mut text = std::fs::read_to_string(&out).expect("read css");
                assert!(text.contains(probe), "unexpected vanilla css for {rel}: no {probe}");
                text.push_str(extra);
                ui.push(UiFileCompile { target_rel: rel.into(), text });
            }
            cfg.ui_overrides = ui;

            let report = run(&cfg);
            for s in &report.steps {
                println!("[{}] {} :: {}", if s.ok { "OK" } else { "FAIL" }, s.name, s.detail);
            }
            assert!(report.ok, "rainbow shield build failed ({out_name})");
            let vpk = Path::new(&cfg.output_dir).join("mine").join("pak01_dir.vpk");
            assert!(vpk.exists(), "vpk not produced ({out_name})");
            println!("{out_name}: {}", vpk.display());
        }
    }

    /// Live sweep of the Wall Art manifest: one replacement on EVERY sheet
    /// (street posters, signs, graffiti, sigils and the hideout portrait
    /// sheets) compiled against the live pak + CSDK, checking that each
    /// material's recompiled `.vmat_c` lands at its vanilla path. Run after a
    /// game patch or a manifest regen; `EIM_SHEET=a,b` (substring match)
    /// focuses on some sheets and FAILS on any that break, the full sweep
    /// reports only.
    ///   cargo test -p app --lib -- --ignored e2e_poster_sweep_live --nocapture
    #[test]
    #[ignore]
    fn e2e_poster_sweep_live() {
        let mut cfg = e2e_base_cfg("eim_poster_sweep_addon", "eim_poster_sweep_out");
        let art = std::env::temp_dir().join("eim_poster_sweep_art.png");
        let ok = crate::procutil::quiet("ffmpeg")
            .args(["-y", "-f", "lavfi", "-i", "color=red:size=400x300", "-frames:v", "1"])
            .arg(&art)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        assert!(ok, "ffmpeg not available to generate test art");
        let manifest: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../src/data/posterManifest.json")).unwrap(),
        )
        .unwrap();
        let focus: Option<Vec<String>> = std::env::var("EIM_SHEET")
            .ok()
            .map(|v| v.split(',').map(|s| s.trim().to_lowercase()).filter(|s| !s.is_empty()).collect());
        let mut sheets: Vec<(String, Vec<String>)> = Vec::new();
        for sh in manifest["sheets"].as_array().unwrap() {
            let id = sh["id"].as_str().unwrap().to_string();
            if let Some(f) = &focus {
                if !f.iter().any(|x| id.to_lowercase().contains(x)) {
                    continue;
                }
            }
            let materials: Vec<String> = sh["materials"].as_array().unwrap().iter().map(|m| m.as_str().unwrap().to_string()).collect();
            let (sw, shh) = (sh["width"].as_u64().unwrap_or(2048) as u32, sh["height"].as_u64().unwrap_or(2048) as u32);
            // A region the game uses when there is one, else any region, else a
            // corner of the sheet (region-less sheets take custom regions).
            let posters = sh["posters"].as_array().cloned().unwrap_or_default();
            let pick = posters
                .iter()
                .find(|p| !p["unused"].as_bool().unwrap_or(false))
                .or_else(|| posters.first());
            let (x, y, w, h, cov) = match pick {
                Some(p) => (
                    p["x"].as_u64().unwrap_or(0) as u32,
                    p["y"].as_u64().unwrap_or(0) as u32,
                    p["w"].as_u64().unwrap_or(64) as u32,
                    p["h"].as_u64().unwrap_or(64) as u32,
                    p["alphaCoverage"].as_f64().unwrap_or(1.0) as f32,
                ),
                None => (0, 0, 256.min(sw), 256.min(shh), 1.0),
            };
            cfg.poster_overrides.push(PosterCompile {
                sheet_id: id.clone(),
                materials: materials.clone(),
                label: format!("sweep {id}"),
                x,
                y,
                w,
                h,
                alpha_coverage: cov,
                source_image: art.to_string_lossy().into_owned(),
                fit: "cover".into(),
                rotation: 0,
                erase: false,
                current_hash: None,
                last_compiled_hash: None,
            });
            sheets.push((id, materials));
        }
        assert!(!sheets.is_empty(), "no sheets matched");
        let report = run(&cfg);
        for s in report.steps.iter().filter(|s| !s.ok) {
            println!("[FAIL] {} :: {}", s.name, s.detail.chars().take(300).collect::<String>());
        }
        let staging = Path::new(&cfg.output_dir).join("mine").join("_staging");
        let mut broken: Vec<String> = Vec::new();
        for (id, materials) in &sheets {
            let missing: Vec<&String> = materials
                .iter()
                .filter(|m| !staging.join(format!("{m}_c").replace('/', std::path::MAIN_SEPARATOR_STR)).is_file())
                .collect();
            if !missing.is_empty() {
                broken.push(format!("{id}: no compiled {}", missing.iter().map(|m| m.as_str()).collect::<Vec<_>>().join(", ")));
            }
        }
        println!("--- {} sheet(s) compiled, {} broken", sheets.len(), broken.len());
        for b in &broken {
            println!("  {b}");
        }
        if focus.is_some() {
            assert!(broken.is_empty(), "sheets failed: {broken:?}");
        }
    }

    /// Full end-to-end pipeline against the local CSDK + ffmpeg + ValvePak.
    /// Ignored by default (needs the machine-specific toolchain). Run with:
    ///   cargo test -p app --lib -- --ignored e2e_real_compile_to_vpk --nocapture
    #[test]
    #[ignore]
    fn e2e_real_compile_to_vpk() {
        let csdk = r"C:\Users\ethob\Desktop\DeadlockModding\Reduced_CSDK_12";
        let addon = "eim_e2e_addon";
        let content_root = format!(r"{csdk}\content\citadel_addons\{addon}");
        let compiled_root = format!(r"{csdk}\game\citadel_addons\{addon}");
        let out = std::env::temp_dir().join("eim_e2e_out");
        let _ = std::fs::remove_dir_all(&out);
        let _ = std::fs::remove_dir_all(&content_root);
        let _ = std::fs::remove_dir_all(&compiled_root);

        let cfg = CompileConfig {
            content_root: content_root.clone(),
            compiled_root: compiled_root.clone(),
            game_info_dir: format!(r"{csdk}\game\citadel"),
            sound_folder: "sounds/music/match_intro".into(),
            resource_compiler: format!(r"{csdk}\game\bin_tools\win64\resourcecompiler.exe"),
            ffmpeg_path: None,
            vpk_helper_path: Some(
                r"C:\Users\ethob\Desktop\DeadlockModding\EasyIntroModder\tools\vpk-helper\bin\Release\net10.0\vpk-helper.dll".into(),
            ),
            vanilla_root:
                r"C:\Users\ethob\Desktop\DeadlockModding\EasyIntroModder\ModFiles".into(),
            pak_path: None,
            output_dir: out.to_string_lossy().into_owned(),
            output_mode: "vpk".into(),
            vpk_name: "pak01_dir.vpk".into(),
            zip_output: false,
            write_encoding_txt: true,
            skip_compile: false,
            imported_mods: vec![],
            imported_mod_excludes: Default::default(),
            dynpaints: vec![],
            events: vec![EventCompile {
                event_name: "Music.MatchIntro.MatchStart.King".into(),
                array_key: "vsnd_files".into(),
                stock_entry: "sounds/music/match_intro/music_match_intro_king_160bpm.vsnd".into(),
                sound_folder: None,
                duration_mode: "auto".into(),
                duration_manual: None,
                previous_owned: vec![],
                excluded: vec![],
                events_relpath: "soundevents/music.vsndevts".into(),
                adopted: vec![],
                attributes: vec![],
                create_array: false,
                extend_duration_to: None,
                songs: vec![SongCompile {
                    sound_name: "eim_e2e".into(),
                    source_audio: format!(r"{csdk}\content\citadel\wunderwaffe\wunderwaffeshoot1.mp3"),
                    trim_start: 0.0,
                    trim_end: 2.0,
                    gain_db: 6.0,
                    fade_in: 0.0,
                    fade_out: 1.0,
                    looping: true,
                    layers: vec![],
                    spec: Default::default(),
                    current_hash: None,
                    last_compiled_hash: None,
                }],
            }],
            icon_mods: vec![],
            sound_overrides: vec![],
            effect_overrides: vec![],
            vdata_overrides: vec![],
            global_overrides: vec![],
            world_overrides: vec![],
            poster_overrides: vec![],
            hero_textures: vec![],
            mod_textures: vec![],
            model_overrides: vec![],
            digimod: None,
            ui_overrides: vec![],
            credits_text: None,
            export_only: false,
        };

        let report = run(&cfg);
        for s in &report.steps {
            println!("[{}] {} :: {}", if s.ok { "OK" } else { "FAIL" }, s.name, s.detail);
        }

        // Assertions
        assert!(report.ok, "pipeline failed");
        let vpk = out.join("mine").join("pak01_dir.vpk");
        assert!(vpk.exists(), "vpk not produced");
        let vsnd_c = compiled_root_path(&cfg).join("sounds/music/match_intro/eim_e2e.vsnd_c");
        assert!(vsnd_c.exists(), "vsnd_c not produced");
        let events_c = compiled_root_path(&cfg).join("soundevents/music.vsndevts_c");
        assert!(events_c.exists(), "vsndevts_c not produced");
        let merged = std::fs::read_to_string(
            Path::new(&cfg.content_root).join("soundevents/music.vsndevts"),
        )
        .unwrap();
        assert!(merged.contains("sounds/music/match_intro/eim_e2e.vsnd"));

        // Cleanup test artifacts (whole addon dirs + temp).
        let _ = std::fs::remove_dir_all(&content_root);
        let _ = std::fs::remove_dir_all(&compiled_root);
        let _ = std::fs::remove_dir_all(&out);
    }

    fn compiled_root_path(cfg: &CompileConfig) -> std::path::PathBuf {
        std::path::PathBuf::from(&cfg.compiled_root)
    }

    /// Real-toolchain check of a soundstack-default slot: the Rift capture
    /// loop's `vsnd_files_blocked` layer gets a two-track pool merged into an
    /// event that has NO arrays in vanilla (the merge creates it), the CSDK
    /// compiles the events file, and the array survives into the compiled
    /// `.vsndevts_c` (decompiled back out of the packed vpk). Needs the CSDK,
    /// ffmpeg, the helper and the app's live vanilla cache.
    ///   cargo test -p app --lib -- --ignored e2e_rift_layer_pool --nocapture
    #[test]
    #[ignore]
    fn e2e_rift_layer_pool_compiles() {
        let csdk = r"C:\Users\ethob\Desktop\DeadlockModding\Reduced_CSDK_12";
        let helper = r"C:\Users\ethob\Desktop\DeadlockModding\EasyIntroModder\tools\vpk-helper\dist\vpk-helper.exe";
        let Some(appdata) = std::env::var_os("APPDATA") else {
            return;
        };
        let vanilla = std::path::PathBuf::from(appdata)
            .join("com.digiphoenix.deadlock-intro-tool")
            .join("vanilla");
        let music = vanilla.join("soundevents").join("music.vsndevts");
        let compiler = format!(r"{csdk}\game\bin_tools\win64\resourcecompiler.exe");
        if !Path::new(&compiler).exists() || !Path::new(helper).exists() || !music.exists() {
            eprintln!("skipping: CSDK / helper / vanilla cache missing");
            return;
        }
        let base_text = std::fs::read_to_string(&music).unwrap();
        assert!(
            kv3_core::read_event_array(&base_text, "Music.Koth.Capture.Lp", "vsnd_files_blocked")
                .is_err(),
            "vanilla unexpectedly carries the layer array - the test premise changed"
        );

        let addon = "eim_rift_e2e_addon";
        let content_root = format!(r"{csdk}\content\citadel_addons\{addon}");
        let compiled_root = format!(r"{csdk}\game\citadel_addons\{addon}");
        let out = std::env::temp_dir().join("eim_rift_e2e_out");
        let _ = std::fs::remove_dir_all(&out);
        let _ = std::fs::remove_dir_all(&content_root);
        let _ = std::fs::remove_dir_all(&compiled_root);

        let song = |name: &str| SongCompile {
            sound_name: name.into(),
            source_audio: format!(r"{csdk}\content\citadel\wunderwaffe\wunderwaffeshoot1.mp3"),
            trim_start: 0.0,
            trim_end: 1.5,
            gain_db: 0.0,
            fade_in: 0.0,
            fade_out: 0.2,
            looping: true,
            layers: vec![],
            spec: Default::default(),
            current_hash: None,
            last_compiled_hash: None,
        };
        let cfg = CompileConfig {
            content_root: content_root.clone(),
            compiled_root: compiled_root.clone(),
            game_info_dir: format!(r"{csdk}\game\citadel"),
            sound_folder: "sounds/music/rift".into(),
            resource_compiler: compiler,
            ffmpeg_path: None,
            vpk_helper_path: Some(helper.into()),
            vanilla_root: vanilla.to_string_lossy().into_owned(),
            pak_path: None,
            output_dir: out.to_string_lossy().into_owned(),
            output_mode: "vpk".into(),
            vpk_name: "pak01_dir.vpk".into(),
            zip_output: false,
            write_encoding_txt: true,
            skip_compile: false,
            imported_mods: vec![],
            imported_mod_excludes: Default::default(),
            dynpaints: vec![],
            events: vec![EventCompile {
                event_name: "Music.Koth.Capture.Lp".into(),
                array_key: "vsnd_files_blocked".into(),
                stock_entry: "sounds/music/music_koth_capture_block_160bpm.vsnd".into(),
                sound_folder: None,
                duration_mode: "auto".into(),
                duration_manual: None,
                previous_owned: vec![],
                excluded: vec![],
                events_relpath: "soundevents/music.vsndevts".into(),
                adopted: vec![],
                attributes: vec![],
                create_array: true,
                extend_duration_to: None,
                songs: vec![song("eim_rift_a"), song("eim_rift_b")],
            }],
            icon_mods: vec![],
            sound_overrides: vec![],
            effect_overrides: vec![],
            vdata_overrides: vec![],
            global_overrides: vec![],
            world_overrides: vec![],
            poster_overrides: vec![],
            hero_textures: vec![],
            mod_textures: vec![],
            model_overrides: vec![],
            digimod: None,
            ui_overrides: vec![],
            credits_text: None,
            export_only: false,
        };

        let report = run(&cfg);
        for s in &report.steps {
            println!(
                "[{}] {} :: {}",
                if s.ok { "OK" } else { "FAIL" },
                s.name,
                s.detail
            );
        }
        assert!(report.ok, "pipeline failed");
        // The merge step must report the slot applied, not "skipped ... not in game".
        assert!(
            report
                .steps
                .iter()
                .any(|s| s.name.contains("merge soundevents/music.vsndevts")
                    && s.detail.starts_with("1 slot(s)")
                    && !s.detail.contains("skipped")),
            "merge step did not apply the stack-default slot"
        );
        for n in ["eim_rift_a", "eim_rift_b"] {
            assert!(
                compiled_root_path(&cfg)
                    .join(format!("sounds/music/rift/{n}.vsnd_c"))
                    .exists(),
                "{n}.vsnd_c"
            );
        }
        // Source text: array created with the stack default first.
        let merged = std::fs::read_to_string(
            Path::new(&cfg.content_root).join("soundevents/music.vsndevts"),
        )
        .unwrap();
        let v = kv3_core::read_event_array(&merged, "Music.Koth.Capture.Lp", "vsnd_files_blocked")
            .unwrap();
        assert_eq!(
            v.entries,
            vec![
                "sounds/music/music_koth_capture_block_160bpm.vsnd",
                "sounds/music/rift/eim_rift_a.vsnd",
                "sounds/music/rift/eim_rift_b.vsnd"
            ]
        );
        // Everything outside the event is vanilla: the file only grew by the array.
        let tail = base_text.find("	Stinger.Koth.Announce").unwrap();
        assert!(
            merged.ends_with(&base_text[tail..]),
            "bytes after the event changed"
        );
        assert!(merged.contains("type = \"citadel_music_koth_capture\""));
        // Compiled: decompile the events file back out of the packed vpk and
        // make sure resourcecompiler kept the new array intact.
        let vpk = out.join("mine").join("pak01_dir.vpk");
        assert!(vpk.exists(), "vpk not produced");
        let back = out.join("music_back.vsndevts");
        crate::vpk::decompile_from_vpk(
            helper,
            &vpk.to_string_lossy(),
            "soundevents/music.vsndevts_c",
            &back.to_string_lossy(),
        )
        .expect("decompile compiled events");
        let back_text = std::fs::read_to_string(&back).unwrap();
        let vb =
            kv3_core::read_event_array(&back_text, "Music.Koth.Capture.Lp", "vsnd_files_blocked")
                .unwrap();
        assert_eq!(
            vb.entries, v.entries,
            "compiled events lost the layer array"
        );
        // The sibling layers are untouched (no arrays invented for them).
        assert!(kv3_core::read_event_array(
            &back_text,
            "Music.Koth.Capture.Lp",
            "vsnd_files_contest"
        )
        .is_err());
        eprintln!("rift layer pool OK: {:?}", vb.entries);

        let _ = std::fs::remove_dir_all(&content_root);
        let _ = std::fs::remove_dir_all(&compiled_root);
        let _ = std::fs::remove_dir_all(&out);
    }

    /// Real VFX-recolor pipeline: decompile Curse's particle from the pak,
    /// hue-shift it, recompile, pack. Run with:
    /// Real-toolchain Easy Compile: a generated PNG becomes a .vtex_c and a
    /// generated WAV becomes a .vsnd_c, both landing in the output folder.
    ///   cargo test -p app --lib -- --ignored e2e_easy_compile --nocapture
    #[test]
    #[ignore]
    fn e2e_easy_compile() {
        let csdk = r"C:\Users\ethob\Desktop\DeadlockModding\Reduced_CSDK_12";
        // The bundled tools copy moves around; fall back to PATH ffmpeg.
        let ffmpeg_bundled = r"C:\Users\ethob\Desktop\DeadlockModding\EIM_Tools\ffmpeg\ffmpeg.exe";
        let ffmpeg = if Path::new(ffmpeg_bundled).exists() { ffmpeg_bundled } else { "ffmpeg" };
        let ffmpeg_ok = crate::procutil::quiet(ffmpeg)
            .arg("-version")
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        let compiler = format!(r"{csdk}\game\bin_tools\win64\resourcecompiler.exe");
        if !Path::new(&compiler).exists() || !ffmpeg_ok {
            eprintln!("skipping: CSDK or ffmpeg missing");
            return;
        }
        let addon = "eim_easy_e2e_addon";
        let tmp = std::env::temp_dir().join("eim_easy_e2e");
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        // Generate a source image + audio with ffmpeg (no fixtures needed).
        let png = tmp.join("Easy Test Image.png");
        let wav = tmp.join("easy_test_tone.wav");
        assert!(crate::procutil::quiet(ffmpeg)
            .args(["-y", "-f", "lavfi", "-i", "color=c=red:s=64x64:d=1", "-frames:v", "1"])
            .arg(&png)
            .output()
            .unwrap()
            .status
            .success());
        assert!(crate::procutil::quiet(ffmpeg)
            .args(["-y", "-f", "lavfi", "-i", "sine=frequency=440:duration=1"])
            .arg(&wav)
            .output()
            .unwrap()
            .status
            .success());

        let out_dir = tmp.join("out");
        let req = EasyCompileReq {
            content_root: format!(r"{csdk}\content\citadel_addons\{addon}"),
            compiled_root: format!(r"{csdk}\game\citadel_addons\{addon}"),
            game_info_dir: format!(r"{csdk}\game\citadel"),
            resource_compiler: compiler,
            ffmpeg_path: Some(ffmpeg.into()),
            files: vec![
                png.to_string_lossy().into_owned(),
                wav.to_string_lossy().into_owned(),
                tmp.join("missing.png").to_string_lossy().into_owned(),
            ],
            out_dir: out_dir.to_string_lossy().into_owned(),
            vtex_source: false,
        };
        let res = easy_compile_blocking(&req).expect("easy compile should run");
        for r in &res {
            eprintln!("{} -> {:?} {:?}", r.input, r.output, r.error);
        }
        assert_eq!(res.len(), 3);
        let img = &res[0];
        assert!(img.error.is_none(), "image failed: {:?}", img.error);
        let img_out = img.output.as_ref().expect("image output");
        assert!(img_out.ends_with("easy_test_image_png.vtex_c"), "got {img_out}");
        assert!(std::fs::metadata(img_out).unwrap().len() > 100);
        let snd = &res[1];
        assert!(snd.error.is_none(), "audio failed: {:?}", snd.error);
        let snd_out = snd.output.as_ref().expect("audio output");
        assert!(snd_out.ends_with("easy_test_tone.vsnd_c"), "got {snd_out}");
        assert!(std::fs::metadata(snd_out).unwrap().len() > 100);
        assert!(res[2].error.is_some(), "missing file must report an error");

        // Vtex-source mode: pngs become a real .vtex source + compiled
        // .vtex_c, with the sources copied beside the output. The second
        // image is deliberately non-power-of-two: world textures hard-fail
        // GenerateMips on those, so the pipeline must rescale it.
        let npot = tmp.join("easy npot.png");
        assert!(crate::procutil::quiet(ffmpeg)
            .args(["-y", "-f", "lavfi", "-i", "color=c=blue:s=100x60:d=1", "-frames:v", "1"])
            .arg(&npot)
            .output()
            .unwrap()
            .status
            .success());
        let out2 = tmp.join("out_vtex");
        let req2 = EasyCompileReq {
            files: vec![
                png.to_string_lossy().into_owned(),
                npot.to_string_lossy().into_owned(),
            ],
            out_dir: out2.to_string_lossy().into_owned(),
            vtex_source: true,
            ..req
        };
        let res2 = easy_compile_blocking(&req2).expect("vtex-source run");
        for r in &res2 {
            eprintln!("{} -> {:?} {:?}", r.input, r.output, r.error);
        }
        let img2 = &res2[0];
        assert!(img2.error.is_none(), "vtex-source image failed: {:?}", img2.error);
        let out_c = img2.output.as_ref().expect("vtex_c output");
        assert!(out_c.ends_with("easy_test_image.vtex_c"), "got {out_c}");
        assert!(std::fs::metadata(out_c).unwrap().len() > 100);
        assert!(
            img2.extras.iter().any(|e| e.ends_with(".vtex"))
                && img2.extras.iter().any(|e| e.ends_with(".png")),
            "sources must ride along: {:?}",
            img2.extras
        );
        let vtex_src = img2.extras.iter().find(|e| e.ends_with(".vtex")).unwrap();
        assert!(std::fs::read_to_string(vtex_src).unwrap().contains("CDmeVtex"));
        let img3 = &res2[1];
        assert!(img3.error.is_none(), "npot image failed: {:?}", img3.error);
        let npot_png = img3.extras.iter().find(|e| e.ends_with(".png")).expect("npot staged png");
        assert_eq!(png_dims(Path::new(npot_png)), Some((128, 64)), "must rescale to pow2");
    }

    #[test]
    fn nearest_pow2_rounds_sanely() {
        assert_eq!(nearest_pow2(1), 1);
        assert_eq!(nearest_pow2(64), 64);
        assert_eq!(nearest_pow2(100), 128);
        assert_eq!(nearest_pow2(586), 512);
        assert_eq!(nearest_pow2(624), 512);
        assert_eq!(nearest_pow2(800), 1024);
        assert_eq!(nearest_pow2(9000), 4096);
    }

    #[test]
    fn vtex_source_writes_the_dmx_template() {
        let dir = std::env::temp_dir().join("eim_vtex_src_test");
        std::fs::create_dir_all(&dir).unwrap();
        let dest = dir.join("t.vtex");
        write_vtex_source(&dest, "eim_easy/t.png").unwrap();
        let body = std::fs::read_to_string(&dest).unwrap();
        assert!(body.starts_with("<!-- dmx encoding keyvalues2_noids 1 format vtex 1 -->"));
        assert!(body.contains("\"CDmeVtex\""));
        assert!(body.contains("\"m_fileName\" \"string\" \"eim_easy/t.png\""));
        assert!(body.contains("DXT5"));
    }

    ///   cargo test -p app --lib -- --ignored e2e_recolor_particle --nocapture
    #[test]
    #[ignore]
    fn e2e_recolor_particle() {
        let csdk = r"C:\Users\ethob\Desktop\DeadlockModding\Reduced_CSDK_12";
        let addon = "eim_fx_e2e_addon";
        let content_root = format!(r"{csdk}\content\citadel_addons\{addon}");
        let compiled_root = format!(r"{csdk}\game\citadel_addons\{addon}");
        let out = std::env::temp_dir().join("eim_fx_e2e_out");
        let _ = std::fs::remove_dir_all(&out);
        let _ = std::fs::remove_dir_all(&content_root);
        let _ = std::fs::remove_dir_all(&compiled_root);

        let mut cfg = CompileConfig {
            content_root: content_root.clone(),
            compiled_root: compiled_root.clone(),
            game_info_dir: format!(r"{csdk}\game\citadel"),
            sound_folder: "sounds/music/match_intro".into(),
            resource_compiler: format!(r"{csdk}\game\bin_tools\win64\resourcecompiler.exe"),
            ffmpeg_path: None,
            vpk_helper_path: Some(
                r"C:\Users\ethob\Desktop\DeadlockModding\EasyIntroModder\tools\vpk-helper\dist\vpk-helper.exe".into(),
            ),
            vanilla_root: r"C:\Users\ethob\Desktop\DeadlockModding\EasyIntroModder\ModFiles".into(),
            pak_path: Some(
                r"D:\SteamLibrary\steamapps\common\Deadlock\game\citadel\pak01_dir.vpk".into(),
            ),
            output_dir: out.to_string_lossy().into_owned(),
            output_mode: "vpk".into(),
            vpk_name: "pak01_dir.vpk".into(),
            zip_output: false,
            write_encoding_txt: true,
            skip_compile: false,
            imported_mods: vec![],
            imported_mod_excludes: Default::default(),
            dynpaints: vec![],
            events: vec![],
            icon_mods: vec![],
            sound_overrides: vec![],
            effect_overrides: vec![EffectCompile {
                target_ref: "particles/abilities/aoe_silence_cast_energy.vpcf".into(),
                hue: 150.0,
                saturation: 1.0,
                mode: "static".into(),
                driver: None,
                gradient_stops: None,
                cycle_secs: None,
                current_hash: Some("h1".into()),
                last_compiled_hash: None,
            }],
            vdata_overrides: vec![],
            global_overrides: vec![],
            world_overrides: vec![],
            poster_overrides: vec![],
            hero_textures: vec![],
            mod_textures: vec![],
            model_overrides: vec![],
            digimod: None,
            ui_overrides: vec![],
            credits_text: None,
            export_only: false,
        };

        let report = run(&cfg);
        for s in &report.steps {
            println!("[{}] {} :: {}", if s.ok { "OK" } else { "FAIL" }, s.name, s.detail);
        }
        assert!(report.ok, "effect pipeline failed");

        let vpcf_c = Path::new(&compiled_root)
            .join("particles/abilities/aoe_silence_cast_energy.vpcf_c");
        assert!(vpcf_c.exists(), "recolored vpcf_c not produced");
        // The recolored source must differ from vanilla purple at the color lines.
        let src = std::fs::read_to_string(
            Path::new(&content_root).join("particles/abilities/aoe_silence_cast_energy.vpcf"),
        )
        .unwrap();
        assert!(!src.contains("[ 198, 141, 227, 255 ]"), "color was not recolored");
        let vpk = out.join("mine").join("pak01_dir.vpk");
        assert!(vpk.exists(), "vpk not produced");

        // Second run with matching hashes should skip the recompile (up-to-date).
        cfg.effect_overrides[0].last_compiled_hash = Some("h1".into());
        let report2 = run(&cfg);
        assert!(report2.steps.iter().any(|s| s.detail.contains("unchanged")));

        let _ = std::fs::remove_dir_all(&content_root);
        let _ = std::fs::remove_dir_all(&compiled_root);
        let _ = std::fs::remove_dir_all(&out);
    }

    #[test]
    fn vmat_texture_refs_parses_layered_and_plain() {
        let text = "\"Layer0\"\n{\n\t\"shader\"\t\"citadel_overlay.vfx\"\n\t\"TextureColor\"\t\"materials/overlays/a_color.png\"\n\t\"TextureColor1\"\t\"materials/overlays/b_color.png\"\n\t\"TextureTranslucency\"\t\"materials/overlays/a_trans.png\"\n\t\"TextureTintMask\"\t\"[1.000000 1.000000 1.000000 0.000000]\"\n}\n";
        let refs = vmat_texture_refs(text);
        assert_eq!(
            refs,
            vec![
                ("TextureColor".to_string(), "materials/overlays/a_color.png".to_string()),
                ("TextureColor1".to_string(), "materials/overlays/b_color.png".to_string()),
                ("TextureTranslucency".to_string(), "materials/overlays/a_trans.png".to_string()),
            ]
        );
    }

    /// The Material panel's writer: replaces an existing `"key"\t"value"`
    /// line in place, adds a missing one before the layer's closing brace,
    /// and leaves every other byte alone (the helper's text form, tabs and
    /// all - this is the shape the astro_barrel material decompiles to).
    #[test]
    fn apply_material_look_sets_and_replaces_params() {
        let text = "\"Layer0\"\n{\n\t\"shader\"\t\"pbr.vfx\"\n\t\"F_USE_NPR_LIGHTING\"\t\"1\"\n\t\"g_vColorTint1\"\t\"[1.000000 1.000000 1.000000 0.000000]\"\n\t\"TextureColor1\"\t\"models/x/materials/x_color.png\"\n}\n";
        let look = MaterialLook {
            tint: Some([1.0, 0.25, 0.0]),
            glow: Some(GlowLook { scale: 5.0, tint: [1.0, 0.0, 0.0], whole_material: true }),
            outline: Some(OutlineLook { color: [0.0, 1.0, 0.0], thickness: Some(0.6) }),
        };
        let out = apply_material_look(text, &look);
        // Replaced in place (still one tint line, at its old spot).
        assert_eq!(out.matches("g_vColorTint1").count(), 1);
        assert!(out.contains("\t\"g_vColorTint1\"\t\"[1.000000 0.250000 0.000000 0.000000]\""));
        assert!(out.find("g_vColorTint1").unwrap() < out.find("TextureColor1").unwrap());
        // Added before the closing brace, switches as plain "1".
        for needle in [
            "\t\"F_SELF_ILLUM\"\t\"1\"",
            "\t\"g_flSelfIllumScale1\"\t\"5.000\"",
            "\t\"g_vSelfIllumTint1\"\t\"[1.000000 0.000000 0.000000 0.000000]\"",
            "\t\"TextureSelfIllumMask1\"\t\"[1.000000 1.000000 1.000000 0.000000]\"",
            "\t\"F_SOLID_COLOR_OUTLINE\"\t\"1\"",
            "\t\"g_vSolidOutlineTint\"\t\"[0.000000 1.000000 0.000000 0.000000]\"",
            "\t\"F_OVERRIDE_NPR_OUTLINE\"\t\"1\"",
            "\t\"g_flOverrideNprOutlineThickness\"\t\"0.600\"",
        ] {
            assert!(out.contains(needle), "missing {needle}\n{out}");
        }
        assert!(out.trim_end().ends_with('}'));
        // Untouched lines survive byte for byte.
        assert!(out.contains("\t\"F_USE_NPR_LIGHTING\"\t\"1\"\n"));
        assert!(out.contains("\t\"TextureColor1\"\t\"models/x/materials/x_color.png\"\n"));
        // An empty look changes nothing.
        assert_eq!(apply_material_look(text, &MaterialLook::default()), text);
        // CRLF input keeps CRLF.
        let crlf = text.replace('\n', "\r\n");
        let out2 = set_vmat_param(&crlf, "g_flSelfIllumScale1", "2.000");
        assert!(out2.contains("\r\n\t\"g_flSelfIllumScale1\"\t\"2.000\"\r\n}"));
    }

    #[test]
    fn strip_compiled_textures_removes_block_only() {
        let text = "\"Layer0\"\n{\n\t\"TextureColor\"\t\"materials/x.png\"\n\t\"Compiled Textures\"\n\t{\n\t\t\"g_tColor\"\t\"materials/x_psd_1234.vtex\"\n\t}\n}\n";
        let out = strip_compiled_textures(text);
        assert!(!out.contains("Compiled Textures"));
        assert!(!out.contains("g_tColor"));
        assert!(out.contains("\"TextureColor\"\t\"materials/x.png\""));
        assert!(out.trim_end().ends_with('}'));
    }

    /// Real poster-replacement pipeline: decompile the bodega atlas material
    /// from the pak, composite a generated test image into the Black Cauldron
    /// rect, recompile, pack. Run with:
    ///   cargo test -p app --lib -- --ignored e2e_poster_replace --nocapture
    #[test]
    #[ignore]
    fn e2e_poster_replace() {
        let csdk = r"C:\Users\ethob\Desktop\DeadlockModding\Reduced_CSDK_12";
        let addon = "eim_poster_e2e_addon";
        let content_root = format!(r"{csdk}\content\citadel_addons\{addon}");
        let compiled_root = format!(r"{csdk}\game\citadel_addons\{addon}");
        let out = std::env::temp_dir().join("eim_poster_e2e_out");
        let _ = std::fs::remove_dir_all(&out);
        let _ = std::fs::remove_dir_all(&content_root);
        let _ = std::fs::remove_dir_all(&compiled_root);

        // Generate a small test source image with ffmpeg.
        let art = std::env::temp_dir().join("eim_poster_e2e_art.png");
        let ok = crate::procutil::quiet("ffmpeg")
            .args(["-y", "-f", "lavfi", "-i", "color=red:size=400x300", "-frames:v", "1"])
            .arg(&art)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        assert!(ok, "ffmpeg not available to generate test art");

        let mut cfg = CompileConfig {
            content_root: content_root.clone(),
            compiled_root: compiled_root.clone(),
            game_info_dir: format!(r"{csdk}\game\citadel"),
            sound_folder: "sounds/music/match_intro".into(),
            resource_compiler: format!(r"{csdk}\game\bin_tools\win64\resourcecompiler.exe"),
            ffmpeg_path: None,
            vpk_helper_path: Some(
                r"C:\Users\ethob\Desktop\DeadlockModding\EasyIntroModder\tools\vpk-helper\bin\Release\net10.0\vpk-helper.dll".into(),
            ),
            vanilla_root: r"C:\Users\ethob\Desktop\DeadlockModding\EasyIntroModder\ModFiles".into(),
            pak_path: Some(
                r"D:\SteamLibrary\steamapps\common\Deadlock\game\citadel\pak01_dir.vpk".into(),
            ),
            output_dir: out.to_string_lossy().into_owned(),
            output_mode: "vpk".into(),
            vpk_name: "pak01_dir.vpk".into(),
            zip_output: false,
            write_encoding_txt: true,
            skip_compile: false,
            imported_mods: vec![],
            imported_mod_excludes: Default::default(),
            dynpaints: vec![],
            events: vec![],
            icon_mods: vec![],
            sound_overrides: vec![],
            effect_overrides: vec![],
            vdata_overrides: vec![],
            global_overrides: vec![],
            world_overrides: vec![],
            digimod: None,
            ui_overrides: vec![],
            credits_text: None,
            export_only: false,
            poster_overrides: vec![PosterCompile {
                sheet_id: "posters_bodega_comp1".into(),
                materials: vec!["materials/overlays/posters_bodega_comp1.vmat".into()],
                label: "black cauldron (e2e)".into(),
                x: 1081,
                y: 1555,
                w: 967,
                h: 493,
                alpha_coverage: 1.0,
                source_image: art.to_string_lossy().into_owned(),
                fit: "cover".into(),
                rotation: 0,
                erase: false,
                current_hash: Some("p1".into()),
                last_compiled_hash: None,
            }],
            hero_textures: vec![],
            mod_textures: vec![],
            model_overrides: vec![],
        };

        let report = run(&cfg);
        for s in &report.steps {
            println!("[{}] {} :: {}", if s.ok { "OK" } else { "FAIL" }, s.name, s.detail);
        }
        assert!(report.ok, "poster pipeline failed");

        let vmat_c = Path::new(&compiled_root).join("materials/overlays/posters_bodega_comp1.vmat_c");
        assert!(vmat_c.exists(), "vmat_c not produced");
        let overlays = Path::new(&compiled_root).join("materials/overlays");
        let has_vtex = std::fs::read_dir(&overlays).unwrap().flatten().any(|e| {
            let n = e.file_name().to_string_lossy().to_string();
            n.starts_with("posters_bodega_comp1") && n.ends_with(".vtex_c")
        });
        assert!(has_vtex, "sheet vtex_c not produced");
        // The stripped source vmat must have no Compiled Textures block left.
        let src = std::fs::read_to_string(
            Path::new(&content_root).join("materials/overlays/posters_bodega_comp1.vmat"),
        )
        .unwrap();
        assert!(!src.contains("Compiled Textures"));
        let vpk = out.join("mine").join("pak01_dir.vpk");
        assert!(vpk.exists(), "vpk not produced");

        // Second run with matching hashes should skip (up-to-date) but still
        // stage the previously produced files.
        cfg.poster_overrides[0].last_compiled_hash = Some("p1".into());
        let report2 = run(&cfg);
        assert!(report2.ok, "second run failed");
        assert!(report2
            .steps
            .iter()
            .any(|s| s.name.contains("posters up to date")));

        let _ = std::fs::remove_dir_all(&content_root);
        let _ = std::fs::remove_dir_all(&compiled_root);
        let _ = std::fs::remove_dir_all(&out);
        let _ = std::fs::remove_file(&art);
    }

    /// Real hero skin-texture pipeline: decompile Abrams' upper-body material
    /// from the pak, hue-rotate the color map, recompile, pack. Run with:
    ///   cargo test -p app --lib -- --ignored e2e_hero_texture --nocapture
    #[test]
    #[ignore]
    fn e2e_hero_texture() {
        let csdk = r"C:\Users\ethob\Desktop\DeadlockModding\Reduced_CSDK_12";
        let addon = "eim_herotex_e2e_addon";
        let content_root = format!(r"{csdk}\content\citadel_addons\{addon}");
        let compiled_root = format!(r"{csdk}\game\citadel_addons\{addon}");
        let out = std::env::temp_dir().join("eim_herotex_e2e_out");
        let _ = std::fs::remove_dir_all(&out);
        let _ = std::fs::remove_dir_all(&content_root);
        let _ = std::fs::remove_dir_all(&compiled_root);

        let mut cfg = CompileConfig {
            content_root: content_root.clone(),
            compiled_root: compiled_root.clone(),
            game_info_dir: format!(r"{csdk}\game\citadel"),
            sound_folder: "sounds/music/match_intro".into(),
            resource_compiler: format!(r"{csdk}\game\bin_tools\win64\resourcecompiler.exe"),
            ffmpeg_path: None,
            vpk_helper_path: Some(
                r"C:\Users\ethob\Desktop\DeadlockModding\EasyIntroModder\tools\vpk-helper\bin\Release\net10.0\vpk-helper.dll".into(),
            ),
            vanilla_root: r"C:\Users\ethob\Desktop\DeadlockModding\EasyIntroModder\ModFiles".into(),
            pak_path: Some(
                r"D:\SteamLibrary\steamapps\common\Deadlock\game\citadel\pak01_dir.vpk".into(),
            ),
            output_dir: out.to_string_lossy().into_owned(),
            output_mode: "vpk".into(),
            vpk_name: "pak01_dir.vpk".into(),
            zip_output: false,
            write_encoding_txt: true,
            skip_compile: false,
            imported_mods: vec![],
            imported_mod_excludes: Default::default(),
            dynpaints: vec![],
            events: vec![],
            icon_mods: vec![],
            sound_overrides: vec![],
            effect_overrides: vec![],
            vdata_overrides: vec![],
            global_overrides: vec![],
            world_overrides: vec![],
            digimod: None,
            ui_overrides: vec![],
            credits_text: None,
            export_only: false,
            poster_overrides: vec![],
            mod_textures: vec![],
            model_overrides: vec![],
            hero_textures: vec![HeroTexCompile {
                vmat: "models/heroes_wip/abrams/materials/abrams_upper_body.vmat".into(),
                label: "Abrams - Upper Body (e2e)".into(),
                source_image: None,
                hue: 120.0,
                // Material look on top: proves the CSDK accepts the written
                // pbr.vfx parameters (switches + vectors + floats).
                look: Some(MaterialLook {
                    tint: Some([1.0, 0.6, 0.2]),
                    glow: Some(GlowLook { scale: 4.0, tint: [1.0, 0.2, 0.2], whole_material: true }),
                    outline: Some(OutlineLook { color: [0.0, 0.9, 0.3], thickness: Some(0.5) }),
                }),
                current_hash: Some("h1".into()),
                last_compiled_hash: None,
            }],
        };

        let report = run(&cfg);
        for s in &report.steps {
            println!("[{}] {} :: {}", if s.ok { "OK" } else { "FAIL" }, s.name, s.detail);
        }
        assert!(report.ok, "hero texture pipeline failed");

        let vmat_c = Path::new(&compiled_root)
            .join("models/heroes_wip/abrams/materials/abrams_upper_body.vmat_c");
        assert!(vmat_c.exists(), "vmat_c not produced");
        let mats = Path::new(&compiled_root).join("models/heroes_wip/abrams/materials");
        let has_vtex = std::fs::read_dir(&mats).unwrap().flatten().any(|e| {
            let n = e.file_name().to_string_lossy().to_string();
            n.starts_with("abrams_upper_body_color") && n.ends_with(".vtex_c")
        });
        assert!(has_vtex, "color vtex_c not produced");
        // The stripped source vmat must have no Compiled Textures block left
        // and no unresolved .tga refs (the default masks decode to PNGs).
        let src = std::fs::read_to_string(
            Path::new(&content_root)
                .join("models/heroes_wip/abrams/materials/abrams_upper_body.vmat"),
        )
        .unwrap();
        assert!(!src.contains("Compiled Textures"));
        assert!(!src.contains(".tga\""), "unresolved tga ref survived:\n{src}");
        let vpk = out.join("mine").join("pak01_dir.vpk");
        assert!(vpk.exists(), "vpk not produced");

        // The material look must survive compilation as real parameters. The
        // compiled KV3 block is compressed (names only show as fragments in
        // the bytes), so decompile OUR pak's material back to text with the
        // helper and check every written parameter by name and value.
        let decomp = out.join("decompiled");
        crate::vpk::material_from_vpk_with_shaders(
            cfg.vpk_helper_path.as_deref().unwrap(),
            &vpk.to_string_lossy(),
            "models/heroes_wip/abrams/materials/abrams_upper_body.vmat_c",
            &decomp.to_string_lossy(),
            None,
        )
        .expect("decompile our compiled material");
        let round = std::fs::read_to_string(
            decomp.join("models/heroes_wip/abrams/materials/abrams_upper_body.vmat"),
        )
        .unwrap();
        for needle in [
            "\"F_SELF_ILLUM\"\t\"1\"",
            "\"g_flSelfIllumScale1\"\t\"4\"",
            "\"g_vSelfIllumTint1\"\t\"[1.000000 0.200000 0.200000",
            "\"g_vColorTint1\"\t\"[1.000000 0.600000 0.200000",
            "\"F_SOLID_COLOR_OUTLINE\"\t\"1\"",
            "\"g_vSolidOutlineTint\"\t\"[0.000000 0.900000 0.300000",
            "\"F_OVERRIDE_NPR_OUTLINE\"\t\"1\"",
            "\"g_flOverrideNprOutlineThickness\"\t\"0.5\"",
        ] {
            assert!(round.contains(needle), "compiled material lost {needle}:\n{round}");
        }

        // Second run with matching hashes should skip (up-to-date) but still
        // stage the previously produced files.
        cfg.hero_textures[0].last_compiled_hash = Some("h1".into());
        let report2 = run(&cfg);
        assert!(report2.ok, "second run failed");
        assert!(report2
            .steps
            .iter()
            .any(|s| s.name.contains("hero texture up to date")));

        let _ = std::fs::remove_dir_all(&content_root);
        let _ = std::fs::remove_dir_all(&compiled_root);
        let _ = std::fs::remove_dir_all(&out);
    }

    /// Ivy regression (GameBanana report: "compile ivy = hollow black eyes").
    /// Her tint/rim mask round-trips through VRF as two split source PNGs, so
    /// the recompile SYNTHESIZES a `*_vmat_g_ttintmaskrimlightmask_*` texture
    /// whose content-hashed name vanilla does not ship - it must ride in the
    /// vpk, and no texture the produced vmat_c references may be absent from
    /// both the vpk and the game pak. Run with:
    ///   cargo test -p app --lib -- --ignored e2e_hero_texture_ivy --nocapture
    #[test]
    #[ignore]
    fn e2e_hero_texture_ivy_no_dangling_refs() {
        let csdk = r"C:\Users\ethob\Desktop\DeadlockModding\Reduced_CSDK_12";
        let addon = "eim_herotex_ivy_e2e_addon";
        let content_root = format!(r"{csdk}\content\citadel_addons\{addon}");
        let compiled_root = format!(r"{csdk}\game\citadel_addons\{addon}");
        let out = std::env::temp_dir().join("eim_herotex_ivy_e2e_out");
        let _ = std::fs::remove_dir_all(&out);
        let _ = std::fs::remove_dir_all(&content_root);
        let _ = std::fs::remove_dir_all(&compiled_root);

        let cfg = CompileConfig {
            content_root: content_root.clone(),
            compiled_root: compiled_root.clone(),
            game_info_dir: format!(r"{csdk}\game\citadel"),
            sound_folder: "sounds/music/match_intro".into(),
            resource_compiler: format!(r"{csdk}\game\bin_tools\win64\resourcecompiler.exe"),
            ffmpeg_path: None,
            vpk_helper_path: Some(
                r"C:\Users\ethob\Desktop\DeadlockModding\EasyIntroModder\tools\vpk-helper\bin\Release\net10.0\vpk-helper.dll".into(),
            ),
            vanilla_root: r"C:\Users\ethob\Desktop\DeadlockModding\EasyIntroModder\ModFiles".into(),
            pak_path: Some(
                r"D:\SteamLibrary\steamapps\common\Deadlock\game\citadel\pak01_dir.vpk".into(),
            ),
            output_dir: out.to_string_lossy().into_owned(),
            output_mode: "vpk".into(),
            vpk_name: "pak01_dir.vpk".into(),
            zip_output: false,
            write_encoding_txt: true,
            skip_compile: false,
            imported_mods: vec![],
            imported_mod_excludes: Default::default(),
            dynpaints: vec![],
            events: vec![],
            icon_mods: vec![],
            sound_overrides: vec![],
            effect_overrides: vec![],
            vdata_overrides: vec![],
            global_overrides: vec![],
            world_overrides: vec![],
            digimod: None,
            ui_overrides: vec![],
            credits_text: None,
            export_only: false,
            poster_overrides: vec![],
            mod_textures: vec![],
            model_overrides: vec![],
            hero_textures: ["ivy_bodyv3", "ivy_gearv3", "ivy_wingsv3", "ivyv2_gun"]
                .iter()
                .map(|m| HeroTexCompile {
                    vmat: format!(
                        "models/heroes_staging/tengu/tengu_v2/materials/{m}.vmat"
                    ),
                    label: format!("Ivy - {m} (e2e)"),
                    source_image: None,
                    hue: 120.0,
                    look: None,
                    current_hash: Some("h1".into()),
                    last_compiled_hash: None,
                })
                .collect(),
        };

        let report = run(&cfg);
        for s in &report.steps {
            println!("[{}] {} :: {}", if s.ok { "OK" } else { "FAIL" }, s.name, s.detail);
        }
        assert!(report.ok, "hero texture pipeline failed");

        let helper = cfg.vpk_helper_path.clone().unwrap();
        let vpk = out.join("mine").join("pak01_dir.vpk");
        assert!(vpk.exists(), "vpk not produced");
        let shipped: std::collections::HashSet<String> =
            crate::vpk::list(&helper, &vpk.to_string_lossy(), None)
                .unwrap()
                .into_iter()
                .collect();
        // The staging-fix marker: compiler-SYNTHESIZED textures ship now.
        assert!(
            shipped.iter().any(|f| f.contains("_vmat_g_")),
            "generated textures must ship in the vpk; shipped: {shipped:?}"
        );

        // No dangling refs: every texture each shipped vmat_c points at must
        // be in our vpk or already in the game pak.
        let pak = cfg.pak_path.clone().unwrap();
        for ht in &cfg.hero_textures {
            let vmat_c_bytes =
                std::fs::read(Path::new(&compiled_root).join(format!("{}_c", ht.vmat))).unwrap();
            for tex in crate::models::scan_resource_refs(&vmat_c_bytes, b".vtex") {
                // The KV3 block is LZ4-compressed, so the byte-scan also
                // yields truncated fragments - only full paths are real refs.
                if !tex.starts_with("models/") && !tex.starts_with("materials/") {
                    continue;
                }
                let rel_c = format!("{tex}_c");
                if shipped.contains(&rel_c) {
                    continue;
                }
                let in_pak = crate::vpk::list(&helper, &pak, Some(&rel_c))
                    .map(|v| v.iter().any(|f| f == &rel_c))
                    .unwrap_or(false);
                assert!(in_pak, "dangling texture ref in shipped {}: {rel_c}", ht.vmat);
            }
        }

        let _ = std::fs::remove_dir_all(&content_root);
        let _ = std::fs::remove_dir_all(&compiled_root);
        let _ = std::fs::remove_dir_all(&out);
    }

    /// Custom pack dirs (enderpearl/) must ride into the combined build;
    /// soundevents trees (incl. working copies) and backup junk must not.
    #[test]
    fn import_dirs_take_everything_but_soundevents() {
        let root = std::env::temp_dir().join("eim_import_dirs_test");
        let _ = std::fs::remove_dir_all(&root);
        for f in [
            "enderpearl/tex.vtex_c",
            "particles/drifter/pearl.vpcf_c",
            "soundevents/hero/drifter.vsndevts_c",
            "MYSoundevents/music.vsndevts",
            "sounds_BACKUP/old.vsnd_c",
            "sounds/x.vsnd_c",
            // Engine config shadowing the game's own crashes the client at
            // boot ("Unable to read default keybinding configuration") - a
            // bundled pack's cfg/bin must never ride into combined.
            "cfg/user_keys_default.vcfg",
            "bin/whatever.dll",
            // Housekeeping trees a LIVE folder import can carry must never
            // ship in the vpk.
            ".git/objects/ab/cdef",
            ".vscode/settings.json",
            "__MACOSX/junk.bin",
        ] {
            let p = root.join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, "x").unwrap();
        }
        std::fs::write(root.join("readme.txt"), "x").unwrap();
        // Directory sources list without the helper (cached-pack path).
        let (dirs, listed) = import_asset_dirs_listed("unused", &root.to_string_lossy());
        assert!(listed, "a real dir listing must not report the fallback");
        assert_eq!(dirs, vec!["enderpearl/", "particles/", "sounds/"]);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A live folder's stamp identity must move when anything inside the tree
    /// changes (edit, add) - that's what makes "recompile picks up my edits"
    /// true - and must be stable when nothing changed.
    #[test]
    fn live_dir_ident_tracks_tree_edits() {
        let root = std::env::temp_dir().join("eim_live_dir_ident_test");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("sounds/music")).unwrap();
        std::fs::write(root.join("sounds/music/a.vsnd_c"), "aaaa").unwrap();
        let base = live_dir_ident(&root);
        assert_eq!(base, live_dir_ident(&root), "unchanged tree must be stable");
        // Edit that changes size but could keep a same-second mtime.
        std::fs::write(root.join("sounds/music/a.vsnd_c"), "bbbbbb").unwrap();
        let edited = live_dir_ident(&root);
        assert_ne!(base, edited, "an edited file must change the identity");
        // A new file deeper in the tree.
        std::fs::create_dir_all(root.join("particles")).unwrap();
        std::fs::write(root.join("particles/x.vpcf_c"), "x").unwrap();
        assert_ne!(edited, live_dir_ident(&root), "a new file must change the identity");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The staged set for a recompiled material must include the textures the
    /// compiler SYNTHESIZED (`*_vmat_g_*`), not just ones derived from the
    /// source refs - a generated tint/rim mask left out of the vpk dangles
    /// and the shader drops the map (Ivy's hollow-black-eyes bug).
    #[test]
    fn poster_staged_rels_ships_generated_textures() {
        let root = std::env::temp_dir().join("eim_staged_rels_test");
        let _ = std::fs::remove_dir_all(&root);
        let dir = root.join("models/x/materials");
        std::fs::create_dir_all(&dir).unwrap();
        // Source-ref-derived texture (the historical path).
        std::fs::write(dir.join("skin_color_png_11111111.vtex_c"), "t").unwrap();
        // Compiler-generated texture, referenced only by the compiled vmat.
        std::fs::write(dir.join("skin_vmat_g_ttintmaskrimlightmask_22222222.vtex_c"), "t")
            .unwrap();
        // The compiled material, with RERL-style NUL-separated ref strings:
        // the generated texture plus one that resolves from the pak (absent
        // from compiled_root, must NOT be staged).
        let mut vmat_c: Vec<u8> = Vec::new();
        vmat_c.extend_from_slice(
            b"models/x/materials/skin_vmat_g_ttintmaskrimlightmask_22222222.vtex\0",
        );
        vmat_c.extend_from_slice(b"materials/default/default_mask_png_33333333.vtex\0");
        std::fs::write(dir.join("skin.vmat_c"), &vmat_c).unwrap();
        let refs =
            vec![("TextureColor1".to_string(), "models/x/materials/skin_color.png".to_string())];
        let rels = poster_staged_rels(&root, "models/x/materials/skin.vmat", &refs);
        assert!(rels.contains(&"models/x/materials/skin.vmat_c".to_string()));
        assert!(rels.contains(&"models/x/materials/skin_color_png_11111111.vtex_c".to_string()));
        assert!(
            rels.contains(
                &"models/x/materials/skin_vmat_g_ttintmaskrimlightmask_22222222.vtex_c"
                    .to_string()
            ),
            "generated textures must ship: {rels:?}"
        );
        assert!(
            !rels.iter().any(|r| r.contains("default_mask")),
            "pak-resolvable refs must not be staged: {rels:?}"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    fn song_with(current: Option<&str>, last: Option<&str>) -> SongCompile {
        SongCompile {
            sound_name: "x".into(),
            source_audio: "x.mp3".into(),
            trim_start: 0.0,
            trim_end: 1.0,
            gain_db: 0.0,
            fade_in: 0.0,
            fade_out: 0.0,
            looping: false,
            layers: vec![],
            spec: Default::default(),
            current_hash: current.map(String::from),
            last_compiled_hash: last.map(String::from),
        }
    }

    #[test]
    fn skip_only_when_hashes_match_and_file_present() {
        // Unchanged + file present -> skip.
        assert!(is_up_to_date(&song_with(Some("h"), Some("h")), false, true));
        // Unchanged but compiled file missing -> must recompile.
        assert!(!is_up_to_date(&song_with(Some("h"), Some("h")), false, false));
        // Params changed -> recompile.
        assert!(!is_up_to_date(&song_with(Some("h2"), Some("h")), false, true));
        // Never compiled (no last hash) -> compile.
        assert!(!is_up_to_date(&song_with(Some("h"), None), false, true));
        // No current hash (skip disabled for this song) -> compile.
        assert!(!is_up_to_date(&song_with(None, None), false, true));
        // Global skip_compile bypasses the optimization entirely.
        assert!(!is_up_to_date(&song_with(Some("h"), Some("h")), true, true));
    }

    fn override_with(
        current: Option<&str>,
        last: Option<&str>,
        reuse_from: Option<&str>,
    ) -> SoundOverrideCompile {
        SoundOverrideCompile {
            target_ref: "sounds/music/match_intro/stock.vsnd".into(),
            source_audio: "x.mp3".into(),
            layers: vec![],
            spec: Default::default(),
            trim_start: 0.0,
            trim_end: 1.0,
            gain_db: 0.0,
            fade_in: 0.0,
            fade_out: 0.0,
            looping: false,
            current_hash: current.map(String::from),
            last_compiled_hash: last.map(String::from),
            reuse_from: reuse_from.map(String::from),
        }
    }

    #[test]
    fn reuse_prev_only_for_unchanged_uncompiled_target_with_hint() {
        let rel = Some("sounds/music/match_intro/mysong.vsnd_c");
        // Unchanged render, target path never compiled, prior location known -> reuse.
        assert!(override_with(Some("h"), Some("h"), rel).can_reuse_prev(false, false));
        // Target already compiled -> the plain up-to-date skip handles it.
        assert!(!override_with(Some("h"), Some("h"), rel).can_reuse_prev(false, true));
        // Params changed -> must re-render (the old file is a stale render).
        assert!(!override_with(Some("h2"), Some("h"), rel).can_reuse_prev(false, false));
        // Never compiled anywhere -> nothing to reuse.
        assert!(!override_with(Some("h"), None, rel).can_reuse_prev(false, false));
        // No prior-location hint (plain Replace-tab override) -> render.
        assert!(!override_with(Some("h"), Some("h"), None).can_reuse_prev(false, false));
        // skip_compile (tests) bypasses the shortcut.
        assert!(!override_with(Some("h"), Some("h"), rel).can_reuse_prev(true, false));
    }

    #[test]
    fn relpaths_use_vsnd_c_and_forward_slashes() {
        assert_eq!(
            vsnd_c_relpath("sounds/music/match_intro", "song"),
            "sounds/music/match_intro/song.vsnd_c"
        );
        assert_eq!(events_c_relpath("soundevents/music.vsndevts"), "soundevents/music.vsndevts_c");
    }

    /// A pack that is ONLY a model swap must build (GameBanana report: users
    /// added a dummy hero image just to un-grey Compile). Runs the real
    /// pipeline headless (skip_compile, folder output) with a fake artifact:
    /// the report must be green and the artifact staged at the vanilla path.
    #[test]
    fn model_only_pack_builds() {
        let root = std::env::temp_dir().join(format!("eim_model_only_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let content = root.join("content");
        let compiled = root.join("compiled");
        let out = root.join("out");
        std::fs::create_dir_all(&content).unwrap();
        std::fs::create_dir_all(&compiled).unwrap();
        let artifact = root.join("haze.vmdl_c");
        std::fs::write(&artifact, b"fake-vmdl_c").unwrap();
        let cfg = CompileConfig {
            content_root: content.to_string_lossy().into_owned(),
            compiled_root: compiled.to_string_lossy().into_owned(),
            game_info_dir: root.join("game").to_string_lossy().into_owned(),
            sound_folder: "sounds/music/match_intro".into(),
            resource_compiler: "resourcecompiler.exe".into(),
            ffmpeg_path: None,
            vpk_helper_path: None,
            vanilla_root: root.join("vanilla").to_string_lossy().into_owned(),
            pak_path: None,
            output_dir: out.to_string_lossy().into_owned(),
            output_mode: "folder".into(),
            vpk_name: "pak01_dir.vpk".into(),
            zip_output: false,
            write_encoding_txt: false,
            skip_compile: true,
            imported_mods: vec![],
            imported_mod_excludes: Default::default(),
            dynpaints: vec![],
            events: vec![],
            icon_mods: vec![],
            sound_overrides: vec![],
            effect_overrides: vec![],
            vdata_overrides: vec![],
            global_overrides: vec![],
            world_overrides: vec![],
            poster_overrides: vec![],
            hero_textures: vec![],
            mod_textures: vec![],
            model_overrides: vec![ModelOverrideCompile {
                target_rel: "models/heroes_staging/haze/haze.vmdl_c".into(),
                artifact: artifact.to_string_lossy().into_owned(),
                label: "Haze".into(),
                materials: vec![],
            }],
            digimod: None,
            ui_overrides: vec![],
            credits_text: None,
            export_only: false,
        };
        let report = run(&cfg);
        for s in &report.steps {
            eprintln!("[{}] {} :: {}", if s.ok { "OK" } else { "FAIL" }, s.name, s.detail);
        }
        assert!(report.ok, "model-only pack must build: {:?}", report.steps);
        let staged = out.join("mine").join("_staging").join("models/heroes_staging/haze/haze.vmdl_c");
        assert!(staged.exists(), "artifact not staged at the vanilla path");
        assert!(report.output_path.is_some());
        let _ = std::fs::remove_dir_all(&root);
    }
}

#[cfg(test)]
mod raster_svg_tests {
    use super::raster_to_svg;

    /// Logo art becomes paths panorama can draw: no <image>, solid runs merge
    /// into one rect down the rows, transparent pixels vanish, partial alpha
    /// rides fill-opacity.
    #[test]
    fn raster_becomes_merged_path_rects() {
        let red = [255, 0, 0, 255];
        let clear = [0, 0, 0, 0];
        let blue_half = [0, 0, 255, 128];
        // 3x2: [red red clear] / [red red blue@50%]
        let px: Vec<u8> = [red, red, clear, red, red, blue_half].concat();
        let svg = raster_to_svg(&px, 3, 2);
        assert!(svg.starts_with("<svg width=\"3\" height=\"2\" viewBox=\"0 0 3 2\""));
        assert!(!svg.contains("<image"));
        assert!(svg.contains("<path d=\"M0 0H2V2H0Z\" fill=\"#ff0000\"/>"), "{svg}");
        assert!(svg.contains("<path d=\"M2 1H3V2H2Z\" fill=\"#0000ff\" fill-opacity=\"0.533\"/>"), "{svg}");
        assert_eq!(svg.matches("<path").count(), 2);
    }

    #[test]
    fn fully_transparent_art_has_no_paths() {
        let svg = raster_to_svg(&[0u8; 4 * 4 * 4], 4, 4);
        assert_eq!(svg.matches("<path").count(), 0);
    }
}

#[cfg(test)]
mod compiler_error_detail_tests {
    use super::compiler_error_detail;

    /// The Jumpscares support case: the report showed only stderr's boot
    /// noise (ILocalize + device creation) while the real error sat in
    /// stdout. The detail must surface the stdout error and drop the noise.
    #[test]
    fn real_error_beats_ilocalize_noise() {
        let stderr = "ILocalize::AddFile() failed to load file \"resource/valve_english.txt\".\nILocalize::AddFile() failed to load file \"resource/countries_english.txt\".\nCreating device for graphics adapter 0 'NVIDIA GeForce RTX 4060' [vendorid 0x10DE]: 32.0.16.1088\n";
        let stdout = "resourcecompiler.exe f 2\nCompiling 5 files\nERROR: panorama/scripts/moonah_master.js: script compile failed (v8 not initialized)\n1 compiled, 1 failed\n";
        let d = compiler_error_detail(stdout, stderr);
        assert!(d.contains("script compile failed"), "{d}");
        assert!(d.contains("1 compiled, 1 failed"), "{d}");
        assert!(!d.contains("ILocalize"), "noise must be dropped: {d}");
        assert!(!d.contains("Creating device"), "noise must be dropped: {d}");

        // No error-looking lines at all: fall back to the tails, still no noise.
        let d2 = compiler_error_detail("did things\nlast line\n", stderr);
        assert!(d2.contains("last line"), "{d2}");
        assert!(!d2.contains("ILocalize"), "{d2}");
        assert_eq!(compiler_error_detail("", ""), "(no output)");
    }
}

#[cfg(test)]
mod panorama_config_tests {
    use super::*;

    /// A trimmed-bundle toolchain must get core's panorama_config.txt staged
    /// from the game's core pak (dir-transparent here); a toolchain that has
    /// it (the full CSDK) is left alone.
    #[test]
    fn panorama_config_staged_from_core_pak() {
        let t = std::env::temp_dir().join("eim_pano_cfg_test");
        let _ = std::fs::remove_dir_all(&t);
        // Trimmed toolchain: citadel only, no core.
        std::fs::create_dir_all(t.join("tools/game/citadel")).unwrap();
        // Fake game install: the core "pak" as a dir (the vpk layer copies
        // straight from dirs, so no helper process is needed).
        std::fs::create_dir_all(t.join("game/game/core/pak01_dir.vpk/panorama")).unwrap();
        std::fs::write(
            t.join("game/game/core/pak01_dir.vpk/panorama/panorama_config.txt"),
            "cfg",
        )
        .unwrap();
        std::fs::create_dir_all(t.join("game/game/citadel")).unwrap();
        std::fs::write(t.join("game/game/citadel/pak01_dir.vpk"), "pak").unwrap();

        let mut cfg = CompileConfig {
            game_info_dir: t.join("tools/game/citadel").to_string_lossy().into_owned(),
            vpk_helper_path: Some("unused-for-dir-sources".into()),
            pak_path: Some(
                t.join("game/game/citadel/pak01_dir.vpk").to_string_lossy().into_owned(),
            ),
            ..Default::default()
        };
        let note = ensure_panorama_config(&cfg);
        assert!(note.is_some(), "must stage the config");
        let dest = t.join("tools/game/core/panorama/panorama_config.txt");
        assert_eq!(std::fs::read_to_string(&dest).unwrap(), "cfg");
        // Second run: already there, no-op.
        assert!(ensure_panorama_config(&cfg).is_none());
        // No pak configured: quietly does nothing.
        cfg.pak_path = None;
        let _ = std::fs::remove_file(&dest);
        assert!(ensure_panorama_config(&cfg).is_none());
        let _ = std::fs::remove_dir_all(&t);
    }
}
