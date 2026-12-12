//! Shells out to the bundled C# `vpk-helper` (ValvePak) to pack/extract VPKs.
//!
//! `helper_path` may point at either a native `.exe` (published self-contained)
//! or the `.dll` (framework-dependent), in which case we invoke it via `dotnet`.
//!
//! Every read-side function here also transparently accepts a DIRECTORY as the
//! "vpk" source: imported packs are cached once into an app-managed folder so
//! later compiles/previews never need the original `.vpk` again. A dir source
//! is listed/copied/decoded straight from loose files.

use crate::procutil::quiet;
use std::path::Path;
use std::process::Command;

/// Recursively list a cached-pack directory as vpk-style internal paths
/// (forward slashes, relative to `root`), optionally filtered by substring.
/// The filter matches CASE-INSENSITIVELY - the C# helper's `list` filter is
/// OrdinalIgnoreCase, and a divergence here silently drops mixed-case pack
/// dirs (e.g. `Sounds/`) from staging once the pack is cached.
fn list_dir(root: &Path, filter: Option<&str>) -> Vec<String> {
    let filter_lower = filter.map(str::to_lowercase);
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
                continue;
            }
            if let Ok(rel) = p.strip_prefix(root) {
                let rel = rel.to_string_lossy().replace('\\', "/");
                if filter_lower
                    .as_deref()
                    .map(|f| rel.to_lowercase().contains(f))
                    .unwrap_or(true)
                {
                    out.push(rel);
                }
            }
        }
    }
    out.sort();
    out
}

fn helper_command(helper_path: &str) -> Command {
    if helper_path.to_ascii_lowercase().ends_with(".dll") {
        let mut c = quiet("dotnet");
        c.arg(helper_path);
        c
    } else {
        quiet(helper_path)
    }
}

fn run(mut cmd: Command, what: &str) -> Result<String, String> {
    let out = cmd.output().map_err(|e| format!("running vpk-helper ({what}): {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    } else {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
        Err(if err.is_empty() { stdout } else { err })
    }
}

/// Standard zlib CRC32 (matches the checksums stored in vpk indexes).
fn crc32(data: &[u8]) -> u32 {
    use std::sync::OnceLock;
    static TABLE: OnceLock<[u32; 256]> = OnceLock::new();
    let table = TABLE.get_or_init(|| {
        let mut t = [0u32; 256];
        for (i, slot) in t.iter_mut().enumerate() {
            let mut c = i as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            }
            *slot = c;
        }
        t
    });
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc = table[((crc ^ u32::from(b)) & 0xFF) as usize] ^ (crc >> 8);
    }
    !crc
}

/// `(crc32, internal_path)` for every entry in a vpk (read from its index —
/// fast) or a cached-pack dir (hashed from disk; `only` restricts which rel
/// paths get hashed so a big cache isn't read wholesale).
pub fn crcs(
    helper_path: &str,
    source: &str,
    only: Option<&std::collections::HashSet<String>>,
) -> Result<Vec<(u32, String)>, String> {
    let src = Path::new(source);
    if src.is_dir() {
        let mut out = Vec::new();
        for rel in list_dir(src, None) {
            if let Some(set) = only {
                if !set.contains(&rel) {
                    continue;
                }
            }
            let Ok(bytes) = std::fs::read(src.join(&rel)) else { continue };
            out.push((crc32(&bytes), rel));
        }
        return Ok(out);
    }
    let mut cmd = helper_command(helper_path);
    cmd.args(["crcs", source]);
    let text = run(cmd, "crcs")?;
    Ok(text
        .lines()
        .filter_map(|l| {
            let (crc, path) = l.split_once('\t')?;
            Some((u32::from_str_radix(crc.trim(), 16).ok()?, path.trim().to_string()))
        })
        .collect())
}

/// Decompile EVERYTHING in a vpk into `dest_dir`, preserving the folder
/// structure: sounds → audio files, textures → png, other compiled resources →
/// decompiled text; anything undecompilable is copied raw. Returns the
/// helper's summary line.
pub fn decompile_all(helper_path: &str, vpk: &str, dest_dir: &str) -> Result<String, String> {
    let mut cmd = helper_command(helper_path);
    cmd.args(["decompileall", vpk, dest_dir]);
    run(cmd, "decompileall")
}

/// Like [`decompile_all`], limited to entries under `prefix` (e.g.
/// `soundevents/`). Output names drop the `_c` suffix.
pub fn decompile_all_under(helper_path: &str, vpk: &str, dest_dir: &str, prefix: &str) -> Result<String, String> {
    let mut cmd = helper_command(helper_path);
    cmd.args(["decompileall", vpk, dest_dir, prefix]);
    run(cmd, "decompileall")
}

/// Pack `folder` into `out_vpk` (a single-file `pak01_dir.vpk`).
pub fn pack(helper_path: &str, folder: &str, out_vpk: &str) -> Result<String, String> {
    let mut cmd = helper_command(helper_path);
    cmd.args(["pack", folder, out_vpk]);
    run(cmd, "pack")
}

/// List entry paths in a vpk or cached-pack dir (optionally filtered by
/// substring). One per line.
pub fn list(helper_path: &str, vpk: &str, filter: Option<&str>) -> Result<Vec<String>, String> {
    let p = Path::new(vpk);
    if p.is_dir() {
        return Ok(list_dir(p, filter));
    }
    let mut cmd = helper_command(helper_path);
    cmd.args(["list", vpk]);
    if let Some(f) = filter {
        cmd.arg(f);
    }
    let out = run(cmd, "list")?;
    Ok(out.lines().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect())
}

/// Extract every file (optionally under `prefix`) from `vpk` (or copy from a
/// cached-pack dir) into `dest_dir`, preserving the content-relative layout.
pub fn extract_all(
    helper_path: &str,
    vpk: &str,
    dest_dir: &str,
    prefix: Option<&str>,
) -> Result<String, String> {
    let src = Path::new(vpk);
    if src.is_dir() {
        let dest_root = Path::new(dest_dir);
        let prefix_lower = prefix.map(str::to_lowercase);
        let mut copied = 0usize;
        for rel in list_dir(src, None) {
            // Ignore-case like the helper: staging lowercases dir prefixes,
            // but the cache preserves the pack's original casing on disk.
            if let Some(p) = &prefix_lower {
                if !rel.to_lowercase().starts_with(p.as_str()) {
                    continue;
                }
            }
            let to = dest_root.join(&rel);
            if let Some(parent) = to.parent() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            std::fs::copy(src.join(&rel), &to).map_err(|e| format!("copy {rel}: {e}"))?;
            copied += 1;
        }
        return Ok(format!("copied {copied} file(s) from cache"));
    }
    let mut cmd = helper_command(helper_path);
    cmd.args(["extractall", vpk, dest_dir]);
    if let Some(p) = prefix {
        cmd.arg(p);
    }
    run(cmd, "extractall")
}

/// Decompile a compiled resource (e.g. `.vsndevts_c`) inside `vpk` to its KV3
/// text source at `out_file`. For a cached-pack dir, an already-decompiled
/// text sibling (the cache stores soundevents as text) is copied directly;
/// a loose compiled file is decompiled via the helper's loose-file mode.
pub fn decompile_from_vpk(
    helper_path: &str,
    vpk: &str,
    internal_path: &str,
    out_file: &str,
) -> Result<String, String> {
    let src = Path::new(vpk);
    if src.is_dir() {
        let text = src.join(internal_path.trim_end_matches("_c"));
        if text.exists() {
            if let Some(parent) = Path::new(out_file).parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            std::fs::copy(&text, out_file).map_err(|e| e.to_string())?;
            return Ok(format!("copied {} from cache", text.display()));
        }
        let compiled = src.join(internal_path);
        if !compiled.exists() {
            return Err(format!("{internal_path} is not in the folder {}", src.display()));
        }
        let mut cmd = helper_command(helper_path);
        cmd.args(["decompile", &compiled.to_string_lossy(), out_file]);
        return run(cmd, "decompile");
    }
    let mut cmd = helper_command(helper_path);
    cmd.args(["decompile", vpk, internal_path, out_file]);
    run(cmd, "decompile")
}

/// Decompile a compiled material (`.vmat_c`) inside `vpk` to source form under
/// `out_root`: the `.vmat` KV3 text at its own internal path plus every
/// reconstructed source texture (color/trans/mask PNGs) at the paths the vmat
/// references. Returns the written paths, `out_root`-relative with forward
/// slashes. (VRF's GameFileLoader chats on stdout, so only lines that resolve
/// under `out_root` are kept.)
/// Export a compiled model as glTF (.glb) - Blender imports it directly and
/// the in-app 3D preview renders it. `with_materials` also writes the
/// model's textures as sibling PNGs the .glb references by name.
pub fn gltf_from_vpk(
    helper_path: &str,
    vpk: &str,
    internal_vmdl_c: &str,
    out_glb: &str,
    with_materials: bool,
) -> Result<String, String> {
    let mut cmd = helper_command(helper_path);
    cmd.args(["gltf", vpk, internal_vmdl_c, out_glb]);
    if with_materials {
        cmd.arg("--materials");
    }
    run(cmd, "gltf")
}

/// One block of a compiled resource as KV3-ish text (e.g. a model's MDAT,
/// which holds the TRUE attachment transforms the decompiler mangles).
pub fn model_block_from_vpk(
    helper_path: &str,
    vpk: &str,
    internal_resource_c: &str,
    block: &str,
) -> Result<String, String> {
    let mut cmd = helper_command(helper_path);
    cmd.args(["modelblock", vpk, internal_resource_c, block]);
    run(cmd, "modelblock")
}

/// Decompile a compiled model into a ModelDoc-ready source tree (the .vmdl +
/// every referenced mesh/anim DMX) under `out_root` at their internal paths.
pub fn model_from_vpk(
    helper_path: &str,
    vpk: &str,
    internal_vmdl_c: &str,
    out_root: &str,
) -> Result<usize, String> {
    let mut cmd = helper_command(helper_path);
    cmd.args(["model", vpk, internal_vmdl_c, out_root]);
    let out = run(cmd, "model")?;
    Ok(out.lines().filter(|l| !l.trim().is_empty()).count())
}

pub fn material_from_vpk(
    helper_path: &str,
    vpk: &str,
    internal_vmat_c: &str,
    out_root: &str,
) -> Result<Vec<String>, String> {
    material_from_vpk_with_shaders(helper_path, vpk, internal_vmat_c, out_root, None)
}

/// `material_from_vpk` that also hands the helper the COMPILER's game dir
/// (its `gameinfo.gi`), so the extracted vmat's texture input names come from
/// the shaders resourcecompiler will actually compile against. Needed since
/// the 2026-09-29 patch: the live game's shaders are a newer format than the
/// extraction library reads, and without a shader the generic input names
/// (`TextureColor` instead of pbr's `TextureColor1`) compile to DEFAULT
/// textures - a hero recolor silently came out vanilla-grey. Every compile
/// path that recompiles an extracted material must use this.
pub fn material_from_vpk_with_shaders(
    helper_path: &str,
    vpk: &str,
    internal_vmat_c: &str,
    out_root: &str,
    shader_gameinfo: Option<&str>,
) -> Result<Vec<String>, String> {
    let mut cmd = helper_command(helper_path);
    cmd.args(["material", vpk, internal_vmat_c, out_root]);
    if let Some(gi) = shader_gameinfo.filter(|g| !g.trim().is_empty()) {
        cmd.arg(gi);
    }
    let out = run(cmd, "material")?;
    let root = Path::new(out_root);
    let written: Vec<String> = out
        .lines()
        .filter_map(|l| {
            let p = Path::new(l.trim());
            p.strip_prefix(root)
                .ok()
                .map(|rel| rel.to_string_lossy().replace('\\', "/"))
        })
        .collect();
    if written.is_empty() {
        return Err(format!("material produced no files for {internal_vmat_c}"));
    }
    Ok(written)
}

/// Decode a compiled `.vsnd_c` (inside `vpk`, or a loose file in a cached-pack
/// dir) to playable audio. Returns the written file path (the helper picks the
/// correct extension).
pub fn decode(
    helper_path: &str,
    vpk: &str,
    internal_path: &str,
    out_base_no_ext: &str,
) -> Result<String, String> {
    let src = Path::new(vpk);
    if src.is_dir() {
        let file = src.join(internal_path);
        if !file.exists() {
            return Err(format!("{internal_path} is not in the folder {}", src.display()));
        }
        let mut cmd = helper_command(helper_path);
        cmd.args(["decode", &file.to_string_lossy(), out_base_no_ext]);
        return run(cmd, "decode");
    }
    let mut cmd = helper_command(helper_path);
    cmd.args(["decode", vpk, internal_path, out_base_no_ext]);
    run(cmd, "decode")
}

/// Decode ONE loose compiled texture file (`.vtex_c` on disk, e.g. inside a
/// cached-pack dir) to `out_png`. Returns the written path.
pub fn texture_file(helper_path: &str, vtex_c_path: &str, out_png: &str) -> Result<String, String> {
    let mut cmd = helper_command(helper_path);
    cmd.args(["texture", vtex_c_path, out_png]);
    run(cmd, "texture")
}

/// Decode several textures from `vpk` into `dest_dir` in one pass. Returns
/// `(stem, png_path)` for each decoded `.vtex_c`.
pub fn texture_batch(
    helper_path: &str,
    vpk: &str,
    dest_dir: &str,
    internal_paths: &[String],
) -> Result<Vec<(String, String)>, String> {
    let mut cmd = helper_command(helper_path);
    cmd.args(["texturebatch", vpk, dest_dir]);
    cmd.args(internal_paths);
    let out = run(cmd, "texturebatch")?;
    Ok(out
        .lines()
        .filter_map(|l| {
            let mut it = l.splitn(2, '\t');
            Some((it.next()?.trim().to_string(), it.next()?.trim().to_string()))
        })
        .collect())
}

/// Batch-decode each hero's card portrait from `vpk` into `dest_dir`. Returns
/// `(codename, png_path)` pairs (one Package.Read for the whole roster).
pub fn heroes(helper_path: &str, vpk: &str, dest_dir: &str) -> Result<Vec<(String, String)>, String> {
    let mut cmd = helper_command(helper_path);
    cmd.args(["heroes", vpk, dest_dir]);
    let out = run(cmd, "heroes")?;
    Ok(out
        .lines()
        .filter_map(|l| {
            let mut it = l.splitn(2, '\t');
            Some((it.next()?.trim().to_string(), it.next()?.trim().to_string()))
        })
        .collect())
}

/// Extract one entry (`internal_path`) from `vpk` (or copy it from a
/// cached-pack dir) to `out_file`.
pub fn extract(
    helper_path: &str,
    vpk: &str,
    internal_path: &str,
    out_file: &str,
) -> Result<String, String> {
    let src = Path::new(vpk);
    if src.is_dir() {
        let file = src.join(internal_path);
        if !file.exists() {
            return Err(format!("{internal_path} is not in the folder {}", src.display()));
        }
        if let Some(parent) = Path::new(out_file).parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        std::fs::copy(&file, out_file).map_err(|e| e.to_string())?;
        return Ok(format!("copied {internal_path} from cache"));
    }
    let mut cmd = helper_command(helper_path);
    cmd.args(["extract", vpk, internal_path, out_file]);
    run(cmd, "extract")
}

/// Filter a model DMX's face sets by material via the helper's `dmxsplit`
/// (Dynamic Paintings combo models): mode `keep` keeps only matching face
/// sets, `drop` removes them, `rename` keeps everything - and in all modes
/// a matching face set's material is retargeted to `new_material`.
/// Decode an animated image (Twitter/Discord-style animated WebP above all,
/// which ffmpeg builds broadly cannot read) into a PNG frame sequence via
/// the helper's Skia. Returns the helper's stdout ("frames=N avg_ms=D").
pub fn webp_frames(
    helper_path: &str,
    input: &str,
    out_dir: &str,
    max_frames: u32,
) -> Result<String, String> {
    let mut cmd = helper_command(helper_path);
    cmd.args(["webpframes", input, out_dir, &max_frames.to_string()]);
    run(cmd, "webpframes")
}

pub fn dmx_split(
    helper_path: &str,
    input: &str,
    output: &str,
    mode: &str,
    material_needle: &str,
    new_material: &str,
) -> Result<String, String> {
    let mut cmd = helper_command(helper_path);
    cmd.args(["dmxsplit", input, output, mode, material_needle, new_material]);
    run(cmd, "dmxsplit")
}

/// `dmx_split` plus a rigid move of the mesh (yaw in degrees about Z, then a
/// translation), baked into the vertices: re-hosts a quad authored in one
/// prop's model space onto another prop. The compiler ignores a vmdl mesh
/// node's import_translation / import_rotation for DMX meshes, so the move
/// has to live in the geometry.
#[allow(clippy::too_many_arguments)]
pub fn dmx_split_moved(
    helper_path: &str,
    input: &str,
    output: &str,
    mode: &str,
    material_needle: &str,
    new_material: &str,
    yaw_deg: f64,
    translation: [f64; 3],
) -> Result<String, String> {
    let mut cmd = helper_command(helper_path);
    cmd.args(["dmxsplit", input, output, mode, material_needle, new_material]);
    cmd.arg(format!("{yaw_deg:.6}"));
    for v in translation {
        cmd.arg(format!("{v:.6}"));
    }
    run(cmd, "dmxsplit")
}
