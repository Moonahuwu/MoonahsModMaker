//! Installed paks that hide new game sounds.
//!
//! A mod pak that ships its own copy of a shared sound event file (music,
//! gameplay, ui, a hero's file...) replaces the game's copy wholesale. After a
//! game update the game's file gains events, but the pak still carries the
//! copy it was built from, so every event the update added plays nothing.
//! 2026-12-12 report: after the 6913 winter update the Christmas music, the
//! hideout train, the presents and the new UI sounds were all silent because
//! an October build in pak02 shipped 44 sound event files.
//!
//! For each sound event file, the copy the game actually loads is the one in
//! the LOWEST-numbered addon pak that ships it (pak01 beats pak02). That copy's
//! event names are compared with the game's own file: events the game has and
//! the loaded copy lacks are hidden. Decompiles are cached per game build and
//! per pak file (len + mtime), so only the first scan after an update or an
//! install pays for them.

use serde::Serialize;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StaleSounds {
    /// Addon paks looked at (every `pakNN_dir.vpk` in the mounted folder).
    pub checked_paks: u32,
    /// Game events hidden across every pak.
    pub hidden_total: u32,
    /// Paks whose loaded copies hide at least one game event, by slot.
    pub paks: Vec<StalePak>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StalePak {
    pub slot: u32,
    pub file_name: String,
    pub hidden_total: u32,
    pub files: Vec<StaleFile>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StaleFile {
    /// e.g. `soundevents/music.vsndevts`.
    pub path: String,
    pub hidden: u32,
    /// A few of the hidden event names, for the details list.
    pub examples: Vec<String>,
}

/// Top-level event names of a decompiled `.vsndevts` (KV3 text): the keys of
/// the root object. Braces and brackets are counted outside strings; the
/// `<!-- kv3 ... -->` header (which contains braces) is skipped.
pub fn event_names(text: &str) -> HashSet<String> {
    let mut out = HashSet::new();
    let mut depth: i32 = 0;
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with("<!--") {
            continue;
        }
        if depth == 1 {
            if let Some((key, rest)) = t.split_once('=') {
                let key = key.trim().trim_matches('"');
                let rest = rest.trim();
                if !key.is_empty()
                    && (rest.is_empty() || rest.starts_with('{'))
                    && key.chars().all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c))
                {
                    out.insert(key.to_string());
                }
            }
        }
        let mut in_str = false;
        let mut prev = '\0';
        for c in t.chars() {
            if c == '"' && prev != '\\' {
                in_str = !in_str;
            } else if !in_str {
                match c {
                    '{' | '[' => depth += 1,
                    '}' | ']' => depth -= 1,
                    _ => {}
                }
            }
            prev = c;
        }
    }
    out
}

/// The `soundevents/...vsndevts` files under a decompiled tree, as
/// `soundevents/...` relative paths with forward slashes.
fn sound_files(root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let base = root.join("soundevents");
    let mut stack = vec![base];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|x| x == "vsndevts") {
                if let Ok(rel) = p.strip_prefix(root) {
                    out.push(rel.to_string_lossy().replace('\\', "/"));
                }
            }
        }
    }
    out.sort();
    out
}

fn fnv(s: &str) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

fn file_stamp(p: &Path) -> Option<String> {
    let m = std::fs::metadata(p).ok()?;
    let mtime = m
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    Some(format!("{}|{}", m.len(), mtime))
}

/// Decompile every sound event file of `vpk` into `dir` once; later calls
/// reuse it (a `.done` marker is written only after a complete run).
fn ensure_decompiled(helper: &str, vpk: &Path, dir: &Path) -> Result<(), String> {
    let done = dir.join(".done");
    if done.exists() {
        return Ok(());
    }
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    crate::vpk::decompile_all_under(helper, &vpk.to_string_lossy(), &dir.to_string_lossy(), "soundevents/")
        .map_err(|e| format!("{}: {e}", vpk.display()))?;
    std::fs::write(&done, b"").map_err(|e| e.to_string())
}

/// Every addon pak in `dir` that occupies a slot, ordered the way the game
/// prioritises them (lower slot first; same slot by name).
fn addon_paks(dir: &Path) -> Vec<(u32, String, PathBuf)> {
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if let Some(slot) = crate::install::slot_of(&name) {
                if e.path().is_file() {
                    out.push((slot, name, e.path()));
                }
            }
        }
    }
    out.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
    out
}

/// The core comparison, separated from the decompiling so it can be tested:
/// `paks` = (slot, file name, decompiled tree) in priority order, `game` = the
/// decompiled game tree.
pub fn compare(paks: &[(u32, String, PathBuf)], game: &Path) -> StaleSounds {
    // The copy the game loads for each file: the first (highest-priority) pak.
    let mut winner: BTreeMap<String, usize> = BTreeMap::new();
    for (i, (_, _, tree)) in paks.iter().enumerate() {
        for rel in sound_files(tree) {
            winner.entry(rel).or_insert(i);
        }
    }
    let mut per_pak: BTreeMap<usize, Vec<StaleFile>> = BTreeMap::new();
    for (rel, i) in &winner {
        let Ok(game_text) = std::fs::read_to_string(game.join(rel)) else { continue };
        let Ok(pak_text) = std::fs::read_to_string(paks[*i].2.join(rel)) else { continue };
        let theirs = event_names(&pak_text);
        let mut hidden: Vec<String> = event_names(&game_text).difference(&theirs).cloned().collect();
        if hidden.is_empty() {
            continue;
        }
        hidden.sort();
        per_pak.entry(*i).or_default().push(StaleFile {
            path: rel.clone(),
            hidden: hidden.len() as u32,
            examples: hidden.into_iter().take(5).collect(),
        });
    }
    let mut out = StaleSounds { checked_paks: paks.len() as u32, ..Default::default() };
    for (i, mut files) in per_pak {
        files.sort_by(|a, b| b.hidden.cmp(&a.hidden).then(a.path.cmp(&b.path)));
        let total: u32 = files.iter().map(|f| f.hidden).sum();
        out.hidden_total += total;
        out.paks.push(StalePak { slot: paks[i].0, file_name: paks[i].1.clone(), hidden_total: total, files });
    }
    out
}

/// Scan the mounted addons folder against the live game pak. `cache_root` is
/// an app-data folder this module owns.
pub fn scan(addons_dir: &Path, helper: &str, game_pak: &Path, cache_root: &Path) -> Result<StaleSounds, String> {
    let (dir, _) = crate::install::mounted_addons_dir(addons_dir);
    let game_stamp = file_stamp(game_pak).ok_or_else(|| format!("game pak not found: {}", game_pak.display()))?;
    let game_dir = cache_root.join(format!("game_{}", fnv(&game_stamp)));
    ensure_decompiled(helper, game_pak, &game_dir)?;

    let mut keep: HashSet<PathBuf> = HashSet::from([game_dir.clone()]);
    let mut trees = Vec::new();
    for (slot, name, path) in addon_paks(&dir) {
        let Some(stamp) = file_stamp(&path) else { continue };
        let tree = cache_root.join(format!("pak_{}", fnv(&format!("{}|{stamp}", path.display()))));
        // A pak the helper cannot read is skipped, not fatal: one broken file
        // must not hide the warning for the others.
        if ensure_decompiled(helper, &path, &tree).is_err() {
            continue;
        }
        keep.insert(tree.clone());
        trees.push((slot, name, tree));
    }
    // Drop caches of game builds and pak versions that are gone.
    if let Ok(rd) = std::fs::read_dir(cache_root) {
        for e in rd.flatten() {
            if e.path().is_dir() && !keep.contains(&e.path()) {
                let _ = std::fs::remove_dir_all(e.path());
            }
        }
    }
    Ok(compare(&trees, &game_dir))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = "<!-- kv3 encoding:text:version{e21c7f3c-8a33-41c5-9977-a76d3a32aa0d} format:generic:version{7412167c-06e9-4698-aff2-e63eb59037e7} -->\n";

    fn events_file(names: &[&str]) -> String {
        let mut s = format!("{HEADER}{{\n");
        for n in names {
            s.push_str(&format!(
                "\t{n} = \n\t{{\n\t\ttype = \"csgo_mega\"\n\t\tvsnd_files = \n\t\t[\n\t\t\t\"sounds/a{{b}}.vsnd\",\n\t\t]\n\t\tnested = \n\t\t{{\n\t\t\tinner = 1\n\t\t}}\n\t}}\n"
            ));
        }
        s.push_str("}\n");
        s
    }

    #[test]
    fn event_names_reads_only_top_level_keys() {
        let names = event_names(&events_file(&["Music.Hideout.Xmas", "UI.Click"]));
        let mut v: Vec<_> = names.into_iter().collect();
        v.sort();
        assert_eq!(v, vec!["Music.Hideout.Xmas".to_string(), "UI.Click".to_string()]);
    }

    fn write(root: &Path, rel: &str, text: &str) {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    /// The lowest slot's copy is the one the game loads: a stale pak02 copy
    /// hides events, but not where a fresh pak01 ships the same file.
    #[test]
    fn compare_blames_the_copy_the_game_loads() {
        let root = std::env::temp_dir().join(format!("eim_stale_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (game, p1, p2) = (root.join("game"), root.join("p1"), root.join("p2"));
        write(&game, "soundevents/music.vsndevts", &events_file(&["Music.Old", "Music.Hideout.Xmas", "Music.Title.Xmas"]));
        write(&game, "soundevents/ui.vsndevts", &events_file(&["UI.Old", "UI.Xmas.Achievement"]));
        write(&game, "soundevents/world.vsndevts", &events_file(&["World.Old"]));
        // pak01: a fresh build that ships music only (all game events + one of its own).
        write(&p1, "soundevents/music.vsndevts", &events_file(&["Music.Old", "Music.Hideout.Xmas", "Music.Title.Xmas", "Music.Mine"]));
        // pak02: an old build with stale music + ui, and an up-to-date world.
        write(&p2, "soundevents/music.vsndevts", &events_file(&["Music.Old"]));
        write(&p2, "soundevents/ui.vsndevts", &events_file(&["UI.Old"]));
        write(&p2, "soundevents/world.vsndevts", &events_file(&["World.Old"]));
        // A mod-only file the game does not have is ignored.
        write(&p2, "soundevents/mymod.vsndevts", &events_file(&["Mod.Thing"]));
        let paks = vec![(1, "pak01_dir.vpk".to_string(), p1), (2, "pak02_dir.vpk".to_string(), p2)];
        let r = compare(&paks, &game);
        assert_eq!(r.checked_paks, 2);
        assert_eq!(r.hidden_total, 1, "{r:?}");
        assert_eq!(r.paks.len(), 1);
        assert_eq!(r.paks[0].slot, 2);
        assert_eq!(r.paks[0].files.len(), 1);
        assert_eq!(r.paks[0].files[0].path, "soundevents/ui.vsndevts");
        assert_eq!(r.paks[0].files[0].examples, vec!["UI.Xmas.Achievement".to_string()]);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Against the real install: prints what the user's addons hide (local only).
    #[test]
    #[ignore]
    fn e2e_stale_addon_sounds_live() {
        // EIM_ADDONS points the scan at another folder (a before/after test copy).
        let addons_s = std::env::var("EIM_ADDONS")
            .unwrap_or_else(|_| r"D:\SteamLibrary\steamapps\common\Deadlock\game\citadel\addons".to_string());
        let addons = Path::new(&addons_s);
        let pak = Path::new(r"D:\SteamLibrary\steamapps\common\Deadlock\game\citadel\pak01_dir.vpk");
        let helper = r"C:\Users\ethob\Desktop\DeadlockModding\EasyIntroModder\tools\vpk-helper\dist\vpk-helper.exe";
        let cache = std::env::temp_dir().join("eim_stale_sounds_e2e");
        let t = std::time::Instant::now();
        let r = scan(addons, helper, pak, &cache).expect("scan");
        eprintln!("first scan {:?}", t.elapsed());
        let t = std::time::Instant::now();
        let again = scan(addons, helper, pak, &cache).expect("scan");
        eprintln!("cached scan {:?}", t.elapsed());
        assert_eq!(r.hidden_total, again.hidden_total);
        eprintln!("checked {} pak(s), {} hidden event(s)", r.checked_paks, r.hidden_total);
        for p in &r.paks {
            eprintln!("  {} (slot {}): {} hidden", p.file_name, p.slot, p.hidden_total);
            for f in &p.files {
                eprintln!("    {} - {} e.g. {:?}", f.path, f.hidden, f.examples);
            }
        }
    }
}
