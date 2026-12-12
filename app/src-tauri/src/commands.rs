//! Tauri commands exposed to the frontend. Thin wrappers over `kv3-core`, the
//! path-derivation rule, and the project model. Errors are returned as strings
//! so they surface cleanly in the UI.

use crate::audio::{self, AudioInfo, ProcessReq};
use crate::compile::{self, CompileConfig, CompileReport};
use crate::install::{self, InstallResult, SlotScan};
use crate::paths::{self, DerivedPaths};
use crate::project::Project;
use kv3_core::EventView;
use std::path::PathBuf;

/// Probe a source audio file's duration (seconds) via ffprobe.
#[tauri::command]
pub fn probe_audio(path: String, ffmpeg_path: Option<String>) -> Result<AudioInfo, String> {
    let duration = audio::probe_duration(ffmpeg_path.as_deref(), &path)?;
    Ok(AudioInfo { duration })
}

/// Render the processed (trimmed + gain-boosted) preview; returns the WAV path.
#[tauri::command]
pub fn process_audio(req: ProcessReq) -> Result<String, String> {
    audio::process(&req)
}

/// Integrated loudness (LUFS) of an audio file - "match the original's
/// loudness" measures the stock clip with this.
#[tauri::command]
pub async fn measure_loudness(path: String, ffmpeg_path: Option<String>) -> Result<audio::Loudness, String> {
    tauri::async_runtime::spawn_blocking(move || audio::measure_loudness(ffmpeg_path.as_deref(), &path))
        .await
        .map_err(|e| e.to_string())?
}

/// Pack a folder into a single `pak01_dir.vpk` via the bundled ValvePak helper.
#[tauri::command]
pub fn pack_vpk(helper_path: String, folder: String, out_vpk: String) -> Result<String, String> {
    crate::vpk::pack(&helper_path, &folder, &out_vpk)
}

/// Run the full compile pipeline. Returns a per-step report (never throws for
/// pipeline failures — inspect `report.ok` and the steps).
///
/// `async` + `spawn_blocking` is load-bearing: a *sync* Tauri command runs on the
/// main/UI thread, so the whole window freezes ("Not Responding") for the several
/// seconds a real compile takes (ffmpeg + resourcecompiler launches + VPK packing).
/// Moving the blocking work onto a worker thread keeps the UI responsive.
#[tauri::command]
pub async fn compile_project(app: tauri::AppHandle, config: CompileConfig) -> CompileReport {
    // Forward pipeline steps to the UI live. The channel indirection keeps
    // tauri's event system out of compile.rs (see CompileReport::progress).
    let (tx, rx) = std::sync::mpsc::channel::<compile::StepResult>();
    std::thread::spawn(move || {
        use tauri::Emitter;
        for step in rx {
            let _ = app.emit("compile://progress", &step);
        }
    });
    tauri::async_runtime::spawn_blocking(move || compile::run_with_progress(&config, Some(tx)))
        .await
        .unwrap_or_else(|e| CompileReport {
            ok: false,
            steps: vec![compile::StepResult {
                name: "compile task".into(),
                ok: false,
                detail: format!("compile worker panicked: {e}"),
                pct: None,
            }],
            output_path: None,
            progress: None,
            est_total: 0,
        })
}

fn downloads_dir(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    use tauri::Manager;
    app.path().download_dir().map_err(|e| e.to_string())
}

/// A non-colliding path `<dir>/<stem>.<ext>` (appends " (2)", " (3)", …).
fn unique_path(dir: &std::path::Path, stem: &str, ext: &str) -> PathBuf {
    let mut p = dir.join(format!("{stem}.{ext}"));
    let mut i = 2;
    while p.exists() {
        p = dir.join(format!("{stem} ({i}).{ext}"));
        i += 1;
    }
    p
}

fn ref_stem(reference: &str) -> String {
    reference
        .rsplit('/')
        .next()
        .unwrap_or(reference)
        .trim_end_matches(".vsnd")
        .to_string()
}

/// Decode a compiled entry (from `vpk`) and save a playable copy into the user's
/// Downloads folder. Returns the saved path.
#[tauri::command]
pub fn download_entry(
    app: tauri::AppHandle,
    helper_path: String,
    vpk: String,
    reference: String,
) -> Result<String, String> {
    let internal = reference
        .strip_suffix(".vsnd")
        .map(|s| format!("{s}.vsnd_c"))
        .unwrap_or_else(|| reference.clone());
    let tmp_base = std::env::temp_dir()
        .join("deadlock-intro-tool")
        .join("dl_tmp");
    if let Some(parent) = tmp_base.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let decoded = crate::vpk::decode(&helper_path, &vpk, &internal, &tmp_base.to_string_lossy())?;
    let ext = std::path::Path::new(&decoded)
        .extension()
        .map(|e| e.to_string_lossy().into_owned())
        .unwrap_or_else(|| "wav".into());
    let dest = unique_path(&downloads_dir(&app)?, &ref_stem(&reference), &ext);
    std::fs::copy(&decoded, &dest).map_err(|e| e.to_string())?;
    Ok(dest.to_string_lossy().into_owned())
}

/// A file-name-safe version of a display name ("Haze - Ability 1 icon"):
/// strips what Windows forbids, trims trailing dots/spaces.
fn download_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| if c.is_control() || r#"<>:"/\|?*"#.contains(c) { '_' } else { c })
        .collect();
    cleaned.trim().trim_end_matches(['.', ' ']).to_string()
}

/// Copy an existing file (a source mp3, a decoded game image) into Downloads.
/// `name` replaces the file's own stem (cache files have machine names like
/// `panorama_images_heroes_haze_card_psd`); `folder` saves into a Downloads
/// subfolder (the "Save all" buttons). Returns the saved path.
#[tauri::command]
pub fn copy_to_downloads(
    app: tauri::AppHandle,
    src_path: String,
    name: Option<String>,
    folder: Option<String>,
) -> Result<String, String> {
    let src = std::path::Path::new(&src_path);
    let stem = name
        .as_deref()
        .map(download_name)
        .filter(|n| !n.is_empty())
        .or_else(|| src.file_stem().map(|s| s.to_string_lossy().into_owned()))
        .unwrap_or_else(|| "track".into());
    let ext = src
        .extension()
        .map(|e| e.to_string_lossy().into_owned())
        .unwrap_or_else(|| "mp3".into());
    let mut dir = downloads_dir(&app)?;
    if let Some(f) = folder.as_deref().map(download_name).filter(|f| !f.is_empty()) {
        dir = dir.join(f);
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    }
    let dest = unique_path(&dir, &stem, &ext);
    std::fs::copy(src, &dest).map_err(|e| e.to_string())?;
    Ok(dest.to_string_lossy().into_owned())
}

/// Read every `vsnd_files*` array in a mod's soundevents (decompiled from its
/// vpk). Used by "Merge into project" to find what the mod added.
#[tauri::command]
pub fn read_mod_arrays(
    helper_path: String,
    vpk: String,
) -> Result<Vec<kv3_core::ArrayInfo>, String> {
    let files = crate::vpk::list(&helper_path, &vpk, Some("soundevents/"))?;
    let tmp = std::env::temp_dir().join("deadlock-intro-tool").join("modread");
    let _ = std::fs::create_dir_all(&tmp);
    let mut out = Vec::new();
    for f in files.iter().filter(|f| f.ends_with(".vsndevts_c")) {
        let dest = tmp.join(f.replace('/', "_"));
        if crate::vpk::decompile_from_vpk(&helper_path, &vpk, f, &dest.to_string_lossy()).is_ok() {
            if let Ok(text) = std::fs::read_to_string(&dest) {
                if let Ok(arrays) = kv3_core::list_arrays(&text) {
                    out.extend(arrays);
                }
            }
        }
    }
    Ok(out)
}

/// One event's worth of entries to import from a mod pack: the entries that
/// reference audio actually shipped *inside* the pack (i.e. the author's own
/// sounds), so they can be adopted into a project.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportEvent {
    pub events_relpath: String,
    pub event_name: String,
    pub array_key: String,
    pub refs: Vec<String>,
}

/// Canonicalize a packed soundevents path to `soundevents/<rel>` regardless of
/// the pack's wrapper folder (`MYSoundevents/`, `.../soundevents/`, …) and strip
/// a trailing `_c`.
fn canon_events_relpath(path: &str) -> String {
    let p = path.strip_suffix("_c").unwrap_or(path);
    let rel = if let Some(idx) = p.rfind("soundevents/") {
        &p[idx + "soundevents/".len()..]
    } else {
        // e.g. "MYSoundevents/hero/abrams.vsndevts" -> drop the first segment.
        p.splitn(2, '/').nth(1).unwrap_or(p)
    };
    format!("soundevents/{rel}")
}

/// Scan a mod pack vpk and return, per event, the entries that point at audio
/// shipped inside the pack (the author's own sounds) — i.e. what to adopt when
/// importing the pack. `exclude_prefixes` drops references under those internal
/// paths (e.g. `sounds/gordon/`). Authored soundevents only: vanilla snapshots /
/// backups / merged copies the pack happens to bundle are skipped, and remaining
/// duplicates are merged by (relpath, event, array).
#[tauri::command]
pub async fn import_pack_events(
    app: tauri::AppHandle,
    helper_path: String,
    pak_path: String,
    pack_vpk: String,
    exclude_prefixes: Vec<String>,
) -> Result<Vec<ImportEvent>, String> {
    // Heavy: helper shell-outs per soundevents file plus the ~79k-entry game
    // sound index - sync commands run ON the UI thread and freeze the window.
    tauri::async_runtime::spawn_blocking(move || {
        import_pack_events_blocking(app, helper_path, pak_path, pack_vpk, exclude_prefixes)
    })
    .await
    .map_err(|e| e.to_string())?
}

fn import_pack_events_blocking(
    app: tauri::AppHandle,
    helper_path: String,
    pak_path: String,
    pack_vpk: String,
    exclude_prefixes: Vec<String>,
) -> Result<Vec<ImportEvent>, String> {
    use std::collections::{BTreeSet, HashMap, HashSet};
    let files = crate::vpk::list(&helper_path, &pack_vpk, None)?;
    let excluded = |r: &str| exclude_prefixes.iter().any(|p| r.starts_with(p.as_str()));
    // A pack file at a STOCK game path is a bundled copy of a vanilla sound or
    // a rename-to-original replacement — NOT the author's own track. Adopting
    // those would list vanilla sounds as "from the mod" (they ride along via
    // the bundle instead). Best-effort: an empty/unavailable index skips the
    // filter rather than failing the scan.
    let stock: HashSet<String> = if pak_path.is_empty() {
        HashSet::new()
    } else {
        game_sound_index(&app, &helper_path, &pak_path, false)
            .map(|v| v.into_iter().collect())
            .unwrap_or_default()
    };
    // Audio the pack ships (sounds/x.vsnd, derived from x.vsnd_c), minus
    // exclusions and stock-path files.
    let audio: HashSet<String> = files
        .iter()
        .filter(|f| f.starts_with("sounds/") && f.ends_with(".vsnd_c"))
        .map(|f| f.trim_end_matches("_c").to_string())
        .filter(|r| !excluded(r) && !stock.contains(r))
        .collect();
    let tmp = std::env::temp_dir()
        .join("deadlock-intro-tool")
        .join("packimport");
    let _ = std::fs::create_dir_all(&tmp);
    // Old packs bundle TEXT .vsndevts; properly-built mods ship only the
    // compiled .vsndevts_c — read both (decompiling the compiled ones), but
    // prefer the text twin when a pack ships both.
    let text_files: HashSet<&str> = files
        .iter()
        .filter(|f| f.ends_with(".vsndevts"))
        .map(|s| s.as_str())
        .collect();
    let mut map: HashMap<(String, String, String), BTreeSet<String>> = HashMap::new();
    for f in &files {
        let is_text = f.ends_with(".vsndevts");
        let is_compiled = f.ends_with(".vsndevts_c");
        if !is_text && !is_compiled {
            continue;
        }
        if is_compiled && text_files.contains(f.trim_end_matches("_c")) {
            continue; // the text twin covers it
        }
        let lower = f.to_lowercase();
        // Skip the pack's bundled vanilla snapshots / backups / merged copies —
        // we only want the author's edited soundevents.
        if crate::compile::junk_soundevents_path(&lower) {
            continue;
        }
        let dest = tmp.join(format!("{}.vsndevts", f.replace('/', "_").trim_end_matches("_c")));
        let extracted = if is_text {
            crate::vpk::extract(&helper_path, &pack_vpk, f, &dest.to_string_lossy()).is_ok()
        } else {
            crate::vpk::decompile_from_vpk(&helper_path, &pack_vpk, f, &dest.to_string_lossy()).is_ok()
        };
        if !extracted {
            continue;
        }
        let text = match std::fs::read_to_string(&dest) {
            Ok(t) => t,
            Err(_) => continue,
        };
        let arrays = match kv3_core::list_arrays(&text) {
            Ok(a) => a,
            Err(_) => continue,
        };
        let relpath = canon_events_relpath(f);
        for a in arrays {
            let refs: Vec<String> = a
                .entries
                .into_iter()
                .filter(|e| audio.contains(e) && !excluded(e))
                .collect();
            if refs.is_empty() {
                continue;
            }
            map.entry((relpath.clone(), a.event_name, a.array_key))
                .or_default()
                .extend(refs);
        }
    }
    let mut out: Vec<ImportEvent> = map
        .into_iter()
        .map(|((events_relpath, event_name, array_key), refs)| ImportEvent {
            events_relpath,
            event_name,
            array_key,
            refs: refs.into_iter().collect(),
        })
        .collect();
    out.sort_by(|a, b| {
        (
            a.events_relpath.as_str(),
            a.event_name.as_str(),
            a.array_key.as_str(),
        )
            .cmp(&(
                b.events_relpath.as_str(),
                b.event_name.as_str(),
                b.array_key.as_str(),
            ))
    });
    Ok(out)
}

/// What's inside a mod pack, classified for the import review UI. Every list
/// holds the pack's raw internal paths (compiled `_c` names), so a deselected
/// entry can be excluded from staging verbatim.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PackContents {
    /// Pack sound files whose path matches a REAL stock game sound — the
    /// "rename your file to the original's name" replacement trick. These
    /// override the original purely by being bundled.
    pub overwrites: Vec<String>,
    /// Pack sounds that are the author's own files (new paths, referenced by
    /// the pack's sound events).
    pub own_sounds: Vec<String>,
    pub models: Vec<String>,
    pub particles: Vec<String>,
    pub materials: Vec<String>,
    pub panorama: Vec<String>,
    pub other: Vec<String>,
}

/// Classify a mod pack's contents against the live game: which of its sound
/// files shadow stock files by name (silent overwrites), plus every other file
/// it bundles by category. Cheap — one pack listing + the cached game sound
/// index.
#[tauri::command]
pub async fn scan_pack_contents(
    app: tauri::AppHandle,
    helper_path: String,
    pak_path: String,
    pack_vpk: String,
) -> Result<PackContents, String> {
    // Pack listing + game sound index - heavy enough to freeze a sync command.
    tauri::async_runtime::spawn_blocking(move || {
        scan_pack_contents_blocking(app, helper_path, pak_path, pack_vpk)
    })
    .await
    .map_err(|e| e.to_string())?
}

fn scan_pack_contents_blocking(
    app: tauri::AppHandle,
    helper_path: String,
    pak_path: String,
    pack_vpk: String,
) -> Result<PackContents, String> {
    use std::collections::HashSet;
    let files = crate::vpk::list(&helper_path, &pack_vpk, None)?;
    let index: HashSet<String> =
        game_sound_index(&app, &helper_path, &pak_path, false)?.into_iter().collect();
    let mut out = PackContents {
        overwrites: vec![],
        own_sounds: vec![],
        models: vec![],
        particles: vec![],
        materials: vec![],
        panorama: vec![],
        other: vec![],
    };
    for f in files {
        // Cache bookkeeping files are ours, not the pack's contents. A live
        // folder import can also carry housekeeping trees (.git, .vscode,
        // __MACOSX) - the combiner never stages those, keep them out of the
        // review list too.
        if f == "eim_source.txt"
            || f == ".eim_cache_v"
            || f.split('/').any(|s| s.starts_with('.') || s.starts_with("__"))
        {
            continue;
        }
        if f.starts_with("sounds/") && f.ends_with(".vsnd_c") {
            if index.contains(f.trim_end_matches("_c")) {
                out.overwrites.push(f);
            } else {
                out.own_sounds.push(f);
            }
        } else if f.starts_with("models/") {
            out.models.push(f);
        } else if f.starts_with("particles/") {
            out.particles.push(f);
        } else if f.starts_with("materials/") {
            out.materials.push(f);
        } else if f.starts_with("panorama/") {
            out.panorama.push(f);
        } else if !f.starts_with("soundevents/") {
            out.other.push(f);
        }
    }
    for list in [
        &mut out.overwrites,
        &mut out.own_sounds,
        &mut out.models,
        &mut out.particles,
        &mut out.materials,
        &mut out.panorama,
        &mut out.other,
    ] {
        list.sort();
    }
    Ok(out)
}

/// Cache format version, folded into a marker file so caches created by
/// older app builds refresh themselves on the next import/review (v2 = every
/// top-level pack dir is cached, not a fixed whitelist, so custom dirs like
/// a particle pack's enderpearl/ ride along).
const PACK_CACHE_V: &str = "2";

/// Extract an imported pack ONCE into an app-managed cache dir, so compiles,
/// previews and adopted-track staging never need the original `.vpk` again
/// (the whole vpk layer accepts the cache dir as a source). Asset trees are
/// copied verbatim; soundevents are stored as decompiled TEXT. Returns the
/// cache dir (already-cached dir inputs are returned as-is).
#[tauri::command]
pub async fn cache_pack(
    app: tauri::AppHandle,
    helper_path: String,
    pack_vpk: String,
) -> Result<String, String> {
    use tauri::Manager;
    // Extraction is heavy - a sync command would freeze the window.
    let app_data = app.path().app_data_dir().map_err(|e| e.to_string())?;
    tauri::async_runtime::spawn_blocking(move || cache_pack_blocking(app_data, helper_path, pack_vpk))
        .await
        .map_err(|e| e.to_string())?
}

fn cache_pack_blocking(
    app_data: std::path::PathBuf,
    helper_path: String,
    pack_vpk: String,
) -> Result<String, String> {
    if std::path::Path::new(&pack_vpk).is_dir() {
        // Re-import of an already-cached pack: refresh it when it predates
        // the current cache format and its source vpk is still around.
        // Best-effort - a failed refresh keeps the old (working) cache.
        let dir = std::path::PathBuf::from(&pack_vpk);
        let fresh = std::fs::read_to_string(dir.join(".eim_cache_v"))
            .map(|v| v.trim() == PACK_CACHE_V)
            .unwrap_or(false);
        if !fresh {
            if let Ok(orig) = std::fs::read_to_string(dir.join("eim_source.txt")) {
                let orig = orig.trim().to_string();
                if std::path::Path::new(&orig).is_file() {
                    let _ = fill_pack_cache(&helper_path, &orig, &dir);
                }
            }
        }
        return Ok(pack_vpk);
    }
    let dir = pack_cache_dir(&app_data, &pack_vpk);
    fill_pack_cache(&helper_path, &pack_vpk, &dir)?;
    Ok(dir.to_string_lossy().replace('\\', "/"))
}

/// The cache dir a vpk path maps to: a friendly name (the vpk stem, or its
/// folder for generic pakNN_dir.vpk) plus a short hash of the full path for
/// uniqueness. Pure derivation - does not touch the filesystem.
fn pack_cache_dir(app_data: &std::path::Path, pack_vpk: &str) -> std::path::PathBuf {
    let norm = pack_vpk.replace('\\', "/");
    let mut parts: Vec<&str> = norm.split('/').filter(|s| !s.is_empty()).collect();
    let file = parts.pop().unwrap_or("pack");
    let stem = file.trim_end_matches(".vpk");
    let is_generic = stem.starts_with("pak")
        && stem.ends_with("_dir")
        && stem[3..stem.len() - 4].chars().all(|c| c.is_ascii_digit());
    let raw_name = if is_generic { parts.pop().unwrap_or(stem) } else { stem };
    let name: String = raw_name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    let mut h: u64 = 0xcbf29ce484222325;
    for b in norm.as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x100000001b3);
    }
    app_data.join("packs").join(format!("{name}_{:08x}", h as u32))
}

/// Where a vpk's cache dir WOULD be, if it already exists - so the frontend
/// can find the settings (excludes/credits) keyed under the cache dir when a
/// re-import starts from the original .vpk path. No extraction happens.
#[tauri::command]
pub fn pack_cache_lookup(app: tauri::AppHandle, pack_vpk: String) -> Option<String> {
    use tauri::Manager;
    if std::path::Path::new(&pack_vpk).is_dir() {
        return Some(pack_vpk);
    }
    let app_data = app.path().app_data_dir().ok()?;
    let dir = pack_cache_dir(&app_data, &pack_vpk);
    dir.is_dir()
        .then(|| dir.to_string_lossy().replace('\\', "/"))
}

/// (Re)extract a pack into its cache dir: every top-level dir the pack
/// contains (soundevents trees and backup junk excepted), plus soundevents
/// as decompiled text for the import/combine steps.
///
/// Builds into a sibling temp dir and swaps on success. Three failure modes
/// this closes: an extraction error must fail the call (the old cache stayed
/// stamped complete while missing whole dirs, and the user is told the .vpk
/// is no longer needed); a failed refresh must keep the existing working
/// cache; and a refresh into a live dir must not keep files the pack no
/// longer ships.
fn fill_pack_cache(
    helper_path: &str,
    pack_vpk: &str,
    dir: &std::path::Path,
) -> Result<(), String> {
    let (dirs, dirs_listed) = crate::compile::import_asset_dirs_listed(helper_path, pack_vpk);
    if !dirs_listed {
        return Err("pack listing failed - cache not written (the fallback dir whitelist could miss the pack's custom dirs)".into());
    }
    let tmp = dir.with_file_name(format!(
        "{}.refresh",
        dir.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "pack".into())
    ));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;

    let mut errs: Vec<String> = Vec::new();
    for d in dirs {
        if let Err(e) =
            crate::vpk::extract_all(helper_path, pack_vpk, &tmp.to_string_lossy(), Some(&d))
        {
            errs.push(format!("{d}: {e}"));
        }
    }
    // Soundevents land as decompiled text (what the import + combine steps
    // read). True top-level files only; junk working copies skipped by path
    // segment (a substring test also dropped legit merged_* names).
    match crate::vpk::list(helper_path, pack_vpk, Some("soundevents/")) {
        Ok(files) => {
            for f in files {
                let lower = f.to_lowercase();
                if !lower.starts_with("soundevents/")
                    || crate::compile::junk_soundevents_path(&lower)
                {
                    continue;
                }
                let out = tmp.join(f.trim_end_matches("_c"));
                if let Some(p) = out.parent() {
                    let _ = std::fs::create_dir_all(p);
                }
                let res = if f.ends_with(".vsndevts") {
                    crate::vpk::extract(helper_path, pack_vpk, &f, &out.to_string_lossy())
                        .map(|_| ())
                } else if f.ends_with(".vsndevts_c") {
                    crate::vpk::decompile_from_vpk(helper_path, pack_vpk, &f, &out.to_string_lossy())
                        .map(|_| ())
                } else {
                    Ok(())
                };
                if let Err(e) = res {
                    errs.push(format!("{f}: {e}"));
                }
            }
        }
        Err(e) => errs.push(format!("list soundevents: {e}")),
    }
    if !errs.is_empty() {
        let _ = std::fs::remove_dir_all(&tmp);
        let n = errs.len();
        errs.truncate(3);
        return Err(format!("pack cache incomplete ({n} error(s)): {}", errs.join(" | ")));
    }
    // Source + format markers are part of the success payload: a cache
    // without them refreshes itself on the next import/review.
    std::fs::write(tmp.join("eim_source.txt"), pack_vpk).map_err(|e| e.to_string())?;
    std::fs::write(tmp.join(".eim_cache_v"), PACK_CACHE_V).map_err(|e| e.to_string())?;
    if dir.exists() {
        std::fs::remove_dir_all(dir).map_err(|e| format!("clearing old cache: {e}"))?;
    }
    std::fs::rename(&tmp, dir).map_err(|e| format!("activating cache: {e}"))?;
    Ok(())
}

/// Which of a pack's files are byte-identical (CRC32, from the vpk indexes) to
/// the game's file at the same path — i.e. bundled-but-UNCHANGED vanilla
/// copies old packs ship. Drives the build preview's changed-only filter.
#[tauri::command]
pub async fn pack_unchanged_files(
    helper_path: String,
    pak_path: String,
    source: String,
) -> Result<Vec<String>, String> {
    // CRC-hashes pack files off disk - not UI-thread work.
    tauri::async_runtime::spawn_blocking(move || {
        pack_unchanged_files_blocking(helper_path, pak_path, source)
    })
    .await
    .map_err(|e| e.to_string())?
}

fn pack_unchanged_files_blocking(
    helper_path: String,
    pak_path: String,
    source: String,
) -> Result<Vec<String>, String> {
    use std::collections::{HashMap, HashSet};
    let game: HashMap<String, u32> = crate::vpk::crcs(&helper_path, &pak_path, None)?
        .into_iter()
        .map(|(c, p)| (p, c))
        .collect();
    // Only pack paths that shadow a game path can be "unchanged" — restrict
    // hashing (relevant for cached-pack dirs) to those.
    let candidates: HashSet<String> = crate::vpk::list(&helper_path, &source, None)?
        .into_iter()
        .filter(|p| game.contains_key(p))
        .collect();
    if candidates.is_empty() {
        return Ok(vec![]);
    }
    let mut out: Vec<String> = crate::vpk::crcs(&helper_path, &source, Some(&candidates))?
        .into_iter()
        .filter(|(c, p)| candidates.contains(p) && game.get(p) == Some(c))
        .map(|(_, p)| p)
        .collect();
    out.sort();
    Ok(out)
}

/// Decompile a whole vpk into source form at `dest_dir` (structure preserved):
/// sounds → audio, textures → png, other resources → text, the rest copied
/// raw. Async + spawn_blocking — big paks take a while and the UI must stay
/// responsive.
#[tauri::command]
pub async fn decompile_vpk_all(
    helper_path: String,
    vpk: String,
    dest_dir: String,
) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        crate::vpk::decompile_all(&helper_path, &vpk, &dest_dir)
    })
    .await
    .map_err(|e| format!("decompile task panicked: {e}"))?
}

/// Which sound event(s) reference a given `.vsnd`: one hit per (file, event,
/// array) that contains the ref in its entries.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RefEventHit {
    pub reference: String,
    pub events_relpath: String,
    pub event_name: String,
    pub array_key: String,
}

/// Reverse-lookup: which events (in the local vanilla merge base) reference
/// each of `refs`. Used by the import review to turn a pack's stock-path
/// replacement files into proper array entries on their owning events instead
/// of raw file overwrites. Best-effort: only soundevents files already
/// decompiled under `vanilla_root` are scanned.
#[tauri::command]
pub async fn events_for_refs(
    vanilla_root: String,
    refs: Vec<String>,
) -> Result<Vec<RefEventHit>, String> {
    // Reads + brace-parses every decompiled vanilla soundevents file.
    tauri::async_runtime::spawn_blocking(move || events_for_refs_blocking(vanilla_root, refs))
        .await
        .map_err(|e| e.to_string())?
}

fn events_for_refs_blocking(
    vanilla_root: String,
    refs: Vec<String>,
) -> Result<Vec<RefEventHit>, String> {
    use std::collections::HashSet;
    let want: HashSet<&str> = refs.iter().map(|s| s.as_str()).collect();
    if want.is_empty() {
        return Ok(vec![]);
    }
    let root = std::path::Path::new(&vanilla_root).join("soundevents");
    let mut out = Vec::new();
    let mut stack = vec![root.clone()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
                continue;
            }
            if p.extension().and_then(|x| x.to_str()) != Some("vsndevts") {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&p) else { continue };
            let Ok(arrays) = kv3_core::list_arrays(&text) else { continue };
            let rel = match p.strip_prefix(&root) {
                Ok(r) => format!("soundevents/{}", r.to_string_lossy().replace('\\', "/")),
                Err(_) => continue,
            };
            for a in arrays {
                for r in &a.entries {
                    if want.contains(r.as_str()) {
                        out.push(RefEventHit {
                            reference: r.clone(),
                            events_relpath: rel.clone(),
                            event_name: a.event_name.clone(),
                            array_key: a.array_key.clone(),
                        });
                    }
                }
            }
        }
    }
    Ok(out)
}

/// Decode a stock track's compiled `.vsnd_c` (from the game's pak) to playable
/// audio for the waveform comparison. `stock_ref` is the `.vsnd` reference; the
/// audio file path is returned. Cached in APP-DATA, not %TEMP%: these paths get
/// persisted in projects (edited adopted entries, "+ Original" layers), and
/// Windows temp cleanup used to leave them dangling ("No such file" at
/// probe/compile time).
#[tauri::command]
pub async fn decode_stock(
    app: tauri::AppHandle,
    helper_path: String,
    pak_path: String,
    stock_ref: String,
) -> Result<String, String> {
    use tauri::Manager;

    let dir = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("decoded");
    tauri::async_runtime::spawn_blocking(move || {
        decode_stock_blocking(&dir, &helper_path, &pak_path, &stock_ref)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// The decode itself: hash (pak, internal ref) into a stable stem under the
/// durable `decoded/` dir, reusing any cached copy (including a surviving one
/// from the pre-durable %TEMP% cache) before decoding fresh.
fn decode_stock_blocking(
    decoded_dir: &std::path::Path,
    helper_path: &str,
    pak_path: &str,
    stock_ref: &str,
) -> Result<String, String> {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};

    let internal = if let Some(stripped) = stock_ref.strip_suffix(".vsnd") {
        format!("{stripped}.vsnd_c")
    } else {
        stock_ref.to_string()
    };

    let mut h = DefaultHasher::new();
    pak_path.hash(&mut h);
    internal.hash(&mut h);
    let _ = std::fs::create_dir_all(decoded_dir);
    let out_base = decoded_dir.join(format!("stock_{:016x}", h.finish()));

    // Reuse a cached decode if present (any extension). Also adopt a
    // surviving copy from the old %TEMP% cache (same hashed stem) so
    // pre-existing projects heal without a re-decode.
    let old_base =
        std::env::temp_dir().join("deadlock-intro-tool").join(format!("stock_{:016x}", h.finish()));
    for ext in ["mp3", "wav", "aac"] {
        let cached = out_base.with_extension(ext);
        if cached.exists() {
            return Ok(cached.to_string_lossy().into_owned());
        }
        let old = old_base.with_extension(ext);
        if old.exists() && std::fs::copy(&old, &cached).is_ok() {
            return Ok(cached.to_string_lossy().into_owned());
        }
    }

    crate::vpk::decode(helper_path, pak_path, &internal, &out_base.to_string_lossy())
}

/// Whether two files have byte-identical contents. Used by the import flow to
/// tell "this pack ships the SAME audio I already imported" (skip) from "same
/// file name, different sound" (swap to the new pack's version). A missing
/// file reads as NOT identical, so a broken/pruned decode cache heals by
/// re-importing.
#[tauri::command]
pub async fn files_identical(a: String, b: String) -> Result<bool, String> {
    // Byte compares of audio files - off the UI thread.
    tauri::async_runtime::spawn_blocking(move || {
        let (Ok(ma), Ok(mb)) = (std::fs::metadata(&a), std::fs::metadata(&b)) else {
            return Ok(false);
        };
        if ma.len() != mb.len() {
            return Ok(false);
        }
        let (Ok(ba), Ok(bb)) = (std::fs::read(&a), std::fs::read(&b)) else {
            return Ok(false);
        };
        Ok(ba == bb)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// One stale track/layer source path to repair, plus the `.vsnd` reference
/// that originally produced it when the project still knows it.
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HealItem {
    pub path: String,
    #[serde(default)]
    pub imported_ref: Option<String>,
}

#[derive(serde::Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct HealedSource {
    pub path: String,
    pub healed: String,
}

/// Repair song/layer sources whose decoded audio vanished (the pre-durable
/// decode cache lived in %TEMP% and Windows cleanup deletes it). Per item:
/// skip if the file still exists; else look for the same hashed stem in the
/// durable `decoded/` dir (identical hash = identical pak+ref = identical
/// audio); else re-decode the ref - cached pack dirs first (a rename-trick
/// mod's audio sits at a stock ref, so the game pak would give the wrong
/// sound), the game pak last. Unhealable items are simply omitted.
#[tauri::command]
pub async fn heal_missing_sources(
    app: tauri::AppHandle,
    helper_path: String,
    pak_path: String,
    items: Vec<HealItem>,
) -> Vec<HealedSource> {
    use tauri::Manager;
    let Ok(data) = app.path().app_data_dir() else {
        return vec![];
    };
    let decoded = data.join("decoded");
    let packs = data.join("packs");
    tauri::async_runtime::spawn_blocking(move || {
        let pack_dirs: Vec<std::path::PathBuf> = std::fs::read_dir(&packs)
            .map(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect())
            .unwrap_or_default();
        let mut done: std::collections::HashMap<String, String> = std::collections::HashMap::new();
        let mut out: Vec<HealedSource> = Vec::new();
        for item in items {
            if let Some(healed) = done.get(&item.path) {
                out.push(HealedSource { path: item.path, healed: healed.clone() });
                continue;
            }
            let p = std::path::Path::new(&item.path);
            if p.exists() {
                continue;
            }
            let mut healed: Option<String> = None;
            let stem = p
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            if stem.starts_with("stock_") {
                healed = ["mp3", "wav", "aac"]
                    .iter()
                    .map(|e| decoded.join(&stem).with_extension(e))
                    .find(|c| c.exists())
                    .map(|c| c.to_string_lossy().into_owned());
            }
            if healed.is_none() && !helper_path.is_empty() {
                if let Some(r) = item.imported_ref.as_deref().filter(|r| !r.is_empty()) {
                    let internal = r
                        .strip_suffix(".vsnd")
                        .map(|s| format!("{s}.vsnd_c"))
                        .unwrap_or_else(|| r.to_string());
                    let mut sources: Vec<String> = pack_dirs
                        .iter()
                        .filter(|d| d.join(&internal).exists())
                        .map(|d| d.to_string_lossy().into_owned())
                        .collect();
                    if !pak_path.is_empty() {
                        sources.push(pak_path.clone());
                    }
                    healed = sources
                        .iter()
                        .find_map(|src| decode_stock_blocking(&decoded, &helper_path, src, r).ok());
                }
            }
            if let Some(h) = healed {
                done.insert(item.path.clone(), h.clone());
                out.push(HealedSource { path: item.path, healed: h });
            }
        }
        out
    })
    .await
    .unwrap_or_default()
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RefreshResult {
    /// The app-managed dir the fresh `soundevents/` tree was written into. The
    /// frontend points `vanillaRoot` here so merges read the current game data.
    pub vanilla_root: String,
    /// Relative events paths successfully refreshed.
    pub refreshed: Vec<String>,
    /// `"<relpath>: <error>"` for any that couldn't be decompiled.
    pub failed: Vec<String>,
}

/// Refresh the merge base from the live game pak: decompile each `<relpath>_c`
/// out of `pak_path` into an app-managed `vanilla/` dir, so compile merges into
/// the CURRENT game data instead of a stale snapshot (fixes drifted stock refs).
/// Non-destructive — never touches the user's own files.
#[tauri::command]
pub fn refresh_vanilla(
    app: tauri::AppHandle,
    helper_path: String,
    pak_path: String,
    relpaths: Vec<String>,
) -> Result<RefreshResult, String> {
    use tauri::Manager;
    // The #1 support case: a FOLDER pasted into the Game pak box. Every helper
    // call then fails with a baffling ".NET Access to the path is denied" and
    // the dir-transparent vpk layer reports "not in cache" per file - say
    // what is actually wrong, and where the pak really is when we can tell.
    {
        let pk = std::path::Path::new(pak_path.trim().trim_matches('"'));
        if pak_path.trim().is_empty() {
            return Err("Game pak is not set - open Settings and run Auto-detect, or pick Deadlock/game/citadel/pak01_dir.vpk".into());
        }
        if !pk.is_file() {
            let hint = resolve_pak_file(pk)
                .map(|r| format!(" - it looks like you meant {}", slash(&r)))
                .unwrap_or_default();
            return Err(format!(
                "Game pak must be the pak01_dir.vpk FILE, but Settings points at {}{}{hint}",
                pak_path,
                if pk.is_dir() { " (a folder)" } else { " (not found)" }
            ));
        }
    }
    let dest_root = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("vanilla");
    // Decompile in parallel: the full-pak sweep refreshes ~50 files and every
    // decompile is a helper-process spawn costing a few hundred ms, so serial
    // would make a "Fix for new patch" run take tens of seconds.
    let next = std::sync::atomic::AtomicUsize::new(0);
    let refreshed_m = std::sync::Mutex::new(Vec::new());
    let failed_m = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for _ in 0..relpaths.len().clamp(1, 8) {
            s.spawn(|| loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(rel) = relpaths.get(i) else { break };
                let rel_trim = rel.trim_matches('/');
                let internal = format!("{rel_trim}_c");
                let dest = dest_root.join(rel_trim);
                if let Some(parent) = dest.parent() {
                    if let Err(e) = std::fs::create_dir_all(parent) {
                        failed_m.lock().unwrap().push(format!("{rel}: {e}"));
                        continue;
                    }
                }
                match crate::vpk::decompile_from_vpk(
                    &helper_path,
                    &pak_path,
                    &internal,
                    &dest.to_string_lossy(),
                ) {
                    Ok(_) => refreshed_m.lock().unwrap().push(rel.clone()),
                    Err(e) => failed_m.lock().unwrap().push(format!("{rel}: {e}")),
                }
            });
        }
    });
    let refreshed = refreshed_m.into_inner().unwrap();
    let failed = failed_m.into_inner().unwrap();
    if refreshed.is_empty() && !failed.is_empty() {
        return Err(failed.join("; "));
    }
    Ok(RefreshResult {
        vanilla_root: dest_root.to_string_lossy().into_owned(),
        refreshed,
        failed,
    })
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolsPaths {
    pub csdk_root: String,
    pub ffmpeg_path: String,
}

/// One-stop tools setup: download the prebuilt tools bundle (trimmed CSDK
/// compiler + static ffmpeg, ~434 MB zipped / ~1.1 GB on disk) and unpack it
/// into app-data `tools/`, returning the resulting paths for settings. Uses
/// Windows' bundled `curl.exe` + `tar.exe` (bsdtar reads zip) so no extra
/// crates are needed. Blocking work runs on a background thread.
#[tauri::command]
pub async fn download_tools(app: tauri::AppHandle, url: String) -> Result<ToolsPaths, String> {
    use tauri::Manager;
    // The URL comes in from the frontend; pin it to our own releases before it
    // ever reaches curl's argv (see neturl.rs).
    crate::neturl::check_https_url(&url, crate::neturl::GH_HOSTS)?;
    let tools_root = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("tools");
    tauri::async_runtime::spawn_blocking(move || {
        // Prefer the Windows-native curl/tar in System32: a bare name could
        // resolve to MSYS/GNU builds on PATH, and GNU tar treats `C:` in a
        // path as a remote host ("Cannot connect to C: resolve failed").
        let sys32 = std::env::var("WINDIR")
            .map(|w| std::path::PathBuf::from(w).join("System32"))
            .unwrap_or_else(|_| std::path::PathBuf::from(r"C:\Windows\System32"));
        let pick = |name: &str| -> String {
            let native = sys32.join(format!("{name}.exe"));
            if native.exists() {
                native.to_string_lossy().into_owned()
            } else {
                name.to_string()
            }
        };
        std::fs::create_dir_all(&tools_root).map_err(|e| e.to_string())?;
        let zip = tools_root.join("eim_tools_download.zip");
        let out = crate::procutil::quiet(pick("curl"))
            .args(["-L", "--fail", "-sS", "-o"])
            .arg(&zip)
            // `--` ends option parsing so the URL can never be read as a flag.
            .arg("--")
            .arg(&url)
            .output()
            .map_err(|e| format!("launching curl: {e}"))?;
        if !out.status.success() {
            return Err(format!(
                "download failed: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
        let out = crate::procutil::quiet(pick("tar"))
            .args(["-xf", &zip.to_string_lossy(), "-C", &tools_root.to_string_lossy()])
            .output()
            .map_err(|e| format!("launching tar: {e}"))?;
        if !out.status.success() {
            return Err(format!(
                "extract failed: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
        let _ = std::fs::remove_file(&zip);
        // Bundle layout drifted between versions: v1 wrapped everything in an
        // EIM_Tools/ folder, v2 has csdk/ and ffmpeg/ at the top level.
        // Accept both - expecting only the wrapper made every v2 download
        // end in "resourcecompiler.exe not found".
        let root = if tools_root.join("EIM_Tools").join("csdk").is_dir() {
            tools_root.join("EIM_Tools")
        } else {
            tools_root.clone()
        };
        let csdk = root.join("csdk");
        let compiler = csdk
            .join("game")
            .join("bin_tools")
            .join("win64")
            .join("resourcecompiler.exe");
        if !compiler.exists() {
            return Err(format!(
                "bundle unpacked but resourcecompiler.exe not found at {}",
                compiler.display()
            ));
        }
        let ffmpeg = root.join("ffmpeg").join("ffmpeg.exe");
        Ok(ToolsPaths {
            csdk_root: csdk.to_string_lossy().into_owned(),
            ffmpeg_path: if ffmpeg.exists() {
                ffmpeg.to_string_lossy().into_owned()
            } else {
                String::new()
            },
        })
    })
    .await
    .map_err(|e| format!("download task panicked: {e}"))?
}

/// Automatic ffmpeg setup: download the small ffmpeg-only bundle (~110 MB,
/// static ffmpeg + ffprobe) into app-data `tools/ffmpeg/` and return the
/// ffmpeg.exe path. Called by the frontend on boot when no ffmpeg is
/// configured anywhere - the app can't read or convert audio without it.
#[tauri::command]
pub async fn download_ffmpeg(app: tauri::AppHandle, url: String) -> Result<String, String> {
    use tauri::Manager;
    crate::neturl::check_https_url(&url, crate::neturl::GH_HOSTS)?;
    let tools_root = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("tools");
    tauri::async_runtime::spawn_blocking(move || {
        let sys32 = std::env::var("WINDIR")
            .map(|w| std::path::PathBuf::from(w).join("System32"))
            .unwrap_or_else(|_| std::path::PathBuf::from(r"C:\Windows\System32"));
        let pick = |name: &str| -> String {
            let native = sys32.join(format!("{name}.exe"));
            if native.exists() {
                native.to_string_lossy().into_owned()
            } else {
                name.to_string()
            }
        };
        std::fs::create_dir_all(&tools_root).map_err(|e| e.to_string())?;
        let zip = tools_root.join("eim_ffmpeg_download.zip");
        let out = crate::procutil::quiet(pick("curl"))
            .args(["-L", "--fail", "-sS", "-o"])
            .arg(&zip)
            .arg("--")
            .arg(&url)
            .output()
            .map_err(|e| format!("launching curl: {e}"))?;
        if !out.status.success() {
            return Err(format!(
                "download failed: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
        let out = crate::procutil::quiet(pick("tar"))
            .args(["-xf", &zip.to_string_lossy(), "-C", &tools_root.to_string_lossy()])
            .output()
            .map_err(|e| format!("launching tar: {e}"))?;
        if !out.status.success() {
            return Err(format!(
                "extract failed: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
        let _ = std::fs::remove_file(&zip);
        let ffmpeg = tools_root.join("ffmpeg").join("ffmpeg.exe");
        if !ffmpeg.exists() {
            return Err(format!(
                "bundle unpacked but ffmpeg.exe not found at {}",
                ffmpeg.display()
            ));
        }
        Ok(ffmpeg.to_string_lossy().into_owned())
    })
    .await
    .map_err(|e| format!("download task panicked: {e}"))?
}

/// Enumerate every `.vsndevts` file in the game pak (relpaths with the compiled
/// `_c` suffix stripped), so the "Fix for new patch" sweep can account for every
/// sound-event file instead of a hardcoded few. The frontend filters out hero
/// files (browsed live by the Heroes tab) and voiceline/vo files.
#[tauri::command]
pub fn list_soundevent_files(
    helper_path: String,
    pak_path: String,
) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = crate::vpk::list(&helper_path, &pak_path, Some("soundevents/"))?
        .into_iter()
        .filter(|e| e.ends_with(".vsndevts_c"))
        .map(|e| e[..e.len() - 2].to_string())
        .collect();
    out.sort();
    out.dedup();
    Ok(out)
}

/// Best-effort Blender autodetect: the Steam install in any library, else the
/// newest `C:\Program Files\Blender Foundation\Blender X.Y`.
fn find_blender() -> Option<std::path::PathBuf> {
    for lib in steam_libraries() {
        let p = lib.join("steamapps/common/Blender/blender.exe");
        if p.exists() {
            return Some(p);
        }
    }
    let mut best: Option<std::path::PathBuf> = None;
    if let Ok(rd) = std::fs::read_dir(r"C:\Program Files\Blender Foundation") {
        let mut dirs: Vec<_> = rd.flatten().map(|e| e.path()).collect();
        dirs.sort(); // version-named folders - the last sorts newest
        for d in dirs.into_iter().rev() {
            let p = d.join("blender.exe");
            if p.exists() {
                best = Some(p);
                break;
            }
        }
    }
    best
}

/// Auto-rig a custom model onto a hero's skeleton via headless Blender:
/// weight transfer from the hero's own body ("transfer"), a one-bone rigid
/// bind ("rigid"), or a rig-preserving cleanup pass ("clean": bake transforms,
/// strip vertex colors, fix names, bind weightless meshes - for hand-rigged
/// models that preflight rejects). Returns { outFbx, note, blender } - the
/// produced FBX feeds the normal mesh-pick flow.
#[tauri::command]
pub async fn model_autorig(
    blender_path: Option<String>,
    hero_glb: String,
    model_path: String,
    out_fbx: String,
    mode: String,
    rigid_bone: Option<String>,
) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        // Explorer's "Copy as path" wraps in quotes - strip them or the
        // exists() check fails on a perfectly good path.
        let blender = match blender_path
            .as_deref()
            .map(|p| p.trim().trim_matches('"'))
            .filter(|p| !p.is_empty())
        {
            Some(p) => std::path::PathBuf::from(p),
            None => find_blender().ok_or(
                "Blender not found - install it (free, also on Steam) or set its path in Settings",
            )?,
        };
        let note = crate::models::autorig(
            &blender,
            std::path::Path::new(&hero_glb),
            std::path::Path::new(&model_path),
            std::path::Path::new(&out_fbx),
            &mode,
            rigid_bone.as_deref(),
        )?;
        Ok(serde_json::json!({
            "outFbx": out_fbx,
            "note": note,
            "blender": blender.to_string_lossy(),
        }))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Scan the Deadlock addons folder for occupied `pakNN_dir.vpk` slots + the next
/// free one (drives the install slot picker UI).
#[tauri::command]
pub fn scan_addon_slots(addons_dir: String) -> SlotScan {
    install::scan_slots(std::path::Path::new(&addons_dir))
}

/// Installed paks whose copies of shared sound event files hide events the
/// game has (built from older game data): see `stalesounds`. Decompiles are
/// cached in app-data, so only the first scan after an update or install is slow.
#[tauri::command]
pub async fn stale_addon_sounds(
    app: tauri::AppHandle,
    addons_dir: String,
    helper_path: String,
    pak_path: String,
) -> Result<crate::stalesounds::StaleSounds, String> {
    use tauri::Manager;
    let cache = app.path().app_data_dir().map_err(|e| e.to_string())?.join("stale_sounds");
    tauri::async_runtime::spawn_blocking(move || {
        crate::stalesounds::scan(
            std::path::Path::new(&addons_dir),
            &helper_path,
            std::path::Path::new(&pak_path),
            &cache,
        )
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Put the `citadel/addons` search path back into gameinfo.gi after a game
/// update rewrote the file (installed paks silently stop loading until then).
/// Returns `(changed, note)`; a mod manager's profile mount is left alone.
#[tauri::command]
pub fn enable_addons_searchpath(addons_dir: String) -> Result<(bool, String), String> {
    install::enable_addons(std::path::Path::new(&addons_dir))
}

/// Install a compiled `.vpk` into Deadlock's `game/citadel/addons` folder.
/// `slot = None` auto-picks: the remembered `reuse_slot` when its file still
/// byte-matches `reuse_bytes` (our previous install), else the lowest free
/// slot. `Some(n)` overwrites slot `n` (backing up any existing occupant).
/// `patch_gameinfo` adds the addons search path to `gameinfo.gi` if missing.
#[tauri::command]
pub fn install_to_game(
    src_vpk: String,
    addons_dir: String,
    slot: Option<u32>,
    reuse_slot: Option<u32>,
    reuse_bytes: Option<u64>,
    patch_gameinfo: bool,
) -> Result<InstallResult, String> {
    install::install(
        std::path::Path::new(&src_vpk),
        std::path::Path::new(&addons_dir),
        slot,
        reuse_slot.zip(reuse_bytes),
        patch_gameinfo,
    )
}

// --- Custom-game hosting (Custom Server tab) ---------------------------------

/// Report whether the install is ready to host (exe present + both gameinfo edits).
#[tauri::command]
pub fn host_status(deadlock_root: String) -> crate::host::HostStatus {
    crate::host::status(std::path::Path::new(&deadlock_root))
}

/// Apply the two `gameinfo.gi` edits that enable dedicated P2P hosting (backed up).
#[tauri::command]
pub fn setup_hosting(deadlock_root: String) -> Result<crate::host::HostStatus, String> {
    crate::host::setup(std::path::Path::new(&deadlock_root))
}

/// Remove the hosting edits (leaves the addons search path intact).
#[tauri::command]
pub fn revert_hosting(deadlock_root: String) -> Result<crate::host::HostStatus, String> {
    crate::host::revert(std::path::Path::new(&deadlock_root))
}

/// Shared host state: what the server this app most recently launched was
/// started with. Lives in Tauri-managed state so *any* window (main UI or the
/// F8 mod-menu overlay) can drive the same server without passing values
/// around. All None until a host is launched from the app.
#[derive(Default)]
pub struct HostState {
    pub rcon_password: std::sync::Mutex<Option<String>>,
    /// The map the server was launched on (overlay actions target it).
    pub map: std::sync::Mutex<Option<String>>,
    /// Deadlock root the server was launched from (for connect-id lookups).
    pub deadlock_root: std::sync::Mutex<Option<String>>,
    /// PID of the launched server process - liveness polls check the process
    /// table instead of poking the game's network port (see host_info).
    pub pid: std::sync::Mutex<Option<u32>>,
    /// Auto-prep progress: None (off) | "waiting" | "done" | "failed: <why>".
    /// The panel shows this so the prep isn't an invisible background mystery.
    pub prep: std::sync::Mutex<Option<String>>,
    /// Bumped on every launch; a prep thread exits when superseded, so a stale
    /// thread can't keep hammering a NEW server with an OLD password (repeated
    /// auth failures get the source IP banned for "rcon hacking attempts").
    pub prep_gen: std::sync::Mutex<u64>,
}

/// Is the launched server process still alive? Process-table lookup, NOT a
/// TCP probe: the RCON socket IS the game port, and connect-and-drop pokes
/// every 2.5s while someone is playing caused server frame stalls and flaky
/// loopback sessions. tasklist is slow-ish but this runs on a worker thread.
fn host_pid_alive(pid: u32) -> bool {
    let out = match crate::procutil::quiet("tasklist")
        .args(["/FI", &format!("PID eq {pid}"), "/FO", "CSV", "/NH"])
        .output()
    {
        Ok(o) => o,
        Err(_) => return false,
    };
    String::from_utf8_lossy(&out.stdout).contains(&format!("\"{pid}\""))
}

/// Launch the installed client as a dedicated host on `map`. Refuses when a
/// server is already listening on the RCON/game port - a second launch can't
/// bind, and storing its fresh password would desync RCON from the server
/// that's actually running. Stores password/map/root in shared state and also
/// returns the password (with the PID) for display.
#[tauri::command]
pub async fn launch_host(
    app: tauri::AppHandle,
    state: tauri::State<'_, HostState>,
    deadlock_root: String,
    map: String,
    max_players: Option<u32>,
    auto_prep: Option<bool>,
) -> Result<crate::host::LaunchInfo, String> {
    let root2 = deadlock_root.clone();
    let map2 = map.clone();
    let info = tauri::async_runtime::spawn_blocking(move || {
        // One-shot TCP probe is fine HERE (nobody is mid-match on a server
        // we're about to double-launch); the recurring liveness polls must
        // not touch the port - see host_pid_alive.
        if crate::rcon::server_listening() {
            return Err(
                "A dedicated server is already running (port 27015 is in use). Use the running one, or close its console window first."
                    .to_string(),
            );
        }
        crate::host::launch(std::path::Path::new(&root2), &map2, max_players)
    })
    .await
    .map_err(|e| e.to_string())??;
    *state.pid.lock().unwrap() = Some(info.pid);
    *state.rcon_password.lock().unwrap() = Some(info.rcon_password.clone());
    let resolved_map = if map.trim().is_empty() { "dl_midtown".to_string() } else { map.trim().to_string() };
    *state.map.lock().unwrap() = Some(resolved_map.clone());
    *state.deadlock_root.lock().unwrap() = Some(deadlock_root);

    // Auto-prep (on by default): once the server accepts RCON, turn cheats on
    // and restart the map once. A freshly-restarted map is the reliable join
    // state (launch-state joins load broken worlds), and changelevel itself is
    // cheat-flagged on current builds. Runs on its own thread so it survives
    // the UI navigating away. RCON only opens after the map finishes loading -
    // with a big addons folder that can take minutes, so retry for 5 - and the
    // outcome is written to HostState.prep so the panel can show it.
    let gen = {
        let mut g = state.prep_gen.lock().unwrap();
        *g += 1;
        *g
    };
    if auto_prep.unwrap_or(true) {
        let pw = info.rcon_password.clone();
        let app2 = app.clone();
        *state.prep.lock().unwrap() = Some("waiting".into());
        std::thread::spawn(move || {
            use tauri::Manager;
            let superseded = || *app2.state::<HostState>().prep_gen.lock().unwrap() != gen;
            let set_prep = |v: &str| {
                let s = app2.state::<HostState>();
                if *s.prep_gen.lock().unwrap() == gen {
                    *s.prep.lock().unwrap() = Some(v.to_string());
                }
            };
            let mut auth_fails = 0u32;
            for _ in 0..60u32 {
                std::thread::sleep(std::time::Duration::from_secs(5));
                if superseded() {
                    return;
                }
                match crate::rcon::exec_auto(&pw, "sv_cheats 1") {
                    Ok(_) => {
                        let _ = crate::rcon::exec_auto(&pw, &format!("changelevel {resolved_map}"));
                        set_prep("done");
                        return;
                    }
                    // NEVER hammer failed auths: ~10 of them get the source IP
                    // banned ("Banning x.x.x.x for rcon hacking attempts") and
                    // then ALL RCON is dead until the server restarts. During
                    // boot the server can accept TCP before the +rcon_password
                    // convar applies, so give it 3 well-spaced chances only.
                    Err(e) if e.starts_with("RCON auth failed") => {
                        auth_fails += 1;
                        if auth_fails >= 3 {
                            set_prep("failed: RCON rejected the password - restart the server console (bans and stale state clear on restart)");
                            return;
                        }
                        std::thread::sleep(std::time::Duration::from_secs(25));
                    }
                    // Not reachable yet (still booting) - keep waiting.
                    Err(_) => {}
                }
            }
            set_prep("failed: the server never accepted RCON within 5 minutes");
        });
    } else {
        *state.prep.lock().unwrap() = None;
    }
    Ok(info)
}

/// Launch Deadlock (normal client, via Steam) to test an installed mod in a real
/// match. `deadlock_root` is only used as an exe fallback if Steam can't start.
#[tauri::command]
pub fn launch_game(deadlock_root: Option<String>) -> Result<(), String> {
    let root = deadlock_root.filter(|s| !s.is_empty());
    crate::host::launch_game(root.as_deref().map(std::path::Path::new))
}

/// Send a single RCON command to the server launched from this app and return
/// its console output. Uses the password stashed by `launch_host`. Async: this
/// is TCP with multi-second connect timeouts - sync would freeze the window.
#[tauri::command]
pub async fn rcon_exec(state: tauri::State<'_, HostState>, command: String) -> Result<String, String> {
    let pw = state
        .rcon_password
        .lock()
        .unwrap()
        .clone()
        .ok_or("No host running from this app yet - click \"Host game now\" first.")?;
    tauri::async_runtime::spawn_blocking(move || crate::rcon::exec_auto(&pw, &command))
        .await
        .map_err(|e| e.to_string())?
}

/// Whether the app-launched server can take commands: a password was stored
/// AND its process is still alive. (The old password-only check kept saying
/// "ready" forever after the server died.)
#[tauri::command]
pub async fn rcon_ready(state: tauri::State<'_, HostState>) -> Result<bool, String> {
    let Some(pid) = *state.pid.lock().unwrap() else {
        return Ok(false);
    };
    if state.rcon_password.lock().unwrap().is_none() {
        return Ok(false);
    }
    tauri::async_runtime::spawn_blocking(move || host_pid_alive(pid))
        .await
        .map_err(|e| e.to_string())
}

/// Everything a panel needs to reflect the app-launched server in one call:
/// launched-from-here, actually-listening, the launched map, and the P2P
/// connect id parsed from console.log (once the server logged it).
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostInfo {
    pub launched: bool,
    pub listening: bool,
    pub map: Option<String>,
    pub connect_id: Option<String>,
    /// Auto-prep progress: "waiting" | "done" | "failed" (None = prep off).
    pub prep: Option<String>,
}

#[tauri::command]
pub async fn host_info(state: tauri::State<'_, HostState>) -> Result<HostInfo, String> {
    let launched = state.rcon_password.lock().unwrap().is_some();
    let pid = *state.pid.lock().unwrap();
    let map = state.map.lock().unwrap().clone();
    let root = state.deadlock_root.lock().unwrap().clone();
    let prep = state.prep.lock().unwrap().clone();
    tauri::async_runtime::spawn_blocking(move || {
        // "listening" = the launched process is still alive. Deliberately NOT
        // a TCP probe: the RCON socket is the game port, and poking it every
        // poll caused server frame stalls / flaky loopback connects mid-match.
        let listening = pid.is_some_and(host_pid_alive);
        let connect_id = root
            .as_deref()
            .and_then(|r| crate::host::connect_id(std::path::Path::new(r)));
        HostInfo { launched, listening, map, connect_id, prep }
    })
    .await
    .map_err(|e| e.to_string())
}

/// Tail the dedicated server's `console.log` (written by `-condebug`). Reads only
/// the last `max_bytes` (default 96 KiB) so polling stays cheap even as the log
/// grows, and drops a partial leading line. This is the in-app replacement for
/// the server console window (which is blank under `tauri dev`).
#[tauri::command]
pub fn read_server_log(deadlock_root: String, max_bytes: Option<u64>) -> Result<String, String> {
    use std::io::{Read, Seek, SeekFrom};
    let path = std::path::Path::new(&deadlock_root)
        .join("game")
        .join("citadel")
        .join("console.log");
    let mut f = match std::fs::File::open(&path) {
        Ok(f) => f,
        // No log yet (server never started) — empty, not an error.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(String::new()),
        Err(e) => return Err(format!("opening console.log: {e}")),
    };
    let len = f.metadata().map_err(|e| e.to_string())?.len();
    let cap = max_bytes.unwrap_or(96 * 1024).max(1024);
    let start = len.saturating_sub(cap);
    f.seek(SeekFrom::Start(start)).map_err(|e| e.to_string())?;
    let mut buf = Vec::new();
    f.read_to_end(&mut buf).map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&buf);
    // If we seeked into the middle of the file, drop the partial first line.
    let trimmed = if start > 0 {
        text.find('\n').map(|i| &text[i + 1..]).unwrap_or(&text)
    } else {
        &text
    };
    Ok(trimmed.to_string())
}

/// The server's P2P connect id ([A:1:…]) from console.log, once it's up.
#[tauri::command]
pub fn host_connect_id(deadlock_root: String) -> Option<String> {
    crate::host::connect_id(std::path::Path::new(&deadlock_root))
}

#[derive(serde::Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DetectedPaths {
    pub csdk_root: Option<String>,
    pub resource_compiler: Option<String>,
    pub deadlock_pak: Option<String>,
    pub addons_dir: Option<String>,
    pub ffmpeg: Option<String>,
    pub vpk_helper: Option<String>,
    /// CS2 install with Workshop Tools (Model Replacement's compiler).
    pub cs2_root: Option<String>,
}

fn exists(p: &std::path::Path) -> bool {
    p.exists()
}

/// Read Steam's install path: the per-user registry key first, then the
/// machine-wide one (Steam installed from an admin/other account leaves HKCU
/// empty), then the stock location as a last resort.
fn steam_path() -> Option<std::path::PathBuf> {
    let reg_value = |key: &str, name: &str| -> Option<std::path::PathBuf> {
        let out = crate::procutil::quiet("reg").args(["query", key, "/v", name]).output().ok()?;
        let text = String::from_utf8_lossy(&out.stdout);
        // Line looks like: `    SteamPath    REG_SZ    c:/program files (x86)/steam`
        for line in text.lines() {
            if let Some(idx) = line.find("REG_SZ") {
                let val = line[idx + "REG_SZ".len()..].trim();
                if !val.is_empty() {
                    return Some(std::path::PathBuf::from(val));
                }
            }
        }
        None
    };
    reg_value(r"HKCU\SOFTWARE\Valve\Steam", "SteamPath")
        .or_else(|| reg_value(r"HKLM\SOFTWARE\WOW6432Node\Valve\Steam", "InstallPath"))
        .or_else(|| {
            let stock = std::path::PathBuf::from(r"C:\Program Files (x86)\Steam");
            stock.join("steamapps").is_dir().then_some(stock)
        })
}

/// All Steam library roots: the base install plus every `path` in
/// `libraryfolders.vdf`.
fn steam_libraries() -> Vec<std::path::PathBuf> {
    let mut libs = Vec::new();
    let Some(steam) = steam_path() else { return libs };
    libs.push(steam.clone());
    let vdf = steam.join("steamapps").join("libraryfolders.vdf");
    if let Ok(text) = std::fs::read_to_string(&vdf) {
        // Grab each `"path"   "<value>"` (value may contain escaped backslashes).
        for line in text.lines() {
            let t = line.trim();
            if let Some(rest) = t.strip_prefix("\"path\"") {
                if let Some(start) = rest.find('"') {
                    if let Some(end) = rest[start + 1..].find('"') {
                        let raw = &rest[start + 1..start + 1 + end];
                        libs.push(std::path::PathBuf::from(raw.replace("\\\\", "\\")));
                    }
                }
            }
        }
    }
    // Fallback sweep: Steam libraries the registry/vdf lookup missed (Steam
    // installed by another account, the app elevated under a different user
    // hive, a hand-made library folder). The common conventions on every
    // drive letter - cheap existence probes, and only roots that hold a
    // steamapps/ tree count.
    for letter in b'C'..=b'Z' {
        let drive = format!("{}:\\", letter as char);
        if !std::path::Path::new(&drive).is_dir() {
            continue; // one probe per absent letter, not seven
        }
        for rel in [
            "SteamLibrary",
            "Steam",
            "SteamGames",
            "Games\\Steam",
            "Games\\SteamLibrary",
            "Program Files (x86)\\Steam",
            "Program Files\\Steam",
        ] {
            let root = std::path::PathBuf::from(&drive).join(rel);
            if root.join("steamapps").is_dir() && !libs.iter().any(|l| same_path(l, &root)) {
                libs.push(root);
            }
        }
    }
    libs
}

/// Locate the Deadlock install (the dir containing `game/citadel`) across Steam
/// libraries.
fn deadlock_root() -> Option<std::path::PathBuf> {
    for lib in steam_libraries() {
        let root = lib.join("steamapps").join("common").join("Deadlock");
        if root.join("game").join("citadel").is_dir() {
            return Some(root);
        }
    }
    None
}

/// CS2 install WITH the Workshop Tools (the current-schema Source 2 compiler
/// Model Replacement needs - CSDK12 can't allocate the modern skeleton nodes).
fn cs2_tools_root() -> Option<std::path::PathBuf> {
    for lib in steam_libraries() {
        let root = lib
            .join("steamapps")
            .join("common")
            .join("Counter-Strike Global Offensive");
        if root.join("game/bin/win64/resourcecompiler.exe").exists() {
            return Some(root);
        }
    }
    None
}

/// Look for a Reduced/Citadel SDK (a dir with `game/bin_tools/win64/
/// resourcecompiler.exe`) under a few likely parents.
fn find_csdk(home: &std::path::Path, exe_dir: Option<&std::path::Path>) -> Option<std::path::PathBuf> {
    let rc_rel = std::path::Path::new("game/bin_tools/win64/resourcecompiler.exe");
    let mut bases: Vec<std::path::PathBuf> = vec![
        home.join("Desktop").join("DeadlockModding"),
        home.join("Desktop"),
        home.join("Documents"),
        home.to_path_buf(),
    ];
    // Walk a few parents up from the running exe too (dev checkout layout).
    if let Some(mut d) = exe_dir.map(|p| p.to_path_buf()) {
        for _ in 0..6 {
            bases.push(d.clone());
            if !d.pop() {
                break;
            }
        }
    }
    for base in bases {
        // The base itself might be a CSDK.
        if base.join(rc_rel).exists() {
            return Some(base);
        }
        if let Ok(rd) = std::fs::read_dir(&base) {
            for entry in rd.flatten() {
                let p = entry.path();
                if !p.is_dir() {
                    continue;
                }
                let name = p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
                if name.contains("csdk") || name.contains("sdk") {
                    if p.join(rc_rel).exists() {
                        return Some(p);
                    }
                }
            }
        }
    }
    None
}

/// Locate the bundled/dev vpk-helper relative to the running exe.
fn find_vpk_helper(exe_dir: Option<&std::path::Path>, resource_dir: Option<&std::path::Path>) -> Option<String> {
    let mut candidates: Vec<std::path::PathBuf> = Vec::new();
    for base in [exe_dir, resource_dir].into_iter().flatten() {
        candidates.push(base.join("vpk-helper.exe"));
        candidates.push(base.join("vpk-helper").join("vpk-helper.exe"));
        candidates.push(base.join("vpk-helper.dll"));
    }
    // Dev checkout: walk parents looking for the helper. Prefer the self-contained
    // `dist/vpk-helper.exe` (no .NET runtime needed) over the framework-dependent
    // `bin/Release/*.dll` (needs `dotnet` on PATH).
    if let Some(mut d) = exe_dir.map(|p| p.to_path_buf()) {
        for _ in 0..6 {
            for rel in [
                "tools/vpk-helper/dist/vpk-helper.exe",
                "tools/vpk-helper/bin/Release/net10.0/win-x64/vpk-helper.exe",
                "tools/vpk-helper/bin/Release/net10.0/vpk-helper.exe",
                "tools/vpk-helper/bin/Release/net10.0/vpk-helper.dll",
            ] {
                let cand = d.join(rel);
                if cand.exists() {
                    return Some(cand.to_string_lossy().into_owned());
                }
            }
            if !d.pop() {
                break;
            }
        }
    }
    candidates.into_iter().find(|p| exists(p)).map(|p| p.to_string_lossy().into_owned())
}

/// True if a bare `ffmpeg` runs (i.e. it's on PATH).
fn ffmpeg_on_path() -> bool {
    crate::procutil::quiet("ffmpeg")
        .arg("-version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// Best-effort auto-detection of the tool/game paths the user would otherwise
/// type into Setup. Everything is optional — missing items come back as `null`.
#[tauri::command]
pub async fn autodetect_paths(app: tauri::AppHandle) -> DetectedPaths {
    // Directory walks (CSDK search, Steam library sweep) on the UI thread
    // would freeze the window - sync commands run there.
    tauri::async_runtime::spawn_blocking(move || autodetect_paths_blocking(app))
        .await
        .unwrap_or_default()
}

fn autodetect_paths_blocking(app: tauri::AppHandle) -> DetectedPaths {
    use tauri::Manager;
    let exe = std::env::current_exe().ok();
    let exe_dir = exe.as_deref().and_then(|p| p.parent()).map(|p| p.to_path_buf());
    let resource_dir = app.path().resource_dir().ok();
    let home = app
        .path()
        .home_dir()
        .ok()
        .unwrap_or_else(|| std::path::PathBuf::from("."));

    let deadlock = deadlock_root();
    let deadlock_pak = deadlock.as_ref().map(|r| {
        r.join("game/citadel/pak01_dir.vpk").to_string_lossy().replace('\\', "/")
    });
    let deadlock_pak = deadlock_pak.filter(|p| std::path::Path::new(p).exists());

    let addons_dir = deadlock.as_ref().map(|r| {
        r.join("game/citadel/addons").to_string_lossy().replace('\\', "/")
    });
    let addons_dir = addons_dir.filter(|p| std::path::Path::new(p).is_dir());

    // The one-click tools bundle (app-data tools/) wins: it's what the wizard
    // installs for users without a CSDK, and must survive a settings reset.
    let app_data = app.path().app_data_dir().ok();
    // Both bundle layouts: v1 wrapped in EIM_Tools/, v2 bare at tools/.
    let bundled_csdk = app_data.as_ref().and_then(|d| {
        ["EIM_Tools/csdk", "csdk"]
            .iter()
            .map(|rel| d.join("tools").join(rel))
            .find(|c| c.join("game/bin_tools/win64/resourcecompiler.exe").exists())
    });
    let csdk = bundled_csdk.or_else(|| find_csdk(&home, exe_dir.as_deref()));
    let resource_compiler = csdk.as_ref().map(|c| {
        c.join("game/bin_tools/win64/resourcecompiler.exe").to_string_lossy().replace('\\', "/")
    });

    // Bundled ffmpeg beats relying on PATH (fresh machines rarely have one).
    let bundled_ffmpeg = app_data
        .as_ref()
        .and_then(|d| {
            ["EIM_Tools/ffmpeg", "ffmpeg"]
                .iter()
                .map(|rel| d.join("tools").join(rel).join("ffmpeg.exe"))
                .find(|f| f.exists())
        })
        .map(|f| f.to_string_lossy().replace('\\', "/"));

    DetectedPaths {
        csdk_root: csdk.map(|c| c.to_string_lossy().replace('\\', "/")),
        resource_compiler,
        deadlock_pak,
        addons_dir,
        ffmpeg: bundled_ffmpeg.or_else(|| ffmpeg_on_path().then(|| "ffmpeg".into())),
        vpk_helper: find_vpk_helper(exe_dir.as_deref(), resource_dir.as_deref())
            .map(|p| p.replace('\\', "/")),
        cs2_root: cs2_tools_root().map(|p| p.to_string_lossy().replace('\\', "/")),
    }
}

// ---- Model Replacement -----------------------------------------------------
// Custom skinned hero models. Heavy builds run HERE (explicitly, via the tab);
// the normal compile just ships the cached vmdl_c artifact.

/// The hero's vanilla vmdl path (heroes.vdata `m_strModelName`), decompiling
/// and caching heroes.vdata on first use like the hero-materials flow.
#[tauri::command]
pub async fn hero_model_target(
    app: tauri::AppHandle,
    helper_path: String,
    pak_path: String,
    codename: String,
) -> Result<String, String> {
    use tauri::Manager;
    let heroes = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("hero_portraits")
        .join("heroes.vdata");
    tauri::async_runtime::spawn_blocking(move || {
        if !heroes.exists() {
            if let Some(parent) = heroes.parent() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            crate::vpk::decompile_from_vpk(
                &helper_path,
                &pak_path,
                "scripts/heroes.vdata_c",
                &heroes.to_string_lossy(),
            )?;
        }
        let text = std::fs::read_to_string(&heroes).map_err(|e| e.to_string())?;
        hero_model_path(&text, &codename)
            .ok_or_else(|| format!("no model path for hero '{codename}'"))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Decompile the hero's model into the app-data workspace (the Blender kit)
/// and return its bone + material lists.
#[tauri::command]
pub async fn model_workspace(
    app: tauri::AppHandle,
    helper_path: String,
    pak_path: String,
    vmdl_internal: String,
    refresh: Option<bool>,
) -> Result<crate::models::ModelWorkspace, String> {
    use tauri::Manager;
    let root = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("model_swap");
    tauri::async_runtime::spawn_blocking(move || {
        crate::models::workspace(
            &helper_path,
            &pak_path,
            &vmdl_internal,
            &root,
            refresh.unwrap_or(false),
        )
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Model Replacement: the attachments a built model has that no longer match
/// the live game's hero (empty = up to date). Drives the "outdated" badge.
#[tauri::command]
pub async fn model_outdated(
    helper_path: String,
    pak_path: String,
    target_rel: String,
    artifact: String,
) -> Result<Vec<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        crate::models::outdated_attachments(
            &helper_path,
            &pak_path,
            &target_rel,
            std::path::Path::new(&artifact),
        )
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Name-level FBX sanity scan against the hero's bone list.
#[tauri::command]
pub async fn model_preflight(
    fbx_path: String,
    bones: Vec<String>,
    require_rig: Option<bool>,
    // Parallel to `bones` (the workspace's boneLengths): enables the
    // meters/centimeters check. Older callers omit it and skip that check.
    bone_lengths: Option<Vec<f64>>,
) -> Result<crate::models::Preflight, String> {
    tauri::async_runtime::spawn_blocking(move || {
        crate::models::preflight_fbx_kind(
            std::path::Path::new(&fbx_path),
            &bones,
            require_rig.unwrap_or(true),
            bone_lengths.as_deref().unwrap_or(&[]),
        )
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Generate the vmdl + compile via CS2 Workshop Tools + cache the artifact.
#[tauri::command]
pub async fn model_build(
    app: tauri::AppHandle,
    req: crate::models::ModelBuildReq,
) -> Result<crate::models::ModelBuildReport, String> {
    // Stream each step to the tab as it happens - a multi-minute CS2 build
    // behind a bare "Building…" reads as a stuck button.
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    std::thread::spawn(move || {
        use tauri::Emitter;
        for step in rx {
            let _ = app.emit("model://progress", &step);
        }
    });
    tauri::async_runtime::spawn_blocking(move || crate::models::build_with_feed(&req, Some(tx)))
        .await
        .map_err(|e| e.to_string())
}

/// CS2 compilers already running from this install - in practice stuck ones
/// an earlier model build left behind, which block the next build. The tab
/// asks before every hero build and offers to end them.
#[tauri::command]
pub async fn model_compiler_leftovers(cs2_root: String) -> Vec<u32> {
    if cs2_root.trim().is_empty() {
        return Vec::new();
    }
    tauri::async_runtime::spawn_blocking(move || {
        crate::models::leftover_compilers(&crate::models::cs2_compiler_path(std::path::Path::new(&cs2_root)))
    })
    .await
    .unwrap_or_default()
}

/// End the CS2 compilers `model_compiler_leftovers` reports (re-listed here,
/// so only processes running this install's compiler are touched). Returns
/// how many are still running afterwards.
#[tauri::command]
pub async fn end_model_compilers(cs2_root: String) -> usize {
    if cs2_root.trim().is_empty() {
        return 0;
    }
    tauri::async_runtime::spawn_blocking(move || {
        let compiler = crate::models::cs2_compiler_path(std::path::Path::new(&cs2_root));
        for pid in crate::models::leftover_compilers(&compiler) {
            crate::procutil::terminate_pid(pid);
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
        crate::models::leftover_compilers(&compiler).len()
    })
    .await
    .unwrap_or(0)
}

/// Export a game model as glTF. With no `dest_dir` it lands in an app-data
/// cache and is reused (that's what the in-app 3D preview loads); with one,
/// it exports into `<dest_dir>/<model stem>/` as a Blender starting point.
/// Textures ride along as sibling PNGs the .glb references.
#[tauri::command]
pub async fn model_gltf(
    app: tauri::AppHandle,
    helper_path: String,
    pak_path: String,
    model_internal: String,
    dest_dir: Option<String>,
) -> Result<String, String> {
    use tauri::Manager;
    let cache_root = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("model_gltf");
    tauri::async_runtime::spawn_blocking(move || {
        let internal = model_internal.replace('\\', "/");
        let internal_c = if internal.ends_with("_c") { internal.clone() } else { format!("{internal}_c") };
        let stem = internal_c
            .rsplit('/')
            .next()
            .unwrap_or("model")
            .trim_end_matches(".vmdl_c")
            .to_string();
        let (dir, cached) = match dest_dir.as_deref().filter(|d| !d.trim().is_empty()) {
            // Chosen folder: a fresh export in its own subfolder, so two
            // models' textures can't overwrite each other.
            Some(d) => (std::path::Path::new(d).join(&stem), false),
            None => {
                let key: String = internal_c
                    .trim_end_matches(".vmdl_c")
                    .chars()
                    .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                    .collect();
                (cache_root.join(key), true)
            }
        };
        let glb = dir.join(format!("{stem}.glb"));
        if cached && glb.exists() {
            return Ok(glb.to_string_lossy().into_owned());
        }
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        crate::vpk::gltf_from_vpk(&helper_path, &pak_path, &internal_c, &glb.to_string_lossy(), true)?;
        if !glb.exists() {
            return Err(format!("export produced no file at {}", glb.display()));
        }
        Ok(glb.to_string_lossy().into_owned())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Store a picture the app rendered of a model (a data: URL captured from
/// the 3D preview) as that model's card image, so the picker shows the real
/// thing instead of a flat texture. Cached like every other thumbnail.
#[tauri::command]
pub async fn save_prop_render(
    app: tauri::AppHandle,
    model_internal: String,
    data_url: String,
) -> Result<String, String> {
    use tauri::Manager;
    let base = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("prop_thumbs");
    tauri::async_runtime::spawn_blocking(move || {
        let b64 = data_url
            .split_once(";base64,")
            .map(|(_, b)| b)
            .ok_or("expected a base64 data URL")?;
        let bytes = base64_decode(b64).ok_or("couldn't decode the render")?;
        if bytes.len() < 100 || &bytes[..8] != b"\x89PNG\r\n\x1a\n" {
            return Err("the render wasn't a PNG".into());
        }
        let key: String = model_internal
            .replace('\\', "/")
            .trim_end_matches("_c")
            .trim_end_matches(".vmdl")
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect();
        let dir = base.join(key);
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let png = dir.join("render.png");
        std::fs::write(&png, &bytes).map_err(|e| e.to_string())?;
        Ok(png.to_string_lossy().into_owned())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Minimal base64 decoder (no crate needed for one call site).
fn base64_decode(s: &str) -> Option<Vec<u8>> {
    const fn val(c: u8) -> i16 {
        match c {
            b'A'..=b'Z' => (c - b'A') as i16,
            b'a'..=b'z' => (c - b'a') as i16 + 26,
            b'0'..=b'9' => (c - b'0') as i16 + 52,
            b'+' => 62,
            b'/' => 63,
            _ => -1,
        }
    }
    let mut out = Vec::with_capacity(s.len() / 4 * 3);
    let mut acc: u32 = 0;
    let mut bits = 0u32;
    for c in s.bytes() {
        if c == b'=' || c.is_ascii_whitespace() {
            continue;
        }
        let v = val(c);
        if v < 0 {
            return None;
        }
        acc = (acc << 6) | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

/// A card image for an object in the Model Replacement object picker: the
/// model's own color texture, found by reading the compiled model's material
/// reference and decoding that material's color map. Derived from the game
/// files rather than hardcoded, so it survives patches and works for any
/// model path the user types. Cached in app-data.
#[tauri::command]
pub async fn prop_thumb(
    app: tauri::AppHandle,
    helper_path: String,
    pak_path: String,
    model_internal: String,
) -> Result<String, String> {
    use tauri::Manager;
    let base = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("prop_thumbs");
    tauri::async_runtime::spawn_blocking(move || {
        let internal = model_internal.replace('\\', "/");
        let internal_c = if internal.ends_with("_c") { internal.clone() } else { format!("{internal}_c") };
        let key: String = internal_c
            .trim_end_matches(".vmdl_c")
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect();
        let dir = base.join(&key);
        // A real 3D render of the model beats a flat texture swatch - use it
        // whenever one has been captured (see save_prop_render).
        let render = dir.join("render.png");
        if render.exists() {
            return Ok(render.to_string_lossy().into_owned());
        }
        let png = dir.join("thumb.png");
        if png.exists() {
            return Ok(png.to_string_lossy().into_owned());
        }
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;

        // 1. The compiled model records its material paths as plain strings.
        let vmdl_c = dir.join("model.vmdl_c");
        crate::vpk::extract(&helper_path, &pak_path, &internal_c, &vmdl_c.to_string_lossy())?;
        let bytes = std::fs::read(&vmdl_c).map_err(|e| e.to_string())?;
        let refs = crate::models::scan_vmdl_material_refs(&bytes);
        let _ = std::fs::remove_file(&vmdl_c);
        let vmat = refs
            .into_iter()
            .find(|r| r.contains('/'))
            .ok_or("this model references no material")?;

        // 2. Decompiling the material writes its textures out as PNGs; the
        //    color map is the biggest of them.
        let mats = dir.join("mat");
        let _ = std::fs::create_dir_all(&mats);
        crate::vpk::material_from_vpk(&helper_path, &pak_path, &format!("{vmat}_c"), &mats.to_string_lossy())?;
        let mut best: Option<(u64, std::path::PathBuf)> = None;
        fn walk(d: &std::path::Path, best: &mut Option<(u64, std::path::PathBuf)>) {
            let Ok(rd) = std::fs::read_dir(d) else { return };
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, best);
                } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("png")) {
                    let name = p.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
                    // Skip the obvious non-color maps.
                    if ["normal", "rough", "metal", "_ao", "mask", "trans"].iter().any(|k| name.contains(k)) {
                        continue;
                    }
                    let len = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
                    if best.as_ref().map(|(b, _)| len > *b).unwrap_or(true) {
                        *best = Some((len, p));
                    }
                }
            }
        }
        walk(&mats, &mut best);
        let (_, src) = best.ok_or("no color texture in this model's material")?;
        std::fs::rename(&src, &png).or_else(|_| std::fs::copy(&src, &png).map(|_| ())).map_err(|e| e.to_string())?;
        let _ = std::fs::remove_dir_all(&mats);
        Ok(png.to_string_lossy().into_owned())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Stage the model exactly as a build would and open it in CS2's ModelDoc,
/// so weights / skeleton / cameras can be inspected by hand.
#[tauri::command]
pub async fn model_open_modeldoc(
    req: crate::models::ModelBuildReq,
) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || crate::models::open_in_modeldoc(&req))
        .await
        .map_err(|e| e.to_string())?
}

/// Auto-match texture files in a folder to the FBX's material names
/// (`Body5F` -> `Body5F_Base_color.png` / `Body5F_Normal.png` / ...).
#[tauri::command]
pub async fn match_material_textures(
    folder: String,
    materials: Vec<String>,
) -> Result<Vec<crate::models::MatchedMaterial>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        Ok(crate::models::match_textures(
            std::path::Path::new(&folder),
            &materials,
        ))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Material names across mesh files (FBX or DMX, deduped in order). DMX
/// carries material NAMES only - no texture paths - so this is what drives
/// the My Textures rows for the Blender Source 2 Tools export flow.
#[tauri::command]
pub async fn mesh_materials(paths: Vec<String>) -> Result<Vec<String>, String> {
    tauri::async_runtime::spawn_blocking(move || Ok(crate::models::scan_mesh_materials(&paths)))
        .await
        .map_err(|e| e.to_string())?
}

/// Textures the FBX itself points at, resolved to real files near it and
/// assigned to its material names - so a Blender export that already has
/// its images linked needs no folder picking at all.
#[tauri::command]
pub async fn fbx_auto_textures(
    fbx_path: String,
    materials: Vec<String>,
) -> Result<Vec<crate::models::MatchedMaterial>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let files = crate::models::resolve_fbx_textures(std::path::Path::new(&fbx_path));
        if files.is_empty() {
            return Ok(Vec::new());
        }
        Ok(crate::models::match_texture_files(&files, &materials))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HeroPortrait {
    /// Hero codename from the game data (e.g. `orion`, `punkgoat`).
    pub codename: String,
    /// The in-game display name (e.g. "Grey Talon", "Billy").
    pub display_name: String,
    /// Absolute path to the decoded card PNG (frontend wraps with convertFileSrc).
    pub portrait_path: String,
    /// Absolute path to the decoded "gloat" card PNG (hover state), if it exists.
    pub gloat_path: Option<String>,
    /// Disabled or still in development — hidden unless "show experimental" is on.
    pub experimental: bool,
    /// The hero's in-game UI theme colors (`#RRGGBB` from `m_colorUI`), if any.
    pub color: Option<String>,
    pub color_secondary: Option<String>,
}

/// Template / dummy / placeholder hero keys that are never real playable heroes
/// (and would otherwise show as duplicates, e.g. `testhero` == Calico's art).
const HERO_CODE_DENYLIST: &[&str] = &[
    "base",
    "testhero",
    "targetdummy",
    "genericperson",
    "generic",
    "dummy",
];

fn prettify_words(raw: &str) -> String {
    // Hand-fixes where the asset name isn't quite the in-game display name.
    match raw {
        "mo_krill" => return "Mo & Krill".to_string(),
        "mcginnis" => return "McGinnis".to_string(),
        // Recent heroes whose logo asset still uses the old codename.
        "familiar" => return "Rem".to_string(),
        "fencer" => return "Apollo".to_string(),
        "necro" => return "Graves".to_string(),
        "priest" => return "Venator".to_string(),
        "unicorn" => return "Celeste".to_string(),
        "werewolf" => return "Silver".to_string(),
        _ => {}
    }
    raw.split('_')
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut c = w.chars();
            match c.next() {
                Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[derive(Default)]
struct HeroInfo {
    /// vdata key minus the `hero_` prefix (e.g. `orion`).
    code: String,
    /// In-game name from the logo SVG (e.g. `grey_talon`), if any.
    name: Option<String>,
    /// Portrait image code from `m_strIconHeroCard` (e.g. `archer`), if any.
    card_code: Option<String>,
    disabled: bool,
    in_dev: bool,
    /// The hero's `m_colorUI` theme colors as `#RRGGBB` (primary, then secondary).
    /// The in-game hero cards use both as a gradient.
    color: Option<String>,
    color_secondary: Option<String>,
}

/// `m_colorUI = [ 32, 146, 174 ]` -> `#2092ae`.
fn parse_color_ui(line: &str) -> Option<String> {
    let inner = between(line, "[", "]")?;
    let parts: Vec<u8> = inner
        .split(',')
        .filter_map(|s| s.trim().parse::<u32>().ok())
        .map(|n| n.min(255) as u8)
        .collect();
    if parts.len() >= 3 {
        Some(format!("#{:02x}{:02x}{:02x}", parts[0], parts[1], parts[2]))
    } else {
        None
    }
}

/// Substring of `line` between `start` and `end` markers (first occurrence).
fn between<'a>(line: &'a str, start: &str, end: &str) -> Option<&'a str> {
    let s = line.find(start)? + start.len();
    let rest = &line[s..];
    let e = rest.find(end)?;
    Some(&rest[..e])
}

/// Parse `heroes.vdata` (KV3 text) into per-hero name/portrait/flags. Line-based:
/// a `hero_<code> =` line opens a hero; its `m_bDisabled`, `m_bInDevelopment`,
/// `m_strLogoImageEnglish` (real name) and `m_strIconHeroCard` (portrait code)
/// follow within the block.
fn parse_heroes_vdata(text: &str) -> Vec<HeroInfo> {
    let mut out: Vec<HeroInfo> = Vec::new();
    let mut cur: Option<HeroInfo> = None;
    for line in text.lines() {
        let t = line.trim();
        let key = t.strip_suffix('=').map(str::trim);
        if let Some(k) = key {
            if let Some(code) = k.strip_prefix("hero_") {
                if !code.is_empty()
                    && code.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                {
                    if let Some(h) = cur.take() {
                        out.push(h);
                    }
                    cur = Some(HeroInfo { code: code.to_string(), ..Default::default() });
                    continue;
                }
            }
        }
        let Some(h) = cur.as_mut() else { continue };
        if t.starts_with("m_bDisabled") {
            h.disabled = t.contains("true");
        } else if t.starts_with("m_bInDevelopment") {
            h.in_dev = t.contains("true");
        } else if h.name.is_none() && t.starts_with("m_strLogoImageEnglish") {
            if let Some(n) = between(t, "hero_names/", ".svg") {
                h.name = Some(n.trim_end_matches("_localized").to_string());
            }
        } else if h.card_code.is_none() && t.starts_with("m_strIconHeroCard") {
            if let Some(c) = between(t, "heroes/", "_card.psd") {
                h.card_code = Some(c.to_string());
            }
        } else if t.starts_with("m_colorUI") {
            // First m_colorUI = primary, second = secondary.
            if h.color.is_none() {
                h.color = parse_color_ui(t);
            } else if h.color_secondary.is_none() {
                h.color_secondary = parse_color_ui(t);
            }
        }
    }
    if let Some(h) = cur.take() {
        out.push(h);
    }
    out
}

/// The game's own English hero names, token -> text with the `:n` suffix
/// dropped: `hero_deadpack` -> "Deadman Danny", `hero_doorman_sort` ->
/// "Doorman". The file ships LOOSE beside the pak
/// (`game/citadel/resource/localization/citadel_gc_hero_names/`), so it needs
/// no decompile. The logo-svg stem the roster used before is wrong for every
/// hero whose logo keeps the dev codename (deadpack, ratking, nurse, ...).
pub(crate) fn hero_loc_names(pak_path: &str) -> std::collections::HashMap<String, String> {
    let file = std::path::Path::new(pak_path)
        .parent()
        .map(|d| {
            d.join("resource/localization/citadel_gc_hero_names/citadel_gc_hero_names_english.txt")
        });
    let text = file.and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_default();
    parse_hero_loc_names(&text)
}

pub(crate) fn parse_hero_loc_names(text: &str) -> std::collections::HashMap<String, String> {
    let mut out = std::collections::HashMap::new();
    for line in text.lines() {
        // `"hero_deadpack:n" "Deadman Danny"` -> ["", key, ws, value, ...]
        let parts: Vec<&str> = line.trim().split('"').collect();
        if parts.len() < 4 || !parts[1].starts_with("hero_") {
            continue;
        }
        let key = parts[1].strip_suffix(":n").unwrap_or(parts[1]);
        let value = parts[3].trim();
        if !value.is_empty() {
            out.entry(key.to_string()).or_insert_with(|| value.to_string());
        }
    }
    out
}

/// Decode (and cache) hero card portraits and resolve the real roster from the
/// game's `heroes.vdata`: in-game names, portrait join, and an experimental flag
/// (disabled / in-development). Cache lives in app-data/hero_portraits; pass
/// `refresh = true` to re-pull after a game update.
fn hero_roster_impl(
    app: tauri::AppHandle,
    helper_path: String,
    pak_path: String,
    refresh: Option<bool>,
) -> Result<Vec<HeroPortrait>, String> {
    use tauri::Manager;
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("hero_portraits");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let refresh = refresh.unwrap_or(false);

    // 1. Decode every hero card portrait (one pass), keyed by portrait code. Also
    //    require the gloat (hover) cards — re-decode if the cache predates them.
    let mut have_pngs = false;
    let mut have_gloat = false;
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for e in rd.flatten() {
            let name = e.file_name();
            let name = name.to_string_lossy();
            if name.ends_with("_gloat.png") {
                have_gloat = true;
            } else if name.ends_with(".png") {
                have_pngs = true;
            }
        }
    }
    if refresh || !have_pngs || !have_gloat {
        crate::vpk::heroes(&helper_path, &pak_path, &dir.to_string_lossy())?;
    }

    // 2. Decompile the hero data (authoritative names + flags + portrait codes).
    let vdata = dir.join("heroes.vdata");
    if refresh || !vdata.exists() {
        crate::vpk::decompile_from_vpk(
            &helper_path,
            &pak_path,
            "scripts/heroes.vdata_c",
            &vdata.to_string_lossy(),
        )?;
    }
    // A refresh re-pulls game data, so the cached vdata + per-hero ability detail
    // may be stale — drop them so they rebuild on next open.
    if refresh {
        let _ = std::fs::remove_file(dir.join("abilities.vdata"));
        let _ = std::fs::remove_file(dir.join("hero_sound_files.txt"));
        let _ = std::fs::remove_file(dir.join("event_index.json"));
        let _ = std::fs::remove_dir_all(dir.join("heroevents"));
        if let Ok(rd) = std::fs::read_dir(&dir) {
            for e in rd.flatten() {
                let name = e.file_name();
                let name = name.to_string_lossy();
                if name.starts_with("detail_") && name.ends_with(".json") {
                    let _ = std::fs::remove_file(e.path());
                }
            }
        }
    }
    let text = std::fs::read_to_string(&vdata).map_err(|e| e.to_string())?;

    // 3. Join each hero to its decoded portrait.
    let loc = hero_loc_names(&pak_path);
    let mut sort_names: std::collections::HashMap<String, String> = Default::default();
    let mut out = Vec::new();
    for h in parse_heroes_vdata(&text) {
        if HERO_CODE_DENYLIST.contains(&h.code.as_str()) {
            continue;
        }
        // Unreleased heroes sit in the vdata with the released flags but no
        // signature abilities yet (2026-09-29 patch: artist, baba, chessmaster,
        // deadpack, nurse), and the helper decodes their small portrait as a
        // card, so they passed every other check and showed on the grid with
        // a drill-in that could only fail ("no bound abilities"). No
        // abilities = not a playable hero = not on the roster.
        if hero_bound_abilities(&text, &h.code).is_empty() {
            continue;
        }
        // The portrait file is keyed by the card code (e.g. orion -> archer);
        // fall back to the hero code if there's no explicit card image.
        let png = h
            .card_code
            .as_deref()
            .map(|c| dir.join(format!("{c}.png")))
            .filter(|p| p.exists())
            .or_else(|| {
                let p = dir.join(format!("{}.png", h.code));
                p.exists().then_some(p)
            });
        let Some(png) = png else { continue };
        // Skip blank/placeholder cards (tiny PNGs).
        if std::fs::metadata(&png).map(|m| m.len()).unwrap_or(0) < 4000 {
            continue;
        }
        // The matching gloat (hover) card, if one was decoded.
        let gloat_path = png
            .file_stem()
            .and_then(|s| s.to_str())
            .map(|stem| dir.join(format!("{stem}_gloat.png")))
            .filter(|p| p.exists())
            .map(|p| p.to_string_lossy().into_owned());
        // The game's localized name first; the logo stem (prettified, with
        // its hand-fixes) only when the localization file is unreadable.
        let display_name = loc
            .get(&format!("hero_{}", h.code))
            .cloned()
            .unwrap_or_else(|| {
                h.name.as_deref().map(prettify_words).unwrap_or_else(|| prettify_words(&h.code))
            });
        // The game sorts by a separate token ("The Doorman" -> "Doorman").
        let sort_name = loc
            .get(&format!("hero_{}_sort", h.code))
            .cloned()
            .unwrap_or_else(|| display_name.clone());
        sort_names.insert(h.code.clone(), sort_name.to_lowercase());
        out.push(HeroPortrait {
            codename: h.code,
            display_name,
            portrait_path: png.to_string_lossy().into_owned(),
            gloat_path,
            // Only DISABLED heroes are experimental. Every hero reaching this
            // point has a full ability kit and real card art, and Valve keeps
            // `m_bInDevelopment` on heroes that are already playable: Violet
            // (artist) and Baba shipped playable on 2026-10-16 still flagged
            // in development.
            experimental: h.disabled,
            color: h.color,
            color_secondary: h.color_secondary,
        });
    }
    out.sort_by(|a, b| {
        a.experimental
            .cmp(&b.experimental)
            .then_with(|| sort_names.get(&a.codename).cmp(&sort_names.get(&b.codename)))
    });
    Ok(out)
}

#[derive(serde::Serialize, serde::Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct HeroAbilitySound {
    /// Soundevent name, e.g. `Doorman.CallBell.Cast`.
    pub event_name: String,
    /// Which array within the event (always `vsnd_files` here).
    pub array_key: String,
    /// The soundevents file the event lives in (relative).
    pub events_relpath: String,
    /// Friendly label from the ability field, e.g. "Cast", "Impact".
    pub label: String,
    /// Set when the event's stock file is NOT one of this hero's own sounds -
    /// Valve reuses an item's, a status effect's or another hero's file (e.g.
    /// Billy's Blasted healing plays Rescue Beam's heal clip). Shown under the
    /// slot so the foreign file name doesn't read as a mis-filed event.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shared_note: Option<String>,
}

#[derive(serde::Serialize, serde::Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct HeroAbility {
    /// Signature slot 1..4.
    pub slot: u32,
    /// Ability entity name (e.g. `ability_doorman_bomb`).
    pub ability: String,
    /// Decoded icon PNG path (frontend wraps with convertFileSrc).
    pub icon_path: Option<String>,
    /// The compiled `.vtex_c` the game references — the override target for
    /// a custom ability icon (IconMod), when known.
    #[serde(default)]
    pub icon_target: Option<String>,
    /// The distinct sound events this ability triggers.
    pub sounds: Vec<HeroAbilitySound>,
}

/// The 4 signature abilities bound to `hero_<code>` (slot -> ability name).
fn hero_bound_abilities(vdata: &str, code: &str) -> Vec<(u32, String)> {
    let open = format!("hero_{code}");
    let mut in_hero = false;
    let mut out = Vec::new();
    for line in vdata.lines() {
        let t = line.trim();
        if let Some(k) = t.strip_suffix('=').map(str::trim) {
            if let Some(c) = k.strip_prefix("hero_") {
                if c.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '_') {
                    if in_hero {
                        break; // reached the next hero
                    }
                    in_hero = k == open;
                    continue;
                }
            }
        }
        if !in_hero {
            continue;
        }
        if let Some(rest) = t.strip_prefix("ESlot_Signature_") {
            // `N = "ability_x"`
            let mut it = rest.splitn(2, '=');
            let n: u32 = it.next().unwrap_or("").trim().parse().unwrap_or(0);
            if let Some(v) = it.next().and_then(|s| between(s, "\"", "\"")) {
                if n >= 1 && !v.is_empty() {
                    out.push((n, v.to_string()));
                }
            }
        }
    }
    out.sort_by_key(|(n, _)| *n);
    out
}

struct AbilityDef {
    icon_internal: Option<String>,
    /// (label, event) pairs in declaration order.
    sounds: Vec<(String, String)>,
    /// (propKey, value) pairs from `m_mapAbilityProperties` that carry an
    /// `m_strValue` — the editable designer-facing numbers (cooldown, range,
    /// damage, …). Declaration order preserved.
    props: Vec<(String, String)>,
    /// T1/T2/T3 ability-upgrade bonuses from `m_vecAbilityUpgrades`:
    /// (tier, propertyName, bonus). Declaration order = the `m_strBonus`
    /// occurrence index used to address them on rewrite (`@upgrade:N`).
    upgrades: Vec<(u32, String, String)>,
}

/// Count leading tab characters (block depth in the decompiled KV3).
fn tab_depth(line: &str) -> usize {
    line.chars().take_while(|&c| c == '\t').count()
}

/// Turn an ability sound field key into a label, e.g. `m_strCastSound` -> "Cast",
/// `m_HitConfirmSound` -> "Hit Confirm".
fn clean_sound_label(key: &str) -> String {
    let k = key.trim().strip_prefix("m_").unwrap_or(key);
    // Drop the leading lowercase run (str / s / vec ...) before the first cap.
    let k = k.trim_start_matches(|c: char| c.is_ascii_lowercase());
    let k = k.strip_suffix("Sound").unwrap_or(k);
    // camelCase -> spaced words.
    let mut out = String::new();
    for (i, ch) in k.chars().enumerate() {
        if ch.is_ascii_uppercase() && i > 0 {
            out.push(' ');
        }
        out.push(ch);
    }
    out
}

/// Parse `abilities.vdata` into `ability_name -> {icon, sounds}` in one pass.
/// Ability entity names vary wildly (`ability_*`, `citadel_ability_*`, and bare
/// names like `viscous_goo_grenade`), so top-level blocks are detected by
/// indentation (exactly one leading tab), not by a name prefix.
fn parse_abilities(vdata: &str) -> std::collections::HashMap<String, AbilityDef> {
    let mut map = std::collections::HashMap::new();
    let mut cur_name: Option<String> = None;
    let mut cur = AbilityDef { icon_internal: None, sounds: vec![], props: vec![], upgrades: vec![] };
    // Tab depth of the `m_mapAbilityProperties` key while we're inside its block
    // (None when outside). Property openers sit at `props_depth + 1`, their
    // `m_strValue` at `props_depth + 2`.
    let mut props_depth: Option<usize> = None;
    let mut cur_prop: Option<String> = None;
    // Tab depth of `m_vecAbilityUpgrades` while inside it. Tier objects open at
    // `up_depth + 1`; property/bonus pairs sit at `up_depth + 4`.
    let mut up_depth: Option<usize> = None;
    let mut up_tier: u32 = 0;
    let mut up_prop: Option<String> = None;
    for line in vdata.lines() {
        let top_level = line.starts_with('\t') && !line.starts_with("\t\t");
        let depth = tab_depth(line);
        let t = line.trim();
        // Top-level block opener: `<name> =` (the `{` is on the next line).
        if top_level {
            if let Some(k) = t.strip_suffix('=').map(str::trim) {
                if !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                    if let Some(name) = cur_name.take() {
                        map.insert(name, std::mem::replace(&mut cur, AbilityDef { icon_internal: None, sounds: vec![], props: vec![], upgrades: vec![] }));
                    }
                    cur_name = Some(k.to_string());
                    props_depth = None;
                    cur_prop = None;
                    up_depth = None;
                    up_tier = 0;
                    up_prop = None;
                    continue;
                }
            }
        }
        if cur_name.is_none() {
            continue;
        }
        // Track the m_mapAbilityProperties sub-block to harvest editable numbers.
        if let Some(pd) = props_depth {
            // The map's own closing brace sits at its own depth.
            if depth <= pd && t == "}" {
                props_depth = None;
                cur_prop = None;
            } else if depth == pd + 1 {
                // A property opener: `PropName =`.
                if let Some(k) = t.strip_suffix('=').map(str::trim) {
                    if !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                        cur_prop = Some(k.to_string());
                    }
                }
            } else if depth == pd + 2 && t.starts_with("m_strValue") {
                if let (Some(name), Some(v)) = (cur_prop.as_ref(), between(t, "\"", "\"")) {
                    cur.props.push((name.clone(), v.to_string()));
                    cur_prop = None; // first value only; ignore deeper nested ones
                }
            }
            continue;
        }
        // Track the m_vecAbilityUpgrades vector to harvest per-tier bonuses.
        if let Some(ud) = up_depth {
            if depth <= ud && t == "]" {
                up_depth = None;
            } else if depth == ud + 1 && t == "{" {
                up_tier += 1; // each direct child object is the next upgrade tier
            } else if depth == ud + 4 && t.starts_with("m_strPropertyName") {
                up_prop = between(t, "\"", "\"").map(str::to_string);
            } else if depth == ud + 4 && t.starts_with("m_strBonus") {
                // value may be quoted ("2") or bare (-12.0).
                let raw = t.split_once('=').map(|(_, v)| v.trim().trim_matches('"').to_string());
                if let (Some(prop), Some(v)) = (up_prop.take(), raw) {
                    cur.upgrades.push((up_tier, prop, v));
                }
            }
            continue;
        }
        if t.starts_with("m_mapAbilityProperties") && t.ends_with('=') {
            props_depth = Some(depth);
            cur_prop = None;
        } else if t.starts_with("m_vecAbilityUpgrades") && t.ends_with('=') {
            up_depth = Some(depth);
            up_tier = 0;
            up_prop = None;
        } else if cur.icon_internal.is_none() && t.starts_with("m_strAbilityImage") {
            if let Some(p) = between(t, "{images}/", ".psd") {
                cur.icon_internal = Some(format!("panorama/images/{p}_psd.vtex_c"));
            }
        } else if let Some(ev) = between(t, "soundevent:\"", "\"") {
            if !ev.is_empty() {
                let key = t.split('=').next().unwrap_or("");
                cur.sounds.push((clean_sound_label(key), ev.to_string()));
            }
        }
    }
    if let Some(name) = cur_name.take() {
        map.insert(name, cur);
    }
    map
}

// ---------------------------------------------------------------------------
// Gameplay config editor (Custom Server tab): read a hero's signature abilities
// and their editable numeric properties out of abilities.vdata.
// ---------------------------------------------------------------------------

#[derive(serde::Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct AbilityProp {
    /// Raw property key, e.g. `AbilityCooldownBetweenCharge`.
    pub key: String,
    /// Friendly label, e.g. "Cooldown Between Charge".
    pub label: String,
    /// Raw stored value (may carry a unit suffix, e.g. `20m`).
    pub value: String,
    /// Numeric part parsed out of `value` (0 if not numeric).
    pub number: f64,
    /// Unit suffix stripped from `value` (e.g. `m`), empty if none.
    pub unit: String,
}

#[derive(serde::Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct AbilityConfig {
    /// Ability entity key, e.g. `ability_incendiary_projectile` (the override target).
    pub key: String,
    /// Signature slot (1..4).
    pub slot: u32,
    /// Friendly ability name.
    pub name: String,
    /// Decoded icon PNG path (frontend wraps with convertFileSrc), or "".
    pub icon_path: String,
    pub props: Vec<AbilityProp>,
}

/// Split a stored value like `20m` / `4.5m` / `-1.0` into (number, unit).
fn split_value_unit(v: &str) -> (f64, String) {
    let v = v.trim();
    let end = v
        .char_indices()
        .take_while(|(_, c)| c.is_ascii_digit() || *c == '.' || *c == '-' || *c == '+')
        .map(|(i, c)| i + c.len_utf8())
        .last()
        .unwrap_or(0);
    let (num, unit) = v.split_at(end);
    (num.parse().unwrap_or(0.0), unit.trim().to_string())
}

/// `AbilityCooldownBetweenCharge` -> "Cooldown Between Charge" (drops a leading
/// `Ability` prefix, splits camelCase into words).
fn prettify_prop_key(key: &str) -> String {
    let k = key.strip_prefix("Ability").filter(|s| !s.is_empty()).unwrap_or(key);
    let mut out = String::new();
    for (i, ch) in k.chars().enumerate() {
        if ch.is_ascii_uppercase() && i > 0 && !out.ends_with(' ') {
            out.push(' ');
        }
        out.push(ch);
    }
    out
}

/// Build the full editable-prop list for one ability/item: its base
/// `m_mapAbilityProperties` followed by its T1/T2/T3 upgrade bonuses. Upgrades
/// are keyed `@upgrade:<index>` so the same override pipeline can rewrite the
/// matching `m_strBonus`.
fn ability_props(def: &AbilityDef) -> Vec<AbilityProp> {
    let mut out: Vec<AbilityProp> = def
        .props
        .iter()
        .map(|(k, v)| {
            let (number, unit) = split_value_unit(v);
            AbilityProp { key: k.clone(), label: prettify_prop_key(k), value: v.clone(), number, unit }
        })
        .collect();
    for (i, (tier, prop, bonus)) in def.upgrades.iter().enumerate() {
        let (number, unit) = split_value_unit(bonus);
        out.push(AbilityProp {
            key: format!("@upgrade:{i}"),
            label: format!("T{tier} upgrade · {}", prettify_prop_key(prop)),
            value: bonus.clone(),
            number,
            unit,
        });
    }
    out
}

/// `ability_incendiary_projectile` / `citadel_ability_x` -> "Incendiary Projectile".
fn prettify_ability_name(key: &str) -> String {
    let k = key
        .strip_prefix("citadel_ability_")
        .or_else(|| key.strip_prefix("ability_"))
        .unwrap_or(key);
    k.split('_')
        .filter(|s| !s.is_empty())
        .map(|w| {
            let mut c = w.chars();
            match c.next() {
                Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Read a hero's four signature abilities and their editable properties out of
/// the live `abilities.vdata` (decompiled + cached alongside the hero portraits).
/// Icons are decoded once and cached. Static game data → safe to cache.
// Async + spawn_blocking (CLAUDE.md sync-command rule): first load decompiles
// vdata via the helper process - sync would freeze the window for seconds.
#[tauri::command]
pub async fn hero_config(
    app: tauri::AppHandle,
    helper_path: String,
    pak_path: String,
    codename: String,
) -> Result<Vec<AbilityConfig>, String> {
    tauri::async_runtime::spawn_blocking(move || hero_config_impl(app, helper_path, pak_path, codename))
        .await
        .map_err(|e| e.to_string())?
}

fn hero_config_impl(
    app: tauri::AppHandle,
    helper_path: String,
    pak_path: String,
    codename: String,
) -> Result<Vec<AbilityConfig>, String> {
    use tauri::Manager;
    let base = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("hero_portraits");
    std::fs::create_dir_all(&base).map_err(|e| e.to_string())?;

    let heroes = base.join("heroes.vdata");
    if !heroes.exists() {
        crate::vpk::decompile_from_vpk(&helper_path, &pak_path, "scripts/heroes.vdata_c", &heroes.to_string_lossy())?;
    }
    let abilities = base.join("abilities.vdata");
    if !abilities.exists() {
        crate::vpk::decompile_from_vpk(&helper_path, &pak_path, "scripts/abilities.vdata_c", &abilities.to_string_lossy())?;
    }
    let heroes_text = std::fs::read_to_string(&heroes).map_err(|e| e.to_string())?;
    let abilities_text = std::fs::read_to_string(&abilities).map_err(|e| e.to_string())?;

    let bound = hero_bound_abilities(&heroes_text, &codename);
    if bound.is_empty() {
        return Err(format!("no signature abilities for hero '{codename}'"));
    }
    let ability_map = parse_abilities(&abilities_text);

    // Decode the ability icons (one batch), reusing the hero_detail icon cache.
    let icon_dir = base.join("ability_icons").join(&codename);
    std::fs::create_dir_all(&icon_dir).map_err(|e| e.to_string())?;
    let stem_of = |internal: &str| -> String {
        internal.rsplit('/').next().unwrap_or(internal).trim_end_matches(".vtex_c").to_string()
    };
    let need: Vec<String> = bound
        .iter()
        .filter_map(|(_, a)| ability_map.get(a).and_then(|d| d.icon_internal.clone()))
        .filter(|i| !icon_dir.join(format!("{}.png", stem_of(i))).exists())
        .collect();
    if !need.is_empty() {
        let _ = crate::vpk::texture_batch(&helper_path, &pak_path, &icon_dir.to_string_lossy(), &need);
    }

    let mut out = Vec::new();
    for (slot, key) in bound {
        let def = ability_map.get(&key);
        let icon_path = def
            .and_then(|d| d.icon_internal.as_deref())
            .map(|i| icon_dir.join(format!("{}.png", stem_of(i))))
            .filter(|p| p.exists())
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        let props = def.map(ability_props).unwrap_or_default();
        out.push(AbilityConfig {
            name: prettify_ability_name(&key),
            key,
            slot,
            icon_path,
            props,
        });
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Global stats (Custom Server tab): curated match-wide values from
// scripts/generic_data.vdata (gold, bonus health, durations). Flat nested
// scalars, matched by their (unique) field name.
// ---------------------------------------------------------------------------

#[derive(serde::Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct GlobalStat {
    /// Field name as it appears in generic_data.vdata, e.g. `m_nTier1GoldKill`.
    pub key: String,
    /// Friendly label.
    pub label: String,
    /// Grouping header (Gold / Health / Timers …).
    pub group: String,
    /// Current value string.
    pub value: String,
    pub number: f64,
    pub unit: String,
}

/// Curated, uniquely-named global fields: (key, group, label). Only fields whose
/// name occurs exactly once in the file are safe to edit by name match.
const GLOBAL_FIELDS: &[(&str, &str, &str)] = &[
    ("m_GoldPerOrb", "Gold", "Gold per Orb"),
    ("m_nTier1GoldKill", "Gold", "Tier 1 Boss Gold (kill)"),
    ("m_nTier2GoldKill", "Gold", "Tier 2 Boss Gold (kill)"),
    ("m_nBaseGuardiansGoldKill", "Gold", "Guardian Gold (kill)"),
    ("m_nShrinesGoldKill", "Gold", "Shrine Gold (kill)"),
    ("m_nTier2BonusHealth", "Health", "Tier 2 Bonus Health"),
    ("m_nComebackBonusHealth", "Health", "Comeback Bonus Health"),
    ("m_nComebackBonusHealthCritical", "Health", "Comeback Bonus Health (critical)"),
    ("m_flIdolDropDuration", "Timers", "Idol Drop Duration"),
    ("m_flRejuvinatorBuffDuration", "Timers", "Rejuvenator Buff Duration"),
    ("m_flRejuvinatorDropDuration", "Timers", "Rejuvenator Drop Duration"),
    ("m_flBuyTimeGracePeriod", "Timers", "Buy Time Grace Period"),
    ("m_flScoringTime", "Timers", "Scoring Time"),
];

/// Read the current values of the curated global fields out of the live
/// `generic_data.vdata`. Fields not present in the file are skipped.
#[tauri::command]
pub async fn global_config(
    app: tauri::AppHandle,
    helper_path: String,
    pak_path: String,
) -> Result<Vec<GlobalStat>, String> {
    tauri::async_runtime::spawn_blocking(move || global_config_impl(app, helper_path, pak_path))
        .await
        .map_err(|e| e.to_string())?
}

fn global_config_impl(
    app: tauri::AppHandle,
    helper_path: String,
    pak_path: String,
) -> Result<Vec<GlobalStat>, String> {
    use tauri::Manager;
    let base = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("hero_portraits");
    std::fs::create_dir_all(&base).map_err(|e| e.to_string())?;
    let gd = base.join("generic_data.vdata");
    if !gd.exists() {
        crate::vpk::decompile_from_vpk(&helper_path, &pak_path, "scripts/generic_data.vdata_c", &gd.to_string_lossy())?;
    }
    let text = std::fs::read_to_string(&gd).map_err(|e| e.to_string())?;
    // key -> current value (first occurrence).
    let mut found: std::collections::HashMap<&str, String> = std::collections::HashMap::new();
    for line in text.lines() {
        let t = line.trim();
        if let Some((k, v)) = t.split_once(" = ") {
            for (key, _, _) in GLOBAL_FIELDS {
                if k == *key && !found.contains_key(key) {
                    found.insert(key, v.trim().trim_matches('"').to_string());
                }
            }
        }
    }
    let mut out = Vec::new();
    for (key, group, label) in GLOBAL_FIELDS {
        if let Some(v) = found.get(key) {
            let (number, unit) = split_value_unit(v);
            out.push(GlobalStat {
                key: key.to_string(),
                label: label.to_string(),
                group: group.to_string(),
                value: v.clone(),
                number,
                unit,
            });
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Randomize mode (Custom Server): roll a random factor over every positive
// gameplay number — abilities, items, and curated global stats.
// ---------------------------------------------------------------------------

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RandomConfig {
    pub vdata: Vec<crate::project::VdataOverride>,
    pub global: Vec<crate::project::GlobalOverride>,
    pub world: Vec<crate::project::WorldOverride>,
}

/// Curated gun stats to randomize, harvested from a weapon entry's
/// `m_WeaponInfo` block. Kept to the meaningful, uniquely-named fields.
const GUN_FIELDS: &[&str] = &[
    "m_flBulletDamage",
    "m_iBullets",
    "m_flCycleTime",
    "m_iClipSize",
    "m_reloadDuration",
    "m_flRange",
    "m_flBulletSpeed",
    "m_flBulletRadius",
];

/// Harvest gun stats from `citadel_weapon_*` entries: returns
/// (weaponKey, field, value) for each curated `m_WeaponInfo` field. Scoped to the
/// direct children of `m_WeaponInfo` (one level), so recoil sub-blocks are ignored.
fn parse_weapon_stats(vdata: &str) -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    let mut cur: Option<String> = None;
    let mut is_weapon = false;
    let mut wi_depth: Option<usize> = None;
    for line in vdata.lines() {
        let depth = line.chars().take_while(|&c| c == '\t').count();
        let t = line.trim();
        if depth == 1 {
            if let Some(k) = t.strip_suffix('=').map(str::trim) {
                if !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                    cur = Some(k.to_string());
                    is_weapon = k.starts_with("citadel_weapon");
                    wi_depth = None;
                    continue;
                }
            }
        }
        if !is_weapon {
            continue;
        }
        match wi_depth {
            None => {
                if t.starts_with("m_WeaponInfo") && t.ends_with('=') {
                    wi_depth = Some(depth);
                }
            }
            Some(wd) => {
                if depth <= wd && t == "}" {
                    wi_depth = None;
                } else if depth == wd + 1 {
                    if let Some(eq) = t.find(" = ") {
                        let field = &t[..eq];
                        if GUN_FIELDS.contains(&field) {
                            let val = t[eq + 3..].trim().trim_matches('"');
                            if let Some(c) = &cur {
                                out.push((c.clone(), field.to_string(), val.to_string()));
                            }
                        }
                    }
                }
            }
        }
    }
    out
}

/// Harvest flat `leaf = value` fields from a named depth-2 sub-map (e.g.
/// `m_mapStartingStats`) inside each top-level block. Returns (entity, leaf,
/// value). Used to randomize hero base stats / per-level "investment" scaling,
/// which live one level deep in heroes.vdata.
fn parse_submap_stats(vdata: &str, submap: &str) -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    let mut cur: Option<String> = None;
    let mut in_submap: Option<usize> = None;
    for line in vdata.lines() {
        let depth = line.chars().take_while(|&c| c == '\t').count();
        let t = line.trim();
        if depth == 1 {
            if let Some(k) = t.strip_suffix('=').map(str::trim) {
                if !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                    cur = Some(k.to_string());
                    in_submap = None;
                    continue;
                }
            }
        }
        match in_submap {
            None => {
                if depth == 2 && t.strip_suffix('=').map(str::trim) == Some(submap) {
                    in_submap = Some(2);
                }
            }
            Some(sd) => {
                if depth <= sd && t == "}" {
                    in_submap = None;
                } else if depth == sd + 1 {
                    if let Some((leaf, val)) = t.split_once(" = ") {
                        if let Some(c) = &cur {
                            out.push((c.clone(), leaf.to_string(), val.trim().trim_matches('"').to_string()));
                        }
                    }
                }
            }
        }
    }
    out
}

/// True if `s` is a bare scalar number (int/float, optional unit suffix like
/// `m`). Rejects arrays (`[ … ]`), booleans, GUIDs and resource/soundevent
/// strings — used to gate the catch-all "unsorted" sweep to real numbers.
fn looks_numeric(s: &str) -> bool {
    let s = s.trim();
    match s.chars().next() {
        Some(c) if c.is_ascii_digit() || c == '-' || c == '.' => !s.contains(',') && !s.contains(' '),
        _ => false,
    }
}

/// Generic numeric harvest for the "unsorted" catch-all: every bare-number field
/// at depth 2 (direct field of a top-level block) or depth 3 (a leaf inside a
/// depth-2 sub-map). Returns (entity, field, value) where `field` is the bare
/// key for depth-2 fields and `submap::leaf` for depth-3 leaves — exactly the two
/// address forms `apply_world_overrides` understands. Deeper nesting is skipped.
fn parse_numeric_tree(vdata: &str) -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    let mut cur: Option<String> = None;
    let mut submap: Option<String> = None;
    for line in vdata.lines() {
        let depth = line.chars().take_while(|&c| c == '\t').count();
        let t = line.trim();
        if depth == 1 {
            if let Some(k) = t.strip_suffix('=').map(str::trim) {
                if !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                    cur = Some(k.to_string());
                    submap = None;
                    continue;
                }
            }
        }
        let Some(c) = cur.as_ref() else { continue };
        if depth == 2 {
            if t == "}" {
                submap = None;
            } else if let Some((k, v)) = t.split_once(" = ") {
                let raw = v.trim().trim_matches('"');
                if looks_numeric(raw) {
                    out.push((c.clone(), k.to_string(), raw.to_string()));
                }
            } else if let Some(k) = t.strip_suffix('=').map(str::trim) {
                if !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                    submap = Some(k.to_string());
                }
            }
        } else if depth == 3 {
            if let (Some(sm), Some((k, v))) = (submap.as_ref(), t.split_once(" = ")) {
                let raw = v.trim().trim_matches('"');
                if looks_numeric(raw) {
                    out.push((c.clone(), format!("{sm}::{k}"), raw.to_string()));
                }
            }
        }
    }
    out
}

/// xorshift64 — small deterministic RNG so we don't pull in the `rand` crate.
fn xorshift(state: &mut u64) -> f64 {
    let mut x = *state;
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    *state = x;
    (x >> 11) as f64 / (1u64 << 53) as f64 // [0, 1)
}

/// Format a randomized number, matching the vanilla value's int/float style and
/// re-appending its unit suffix. `source` is the pre-roll value: an integer stat
/// never rounds to 0 when it started nonzero (a 1-bullet clip x0.4 would
/// otherwise become a gun that fires zero bullets).
fn fmt_random(n: f64, source: f64, is_float: bool, unit: &str) -> String {
    if is_float {
        let mut s = format!("{:.2}", (n * 100.0).round() / 100.0);
        while s.contains('.') && s.ends_with('0') {
            s.pop();
        }
        if s.ends_with('.') {
            s.pop();
        }
        format!("{s}{unit}")
    } else {
        let mut v = n.round() as i64;
        if v == 0 && source != 0.0 {
            v = if source > 0.0 { 1 } else { -1 };
        }
        format!("{v}{unit}")
    }
}

/// Randomize every positive gameplay number. `temperature` (0..1) sets the
/// intensity: each value is multiplied by `exp(uniform(-k, +k))` where
/// `k = 0.1 + t*3.4 + t^5*4.0`. The `t^5` term stays near-zero through the low/mid
/// range (so tame..wild feels the same as before) then ramps hard at the very top:
/// temp 0 → ×0.9..1.1, temp 0.5 → ×0.16..6, temp 1 → ×0.0005..1800 (apocalyptic).
/// The exponential keeps the spread symmetric. Non-positive values (0 / -1
/// sentinels) are left alone so we don't break "disabled" flags.
#[tauri::command]
pub async fn randomize_config(
    app: tauri::AppHandle,
    helper_path: String,
    pak_path: String,
    temperature: Option<f64>,
    skip_movement: Option<bool>,
    skip_cast: Option<bool>,
    skip_scale: Option<bool>,
    include_guns: Option<bool>,
    no_negative: Option<bool>,
    randomize_item_tiers: Option<bool>,
    hero_stats: Option<bool>,
    hero_investment: Option<bool>,
    unsorted: Option<bool>,
) -> Result<RandomConfig, String> {
    tauri::async_runtime::spawn_blocking(move || {
        randomize_config_impl(
            app,
            helper_path,
            pak_path,
            temperature,
            skip_movement,
            skip_cast,
            skip_scale,
            include_guns,
            no_negative,
            randomize_item_tiers,
            hero_stats,
            hero_investment,
            unsorted,
        )
    })
    .await
    .map_err(|e| e.to_string())?
}

#[allow(clippy::too_many_arguments)]
fn randomize_config_impl(
    app: tauri::AppHandle,
    helper_path: String,
    pak_path: String,
    temperature: Option<f64>,
    skip_movement: Option<bool>,
    skip_cast: Option<bool>,
    skip_scale: Option<bool>,
    include_guns: Option<bool>,
    no_negative: Option<bool>,
    randomize_item_tiers: Option<bool>,
    hero_stats: Option<bool>,
    hero_investment: Option<bool>,
    unsorted: Option<bool>,
) -> Result<RandomConfig, String> {
    let t = temperature.unwrap_or(0.5).clamp(0.0, 1.0);
    let k = 0.1 + t * 3.4 + t.powi(5) * 4.0;
    let skip_move = skip_movement.unwrap_or(false);
    let skip_cast = skip_cast.unwrap_or(false);
    let skip_scale = skip_scale.unwrap_or(true);
    let include_guns = include_guns.unwrap_or(false);
    let no_neg = no_negative.unwrap_or(true);
    let rand_tiers = randomize_item_tiers.unwrap_or(false);
    let rand_hero_stats = hero_stats.unwrap_or(false);
    let rand_hero_invest = hero_investment.unwrap_or(false);
    let unsorted = unsorted.unwrap_or(false);
    // Skip a stat by key/field name when the matching category is disabled, so
    // randomize leaves e.g. jump height / cast times alone (they break feel fast).
    let should_skip = |key: &str| -> bool {
        let k = key.to_ascii_lowercase();
        (skip_move
            && (k.contains("jump")
                || k.contains("stamina")
                || k.contains("dash")
                || k.contains("sprint")
                || k.contains("movespeed")
                || k.contains("move_speed")))
            || (skip_cast
                && (k.contains("cast") || k.contains("channel") || k.contains("windup") || k.contains("wind_up")))
    };
    use tauri::Manager;
    let base = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("hero_portraits");
    std::fs::create_dir_all(&base).map_err(|e| e.to_string())?;

    // Seed from the clock (randomize doesn't need to be reproducible).
    let mut seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x9E3779B97F4A7C15)
        | 1;

    // Base props: skip 0/-1 sentinels (only randomize positive values).
    let roll = |seed: &mut u64, val: &str| -> Option<String> {
        let (num, unit) = split_value_unit(val);
        if num <= 0.0 {
            return None;
        }
        let factor = ((xorshift(seed) * 2.0 - 1.0) * k).exp();
        Some(fmt_random(num * factor, num, val.contains('.'), &unit))
    };
    // Upgrade bonuses: sign-preserving (negatives like -12 cooldown are real
    // bonuses, not sentinels). Skip exact zero, and — when "no negatives" is on —
    // leave originally-negative bonuses untouched so nothing randomizes negative.
    let roll_signed = |seed: &mut u64, val: &str| -> Option<String> {
        let (num, unit) = split_value_unit(val);
        if num == 0.0 || (no_neg && num < 0.0) {
            return None;
        }
        let factor = ((xorshift(seed) * 2.0 - 1.0) * k).exp();
        Some(fmt_random(num * factor, num, val.contains('.'), &unit))
    };

    // Abilities + items (every entity in abilities.vdata).
    let abilities = base.join("abilities.vdata");
    if !abilities.exists() {
        crate::vpk::decompile_from_vpk(&helper_path, &pak_path, "scripts/abilities.vdata_c", &abilities.to_string_lossy())?;
    }
    let atext = std::fs::read_to_string(&abilities).map_err(|e| e.to_string())?;
    let map = parse_abilities(&atext);
    let mut vdata = Vec::new();
    // When tier-shuffle is on, items are handled entirely by the dedicated tier
    // loop below (tier + proportional stat scale), so keep them out of the random
    // roll — otherwise their stats would get rolled and then overwritten.
    let items = parse_items(&atext);
    let item_names: std::collections::HashSet<&str> = if rand_tiers {
        items.iter().filter(|i| !i.disabled).map(|i| i.name.as_str()).collect()
    } else {
        std::collections::HashSet::new()
    };
    for (entity, def) in &map {
        if item_names.contains(entity.as_str()) {
            continue;
        }
        for (prop_key, val) in &def.props {
            if should_skip(prop_key) {
                continue;
            }
            if let Some(value) = roll(&mut seed, val) {
                vdata.push(crate::project::VdataOverride {
                    ability_key: entity.clone(),
                    prop_key: prop_key.clone(),
                    value,
                });
            }
        }
        // T1/T2/T3 upgrade bonuses, addressed by occurrence index.
        for (i, (_, prop, bonus)) in def.upgrades.iter().enumerate() {
            if should_skip(prop) {
                continue;
            }
            if let Some(value) = roll_signed(&mut seed, bonus) {
                vdata.push(crate::project::VdataOverride {
                    ability_key: entity.clone(),
                    prop_key: format!("@upgrade:{i}"),
                    value,
                });
            }
        }
    }

    // Hero guns (m_WeaponInfo of citadel_weapon_* entries) — opt-in.
    if include_guns {
        for (weapon, field, val) in parse_weapon_stats(&atext) {
            if let Some(value) = roll(&mut seed, &val) {
                vdata.push(crate::project::VdataOverride {
                    ability_key: weapon,
                    prop_key: format!("@weapon:{field}"),
                    value,
                });
            }
        }
    }

    // Item tier shuffle (opt-in "gamemode"): give each shop item a random tier
    // (1..4) and scale its stats to match that tier. The game derives shop cost
    // from the tier, so a re-tiered item is re-priced too. Scaling is proportional
    // to the tier's soul value — a T1 item bumped to T4 gets ~12× its stats; one
    // dropped to T1 gets ~1/12×. Stats are NOT rolled here (deterministic scale),
    // so the item lands at coherent tier-appropriate strength, not random noise.
    if rand_tiers {
        // Approx. souls per tier (cost is tier-derived in-game); T5 is a guess but
        // new tiers only ever land in 1..4 (the purchasable shop range).
        const TIER_SOULS: [f64; 6] = [0.0, 500.0, 1250.0, 3000.0, 6200.0, 10000.0];
        // Scale a stat by `factor`. Positive-only for base props (so 0 / -1 "unset"
        // sentinels are left intact); sign-preserving for upgrade bonuses (a -12
        // cooldown bonus scales to a bigger reduction, never flips sign).
        let scale_prop = |val: &str, factor: f64| -> Option<String> {
            let (num, unit) = split_value_unit(val);
            if num <= 0.0 {
                return None;
            }
            Some(fmt_random(num * factor, num, val.contains('.'), &unit))
        };
        let scale_up = |val: &str, factor: f64| -> Option<String> {
            let (num, unit) = split_value_unit(val);
            if num == 0.0 {
                return None;
            }
            Some(fmt_random(num * factor, num, val.contains('.'), &unit))
        };
        for it in &items {
            if it.disabled || it.tier < 1 || it.tier > 5 {
                continue;
            }
            let new_tier = (1 + (xorshift(&mut seed) * 4.0) as u32).clamp(1, 4);
            vdata.push(crate::project::VdataOverride {
                ability_key: it.name.clone(),
                prop_key: "@tier".to_string(),
                value: format!("EModTier_{new_tier}"),
            });
            let factor = TIER_SOULS[new_tier as usize] / TIER_SOULS[it.tier.clamp(1, 5) as usize];
            if let Some(def) = map.get(&it.name) {
                for (prop_key, val) in &def.props {
                    if should_skip(prop_key) {
                        continue;
                    }
                    if let Some(value) = scale_prop(val, factor) {
                        vdata.push(crate::project::VdataOverride {
                            ability_key: it.name.clone(),
                            prop_key: prop_key.clone(),
                            value,
                        });
                    }
                }
                for (i, (_, prop, bonus)) in def.upgrades.iter().enumerate() {
                    if should_skip(prop) {
                        continue;
                    }
                    if let Some(value) = scale_up(bonus, factor) {
                        vdata.push(crate::project::VdataOverride {
                            ability_key: it.name.clone(),
                            prop_key: format!("@upgrade:{i}"),
                            value,
                        });
                    }
                }
            }
        }
    }

    // Curated global stats.
    let gd = base.join("generic_data.vdata");
    if !gd.exists() {
        crate::vpk::decompile_from_vpk(&helper_path, &pak_path, "scripts/generic_data.vdata_c", &gd.to_string_lossy())?;
    }
    let gtext = std::fs::read_to_string(&gd).map_err(|e| e.to_string())?;
    let mut seen = std::collections::HashSet::new();
    let mut global = Vec::new();
    for line in gtext.lines() {
        let t = line.trim();
        if let Some((k, v)) = t.split_once(" = ") {
            if seen.contains(k) {
                continue;
            }
            let raw = v.trim().trim_matches('"');
            let curated = GLOBAL_FIELDS.iter().any(|(key, _, _)| *key == k);
            // Curated keys always roll; with "unsorted" on, every other numeric
            // global rolls too. First occurrence only (apply rewrites first match
            // per key), so mark the key seen either way.
            if curated || (unsorted && looks_numeric(raw)) {
                seen.insert(k.to_string());
                if should_skip(k) {
                    continue;
                }
                if let Some(value) = roll(&mut seed, raw) {
                    global.push(crate::project::GlobalOverride { key: k.to_string(), value });
                }
            }
        }
    }

    // World entities: minions (all of npc_units) + boxes/powerups (filtered misc).
    let mut world = Vec::new();
    let world_files: [(&str, fn(&str) -> bool); 2] = [
        ("scripts/npc_units.vdata", |_| true),
        ("scripts/misc.vdata", |n: &str| {
            n.contains("breakable") || n.contains("powerup") || n.contains("pickup")
        }),
    ];
    for (rel, want) in world_files {
        let stem = rel.rsplit('/').next().unwrap_or(rel);
        let path = base.join(stem);
        if !path.exists() {
            crate::vpk::decompile_from_vpk(&helper_path, &pak_path, &format!("{rel}_c"), &path.to_string_lossy())?;
        }
        let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
        for (entity, fields) in parse_entities(&text) {
            if !want(&entity) {
                continue;
            }
            for (field, val) in fields {
                // Optionally leave model scale on world entities alone — giant/tiny
                // minions, turrets, guardians and bosses break hitboxes + visuals.
                if skip_scale && field.to_ascii_lowercase().contains("scale") {
                    continue;
                }
                if should_skip(&field) {
                    continue;
                }
                if let Some(value) = roll(&mut seed, &val) {
                    world.push(crate::project::WorldOverride {
                        file: rel.to_string(),
                        entity: entity.clone(),
                        field,
                        value,
                    });
                }
            }
        }
    }

    // Hero base stats (m_mapStartingStats) + per-level "investment" scaling
    // (m_mapStandardLevelUpUpgrades) — both opt-in, both in heroes.vdata. Routed
    // through the world-override pipeline with `submap::leaf` field keys.
    if rand_hero_stats || rand_hero_invest {
        let heroes = base.join("heroes.vdata");
        if !heroes.exists() {
            crate::vpk::decompile_from_vpk(&helper_path, &pak_path, "scripts/heroes.vdata_c", &heroes.to_string_lossy())?;
        }
        let htext = std::fs::read_to_string(&heroes).map_err(|e| e.to_string())?;
        let mut submaps: Vec<&str> = Vec::new();
        if rand_hero_stats {
            submaps.push("m_mapStartingStats");
        }
        if rand_hero_invest {
            submaps.push("m_mapStandardLevelUpUpgrades");
        }
        for submap in submaps {
            for (hero, leaf, val) in parse_submap_stats(&htext, submap) {
                // hero_base is a template you never play — leave it vanilla.
                if hero == "hero_base" || should_skip(&leaf) {
                    continue;
                }
                if let Some(value) = roll(&mut seed, &val) {
                    world.push(crate::project::WorldOverride {
                        file: "scripts/heroes.vdata".to_string(),
                        entity: hero,
                        field: format!("{submap}::{leaf}"),
                        value,
                    });
                }
            }
        }
    }

    // Catch-all "unsorted": sweep every remaining bare-number field across the
    // world-tree files (minions, boxes/powerups, heroes) that no specific
    // category already owns. Routed through the same per-file world pass — no new
    // compile step, so no decompile/recompile conflict on a shared file. Abilities
    // internals (mostly animation/particle noise, already covered where it matters)
    // are deliberately left for later.
    if unsorted {
        use std::collections::HashSet;
        let mut emitted: HashSet<(String, String)> =
            world.iter().map(|w| (w.entity.clone(), w.field.clone())).collect();
        for rel in ["scripts/npc_units.vdata", "scripts/misc.vdata", "scripts/heroes.vdata"] {
            let stem = rel.rsplit('/').next().unwrap_or(rel);
            let path = base.join(stem);
            if !path.exists() {
                crate::vpk::decompile_from_vpk(&helper_path, &pak_path, &format!("{rel}_c"), &path.to_string_lossy())?;
            }
            let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
            let is_heroes = rel.ends_with("heroes.vdata");
            for (entity, field, val) in parse_numeric_tree(&text) {
                if is_heroes {
                    // hero_base is a template; the two stat sub-maps are their own
                    // categories (skip so this only grabs the leftovers).
                    if entity == "hero_base"
                        || field.starts_with("m_mapStartingStats::")
                        || field.starts_with("m_mapStandardLevelUpUpgrades::")
                    {
                        continue;
                    }
                }
                if skip_scale && field.to_ascii_lowercase().contains("scale") {
                    continue;
                }
                if should_skip(&field) {
                    continue;
                }
                let key = (entity.clone(), field.clone());
                if emitted.contains(&key) {
                    continue;
                }
                if let Some(value) = roll(&mut seed, &val) {
                    emitted.insert(key);
                    world.push(crate::project::WorldOverride { file: rel.to_string(), entity, field, value });
                }
            }
        }
    }

    Ok(RandomConfig { vdata, global, world })
}

/// Read one item's editable properties (`m_mapAbilityProperties`) out of the live
/// `abilities.vdata`. Items live in the same file as abilities, so they share the
/// override pipeline — `item_name` is the entity key (e.g. `upgrade_base`).
#[tauri::command]
pub async fn item_config(
    app: tauri::AppHandle,
    helper_path: String,
    pak_path: String,
    item_name: String,
) -> Result<Vec<AbilityProp>, String> {
    tauri::async_runtime::spawn_blocking(move || item_config_impl(app, helper_path, pak_path, item_name))
        .await
        .map_err(|e| e.to_string())?
}

fn item_config_impl(
    app: tauri::AppHandle,
    helper_path: String,
    pak_path: String,
    item_name: String,
) -> Result<Vec<AbilityProp>, String> {
    use tauri::Manager;
    let base = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("hero_portraits");
    std::fs::create_dir_all(&base).map_err(|e| e.to_string())?;
    let abilities = base.join("abilities.vdata");
    if !abilities.exists() {
        crate::vpk::decompile_from_vpk(&helper_path, &pak_path, "scripts/abilities.vdata_c", &abilities.to_string_lossy())?;
    }
    let text = std::fs::read_to_string(&abilities).map_err(|e| e.to_string())?;
    let map = parse_abilities(&text);
    let def = map.get(&item_name).ok_or_else(|| format!("item '{item_name}' not found"))?;
    Ok(ability_props(def))
}

// ---------------------------------------------------------------------------
// World entities (Custom Server): minions (npc_units.vdata) + boxes/powerups
// (misc.vdata). These are flat-scalar entities (m_nMaxHealth = 300, …), not
// the m_mapAbilityProperties shape, so they get their own parse + override path.
// ---------------------------------------------------------------------------

#[derive(serde::Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct EntityConfig {
    /// Entity key, e.g. `trooper_normal` / `citadel_breakable_prop_drop_gold`.
    pub key: String,
    /// Friendly name.
    pub name: String,
    /// Source file the edit targets, e.g. `scripts/npc_units.vdata`.
    pub file: String,
    /// Editable direct numeric fields.
    pub fields: Vec<AbilityProp>,
}

/// Parse a flat-scalar vdata file into `entity -> direct numeric fields`. Only
/// depth-2 scalar `m_X = <number>` lines (the entity's own fields) are kept;
/// nested sub-objects, vectors and flag strings are skipped so edits are
/// unambiguous (one field name occurs at most once at the entity's top level).
fn parse_entities(vdata: &str) -> std::collections::HashMap<String, Vec<(String, String)>> {
    let mut map = std::collections::HashMap::new();
    let mut cur: Option<String> = None;
    let mut fields: Vec<(String, String)> = Vec::new();
    for line in vdata.lines() {
        let depth = tab_depth(line);
        let t = line.trim();
        let top = line.starts_with('\t') && !line.starts_with("\t\t");
        if top {
            if let Some(k) = t.strip_suffix('=').map(str::trim) {
                if !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                    if let Some(name) = cur.take() {
                        map.insert(name, std::mem::take(&mut fields));
                    }
                    cur = Some(k.to_string());
                    continue;
                }
            }
        }
        if cur.is_none() {
            continue;
        }
        if depth == 2 {
            if let Some((k, v)) = t.split_once(" = ") {
                let vv = v.trim().trim_matches('"');
                // single bare number only (skip vectors, flags, enums, objects).
                if k.starts_with("m_") && vv.split_whitespace().count() == 1 && vv.parse::<f64>().is_ok() {
                    fields.push((k.to_string(), vv.to_string()));
                }
            }
        }
    }
    if let Some(name) = cur.take() {
        map.insert(name, fields);
    }
    map
}

/// `m_nMaxHealth` -> "Max Health" (drops `m_` + the hungarian type prefix).
fn prettify_field(key: &str) -> String {
    let k = key.strip_prefix("m_").unwrap_or(key);
    let k = k.trim_start_matches(|c: char| c.is_ascii_lowercase());
    let mut out = String::new();
    for (i, ch) in k.chars().enumerate() {
        if ch.is_ascii_uppercase() && i > 0 && !out.ends_with(' ') {
            out.push(' ');
        }
        out.push(ch);
    }
    out
}

/// `citadel_breakable_prop_drop_gold` -> "Breakable Prop Drop Gold".
fn prettify_entity_name(key: &str) -> String {
    let k = key.strip_prefix("citadel_").unwrap_or(key);
    k.split('_')
        .filter(|s| !s.is_empty())
        .map(|w| {
            let mut c = w.chars();
            match c.next() {
                Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Read editable world entities for one `kind`: "minions" (all of
/// npc_units.vdata), "boxes" (breakable props in misc.vdata) or "powerups"
/// (powerup/pickup entities in misc.vdata).
#[tauri::command]
pub async fn world_config(
    app: tauri::AppHandle,
    helper_path: String,
    pak_path: String,
    kind: String,
) -> Result<Vec<EntityConfig>, String> {
    tauri::async_runtime::spawn_blocking(move || world_config_impl(app, helper_path, pak_path, kind))
        .await
        .map_err(|e| e.to_string())?
}

fn world_config_impl(
    app: tauri::AppHandle,
    helper_path: String,
    pak_path: String,
    kind: String,
) -> Result<Vec<EntityConfig>, String> {
    use tauri::Manager;
    let (rel, want): (&str, fn(&str) -> bool) = match kind.as_str() {
        "minions" => ("scripts/npc_units.vdata", |_| true),
        "boxes" => ("scripts/misc.vdata", |n: &str| n.contains("breakable")),
        "powerups" => ("scripts/misc.vdata", |n: &str| n.contains("powerup") || n.contains("pickup")),
        other => return Err(format!("unknown world kind '{other}'")),
    };
    let base = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("hero_portraits");
    std::fs::create_dir_all(&base).map_err(|e| e.to_string())?;
    let stem = rel.rsplit('/').next().unwrap_or(rel);
    let path = base.join(stem);
    if !path.exists() {
        crate::vpk::decompile_from_vpk(&helper_path, &pak_path, &format!("{rel}_c"), &path.to_string_lossy())?;
    }
    let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
    let map = parse_entities(&text);
    let mut out: Vec<EntityConfig> = map
        .into_iter()
        .filter(|(k, f)| want(k) && !f.is_empty())
        .map(|(key, fields)| EntityConfig {
            name: prettify_entity_name(&key),
            file: rel.to_string(),
            key,
            fields: fields
                .iter()
                .map(|(k, v)| {
                    let (number, unit) = split_value_unit(v);
                    AbilityProp { key: k.clone(), label: prettify_field(k), value: v.clone(), number, unit }
                })
                .collect(),
        })
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

/// The set of hero soundevent file stems that actually exist in the pak
/// (e.g. `abrams`, `viper`, `magician`). Cached to a text file so abilities that
/// reference shared/global events (`Player.Barrier.Activate`, `Ability.*`, …)
/// can be filtered out — those don't live in a per-hero file and aren't editable
/// here. Refreshed when the cache is missing.
fn valid_hero_stems(
    helper_path: &str,
    pak_path: &str,
    cache: &std::path::Path,
) -> std::collections::HashSet<String> {
    let text = if cache.exists() {
        std::fs::read_to_string(cache).unwrap_or_default()
    } else {
        let listed = crate::vpk::list(helper_path, pak_path, Some("soundevents/hero/"))
            .unwrap_or_default();
        let joined = listed.join("\n");
        let _ = std::fs::write(cache, &joined);
        joined
    };
    text.lines()
        .filter_map(|l| {
            let l = l.trim();
            let name = l.rsplit('/').next().unwrap_or(l);
            let stem = name
                .strip_suffix(".vsndevts_c")
                .or_else(|| name.strip_suffix(".vsndevts"))?;
            if stem.starts_with('_') {
                None // skip `_shared.vsndevts`
            } else {
                Some(stem.to_string())
            }
        })
        .collect()
}

/// Event names in a `.vsndevts` text that actually define a `vsnd_files`
/// (scalar or array) — i.e. real, editable sound events. Used to drop stale
/// ability references that name an event the soundevents file no longer defines
/// (e.g. an ability points at `Warden.LockDown.Explode` but the file only has
/// `Warden.LockDown.Hit/Expire/...`).
fn events_with_vsnd(text: &str) -> std::collections::HashSet<String> {
    let mut out = std::collections::HashSet::new();
    let mut cur: Option<String> = None;
    for line in text.lines() {
        let top = line.starts_with('\t') && !line.starts_with("\t\t");
        let t = line.trim();
        if top {
            // Event opener: `Name.With.Dots =` (the `{` is on the next line).
            if let Some(k) = t.strip_suffix('=').map(str::trim) {
                if !k.is_empty()
                    && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
                {
                    cur = Some(k.to_string());
                    continue;
                }
            }
        }
        if let Some(name) = &cur {
            if t.starts_with("vsnd_files") {
                out.insert(name.clone());
            }
        }
    }
    out
}

/// The set of real (vsnd-bearing) event names in a hero's soundevents file,
/// decompiling + caching it under `dir` on first use.
fn hero_event_set(
    helper: &str,
    pak: &str,
    dir: &std::path::Path,
    stem: &str,
) -> std::collections::HashSet<String> {
    let path = dir.join(format!("{stem}.vsndevts"));
    if !path.exists() {
        let _ = crate::vpk::decompile_from_vpk(
            helper,
            pak,
            &format!("soundevents/hero/{stem}.vsndevts_c"),
            &path.to_string_lossy(),
        );
    }
    std::fs::read_to_string(&path)
        .map(|t| events_with_vsnd(&t))
        .unwrap_or_default()
}

/// `event_name -> hero file stem` for every vsnd-bearing event across all hero
/// soundevents files. Built once (decompiling each file) and cached to
/// `event_index.json`, so an event's file is resolved by where it's actually
/// defined rather than guessed from its name prefix — the prefix often differs
/// from the file (e.g. `MoKrill.*` lives in `krill.vsndevts`, `Calico.*` in
/// `nano.vsndevts`, `Archer.*` in `orion.vsndevts`, many `Ability.*` events in
/// their owner's file). That mismatch was the "beep / no filepath" on those heroes.
fn hero_event_index(
    helper: &str,
    pak: &str,
    base: &std::path::Path,
    hero_stems: &std::collections::HashSet<String>,
) -> std::collections::HashMap<String, String> {
    let cache = base.join("event_index.json");
    if let Ok(t) = std::fs::read_to_string(&cache) {
        if let Ok(m) = serde_json::from_str::<std::collections::HashMap<String, String>>(&t) {
            if !m.is_empty() {
                return m;
            }
        }
    }
    let events_dir = base.join("heroevents");
    let _ = std::fs::create_dir_all(&events_dir);
    let mut idx = std::collections::HashMap::new();
    let mut stems: Vec<&String> = hero_stems.iter().collect();
    stems.sort(); // deterministic winner when an event name appears in two files
    for stem in stems {
        for ev in hero_event_set(helper, pak, &events_dir, stem) {
            idx.entry(ev).or_insert_with(|| stem.clone());
        }
    }
    let _ = std::fs::write(&cache, serde_json::to_string(&idx).unwrap_or_default());
    idx
}

/// The kit folder a sound ref lives in: `sounds/abilities/<x>` or
/// `sounds/weapons/<x>` (None for everything else).
fn kit_folder(r: &str) -> Option<String> {
    for root in ["sounds/abilities/", "sounds/weapons/"] {
        if let Some(rest) = r.strip_prefix(root) {
            let x = rest.split('/').next().unwrap_or("");
            if !x.is_empty() && rest.contains('/') {
                return Some(format!("{root}{x}"));
            }
        }
    }
    None
}

/// "Shared file" explanation for a stock ref outside the hero's own kit
/// folders, or None when the file is the hero's own.
fn shared_file_note(r: &str, own: &std::collections::HashSet<String>) -> Option<String> {
    let pretty = |seg: &str| -> String {
        seg.split('_')
            .filter(|w| !w.is_empty())
            .map(|w| {
                let mut c = w.chars();
                match c.next() {
                    Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                    None => String::new(),
                }
            })
            .collect::<Vec<_>>()
            .join(" ")
    };
    if let Some(rest) = r.strip_prefix("sounds/mods/") {
        // sounds/mods/<category>/<item>/<file>
        let parts: Vec<&str> = rest.split('/').collect();
        if parts.len() >= 3 {
            return Some(format!(
                "Valve reuses the {} item's sound file here - replacing it in this slot only changes this event, the item keeps its own.",
                pretty(parts[1])
            ));
        }
    }
    if r.starts_with("sounds/gameplay/status_effects/") {
        return Some(
            "Valve reuses a shared status-effect sound file here - replacing it in this slot only changes this event."
                .to_string(),
        );
    }
    if let Some(folder) = kit_folder(r) {
        if !own.contains(&folder) {
            return Some(format!(
                "Valve reuses another kit's sound file here ({folder}) - replacing it in this slot only changes this event."
            ));
        }
    }
    None
}

/// A hero's 4 abilities with icons + the distinct sounds each triggers, parsed
/// from `heroes.vdata` + `abilities.vdata`. The result (abilities + icon paths +
/// which sound events exist) is **static** game data, so it's cached per-hero to
/// `detail_<code>.json` — the frontend reads the live sound *pools* separately,
/// so only sounds you actually edit ever change. Pass `refresh: true` to rebuild.
fn hero_detail_impl(
    app: tauri::AppHandle,
    helper_path: String,
    pak_path: String,
    codename: String,
    refresh: Option<bool>,
) -> Result<Vec<HeroAbility>, String> {
    use tauri::Manager;
    let base = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("hero_portraits");
    hero_detail_at(&base, &helper_path, &pak_path, &codename, refresh)
}

/// `hero_detail` against an explicit cache dir (the app-data `hero_portraits`
/// folder) - split out so the folding rules can be exercised against the
/// real game data without a Tauri app handle.
pub(crate) fn hero_detail_at(
    base: &std::path::Path,
    helper_path: &str,
    pak_path: &str,
    codename: &str,
    refresh: Option<bool>,
) -> Result<Vec<HeroAbility>, String> {
    let base = base.to_path_buf();
    let helper_path = helper_path.to_string();
    let pak_path = pak_path.to_string();
    let codename = codename.to_string();
    std::fs::create_dir_all(&base).map_err(|e| e.to_string())?;

    // Serve the cached per-hero detail unless a refresh was requested. The
    // version marker invalidates caches built by older folding rules (v8: gun
    // and foley events no longer fold onto ability cards via the weak family /
    // name signals, empty vdata labels get a name, shared-file notes).
    let detail_cache = base.join(format!("detail_v8_{codename}.json"));
    if !refresh.unwrap_or(false) {
        if let Ok(text) = std::fs::read_to_string(&detail_cache) {
            if let Ok(cached) = serde_json::from_str::<Vec<HeroAbility>>(&text) {
                if !cached.is_empty() {
                    return Ok(cached);
                }
            }
        }
    }

    // Ensure the two data files are cached (decompiled from the pak).
    let heroes = base.join("heroes.vdata");
    if !heroes.exists() {
        crate::vpk::decompile_from_vpk(&helper_path, &pak_path, "scripts/heroes.vdata_c", &heroes.to_string_lossy())?;
    }
    let abilities = base.join("abilities.vdata");
    if !abilities.exists() {
        crate::vpk::decompile_from_vpk(&helper_path, &pak_path, "scripts/abilities.vdata_c", &abilities.to_string_lossy())?;
    }
    let heroes_text = std::fs::read_to_string(&heroes).map_err(|e| e.to_string())?;
    let abilities_text = std::fs::read_to_string(&abilities).map_err(|e| e.to_string())?;

    let bound = hero_bound_abilities(&heroes_text, &codename);
    if bound.is_empty() {
        return Err(format!("no bound abilities for hero '{codename}'"));
    }
    let ability_map = parse_abilities(&abilities_text);
    let hero_stems = valid_hero_stems(&helper_path, &pak_path, &base.join("hero_sound_files.txt"));
    // event_name -> the file that actually defines it (handles prefix/file name
    // mismatches and drops shared/stale events that no file defines).
    let event_index = hero_event_index(&helper_path, &pak_path, &base, &hero_stems);

    // Decode the ability icons (one batch).
    let icon_dir = base.join("ability_icons").join(&codename);
    std::fs::create_dir_all(&icon_dir).map_err(|e| e.to_string())?;
    let icon_internals: Vec<String> = bound
        .iter()
        .filter_map(|(_, a)| ability_map.get(a).and_then(|d| d.icon_internal.clone()))
        .collect();
    let stem_of = |internal: &str| -> String {
        internal
            .rsplit('/')
            .next()
            .unwrap_or(internal)
            .trim_end_matches(".vtex_c")
            .to_string()
    };
    // Decode any icons not already cached.
    let need: Vec<String> = icon_internals
        .iter()
        .filter(|i| !icon_dir.join(format!("{}.png", stem_of(i))).exists())
        .cloned()
        .collect();
    if !need.is_empty() {
        let _ = crate::vpk::texture_batch(&helper_path, &pak_path, &icon_dir.to_string_lossy(), &need);
    }

    // Pass 1: resolve every ability's vdata sounds to their owning file stem.
    // (Distinct events per ability, first label wins; events no file defines —
    // shared/global or stale refs — are dropped.)
    struct RawSound {
        label: String,
        event: String,
        stem: String,
    }
    let mut raw: Vec<(u32, String, Option<String>, Option<String>, Vec<RawSound>)> = Vec::new();
    let mut stem_freq: std::collections::BTreeMap<String, usize> = Default::default();
    for (slot, ability) in bound {
        let def = ability_map.get(&ability);
        let icon_path = def
            .and_then(|d| d.icon_internal.as_deref())
            .map(|i| icon_dir.join(format!("{}.png", stem_of(i))))
            .filter(|p| p.exists())
            .map(|p| p.to_string_lossy().into_owned());
        let icon_target = def.and_then(|d| d.icon_internal.clone());
        let mut seen = std::collections::HashSet::new();
        let mut sounds = Vec::new();
        if let Some(d) = def {
            for (label, event) in &d.sounds {
                let Some(stem) = event_index.get(event) else { continue };
                if seen.insert(event.clone()) {
                    *stem_freq.entry(stem.clone()).or_insert(0) += 1;
                    // A bare `m_strSound` field cleans to an empty label -
                    // name the row after the event instead of leaving a blank
                    // title (Grey Talon's charged-shot projectile impact).
                    let label = if label.trim().is_empty() {
                        prettify_hero_sound(event, &codename)
                    } else {
                        label.clone()
                    };
                    sounds.push(RawSound {
                        label,
                        event: event.clone(),
                        stem: stem.clone(),
                    });
                }
            }
        }
        raw.push((slot, ability, icon_path, icon_target, sounds));
    }

    // Ownership: the hero's own file(s) = the codename's file plus the stem
    // the MAJORITY of their vdata sounds resolve to (codename and file differ
    // for older heroes). Valve's vdata sometimes borrows ANOTHER hero's events
    // (Drifter's shadow mark plays Synth/Pocket cloak sounds) — those don't
    // belong on this hero's cards and stay editable under their real owner.
    let mut own_stems: std::collections::BTreeSet<String> = Default::default();
    if hero_stems.contains(&codename) {
        own_stems.insert(codename.clone());
    }
    if let Some((s, _)) = stem_freq.iter().max_by_key(|(_, n)| **n) {
        own_stems.insert(s.clone());
    }

    let mut out = Vec::new();
    for (slot, ability, icon_path, icon_target, sounds) in raw {
        let sounds = sounds
            .into_iter()
            .filter(|s| own_stems.contains(&s.stem))
            .map(|s| HeroAbilitySound {
                event_name: s.event,
                array_key: "vsnd_files".to_string(),
                events_relpath: format!("soundevents/hero/{}.vsndevts", s.stem),
                label: s.label,
                shared_note: None,
            })
            .collect();
        out.push(HeroAbility { slot, ability, icon_path, icon_target, sounds });
    }

    // The vdata only references a handful of events per ability (cast, hit
    // confirm…) — the hero's soundevents FILE carries the full set (projectile
    // loops, teleports, impacts…). Fold every remaining event into its ability
    // card. The game encodes the ability slot in three conventions, tried in
    // order per event:
    //   1. ref folder `sounds/abilities/<stem>/a<N>/…` or `…/a<N>_name/…`
    //   2. an `A<N>` segment in the event name (`Abrams.A1.SiphonLife.Cast`)
    //   3. the ability's name as a prefix of the event name (hero prefix and
    //      generic "Ability" segments stripped from both sides first)
    let norm = |s: &str| -> String {
        s.chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .map(|c| c.to_ascii_lowercase())
            .collect()
    };
    let code_n = norm(&codename);
    // Fold ONLY over the hero's own file(s) — scanning a borrowed hero's file
    // would drag foreign events (e.g. Synth.A2.*) onto these cards.
    let stems = own_stems.clone();
    // Per-ability normalized name candidates (full core + core minus its
    // leading dev-name segment), longest first so specific abilities win.
    // (ability index, normalized key, strong): strong = the ability's whole
    // name (with or without the codename), weak = the name minus its first
    // segment - enough on its own for ordinary ability events, not for gun /
    // foley ones (see Signal 4 below).
    let mut keys: Vec<(usize, String, bool)> = Vec::new();
    for (i, ha) in out.iter().enumerate() {
        let mut k = ha.ability.to_ascii_lowercase();
        for p in ["citadel_ability_", "ability_"] {
            if let Some(s) = k.strip_prefix(p) {
                k = s.to_string();
            }
        }
        let full = norm(&k);
        if full.len() >= 4 {
            keys.push((i, full.clone(), true));
        }
        if let Some(stripped) = full.strip_prefix(code_n.as_str()) {
            if stripped.len() >= 4 {
                keys.push((i, stripped.to_string(), true));
            }
        }
        // Drop the first underscore segment (usually the hero's dev name,
        // which may differ from the codename: `ability_bull_charge` → charge).
        if let Some((_, rest)) = k.split_once('_') {
            let r = norm(rest);
            if r.len() >= 4 {
                keys.push((i, r, false));
            }
        }
    }
    keys.sort_by_key(|(_, k, _)| std::cmp::Reverse(k.len()));
    // Event-name FAMILIES from the vdata-known events: an ability whose cast
    // sound is `Necro.Skull.Cast` owns every other `Necro.Skull.*` event —
    // this bridges vocabulary gaps the name heuristic can't (gravestone ↔
    // Gravedigging). Requires ≥2 segments so a bare hero prefix never claims.
    // A family that is itself the hero's GUN or FOLEY namespace never claims:
    // an ability that references the regular weapon shot (Grey Talon's Rain
    // of Arrows lists `Greytalon.Wpn.Fire`) must not drag every `*.Wpn.*`
    // reload/zoom/whizby event onto its card - those belong to the Gunfire
    // section below the abilities.
    let mut fams: Vec<(usize, String)> = Vec::new();
    for (i, ha) in out.iter().enumerate() {
        for s in &ha.sounds {
            if let Some(pos) = s.event_name.rfind('.') {
                let fam = &s.event_name[..pos];
                let generic = matches!(hero_sound_category(fam), "gunfire" | "movement");
                if fam.contains('.') && !generic && !fams.iter().any(|(fi, f)| *fi == i && f == fam)
                {
                    fams.push((i, fam.to_string()));
                }
            }
        }
    }
    fams.sort_by_key(|(_, f)| std::cmp::Reverse(f.len()));
    let mut claimed: std::collections::HashSet<String> = out
        .iter()
        .flat_map(|a| a.sounds.iter().map(|s| s.event_name.clone()))
        .collect();
    let snd_dir = base.join("heroevents");
    let _ = std::fs::create_dir_all(&snd_dir);
    // Every `vsnd_files` array of the hero's own file(s), kept around after
    // the fold for the shared-file notes (event -> its stock refs).
    let mut own_arrays: Vec<(String, String, kv3_core::ArrayInfo)> = Vec::new();
    for stem in &stems {
        let snd_file = snd_dir.join(format!("{stem}.vsndevts"));
        if !snd_file.exists() {
            let _ = crate::vpk::decompile_from_vpk(
                &helper_path,
                &pak_path,
                &format!("soundevents/hero/{stem}.vsndevts_c"),
                &snd_file.to_string_lossy(),
            );
        }
        let Ok(text) = std::fs::read_to_string(&snd_file) else { continue };
        let Ok(arrays) = kv3_core::list_arrays(&text) else { continue };
        let relpath = format!("soundevents/hero/{stem}.vsndevts");
        let slot_prefix = format!("sounds/abilities/{stem}/a");
        for a in arrays {
            if a.array_key != "vsnd_files" {
                continue;
            }
            own_arrays.push((relpath.clone(), slot_prefix.clone(), a));
        }
    }
    // Fold: walk every unclaimed array with the four signals below.
    for (relpath, slot_prefix, a) in own_arrays.iter().cloned() {
        {
            if claimed.contains(&a.event_name) {
                continue;
            }
            // Signal 1: any entry under the hero's aN / aN_name ability folder.
            let mut target: Option<usize> = None;
            for r in &a.entries {
                if let Some(rest) = r.strip_prefix(&slot_prefix) {
                    let mut ch = rest.chars();
                    if let (Some(n), Some(sep)) = (
                        ch.next().and_then(|c| c.to_digit(10)),
                        ch.next(),
                    ) {
                        if sep == '/' || sep == '_' {
                            target = out.iter().position(|ha| ha.slot == n);
                            if target.is_some() {
                                break;
                            }
                        }
                    }
                }
            }
            // Signal 2: an `A<N>` dot-segment in the event name.
            let segments: Vec<&str> = a.event_name.split('.').collect();
            if target.is_none() {
                for seg in &segments {
                    let s = seg.to_ascii_lowercase();
                    if s.len() == 2 && s.starts_with('a') {
                        if let Some(n) = s[1..].chars().next().and_then(|c| c.to_digit(10)) {
                            target = out.iter().position(|ha| ha.slot == n);
                            if target.is_some() {
                                break;
                            }
                        }
                    }
                }
            }
            // Signal 3: the event belongs to a family established by one of
            // the ability's vdata-known events.
            if target.is_none() {
                for (i, fam) in &fams {
                    if a.event_name.len() > fam.len()
                        && a.event_name.starts_with(fam.as_str())
                        && a.event_name.as_bytes()[fam.len()] == b'.'
                    {
                        target = Some(*i);
                        break;
                    }
                }
            }
            // Signal 4: an ability name prefixes the event (hero dev-name
            // first segment + generic "Ability" segments dropped). Gun and
            // foley events need the STRONG key (the whole ability name:
            // `Inferno.FlameDash.Step` is Flame Dash's footstep) - a weak
            // overlap ("jump" vs `GreyTalon.JumpLand`) is not evidence that a
            // landing thud is an ability sound; those stay in Gunfire /
            // Movement below.
            let generic = matches!(hero_sound_category(&a.event_name), "gunfire" | "movement");
            if target.is_none() && segments.len() >= 2 {
                let mut idx = 1; // segment 0 is the hero/dev name
                while idx < segments.len() && segments[idx].eq_ignore_ascii_case("ability") {
                    idx += 1;
                }
                let ev_core = norm(&segments[idx..].join(""));
                for (i, core, strong) in &keys {
                    if (*strong || !generic) && ev_core.starts_with(core.as_str()) {
                        target = Some(*i);
                        break;
                    }
                }
            }
            let Some(i) = target else { continue };
            claimed.insert(a.event_name.clone());
            out[i].sounds.push(HeroAbilitySound {
                label: prettify_hero_sound(&a.event_name, &codename),
                event_name: a.event_name,
                array_key: "vsnd_files".to_string(),
                events_relpath: relpath.clone(),
                shared_note: None,
            });
        }
    }

    // Shared-file notes: Valve sometimes points a hero's event at a file that
    // lives in an ITEM's folder (Billy's Blasted healing = Rescue Beam's heal
    // clip), the shared status-effect folder, or another hero's kit. The
    // slot then shows a foreign file name as its "Valve original", which
    // reads like a mis-filed event - say what it is instead. The hero's own
    // folders are the `sounds/abilities/<x>/` and `sounds/weapons/<x>/`
    // roots most of its file's refs use (dev folder names differ from
    // codenames: orion -> archer, slork -> fathom).
    {
        let mut folder_freq: std::collections::HashMap<String, usize> = Default::default();
        let mut refs_by_event: std::collections::HashMap<&str, &Vec<String>> = Default::default();
        for (_, _, a) in &own_arrays {
            refs_by_event.insert(a.event_name.as_str(), &a.entries);
            for r in &a.entries {
                if let Some(f) = kit_folder(r) {
                    *folder_freq.entry(f).or_insert(0) += 1;
                }
            }
        }
        // Own = the busiest abilities folder + the busiest weapons folder,
        // any folder named after the codename or the file stem (Grey Talon
        // spans archer/ + orion/), and any folder carrying at least a fifth
        // of the kit's refs - never a folder only borrowed for a clip or two.
        let total: usize = folder_freq.values().sum();
        let top = |root: &str| -> Option<String> {
            folder_freq
                .iter()
                .filter(|(f, _)| f.starts_with(root))
                .max_by_key(|(_, n)| **n)
                .map(|(f, _)| f.clone())
        };
        let mut own: std::collections::HashSet<String> = folder_freq
            .iter()
            .filter(|(f, n)| {
                **n * 5 >= total.max(1)
                    || f.contains(&code_n)
                    || stems.iter().any(|st| f.ends_with(&format!("/{st}")))
            })
            .map(|(f, _)| f.clone())
            .collect();
        own.extend(top("sounds/abilities/"));
        own.extend(top("sounds/weapons/"));
        for ha in out.iter_mut() {
            for s in ha.sounds.iter_mut() {
                let Some(refs) = refs_by_event.get(s.event_name.as_str()) else {
                    continue;
                };
                let Some(first) = refs.first() else { continue };
                s.shared_note = shared_file_note(first, &own);
            }
        }
    }

    // Cache the static detail for instant subsequent opens.
    if let Ok(json) = serde_json::to_string(&out) {
        let _ = std::fs::write(&detail_cache, json);
    }
    Ok(out)
}

// ---- Hero voicelines -------------------------------------------------------
// Each hero has a big `soundevents/vo/generated_vo_hero_<code>.vsndevts` (often
// 1000+ single-clip events). The Voicelines view lists them compactly; editor
// slots are only materialized for the few a user actually changes.

#[derive(serde::Serialize, serde::Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct VoiceLine {
    pub event_name: String,
    pub array_key: String,
    pub events_relpath: String,
    pub label: String,
    /// The first stock clip reference (for preview), if any.
    pub stock_ref: Option<String>,
}

/// `atlas_ally_astro_bounce_pad_01_hero_3d` -> "Ally Astro Bounce Pad 01".
fn prettify_voiceline(event: &str, code: &str) -> String {
    let mut s = event.strip_prefix(&format!("{code}_")).unwrap_or(event);
    for suf in ["_hero_3d", "_hero_2d", "_world_3d", "_3d", "_2d"] {
        if let Some(t) = s.strip_suffix(suf) {
            s = t;
            break;
        }
    }
    s.split('_')
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut c = w.chars();
            match c.next() {
                Some(f) => f.to_uppercase().chain(c).collect::<String>(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Parse a VO `.vsndevts` into `(event, first vsnd ref)` pairs.
fn parse_vo_events(text: &str) -> Vec<(String, Option<String>)> {
    let mut out: Vec<(String, Option<String>)> = Vec::new();
    let mut cur: Option<String> = None;
    let mut cur_ref: Option<String> = None;
    let mut in_vsnd = false;
    for line in text.lines() {
        let top = line.starts_with('\t') && !line.starts_with("\t\t");
        let t = line.trim();
        if top {
            if let Some(k) = t.strip_suffix('=').map(str::trim) {
                if !k.is_empty()
                    && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
                {
                    if let Some(name) = cur.take() {
                        out.push((name, cur_ref.take()));
                    }
                    cur = Some(k.to_string());
                    cur_ref = None;
                    in_vsnd = false;
                    continue;
                }
            }
        }
        if cur.is_none() {
            continue;
        }
        if t.starts_with("vsnd_files") {
            in_vsnd = true;
        }
        if in_vsnd && cur_ref.is_none() {
            if let Some(r) = between(t, "\"", ".vsnd\"") {
                cur_ref = Some(format!("{r}.vsnd"));
            }
        }
    }
    if let Some(name) = cur.take() {
        out.push((name, cur_ref.take()));
    }
    out
}

/// A hero's voicelines (from `soundevents/vo/generated_vo_hero_<code>.vsndevts`).
/// Cached per hero. Returns an empty list if the hero has no VO file.
fn hero_voicelines_impl(
    app: tauri::AppHandle,
    helper_path: String,
    pak_path: String,
    codename: String,
    refresh: Option<bool>,
) -> Result<Vec<VoiceLine>, String> {
    use tauri::Manager;
    let base = app.path().app_data_dir().map_err(|e| e.to_string())?.join("hero_portraits");
    std::fs::create_dir_all(&base).map_err(|e| e.to_string())?;

    let cache = base.join(format!("vo_{codename}.json"));
    if !refresh.unwrap_or(false) {
        if let Ok(t) = std::fs::read_to_string(&cache) {
            if let Ok(v) = serde_json::from_str::<Vec<VoiceLine>>(&t) {
                return Ok(v);
            }
        }
    }

    let relpath = format!("soundevents/vo/generated_vo_hero_{codename}.vsndevts");
    let vo_dir = base.join("voevents");
    std::fs::create_dir_all(&vo_dir).map_err(|e| e.to_string())?;
    let vo_file = vo_dir.join(format!("{codename}.vsndevts"));
    if refresh.unwrap_or(false) || !vo_file.exists() {
        // Missing file = hero has no VO; return empty rather than erroring.
        if crate::vpk::decompile_from_vpk(&helper_path, &pak_path, &format!("{relpath}_c"), &vo_file.to_string_lossy()).is_err() {
            let _ = std::fs::write(&cache, "[]");
            return Ok(vec![]);
        }
    }
    let text = std::fs::read_to_string(&vo_file).map_err(|e| e.to_string())?;
    let lines: Vec<VoiceLine> = parse_vo_events(&text)
        .into_iter()
        .filter(|(_, r)| r.is_some())
        .map(|(event, stock_ref)| VoiceLine {
            label: prettify_voiceline(&event, &codename),
            event_name: event,
            array_key: "vsnd_files".to_string(),
            events_relpath: relpath.clone(),
            stock_ref,
        })
        .collect();
    if let Ok(json) = serde_json::to_string(&lines) {
        let _ = std::fs::write(&cache, json);
    }
    Ok(lines)
}

/// One non-VO hero sound event (gunfire, ability, movement…) from
/// `soundevents/hero/<code>.vsndevts`, tagged with a coarse `category` so the UI
/// can group it. Shaped like `VoiceLine` (+ `category`) so it reuses the exact
/// same lazy slot-materialization path on the frontend.
#[derive(serde::Serialize, serde::Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct HeroSound {
    pub event_name: String,
    pub array_key: String,
    pub events_relpath: String,
    pub label: String,
    /// The first stock clip reference (for preview), if any.
    pub stock_ref: Option<String>,
    /// "gunfire" | "abilities" | "movement" | "other".
    pub category: String,
}

/// Coarse bucket for a hero sound event, by name convention. Order matters:
/// weapon first, then abilities, then movement/melee, else "other".
fn hero_sound_category(event: &str) -> &'static str {
    let segs: Vec<&str> = event.split('.').collect();
    let has = |names: &[&str]| {
        segs.iter()
            .any(|s| names.iter().any(|n| s.eq_ignore_ascii_case(n)))
    };
    // Weapon / bullet: Abrams.Wpn.Fire.Main, *.Whizby, *.Reload.*
    if has(&["Wpn", "Weapon", "Gun", "Bullet", "Whizby", "Reload"]) {
        return "gunfire";
    }
    // Abilities: `Ability.*`, an `A1`..`A4` segment, or common ability verbs.
    let has_slot_seg = segs.iter().any(|s| {
        let b = s.as_bytes();
        b.len() == 2 && b[0] == b'A' && b[1].is_ascii_digit()
    });
    if event.starts_with("Ability.") || has_slot_seg || has(&["Charge", "Leap", "Cast", "Ultimate"]) {
        return "abilities";
    }
    // Movement & melee foley.
    if has(&[
        "Footstep", "Footsteps", "Movement", "Jump", "JumpLand", "Land", "Mantle", "Melee", "Slide",
        "Dash", "Sprint", "Step", "Zipline", "Roll",
    ]) {
        return "movement";
    }
    "other"
}

/// `Abrams.Wpn.Fire.Main` -> "Wpn Fire Main" (drop a leading hero-code or
/// `Ability` segment; the full event name stays available as a tooltip).
fn prettify_hero_sound(event: &str, code: &str) -> String {
    let mut parts: Vec<&str> = event.split('.').collect();
    while let Some(first) = parts.first() {
        if first.eq_ignore_ascii_case(code) || first.eq_ignore_ascii_case("Ability") {
            parts.remove(0);
        } else {
            break;
        }
    }
    if parts.is_empty() {
        return event.to_string();
    }
    parts.join(" ")
}

/// A hero's non-VO sound events (gunfire, abilities, movement) from
/// The events file that holds a hero's own sounds. Usually
/// `soundevents/hero/<codename>.vsndevts`, but Valve keeps some heroes' files
/// under an older name (Abrams = hero_atlas -> abrams.vsndevts, Lady Geist =
/// ghost -> geist.vsndevts, Pocket = synth -> pocket.vsndevts), and the
/// "More sounds" section used to come up EMPTY for them (the codename file
/// does not exist, and that miss was cached as `[]`). The ability cards never
/// had this problem because `hero_detail_at` locates events through the
/// event index, so the file their vdata-bound sounds live in is the answer:
/// take the `soundevents/hero/*` file the cards reference most, falling back
/// to the codename when the cards reference none.
pub(crate) fn hero_sound_relpath(
    base: &std::path::Path,
    helper_path: &str,
    pak_path: &str,
    codename: &str,
) -> String {
    let fallback = format!("soundevents/hero/{codename}.vsndevts");
    let Ok(cards) = hero_detail_at(base, helper_path, pak_path, codename, None) else {
        return fallback;
    };
    let mut counts: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
    for c in &cards {
        for snd in &c.sounds {
            if snd.events_relpath.starts_with("soundevents/hero/") {
                *counts.entry(snd.events_relpath.as_str()).or_insert(0) += 1;
            }
        }
    }
    counts
        .into_iter()
        .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(a.0)))
        .map(|(rel, _)| rel.to_string())
        .unwrap_or(fallback)
}

/// `soundevents/hero/<code>.vsndevts` (resolved by `hero_sound_relpath`).
/// Cached per hero. Empty if no file.
fn hero_sounds_impl(
    app: tauri::AppHandle,
    helper_path: String,
    pak_path: String,
    codename: String,
    refresh: Option<bool>,
) -> Result<Vec<HeroSound>, String> {
    use tauri::Manager;
    let base = app.path().app_data_dir().map_err(|e| e.to_string())?.join("hero_portraits");
    std::fs::create_dir_all(&base).map_err(|e| e.to_string())?;

    let cache = base.join(format!("herosnd_{codename}.json"));
    if !refresh.unwrap_or(false) {
        if let Ok(t) = std::fs::read_to_string(&cache) {
            if let Ok(v) = serde_json::from_str::<Vec<HeroSound>>(&t) {
                return Ok(v);
            }
        }
    }

    let relpath = hero_sound_relpath(&base, &helper_path, &pak_path, &codename);
    let stem = relpath
        .trim_start_matches("soundevents/hero/")
        .trim_end_matches(".vsndevts")
        .to_string();
    let snd_dir = base.join("heroevents");
    std::fs::create_dir_all(&snd_dir).map_err(|e| e.to_string())?;
    let snd_file = snd_dir.join(format!("{stem}.vsndevts"));
    if refresh.unwrap_or(false) || !snd_file.exists() {
        if crate::vpk::decompile_from_vpk(&helper_path, &pak_path, &format!("{relpath}_c"), &snd_file.to_string_lossy()).is_err() {
            let _ = std::fs::write(&cache, "[]");
            return Ok(vec![]);
        }
    }
    let text = std::fs::read_to_string(&snd_file).map_err(|e| e.to_string())?;
    let sounds: Vec<HeroSound> = parse_vo_events(&text)
        .into_iter()
        .filter(|(_, r)| r.is_some())
        .map(|(event, stock_ref)| HeroSound {
            // Labels strip the file's own prefix (Abrams' events start with
            // "Abrams." although his codename is atlas).
            label: prettify_hero_sound(&event, &stem),
            category: hero_sound_category(&event).to_string(),
            event_name: event,
            array_key: "vsnd_files".to_string(),
            events_relpath: relpath.clone(),
            stock_ref,
        })
        .collect();
    if let Ok(json) = serde_json::to_string(&sounds) {
        let _ = std::fs::write(&cache, json);
    }
    Ok(sounds)
}

/// Open a game particle in an external viewer (VRF's Source2Viewer). Extracts
/// the compiled `.vpcf_c` from the pak to a temp file and launches `viewer_path`
/// on it. The viewer renders the real particle simulation (separate window).
#[tauri::command]
pub fn open_in_viewer(
    app: tauri::AppHandle,
    viewer_path: String,
    helper_path: String,
    pak_path: String,
    particle_path: String,
) -> Result<(), String> {
    use tauri::Manager;
    if viewer_path.trim().is_empty() {
        return Err("No Source2Viewer path configured".into());
    }
    // Tolerate a folder path: resolve it to the Source2Viewer.exe inside.
    let mut viewer = std::path::PathBuf::from(viewer_path.trim());
    if viewer.is_dir() {
        let candidate = viewer.join("Source2Viewer.exe");
        if candidate.is_file() {
            viewer = candidate;
        } else {
            return Err(format!(
                "'{}' is a folder with no Source2Viewer.exe - point this at the .exe in Setup",
                viewer.display()
            ));
        }
    }
    if !viewer.is_file() {
        return Err(format!("Source2Viewer.exe not found at {}", viewer.display()));
    }
    let dir = app.path().app_data_dir().map_err(|e| e.to_string())?.join("viewer");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let stem = particle_path.trim_end_matches(".vpcf").replace(['/', '\\'], "_");
    let out = dir.join(format!("{stem}.vpcf_c"));
    // Extract the compiled resource straight from the pak (no decompile).
    crate::vpk::extract(&helper_path, &pak_path, &format!("{particle_path}_c"), &out.to_string_lossy())
        .map_err(|e| format!("extract particle: {e}"))?;
    std::process::Command::new(&viewer)
        .arg(&out)
        .spawn()
        .map_err(|e| format!("launch viewer: {e}"))?;
    Ok(())
}

/// Particle effects belonging to an item, by name convention. Item effects live
/// under `particles/upgrades/<item_name>_*` (e.g. Cursed Relic = `upgrade_glitch`
/// → `particles/upgrades/upgrade_glitch_*`); some also reuse `particles/abilities`.
#[tauri::command]
pub fn item_particles(
    app: tauri::AppHandle,
    helper_path: String,
    pak_path: String,
    item_name: String,
) -> Result<Vec<String>, String> {
    let index = game_particle_index(&app, &helper_path, &pak_path, false)?;
    let name = item_name.to_lowercase();
    let stripped = name.strip_prefix("upgrade_").unwrap_or(&name);
    let mut out: Vec<String> = index
        .into_iter()
        .filter(|p| {
            let pl = p.to_lowercase();
            pl.contains(&name)
                || (pl.starts_with("particles/upgrades/") && !stripped.is_empty() && pl.contains(stripped))
        })
        .collect();
    out.sort();
    out.dedup();
    Ok(out)
}

// ---- Items (shop) ----------------------------------------------------------
// Items are abilities too (in abilities.vdata) with `m_strShopIconLarge`. The
// Items tab recreates the shop: grouped by category (slot type) and tier, each
// item drilling into its sound events for editing — same model as heroes.

#[derive(serde::Serialize, serde::Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ItemCard {
    /// Entity name (e.g. `upgrade_clip_size`) — also the slot-id seed + loc key.
    pub name: String,
    pub display_name: String,
    /// `weapon` | `vitality` | `spirit` | `other` (from `m_eItemSlotType`).
    pub category: String,
    /// 1..5 (from `m_iItemTier` `EModTier_N`); 0 if unknown.
    pub tier: u32,
    pub icon_path: Option<String>,
    /// The compiled `.vtex_c` path the game references — the override target for
    /// a custom icon, e.g. `panorama/images/items/weapon/alchemical_fire_psd.vtex_c`.
    pub icon_internal: Option<String>,
}

struct ItemDef {
    name: String,
    category: String,
    tier: u32,
    icon_internal: Option<String>,
    disabled: bool,
    /// (label, event) sound fields in declaration order.
    sounds: Vec<(String, String)>,
}

fn item_category(slot_type: &str) -> &'static str {
    match slot_type {
        "EItemSlotType_WeaponMod" => "weapon",
        "EItemSlotType_Armor" => "vitality",
        "EItemSlotType_Tech" => "spirit",
        _ => "other",
    }
}

/// Parse every shop item (block with `m_strShopIconLarge`) out of abilities.vdata
/// in one pass: category, tier, icon, disabled flag, and sound events.
fn parse_items(vdata: &str) -> Vec<ItemDef> {
    let mut out: Vec<ItemDef> = Vec::new();
    let mut cur: Option<ItemDef> = None;
    let mut has_icon = false;
    for line in vdata.lines() {
        let top_level = line.starts_with('\t') && !line.starts_with("\t\t");
        let t = line.trim();
        if top_level {
            if let Some(k) = t.strip_suffix('=').map(str::trim) {
                if !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                    // Flush the previous block if it was a real shop item.
                    if let Some(def) = cur.take() {
                        if has_icon {
                            out.push(def);
                        }
                    }
                    cur = Some(ItemDef {
                        name: k.to_string(),
                        category: "other".to_string(),
                        tier: 0,
                        icon_internal: None,
                        disabled: false,
                        sounds: vec![],
                    });
                    has_icon = false;
                    continue;
                }
            }
        }
        let Some(def) = cur.as_mut() else { continue };
        if t.starts_with("m_eItemSlotType") {
            if let Some(v) = between(t, "\"", "\"").or_else(|| t.rsplit('=').next().map(str::trim)) {
                def.category = item_category(v.trim()).to_string();
            }
        } else if t.starts_with("m_iItemTier") {
            if let Some(v) = t.rsplit("EModTier_").next() {
                def.tier = v.trim().trim_matches('"').parse().unwrap_or(0);
            }
        } else if t.starts_with("m_bDisabled ") || t == "m_bDisabled = true" {
            if t.contains("true") {
                def.disabled = true;
            }
        } else if t.starts_with("m_strShopIconLarge") {
            has_icon = true;
            if let Some(p) = between(t, "{images}/", ".psd") {
                def.icon_internal = Some(format!("panorama/images/{p}_psd.vtex_c"));
            }
        } else if def.icon_internal.is_none() && t.starts_with("m_strAbilityImage") {
            if let Some(p) = between(t, "{images}/", ".psd") {
                def.icon_internal = Some(format!("panorama/images/{p}_psd.vtex_c"));
            }
        } else if let Some(ev) = between(t, "soundevent:\"", "\"") {
            if !ev.is_empty() {
                let key = t.split('=').next().unwrap_or("");
                def.sounds.push((clean_sound_label(key), ev.to_string()));
            }
        }
    }
    if let Some(def) = cur.take() {
        if has_icon {
            out.push(def);
        }
    }
    out
}

/// Load item display names from the game's loose localization file (UTF-16),
/// derived from the pak path: `<game/citadel>/resource/localization/
/// citadel_gc_mod_names/citadel_gc_mod_names_english.txt`. Maps entity name -> name.
fn load_mod_names(pak_path: &str) -> std::collections::HashMap<String, String> {
    let mut map = std::collections::HashMap::new();
    let citadel = match std::path::Path::new(pak_path).parent() {
        Some(p) => p,
        None => return map,
    };
    let loc = citadel
        .join("resource/localization/citadel_gc_mod_names/citadel_gc_mod_names_english.txt");
    let bytes = match std::fs::read(&loc) {
        Ok(b) => b,
        Err(_) => return map,
    };
    let text = if bytes.starts_with(&[0xFF, 0xFE]) {
        let u16s: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16_lossy(&u16s)
    } else {
        String::from_utf8_lossy(&bytes).into_owned()
    };
    for line in text.lines() {
        // `"key"   "Value"` — grab the first two quoted tokens.
        let mut it = line.split('"').skip(1).step_by(2);
        if let (Some(k), Some(v)) = (it.next(), it.next()) {
            if k.is_empty() || k.ends_with("_search") || k == "Language" {
                continue;
            }
            map.entry(k.to_string()).or_insert_with(|| v.to_string());
        }
    }
    map
}

/// `Title Case` from an entity name, dropping a leading `upgrade_`.
fn prettify_item(name: &str) -> String {
    let n = name.strip_prefix("upgrade_").unwrap_or(name);
    n.split('_')
        .filter(|s| !s.is_empty())
        .map(|w| {
            let mut c = w.chars();
            match c.next() {
                Some(f) => f.to_uppercase().chain(c).collect::<String>(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// `event_name -> soundevents/mods/<cat>.vsndevts` across the three item sound
/// files, decompiled + cached once (mirrors `hero_event_index`).
fn mods_event_index(
    helper: &str,
    pak: &str,
    base: &std::path::Path,
) -> std::collections::HashMap<String, String> {
    let cache = base.join("mods_event_index.json");
    if let Ok(t) = std::fs::read_to_string(&cache) {
        if let Ok(m) = serde_json::from_str::<std::collections::HashMap<String, String>>(&t) {
            if !m.is_empty() {
                return m;
            }
        }
    }
    let dir = base.join("modevents");
    let _ = std::fs::create_dir_all(&dir);
    let mut idx = std::collections::HashMap::new();
    for stem in ["weapon", "armor", "tech"] {
        let path = dir.join(format!("{stem}.vsndevts"));
        if !path.exists() {
            let _ = crate::vpk::decompile_from_vpk(
                helper,
                pak,
                &format!("soundevents/mods/{stem}.vsndevts_c"),
                &path.to_string_lossy(),
            );
        }
        if let Ok(t) = std::fs::read_to_string(&path) {
            let relpath = format!("soundevents/mods/{stem}.vsndevts");
            for ev in events_with_vsnd(&t) {
                idx.entry(ev).or_insert_with(|| relpath.clone());
            }
        }
    }
    let _ = std::fs::write(&cache, serde_json::to_string(&idx).unwrap_or_default());
    idx
}

/// The shop item roster: every enabled shop item with category, tier, decoded
/// icon, and display name. Cached to `items/roster.json`; `refresh` rebuilds.
fn item_roster_impl(
    app: tauri::AppHandle,
    helper_path: String,
    pak_path: String,
    refresh: Option<bool>,
) -> Result<Vec<ItemCard>, String> {
    use tauri::Manager;
    let base = app.path().app_data_dir().map_err(|e| e.to_string())?.join("items");
    std::fs::create_dir_all(&base).map_err(|e| e.to_string())?;
    let refresh = refresh.unwrap_or(false);

    // `_v2` adds iconInternal (override target) — invalidate pre-field caches.
    let roster_cache = base.join("roster_v2.json");
    if refresh {
        let _ = std::fs::remove_file(&roster_cache);
        let _ = std::fs::remove_file(base.join("mods_event_index.json"));
        let _ = std::fs::remove_dir_all(base.join("modevents"));
        if let Ok(rd) = std::fs::read_dir(&base) {
            for e in rd.flatten() {
                if e.file_name().to_string_lossy().starts_with("detail_") {
                    let _ = std::fs::remove_file(e.path());
                }
            }
        }
    } else if let Ok(t) = std::fs::read_to_string(&roster_cache) {
        if let Ok(cards) = serde_json::from_str::<Vec<ItemCard>>(&t) {
            if !cards.is_empty() {
                return Ok(cards);
            }
        }
    }

    // abilities.vdata is cached under hero_portraits (shared with hero detail).
    let hp = app.path().app_data_dir().map_err(|e| e.to_string())?.join("hero_portraits");
    std::fs::create_dir_all(&hp).map_err(|e| e.to_string())?;
    let abilities = hp.join("abilities.vdata");
    if refresh || !abilities.exists() {
        crate::vpk::decompile_from_vpk(&helper_path, &pak_path, "scripts/abilities.vdata_c", &abilities.to_string_lossy())?;
    }
    let text = std::fs::read_to_string(&abilities).map_err(|e| e.to_string())?;
    let names = load_mod_names(&pak_path);

    let defs: Vec<ItemDef> = parse_items(&text)
        .into_iter()
        .filter(|d| {
            !d.disabled
                && d.icon_internal.is_some()
                && !d.name.starts_with("item_projectile_test")
                && !d.name.ends_with("_base")
                && !d.name.starts_with("cosmetic_")
        })
        .collect();

    // Decode icons (one batch of those not already cached).
    let icon_dir = base.join("icons");
    std::fs::create_dir_all(&icon_dir).map_err(|e| e.to_string())?;
    let stem_of = |internal: &str| -> String {
        internal.rsplit('/').next().unwrap_or(internal).trim_end_matches(".vtex_c").to_string()
    };
    let need: Vec<String> = defs
        .iter()
        .filter_map(|d| d.icon_internal.clone())
        .filter(|i| !icon_dir.join(format!("{}.png", stem_of(i))).exists())
        .collect();
    if !need.is_empty() {
        let _ = crate::vpk::texture_batch(&helper_path, &pak_path, &icon_dir.to_string_lossy(), &need);
    }

    let mut cards: Vec<ItemCard> = defs
        .iter()
        .map(|d| {
            let icon_path = d
                .icon_internal
                .as_deref()
                .map(|i| icon_dir.join(format!("{}.png", stem_of(i))))
                .filter(|p| p.exists())
                .map(|p| p.to_string_lossy().into_owned());
            ItemCard {
                name: d.name.clone(),
                display_name: names.get(&d.name).cloned().unwrap_or_else(|| prettify_item(&d.name)),
                category: d.category.clone(),
                tier: d.tier,
                icon_path,
                icon_internal: d.icon_internal.clone(),
            }
        })
        .collect();
    cards.sort_by(|a, b| {
        a.category.cmp(&b.category).then(a.tier.cmp(&b.tier)).then(a.display_name.cmp(&b.display_name))
    });

    if let Ok(json) = serde_json::to_string(&cards) {
        let _ = std::fs::write(&roster_cache, json);
    }
    Ok(cards)
}

/// One item's editable sound events (resolved to their `soundevents/mods/*` file
/// via the index; shared/stale events dropped). Cached per item.
fn item_detail_impl(
    app: tauri::AppHandle,
    helper_path: String,
    pak_path: String,
    item_name: String,
    refresh: Option<bool>,
) -> Result<Vec<HeroAbilitySound>, String> {
    use tauri::Manager;
    let base = app.path().app_data_dir().map_err(|e| e.to_string())?.join("items");
    std::fs::create_dir_all(&base).map_err(|e| e.to_string())?;

    let detail_cache = base.join(format!("detail_{item_name}.json"));
    if !refresh.unwrap_or(false) {
        if let Ok(t) = std::fs::read_to_string(&detail_cache) {
            if let Ok(cached) = serde_json::from_str::<Vec<HeroAbilitySound>>(&t) {
                return Ok(cached);
            }
        }
    }

    let hp = app.path().app_data_dir().map_err(|e| e.to_string())?.join("hero_portraits");
    let abilities = hp.join("abilities.vdata");
    if !abilities.exists() {
        crate::vpk::decompile_from_vpk(&helper_path, &pak_path, "scripts/abilities.vdata_c", &abilities.to_string_lossy())?;
    }
    let text = std::fs::read_to_string(&abilities).map_err(|e| e.to_string())?;
    let index = mods_event_index(&helper_path, &pak_path, &base);

    let def = parse_items(&text).into_iter().find(|d| d.name == item_name);
    let mut sounds = Vec::new();
    if let Some(d) = def {
        let mut seen = std::collections::HashSet::new();
        for (label, event) in &d.sounds {
            let relpath = match index.get(event) {
                Some(r) => r,
                None => continue,
            };
            if seen.insert(event.clone()) {
                // Same empty-label guard as the hero cards (`m_strSound`).
                let label = if label.trim().is_empty() {
                    event.split('.').skip(1).collect::<Vec<_>>().join(" ")
                } else {
                    label.clone()
                };
                sounds.push(HeroAbilitySound {
                    event_name: event.clone(),
                    array_key: "vsnd_files".to_string(),
                    events_relpath: relpath.clone(),
                    label: if label.is_empty() {
                        event.clone()
                    } else {
                        label
                    },
                    shared_note: None,
                });
            }
        }
    }
    if let Ok(json) = serde_json::to_string(&sounds) {
        let _ = std::fs::write(&detail_cache, json);
    }
    Ok(sounds)
}

/// One shop item's reference to a sound event (from abilities.vdata).
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemSoundRef {
    pub item_name: String,
    pub event_name: String,
    pub label: String,
}

/// Flat index of every enabled shop item's sound events, so the importer can
/// route an imported `mods/*` sound event to the item(s) that use it.
fn item_sound_index_impl(
    app: tauri::AppHandle,
    helper_path: String,
    pak_path: String,
) -> Result<Vec<ItemSoundRef>, String> {
    use tauri::Manager;
    let hp = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("hero_portraits");
    std::fs::create_dir_all(&hp).map_err(|e| e.to_string())?;
    let abilities = hp.join("abilities.vdata");
    if !abilities.exists() {
        crate::vpk::decompile_from_vpk(
            &helper_path,
            &pak_path,
            "scripts/abilities.vdata_c",
            &abilities.to_string_lossy(),
        )?;
    }
    let text = std::fs::read_to_string(&abilities).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for d in parse_items(&text) {
        if d.disabled {
            continue;
        }
        for (label, event) in d.sounds {
            out.push(ItemSoundRef {
                item_name: d.name.clone(),
                event_name: event,
                label,
            });
        }
    }
    Ok(out)
}

/// Extract one entry from a VPK via the bundled ValvePak helper.
#[tauri::command]
pub fn extract_vpk(
    helper_path: String,
    vpk: String,
    internal_path: String,
    out_file: String,
) -> Result<String, String> {
    crate::vpk::extract(&helper_path, &vpk, &internal_path, &out_file)
}

/// Read one event's current pool (entries + duration) from a KV3 `.vsndevts`.
#[tauri::command]
pub fn read_event_pool(events_path: String, event_name: String) -> Result<EventView, String> {
    let text = std::fs::read_to_string(&events_path)
        .map_err(|e| format!("reading {events_path}: {e}"))?;
    kv3_core::read_event(&text, &event_name).map_err(|e| e.to_string())
}

/// One slot to read: its events file, the event, and which array within it.
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SlotRef {
    pub events_path: String,
    pub event_name: String,
    #[serde(default)]
    pub array_key: Option<String>,
}

/// Read several slots at once (each from its own events file). Returns an
/// EventView per slot, in order; missing entries become `None` so one bad slot
/// doesn't fail the whole load.
#[tauri::command]
pub fn read_event_pools(slots: Vec<SlotRef>) -> Result<Vec<Option<EventView>>, String> {
    use std::collections::HashMap;
    let mut cache: HashMap<String, String> = HashMap::new();
    let mut out = Vec::new();
    for slot in slots {
        // A missing/unreadable events file yields `None` for that slot only — one
        // absent file (e.g. a hero events file not present in a refresh) must not
        // fail the whole load.
        if !cache.contains_key(&slot.events_path) {
            if let Ok(t) = std::fs::read_to_string(&slot.events_path) {
                cache.insert(slot.events_path.clone(), t);
            }
        }
        let key = slot.array_key.as_deref().unwrap_or("vsnd_files");
        let view = cache
            .get(&slot.events_path)
            .and_then(|text| kv3_core::read_event_array(text, &slot.event_name, key).ok());
        out.push(view);
    }
    Ok(out)
}

/// A moddable sound event discovered in the live (refreshed) soundevents tree.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscoveredEvent {
    pub events_relpath: String,
    pub event_name: String,
    pub array_key: String,
    pub stock_entry: String,
}

/// Enumerate every primary-`vsnd_files` event across the given soundevents files
/// (read from the app's refreshed `vanilla_root`). Secondary arrays
/// (`vsnd_files_opponent_control`, `vsnd_files_distance_xfade`, …) are skipped so
/// discovery yields one slot per event. Missing files are silently skipped — one
/// absent file must not fail the sweep. Drives auto-discovery of events a new
/// patch added (the frontend diffs this against a stored baseline).
#[tauri::command]
pub fn list_editable_events(
    vanilla_root: String,
    relpaths: Vec<String>,
) -> Result<Vec<DiscoveredEvent>, String> {
    let root = std::path::Path::new(&vanilla_root);
    let mut out = Vec::new();
    for rel in &relpaths {
        let rel_trim = rel.trim_matches('/');
        let path = root.join(rel_trim);
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(_) => continue,
        };
        if let Ok(arrays) = kv3_core::list_arrays(&text) {
            for a in arrays {
                if a.array_key != "vsnd_files" {
                    continue;
                }
                out.push(DiscoveredEvent {
                    events_relpath: rel.clone(),
                    event_name: a.event_name,
                    array_key: a.array_key,
                    stock_entry: a.entries.into_iter().next().unwrap_or_default(),
                });
            }
        }
    }
    Ok(out)
}

// ---- Sound inventory ("show every sound") ---------------------------------

/// One sound array of one event in the refreshed vanilla tree - the unit the
/// "All sounds" lists and the Find-a-sound search work on. Unlike
/// `DiscoveredEvent` this covers EVERY array of an event: the primary
/// `vsnd_files`, the layered `vsnd_files_<layer>` siblings and the per-track
/// `track_N.track_vsnd_files` arrays (a slot is an (event, array) pair).
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct InventoryEvent {
    pub events_relpath: String,
    pub event_name: String,
    pub array_key: String,
    /// First entry of the array (the game's stock clip for previews).
    pub stock_entry: String,
    /// How many clips the array carries (a pool of alternates, or one).
    pub entry_count: usize,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct SoundInventory {
    pub events: Vec<InventoryEvent>,
    /// Relpaths that aren't under `vanilla_root` yet (the caller refreshes
    /// them and re-lists) - a missing file never fails the whole sweep.
    pub missing: Vec<String>,
}

/// Walk the given soundevents files under `root` and list every sound array.
/// Empty arrays are skipped (nothing to preview or replace). Document order
/// is preserved per file; files come back in the order asked for.
pub(crate) fn sound_inventory_at(root: &std::path::Path, relpaths: &[String]) -> SoundInventory {
    let mut inv = SoundInventory::default();
    for rel in relpaths {
        let rel_trim = rel.trim_matches('/');
        let path = root.join(rel_trim);
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(_) => {
                inv.missing.push(rel.clone());
                continue;
            }
        };
        let Ok(arrays) = kv3_core::list_sound_arrays(&text) else { continue };
        for a in arrays {
            if a.entries.is_empty() {
                continue;
            }
            inv.events.push(InventoryEvent {
                events_relpath: rel.clone(),
                event_name: a.event_name,
                array_key: a.array_key,
                entry_count: a.entries.len(),
                stock_entry: a.entries.into_iter().next().unwrap_or_default(),
            });
        }
    }
    inv
}

/// The full sound-event inventory of the refreshed vanilla tree (every array
/// of every event in the given files). Cheap (fs + parse) but wrapped in
/// `spawn_blocking` so a 30-file sweep never stalls the window.
#[tauri::command]
pub async fn list_sound_events(
    vanilla_root: String,
    relpaths: Vec<String>,
) -> Result<SoundInventory, String> {
    tauri::async_runtime::spawn_blocking(move || {
        sound_inventory_at(std::path::Path::new(&vanilla_root), &relpaths)
    })
    .await
    .map_err(|e| e.to_string())
}

/// Validate + pretty-print a shipped sound baseline document and write it to
/// `path`. Shape: `{ "version": <number>, "entries": [ { "key", "group",
/// "label"? } ] }`. Path-parameterized so the writer is testable; the command
/// below pins the path to the repo's data file.
pub(crate) fn write_baseline_file(path: &std::path::Path, json: &str) -> Result<usize, String> {
    let doc: serde_json::Value =
        serde_json::from_str(json).map_err(|e| format!("baseline is not valid JSON: {e}"))?;
    let obj = doc.as_object().ok_or("baseline must be a JSON object")?;
    if !obj.get("version").map(|v| v.is_number()).unwrap_or(false) {
        return Err("baseline needs a numeric \"version\"".into());
    }
    let entries = obj
        .get("entries")
        .and_then(|v| v.as_array())
        .ok_or("baseline needs an \"entries\" array")?;
    for (i, e) in entries.iter().enumerate() {
        let ok = e
            .as_object()
            .map(|o| {
                o.get("key").map(|k| k.is_string()).unwrap_or(false)
                    && o.get("group").map(|g| g.is_string()).unwrap_or(false)
            })
            .unwrap_or(false);
        if !ok {
            return Err(format!("entry {i} needs string \"key\" and \"group\" fields"));
        }
    }
    let mut pretty = serde_json::to_string_pretty(&doc).map_err(|e| e.to_string())?;
    pretty.push('\n');
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(path, pretty).map_err(|e| format!("write {}: {e}", path.display()))?;
    Ok(entries.len())
}

/// Dev-build only: write the author's current "Most used" pins into the
/// repo's shipped baseline (`app/src/data/soundBaseline.json`) so they ship
/// with the next release. The path is relative to this crate's manifest at
/// compile time, which only means anything when running from source.
#[cfg(debug_assertions)]
#[tauri::command]
pub fn write_sound_baseline(json: String) -> Result<String, String> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("src")
        .join("data")
        .join("soundBaseline.json");
    write_baseline_file(&path, &json)?;
    Ok(path.to_string_lossy().into_owned())
}

/// Release builds have no repo to write into.
#[cfg(not(debug_assertions))]
#[tauri::command]
pub fn write_sound_baseline(_json: String) -> Result<String, String> {
    Err("Saving the shipped baseline only works in a dev build (npm run tauri dev)".into())
}

/// Validate + pretty-print the tab flavor-text map (a flat JSON object of
/// tab id -> one-line string) and write it to `path`. Path-parameterized so
/// the writer is testable; the command below pins the repo data file.
pub(crate) fn write_flavor_file(path: &std::path::Path, json: &str) -> Result<usize, String> {
    let doc: serde_json::Value =
        serde_json::from_str(json).map_err(|e| format!("flavor map is not valid JSON: {e}"))?;
    let obj = doc.as_object().ok_or("flavor map must be a JSON object")?;
    for (k, v) in obj {
        if !v.is_string() {
            return Err(format!("\"{k}\" must be a string"));
        }
    }
    let pretty = format!("{}\n", serde_json::to_string_pretty(&doc).map_err(|e| e.to_string())?);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(path, pretty).map_err(|e| format!("write {}: {e}", path.display()))?;
    Ok(obj.len())
}

/// Dev-build only: write the edited tab flavor lines into the repo's shipped
/// data file (`app/src/data/tabFlavor.json`) so they ship with the next
/// release. Same contract as `write_sound_baseline`.
#[cfg(debug_assertions)]
#[tauri::command]
pub fn write_tab_flavor(json: String) -> Result<String, String> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("src")
        .join("data")
        .join("tabFlavor.json");
    write_flavor_file(&path, &json)?;
    Ok(path.to_string_lossy().into_owned())
}

/// Release builds have no repo to write into.
#[cfg(not(debug_assertions))]
#[tauri::command]
pub fn write_tab_flavor(_json: String) -> Result<String, String> {
    Err("Editing flavor text only works in a dev build (npm run tauri dev)".into())
}

/// Derive all paths for a song name (the single source of truth).
#[tauri::command]
pub fn derive_paths(
    game_content_root: String,
    sound_folder: String,
    sound_name: String,
) -> DerivedPaths {
    paths::derive(&game_content_root, &sound_folder, &sound_name)
}

/// Sanitize a raw name into a valid `sound_name`.
#[tauri::command]
pub fn sanitize_name(input: String) -> String {
    paths::sanitize_sound_name(&input)
}

/// Create a fresh project pre-populated with the two match-intro events.
#[tauri::command]
pub fn new_project() -> Project {
    Project::default_for_match_intro()
}

/// Check existence of each path (for Setup validation chips). Returns a bool per
/// input path, in order.
#[tauri::command]
pub fn check_paths(paths: Vec<String>) -> Vec<bool> {
    paths
        .iter()
        .map(|p| !p.is_empty() && std::path::Path::new(p).exists())
        .collect()
}

/// Forward-slash string form of a path (the settings convention).
fn slash(p: &std::path::Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

/// Case-insensitive, separator-insensitive path equality for the checks.
fn same_path(a: &std::path::Path, b: &std::path::Path) -> bool {
    let norm = |p: &std::path::Path| slash(p).trim_end_matches('/').to_lowercase();
    norm(a) == norm(b)
}

/// The game pak a user-supplied path really means: the `pak01_dir.vpk` file
/// itself, or - for a folder anywhere inside the install (the Deadlock root,
/// game/, game/citadel, even game/bin/win64), a chunk file, or a typo next to
/// the real thing - the pak found by walking up to `game/citadel/pak01_dir.vpk`.
/// Pasting a FOLDER into the Game pak box is the #1 support case: the helper
/// then opens a directory as a file (".NET: Access to the path is denied") and
/// every decompile reports "not in cache".
pub(crate) fn resolve_pak_file(p: &std::path::Path) -> Option<std::path::PathBuf> {
    if p.is_file() {
        let name = p.file_name()?.to_string_lossy().to_lowercase();
        if name.ends_with("_dir.vpk") {
            return Some(p.to_path_buf());
        }
        let sib = p.with_file_name("pak01_dir.vpk");
        return sib.is_file().then_some(sib);
    }
    let mut dir = if p.is_dir() { Some(p.to_path_buf()) } else { p.parent().map(|d| d.to_path_buf()) };
    let mut hops = 0;
    while let Some(d) = dir {
        for rel in ["pak01_dir.vpk", "citadel/pak01_dir.vpk", "game/citadel/pak01_dir.vpk"] {
            let c = d.join(rel);
            if c.is_file() {
                return Some(c);
            }
        }
        hops += 1;
        if hops > 6 {
            break;
        }
        dir = d.parent().map(|x| x.to_path_buf());
    }
    None
}

/// The `game/citadel/addons` folder a path really means: derived from any
/// folder inside the install (walking up to the dir holding `gameinfo.gi`),
/// else from the pak's own folder. The folder itself may not exist yet on a
/// fresh install - `install()` creates it.
pub(crate) fn resolve_addons_dir(
    p: &std::path::Path,
    pak: Option<&std::path::Path>,
) -> Option<std::path::PathBuf> {
    let citadel_of = |d: &std::path::Path| -> Option<std::path::PathBuf> {
        let is_citadel = |c: &std::path::Path| {
            c.join("gameinfo.gi").is_file()
                && c.file_name().map_or(false, |n| n.eq_ignore_ascii_case("citadel"))
        };
        if is_citadel(d) {
            return Some(d.to_path_buf());
        }
        for rel in ["citadel", "game/citadel"] {
            let c = d.join(rel);
            if is_citadel(&c) {
                return Some(c);
            }
        }
        None
    };
    let mut dir = if p.as_os_str().is_empty() {
        None
    } else if p.is_dir() {
        Some(p.to_path_buf())
    } else {
        p.parent().map(|d| d.to_path_buf())
    };
    let mut hops = 0;
    while let Some(d) = dir {
        if let Some(c) = citadel_of(&d) {
            return Some(c.join("addons"));
        }
        hops += 1;
        if hops > 6 {
            break;
        }
        dir = d.parent().map(|x| x.to_path_buf());
    }
    pak.and_then(|k| k.parent()).and_then(citadel_of).map(|c| c.join("addons"))
}

/// One setup field's verdict: `ok`, else why - plus an unambiguous corrected
/// value when the app can derive one, which the frontend applies (a folder
/// pasted where the pak01_dir.vpk file belongs, a disk path in the addon-name
/// box, a chunk vpk instead of the _dir one, ...).
#[derive(serde::Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PathCheck {
    pub ok: bool,
    pub reason: Option<String>,
    pub fix: Option<String>,
}

#[derive(serde::Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct SetupPaths {
    pub csdk_root: String,
    pub addon_name: String,
    pub vpk_helper_path: String,
    pub deadlock_pak: String,
    pub addons_dir: String,
    pub sound_folder: String,
    pub vanilla_root: String,
}

#[derive(serde::Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct SetupCheck {
    pub compiler: PathCheck,
    pub game: PathCheck,
    pub vpk_helper: PathCheck,
    pub events: PathCheck,
    pub deadlock_pak: PathCheck,
    pub addons_dir: PathCheck,
    pub addon_name: PathCheck,
    pub sound_folder: PathCheck,
}

pub(crate) const DEFAULT_ADDON_NAME: &str = "eim_intro_music";
pub(crate) const DEFAULT_SOUND_FOLDER: &str = "sounds/music/match_intro";

/// Validate the Setup paths by KIND, not just existence: a folder in the Game
/// pak box "exists" but breaks every helper call; a disk path in Addon name
/// nests the CSDK addon under an impossible folder; a compiled-chunk vpk
/// isn't the directory pak. Each failing field carries a reason and, where
/// derivable, the corrected value (see `PathCheck`).
#[tauri::command]
pub fn validate_setup(paths: SetupPaths) -> SetupCheck {
    use std::path::Path;
    let ok = || PathCheck { ok: true, reason: None, fix: None };
    let bad = |reason: String, fix: Option<String>| PathCheck { ok: false, reason: Some(reason), fix };

    let csdk = paths.csdk_root.trim();
    let compiler = if csdk.is_empty() {
        bad("not set - run Auto-detect, or the first-run setup downloads the tools".into(), None)
    } else if Path::new(csdk).join("game/bin_tools/win64/resourcecompiler.exe").is_file() {
        ok()
    } else {
        bad(
            "resourcecompiler.exe not found under the CSDK root (expected game/bin_tools/win64/)".into(),
            None,
        )
    };
    let game = if csdk.is_empty() {
        bad("needs the CSDK root".into(), None)
    } else if Path::new(csdk).join("game/citadel/gameinfo.gi").is_file() {
        ok()
    } else {
        bad("game/citadel/gameinfo.gi not found under the CSDK root".into(), None)
    };

    let helper = paths.vpk_helper_path.trim().trim_matches('"');
    let hp = Path::new(helper);
    let vpk_helper = if helper.is_empty() {
        bad("not set - run Auto-detect".into(), None)
    } else if hp.is_dir() {
        let exe = hp.join("vpk-helper.exe");
        bad("this is a folder - point at vpk-helper.exe".into(), exe.is_file().then(|| slash(&exe)))
    } else if !hp.is_file() {
        bad("file not found".into(), None)
    } else {
        let n = hp.file_name().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
        if n.ends_with(".exe") || n.ends_with(".dll") {
            ok()
        } else {
            bad("expected vpk-helper.exe (or .dll)".into(), None)
        }
    };

    let vroot = paths.vanilla_root.trim();
    let events = if !vroot.is_empty() && Path::new(vroot).join("soundevents/music.vsndevts").is_file() {
        ok()
    } else {
        bad("game data not loaded yet - click Refresh game data (needs a valid Game pak)".into(), None)
    };

    let pak_raw = paths.deadlock_pak.trim();
    let pak_s = pak_raw.trim_matches('"');
    let pak_p = Path::new(pak_s);
    let resolved_pak = if pak_s.is_empty() { None } else { resolve_pak_file(pak_p) };
    let pak_fix = resolved_pak.as_ref().map(|r| slash(r));
    let is_dir_pak = pak_p.is_file()
        && pak_p
            .file_name()
            .map_or(false, |n| n.to_string_lossy().to_lowercase().ends_with("_dir.vpk"));
    let deadlock_pak = if pak_s.is_empty() {
        bad("not set - run Auto-detect, or pick Deadlock/game/citadel/pak01_dir.vpk".into(), None)
    } else if is_dir_pak && pak_raw == pak_s {
        ok()
    } else if is_dir_pak {
        bad("remove the quotes around the path".into(), pak_fix)
    } else if pak_p.is_dir() {
        bad(
            format!(
                "this is a folder - the Game pak must be the pak01_dir.vpk FILE{}",
                pak_fix.as_ref().map(|f| format!(" (found it: {f})")).unwrap_or_default()
            ),
            pak_fix,
        )
    } else if pak_p.is_file() {
        bad("pick pak01_dir.vpk (the _dir one), not a chunk or another file".into(), pak_fix)
    } else {
        bad("file not found".into(), pak_fix)
    };

    let addons_raw = paths.addons_dir.trim().trim_matches('"');
    let addons_p = Path::new(addons_raw);
    let resolved_addons = resolve_addons_dir(addons_p, resolved_pak.as_deref());
    let addons_fix = resolved_addons.as_ref().map(|r| slash(r));
    let addons_dir = if addons_raw.is_empty() {
        bad("not set - run Auto-detect, or pick Deadlock/game/citadel/addons".into(), addons_fix)
    } else if resolved_addons.as_deref().map_or(false, |r| same_path(r, addons_p)) {
        // The canonical folder (it may not exist yet - install creates it).
        ok()
    } else if addons_p.is_dir() {
        bad("this isn't the addons folder - Deadlock mounts game/citadel/addons".into(), addons_fix)
    } else {
        bad("folder not found".into(), addons_fix)
    };

    let name = paths.addon_name.trim();
    let addon_name = if name.is_empty() {
        bad("not set".into(), Some(DEFAULT_ADDON_NAME.into()))
    } else if name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.')) {
        ok()
    } else {
        bad(
            format!(
                "just a name like {DEFAULT_ADDON_NAME} (letters, digits, _), not a path - it's a work folder the app creates under the CSDK"
            ),
            Some(DEFAULT_ADDON_NAME.into()),
        )
    };

    let sf = paths.sound_folder.trim();
    let sound_folder = if sf.is_empty() {
        bad("not set".into(), Some(DEFAULT_SOUND_FOLDER.into()))
    } else if sf.contains(':')
        || sf.starts_with('/')
        || sf.starts_with('\\')
        || sf.split(['/', '\\']).any(|s| s == "..")
    {
        bad(
            format!(
                "must be a folder INSIDE the content tree, like {DEFAULT_SOUND_FOLDER} - not a path on disk"
            ),
            Some(DEFAULT_SOUND_FOLDER.into()),
        )
    } else if sf.contains('\\') {
        bad("use forward slashes".into(), Some(sf.replace('\\', "/")))
    } else {
        ok()
    };

    SetupCheck { compiler, game, vpk_helper, events, deadlock_pak, addons_dir, addon_name, sound_folder }
}

#[tauri::command]
pub fn load_project(path: String) -> Result<Project, String> {
    Project::load(&PathBuf::from(path)).map_err(|e| e.to_string())
}

/// Path of the autosaved project in the OS app-data dir.
fn state_path(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    use tauri::Manager;
    let dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir.join("project.json"))
}

/// Autosave the current project state (no compile).
#[tauri::command]
pub fn save_state(app: tauri::AppHandle, project: Project) -> Result<(), String> {
    project.save(&state_path(&app)?).map_err(|e| e.to_string())
}

/// Load the autosaved project, or None if there isn't one yet.
#[tauri::command]
pub fn load_state(app: tauri::AppHandle) -> Result<Option<Project>, String> {
    let path = state_path(&app)?;
    if path.exists() {
        Project::load(&path).map(Some).map_err(|e| e.to_string())
    } else {
        Ok(None)
    }
}

#[tauri::command]
pub fn save_project(path: String, project: Project) -> Result<(), String> {
    project
        .save(&PathBuf::from(path))
        .map_err(|e| e.to_string())
}

/// Path of the persisted user settings in the OS app-data dir. Settings are
/// machine-specific (tool/game paths) so they live here, not in a shareable
/// project file — durable across restarts and localStorage clears.
fn settings_path(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    use tauri::Manager;
    let dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir.join("settings.json"))
}

/// Persist the settings blob (shape is owned by the frontend) to app-data.
#[tauri::command]
pub fn save_settings(app: tauri::AppHandle, settings: serde_json::Value) -> Result<(), String> {
    let text = serde_json::to_string_pretty(&settings).map_err(|e| e.to_string())?;
    std::fs::write(settings_path(&app)?, text).map_err(|e| e.to_string())
}

/// Load the persisted settings blob, or None if none saved yet.
#[tauri::command]
pub fn load_settings(app: tauri::AppHandle) -> Result<Option<serde_json::Value>, String> {
    let path = settings_path(&app)?;
    if path.exists() {
        let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
        let v = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        Ok(Some(v))
    } else {
        Ok(None)
    }
}

// ---- Profiles --------------------------------------------------------------
// A profile is a named, self-contained build config (the project + imported
// mods + compile/install prefs like the pinned game slot) stored as one JSON
// file under app-data/profiles. Machine paths stay in settings.json (global),
// so switching profiles never disturbs setup.

fn profiles_dir(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    use tauri::Manager;
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("profiles");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir)
}

/// A profile name reduced to a safe file stem (no path separators or chars
/// Windows forbids). The sanitized form is the profile's canonical identity.
fn sanitize_profile(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| if "<>:\"/\\|?*".contains(c) || c.is_control() { ' ' } else { c })
        .collect();
    let cleaned = cleaned.trim().trim_matches('.').trim();
    if cleaned.is_empty() { "profile".to_string() } else { cleaned.to_string() }
}

fn profile_path(app: &tauri::AppHandle, name: &str) -> Result<PathBuf, String> {
    Ok(profiles_dir(app)?.join(format!("{}.json", sanitize_profile(name))))
}

/// List saved profile names (sorted), e.g. `["Superpack", "Vanilla"]`.
#[tauri::command]
pub fn list_profiles(app: tauri::AppHandle) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(profiles_dir(&app)?) {
        for e in rd.flatten() {
            let name = e.file_name();
            let name = name.to_string_lossy();
            if let Some(stem) = name.strip_suffix(".json") {
                out.push(stem.to_string());
            }
        }
    }
    out.sort_by_key(|s| s.to_lowercase());
    Ok(out)
}

/// Save a profile's blob (frontend-owned shape:
/// `{ project, importedMods, compilePrefs? }`).
#[tauri::command]
pub fn save_profile(
    app: tauri::AppHandle,
    name: String,
    data: serde_json::Value,
) -> Result<(), String> {
    let text = serde_json::to_string_pretty(&data).map_err(|e| e.to_string())?;
    std::fs::write(profile_path(&app, &name)?, text).map_err(|e| e.to_string())
}

/// Load a profile's blob, or None if it doesn't exist.
#[tauri::command]
pub fn load_profile(
    app: tauri::AppHandle,
    name: String,
) -> Result<Option<serde_json::Value>, String> {
    let path = profile_path(&app, &name)?;
    if path.exists() {
        let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
        let v = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        Ok(Some(v))
    } else {
        Ok(None)
    }
}

/// Delete a profile.
#[tauri::command]
pub fn delete_profile(app: tauri::AppHandle, name: String) -> Result<(), String> {
    let path = profile_path(&app, &name)?;
    if path.exists() {
        std::fs::remove_file(&path).map_err(|e| e.to_string())?;
    }
    Ok(())
}

// ---- Shared Pack -----------------------------------------------------------
// Sync a whole profile with another person through a shared folder (typically
// a git repo clone): export copies every referenced media file in and rewrites
// paths portable; import points them back at the reader's own copy.

#[tauri::command]
pub async fn export_shared_pack(
    app: tauri::AppHandle,
    dir: String,
    name: String,
    data: serde_json::Value,
) -> Result<crate::packsync::ExportReport, String> {
    use tauri::Manager;
    let app_data = app.path().app_data_dir().map_err(|e| e.to_string())?;
    tauri::async_runtime::spawn_blocking(move || {
        crate::packsync::export_pack(std::path::Path::new(&dir), &app_data, &name, data)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn import_shared_pack(dir: String) -> Result<crate::packsync::ImportResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        crate::packsync::import_pack(std::path::Path::new(&dir))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Pack Builder release helper: wrap an exported module vpk into a
/// ready-to-upload zip (vpk + README) with the description dropped alongside.
#[tauri::command]
pub async fn package_module_release(
    vpk_path: String,
    out_dir: String,
    zip_stem: String,
    description: String,
) -> Result<crate::packsync::ReleasePackage, String> {
    tauri::async_runtime::spawn_blocking(move || {
        crate::packsync::package_release(
            std::path::Path::new(&vpk_path),
            std::path::Path::new(&out_dir),
            &zip_stem,
            &description,
        )
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Rename a profile (overwrites any existing profile at the new name).
#[tauri::command]
pub fn rename_profile(app: tauri::AppHandle, from: String, to: String) -> Result<(), String> {
    let src = profile_path(&app, &from)?;
    let dst = profile_path(&app, &to)?;
    if src == dst {
        return Ok(());
    }
    if !src.exists() {
        return Err(format!("profile '{from}' not found"));
    }
    std::fs::rename(&src, &dst).map_err(|e| e.to_string())
}

// ---- Loose-file sound browser ---------------------------------------------
// The game pak has ~79k `sounds/**.vsnd_c`. We cache the full path index once,
// then serve it as a lazy folder tree (immediate subfolders + files) or a
// recursive search under a prefix — so the UI never loads the whole list.

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SoundFolder {
    pub name: String,
    /// Full prefix to drill into (e.g. `sounds/vo/atlas`).
    pub prefix: String,
    /// Number of sound files anywhere under this folder.
    pub count: usize,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SoundFile {
    /// The `.vsnd` reference (override target), e.g. `sounds/vo/atlas/x.vsnd`.
    pub reference: String,
    /// Friendly label (the file stem).
    pub label: String,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SoundBrowse {
    pub folders: Vec<SoundFolder>,
    pub files: Vec<SoundFile>,
    /// True when the result was capped (refine with search).
    pub truncated: bool,
    /// Total sound files in the index (for display).
    pub total: usize,
}

/// Build (and cache) the index of every `sounds/**.vsnd_c` path in the pak.
fn game_sound_index(
    app: &tauri::AppHandle,
    helper_path: &str,
    pak_path: &str,
    refresh: bool,
) -> Result<Vec<String>, String> {
    use tauri::Manager;
    let dir = app.path().app_data_dir().map_err(|e| e.to_string())?.join("hero_portraits");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let cache = dir.join("game_sounds.txt");
    if !refresh {
        if let Ok(t) = std::fs::read_to_string(&cache) {
            if !t.trim().is_empty() {
                return Ok(t.lines().map(|s| s.to_string()).collect());
            }
        }
    }
    // List + keep only sound references, stored as `.vsnd` (strip the `_c`).
    let mut refs: Vec<String> = crate::vpk::list(helper_path, pak_path, Some("sounds/"))?
        .into_iter()
        .filter(|p| p.ends_with(".vsnd_c"))
        .map(|p| p.trim_end_matches("_c").to_string())
        .collect();
    refs.sort();
    refs.dedup();
    let _ = std::fs::write(&cache, refs.join("\n"));
    Ok(refs)
}

/// Browse the game's sound tree under `prefix` (lazy). With `query`, returns a
/// flat recursive search (capped); without, returns immediate subfolders + the
/// files directly at this level.
fn browse_game_sounds_impl(
    app: tauri::AppHandle,
    helper_path: String,
    pak_path: String,
    prefix: String,
    query: Option<String>,
    refresh: Option<bool>,
) -> Result<SoundBrowse, String> {
    const CAP: usize = 500;
    let index = game_sound_index(&app, &helper_path, &pak_path, refresh.unwrap_or(false))?;
    let total = index.len();
    let pre = prefix.trim_matches('/');
    let pre_slash = if pre.is_empty() { String::new() } else { format!("{pre}/") };

    let q = query.unwrap_or_default().trim().to_lowercase();
    if !q.is_empty() {
        // Recursive search under the prefix.
        let mut files: Vec<SoundFile> = Vec::new();
        let mut truncated = false;
        for r in &index {
            if !pre_slash.is_empty() && !r.starts_with(&pre_slash) {
                continue;
            }
            if !r.to_lowercase().contains(&q) {
                continue;
            }
            if files.len() >= CAP {
                truncated = true;
                break;
            }
            files.push(SoundFile {
                label: sound_stem(r),
                reference: r.clone(),
            });
        }
        return Ok(SoundBrowse { folders: vec![], files, truncated, total });
    }

    // Folder view: immediate subfolders (with recursive counts) + direct files.
    use std::collections::BTreeMap;
    let mut folder_counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut files: Vec<SoundFile> = Vec::new();
    for r in &index {
        let rest = if pre_slash.is_empty() {
            r.as_str()
        } else if let Some(s) = r.strip_prefix(&pre_slash) {
            s
        } else {
            continue;
        };
        match rest.split_once('/') {
            Some((sub, _)) => {
                *folder_counts.entry(sub.to_string()).or_insert(0) += 1;
            }
            None => {
                files.push(SoundFile { label: sound_stem(r), reference: r.clone() });
            }
        }
    }
    let folders = folder_counts
        .into_iter()
        .map(|(name, count)| SoundFolder {
            prefix: if pre.is_empty() { name.clone() } else { format!("{pre}/{name}") },
            name,
            count,
        })
        .collect();
    let truncated = files.len() > CAP;
    files.truncate(CAP);
    Ok(SoundBrowse { folders, files, truncated, total })
}

/// Which of `refs` do NOT exist as real sound files in the pak. Used to gray
/// out stock entries whose preview would otherwise play a wrong/beep sound —
/// vanilla data contains both placeholder refs (`sounds/common/null.vsnd`) and
/// legacy refs to files Deadlock never shipped (`sounds/ui/beep07.vsnd`…).
/// If anything looks missing against the cached index, the index is rebuilt
/// once and rechecked, so a stale cache never reports a freshly-patched-in
/// file as missing.
#[tauri::command]
pub fn check_sound_refs(
    app: tauri::AppHandle,
    helper_path: String,
    pak_path: String,
    refs: Vec<String>,
) -> Result<Vec<String>, String> {
    use std::collections::HashSet;
    let missing_against = |index: &[String]| -> Vec<String> {
        let set: HashSet<&str> = index.iter().map(|s| s.as_str()).collect();
        refs.iter().filter(|r| !set.contains(r.as_str())).cloned().collect()
    };
    let index = game_sound_index(&app, &helper_path, &pak_path, false)?;
    let missing = missing_against(&index);
    if missing.is_empty() {
        return Ok(missing);
    }
    // Could be a stale cache (a patch added the file) — rebuild and recheck,
    // but only once per app run: vanilla data has refs that are GENUINELY
    // missing (legacy files Deadlock never shipped), so without this guard
    // every pool load would re-list the whole pak.
    static REBUILT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if REBUILT.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return Ok(missing);
    }
    let index = game_sound_index(&app, &helper_path, &pak_path, true)?;
    Ok(missing_against(&index))
}

/// `sounds/vo/atlas/atlas_ally_x.vsnd` -> `atlas_ally_x`.
fn sound_stem(reference: &str) -> String {
    reference
        .rsplit('/')
        .next()
        .unwrap_or(reference)
        .trim_end_matches(".vsnd")
        .to_string()
}

// ---- Effects: particle browser + recolor preview ---------------------------
// Hero/item ability VFX are particle systems (`particles/**.vpcf_c`). We browse
// the pak's particle tree exactly like sounds, and for a chosen particle we
// decompile it, pull its color params + sprite textures, and decode those
// sprites to PNG so the UI can render an approximate (recolorable) preview.

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ParticleFolder {
    pub name: String,
    pub prefix: String,
    pub count: usize,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ParticleFile {
    /// The `.vpcf` reference (override target), e.g. `particles/abilities/x.vpcf`.
    pub reference: String,
    pub label: String,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ParticleBrowse {
    pub folders: Vec<ParticleFolder>,
    pub files: Vec<ParticleFile>,
    pub truncated: bool,
    pub total: usize,
}

/// Build (and cache) the index of every `particles/**.vpcf_c` path in the pak,
/// stored as `.vpcf` references (the `_c` stripped).
fn game_particle_index(
    app: &tauri::AppHandle,
    helper_path: &str,
    pak_path: &str,
    refresh: bool,
) -> Result<Vec<String>, String> {
    use tauri::Manager;
    let dir = app.path().app_data_dir().map_err(|e| e.to_string())?.join("hero_portraits");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let cache = dir.join("game_particles.txt");
    if !refresh {
        if let Ok(t) = std::fs::read_to_string(&cache) {
            if !t.trim().is_empty() {
                return Ok(t.lines().map(|s| s.to_string()).collect());
            }
        }
    }
    let mut refs: Vec<String> = crate::vpk::list(helper_path, pak_path, Some("particles/"))?
        .into_iter()
        .filter(|p| p.ends_with(".vpcf_c"))
        .map(|p| p.trim_end_matches("_c").to_string())
        .collect();
    refs.sort();
    refs.dedup();
    let _ = std::fs::write(&cache, refs.join("\n"));
    Ok(refs)
}

/// Browse the game's particle tree under `prefix` (lazy folders) or search by
/// `query` (recursive, capped). Mirrors `browse_game_sounds`.
#[tauri::command]
pub fn browse_particles(
    app: tauri::AppHandle,
    helper_path: String,
    pak_path: String,
    prefix: String,
    query: Option<String>,
    refresh: Option<bool>,
) -> Result<ParticleBrowse, String> {
    const CAP: usize = 500;
    let index = game_particle_index(&app, &helper_path, &pak_path, refresh.unwrap_or(false))?;
    let total = index.len();
    let pre = prefix.trim_matches('/');
    let pre_slash = if pre.is_empty() { String::new() } else { format!("{pre}/") };

    let q = query.unwrap_or_default().trim().to_lowercase();
    if !q.is_empty() {
        let mut files: Vec<ParticleFile> = Vec::new();
        let mut truncated = false;
        for r in &index {
            if !pre_slash.is_empty() && !r.starts_with(&pre_slash) {
                continue;
            }
            if !r.to_lowercase().contains(&q) {
                continue;
            }
            if files.len() >= CAP {
                truncated = true;
                break;
            }
            files.push(ParticleFile { label: particle_stem(r), reference: r.clone() });
        }
        return Ok(ParticleBrowse { folders: vec![], files, truncated, total });
    }

    use std::collections::BTreeMap;
    let mut folder_counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut files: Vec<ParticleFile> = Vec::new();
    for r in &index {
        let rest = if pre_slash.is_empty() {
            r.as_str()
        } else if let Some(s) = r.strip_prefix(&pre_slash) {
            s
        } else {
            continue;
        };
        match rest.split_once('/') {
            Some((sub, _)) => {
                *folder_counts.entry(sub.to_string()).or_insert(0) += 1;
            }
            None => files.push(ParticleFile { label: particle_stem(r), reference: r.clone() }),
        }
    }
    let folders = folder_counts
        .into_iter()
        .map(|(name, count)| ParticleFolder {
            prefix: if pre.is_empty() { name.clone() } else { format!("{pre}/{name}") },
            name,
            count,
        })
        .collect();
    let truncated = files.len() > CAP;
    files.truncate(CAP);
    Ok(ParticleBrowse { folders, files, truncated, total })
}

/// `particles/abilities/abrams/abrams_charge.vpcf` -> `abrams_charge`.
fn particle_stem(reference: &str) -> String {
    reference.rsplit('/').next().unwrap_or(reference).trim_end_matches(".vpcf").to_string()
}

/// One RGBA color found in a particle source.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq)]
pub struct RgbaColor {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EffectPreview {
    /// The `.vpcf` reference this preview is for.
    pub particle_path: String,
    /// Absolute paths to decoded sprite PNGs the particle uses.
    pub sprites: Vec<String>,
    /// Distinct colors found (for the base tint / dominant color).
    pub colors: Vec<RgbaColor>,
}

/// True for a vpcf key that holds an RGB(A) color literal we can recolor.
fn is_color_key(key: &str) -> bool {
    key.contains("Color") && !key.contains("Scale") && !key.contains("Blend")
}

/// Pull every `m_*Color* = [ r, g, b(, a) ]` literal out of a vpcf source.
fn parse_particle_colors(text: &str) -> Vec<RgbaColor> {
    let mut out: Vec<RgbaColor> = Vec::new();
    for line in text.lines() {
        if let Some(c) = parse_color_line(line) {
            if !out.contains(&c) {
                out.push(c);
            }
        }
    }
    out
}

/// If `line` is a recolorable color literal, return its parsed color.
fn parse_color_line(line: &str) -> Option<RgbaColor> {
    let t = line.trim();
    let (key, rest) = t.split_once('=')?;
    let key = key.trim();
    if !key.starts_with("m_") || !is_color_key(key) {
        return None;
    }
    let inner = rest.trim().strip_prefix('[')?.strip_suffix(']')?;
    let nums: Vec<u32> = inner
        .split(',')
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .filter_map(|s| s.parse::<u32>().ok())
        .collect();
    if nums.len() < 3 || nums.len() > 4 || nums.iter().any(|n| *n > 255) {
        return None;
    }
    Some(RgbaColor {
        r: nums[0] as u8,
        g: nums[1] as u8,
        b: nums[2] as u8,
        a: if nums.len() == 4 { nums[3] as u8 } else { 255 },
    })
}

/// Pull unique `m_hTexture = resource:"...vtex"` references from a vpcf source.
fn parse_texture_refs(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in text.lines() {
        let t = line.trim();
        if !t.contains("m_hTexture") {
            continue;
        }
        if let Some(p) = between(t, "resource:\"", "\"") {
            let p = p.to_string();
            if p.ends_with(".vtex") && !out.contains(&p) {
                out.push(p);
            }
        }
    }
    out
}

/// Decompile a particle + decode its sprites for an approximate recolor preview.
/// Cached per particle (decoded sprites are reused).
#[tauri::command]
pub fn effect_preview(
    app: tauri::AppHandle,
    helper_path: String,
    pak_path: String,
    particle_path: String,
    refresh: Option<bool>,
) -> Result<EffectPreview, String> {
    use tauri::Manager;
    let base = app.path().app_data_dir().map_err(|e| e.to_string())?.join("hero_portraits");
    let pdir = base.join("effects");
    let sdir = base.join("effectsprites");
    std::fs::create_dir_all(&pdir).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&sdir).map_err(|e| e.to_string())?;

    let stem = particle_path.trim_end_matches(".vpcf").replace(['/', '\\'], "_");
    let vpcf = pdir.join(format!("{stem}.vpcf"));
    if refresh.unwrap_or(false) || !vpcf.exists() {
        crate::vpk::decompile_from_vpk(
            &helper_path,
            &pak_path,
            &format!("{particle_path}_c"),
            &vpcf.to_string_lossy(),
        )?;
    }
    let text = std::fs::read_to_string(&vpcf).map_err(|e| e.to_string())?;
    let colors = parse_particle_colors(&text);

    // Decode the referenced sprite textures (as `.vtex_c`) to PNG, one batch.
    let tex_c: Vec<String> = parse_texture_refs(&text).into_iter().map(|p| format!("{p}_c")).collect();
    let mut sprites: Vec<String> = Vec::new();
    if !tex_c.is_empty() {
        match crate::vpk::texture_batch(&helper_path, &pak_path, &sdir.to_string_lossy(), &tex_c) {
            Ok(pairs) => sprites = pairs.into_iter().map(|(_, png)| png).collect(),
            Err(e) => eprintln!("effect_preview: sprite decode failed: {e}"),
        }
    }
    Ok(EffectPreview { particle_path, sprites, colors })
}

/// Decompile a compiled particle from the pak into KV3 text (read-only source
/// view for the Effects tab). Async + spawn_blocking (CLAUDE.md sync-command
/// rule): the helper shell-out is slow on big paks.
#[tauri::command]
pub async fn read_particle_text(
    helper_path: String,
    pak_path: String,
    particle_path: String,
) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let stem = particle_path.trim_end_matches(".vpcf").replace(['/', '\\'], "_");
        let tmp = std::env::temp_dir().join(format!("eim_particle_{stem}.vpcf"));
        crate::vpk::decompile_from_vpk(
            &helper_path,
            &pak_path,
            &format!("{particle_path}_c"),
            &tmp.to_string_lossy(),
        )?;
        let text = std::fs::read_to_string(&tmp).map_err(|e| e.to_string());
        let _ = std::fs::remove_file(&tmp);
        text
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Child `.vpcf` references of a decompiled particle source, in file order.
fn particle_child_refs(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.lines() {
        if !line.contains("m_ChildRef") {
            continue;
        }
        let Some(i) = line.find("resource:\"") else { continue };
        let rest = &line[i + "resource:\"".len()..];
        let Some(end) = rest.find('"') else { continue };
        let p = &rest[..end];
        if p.ends_with(".vpcf") && !out.iter().any(|e| e == p) {
            out.push(p.to_string());
        }
    }
    out
}

/// Stage a particle (plus its child systems) as vpcf63 sources under the CSDK
/// content tree and open it in the real particle editor (Deadlock_with_tools).
/// Async + spawn_blocking: many helper shell-outs for deep child trees.
#[tauri::command]
pub async fn open_in_particle_editor(
    csdk_root: String,
    helper_path: String,
    pak_path: String,
    particle_path: String,
) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        open_in_particle_editor_blocking(csdk_root, helper_path, pak_path, particle_path)
    })
    .await
    .map_err(|e| e.to_string())?
}

fn open_in_particle_editor_blocking(
    csdk_root: String,
    helper_path: String,
    pak_path: String,
    particle_path: String,
) -> Result<String, String> {
    use std::collections::HashSet;
    let root = std::path::Path::new(&csdk_root);
    crate::models::require_tools_content(root, "the particle editor")?;
    let content_root = root.join("content").join("citadel_addons").join("eim_inspect");
    // The inspect addon is ephemeral staging - wipe both sides so it never
    // accumulates stale trees across inspections.
    let _ = std::fs::remove_dir_all(&content_root);
    let _ = std::fs::remove_dir_all(root.join("game").join("citadel_addons").join("eim_inspect"));
    // Walk the child-ref tree: depth-capped, count-capped, each path staged
    // once. A child that fails to decompile is skipped, not fatal - the root
    // particle failing IS fatal (there'd be nothing to open).
    let mut staged: HashSet<String> = HashSet::new();
    let mut queue: Vec<(String, u32)> = vec![(particle_path.clone(), 0)];
    while let Some((rel, depth)) = queue.pop() {
        if staged.len() >= 60 || staged.contains(&rel) {
            continue;
        }
        let dest = content_root.join(&rel);
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        if let Err(e) = crate::vpk::decompile_from_vpk(
            &helper_path,
            &pak_path,
            &format!("{rel}_c"),
            &dest.to_string_lossy(),
        ) {
            if rel == particle_path {
                return Err(format!("decompile {rel}: {e}"));
            }
            eprintln!("open_in_particle_editor: skipping child {rel}: {e}");
            continue;
        }
        let text = std::fs::read_to_string(&dest).map_err(|e| e.to_string())?;
        // The CSDK tools reject vpcf64+ sources; pin to the proven vpcf63.
        let text = crate::compile::normalize_vpcf_header(&text);
        std::fs::write(&dest, &text).map_err(|e| e.to_string())?;
        staged.insert(rel);
        if depth < 4 {
            for child in particle_child_refs(&text) {
                if !staged.contains(&child) {
                    queue.push((child, depth + 1));
                }
            }
        }
    }
    let n = staged.len();
    // Launch the game exe DIRECTLY, not Deadlock_with_tools.exe: that shim is
    // a .NET launcher with its own saved install path, so it can open a whole
    // different CSDK than the one this vpcf was staged into. deadlock.exe next
    // to it resolves gameinfo relative to itself - always THIS csdk. The flags
    // mirror the community CFGtools "BinTools" profile (+ our addon/asset).
    let exe = ["bin_tools", "bin"]
        .iter()
        .map(|b| root.join("game").join(b).join("win64").join("deadlock.exe"))
        .find(|p| p.exists());
    match exe {
        Some(exe) => {
            let mut cmd = std::process::Command::new(&exe);
            if let Some(dir) = exe.parent() {
                cmd.current_dir(dir);
            }
            cmd.args([
                "-tools",
                "-danger_mode_ignore_schema_mismatches",
                "-addon",
                "eim_inspect",
                "-asset",
                &particle_path,
            ]);
            // Fire and forget: the editor outlives us, never wait on it.
            cmd.spawn().map_err(|e| format!("launching particle editor: {e}"))?;
            Ok(format!(
                "staged {n} file(s) into eim_inspect - launching the CSDK tools (takes a bit)"
            ))
        }
        None => Ok(format!(
            "staged {n} file(s) into {} - launch the CSDK tools and open {particle_path}",
            content_root.display()
        )),
    }
}

/// Copy a user-picked media file into the app-data vault and return the
/// vaulted path. Overrides that reference loose files (Downloads etc.) break
/// when the user tidies up - vaulting at pick time makes them durable. Files
/// already under app-data are returned as-is.
#[tauri::command]
pub async fn vault_file(app: tauri::AppHandle, path: String) -> Result<String, String> {
    use tauri::Manager;
    let data_dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
    tauri::async_runtime::spawn_blocking(move || {
        let src = std::path::Path::new(&path);
        if !src.is_file() {
            return Err(format!("file not found: {path}"));
        }
        if src.starts_with(&data_dir) {
            return Ok(path);
        }
        let vault = data_dir.join("vault");
        std::fs::create_dir_all(&vault).map_err(|e| e.to_string())?;
        let name = src
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "file".into());
        // Hash the FULL source path so same-named files from different folders
        // coexist, and re-picking the same file reuses its vaulted copy.
        let dest = vault.join(format!("{}_{name}", &crate::compile::fingerprint(&path)[..12]));
        if !dest.exists() {
            std::fs::copy(src, &dest).map_err(|e| e.to_string())?;
        }
        Ok(dest.to_string_lossy().into_owned())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Decode one texture from the game pak to a PNG in the app-data cache and
/// return its path (+dimensions). Feeds the Menu Art tab's vanilla previews;
/// the cache key is the internal path, so repeat views are instant.
#[tauri::command]
pub async fn decode_pak_texture(
    app: tauri::AppHandle,
    helper_path: String,
    pak_path: String,
    internal_path: String,
) -> Result<DecodedTexture, String> {
    use tauri::Manager;
    let cache = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("menu_art");
    tauri::async_runtime::spawn_blocking(move || {
        std::fs::create_dir_all(&cache).map_err(|e| e.to_string())?;
        let stem = internal_path
            .trim_end_matches(".vtex_c")
            .trim_end_matches(".vtex")
            .replace(['/', '\\'], "_");
        let png = cache.join(format!("{stem}.png"));
        if !png.exists() {
            let internal = if internal_path.ends_with(".vtex_c") {
                internal_path.clone()
            } else {
                format!("{}.vtex_c", internal_path.trim_end_matches(".vtex"))
            };
            let decoded =
                crate::vpk::texture_batch(&helper_path, &pak_path, &cache.to_string_lossy(), &[internal])
                    .map_err(|e| e.to_string())?;
            let src = decoded
                .first()
                .map(|(_, p)| p.clone())
                .ok_or_else(|| format!("texture not found in pak: {internal_path}"))?;
            if std::path::Path::new(&src) != png {
                std::fs::rename(&src, &png).or_else(|_| {
                    std::fs::copy(&src, &png).map(|_| ())
                }).map_err(|e| e.to_string())?;
            }
        }
        let (width, height) = png_dimensions(&png)?;
        Ok(DecodedTexture { png: png.to_string_lossy().into_owned(), width, height })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// List the compiled textures inside a mod vpk (for the bundled-mod retexture
/// picker). Panorama images are excluded (the Menu Art / icon pipeline owns
/// those); everything else stays - color maps carry hashed names just like
/// normal/metal maps, so name-based filtering would hide the wrong ones.
#[tauri::command]
pub async fn list_vpk_textures(
    helper_path: String,
    vpk_path: String,
) -> Result<Vec<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let entries = crate::vpk::list(&helper_path, &vpk_path, None)?;
        let mut out: Vec<String> = entries
            .into_iter()
            .map(|e| e.replace('\\', "/"))
            .filter(|e| e.ends_with(".vtex_c") && !e.starts_with("panorama/"))
            .collect();
        out.sort();
        Ok(out)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// List the compiled models inside a mod vpk - feeds the "use a model from
/// another mod" picker (convert a downloaded mod's model to another slot,
/// e.g. a soul-container mod onto the urn).
#[tauri::command]
pub async fn list_vpk_models(
    helper_path: String,
    vpk_path: String,
) -> Result<Vec<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let entries = crate::vpk::list(&helper_path, &vpk_path, None)?;
        let mut out: Vec<String> = entries
            .into_iter()
            .map(|e| e.replace('\\', "/"))
            .filter(|e| e.ends_with(".vmdl_c"))
            .collect();
        out.sort();
        Ok(out)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[derive(serde::Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct DecodedTexture {
    pub png: String,
    pub width: u32,
    pub height: u32,
}

#[derive(serde::Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct PackOverlap {
    pub other: String,
    pub count: u64,
}

#[derive(serde::Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct PackScan {
    /// Content kinds carried (sound/model/vfx/ui/texture/config/other).
    pub kinds: Vec<String>,
    /// Local file/dir modified time (unix secs) - the update-check baseline.
    pub mtime: u64,
    /// Same-file overlaps with OTHER bundled packs. Only files the combiner
    /// stages count: soundevents trees merge (never clobber) so they're
    /// excluded - anything listed here is a real last-pack-wins clobber.
    pub overlaps: Vec<PackOverlap>,
    /// True for a LIVE folder import (a user-managed dir, not an app cache):
    /// re-read on every compile, so edits inside it land in the next build.
    pub live: bool,
}

/// Scan bundled mod packs: classify content, record mtimes, and detect
/// file-level overlaps between packs (the silent clobber class where two
/// packs ship the same file and the later-staged one wins). Feeds the Mod
/// combiner gallery; results are cached frontend-side per session.
#[tauri::command]
pub async fn pack_scan(
    helper_path: String,
    paths: Vec<String>,
) -> Result<std::collections::HashMap<String, PackScan>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        use std::collections::{HashMap, HashSet};
        // First pass: per pack, top-level trees (for kinds) + the file set
        // the combiner would actually stage (for overlap detection).
        let mut tops_all: Vec<HashSet<String>> = Vec::new();
        let mut stage_files: Vec<HashSet<String>> = Vec::new();
        let mut mtimes: Vec<u64> = Vec::new();
        for p in &paths {
            let mut tops: HashSet<String> = HashSet::new();
            let mut set: HashSet<String> = HashSet::new();
            if let Ok(files) = crate::vpk::list(&helper_path, p, None) {
                for f in files {
                    let lower = f.to_ascii_lowercase();
                    let Some(i) = lower.find('/') else { continue };
                    let top = lower[..i].to_string();
                    // Match what the combiner actually stages: soundevents
                    // merge (never clobber), and housekeeping trees a live
                    // folder can carry (.git, __MACOSX) are never staged.
                    if !top.contains("soundevents") && !top.starts_with('.') && !top.starts_with("__")
                    {
                        set.insert(lower);
                    }
                    tops.insert(top);
                }
            }
            tops_all.push(tops);
            stage_files.push(set);
            mtimes.push(
                std::fs::metadata(p)
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_secs())
                    .unwrap_or(0),
            );
        }
        let mut out: HashMap<String, PackScan> = HashMap::new();
        for (i, p) in paths.iter().enumerate() {
            let has = |t: &str| tops_all[i].contains(t);
            let mut kinds: Vec<String> = Vec::new();
            if has("sounds") || has("soundevents") {
                kinds.push("sound".into());
            }
            if has("models") {
                kinds.push("model".into());
            }
            if has("particles") {
                kinds.push("vfx".into());
            }
            if has("panorama") {
                kinds.push("ui".into());
            }
            if has("materials") {
                kinds.push("texture".into());
            }
            if has("scripts") {
                kinds.push("config".into());
            }
            if kinds.is_empty() {
                kinds.push("other".into());
            }
            let mut overlaps: Vec<PackOverlap> = Vec::new();
            for (j, q) in paths.iter().enumerate() {
                if i == j || stage_files[i].is_empty() || stage_files[j].is_empty() {
                    continue;
                }
                let count = stage_files[i].intersection(&stage_files[j]).count() as u64;
                if count > 0 {
                    overlaps.push(PackOverlap { other: q.clone(), count });
                }
            }
            overlaps.sort_by(|a, b| b.count.cmp(&a.count));
            let pp = std::path::Path::new(p);
            let live = pp.is_dir() && !pp.join(".eim_cache_v").exists();
            out.insert(p.clone(), PackScan { kinds, mtime: mtimes[i], overlaps, live });
        }
        Ok(out)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Open a particle in Source 2 Viewer with its whole child tree staged next to
/// it (compiled files, game-relative layout) so the viewer can resolve and
/// render the children instead of just the one system.
#[tauri::command]
pub async fn open_in_s2v(
    app: tauri::AppHandle,
    viewer_path: String,
    helper_path: String,
    pak_path: String,
    particle_path: String,
) -> Result<String, String> {
    use tauri::Manager;
    let base = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("viewer_tree");
    tauri::async_runtime::spawn_blocking(move || {
        open_in_s2v_blocking(base, viewer_path, helper_path, pak_path, particle_path)
    })
    .await
    .map_err(|e| e.to_string())?
}

fn open_in_s2v_blocking(
    tree: std::path::PathBuf,
    viewer_path: String,
    helper_path: String,
    pak_path: String,
    particle_path: String,
) -> Result<String, String> {
    use std::collections::HashSet;
    if viewer_path.trim().is_empty() {
        return Err("Source2Viewer path not set (Setup)".into());
    }
    let mut viewer = std::path::PathBuf::from(viewer_path.trim());
    if viewer.is_dir() {
        let candidate = viewer.join("Source2Viewer.exe");
        if candidate.is_file() {
            viewer = candidate;
        } else {
            return Err(format!("Source2Viewer.exe not found in {}", viewer.display()));
        }
    }
    if !viewer.is_file() {
        return Err(format!("Source2Viewer.exe not found at {}", viewer.display()));
    }
    let mut staged: HashSet<String> = HashSet::new();
    let mut queue: Vec<(String, u32)> = vec![(particle_path.clone(), 0)];
    while let Some((rel, depth)) = queue.pop() {
        if staged.contains(&rel) || staged.len() >= 60 {
            continue;
        }
        let rel_c = format!("{rel}_c");
        let dest = tree.join(rel_c.replace('/', std::path::MAIN_SEPARATOR_STR));
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        if let Err(e) = crate::vpk::extract(&helper_path, &pak_path, &rel_c, &dest.to_string_lossy()) {
            if rel == particle_path {
                return Err(e);
            }
            eprintln!("open_in_s2v: skipping child {rel}: {e}");
            continue;
        }
        staged.insert(rel.clone());
        // Children come from the decompiled text (the compiled binary isn't
        // reliably greppable) - best effort, a failed decompile just means
        // that branch ships without its children.
        if depth < 4 {
            let tmp = std::env::temp_dir().join(format!(
                "eim_s2v_{}.vpcf",
                rel.replace(['/', '\\'], "_")
            ));
            if crate::vpk::decompile_from_vpk(&helper_path, &pak_path, &rel_c, &tmp.to_string_lossy())
                .is_ok()
            {
                if let Ok(text) = std::fs::read_to_string(&tmp) {
                    for child in particle_child_refs(&text) {
                        if !staged.contains(&child) {
                            queue.push((child, depth + 1));
                        }
                    }
                }
                let _ = std::fs::remove_file(&tmp);
            }
        }
    }
    let n = staged.len();
    let target = tree.join(format!("{particle_path}_c").replace('/', std::path::MAIN_SEPARATOR_STR));
    std::process::Command::new(&viewer)
        .arg(&target)
        .spawn()
        .map_err(|e| format!("launching viewer: {e}"))?;
    Ok(format!("opened in Source 2 Viewer ({n} file(s) staged so children resolve)"))
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PosterSheet {
    /// Absolute path of the decoded sheet color texture (PNG) for display.
    pub color_png: String,
    pub width: u32,
    pub height: u32,
}

/// Read a PNG's pixel dimensions from its IHDR chunk.
pub(crate) fn png_dimensions(path: &std::path::Path) -> Result<(u32, u32), String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    if bytes.len() < 24 || &bytes[..8] != b"\x89PNG\r\n\x1a\n" {
        return Err("not a png".into());
    }
    let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    Ok((w, h))
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PackIcon {
    /// The pack-internal `.vtex_c` path (the override target).
    pub target_vtexc: String,
    /// Decoded PNG in the app-data cache (usable as an IconMod source).
    pub png_path: String,
    pub width: u32,
    pub height: u32,
}

/// Decode every panorama image (item icons etc.) a mod pack ships, so an
/// import can adopt them as editable Icon Mods instead of leaving them
/// invisible inside the pack.
#[tauri::command]
pub fn pack_icons(
    app: tauri::AppHandle,
    helper_path: String,
    source: String,
) -> Result<Vec<PackIcon>, String> {
    use tauri::Manager;
    let targets: Vec<String> = crate::vpk::list(&helper_path, &source, Some("panorama/images/"))?
        .into_iter()
        .filter(|e| e.ends_with(".vtex_c"))
        .collect();
    if targets.is_empty() {
        return Ok(vec![]);
    }
    let mut hash: u32 = 2166136261;
    for b in source.bytes() {
        hash = (hash ^ u32::from(b)).wrapping_mul(16777619);
    }
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("pack_icons")
        .join(format!("{hash:08x}"));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;

    let mut out = Vec::new();
    let src_is_dir = std::path::Path::new(&source).is_dir();
    for target in targets {
        let stem = target
            .rsplit('/')
            .next()
            .unwrap_or(&target)
            .trim_end_matches(".vtex_c");
        let png = dir.join(format!("{stem}.png"));
        if !png.exists() {
            let r = if src_is_dir {
                let loose = std::path::Path::new(&source).join(&target);
                crate::vpk::texture_file(&helper_path, &loose.to_string_lossy(), &png.to_string_lossy())
            } else {
                crate::vpk::texture_batch(&helper_path, &source, &dir.to_string_lossy(), &[target.clone()])
                    .map(|_| String::new())
            };
            if r.is_err() || !png.exists() {
                continue; // not a decodable 2D texture — skip it
            }
        }
        let Ok((width, height)) = png_dimensions(&png) else { continue };
        out.push(PackIcon {
            target_vtexc: target,
            png_path: png.to_string_lossy().to_string(),
            width,
            height,
        });
    }
    Ok(out)
}

/// Helper-free vpk index sniff: the directory tree (plain strings) lives at
/// the head of a `_dir.vpk` — 4MB covers any addon's index without reading
/// multi-GB paks into memory. NOTE the tree stores extension, directory, and
/// file stem as SEPARATE strings ("vjs_c" … "panorama/scripts" …
/// "digi_master"), so needles must be bare stems or directory paths — a
/// joined "digi_master.vjs" never appears contiguously.
fn vpk_head(path: &std::path::Path) -> Option<Vec<u8>> {
    use std::io::Read;
    let f = std::fs::File::open(path).ok()?;
    let mut head = Vec::with_capacity(4 << 20);
    f.take(4 << 20).read_to_end(&mut head).ok()?;
    Some(head)
}

fn head_contains(head: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && head.windows(needle.len()).any(|w| w == needle)
}

fn addon_dir_vpks(addons_dir: &str) -> Vec<std::path::PathBuf> {
    let Ok(entries) = std::fs::read_dir(addons_dir) else {
        return vec![];
    };
    entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .map(|s| s.to_string_lossy().to_lowercase().ends_with("_dir.vpk"))
                .unwrap_or(false)
        })
        .collect()
}

/// True when any installed addon pak ships the MoonahMasterUI jumpscare
/// engine (signature: a compiled engine script; the legacy DigiMaster stem
/// still counts so old paks keep the tab visible). Gates the Jumpscares tab.
/// Async is load-bearing: this reads the head of every installed pak (tens
/// of MB of disk) — a sync command would do that on the UI thread.
#[tauri::command]
pub async fn digimod_detected(addons_dir: String) -> bool {
    tauri::async_runtime::spawn_blocking(move || {
        addon_dir_vpks(&addons_dir).iter().any(|p| {
            vpk_head(p)
                .map(|h| head_contains(&h, b"moonah_master") || head_contains(&h, b"digi_master"))
                .unwrap_or(false)
        })
    })
    .await
    .unwrap_or(false)
}

/// An installed addon pak that overrides the base HUD layout (a panorama UI
/// mod). `has_digi` marks paks that ARE the MoonahMasterUI engine (current
/// or legacy DigiMaster) — the Jumpscares tab replaces those rather than
/// merging them.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UiModVpk {
    pub path: String,
    pub file_name: String,
    pub has_digi: bool,
}

/// Scan the addons dir for base_hud-overriding paks — merge candidates for
/// the Jumpscares tab (two HUD mods can't coexist; merging ships both in one).
/// Async for the same reason as `digimod_detected`.
#[tauri::command]
pub async fn list_ui_mods(addons_dir: String) -> Vec<UiModVpk> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut out = Vec::new();
        for path in addon_dir_vpks(&addons_dir) {
            let Some(head) = vpk_head(&path) else { continue };
            if !(head_contains(&head, b"panorama/layout") && head_contains(&head, b"base_hud")) {
                continue;
            }
            out.push(UiModVpk {
                path: path.to_string_lossy().to_string(),
                file_name: path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default(),
                has_digi: head_contains(&head, b"moonah_master") || head_contains(&head, b"digi_master"),
            });
        }
        out
    })
    .await
    .unwrap_or_default()
}

/// Adopt an existing MoonahMasterUI (or legacy DigiMaster) pak: parse its
/// CONFIG + LIBRARY, pull every
/// webm/image/sound out into app-data `digimod_media/`, and return an
/// editable config for the Jumpscares tab. Async — extraction + decode of a
/// dozen media files takes seconds.
#[tauri::command]
pub async fn import_digimod(
    app: tauri::AppHandle,
    helper_path: String,
    vpk: String,
) -> Result<crate::digimod::DigimodImport, String> {
    use tauri::Manager;
    let dest = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("digimod_media");
    tauri::async_runtime::spawn_blocking(move || {
        crate::digimod::import_from_vpk(&helper_path, &vpk, &dest)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// First-frame thumbnail for a local video, cached on disk (app-data
/// `digimod_media/.thumbs/<identity>.jpg`). The webview never decodes video
/// just to draw a card — ffmpeg renders one small jpeg per file identity,
/// once ever; later sessions hit the disk cache.
#[tauri::command]
pub async fn media_thumb(
    app: tauri::AppHandle,
    ffmpeg_path: Option<String>,
    media_path: String,
) -> Result<String, String> {
    use tauri::Manager;
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("digimod_media")
        .join(".thumbs");
    tauri::async_runtime::spawn_blocking(move || {
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let meta = std::fs::metadata(&media_path).map_err(|e| e.to_string())?;
        let mtime = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let key = crate::compile::fingerprint(&format!("{media_path}|{}|{mtime}", meta.len()));
        let out = dir.join(format!("{key}.jpg"));
        if out.exists() {
            return Ok(out.to_string_lossy().into_owned());
        }
        let exe = ffmpeg_path.as_deref().filter(|s| !s.is_empty()).unwrap_or("ffmpeg");
        let grab = |seek: &str| {
            crate::procutil::quiet(exe)
                .args(["-y", "-ss", seek, "-i", &media_path, "-frames:v", "1", "-vf", "scale=320:-2"])
                .arg(&out)
                .output()
        };
        // Frame 0 is often black — grab a beat in; clips shorter than that
        // produce no frame, so fall back to the very start.
        let ok = match grab("0.4") {
            Ok(o) if o.status.success() && out.exists() => true,
            _ => matches!(grab("0"), Ok(o) if o.status.success()) && out.exists(),
        };
        if !ok {
            return Err("ffmpeg could not extract a frame".into());
        }
        Ok(out.to_string_lossy().into_owned())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Pull the audio track out of a video into an mp3 under app-data
/// `digimod_media/` — used to auto-pair a jumpscare video with its own
/// sound (the webm conversion strips audio; panorama plays it via a
/// soundevent instead). Ok(None) when the video has no usable audio.
/// Output is keyed by file identity, so re-adding the same video reuses it.
#[tauri::command]
pub async fn extract_video_audio(
    app: tauri::AppHandle,
    ffmpeg_path: Option<String>,
    media_path: String,
) -> Result<Option<String>, String> {
    use tauri::Manager;
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("digimod_media");
    tauri::async_runtime::spawn_blocking(move || {
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let meta = std::fs::metadata(&media_path).map_err(|e| e.to_string())?;
        let mtime = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let key = crate::compile::fingerprint(&format!("{media_path}|{}|{mtime}", meta.len()));
        let stem = std::path::Path::new(&media_path)
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "video".into());
        let out = dir.join(format!("{stem}_{}.mp3", &key[..8]));
        if out.exists() {
            return Ok(Some(out.to_string_lossy().into_owned()));
        }
        let exe = ffmpeg_path.as_deref().filter(|s| !s.is_empty()).unwrap_or("ffmpeg");
        let result = crate::procutil::quiet(exe)
            .args(["-y", "-i", &media_path, "-vn", "-acodec", "libmp3lame", "-q:a", "4"])
            .arg(&out)
            .output()
            .map_err(|e| e.to_string())?;
        // Silent/no-audio videos either fail outright or write a header-only
        // file — both mean "no sound to pair".
        let ok = result.status.success()
            && out.metadata().map(|m| m.len() > 1024).unwrap_or(false);
        if !ok {
            let _ = std::fs::remove_file(&out);
            return Ok(None);
        }
        Ok(Some(out.to_string_lossy().into_owned()))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// List the game's panorama layout/style files — the UI Master tab's browse
/// tree. Scripts (`.vjs_c`) are excluded for now: VRF can't decompile them
/// to clean source, so they aren't editable yet.
#[tauri::command]
pub async fn list_ui_files(helper_path: String, pak_path: String) -> Result<Vec<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut out = crate::vpk::list(&helper_path, &pak_path, Some("panorama/"))?;
        out.retain(|p| p.ends_with(".vcss_c") || p.ends_with(".vxml_c"));
        out.sort();
        Ok(out)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Decompile one panorama layout/style from the pak to editable source text
/// (UI Master's "open file"). VRF reconstructs clean XML/CSS — proven by the
/// base_hud merge pipeline.
#[tauri::command]
pub async fn read_ui_file(
    helper_path: String,
    pak_path: String,
    internal_path: String,
) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let tmp = std::env::temp_dir().join(format!(
            "eim_ui_{}.txt",
            crate::compile::fingerprint(&internal_path)
        ));
        crate::vpk::decompile_from_vpk(&helper_path, &pak_path, &internal_path, &tmp.to_string_lossy())?;
        let text = std::fs::read_to_string(&tmp).map_err(|e| e.to_string())?;
        let _ = std::fs::remove_file(&tmp);
        Ok(text)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// UI Master phase-2 spike: compile the current UI edits and copy them LOOSE
/// into our own `game/citadel/eim_dev/` dir, mounted as a TOP-priority
/// search path in gameinfo.gi (above addons and pak01) — so a running/
/// next-boot game reads our files instead of the pak's. No vpk build, no
/// install: the fastest possible iteration loop. A manifest records every
/// pushed file so `clear_pushed_ui` can cleanly undo the whole experiment.
/// (Same search-path trick other launchers use — but in OUR dir, not theirs.)
#[tauri::command]
pub async fn push_ui_files(
    config: CompileConfig,
    citadel_dir: String,
) -> Result<Vec<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        if config.ui_overrides.is_empty() {
            return Err("no edited UI files to push".to_string());
        }
        let mut report = compile::CompileReport::new();
        // The UI push is ALL panorama files - the compile-only tools bundle
        // needs core's panorama_config.txt staged first (see
        // ensure_panorama_config; the Jumpscares support case).
        if let Some(note) = compile::ensure_panorama_config(&config) {
            report.ok_step("panorama config", note);
        }
        let (rels, _dirty) = compile::compile_ui_overrides(
            &config,
            std::path::Path::new(&config.content_root),
            std::path::Path::new(&config.compiled_root),
            &mut report,
        )
        .map_err(|_| "UI compile failed".to_string())?;
        if !report.ok {
            let why = report
                .steps
                .iter()
                .filter(|s| !s.ok)
                .map(|s| format!("{}: {}", s.name, s.detail))
                .collect::<Vec<_>>()
                .join(" | ");
            return Err(why);
        }
        let citadel = std::path::Path::new(&citadel_dir);
        crate::install::ensure_citadel_searchpath(citadel, "eim_dev")?;
        let dev_dir = citadel.join("eim_dev");
        let manifest_path = dev_dir.join(".eim_pushed.json");
        // Union with anything pushed earlier so removal cleans everything.
        let mut pushed: Vec<String> = std::fs::read_to_string(&manifest_path)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        for rel in &rels {
            let src = std::path::Path::new(&config.compiled_root).join(rel);
            let dest = dev_dir.join(rel);
            if let Some(parent) = dest.parent() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            std::fs::copy(&src, &dest).map_err(|e| format!("push {rel}: {e}"))?;
            if !pushed.contains(rel) {
                pushed.push(rel.clone());
            }
        }
        std::fs::write(&manifest_path, serde_json::to_string_pretty(&pushed).unwrap_or_default())
            .map_err(|e| e.to_string())?;
        Ok(rels)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Remove every UI file `push_ui_files` placed in eim_dev (manifest-driven;
/// nothing else in there is touched). The search-path entry stays — an empty
/// dir is inert. Returns how many files were removed.
#[tauri::command]
pub async fn clear_pushed_ui(citadel_dir: String) -> Result<u32, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let dev_dir = std::path::Path::new(&citadel_dir).join("eim_dev");
        let manifest_path = dev_dir.join(".eim_pushed.json");
        let pushed: Vec<String> = std::fs::read_to_string(&manifest_path)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        let mut removed = 0u32;
        for rel in &pushed {
            let p = dev_dir.join(rel);
            if std::fs::remove_file(&p).is_ok() {
                removed += 1;
            }
            // Prune now-empty dirs up to eim_dev itself (best-effort).
            let mut dir = p.parent().map(|d| d.to_path_buf());
            while let Some(d) = dir {
                if d == dev_dir || std::fs::remove_dir(&d).is_err() {
                    break;
                }
                dir = d.parent().map(|x| x.to_path_buf());
            }
        }
        let _ = std::fs::remove_file(&manifest_path);
        Ok(removed)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// A cheap identity stamp for a file (`len|mtime_secs`), or "" when it can't
/// be read. Powers "the game updated" detection: the compile bar compares
/// pak01_dir.vpk's stamp against the one saved at the last patch-fix and
/// only surfaces "Fix for new patch" when they differ.
#[tauri::command]
pub fn file_stamp(path: String) -> String {
    stamp_of(&path)
}

/// `len|mtime_secs` identity of a file, "" when it can't be read. Shared by
/// the `file_stamp` command and `game_data_refresh_needed`.
pub(crate) fn stamp_of(path: &str) -> String {
    match std::fs::metadata(path) {
        Ok(m) => {
            let secs = m
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
                .unwrap_or(0);
            format!("{}|{}", m.len(), secs)
        }
        Err(_) => String::new(),
    }
}

static GAME_DATA_STAMP_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// One-shot cache invalidation when the GAME updated underneath us.
///
/// Every hero / item read is served from app-data caches (hero + ability
/// vdata, per-hero detail / voicelines / sounds / material lists, item roster
/// + details, decoded stock-sound previews) that only rebuilt on an explicit
/// `refresh`, which no UI path ever sent. After a Deadlock patch the Heroes
/// and Items tabs kept showing the OLD game (2026-09-29: six new heroes
/// missing, two removed ones still listed, renamed ability events dead).
/// This compares `pak01_dir.vpk`'s identity (the same `len|mtime` stamp the
/// compile bar's "Fix for new patch" watches) with the one recorded at the
/// last wipe and, when it differs, drops every game-derived cache ONCE so the
/// next reads rebuild from the live pak. Returns true when the caller's own
/// read must bypass its cache (the wipe just happened). Serialized because
/// the boot-time preload fires dozens of these at once.
pub(crate) fn game_data_refresh_needed(app: &tauri::AppHandle, pak_path: &str) -> bool {
    use tauri::Manager;
    let stamp = stamp_of(pak_path);
    if stamp.is_empty() {
        return false; // no pak to compare against - never wipe blindly
    }
    let Ok(data) = app.path().app_data_dir() else {
        return false;
    };
    let stamp_file = data.join("game_pak.stamp");
    let _guard = GAME_DATA_STAMP_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if std::fs::read_to_string(&stamp_file)
        .map(|s| s.trim() == stamp)
        .unwrap_or(false)
    {
        return false;
    }
    wipe_game_data_caches(&data);
    let _ = std::fs::create_dir_all(&data);
    let _ = std::fs::write(&stamp_file, &stamp);
    true
}

/// The app-data files derived from the game pak (see
/// `game_data_refresh_needed`). User content is never touched: portrait PNGs
/// stay too (the roster refresh re-decodes them in one pass anyway).
fn wipe_game_data_caches(data: &std::path::Path) {
    fn rm_matching(dir: &std::path::Path, pred: impl Fn(&str) -> bool) {
        if let Ok(rd) = std::fs::read_dir(dir) {
            for e in rd.flatten() {
                let n = e.file_name().to_string_lossy().to_string();
                if pred(&n) {
                    let _ = std::fs::remove_file(e.path());
                }
            }
        }
    }
    // Heroes: vdata + every per-hero derivative.
    let hp = data.join("hero_portraits");
    for f in ["heroes.vdata", "abilities.vdata", "hero_sound_files.txt", "event_index.json"] {
        let _ = std::fs::remove_file(hp.join(f));
    }
    for d in ["heroevents", "hero_images", "ability_icons"] {
        let _ = std::fs::remove_dir_all(hp.join(d));
    }
    rm_matching(&hp, |n| {
        n.ends_with(".json")
            && (n.starts_with("detail_")
                || n.starts_with("vo_")
                || n.starts_with("herosnd_")
                || n.starts_with("roster"))
    });
    // Hero texture material lists (the extracted vanilla materials next to
    // them are re-pulled by the list rebuild / every compile).
    rm_matching(&data.join("hero_textures"), |n| n.starts_with("mats_") && n.ends_with(".json"));
    // Items: roster, per-item details, the mods event index, decoded icons.
    let items = data.join("items");
    for f in ["roster_v2.json", "mods_event_index.json"] {
        let _ = std::fs::remove_file(items.join(f));
    }
    for d in ["modevents", "icons"] {
        let _ = std::fs::remove_dir_all(items.join(d));
    }
    rm_matching(&items, |n| n.starts_with("detail_"));
    // Decoded stock-sound previews (keyed by pak path + internal ref, so a
    // patched file under the same name would keep playing the old audio).
    rm_matching(&data.join("decoded"), |n| n.starts_with("stock_"));
}

/// Which of `names` (case-insensitive exe names) are currently running.
/// Powers the compile bar's "Deadlock / Source 2 Viewer is open" warning —
/// both hold locks on the pak/addons that make compiles and installs fail
/// in confusing ways.
#[tauri::command]
pub fn running_processes(names: Vec<String>) -> Vec<String> {
    let out = match crate::procutil::quiet("tasklist").args(["/FO", "CSV", "/NH"]).output() {
        Ok(o) => o,
        Err(_) => return vec![],
    };
    let text = String::from_utf8_lossy(&out.stdout).to_lowercase();
    names
        .into_iter()
        .filter(|n| text.contains(&format!("\"{}\"", n.to_lowercase())))
        .collect()
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppUpdate {
    pub current: String,
    pub latest: String,
    pub url: String,
    /// Direct download URL of the release's NSIS installer asset, when one is
    /// attached — enables one-click "Install now" (else fall back to `url`).
    pub setup_asset: Option<String>,
    /// The asset's SHA-256 as reported by the GitHub API (`digest`), when
    /// present. Checked after download so a tampered/partial installer never
    /// gets launched.
    pub setup_sha256: Option<String>,
}

/// Check GitHub for a newer release. Returns None when up to date (or the
/// check fails — never nag on network errors). Async is load-bearing: the
/// curl can block up to 10s and must never sit on the UI thread at launch.
#[tauri::command]
pub async fn check_app_update() -> Option<AppUpdate> {
    tauri::async_runtime::spawn_blocking(|| {
        let current = env!("CARGO_PKG_VERSION").to_string();
        let out = crate::procutil::quiet(r"C:\Windows\System32\curl.exe")
            .args([
                "-s",
                "-m",
                "10",
                "-H",
                "User-Agent: MoonahsModMaker",
                "https://api.github.com/repos/Moonahuwu/MoonahsModMaker/releases/latest",
            ])
            .output()
            .ok()?;
        let body: serde_json::Value = serde_json::from_slice(&out.stdout).ok()?;
        let tag = body.get("tag_name")?.as_str()?;
        let latest = tag.trim_start_matches('v').to_string();
        // Tool releases (tools-v2 etc.) aren't app versions — require digits+dots.
        if latest.is_empty() || !latest.chars().all(|c| c.is_ascii_digit() || c == '.') {
            return None;
        }
        if latest == current {
            return None;
        }
        let url = body
            .get("html_url")
            .and_then(|u| u.as_str())
            .unwrap_or("https://github.com/Moonahuwu/MoonahsModMaker/releases")
            .to_string();
        // Prefer the NSIS setup exe among the release assets (one-click path).
        let setup = body
            .get("assets")
            .and_then(|a| a.as_array())
            .and_then(|assets| {
                assets.iter().find_map(|a| {
                    let name = a.get("name")?.as_str()?.to_lowercase();
                    if name.ends_with(".exe") && name.contains("setup") {
                        let url = a.get("browser_download_url")?.as_str()?.to_string();
                        // GitHub reports "sha256:<hex>"; older releases have no
                        // digest at all, hence the Option.
                        let digest = a
                            .get("digest")
                            .and_then(|d| d.as_str())
                            .and_then(|d| d.strip_prefix("sha256:"))
                            .map(|h| h.to_lowercase());
                        Some((url, digest))
                    } else {
                        None
                    }
                })
            });
        let (setup_asset, setup_sha256) = match setup {
            Some((u, d)) => (Some(u), d),
            None => (None, None),
        };
        Some(AppUpdate { current, latest, url, setup_asset, setup_sha256 })
    })
    .await
    .ok()
    .flatten()
}

/// One-click update: download the release's installer to temp, launch it,
/// and exit the app (NSIS can't replace a running exe). The installer takes
/// it from there.
#[tauri::command]
pub async fn install_app_update(
    app: tauri::AppHandle,
    setup_url: String,
    setup_sha256: Option<String>,
) -> Result<(), String> {
    // This ends in "run an exe", so the URL gets pinned to our own releases
    // rather than trusted because the frontend handed it over.
    crate::neturl::check_https_url(&setup_url, crate::neturl::GH_HOSTS)?;
    let dest = std::env::temp_dir().join("moonahs_mod_maker_update_setup.exe");
    let dest2 = dest.clone();
    tauri::async_runtime::spawn_blocking(move || -> Result<(), String> {
        // Never launch a stale download if this one fails halfway.
        let _ = std::fs::remove_file(&dest2);
        let out = crate::procutil::quiet(r"C:\Windows\System32\curl.exe")
            .args(["-sL", "--fail", "-m", "300", "-H", "User-Agent: MoonahsModMaker", "-o"])
            .arg(&dest2)
            .arg("--")
            .arg(&setup_url)
            .output()
            .map_err(|e| e.to_string())?;
        if !out.status.success() || dest2.metadata().map(|m| m.len() < 1_000_000).unwrap_or(true) {
            let _ = std::fs::remove_file(&dest2);
            return Err("download failed (or the file looks too small to be the installer)".into());
        }
        // Size is not integrity: verify the release digest when GitHub gave us
        // one, and refuse to run the installer if it doesn't line up.
        if let Some(expected) = setup_sha256.as_deref() {
            let expected = expected.trim().to_lowercase();
            if expected.len() == 64 && expected.chars().all(|c| c.is_ascii_hexdigit()) {
                match crate::neturl::file_sha256(&dest2) {
                    Some(actual) if actual == expected => {}
                    Some(_) => {
                        let _ = std::fs::remove_file(&dest2);
                        return Err(
                            "the downloaded installer doesn't match the checksum published with the release - not running it".into(),
                        );
                    }
                    None => {
                        let _ = std::fs::remove_file(&dest2);
                        return Err("couldn't checksum the downloaded installer - not running it".into());
                    }
                }
            }
        }
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())??;
    std::process::Command::new(&dest)
        .spawn()
        .map_err(|e| format!("launching installer: {e}"))?;
    app.exit(0);
    Ok(())
}

#[derive(serde::Serialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct GbCredit {
    pub name: String,
    /// Their contribution ("Objective damage + base"); may be empty.
    pub role: String,
    /// GameBanana profile or external URL; may be empty.
    pub url: String,
}

/// A GameBanana mod page's attribution info, fetched for a bundled mod so a
/// released combined pack can credit everyone (Mod Combiner tab).
#[derive(serde::Serialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct GbModInfo {
    pub mod_id: u64,
    pub page_url: String,
    pub name: String,
    pub author: String,
    pub author_url: String,
    pub credits: Vec<GbCredit>,
    /// True when the local vpk's MD5 matches one of the page's release files.
    /// Best effort: most downloads are zips around the vpk, so a non-match
    /// proves nothing and stays a quiet false.
    pub md5_verified: bool,
}

/// Fetch a GameBanana mod page's name/author/credits via the site's own JSON
/// API (apiv11, same one Deadlock Mod Manager uses). `vpk_path`, when given,
/// is hashed and checked against the page's release-file MD5s.
#[tauri::command]
pub async fn gamebanana_mod_info(
    page_url: String,
    vpk_path: Option<String>,
) -> Result<GbModInfo, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let (model, id) = parse_gamebanana_ref(&page_url).ok_or(
            "that doesn't look like a GameBanana link (expected gamebanana.com/mods/<number> or /sounds/<number>)",
        )?;
        gb_mod_info_blocking(&model, id, vpk_path.as_deref())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// GET a GameBanana apiv11 URL and parse the JSON.
fn gb_fetch_json(url: &str) -> Result<serde_json::Value, String> {
    let out = crate::procutil::quiet(r"C:\Windows\System32\curl.exe")
        .args(["-s", "-m", "15", "-H", "User-Agent: MoonahsModMaker", url])
        .output()
        .map_err(|e| format!("launching curl: {e}"))?;
    serde_json::from_slice(&out.stdout)
        .map_err(|_| "GameBanana didn't answer (no internet, or the API changed)".to_string())
}

fn gb_str(v: &serde_json::Value, k: &str) -> String {
    v.get(k).and_then(|x| x.as_str()).unwrap_or_default().to_string()
}

/// `model` is a GameBanana submission type: "Mod" or "Sound" (Deadlock's sound
/// mods are their own model on the site, ~as many as all Mods combined).
fn gb_mod_info_blocking(model: &str, mod_id: u64, vpk_path: Option<&str>) -> Result<GbModInfo, String> {
    let body = gb_fetch_json(&format!(
        "https://gamebanana.com/apiv11/{model}/{mod_id}/ProfilePage"
    ))?;
    let name = gb_str(&body, "_sName");
    if name.is_empty() {
        return Err("GameBanana didn't return mod data (bad link, hidden page, or no internet)".into());
    }
    let submitter = body.get("_aSubmitter").cloned().unwrap_or_default();
    // _aCredits comes grouped: [{_sGroupName, _aAuthors: [{_sName, _sRole,
    // _sProfileUrl (members) | _sUrl (external)}]}]. Handle a flat author
    // entry too in case the API serves ungrouped shapes.
    let mut credits: Vec<GbCredit> = Vec::new();
    let mut push_author = |a: &serde_json::Value, group: &str| {
        let n = gb_str(a, "_sName");
        if n.is_empty() {
            return;
        }
        let role = match gb_str(a, "_sRole") {
            r if r.is_empty() => group.to_string(),
            r => r,
        };
        let url = match gb_str(a, "_sProfileUrl") {
            u if u.is_empty() => gb_str(a, "_sUrl"),
            u => u,
        };
        credits.push(GbCredit { name: n, role, url });
    };
    if let Some(groups) = body.get("_aCredits").and_then(|c| c.as_array()) {
        for g in groups {
            if let Some(authors) = g.get("_aAuthors").and_then(|a| a.as_array()) {
                let group = gb_str(g, "_sGroupName");
                for a in authors {
                    push_author(a, &group);
                }
            } else {
                push_author(g, "");
            }
        }
    }
    let md5_verified = vpk_path
        .filter(|p| !p.is_empty())
        .and_then(file_md5)
        .map(|local| {
            body.get("_aFiles")
                .and_then(|f| f.as_array())
                .is_some_and(|files| {
                    files
                        .iter()
                        .any(|f| gb_str(f, "_sMd5Checksum").eq_ignore_ascii_case(&local))
                })
        })
        .unwrap_or(false);
    Ok(GbModInfo {
        mod_id,
        page_url: format!(
            "https://gamebanana.com/{}/{mod_id}",
            if model == "Sound" { "sounds" } else { "mods" }
        ),
        name,
        author: gb_str(&submitter, "_sName"),
        author_url: gb_str(&submitter, "_sProfileUrl"),
        credits,
        md5_verified,
    })
}

/// Accepts a full GameBanana URL (`https://gamebanana.com/mods/623518` or
/// `/sounds/87058`, extra path or query tolerated) or a bare numeric id
/// (treated as a Mod). Returns the (model, id) pair.
fn parse_gamebanana_ref(input: &str) -> Option<(String, u64)> {
    let t = input.trim();
    if let Ok(n) = t.parse::<u64>() {
        return Some(("Mod".into(), n));
    }
    let (model, marker) = if t.contains("/sounds/") {
        ("Sound", "/sounds/")
    } else {
        ("Mod", "/mods/")
    };
    let rest = &t[t.find(marker)? + marker.len()..];
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse().ok().map(|n| (model.into(), n))
}

/// MD5 of a file via Windows' built-in certutil (no hash crate needed). The
/// hash is on the second output line; older Windows spaces the hex pairs.
fn file_md5(path: &str) -> Option<String> {
    let out = crate::procutil::quiet(r"C:\Windows\System32\certutil.exe")
        .args(["-hashfile", path, "MD5"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .nth(1)
        .map(|l| l.replace(' ', "").trim().to_lowercase())
        .filter(|h| h.len() == 32 && h.chars().all(|c| c.is_ascii_hexdigit()))
}

const GB_DEADLOCK_GAME_ID: u32 = 20948;

/// Minimal percent-encoding for a search string in a query param.
fn gb_urlencode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Category id out of a GameBanana category blob: the trailing digits of its
/// profile URL (`…/mods/cats/41492`) - the objects carry no `_idRow`.
fn gb_cat_id(cat: &serde_json::Value) -> u64 {
    let url = gb_str(cat, "_sProfileUrl");
    url.rsplit('/')
        .next()
        .and_then(|tail| tail.parse::<u64>().ok())
        .unwrap_or(0)
}

#[derive(serde::Serialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct GbSearchItem {
    pub mod_id: u64,
    /// The submission type this item belongs to ("Mod" | "Sound") - files and
    /// downloads must be fetched against the same model.
    pub model: String,
    pub name: String,
    pub author: String,
    pub category: String,
    /// Root-category id (0 = unknown) - lets a card's category chip jump to
    /// browsing that whole category.
    pub category_id: u64,
    /// The direct subcategory, when the root has one - for Mod submissions
    /// this is usually the HERO the mod belongs to ("Skins · Drifter").
    pub sub_category: String,
    pub sub_category_id: u64,
    pub page_url: String,
    /// 220px preview image on GameBanana's CDN; "" when the mod has none.
    pub thumb_url: String,
    pub likes: u64,
    pub views: u64,
    /// The page carries content ratings (nudity etc.) - hidden by default.
    pub nsfw: bool,
    /// Sound submissions host a preview MP3 on GameBanana's CDN (CORS-open) -
    /// streamed for the in-card listen-before-you-install player. "" = none.
    pub audio_url: String,
}

#[derive(serde::Serialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct GbSearchPage {
    pub items: Vec<GbSearchItem>,
    /// False while more pages exist (drives "Load more").
    pub is_complete: bool,
}

/// Browse Deadlock mods on GameBanana: the game's submission feed when the
/// query is empty, the site search scoped to Deadlock otherwise. `sort`
/// ("downloads" | "likes" | "new") reorders the BROWSE feed via {model}/Index;
/// query searches are always relevance-ranked by the site. `model` picks the
/// submission type: "Mod" (default) or "Sound" (sound mods only). `category`
/// (a GameBanana category id) browses just that category - hero skin
/// categories and the Sound sections (In-Game Music, Abilities…) both work;
/// it applies to browse mode only (the site search can't filter by category).
#[tauri::command]
pub async fn gamebanana_search(
    query: String,
    page: u32,
    sort: Option<String>,
    model: Option<String>,
    category: Option<u64>,
) -> Result<GbSearchPage, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let q = query.trim().to_string();
        let page = page.max(1);
        let model = match model.as_deref() {
            Some("Sound") => "Sound",
            _ => "Mod",
        };
        let index_sort = match sort.as_deref() {
            Some("downloads") => Some("Generic_MostDownloaded"),
            Some("likes") => Some("Generic_MostLiked"),
            Some("new") => Some("Generic_Newest"),
            _ => None,
        };
        let url = if q.is_empty() && category.is_some() {
            // Category browse: the Index endpoint filters by category id and
            // still honors the sort chips (default order = newest first).
            let cat = category.unwrap_or(0);
            let s = index_sort.unwrap_or("Generic_Newest");
            format!(
                "https://gamebanana.com/apiv11/{model}/Index?_nPerpage=15&_aFilters%5BGeneric_Game%5D={GB_DEADLOCK_GAME_ID}&_aFilters%5BGeneric_Category%5D={cat}&_sSort={s}&_nPage={page}"
            )
        } else if !q.is_empty() {
            // The search endpoint's own orders: best_match, popularity, date.
            // No downloads order exists, so "downloads" rides popularity (the
            // closest ranking the site offers while searching).
            let order = match sort.as_deref() {
                Some("downloads") | Some("likes") => "popularity",
                Some("new") => "date",
                _ => "best_match",
            };
            format!(
                "https://gamebanana.com/apiv11/Util/Search/Results?_sModelName={model}&_sOrder={order}&_idGameRow={GB_DEADLOCK_GAME_ID}&_sSearchString={}&_nPage={page}",
                gb_urlencode(&q)
            )
        } else if let Some(s) = index_sort {
            // %5B/%5D = literal [] (curl would otherwise glob them).
            format!(
                "https://gamebanana.com/apiv11/{model}/Index?_nPerpage=15&_aFilters%5BGeneric_Game%5D={GB_DEADLOCK_GAME_ID}&_sSort={s}&_nPage={page}"
            )
        } else {
            format!(
                "https://gamebanana.com/apiv11/Game/{GB_DEADLOCK_GAME_ID}/Subfeed?_nPage={page}&_sSort=default&_csvModelInclusions={model}"
            )
        };
        let body = gb_fetch_json(&url)?;
        let empty = vec![];
        let records = body.get("_aRecords").and_then(|r| r.as_array()).unwrap_or(&empty);
        let items = records
            .iter()
            .filter_map(|r| {
                let mod_id = r.get("_idRow")?.as_u64()?;
                let name = gb_str(r, "_sName");
                if name.is_empty() {
                    return None;
                }
                let rec_model = match gb_str(r, "_sModelName") {
                    m if m.is_empty() => model.to_string(),
                    m => m,
                };
                let thumb_url = r
                    .pointer("/_aPreviewMedia/_aImages/0")
                    .map(|i| {
                        let base = gb_str(i, "_sBaseUrl");
                        let f = match gb_str(i, "_sFile220") {
                            t if t.is_empty() => gb_str(i, "_sFile"),
                            t => t,
                        };
                        if base.is_empty() || f.is_empty() {
                            String::new()
                        } else {
                            format!("{base}/{f}")
                        }
                    })
                    .unwrap_or_default();
                let root_cat = r.get("_aRootCategory");
                let sub_cat = r.get("_aSubCategory");
                Some(GbSearchItem {
                    mod_id,
                    name,
                    author: r.get("_aSubmitter").map(|s| gb_str(s, "_sName")).unwrap_or_default(),
                    category: root_cat.map(|c| gb_str(c, "_sName")).unwrap_or_default(),
                    category_id: root_cat.map(gb_cat_id).unwrap_or(0),
                    sub_category: sub_cat.map(|c| gb_str(c, "_sName")).unwrap_or_default(),
                    sub_category_id: sub_cat.map(gb_cat_id).unwrap_or(0),
                    page_url: match gb_str(r, "_sProfileUrl") {
                        u if u.is_empty() => format!(
                            "https://gamebanana.com/{}/{mod_id}",
                            if rec_model == "Sound" { "sounds" } else { "mods" }
                        ),
                        u => u,
                    },
                    model: rec_model,
                    thumb_url,
                    likes: r.get("_nLikeCount").and_then(|v| v.as_u64()).unwrap_or(0),
                    views: r.get("_nViewCount").and_then(|v| v.as_u64()).unwrap_or(0),
                    nsfw: r
                        .get("_bHasContentRatings")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false),
                    audio_url: r
                        .pointer("/_aPreviewMedia/_aMetadata/_sAudioUrl")
                        .and_then(|v| v.as_str())
                        .unwrap_or_default()
                        .to_string(),
                })
            })
            .collect();
        Ok(GbSearchPage {
            items,
            is_complete: body
                .pointer("/_aMetadata/_bIsComplete")
                .and_then(|v| v.as_bool())
                .unwrap_or(true),
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[derive(serde::Serialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct GbCategory {
    pub id: u64,
    pub name: String,
    /// Submissions filed under it (shown on the chip; 0-item cats are culled).
    pub count: u64,
}

/// The game's root categories for a submission type - Mods: Skins, HUD,
/// Model Replacement…; Sounds: In-Game Music, Abilities, VOs, Killsounds….
/// Drives the browse-mode category chips.
#[tauri::command]
pub async fn gamebanana_categories(model: Option<String>) -> Result<Vec<GbCategory>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let model = match model.as_deref() {
            Some("Sound") => "Sound",
            _ => "Mod",
        };
        let url = format!(
            "https://gamebanana.com/apiv11/{model}/Categories?_idGameRow={GB_DEADLOCK_GAME_ID}&_sSort=a_to_z&_nPerpage=50"
        );
        let body = gb_fetch_json(&url)?;
        let empty = vec![];
        let cats = body.as_array().unwrap_or(&empty);
        Ok(cats
            .iter()
            .filter_map(|c| {
                let id = c.get("_idRow")?.as_u64()?;
                let name = gb_str(c, "_sName");
                let count = c.get("_nItemCount").and_then(|v| v.as_u64()).unwrap_or(0);
                if name.is_empty() || count == 0 {
                    return None;
                }
                Some(GbCategory { id, name, count })
            })
            .collect())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[derive(serde::Serialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct GbFile {
    pub name: String,
    pub size: u64,
    pub download_url: String,
    pub download_count: u64,
    pub description: String,
    /// Upload time (unix secs) - the update-check compares this against the
    /// local pack's mtime.
    pub date: u64,
}

/// The downloadable files on a mod page (a page can ship several variants).
#[tauri::command]
pub async fn gamebanana_files(mod_id: u64, model: Option<String>) -> Result<Vec<GbFile>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let model = match model.as_deref() {
            Some("Sound") => "Sound",
            _ => "Mod",
        };
        let body = gb_fetch_json(&format!(
            "https://gamebanana.com/apiv11/{model}/{mod_id}/ProfilePage"
        ))?;
        let empty = vec![];
        Ok(body
            .get("_aFiles")
            .and_then(|f| f.as_array())
            .unwrap_or(&empty)
            .iter()
            .filter_map(|f| {
                let download_url = gb_str(f, "_sDownloadUrl");
                if download_url.is_empty() {
                    return None;
                }
                Some(GbFile {
                    name: gb_str(f, "_sFile"),
                    size: f.get("_nFilesize").and_then(|v| v.as_u64()).unwrap_or(0),
                    download_url,
                    download_count: f.get("_nDownloadCount").and_then(|v| v.as_u64()).unwrap_or(0),
                    description: gb_str(f, "_sDescription"),
                    date: f.get("_tsDateAdded").and_then(|v| v.as_u64()).unwrap_or(0),
                })
            })
            .collect())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[derive(serde::Serialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct GbDownloadResult {
    /// Mountable `_dir.vpk`s found in the download (multi-part `_NNN.vpk`
    /// archives are data-only and skipped).
    pub vpks: Vec<String>,
    /// Loose audio files found in the download - Sound submissions often ship
    /// a bare mp3/wav (or a zip of them) instead of a pak.
    pub audios: Vec<String>,
    /// The mod page's attribution info - the archive we just pulled is hashed
    /// against the page's MD5s, so `md5_verified` is true on a clean download.
    pub info: GbModInfo,
}

/// Download a mod file through GameBanana's own download URL (counts on the
/// author's download stats), unpack it, and return the vpk(s) inside.
#[tauri::command]
pub async fn gamebanana_download(
    app: tauri::AppHandle,
    mod_id: u64,
    download_url: String,
    file_name: String,
    model: Option<String>,
) -> Result<GbDownloadResult, String> {
    use tauri::Manager;
    // `_sDownloadUrl` is attacker-controlled (mod uploader), so it gets pinned
    // to GameBanana before it becomes a curl argument.
    crate::neturl::check_https_url(&download_url, crate::neturl::GB_HOSTS)?;
    let dest_root = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("gb_downloads");
    tauri::async_runtime::spawn_blocking(move || {
        let model = match model.as_deref() {
            Some("Sound") => "Sound",
            _ => "Mod",
        };
        // `file_name` is `_sFile` straight off the GameBanana API, i.e. chosen
        // by whoever uploaded the mod. Replacing separators wasn't enough:
        // `..`, `C:evil.exe` and ADS suffixes all survived it.
        let safe_name = crate::neturl::safe_file_name(&file_name, "download.bin");
        let lower = safe_name.to_lowercase();
        // Fresh dir per mod so an older version's files can't mix in.
        let dir = dest_root.join(format!("{}{mod_id}", if model == "Sound" { "s" } else { "" }));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        // Windows-native curl/tar (see download_tools for why not bare names).
        let sys32 = std::env::var("WINDIR")
            .map(|w| std::path::PathBuf::from(w).join("System32"))
            .unwrap_or_else(|_| std::path::PathBuf::from(r"C:\Windows\System32"));
        let pick = |name: &str| -> String {
            let native = sys32.join(format!("{name}.exe"));
            if native.exists() {
                native.to_string_lossy().into_owned()
            } else {
                name.to_string()
            }
        };
        let dest = dir.join(&safe_name);
        // Paranoia: after safe_file_name this can't fail, but a join that
        // escaped the per-mod dir is exactly the bug we're closing.
        if dest.parent() != Some(dir.as_path()) {
            return Err("refusing a download that would land outside its own folder".into());
        }
        let out = crate::procutil::quiet(pick("curl"))
            .args([
                "-L",
                "--fail",
                "-sS",
                "-m",
                "600",
                "-H",
                "User-Agent: MoonahsModMaker",
                "-o",
            ])
            .arg(&dest)
            .arg("--")
            .arg(&download_url)
            .output()
            .map_err(|e| format!("launching curl: {e}"))?;
        if !out.status.success() {
            return Err(format!(
                "download failed: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
        // Verify the pull against the page BEFORE unpacking.
        let info = gb_mod_info_blocking(model, mod_id, Some(&dest.to_string_lossy()))?;
        if lower.ends_with(".zip") || lower.ends_with(".rar") || lower.ends_with(".7z") {
            extract_archive(&dest, &dir)?;
            let _ = std::fs::remove_file(&dest);
        }
        let mut vpks: Vec<String> = Vec::new();
        find_dir_vpks(&dir, &mut vpks);
        vpks.sort();
        let mut audios: Vec<String> = Vec::new();
        find_audio_files(&dir, &mut audios);
        audios.sort();
        if vpks.is_empty() && audios.is_empty() {
            return Err(
                "downloaded fine, but there's no .vpk or audio inside - this doesn't look like a pak or sound mod".into(),
            );
        }
        Ok(GbDownloadResult { vpks, audios, info })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Unpack a mod archive into `dest_dir`. `.zip` rides through the
/// Windows-native tar (see download_tools for why not bare names); `.7z` and
/// `.rar` decode in-process - Windows 10's bundled bsdtar predates RAR5/7z
/// read support, so tar can't be trusted for those.
fn extract_archive(archive: &std::path::Path, dest_dir: &std::path::Path) -> Result<(), String> {
    let lower = archive.to_string_lossy().to_lowercase();
    if lower.ends_with(".7z") {
        return sevenz_rust2::decompress_file(archive, dest_dir)
            .map_err(|e| format!("unpacking the .7z: {e}"));
    }
    if lower.ends_with(".rar") {
        let mut arc = unrar::Archive::new(archive)
            .open_for_processing()
            .map_err(|e| format!("opening the .rar: {e}"))?;
        while let Some(header) =
            arc.read_header().map_err(|e| format!("reading the .rar: {e}"))?
        {
            arc = if header.entry().is_file() {
                header
                    .extract_with_base(dest_dir)
                    .map_err(|e| format!("unpacking the .rar: {e}"))?
            } else {
                header.skip().map_err(|e| format!("reading the .rar: {e}"))?
            };
        }
        return Ok(());
    }
    let sys32 = std::env::var("WINDIR")
        .map(|w| std::path::PathBuf::from(w).join("System32"))
        .unwrap_or_else(|_| std::path::PathBuf::from(r"C:\Windows\System32"));
    let native = sys32.join("tar.exe");
    let tar = if native.exists() {
        native.to_string_lossy().into_owned()
    } else {
        "tar".to_string()
    };
    let out = crate::procutil::quiet(tar)
        .args(["-xf", &archive.to_string_lossy(), "-C", &dest_dir.to_string_lossy()])
        .output()
        .map_err(|e| format!("launching tar: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "unpack failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(())
}

#[derive(serde::Serialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveContents {
    pub vpks: Vec<String>,
    pub audios: Vec<String>,
}

/// Unpack a dropped/picked mod archive (.zip/.rar/.7z) into app-data
/// `archives/` and return the mountable vpk(s) + loose audio inside - the
/// same shape the GameBanana download returns, so archives ride the exact
/// same import flow as a bare .vpk.
#[tauri::command]
pub async fn extract_mod_archive(
    app: tauri::AppHandle,
    path: String,
) -> Result<ArchiveContents, String> {
    use tauri::Manager;
    let dest_root = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("archives");
    tauri::async_runtime::spawn_blocking(move || {
        use std::collections::hash_map::DefaultHasher;
        use std::hash::{Hash, Hasher};
        let src = std::path::PathBuf::from(&path);
        if !src.exists() {
            return Err("that archive doesn't exist anymore".into());
        }
        // One dir per archive path (short hash disambiguates same-named
        // archives from different folders), wiped fresh per unpack so an
        // updated archive can't mix with the old version's files.
        let mut h = DefaultHasher::new();
        path.hash(&mut h);
        let stem = src
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .replace(|c: char| !c.is_ascii_alphanumeric(), "_");
        let dir = dest_root.join(format!("{stem}_{:08x}", h.finish() as u32));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        extract_archive(&src, &dir)?;
        let mut vpks: Vec<String> = Vec::new();
        find_dir_vpks(&dir, &mut vpks);
        vpks.sort();
        let mut audios: Vec<String> = Vec::new();
        find_audio_files(&dir, &mut audios);
        audios.sort();
        if vpks.is_empty() && audios.is_empty() {
            let _ = std::fs::remove_dir_all(&dir);
            return Err(
                "unpacked fine, but there's no .vpk or audio inside - this doesn't look like a pak or sound mod".into(),
            );
        }
        Ok(ArchiveContents { vpks, audios })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[derive(serde::Serialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct LibraryFile {
    pub path: String,
    pub name: String,
}

/// Copy an audio file into the app-data sound library (`library/`) so it
/// stays usable after the original moves/deletes. Collision-safe naming.
#[tauri::command]
pub async fn library_add(app: tauri::AppHandle, source_path: String) -> Result<LibraryFile, String> {
    use tauri::Manager;
    let lib = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("library");
    tauri::async_runtime::spawn_blocking(move || {
        std::fs::create_dir_all(&lib).map_err(|e| e.to_string())?;
        let src = std::path::Path::new(&source_path);
        let stem = src
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .filter(|s| !s.is_empty())
            .ok_or("that path has no file name")?;
        let ext = src
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_else(|| "mp3".into());
        let mut dest = lib.join(format!("{stem}.{ext}"));
        let mut n = 2;
        while dest.exists() {
            dest = lib.join(format!("{stem}_{n}.{ext}"));
            n += 1;
        }
        std::fs::copy(src, &dest).map_err(|e| format!("copying into the library: {e}"))?;
        Ok(LibraryFile {
            path: dest.to_string_lossy().into_owned(),
            name: stem,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Delete a library copy. Refuses paths outside app-data `library/` so a bad
/// caller can't delete arbitrary files.
#[tauri::command]
pub async fn library_remove(app: tauri::AppHandle, path: String) -> Result<(), String> {
    use tauri::Manager;
    let lib = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("library");
    let p = std::path::PathBuf::from(&path);
    if !p.starts_with(&lib) {
        return Err("not a library file".into());
    }
    tauri::async_runtime::spawn_blocking(move || std::fs::remove_file(&p).map_err(|e| e.to_string()))
        .await
        .map_err(|e| e.to_string())?
}

#[derive(serde::Serialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ExtractedAudio {
    pub path: String,
    /// The vpk-internal ref it came from (`sounds/x.vsnd_c`).
    pub source_ref: String,
}

/// Pull the sounds out of a mod vpk as playable audio files (the GameBanana
/// slot flow wants the mp3s, not the pack). Capped so a giant music pack
/// can't sit decoding for minutes; sounds that fail to decode are skipped.
#[tauri::command]
pub async fn vpk_extract_audio(
    app: tauri::AppHandle,
    helper_path: String,
    vpk: String,
) -> Result<Vec<ExtractedAudio>, String> {
    use tauri::Manager;
    let dest_root = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("gb_audio");
    tauri::async_runtime::spawn_blocking(move || {
        let entries = crate::vpk::list(&helper_path, &vpk, None)?;
        let sounds: Vec<String> = entries
            .into_iter()
            .filter(|e| e.to_lowercase().ends_with(".vsnd_c"))
            .collect();
        if sounds.is_empty() {
            return Err("that pack has no sounds inside".into());
        }
        // Keyed by vpk name + size so re-adds reuse the same folder.
        let stem = std::path::Path::new(&vpk)
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "pack".into());
        let size = std::fs::metadata(&vpk).map(|m| m.len()).unwrap_or(0);
        let dir = dest_root.join(format!("{stem}_{size:x}"));
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        const CAP: usize = 64;
        let mut out = Vec::new();
        for s in sounds.iter().take(CAP) {
            let name = std::path::Path::new(s)
                .file_stem()
                .map(|x| x.to_string_lossy().into_owned())
                .unwrap_or_default();
            let name = name.trim_end_matches(".vsnd");
            let base = dir.join(format!("{:02}_{name}", out.len()));
            if let Ok(written) =
                crate::vpk::decode(&helper_path, &vpk, s, &base.to_string_lossy())
            {
                out.push(ExtractedAudio {
                    path: written.trim().to_string(),
                    source_ref: s.clone(),
                });
            }
        }
        if out.is_empty() {
            return Err("couldn't decode any sounds from that pack".into());
        }
        Ok(out)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Easy Compile (experimental): auto-detect each file and compile it to its
/// `_c` form, dropping results in a folder of the user's choice.
#[tauri::command]
pub async fn easy_compile(
    req: crate::compile::EasyCompileReq,
) -> Result<Vec<crate::compile::EasyCompiled>, String> {
    tauri::async_runtime::spawn_blocking(move || crate::compile::easy_compile_blocking(&req))
        .await
        .map_err(|e| e.to_string())?
}

/// Collect mountable vpks under `dir`: `*_dir.vpk`, or plain `*.vpk` that
/// aren't numbered data parts (`_NNN.vpk`).
fn find_dir_vpks(dir: &std::path::Path, out: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            find_dir_vpks(&p, out);
            continue;
        }
        let name = p.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
        if !name.ends_with(".vpk") {
            continue;
        }
        let is_numbered_part = name
            .strip_suffix(".vpk")
            .and_then(|s| s.rsplit_once('_'))
            .map(|(_, tail)| tail.len() == 3 && tail.chars().all(|c| c.is_ascii_digit()))
            .unwrap_or(false);
        if name.ends_with("_dir.vpk") || !is_numbered_part {
            out.push(p.to_string_lossy().into_owned());
        }
    }
}

/// Collect loose audio files under `dir` (the formats the Library tab's file
/// picker accepts; ffmpeg reads them all). Sound submissions ship these
/// instead of paks.
fn find_audio_files(dir: &std::path::Path, out: &mut Vec<String>) {
    const AUDIO_EXTS: [&str; 6] = ["mp3", "wav", "flac", "ogg", "m4a", "aac"];
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            find_audio_files(&p, out);
            continue;
        }
        let ext = p
            .extension()
            .map(|x| x.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        if AUDIO_EXTS.contains(&ext.as_str()) {
            out.push(p.to_string_lossy().into_owned());
        }
    }
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HeroImage {
    /// Slot kind: card | card_critical | card_gloat | vertical | sm | mm | background | logo.
    pub kind: String,
    /// The compiled path the game references (IconMod override target).
    pub target: String,
    /// Decoded preview in the app-data cache (PNG, or SVG for the logo).
    pub preview: String,
    pub width: u32,
    pub height: u32,
    /// SVG assets (the hero-name logo) can't be replaced by the PNG icon
    /// pipeline yet — display only.
    pub svg: bool,
}

/// Decode a hero's replaceable panorama images (portrait cards, vertical,
/// small + minimap icons, menu background, name logo) into the app-data cache.
/// `display_stem` is the display-name file stem (abrams, grey_talon, ...) used
/// by backgrounds + hero_names; `codename` is the internal one (atlas, ...).
/// The image files a hero's vdata block DECLARES, as (slot kind, compiled
/// target path). The source extension is part of the compiled name
/// (`heroes/hornet_sm.png` -> `panorama/images/heroes/hornet_sm_png.vtex_c`),
/// and it is not always psd: Vindicta's small icon is the one hero image Valve
/// builds from a PNG, so the slot never appeared for her while every name was
/// assembled with a hard-coded `_psd` (GameBanana report, 2026-10-04).
fn hero_image_targets(vdata: &str, code: &str) -> Vec<(&'static str, String)> {
    const FIELDS: [(&str, &str); 5] = [
        ("m_strIconHeroCardCritical", "card_critical"),
        ("m_strIconHeroCardGloat", "card_gloat"),
        ("m_strIconHeroCard", "card"),
        ("m_strIconImageSmall", "sm"),
        ("m_strMinimapImage", "mm"),
    ];
    let open = format!("hero_{code}");
    let mut in_hero = false;
    let mut out: Vec<(&'static str, String)> = Vec::new();
    for line in vdata.lines() {
        let t = line.trim();
        if let Some(k) = t.strip_suffix('=').map(str::trim) {
            if let Some(c) = k.strip_prefix("hero_") {
                if c.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '_') {
                    if in_hero {
                        break; // reached the next hero
                    }
                    in_hero = k == open;
                    continue;
                }
            }
        }
        if !in_hero {
            continue;
        }
        // Longest key first in FIELDS, and match on the full key + " =" so
        // `m_strIconHeroCard` cannot claim the Critical / Gloat lines.
        for (field, kind) in FIELDS {
            let Some(rest) = t.strip_prefix(field) else { continue };
            if !rest.trim_start().starts_with('=') {
                continue;
            }
            if let Some(path) = between(rest, "{images}/", "\"") {
                if let Some((stem, ext)) = path.rsplit_once('.') {
                    if !stem.is_empty() && !ext.is_empty() && !out.iter().any(|(k, _)| *k == kind) {
                        out.push((kind, format!("panorama/images/{stem}_{ext}.vtex_c")));
                    }
                }
            }
            break;
        }
    }
    out
}

/// Candidate target paths per hero image slot, in priority order: the file
/// the vdata declares, then the conventional `<stem>_<kind>_psd` name, then
/// its `_png` twin (a slot the vdata does not list - `vertical` - only has the
/// conventional names). The first one that exists in the pak wins.
fn hero_image_kind_candidates(vdata: &str, code: &str, img_stem: &str) -> Vec<(&'static str, String)> {
    let declared = hero_image_targets(vdata, code);
    let mut out: Vec<(&'static str, String)> = Vec::new();
    for kind in ["card", "card_critical", "card_gloat", "vertical", "sm", "mm"] {
        let mut push = |t: String| {
            if !out.iter().any(|(k, x)| *k == kind && *x == t) {
                out.push((kind, t));
            }
        };
        if let Some((_, t)) = declared.iter().find(|(k, _)| *k == kind) {
            push(t.clone());
        }
        push(format!("panorama/images/heroes/{img_stem}_{kind}_psd.vtex_c"));
        push(format!("panorama/images/heroes/{img_stem}_{kind}_png.vtex_c"));
    }
    out
}

fn hero_images_impl(
    app: tauri::AppHandle,
    helper_path: String,
    pak_path: String,
    codename: String,
    display_stem: String,
) -> Result<Vec<HeroImage>, String> {
    use tauri::Manager;
    let base = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("hero_portraits");
    let dir = base.join("hero_images").join(&codename);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;

    // The image files are keyed by the CARD code from the hero's vdata block,
    // which can differ from the vdata codename (Grey Talon is hero_orion but
    // every image is archer_*). Same resolution the roster grid uses.
    let heroes_vdata = base.join("heroes.vdata");
    if !heroes_vdata.exists() {
        crate::vpk::decompile_from_vpk(
            &helper_path,
            &pak_path,
            "scripts/heroes.vdata_c",
            &heroes_vdata.to_string_lossy(),
        )?;
    }
    let heroes_text = std::fs::read_to_string(&heroes_vdata).unwrap_or_default();
    let info = parse_heroes_vdata(&heroes_text).into_iter().find(|h| h.code == codename);
    // The name-logo svg stem (deadpack, rat_king's `ratking`): the display
    // name now comes from localization ("Deadman Danny"), whose slug the
    // game files never use for these heroes.
    let logo_stem = info.as_ref().and_then(|h| h.name.clone());
    let img_stem = info.and_then(|h| h.card_code).unwrap_or_else(|| codename.clone());

    // Background + name-logo stems are INCONSISTENT in the game files:
    // released heroes mostly use display-name slugs (grey_talon, holliday),
    // WIP heroes use internal codenames (priest = Venator, doorman), and a
    // few released ones use codenames too (astro, magician). Try every
    // plausible stem and keep whichever file actually exists.
    let mut stem_candidates: Vec<String> = vec![display_stem.clone()];
    for s in logo_stem.into_iter().chain([img_stem.clone(), codename.clone()]) {
        if !stem_candidates.contains(&s) {
            stem_candidates.push(s);
        }
    }
    // Multi-word display names drop their title word for the background
    // (Lady Geist -> geist_bg). Try the last word too.
    if let Some(last) = display_stem.rsplit('_').next() {
        if last != display_stem && !last.is_empty() && !stem_candidates.iter().any(|s| s == last) {
            stem_candidates.push(last.to_string());
        }
    }
    // A few backgrounds are authored under a hero's EARLY dev name that
    // appears nowhere else in the data (proven by elimination against the
    // backgrounds folder: every other stem is claimed). Keep this list tiny.
    let alias = match codename.as_str() {
        "bookworm" => Some("patience"), // Paige
        _ => None,
    };
    if let Some(a) = alias {
        if !stem_candidates.iter().any(|s| s == a) {
            stem_candidates.push(a.to_string());
        }
    }
    let mut kinds: Vec<(&str, String)> = hero_image_kind_candidates(&heroes_text, &codename, &img_stem);
    for s in &stem_candidates {
        kinds.push(("background", format!("panorama/images/heroes/backgrounds/{s}_bg_psd.vtex_c")));
    }
    // Decode any not-yet-cached textures in one helper pass.
    let missing: Vec<String> = kinds
        .iter()
        .filter(|(kind, _)| !dir.join(format!("{kind}.png")).exists())
        .map(|(_, t)| t.clone())
        .collect();
    if !missing.is_empty() {
        if let Ok(pairs) = crate::vpk::texture_batch(&helper_path, &pak_path, &dir.to_string_lossy(), &missing) {
            // stem (the vtex file stem) -> decoded png
            let mut decoded: std::collections::HashMap<String, String> = pairs.into_iter().collect();
            // Kinds carry several candidate paths (the vdata-declared file,
            // then name fallbacks; several stems for backgrounds). Walk them in
            // priority order so the FIRST candidate that decoded wins the slot,
            // and remember which path that was - it is the override target.
            let mut filled: std::collections::HashSet<&str> = std::collections::HashSet::new();
            for (kind, target) in &kinds {
                let stem = target.rsplit('/').next().unwrap_or("").trim_end_matches(".vtex_c");
                let Some(png) = decoded.remove(stem) else { continue };
                if filled.insert(kind) && !dir.join(format!("{kind}.png")).exists() {
                    let _ = std::fs::rename(&png, dir.join(format!("{kind}.png")));
                    let _ = std::fs::write(dir.join(format!("{kind}.target.txt")), target);
                } else {
                    let _ = std::fs::remove_file(&png); // a lower-priority twin
                }
            }
        }
    }

    let mut out = Vec::new();
    let mut seen: std::collections::HashSet<&str> = std::collections::HashSet::new();
    for (kind, target) in &kinds {
        if !seen.insert(kind) {
            continue; // one entry per kind - candidates share the cached png
        }
        let png = dir.join(format!("{kind}.png"));
        if !png.exists() {
            continue; // hero lacks this asset (e.g. no gloat card yet)
        }
        // Prefer the recorded winning path; pngs cached before the sidecar
        // existed were all first-candidate decodes.
        let target = std::fs::read_to_string(dir.join(format!("{kind}.target.txt")))
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| target.clone());
        let (width, height) = png_dimensions(&png).unwrap_or((0, 0));
        out.push(HeroImage {
            kind: (*kind).to_string(),
            target,
            preview: png.to_string_lossy().to_string(),
            width,
            height,
            svg: false,
        });
    }
    // The hero-name logo is a compiled SVG: decompile for display. Same stem
    // inconsistency as backgrounds - try every candidate.
    let svg_path = dir.join("logo.svg");
    if !svg_path.exists() {
        for s in &stem_candidates {
            let target = format!("panorama/images/heroes/hero_names/{s}.vsvg_c");
            if crate::vpk::decompile_from_vpk(&helper_path, &pak_path, &target, &svg_path.to_string_lossy()).is_ok()
                && svg_path.exists()
            {
                let _ = std::fs::write(dir.join("logo.target.txt"), &target);
                break;
            }
        }
    }
    if svg_path.exists() {
        let target = std::fs::read_to_string(dir.join("logo.target.txt"))
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| format!("panorama/images/heroes/hero_names/{display_stem}.vsvg_c"));
        out.push(HeroImage {
            kind: "logo".into(),
            target,
            preview: svg_path.to_string_lossy().to_string(),
            width: 0,
            height: 0,
            svg: true,
        });
    }
    Ok(out)
}

/// First TextureColor* reference in a decompiled vmat - the sheet's color
/// map. Overlay sheets keep it under materials/, the hand-added hideout
/// painting sheets under models/hideout/materials/ (a materials/-only filter
/// here broke every hideout sheet with "no color texture", a real report).
pub(crate) fn vmat_color_ref(text: &str) -> Option<String> {
    text.lines()
        .filter_map(|l| {
            let t = l.trim();
            let rest = t.strip_prefix("\"TextureColor")?;
            let v = rest.split('"').nth(2)?;
            (v.starts_with("materials/") || v.starts_with("models/")).then(|| v.to_string())
        })
        .next()
}

/// Decompile a poster atlas material from the game pak into the app-data cache
/// (once) and return its color texture as a viewable PNG. Powers the Posters
/// tab sheet display.
#[tauri::command]
pub fn poster_sheet(
    app: tauri::AppHandle,
    helper_path: String,
    pak_path: String,
    material: String,
    refresh: Option<bool>,
) -> Result<PosterSheet, String> {
    use tauri::Manager;
    let material = material.trim_matches('/').to_string();
    // Overlays live under materials/; the hideout paintings are MODEL
    // materials (models/hideout/materials/...) - same decompile+composite
    // pipeline, different tree.
    if !(material.starts_with("materials/") || material.starts_with("models/"))
        || !material.ends_with(".vmat")
    {
        return Err(format!("not a material path: {material}"));
    }
    let root = app.path().app_data_dir().map_err(|e| e.to_string())?.join("posters").join("sheets");
    std::fs::create_dir_all(&root).map_err(|e| e.to_string())?;

    let vmat = root.join(&material);
    if refresh.unwrap_or(false) || !vmat.exists() {
        crate::vpk::material_from_vpk(
            &helper_path,
            &pak_path,
            &format!("{material}_c"),
            &root.to_string_lossy(),
        )?;
    }
    let text = std::fs::read_to_string(&vmat).map_err(|e| e.to_string())?;
    let color_rel = vmat_color_ref(&text)
        .ok_or_else(|| format!("no color texture in {material}"))?;
    let color_abs = root.join(&color_rel);
    if !color_abs.exists() {
        return Err(format!("decoded color texture missing: {color_rel}"));
    }
    let (width, height) = png_dimensions(&color_abs)?;
    Ok(PosterSheet { color_png: color_abs.to_string_lossy().to_string(), width, height })
}

/// One replaceable hero material: its color map (the UV-unwrapped skin
/// texture) decoded into the app-data cache for preview/template export.
#[derive(serde::Serialize, serde::Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct HeroMaterial {
    /// Material stem, e.g. `abrams_upper_body`.
    pub name: String,
    /// Vanilla material path (no `_c`), the compile target, e.g.
    /// `models/heroes_wip/abrams/materials/abrams_upper_body.vmat`.
    pub vmat: String,
    /// Decoded color map PNG in the app-data cache.
    pub color_png: String,
    pub width: u32,
    pub height: u32,
}

/// Find `m_strModelName = resource_name:"models/..."` inside the
/// `hero_<code>` block of the decompiled heroes.vdata. The model dir names
/// use dev names (gen_man, hornet_v3...) that don't match display names -
/// vdata is the only reliable codename -> model mapping.
fn hero_model_path(vdata: &str, code: &str) -> Option<String> {
    let open = format!("hero_{code}");
    let mut in_hero = false;
    for line in vdata.lines() {
        let t = line.trim();
        if let Some(k) = t.strip_suffix('=').map(str::trim) {
            if let Some(c) = k.strip_prefix("hero_") {
                if c.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '_') {
                    if in_hero {
                        break; // reached the next hero
                    }
                    in_hero = k == open;
                    continue;
                }
            }
        }
        if !in_hero {
            continue;
        }
        if let Some(rest) = t.strip_prefix("m_strModelName") {
            if let Some(v) = between(rest, "\"", "\"") {
                if v.starts_with("models/") {
                    return Some(v.to_string());
                }
            }
        }
    }
    None
}

/// List a hero's model materials with their color maps decoded (cached).
/// Only materials that carry a color texture are returned - those are the
/// swappable/recolorable skins.
fn hero_materials_impl(
    app: tauri::AppHandle,
    helper_path: String,
    pak_path: String,
    codename: String,
    refresh: Option<bool>,
) -> Result<Vec<HeroMaterial>, String> {
    use tauri::Manager;
    let refresh = refresh.unwrap_or(false);
    let base = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("hero_textures");
    std::fs::create_dir_all(&base).map_err(|e| e.to_string())?;

    // Serve the cached list unless a refresh was requested (or a decoded PNG
    // was cleaned away underneath us).
    // v2: material list comes from the vmdl_c's own references (v1 listed
    // the model dir's children - wrong dir for Infernus, stale siblings for
    // others), so cached v1 lists are recomputed once.
    let cache = base.join(format!("mats_v2_{codename}.json"));
    if !refresh {
        if let Ok(text) = std::fs::read_to_string(&cache) {
            if let Ok(cached) = serde_json::from_str::<Vec<HeroMaterial>>(&text) {
                if !cached.is_empty()
                    && cached.iter().all(|m| std::path::Path::new(&m.color_png).exists())
                {
                    return Ok(cached);
                }
            }
        }
    }

    // The hero's model dir (from heroes.vdata) carries its materials.
    let heroes = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("hero_portraits")
        .join("heroes.vdata");
    if !heroes.exists() {
        if let Some(parent) = heroes.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        crate::vpk::decompile_from_vpk(
            &helper_path,
            &pak_path,
            "scripts/heroes.vdata_c",
            &heroes.to_string_lossy(),
        )?;
    }
    let heroes_text = std::fs::read_to_string(&heroes).map_err(|e| e.to_string())?;
    let model = hero_model_path(&heroes_text, &codename)
        .ok_or_else(|| format!("no model path for hero '{codename}'"))?;
    let model_dir = model.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
    let mat_prefix = format!("{model_dir}/materials/");

    // Primary source: the materials the compiled model ACTUALLY references
    // (embedded as ASCII paths in the vmdl_c). The "materials sit next to
    // the model" convention breaks for some heroes - Infernus's vdata model
    // is heroes_wip/inferno/ while its materials live under
    // heroes_staging/inferno_v4/materials/ - and the Textures section
    // vanished for them.
    let mut vmat_cs: Vec<String> = Vec::new();
    {
        let model_c = if model.ends_with("_c") { model.clone() } else { format!("{model}_c") };
        let tmp = base.join(".model_scan.vmdl_c");
        if crate::vpk::extract(&helper_path, &pak_path, &model_c, &tmp.to_string_lossy()).is_ok() {
            if let Ok(bytes) = std::fs::read(&tmp) {
                for r in crate::models::scan_vmdl_material_refs(&bytes) {
                    let r = r.replace('\\', "/");
                    // Skin materials only: model-tree paths, no vmat outside models/.
                    if r.starts_with("models/") && r.ends_with(".vmat") {
                        let c = format!("{r}_c");
                        if !vmat_cs.contains(&c) {
                            vmat_cs.push(c);
                        }
                    }
                }
            }
            let _ = std::fs::remove_file(&tmp);
        }
    }
    // Fallback: direct children of the model's own materials dir. Accessory
    // models (abrams_book/...) keep their own dirs and belong to props.
    if vmat_cs.is_empty() {
        vmat_cs = crate::vpk::list(&helper_path, &pak_path, Some(&mat_prefix))?
            .into_iter()
            .filter(|p| {
                p.starts_with(&mat_prefix)
                    && p.ends_with(".vmat_c")
                    && !p[mat_prefix.len()..].contains('/')
            })
            .collect();
    }
    if vmat_cs.is_empty() {
        return Err(format!("no materials found for {model} (nor under {mat_prefix})"));
    }
    vmat_cs.sort();

    let mut out = Vec::new();
    for vmat_c in vmat_cs {
        let vmat_rel = vmat_c.strip_suffix("_c").unwrap_or(&vmat_c).to_string();
        let vmat_abs = base.join(&vmat_rel);
        if refresh || !vmat_abs.exists() {
            // Some materials (invis shells, smoke passes) may not decompile
            // cleanly - skip them rather than failing the whole list.
            if crate::vpk::material_from_vpk(&helper_path, &pak_path, &vmat_c, &base.to_string_lossy())
                .is_err()
            {
                continue;
            }
        }
        let Ok(text) = std::fs::read_to_string(&vmat_abs) else { continue };
        let color_rel = text
            .lines()
            .filter_map(|l| {
                let t = l.trim();
                let rest = t.strip_prefix("\"TextureColor")?;
                let v = rest.split('"').nth(2)?;
                (v.starts_with("materials/") || v.starts_with("models/")).then(|| v.to_string())
            })
            .next();
        let Some(color_rel) = color_rel else { continue };
        let color_abs = base.join(&color_rel);
        if !color_abs.exists() {
            continue;
        }
        let Ok((width, height)) = png_dimensions(&color_abs) else { continue };
        let stem = vmat_rel
            .rsplit('/')
            .next()
            .unwrap_or(&vmat_rel)
            .trim_end_matches(".vmat")
            .to_string();
        out.push(HeroMaterial {
            name: stem,
            vmat: vmat_rel,
            color_png: color_abs.to_string_lossy().to_string(),
            width,
            height,
        });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    let _ = std::fs::write(&cache, serde_json::to_string(&out).unwrap_or_default());
    Ok(out)
}

// ---------------------------------------------------------------------------
// Async wrappers: the game-data derivations above are heavy (vpk-helper
// subprocesses, texture decodes) — as sync commands they'd run ON THE UI
// THREAD and freeze the window for seconds. Each wrapper hops to a worker.
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn hero_roster(app: tauri::AppHandle, helper_path: String, pak_path: String, refresh: Option<bool>) -> Result<Vec<HeroPortrait>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let refresh = Some(refresh.unwrap_or(false) | game_data_refresh_needed(&app, &pak_path));
        hero_roster_impl(app, helper_path, pak_path, refresh)
    })
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn hero_detail(app: tauri::AppHandle, helper_path: String, pak_path: String, codename: String, refresh: Option<bool>) -> Result<Vec<HeroAbility>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let refresh = Some(refresh.unwrap_or(false) | game_data_refresh_needed(&app, &pak_path));
        hero_detail_impl(app, helper_path, pak_path, codename, refresh)
    })
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn hero_voicelines(app: tauri::AppHandle, helper_path: String, pak_path: String, codename: String, refresh: Option<bool>) -> Result<Vec<VoiceLine>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let refresh = Some(refresh.unwrap_or(false) | game_data_refresh_needed(&app, &pak_path));
        hero_voicelines_impl(app, helper_path, pak_path, codename, refresh)
    })
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn hero_sounds(app: tauri::AppHandle, helper_path: String, pak_path: String, codename: String, refresh: Option<bool>) -> Result<Vec<HeroSound>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let refresh = Some(refresh.unwrap_or(false) | game_data_refresh_needed(&app, &pak_path));
        hero_sounds_impl(app, helper_path, pak_path, codename, refresh)
    })
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn item_roster(app: tauri::AppHandle, helper_path: String, pak_path: String, refresh: Option<bool>) -> Result<Vec<ItemCard>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let refresh = Some(refresh.unwrap_or(false) | game_data_refresh_needed(&app, &pak_path));
        item_roster_impl(app, helper_path, pak_path, refresh)
    })
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn item_detail(app: tauri::AppHandle, helper_path: String, pak_path: String, item_name: String, refresh: Option<bool>) -> Result<Vec<HeroAbilitySound>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let refresh = Some(refresh.unwrap_or(false) | game_data_refresh_needed(&app, &pak_path));
        item_detail_impl(app, helper_path, pak_path, item_name, refresh)
    })
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn item_sound_index(app: tauri::AppHandle, helper_path: String, pak_path: String) -> Result<Vec<ItemSoundRef>, String> {
    tauri::async_runtime::spawn_blocking(move || item_sound_index_impl(app, helper_path, pak_path))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn browse_game_sounds(app: tauri::AppHandle, helper_path: String, pak_path: String, prefix: String, query: Option<String>, refresh: Option<bool>) -> Result<SoundBrowse, String> {
    tauri::async_runtime::spawn_blocking(move || browse_game_sounds_impl(app, helper_path, pak_path, prefix, query, refresh))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn hero_materials(app: tauri::AppHandle, helper_path: String, pak_path: String, codename: String, refresh: Option<bool>) -> Result<Vec<HeroMaterial>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let refresh = Some(refresh.unwrap_or(false) | game_data_refresh_needed(&app, &pak_path));
        hero_materials_impl(app, helper_path, pak_path, codename, refresh)
    })
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn hero_images(app: tauri::AppHandle, helper_path: String, pak_path: String, codename: String, display_stem: String) -> Result<Vec<HeroImage>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        game_data_refresh_needed(&app, &pak_path);
        hero_images_impl(app, helper_path, pak_path, codename, display_stem)
    })
        .await
        .map_err(|e| e.to_string())?
}

/// Cursors tab: what is in the game's `resource/cursors` folder right now
/// (per cursor: size, hot spot, whether it is ours, a PNG to show).
#[tauri::command]
pub async fn cursor_status(
    app: tauri::AppHandle,
    pak_path: String,
) -> Result<crate::cursors::CursorStatus, String> {
    use tauri::Manager;
    let previews = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("cursor_previews");
    tauri::async_runtime::spawn_blocking(move || crate::cursors::status(&pak_path, &previews))
        .await
        .map_err(|e| e.to_string())?
}

/// Cursors tab: write the set cursors into the game folder (backing up what
/// they replace) and put back any cursor that is no longer set.
#[tauri::command]
pub async fn apply_cursors(
    app: tauri::AppHandle,
    pak_path: String,
    ffmpeg_path: Option<String>,
    entries: Vec<crate::cursors::CursorEntry>,
) -> Result<crate::cursors::ApplyReport, String> {
    use tauri::Manager;
    let work = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("cursor_work");
    tauri::async_runtime::spawn_blocking(move || {
        let ffmpeg = ffmpeg_path.as_deref().filter(|s| !s.is_empty()).unwrap_or("ffmpeg");
        crate::cursors::apply(&pak_path, ffmpeg, &entries, &work)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Cursors tab: put back every file this app replaced.
#[tauri::command]
pub async fn restore_cursors(pak_path: String) -> Result<crate::cursors::RestoreReport, String> {
    tauri::async_runtime::spawn_blocking(move || crate::cursors::restore(&pak_path))
        .await
        .map_err(|e| e.to_string())?
}

/// Cursors tab: open a community cursor pack (a zip / rar / 7z, or a folder)
/// and list the cursor sets inside. The files are copied into app data so the
/// entries made from them outlive the download.
#[tauri::command]
pub async fn import_cursor_pack(
    app: tauri::AppHandle,
    path: String,
) -> Result<Vec<crate::cursors::PackVariant>, String> {
    use tauri::Manager;
    let packs = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("cursor_packs");
    tauri::async_runtime::spawn_blocking(move || {
        let src = std::path::Path::new(&path);
        let meta = std::fs::metadata(src).map_err(|e| format!("{path}: {e}"))?;
        let stem = src
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "pack".into());
        let safe: String = stem
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
            .collect();
        let mtime = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let key = crate::compile::fingerprint(&format!("{path}|{}|{mtime}", meta.len()));
        let dest = packs.join(format!("{safe}_{}", &key[..8]));
        let _ = std::fs::remove_dir_all(&dest);
        std::fs::create_dir_all(&dest).map_err(|e| e.to_string())?;
        let found = if meta.is_dir() {
            crate::cursors::adopt_pack(src, &dest)?
        } else {
            // Unpack beside the adopted copy, keep only the cursor files.
            let unpacked = dest.join("_unpacked");
            std::fs::create_dir_all(&unpacked).map_err(|e| e.to_string())?;
            extract_archive(src, &unpacked)?;
            let mut found = crate::cursors::adopt_pack(&unpacked, &dest)?;
            let _ = std::fs::remove_dir_all(&unpacked);
            // A look sitting at the archive's root is named after the pack,
            // not after our scratch folder.
            for v in found.iter_mut() {
                if v.name == "_unpacked" {
                    v.name = stem.clone();
                }
            }
            found
        };
        if found.is_empty() {
            let _ = std::fs::remove_dir_all(&dest);
            return Err(
                "No cursor files in there. A cursor pack holds cursor.bmp, cursor_ping.bmp, cursor_shop.bmp or cursor_commend.bmp."
                    .to_string(),
            );
        }
        Ok(found)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Cursors tab: save the set as a shareable cursor pack (zip of the game's
/// file names + hot spots + install notes).
#[tauri::command]
pub async fn export_cursor_pack(
    app: tauri::AppHandle,
    ffmpeg_path: Option<String>,
    entries: Vec<crate::cursors::CursorEntry>,
    out_zip: String,
) -> Result<String, String> {
    use tauri::Manager;
    let work = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("cursor_work");
    tauri::async_runtime::spawn_blocking(move || {
        let ffmpeg = ffmpeg_path.as_deref().filter(|s| !s.is_empty()).unwrap_or("ffmpeg");
        crate::cursors::export_pack(ffmpeg, &entries, std::path::Path::new(&out_zip), &work)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hero_names_come_from_the_game_localization() {
        let text = "\u{feff}\"lang\"\r\n{\r\n\t\"Tokens\"\r\n\t{\r\n\
            \t\t// Hero names\r\n\
            \t\t\"hero_deadpack:n\" \"Deadman Danny\"\r\n\
            \t\t\"hero_deadpack_sort:n\" \"Deadman Danny\"\r\n\
            \t\t\"hero_doorman:n\" \"The Doorman\"\r\n\
            \t\t\"hero_doorman_sort:n\" \"Doorman\"\r\n\
            \t\t\"hero_krill:n\" \"Mo & Krill\"\r\n\
            \t\t\"Language\" \"english\"\r\n\t}\r\n}\r\n";
        let m = parse_hero_loc_names(text);
        assert_eq!(m.get("hero_deadpack").map(String::as_str), Some("Deadman Danny"));
        assert_eq!(m.get("hero_doorman").map(String::as_str), Some("The Doorman"));
        assert_eq!(m.get("hero_doorman_sort").map(String::as_str), Some("Doorman"));
        assert_eq!(m.get("hero_krill").map(String::as_str), Some("Mo & Krill"));
        assert!(!m.contains_key("Language"));
    }

    /// Every released hero gets its in-game name from the live install.
    ///   cargo test -p app --lib -- --ignored e2e_hero_names_live --nocapture
    #[test]
    #[ignore]
    fn e2e_hero_names_live() {
        let pak = r"D:\SteamLibrary\steamapps\common\Deadlock\game\citadel\pak01_dir.vpk";
        let loc = hero_loc_names(pak);
        assert_eq!(loc.get("hero_deadpack").map(String::as_str), Some("Deadman Danny"));
        let appdata = std::env::var("APPDATA").unwrap();
        let vdata = std::fs::read_to_string(format!(
            r"{appdata}\com.digiphoenix.deadlock-intro-tool\hero_portraits\heroes.vdata"
        ))
        .unwrap();
        for h in parse_heroes_vdata(&vdata) {
            if HERO_CODE_DENYLIST.contains(&h.code.as_str())
                || hero_bound_abilities(&vdata, &h.code).is_empty()
            {
                continue;
            }
            let name = loc.get(&format!("hero_{}", h.code));
            println!("{:12} -> {:?} (logo {:?})", h.code, name, h.name);
            assert!(name.is_some(), "no localized name for hero_{}", h.code);
        }
    }

    #[test]
    fn download_names_are_windows_safe() {
        assert_eq!(download_name("Haze - Ability 1 icon"), "Haze - Ability 1 icon");
        assert_eq!(download_name("\"Select play mode\" banner"), "_Select play mode_ banner");
        assert_eq!(download_name("a/b\\c:d*e?f|g<h>i"), "a_b_c_d_e_f_g_h_i");
        assert_eq!(download_name("  trailing. . "), "trailing");
        assert_eq!(download_name("..."), "");
    }

    /// Real-data check of the ability-card folding rules. Needs the helper +
    /// live pak (Setup paths); works in a scratch copy of the app-data
    /// `hero_portraits` cache so the user's cache is untouched.
    ///   cargo test -p app --lib -- --ignored e2e_hero_cards --nocapture
    #[test]
    fn hero_image_slots_follow_the_vdata_extension() {
        let vdata = "{\n\thero_hornet = \n\t{\n\t\tm_strIconImageSmall = panorama:\"file://{images}/heroes/hornet_sm.png\"\n\t\tm_strMinimapImage = panorama:\"file://{images}/heroes/hornet_mm.psd\"\n\t\tm_strIconHeroCard = panorama:\"file://{images}/heroes/hornet_card.psd\"\n\t\tm_strIconHeroCardCritical = panorama:\"file://{images}/heroes/hornet_card_critical.psd\"\n\t\tm_strIconHeroCardGloat = panorama:\"file://{images}/heroes/hornet_card_gloat.psd\"\n\t}\n\thero_haze = \n\t{\n\t\tm_strIconImageSmall = panorama:\"file://{images}/heroes/haze_sm.psd\"\n\t}\n}\n";
        let t = hero_image_targets(vdata, "hornet");
        let get = |k: &str| t.iter().find(|(kind, _)| *kind == k).map(|(_, p)| p.as_str());
        // Vindicta's small icon is compiled from a PNG - the reported bug.
        assert_eq!(get("sm"), Some("panorama/images/heroes/hornet_sm_png.vtex_c"));
        assert_eq!(get("mm"), Some("panorama/images/heroes/hornet_mm_psd.vtex_c"));
        assert_eq!(get("card"), Some("panorama/images/heroes/hornet_card_psd.vtex_c"));
        assert_eq!(get("card_critical"), Some("panorama/images/heroes/hornet_card_critical_psd.vtex_c"));
        assert_eq!(get("card_gloat"), Some("panorama/images/heroes/hornet_card_gloat_psd.vtex_c"));
        // The next hero's block does not leak in.
        assert_eq!(hero_image_targets(vdata, "haze"), vec![("sm", "panorama/images/heroes/haze_sm_psd.vtex_c".to_string())]);
        // Candidates: declared first, then the psd / png conventions; a slot
        // the vdata never lists still gets both conventional names.
        let c = hero_image_kind_candidates(vdata, "hornet", "hornet");
        let of = |k: &str| c.iter().filter(|(kind, _)| *kind == k).map(|(_, p)| p.as_str()).collect::<Vec<_>>();
        assert_eq!(of("sm"), vec!["panorama/images/heroes/hornet_sm_png.vtex_c", "panorama/images/heroes/hornet_sm_psd.vtex_c"]);
        assert_eq!(of("mm"), vec!["panorama/images/heroes/hornet_mm_psd.vtex_c", "panorama/images/heroes/hornet_mm_png.vtex_c"]);
        assert_eq!(of("vertical"), vec!["panorama/images/heroes/hornet_vertical_psd.vtex_c", "panorama/images/heroes/hornet_vertical_png.vtex_c"]);
    }

    /// Live-pak smoke test of everything the Heroes tab derives per hero:
    /// roster membership (vdata flags + a decoded card), ability cards with
    /// decoded icons, sound events folded onto them, the hero's own
    /// sound-event file, the voice-line file and the card / background /
    /// name-logo images. Run after a patch (new hero): all released heroes by
    /// default, or `EIM_HERO=ratking` (comma list) to focus and FAIL on gaps.
    ///   EIM_HERO=ratking cargo test -p app --lib -- --ignored e2e_hero_smoke_live --nocapture
    #[test]
    #[ignore]
    fn e2e_hero_smoke_live() {
        let helper = r"C:\Users\ethob\Desktop\DeadlockModding\EasyIntroModder\tools\vpk-helper\dist\vpk-helper.exe";
        let pak = r"D:\SteamLibrary\steamapps\common\Deadlock\game\citadel\pak01_dir.vpk";
        if !std::path::Path::new(helper).exists() || !std::path::Path::new(pak).exists() {
            eprintln!("skipping: helper/pak not present");
            return;
        }
        let base = std::env::temp_dir().join("eim_hero_smoke").join("hero_portraits");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        // Fresh from the live pak on purpose (no cache reuse): this is the
        // "did the patch break a hero" check.
        let vdata = base.join("heroes.vdata");
        crate::vpk::decompile_from_vpk(helper, pak, "scripts/heroes.vdata_c", &vdata.to_string_lossy()).expect("heroes.vdata");
        crate::vpk::heroes(helper, pak, &base.to_string_lossy()).expect("portrait decode");
        let heroes = parse_heroes_vdata(&std::fs::read_to_string(&vdata).unwrap());
        let focus: Option<Vec<String>> = std::env::var("EIM_HERO")
            .ok()
            .map(|v| v.split(',').map(|s| s.trim().to_lowercase()).filter(|s| !s.is_empty()).collect());
        // Same rules the roster applies: flags, denylist, and a real decoded
        // card (the WIP heroes in vdata have no card yet and never show).
        let card_of = |h: &HeroInfo| {
            let stem = h.card_code.clone().unwrap_or_else(|| h.code.clone());
            let png = base.join(format!("{stem}.png"));
            (stem, png.exists() && std::fs::metadata(&png).map(|m| m.len() >= 4000).unwrap_or(false))
        };
        let vtext = std::fs::read_to_string(&vdata).unwrap();
        let released: Vec<&HeroInfo> = heroes
            .iter()
            // An in-development hero (shown under "experimental") is checked
            // too when named in EIM_HERO - new kits land there first.
            // Same rule as the roster: in-development heroes with a full kit
            // are playable (Violet, Baba on 2026-10-16).
            .filter(|h| !h.disabled && !HERO_CODE_DENYLIST.contains(&h.code.as_str()))
            .filter(|h| !hero_bound_abilities(&vtext, &h.code).is_empty())
            .filter(|h| card_of(h).1)
            .filter(|h| focus.as_ref().map_or(true, |f| f.contains(&h.code)))
            .collect();
        if let Some(f) = &focus {
            for code in f {
                assert!(heroes.iter().any(|h| &h.code == code), "{code}: not in heroes.vdata at all");
                assert!(released.iter().any(|h| &h.code == code), "{code}: in vdata but the roster hides it (disabled / in development / no abilities bound / no card art yet)");
            }
        }
        let images = crate::vpk::list(helper, pak, Some("panorama/images/heroes/")).expect("list images");
        let sounds = crate::vpk::list(helper, pak, Some("soundevents/")).expect("list soundevents");
        let has = |list: &Vec<String>, rel: &str| list.iter().any(|p| p.eq_ignore_ascii_case(rel));
        let mut problems: Vec<String> = Vec::new();
        println!("{:<14} {:>5} {:>5} {:>6}  card bg name snd vo", "hero", "abil", "icons", "events");
        for h in &released {
            let code = &h.code;
            let (stem, card_ok) = card_of(h);
            let logo = h.name.clone().unwrap_or_else(|| stem.clone());
            let bg_ok = [stem.as_str(), logo.as_str(), code.as_str()]
                .iter()
                .any(|s| has(&images, &format!("panorama/images/heroes/backgrounds/{s}_bg_psd.vtex_c")));
            let name_ok = [logo.as_str(), stem.as_str(), code.as_str()]
                .iter()
                .any(|s| has(&images, &format!("panorama/images/heroes/hero_names/{s}.vsvg_c")));
            let vo_ok = has(&sounds, &format!("soundevents/vo/generated_vo_hero_{code}.vsndevts_c"));
            let cards = match hero_detail_at(&base, helper, pak, code, Some(true)) {
                Ok(c) => c,
                Err(e) => {
                    problems.push(format!("{code}: hero_detail failed: {e}"));
                    println!("{code:<14} detail FAILED: {e}");
                    continue;
                }
            };
            let icons = cards
                .iter()
                .filter(|c| c.icon_path.as_deref().map(|p| std::path::Path::new(p).exists()).unwrap_or(false))
                .count();
            let events: usize = cards.iter().map(|c| c.sounds.len()).sum();
            // Every image the vdata declares (card / critical / gloat / small /
            // minimap) must exist at the compiled name derived from it.
            for (kind, target) in hero_image_targets(&vtext, code) {
                if !has(&images, &target) {
                    problems.push(format!("{code}: declared {kind} image {target} missing"));
                }
            }
            // The "More sounds" file, resolved the way the tab resolves it.
            let snd_rel = hero_sound_relpath(&base, helper, pak, code);
            let snd_ok = has(&sounds, &format!("{snd_rel}_c"));
            println!(
                "{code:<14} {:>5} {:>5} {:>6}  {}    {}  {}    {}   {}",
                cards.len(), icons, events,
                if card_ok { "ok" } else { "--" }, if bg_ok { "ok" } else { "--" },
                if name_ok { "ok" } else { "--" }, if snd_ok { "ok" } else { "--" }, if vo_ok { "ok" } else { "--" }
            );
            if cards.is_empty() { problems.push(format!("{code}: no ability cards")); }
            if icons < cards.len() { problems.push(format!("{code}: {} of {} ability icons missing", cards.len() - icons, cards.len())); }
            if events == 0 { problems.push(format!("{code}: no sound events on any card")); }
            if !card_ok { problems.push(format!("{code}: card portrait missing (stem {stem})")); }
            if !snd_ok { problems.push(format!("{code}: More-sounds file {snd_rel} missing")); }
            if !vo_ok { problems.push(format!("{code}: voice-line file missing")); }
            if !bg_ok { problems.push(format!("{code}: background image missing (soft)")); }
            if !name_ok { problems.push(format!("{code}: name logo missing (soft)")); }
        }
        println!("--- {} hero(s) checked, {} finding(s)", released.len(), problems.len());
        for p in &problems { println!("  {p}"); }
        // Focused runs fail on any hard gap; the all-heroes sweep only reports
        // (a few WIP heroes legitimately lack a logo or background).
        if focus.is_some() {
            let hard: Vec<&String> = problems.iter().filter(|p| !p.ends_with("(soft)")).collect();
            assert!(hard.is_empty(), "hard gaps: {hard:?}");
        }
    }

    #[test]
    #[ignore]
    fn e2e_hero_cards_fold_rules() {
        let helper = r"C:\Users\ethob\Desktop\DeadlockModding\EasyIntroModder\tools\vpk-helper\dist\vpk-helper.exe";
        let pak = r"D:\SteamLibrary\steamapps\common\Deadlock\game\citadel\pak01_dir.vpk";
        if !std::path::Path::new(helper).exists() || !std::path::Path::new(pak).exists() {
            eprintln!("skipping: helper/pak not present");
            return;
        }
        let base = std::env::temp_dir()
            .join("eim_hero_cards_test")
            .join("hero_portraits");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        // Reuse the decompiled vdata/events if the user's cache has them
        // (decompiling heroes.vdata from the pak takes a while).
        if let Some(appdata) = std::env::var_os("APPDATA") {
            let src = std::path::PathBuf::from(appdata)
                .join("com.digiphoenix.deadlock-intro-tool")
                .join("hero_portraits");
            for f in [
                "heroes.vdata",
                "abilities.vdata",
                "hero_sound_files.txt",
                "event_index.json",
            ] {
                let _ = std::fs::copy(src.join(f), base.join(f));
            }
            if src.join("heroevents").is_dir() {
                std::fs::create_dir_all(base.join("heroevents")).unwrap();
                for e in std::fs::read_dir(src.join("heroevents")).unwrap().flatten() {
                    let _ = std::fs::copy(e.path(), base.join("heroevents").join(e.file_name()));
                }
            }
        }
        let card = |code: &str| hero_detail_at(&base, helper, pak, code, Some(true)).unwrap();
        let names = |a: &HeroAbility| {
            a.sounds
                .iter()
                .map(|s| s.event_name.clone())
                .collect::<Vec<_>>()
        };

        // Grey Talon: the gun (Greytalon.Wpn.*) and the landing thud must not
        // ride the Power Jump card - only the jump's own referenced shot stays.
        let orion = card("orion");
        let jump = orion
            .iter()
            .find(|a| a.ability == "ability_power_jump")
            .expect("power jump card");
        let jump_names = names(jump);
        assert!(
            jump_names.contains(&"Orion.Power.Jump.Cast".to_string()),
            "{jump_names:?}"
        );
        // Since the 2026-09/10 patches Power Jump references its OWN shot
        // event; the regular gun shot no longer belongs on this card at all.
        assert!(
            jump_names.contains(&"Greytalon.Power.Jump.Wpn.Fire".to_string()),
            "{jump_names:?}"
        );
        assert!(!jump_names.contains(&"Greytalon.Wpn.Fire".to_string()), "{jump_names:?}");
        for bad in [
            "Greytalon.Wpn.Whizby",
            "Greytalon.Wpn.Reload.Start",
            "Greytalon.Wpn.Zoom.In",
            "GreyTalon.JumpLand",
            "Greytalon.Wpn.Impact",
        ] {
            assert!(
                !jump_names.contains(&bad.to_string()),
                "{bad} leaked onto Power Jump: {jump_names:?}"
            );
        }
        // Charged shot keeps its projectile family (incl. the whizby) and the
        // bare `m_strSound` row has a real label now.
        let shot = orion
            .iter()
            .find(|a| a.ability == "ability_charged_shot")
            .unwrap();
        assert!(names(shot).contains(&"Orion.Charged.Shot.Whizby".to_string()));
        for a in &orion {
            for s in &a.sounds {
                assert!(
                    !s.label.trim().is_empty(),
                    "empty label on {}",
                    s.event_name
                );
            }
        }

        // Billy: the Blasted healing events really do play Rescue Beam's
        // files in the game data - they stay on the card, flagged as shared.
        let billy = card("punkgoat");
        let blasted = billy
            .iter()
            .find(|a| a.ability == "ability_punkgoat_blasted")
            .unwrap();
        let heal = blasted
            .sounds
            .iter()
            .find(|s| s.event_name == "Punkgoat.Blasted.Healing.Active")
            .expect("healing event");
        let note = heal.shared_note.clone().unwrap_or_default();
        assert!(note.contains("Rescue Beam"), "{note}");
        let lp = blasted
            .sounds
            .iter()
            .find(|s| s.event_name == "Punkgoat.Blasted.Lp")
            .unwrap();
        assert!(lp.shared_note.is_none());
        assert_eq!(lp.label, "Ambient Looping");

        // Slork borrows Haze's smoke-bomb files for its invisibility - noted,
        // while its own fathom/ folder (dev name != codename) is not.
        let slork = card("slork");
        let ambush = slork.iter().find(|a| a.slot == 4).unwrap();
        let invis = ambush
            .sounds
            .iter()
            .find(|s| s.event_name == "Slork.Invis.Modifier.Lp")
            .expect("invis lp");
        assert!(
            invis
                .shared_note
                .as_deref()
                .unwrap_or("")
                .contains("sounds/abilities/haze"),
            "{:?}",
            invis.shared_note
        );
        let own = ambush
            .sounds
            .iter()
            .find(|s| s.event_name == "Slork.A4.Ambush.Fire")
            .unwrap();
        assert!(own.shared_note.is_none(), "{:?}", own.shared_note);

        // Infernus: Flame Dash's own footstep (`.Step` reads as foley) stays
        // on the card through the STRONG ability-name key; Werewolf's regular
        // rifle shots leave the Slamfire card (only the ability's own
        // `.Slamfire` shot is vdata-referenced).
        let inferno = card("inferno");
        let dash = inferno.iter().find(|a| a.slot == 2).unwrap();
        assert!(
            names(dash).contains(&"Inferno.FlameDash.Step".to_string()),
            "{:?}",
            names(dash)
        );
        let werewolf = card("werewolf");
        let slam = werewolf
            .iter()
            .find(|a| a.ability == "ability_werewolf_unloadgun")
            .unwrap();
        let slam_names = names(slam);
        assert!(slam_names.contains(&"Werewolf.Wpn.Rifle.Fire.Slamfire".to_string()));
        assert!(
            !slam_names.contains(&"Werewolf.Wpn.Rifle.Fire.Main".to_string()),
            "{slam_names:?}"
        );

        // Nano's cat form keeps its movement foley (claimed by the Calico.Ava
        // family, not the weak name signal).
        let nano = card("nano");
        let cat = nano
            .iter()
            .find(|a| a.ability == "ability_nano_catform")
            .unwrap();
        assert!(names(cat).contains(&"Calico.Ava.Footstep".to_string()));
        eprintln!("hero cards OK (orion/punkgoat/slork/nano)");
        // EIM_ALL_HEROES=1: rebuild every hero's card set into the scratch
        // cache (detail_v8_<code>.json) for an offline diff against the old
        // rules - a review aid, nothing is asserted.
        if std::env::var_os("EIM_ALL_HEROES").is_some() {
            let heroes = std::fs::read_to_string(base.join("heroes.vdata")).unwrap_or_default();
            let mut codes: Vec<String> = heroes
                .lines()
                .filter_map(|l| {
                    let t = l.trim();
                    let k = t.strip_suffix('=')?.trim();
                    let c = k.strip_prefix("hero_")?;
                    (l.starts_with('\t')
                        && !l.starts_with("\t\t")
                        && c.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '_'))
                    .then(|| c.to_string())
                })
                .collect();
            codes.sort();
            codes.dedup();
            let mut n = 0;
            for c in &codes {
                if hero_detail_at(&base, helper, pak, c, Some(true))
                    .map(|v| !v.is_empty())
                    .unwrap_or(false)
                {
                    n += 1;
                }
            }
            eprintln!(
                "dumped {n}/{} hero card sets into {}",
                codes.len(),
                base.display()
            );
        }
    }

    #[test]
    fn sound_inventory_reads_every_array_and_reports_missing() {
        let root = std::env::temp_dir().join("eim_sound_inventory_test");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("soundevents/ambience")).unwrap();
        let hdr = "<!-- kv3 encoding:text:version{x} format:generic:version{y} -->\n";
        std::fs::write(
            root.join("soundevents/powerups.vsndevts"),
            format!("{hdr}{{\n\tPowerup.Punchable.Souls = \n\t{{\n\t\tvsnd_files = \"a.vsnd\"\n\t\ttrack_2.track_vsnd_files = \n\t\t[\n\t\t\t\"b.vsnd\",\n\t\t\t\"c.vsnd\",\n\t\t]\n\t}}\n\tEmpty.Pool = \n\t{{\n\t\tvsnd_files = \n\t\t[\n\t\t]\n\t}}\n}}\n"),
        )
        .unwrap();
        std::fs::write(
            root.join("soundevents/ambience/ambience_hideout.vsndevts"),
            format!("{hdr}{{\n\tAmb.Hideout.Fireplace = \n\t{{\n\t\tvsnd_files_close = \"close.vsnd\"\n\t\tvsnd_files_far = \"far.vsnd\"\n\t}}\n}}\n"),
        )
        .unwrap();
        let inv = sound_inventory_at(
            &root,
            &[
                "soundevents/powerups.vsndevts".to_string(),
                "soundevents/ambience/ambience_hideout.vsndevts".to_string(),
                "soundevents/not_there.vsndevts".to_string(),
            ],
        );
        let keys: Vec<String> = inv
            .events
            .iter()
            .map(|e| format!("{}::{}::{}={}/{}", e.events_relpath, e.event_name, e.array_key, e.stock_entry, e.entry_count))
            .collect();
        assert_eq!(
            keys,
            vec![
                "soundevents/powerups.vsndevts::Powerup.Punchable.Souls::vsnd_files=a.vsnd/1",
                "soundevents/powerups.vsndevts::Powerup.Punchable.Souls::track_2.track_vsnd_files=b.vsnd/2",
                "soundevents/ambience/ambience_hideout.vsndevts::Amb.Hideout.Fireplace::vsnd_files_close=close.vsnd/1",
                "soundevents/ambience/ambience_hideout.vsndevts::Amb.Hideout.Fireplace::vsnd_files_far=far.vsnd/1",
            ]
        );
        assert_eq!(inv.missing, vec!["soundevents/not_there.vsndevts"]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn write_baseline_file_validates_and_pretty_prints() {
        let dir = std::env::temp_dir().join("eim_baseline_writer_test");
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("nested").join("soundBaseline.json");
        assert!(write_baseline_file(&path, "not json").is_err());
        assert!(write_baseline_file(&path, "{\"version\":1}").is_err());
        assert!(write_baseline_file(&path, "{\"version\":1,\"entries\":[{\"key\":\"x\"}]}").is_err());
        assert!(write_baseline_file(&path, "{\"entries\":[]}").is_err());
        let n = write_baseline_file(
            &path,
            "{\"version\":1,\"entries\":[{\"key\":\"soundevents/a.vsndevts::E::vsnd_files\",\"group\":\"mapsfx\",\"label\":\"Box\"}]}",
        )
        .unwrap();
        assert_eq!(n, 1);
        let written = std::fs::read_to_string(&path).unwrap();
        assert!(written.ends_with("\n"));
        assert!(written.contains("\n  \"entries\": [\n"), "{written}");
        let back: serde_json::Value = serde_json::from_str(&written).unwrap();
        assert_eq!(back["entries"][0]["label"], "Box");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Real-data inventory of the app's vanilla cache (needs a prior "Fix for
    /// new patch" / refresh so the files exist).
    ///   cargo test -p app --lib -- --ignored e2e_sound_inventory --nocapture
    #[test]
    #[ignore]
    fn e2e_sound_inventory_real_vanilla() {
        let Some(appdata) = std::env::var_os("APPDATA") else { return };
        let root = std::path::PathBuf::from(appdata)
            .join("com.digiphoenix.deadlock-intro-tool")
            .join("vanilla");
        if !root.join("soundevents/powerups.vsndevts").exists() {
            eprintln!("skipping: vanilla cache not present");
            return;
        }
        let mut files = Vec::new();
        fn walk(dir: &std::path::Path, base: &std::path::Path, out: &mut Vec<String>) {
            for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, base, out);
                } else if p.extension().map(|x| x == "vsndevts").unwrap_or(false) {
                    let rel = p.strip_prefix(base).unwrap().to_string_lossy().replace('\\', "/");
                    if !rel.starts_with("soundevents/hero/") && !rel.starts_with("soundevents/vo/") {
                        out.push(rel);
                    }
                }
            }
        }
        walk(&root.join("soundevents"), &root, &mut files);
        files.sort();
        let inv = sound_inventory_at(&root, &files);
        eprintln!("{} files -> {} sound arrays ({} missing)", files.len(), inv.events.len(), inv.missing.len());
        assert!(inv.events.len() >= 900, "{}", inv.events.len());
        let has = |ev: &str, key: &str| inv.events.iter().any(|e| e.event_name == ev && e.array_key == key);
        assert!(has("Powerup.Punchable.Souls", "track_2.track_vsnd_files"));
        assert!(has("Amb.Hideout.Fireplace", "vsnd_files_close"));
        assert!(has("Glass.Break", "vsnd_files"));
        assert!(has("Powerup.Pickup.Spirit", "vsnd_files"));
    }

    #[test]
    fn hero_image_stem_comes_from_card_code() {
        // Grey Talon: vdata codename `orion`, image assets `archer_*`. The
        // card code from m_strIconHeroCard is what the image paths must use.
        let vdata = concat!(
            "\thero_orion = \n\t{\n",
            "\t\tm_strIconHeroCard = panorama:\"file://{images}/heroes/archer_card.psd\"\n",
            "\t}\n",
            "\thero_bebop = \n\t{\n",
            "\t\tm_strIconHeroCard = panorama:\"file://{images}/heroes/bebop_card.psd\"\n",
            "\t}\n",
        );
        let heroes = parse_heroes_vdata(vdata);
        let stem_of = |code: &str| {
            heroes
                .iter()
                .find(|h| h.code == code)
                .and_then(|h| h.card_code.clone())
                .unwrap_or_else(|| code.to_string())
        };
        assert_eq!(stem_of("orion"), "archer");
        assert_eq!(stem_of("bebop"), "bebop");
        assert_eq!(stem_of("nocard"), "nocard"); // fallback = codename
    }

    #[test]
    fn hero_model_path_finds_only_its_hero() {
        let vdata = concat!(
            "\thero_atlas = \n\t{\n",
            "\t\tm_strModelName = resource_name:\"models/heroes_wip/abrams/abrams.vmdl\"\n",
            "\t}\n",
            "\thero_inferno = \n\t{\n",
            "\t\tm_strModelName = resource_name:\"models/heroes_wip/inferno/inferno.vmdl\"\n",
            "\t}\n",
        );
        assert_eq!(
            hero_model_path(vdata, "atlas").as_deref(),
            Some("models/heroes_wip/abrams/abrams.vmdl")
        );
        assert_eq!(
            hero_model_path(vdata, "inferno").as_deref(),
            Some("models/heroes_wip/inferno/inferno.vmdl")
        );
        // Unknown hero, and a prefix that must not match hero_infernale-style keys.
        assert_eq!(hero_model_path(vdata, "nope"), None);
        assert_eq!(hero_model_path(vdata, "infern"), None);
    }

    #[test]
    fn gamebanana_ref_parsing() {
        assert_eq!(parse_gamebanana_ref("623518"), Some(("Mod".into(), 623518)));
        assert_eq!(
            parse_gamebanana_ref("https://gamebanana.com/mods/623518"),
            Some(("Mod".into(), 623518))
        );
        assert_eq!(
            parse_gamebanana_ref("  gamebanana.com/mods/623518?tab=files  "),
            Some(("Mod".into(), 623518))
        );
        assert_eq!(
            parse_gamebanana_ref("https://gamebanana.com/sounds/87058"),
            Some(("Sound".into(), 87058))
        );
        assert_eq!(parse_gamebanana_ref("https://gamebanana.com/tools/20646"), None);
        assert_eq!(parse_gamebanana_ref("not a url"), None);
        assert_eq!(parse_gamebanana_ref("https://gamebanana.com/mods/"), None);
    }

    #[test]
    fn file_md5_via_certutil() {
        let tmp = std::env::temp_dir().join("eim_md5_test.txt");
        std::fs::write(&tmp, "hello").unwrap();
        assert_eq!(
            file_md5(&tmp.to_string_lossy()),
            Some("5d41402abc4b2a76b9719d911017c592".into())
        );
        let _ = std::fs::remove_file(&tmp);
        assert_eq!(file_md5("C:/nope/does_not_exist.vpk"), None);
    }

    /// Live API hit (network): `cargo test -p app --lib -- --ignored live_gamebanana`.
    #[test]
    #[ignore]
    fn live_gamebanana_mod_info() {
        let info = tauri::async_runtime::block_on(gamebanana_mod_info(
            "https://gamebanana.com/mods/623518".into(),
            None,
        ))
        .expect("fetch should succeed");
        assert_eq!(info.mod_id, 623518);
        assert!(!info.name.is_empty());
        assert!(!info.author.is_empty());
        assert!(!info.credits.is_empty(), "this mod's page lists credits");
        assert!(!info.md5_verified);
    }

    /// Live API hit (network): feed browse + scoped search + file listing.
    #[test]
    #[ignore]
    fn live_gamebanana_search_and_files() {
        let feed = tauri::async_runtime::block_on(gamebanana_search(String::new(), 1, None, None, None))
            .expect("feed should load");
        assert!(feed.items.len() >= 10, "the Deadlock feed has pages of mods");
        assert!(!feed.is_complete);
        assert!(feed.items.iter().any(|i| !i.thumb_url.is_empty()));

        let by_dl = tauri::async_runtime::block_on(gamebanana_search(
            String::new(),
            1,
            Some("downloads".into()),
            None,
            None,
        ))
        .expect("sorted feed should load");
        assert!(by_dl.items.len() >= 10);
        assert_ne!(
            by_dl.items[0].mod_id, feed.items[0].mod_id,
            "most-downloaded should differ from the default feed's first item"
        );

        let hits = tauri::async_runtime::block_on(gamebanana_search("music".into(), 1, None, None, None))
            .expect("search should load");
        assert!(!hits.items.is_empty(), "searching music finds sound mods");

        // The Sound submission type: Deadlock's dedicated sound-mod section.
        let sounds = tauri::async_runtime::block_on(gamebanana_search(
            "abrams".into(),
            1,
            None,
            Some("Sound".into()),
            None,
        ))
        .expect("sound search should load");
        assert!(!sounds.items.is_empty(), "hero-name sound search finds sounds");
        assert!(sounds.items.iter().all(|i| i.model == "Sound"));
        assert!(sounds.items[0].page_url.contains("/sounds/"));
        assert!(
            sounds.items.iter().any(|i| i.audio_url.starts_with("https://")),
            "sound submissions host preview MP3s"
        );

        // Search-time sorts ride the endpoint's own orders (popularity/date).
        let by_new = tauri::async_runtime::block_on(gamebanana_search(
            "abrams".into(),
            1,
            Some("new".into()),
            Some("Sound".into()),
            None,
        ))
        .expect("date-ordered search should load");
        assert!(!by_new.items.is_empty());

        // Hero categories: Mod searches carry the hero subcategory ("Skins ·
        // Drifter"), and browsing by that category id filters server-side.
        let hero = tauri::async_runtime::block_on(gamebanana_search(
            "drifter".into(),
            1,
            None,
            None,
            None,
        ))
        .expect("hero search should load");
        let carded = hero
            .items
            .iter()
            .find(|i| i.sub_category.eq_ignore_ascii_case("drifter") && i.sub_category_id > 0)
            .expect("a drifter-categorized mod with a category id");
        let in_cat = tauri::async_runtime::block_on(gamebanana_search(
            String::new(),
            1,
            None,
            None,
            Some(carded.sub_category_id),
        ))
        .expect("category browse should load");
        assert!(!in_cat.items.is_empty());
        assert!(
            in_cat.items.iter().all(|i| i.sub_category.eq_ignore_ascii_case("drifter")),
            "category browse stays inside the hero's category"
        );

        // Category chips: both submission types list their root categories.
        let mod_cats = tauri::async_runtime::block_on(gamebanana_categories(None))
            .expect("mod categories should load");
        assert!(mod_cats.iter().any(|c| c.name == "Skins"));
        let sound_cats =
            tauri::async_runtime::block_on(gamebanana_categories(Some("Sound".into())))
                .expect("sound categories should load");
        assert!(sound_cats.iter().any(|c| c.name == "In-Game Music"));

        let files = tauri::async_runtime::block_on(gamebanana_files(623518, None))
            .expect("files should load");
        assert!(!files.is_empty());
        assert!(files[0].download_url.starts_with("https://"));

        let sfiles = tauri::async_runtime::block_on(gamebanana_files(
            sounds.items[0].mod_id,
            Some("Sound".into()),
        ))
        .expect("sound files should load");
        assert!(!sfiles.is_empty(), "sound submissions ship files too");
    }

    /// Real-file smoke test of every archive format the import flow accepts.
    /// Ignored by default: builds a .7z + .zip on the fly, and reads a real
    /// downloaded .rar (rars can't be created locally) - run with
    /// `cargo test -p app --lib -- --ignored extract_archive_formats`.
    #[test]
    #[ignore]
    fn extract_archive_formats() {
        let root = std::env::temp_dir().join("eim_extract_archive_test");
        let _ = std::fs::remove_dir_all(&root);
        let payload = root.join("payload");
        std::fs::create_dir_all(&payload).unwrap();
        std::fs::write(payload.join("test_pak_dir.vpk"), b"not a real pak").unwrap();

        // .7z: round-trip through our own compressor.
        let seven = root.join("mod.7z");
        sevenz_rust2::compress_to_path(&payload, &seven).unwrap();
        let out7 = root.join("out7");
        extract_archive(&seven, &out7).unwrap();
        let mut vpks = Vec::new();
        find_dir_vpks(&out7, &mut vpks);
        assert_eq!(vpks.len(), 1, "7z should yield the vpk: {vpks:?}");

        // .zip: created by bsdtar (-a picks the format from the name).
        let zip = root.join("mod.zip");
        let ok = std::process::Command::new("tar")
            .args(["-a", "-cf"])
            .arg(&zip)
            .arg("-C")
            .arg(&payload)
            .arg("test_pak_dir.vpk")
            .status()
            .unwrap()
            .success();
        assert!(ok, "tar -a -cf failed");
        let outz = root.join("outz");
        std::fs::create_dir_all(&outz).unwrap();
        extract_archive(&zip, &outz).unwrap();
        let mut vpks = Vec::new();
        find_dir_vpks(&outz, &mut vpks);
        assert_eq!(vpks.len(), 1, "zip should yield the vpk: {vpks:?}");

        // .rar: a real GameBanana mod download (has a pak01_dir.vpk inside a
        // subfolder, so path handling is covered too), if present locally.
        let rar = std::path::Path::new(r"D:\Downloads 2.0\deltarune_sounds_billy.rar");
        if rar.exists() {
            let outr = root.join("outr");
            std::fs::create_dir_all(&outr).unwrap();
            extract_archive(rar, &outr).unwrap();
            let mut vpks = Vec::new();
            find_dir_vpks(&outr, &mut vpks);
            assert_eq!(vpks.len(), 1, "rar should yield the vpk: {vpks:?}");
            println!("rar contents: {vpks:?}");
        } else {
            println!("no local rar sample - skipped the .rar leg");
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Infernus regression (GameBanana: "the Textures tab disappears for
    /// Infernus"): his vdata model lives in heroes_wip/inferno/ but the
    /// materials in heroes_staging/inferno_v4/materials/ - the model dir
    /// listing finds nothing, the vmdl_c's own references find the skins.
    /// Runs against the real game pak; ignored by default.
    #[test]
    #[ignore]
    fn e2e_infernus_materials_come_from_the_model_refs() {
        let helper = r"C:\Users\ethob\Desktop\DeadlockModding\EasyIntroModder\tools\vpk-helper\dist\vpk-helper.exe";
        let pak = r"D:\SteamLibrary\steamapps\common\Deadlock\game\citadel\pak01_dir.vpk";
        if !std::path::Path::new(helper).exists() || !std::path::Path::new(pak).exists() {
            eprintln!("helper or pak missing - skipping");
            return;
        }
        let tmp = std::env::temp_dir().join("eim_inferno_mats");
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        let out = tmp.join("inferno.vmdl_c");
        crate::vpk::extract(helper, pak, "models/heroes_wip/inferno/inferno.vmdl_c", &out.to_string_lossy())
            .expect("extract");
        let refs: Vec<String> = crate::models::scan_vmdl_material_refs(&std::fs::read(&out).unwrap())
            .into_iter()
            .filter(|r| r.starts_with("models/") && r.ends_with(".vmat"))
            .collect();
        eprintln!("inferno refs: {refs:?}");
        assert!(
            refs.iter().any(|r| r == "models/heroes_staging/inferno_v4/materials/inferno_body.vmat"),
            "the body skin must come from the model's references"
        );
        // And the naive "next to the model" dir really is empty - the bug.
        let naive = crate::vpk::list(helper, pak, Some("models/heroes_wip/inferno/materials/")).unwrap();
        assert!(naive.iter().all(|p| !p.ends_with(".vmat_c")), "if this fires, Valve moved the materials back");
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn urlencode_and_vpk_part_filter() {
        assert_eq!(gb_urlencode("crazy frog + rem"), "crazy%20frog%20%2B%20rem");
        let dir = std::env::temp_dir().join("eim_vpk_scan_test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        for f in ["pak01_dir.vpk", "pak01_000.vpk", "sub/loose.vpk", "readme.txt"] {
            std::fs::write(dir.join(f), "x").unwrap();
        }
        let mut found = Vec::new();
        find_dir_vpks(&dir, &mut found);
        found.sort();
        assert_eq!(found.len(), 2, "dir vpk + loose vpk, no numbered part: {found:?}");
        assert!(found[0].ends_with("pak01_dir.vpk"));
        assert!(found[1].ends_with("loose.vpk"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod setup_validation_tests {
    use super::*;
    use std::path::{Path, PathBuf};

    /// A fake Deadlock install with the layout the resolvers walk.
    fn fake_install(tag: &str) -> PathBuf {
        let base = std::env::temp_dir().join(format!("eim_setup_{tag}"));
        let _ = std::fs::remove_dir_all(&base);
        let root = base.join("SteamLibrary/steamapps/common/Deadlock");
        std::fs::create_dir_all(root.join("game/citadel")).unwrap();
        std::fs::create_dir_all(root.join("game/bin/win64")).unwrap();
        std::fs::write(root.join("game/citadel/gameinfo.gi"), "x").unwrap();
        std::fs::write(root.join("game/citadel/pak01_dir.vpk"), "x").unwrap();
        std::fs::write(root.join("game/citadel/pak01_000.vpk"), "x").unwrap();
        std::fs::write(root.join("game/bin/win64/deadlock.exe"), "x").unwrap();
        root
    }

    /// The reporter's case: a folder (even game/bin/win64) pasted into the
    /// Game pak box must resolve to the real pak01_dir.vpk; so must a chunk
    /// file, the pak itself, and a typo'd name next to it.
    #[test]
    fn pak_resolves_from_anywhere_inside_the_install() {
        let root = fake_install("pak");
        let pak = root.join("game/citadel/pak01_dir.vpk");
        for input in [
            root.clone(),
            root.join("game"),
            root.join("game/citadel"),
            root.join("game/bin/win64"),
            root.join("game/citadel/pak01_000.vpk"),
            root.join("game/citadel/pak01_dir.vpk"),
            root.join("game/citadel/pak01_dir.vpk.typo"),
        ] {
            assert_eq!(
                resolve_pak_file(&input).as_deref(),
                Some(pak.as_path()),
                "input {}",
                input.display()
            );
        }
        assert_eq!(resolve_pak_file(&std::env::temp_dir().join("eim_nope_xyz")), None);
        let _ = std::fs::remove_dir_all(std::env::temp_dir().join("eim_setup_pak"));
    }

    #[test]
    fn addons_resolves_from_install_or_pak() {
        let root = fake_install("addons");
        let addons = root.join("game/citadel/addons");
        let pak = root.join("game/citadel/pak01_dir.vpk");
        assert_eq!(resolve_addons_dir(&root, None).as_deref(), Some(addons.as_path()));
        assert_eq!(
            resolve_addons_dir(&root.join("game/bin/win64"), None).as_deref(),
            Some(addons.as_path())
        );
        // Not created yet on a fresh install - still the canonical answer.
        assert_eq!(resolve_addons_dir(&addons, None).as_deref(), Some(addons.as_path()));
        // Nothing typed: derive it from the pak.
        assert_eq!(resolve_addons_dir(Path::new(""), Some(&pak)).as_deref(), Some(addons.as_path()));
        let _ = std::fs::remove_dir_all(std::env::temp_dir().join("eim_setup_addons"));
    }

    /// The exact shape of the support case: a folder in Game pak, disk paths
    /// in Addon name and Sound folder, addons empty. Every one must come back
    /// with a reason AND the corrected value the frontend applies.
    #[test]
    fn validate_setup_repairs_the_reporter_config() {
        let root = fake_install("validate");
        let pak = root.join("game/citadel/pak01_dir.vpk");
        let addons = root.join("game/citadel/addons");
        let win64 = root.join("game/bin/win64");
        let res = validate_setup(SetupPaths {
            csdk_root: String::new(),
            addon_name: win64.to_string_lossy().into_owned(),
            vpk_helper_path: String::new(),
            deadlock_pak: win64.to_string_lossy().into_owned(),
            addons_dir: String::new(),
            sound_folder: win64.to_string_lossy().into_owned(),
            vanilla_root: String::new(),
        });
        assert!(!res.deadlock_pak.ok);
        assert!(res.deadlock_pak.reason.as_deref().unwrap_or("").contains("folder"), "{res:?}");
        assert_eq!(res.deadlock_pak.fix.as_deref(), Some(slash(&pak).as_str()));
        assert_eq!(res.addons_dir.fix.as_deref(), Some(slash(&addons).as_str()));
        assert_eq!(res.addon_name.fix.as_deref(), Some(DEFAULT_ADDON_NAME));
        assert_eq!(res.sound_folder.fix.as_deref(), Some(DEFAULT_SOUND_FOLDER));
        assert!(!res.events.ok && res.events.reason.as_deref().unwrap_or("").contains("Refresh"));

        // Quoted pak path (pasted from Explorer's "Copy as path") - fixable.
        let quoted = validate_setup(SetupPaths {
            deadlock_pak: format!("\"{}\"", pak.display()),
            ..Default::default()
        });
        assert!(!quoted.deadlock_pak.ok);
        assert_eq!(quoted.deadlock_pak.fix.as_deref(), Some(slash(&pak).as_str()));

        // A correct setup passes, including the not-yet-created addons dir.
        let good = validate_setup(SetupPaths {
            addon_name: DEFAULT_ADDON_NAME.into(),
            deadlock_pak: slash(&pak),
            addons_dir: slash(&addons),
            sound_folder: DEFAULT_SOUND_FOLDER.into(),
            ..Default::default()
        });
        assert!(good.deadlock_pak.ok, "{good:?}");
        assert!(good.addons_dir.ok, "{good:?}");
        assert!(good.addon_name.ok && good.sound_folder.ok);
        let _ = std::fs::remove_dir_all(std::env::temp_dir().join("eim_setup_validate"));
    }
}

#[cfg(test)]
mod poster_sheet_tests {
    use super::vmat_color_ref;

    /// The hideout painting sheets are MODEL materials - their color ref
    /// lives under models/, and rejecting it broke every hideout sheet
    /// ("no color texture in models/hideout/..." - a real report).
    #[test]
    fn color_ref_accepts_model_materials() {
        let hideout =
            "\t\"TextureColor1\"\t\"models/hideout/materials/hideout_portraits_color.png\"\n";
        assert_eq!(
            vmat_color_ref(hideout).as_deref(),
            Some("models/hideout/materials/hideout_portraits_color.png")
        );
        let overlay = "\t\"TextureColor\"\t\"materials/overlays/x_color.png\"\n";
        assert_eq!(vmat_color_ref(overlay).as_deref(), Some("materials/overlays/x_color.png"));
        // Constant-vector colors are not textures.
        assert_eq!(vmat_color_ref("\t\"TextureColor1\"\t\"[1.0 1.0 1.0 0.0]\"\n"), None);
    }
}
