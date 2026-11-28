// vpk-helper: tiny CLI over ValvePak (the same library Source 2 Viewer uses) so
// the Rust/Tauri backend can produce game-valid Source 2 VPKs by shelling out.
//
// Commands:
//   pack    <sourceFolder> <outVpk>            pack a folder into a single _dir.vpk
//   extract <vpk> <internalPath> <outFile>     extract one file from a vpk
//   list    <vpk> [substring]                  list entry paths (optionally filtered)
//
// Output: a human line on success; errors go to stderr with a non-zero exit code.

using SteamDatabase.ValvePak;
using ValveResourceFormat;
using ValveResourceFormat.IO;
using ValveResourceFormat.ResourceTypes;
using SkiaSharp;
using ValveResourceFormat.Serialization.KeyValues;

return args.Length == 0 ? Usage() : Dispatch(args);

static int Usage()
{
    Console.Error.WriteLine("usage: vpk-helper <pack|extract|list> ...");
    return 2;
}

static int Dispatch(string[] args)
{
    try
    {
        return args[0] switch
        {
            "pack" => Pack(args),
            "extract" => Extract(args),
            "list" => List(args),
            "crcs" => Crcs(args),
            "decode" => Decode(args),
            "decompile" => Decompile(args),
            "material" => MaterialCmd(args),
            "model" => ModelCmd(args),
            "modelblock" => ModelBlockCmd(args),
            "extractall" => ExtractAll(args),
            "decompileall" => DecompileAll(args),
            "gltf" => Gltf(args),
            "texture" => TextureCmd(args),
            "texturebatch" => TextureBatch(args),
            "heroes" => Heroes(args),
            "worldrects" => WorldRects(args),
            "worldprobe" => WorldProbe(args),
            "matrefs" => MatRefs(args),
            "dmxsplit" => DmxSplit(args),
            "webpframes" => WebpFrames(args),
            _ => Unknown(args[0]),
        };
    }
    catch (Exception ex)
    {
        Console.Error.WriteLine("error: " + ex.Message);
        return 1;
    }
}

static int Unknown(string cmd)
{
    Console.Error.WriteLine($"unknown command: {cmd}");
    return 2;
}

// pack <sourceFolder> <outVpk>
static int Pack(string[] args)
{
    if (args.Length < 3)
    {
        Console.Error.WriteLine("usage: pack <sourceFolder> <outVpk>");
        return 2;
    }
    var folder = Path.GetFullPath(args[1]);
    var outVpk = Path.GetFullPath(args[2]);
    if (!Directory.Exists(folder))
    {
        Console.Error.WriteLine($"folder not found: {folder}");
        return 1;
    }

    // NOTE: do NOT SetFileName to a "*_dir.vpk" name — that puts the package in
    // directory-VPK mode, which ValvePak refuses to write. Writing to the path
    // directly produces a single-file vpk (all data inline), valid even when the
    // file is named pak01_dir.vpk (no external pak01_NNN.vpk archives).
    using var package = new Package();

    var count = 0;
    foreach (var file in Directory.EnumerateFiles(folder, "*", SearchOption.AllDirectories))
    {
        // Path INSIDE the vpk is the content-relative path with forward slashes.
        var rel = Path.GetRelativePath(folder, file).Replace('\\', '/');
        package.AddFile(rel, File.ReadAllBytes(file));
        count++;
    }

    var outDir = Path.GetDirectoryName(outVpk);
    if (!string.IsNullOrEmpty(outDir))
        Directory.CreateDirectory(outDir);

    package.Write(outVpk);
    Console.WriteLine($"packed {count} files -> {outVpk}");
    return 0;
}

// extract <vpk> <internalPath> <outFile>
static int Extract(string[] args)
{
    if (args.Length < 4)
    {
        Console.Error.WriteLine("usage: extract <vpk> <internalPath> <outFile>");
        return 2;
    }
    var vpk = Path.GetFullPath(args[1]);
    var internalPath = args[2].Replace('\\', '/').TrimStart('/');
    var outFile = Path.GetFullPath(args[3]);

    using var package = new Package();
    package.Read(vpk);

    var entry = package.FindEntry(internalPath);
    if (entry is null)
    {
        Console.Error.WriteLine($"entry not found: {internalPath}");
        return 1;
    }

    package.ReadEntry(entry, out var output);
    var outDir = Path.GetDirectoryName(outFile);
    if (!string.IsNullOrEmpty(outDir))
        Directory.CreateDirectory(outDir);
    File.WriteAllBytes(outFile, output);
    Console.WriteLine($"extracted {internalPath} ({output.Length} bytes) -> {outFile}");
    return 0;
}

// decode <vpk> <internalVsndC> <outBaseNoExt>   (extract from a vpk, then decode)
// decode <vsnd_c file> <outBaseNoExt>           (decode a loose .vsnd_c)
// Decodes a compiled Source 2 sound to playable audio (wav/mp3/aac). Prints the
// written file path (with the correct extension) to stdout.
static int Decode(string[] args)
{
    byte[] bytes;
    string outBase;
    if (args.Length >= 4)
    {
        var vpk = Path.GetFullPath(args[1]);
        var internalPath = args[2].Replace('\\', '/').TrimStart('/');
        outBase = Path.GetFullPath(args[3]);
        using var package = new Package();
        package.Read(vpk);
        var entry = package.FindEntry(internalPath) ?? FindFuzzy(package, internalPath);
        if (entry is null)
        {
            Console.Error.WriteLine($"entry not found: {internalPath}");
            return 1;
        }
        package.ReadEntry(entry, out bytes);
    }
    else if (args.Length == 3)
    {
        bytes = File.ReadAllBytes(Path.GetFullPath(args[1]));
        outBase = Path.GetFullPath(args[2]);
    }
    else
    {
        Console.Error.WriteLine(
            "usage: decode <vpk> <internalVsndC> <outBaseNoExt> | decode <vsnd_c> <outBaseNoExt>");
        return 2;
    }

    using var resource = new Resource();
    resource.Read(new MemoryStream(bytes));
    if (resource.DataBlock is not Sound sound)
    {
        Console.Error.WriteLine("not a sound resource");
        return 1;
    }

    var ext = sound.SoundType switch
    {
        Sound.AudioFileType.MP3 => "mp3",
        Sound.AudioFileType.AAC => "aac",
        _ => "wav",
    };
    var outPath = outBase + "." + ext;
    var dir = Path.GetDirectoryName(outPath);
    if (!string.IsNullOrEmpty(dir))
        Directory.CreateDirectory(dir);

    using (var s = sound.GetSoundStream())
    using (var fs = File.Create(outPath))
        s.CopyTo(fs);

    Console.WriteLine(outPath);
    return 0;
}

// decompile <vpk> <internalPath> <outFile>   (from a vpk)
// decompile <vsndevts_c file> <outFile>       (loose file)
// Decompiles a compiled Source 2 resource (e.g. .vsndevts_c) back to its KV3
// text source, so we can read what another mod added.
static int Decompile(string[] args)
{
    byte[] bytes;
    string outFile;
    if (args.Length >= 4)
    {
        var vpk = Path.GetFullPath(args[1]);
        var internalPath = args[2].Replace('\\', '/').TrimStart('/');
        outFile = Path.GetFullPath(args[3]);
        using var package = new Package();
        package.Read(vpk);
        var entry = package.FindEntry(internalPath) ?? FindFuzzy(package, internalPath);
        if (entry is null)
        {
            Console.Error.WriteLine($"entry not found: {internalPath}");
            return 1;
        }
        package.ReadEntry(entry, out bytes);
    }
    else if (args.Length == 3)
    {
        bytes = File.ReadAllBytes(Path.GetFullPath(args[1]));
        outFile = Path.GetFullPath(args[2]);
    }
    else
    {
        Console.Error.WriteLine(
            "usage: decompile <vpk> <internalPath> <outFile> | decompile <file_c> <outFile>");
        return 2;
    }

    using var resource = new Resource();
    resource.Read(new MemoryStream(bytes));
    using var content = FileExtract.Extract(resource, null, null);
    var dir = Path.GetDirectoryName(outFile);
    if (!string.IsNullOrEmpty(dir))
        Directory.CreateDirectory(dir);
    File.WriteAllBytes(outFile, content.Data);
    Console.WriteLine(outFile);
    return 0;
}

// material <vpk> <internalVmatC> <outRoot>
// Decompiles a compiled Source 2 material to source form under outRoot,
// preserving internal paths: the .vmat KV3 text at its own path plus every
// reconstructed source texture (AdditionalFiles: color png, trans, masks,
// ...) at the paths the vmat references. Prints one written path per line.
// Print one block of a compiled resource as KV3-ish text (e.g. a model's
// MDAT, which holds the TRUE attachment transforms - the decompiler's
// reconstruction of those is lossy, famously breaking cameras on swaps).
static int ModelBlockCmd(string[] args)
{
    if (args.Length < 4)
    {
        Console.Error.WriteLine("usage: modelblock <vpk> <internalResourceC> <blockType>");
        return 2;
    }
    var vpk = Path.GetFullPath(args[1]);
    var internalPath = args[2].Replace('\\', '/').TrimStart('/');
    var blockName = args[3];
    using var package = new Package();
    package.Read(vpk);
    var entry = package.FindEntry(internalPath);
    if (entry is null)
    {
        Console.Error.WriteLine($"entry not found: {internalPath}");
        return 1;
    }
    package.ReadEntry(entry, out var bytes);
    using var resource = new Resource();
    resource.Read(new MemoryStream(bytes));
    foreach (var block in resource.Blocks)
    {
        if (string.Equals(block.Type.ToString(), blockName, StringComparison.OrdinalIgnoreCase))
        {
            Console.WriteLine(block.ToString());
            return 0;
        }
    }
    Console.Error.WriteLine($"block not found: {blockName}");
    return 1;
}

static int MaterialCmd(string[] args)
{
    if (args.Length < 4)
    {
        Console.Error.WriteLine("usage: material <vpk> <internalVmatC> <outRoot> [shaderGameinfo]");
        return 2;
    }
    var vpk = Path.GetFullPath(args[1]);
    var internalPath = args[2].Replace('\\', '/').TrimStart('/');
    var outRoot = Path.GetFullPath(args[3]);
    // Optional: a gameinfo.gi (or any file) inside the COMPILER's game dir.
    // The extracted vmat's texture input names come from the shader, and the
    // names the CSDK's resourcecompiler accepts are the ones in ITS shaders -
    // the live game's can be newer (2026-09-29: vcs 72, unreadable, and hero
    // materials on pbr.vfx want the "TextureColor1" layer naming that only
    // the shader reveals; the generic fallback names compile to default
    // textures). So prefer the compiler's shaders when the caller has them.
    var shaderSource = args.Length >= 5 ? args[4] : Environment.GetEnvironmentVariable("EIM_SHADER_GAMEINFO");
    using var package = new Package();
    package.Read(vpk);
    var entry = package.FindEntry(internalPath);
    if (entry is null)
    {
        Console.Error.WriteLine($"entry not found: {internalPath}");
        return 1;
    }
    package.ReadEntry(entry, out var bytes);
    var vmatRel = internalPath.EndsWith("_c", StringComparison.OrdinalIgnoreCase)
        ? internalPath[..^2] : internalPath;

    string Prepare(string rel)
    {
        var dest = Path.Combine(outRoot, rel.Replace('/', Path.DirectorySeparatorChar));
        var dir = Path.GetDirectoryName(dest);
        if (!string.IsNullOrEmpty(dir))
            Directory.CreateDirectory(dir);
        return dest;
    }

    using var resource = new Resource();
    resource.Read(new MemoryStream(bytes));
    // The loader lets FileExtract resolve the material's texture references
    // back into the pak so the source textures can be reconstructed.
    using var gameLoader = new GameFileLoader(package, vpk);
    GameFileLoader? shaderLoader = null;
    if (!string.IsNullOrWhiteSpace(shaderSource) && File.Exists(shaderSource))
        shaderLoader = new GameFileLoader(null, Path.GetFullPath(shaderSource));
    using var _shaderLoader = shaderLoader;
    var loader = new SafeShaderLoader(gameLoader, shaderLoader);
    using var content = FileExtract.Extract(resource, loader, null);
    var vmatPath = Prepare(vmatRel);
    File.WriteAllBytes(vmatPath, content.Data);
    Console.WriteLine(vmatPath);

    void WriteExtra(ContentFile extra)
    {
        if (extra.Data is { Length: > 0 } && !string.IsNullOrEmpty(extra.FileName))
        {
            var p = Prepare(extra.FileName.Replace('\\', '/').TrimStart('/'));
            File.WriteAllBytes(p, extra.Data);
            Console.WriteLine(p);
        }
        foreach (var sub in extra.SubFiles)
        {
            var dir = Path.GetDirectoryName(extra.FileName ?? "") ?? "";
            var rel = string.IsNullOrEmpty(dir) ? sub.FileName : dir + "/" + sub.FileName;
            var p = Prepare(rel.Replace('\\', '/').TrimStart('/'));
            File.WriteAllBytes(p, sub.Extract.Invoke());
            Console.WriteLine(p);
        }
    }
    foreach (var extra in content.AdditionalFiles)
        WriteExtra(extra);
    foreach (var sub in content.SubFiles)
    {
        var p = Prepare(sub.FileName.Replace('\\', '/').TrimStart('/'));
        File.WriteAllBytes(p, sub.Extract.Invoke());
        Console.WriteLine(p);
    }
    return 0;
}

// model <vpk> <internalVmdlC> <outRoot>
// Decompiles a compiled model into a ModelDoc-ready source tree: the .vmdl
// (kv3 text) plus every referenced mesh/animation as DMX, written under
// outRoot at their internal paths. Mirrors MaterialCmd's loader wiring so
// FileExtract can resolve the model's references back into the pak.
static int ModelCmd(string[] args)
{
    if (args.Length < 4)
    {
        Console.Error.WriteLine("usage: model <vpk> <internalVmdlC> <outRoot>");
        return 2;
    }
    var vpk = Path.GetFullPath(args[1]);
    var internalPath = args[2].Replace('\\', '/').TrimStart('/');
    var outRoot = Path.GetFullPath(args[3]);
    using var package = new Package();
    package.Read(vpk);
    var entry = package.FindEntry(internalPath);
    if (entry is null)
    {
        Console.Error.WriteLine($"entry not found: {internalPath}");
        return 1;
    }
    package.ReadEntry(entry, out var bytes);
    var vmdlRel = internalPath.EndsWith("_c", StringComparison.OrdinalIgnoreCase)
        ? internalPath[..^2] : internalPath;

    string Prepare(string rel)
    {
        var dest = Path.Combine(outRoot, rel.Replace('/', Path.DirectorySeparatorChar));
        var dir = Path.GetDirectoryName(dest);
        if (!string.IsNullOrEmpty(dir))
            Directory.CreateDirectory(dir);
        return dest;
    }

    using var resource = new Resource();
    resource.Read(new MemoryStream(bytes));
    using var gameLoader = new GameFileLoader(package, vpk);
    var loader = new SafeShaderLoader(gameLoader);
    using var content = FileExtract.Extract(resource, loader, null);
    var vmdlPath = Prepare(vmdlRel);
    File.WriteAllBytes(vmdlPath, content.Data);
    Console.WriteLine(vmdlPath);

    var vmdlDir = Path.GetDirectoryName(vmdlRel)?.Replace('\\', '/') ?? "";
    void WriteExtra(ContentFile extra)
    {
        if (extra.Data is { Length: > 0 } && !string.IsNullOrEmpty(extra.FileName))
        {
            var rel = extra.FileName.Replace('\\', '/').TrimStart('/');
            // Mesh/anim DMX names come back bare - they belong next to the vmdl.
            if (!rel.Contains('/'))
                rel = string.IsNullOrEmpty(vmdlDir) ? rel : vmdlDir + "/" + rel;
            var p = Prepare(rel);
            File.WriteAllBytes(p, extra.Data);
            Console.WriteLine(p);
        }
        foreach (var sub in extra.SubFiles)
        {
            var dir = Path.GetDirectoryName(extra.FileName ?? "")?.Replace('\\', '/') ?? "";
            var rel = string.IsNullOrEmpty(dir) ? sub.FileName : dir + "/" + sub.FileName;
            rel = rel.Replace('\\', '/').TrimStart('/');
            if (!rel.Contains('/'))
                rel = string.IsNullOrEmpty(vmdlDir) ? rel : vmdlDir + "/" + rel;
            var p = Prepare(rel);
            File.WriteAllBytes(p, sub.Extract.Invoke());
            Console.WriteLine(p);
        }
    }
    foreach (var extra in content.AdditionalFiles)
        WriteExtra(extra);
    foreach (var sub in content.SubFiles)
    {
        var rel = sub.FileName.Replace('\\', '/').TrimStart('/');
        if (!rel.Contains('/'))
            rel = string.IsNullOrEmpty(vmdlDir) ? rel : vmdlDir + "/" + rel;
        var p = Prepare(rel);
        File.WriteAllBytes(p, sub.Extract.Invoke());
        Console.WriteLine(p);
    }
    return 0;
}

// texture <vpk> <internalVtexC> <outPng>   (from a vpk)
// texture <vtex_c file> <outPng>            (loose file)
// Decodes a compiled Source 2 texture (.vtex_c) to a PNG.
static int TextureCmd(string[] args)
{
    byte[] bytes;
    string outFile;
    if (args.Length >= 4)
    {
        var vpk = Path.GetFullPath(args[1]);
        var internalPath = args[2].Replace('\\', '/').TrimStart('/');
        outFile = Path.GetFullPath(args[3]);
        using var package = new Package();
        package.Read(vpk);
        var entry = package.FindEntry(internalPath);
        if (entry is null)
        {
            Console.Error.WriteLine($"entry not found: {internalPath}");
            return 1;
        }
        package.ReadEntry(entry, out bytes);
    }
    else if (args.Length == 3)
    {
        bytes = File.ReadAllBytes(Path.GetFullPath(args[1]));
        outFile = Path.GetFullPath(args[2]);
    }
    else
    {
        Console.Error.WriteLine(
            "usage: texture <vpk> <internalVtexC> <outPng> | texture <vtex_c> <outPng>");
        return 2;
    }

    using var resource = new Resource();
    resource.Read(new MemoryStream(bytes));
    if (resource.DataBlock is not Texture texture)
    {
        Console.Error.WriteLine("not a texture resource");
        return 1;
    }
    WritePng(texture, outFile);
    Console.WriteLine(outFile);
    return 0;
}

// texturebatch <vpk> <destDir> <internalVtexC>...
// Decodes several textures from one vpk in a single Package.Read, each to
// <destDir>/<stem>.png (stem = the vtex_c basename without extension). Prints
// "stem\tpath" per decoded texture; missing/non-texture entries are skipped.
static int TextureBatch(string[] args)
{
    if (args.Length < 4)
    {
        Console.Error.WriteLine("usage: texturebatch <vpk> <destDir> <internalVtexC>...");
        return 2;
    }
    var vpk = Path.GetFullPath(args[1]);
    var destDir = Path.GetFullPath(args[2]);
    Directory.CreateDirectory(destDir);

    using var package = new Package();
    package.Read(vpk);

    for (var i = 3; i < args.Length; i++)
    {
        var internalPath = args[i].Replace('\\', '/').TrimStart('/');
        var entry = package.FindEntry(internalPath);
        if (entry is null)
        {
            Console.Error.WriteLine($"entry not found: {internalPath}");
            continue;
        }
        try
        {
            package.ReadEntry(entry, out var bytes);
            using var resource = new Resource();
            resource.Read(new MemoryStream(bytes));
            if (resource.DataBlock is not Texture tex)
            {
                Console.Error.WriteLine($"not a texture: {internalPath}");
                continue;
            }
            var stem = Path.GetFileNameWithoutExtension(internalPath);
            var outPath = Path.Combine(destDir, stem + ".png");
            WritePng(tex, outPath);
            Console.WriteLine(stem + "\t" + outPath);
        }
        catch (Exception ex)
        {
            Console.Error.WriteLine($"skip {internalPath}: {ex.Message}");
        }
    }
    return 0;
}

// heroes <vpk> <destDir>
// Batch-decodes each hero's card portrait under panorama/images/heroes/ to
// <destDir>/<codename>.png in a single pass (one Package.Read). Prefers the
// "_card_psd" art, falling back to _vertical/_sm/_mm. Prints "codename\tpath"
// per hero. Variant tags (_critical/_gloat/hashed) are ignored.
// worldprobe <mapVpk> <mainPak> <modelSubstring> [max]
// Diagnostic: where does a world mesh's colour come from? For world-node
// scene objects (plain + aggregate) whose model path contains the substring,
// print the object's keys and tint, then for each of the model's draw calls:
// material, draw-call keys + tint, the vertex layout and the first vertex
// colours. Used to find how Midtown tints its white graffiti sheets.
static int WorldProbe(string[] args)
{
    if (args.Length < 4) { Console.Error.WriteLine("usage: worldprobe <mapVpk> <mainPak> <modelSubstring> [max]"); return 2; }
    var max = args.Length > 4 ? int.Parse(args[4]) : 6;
    using var map = new Package(); map.Read(Path.GetFullPath(args[1]));
    using var main = new Package(); main.Read(Path.GetFullPath(args[2]));
    Resource LoadRes(string p)
    {
        p = p.Replace('\\', '/').TrimStart('/');
        foreach (var pkg in new[] { map, main })
        {
            var e = pkg.FindEntry(p);
            if (e == null) continue;
            pkg.ReadEntry(e, out var b);
            var r = new Resource { FileName = p }; r.Read(new MemoryStream(b)); return r;
        }
        return null;
    }
    string Floats(ValveKeyValue.KVObject o, string k)
    {
        try { var a = o.GetFloatArray(k); return a == null ? "-" : "[" + string.Join(" ", a.Select(x => x.ToString("0.###"))) + "]"; }
        catch { return "?"; }
    }
    var worldEntry = map.Entries.Values.SelectMany(x => x).First(e => e.GetFullPath().Replace('\\', '/').EndsWith("/world.vwrld_c"));
    using var worldRes = LoadRes(worldEntry.GetFullPath());
    var world = (World)worldRes.DataBlock;
    var shown = 0;
    foreach (var nodeName in world.GetWorldNodeNames())
    {
        using var nodeRes = LoadRes(nodeName + ".vwnod_c");
        var node = (WorldNode)nodeRes.DataBlock;
        foreach (var (label, list) in new[] { ("scene", node.SceneObjects), ("aggregate", node.AggregateSceneObjects) })
        {
            if (list == null) continue;
            foreach (var so in list)
            {
                var model = so.GetStringProperty("m_renderableModel", "");
                if (!model.Contains(args[3], StringComparison.OrdinalIgnoreCase) || shown >= max) continue;
                shown++;
                Console.WriteLine($"== {label} object: {model}");
                Console.WriteLine("   keys: " + string.Join(",", so.Keys));
                Console.WriteLine("   m_vTintColor: " + Floats(so, "m_vTintColor"));
                if (label == "aggregate")
                {
                    try
                    {
                        var frags = so.GetArray("m_fragments");
                        Console.WriteLine($"   fragments: {frags?.Count}");
                        foreach (var f in (frags ?? new List<ValveKeyValue.KVObject>()).Take(4))
                            Console.WriteLine("     frag keys: " + string.Join(",", f.Keys) + "  tint " + Floats(f, "m_vTintColor"));
                    }
                    catch (Exception ex) { Console.WriteLine("   fragments: " + ex.Message); }
                }
                using var mres = LoadRes(model.EndsWith("_c") ? model : model + "_c");
                if (mres?.DataBlock is not Model mdl) { Console.WriteLine("   (model not loaded)"); continue; }
                var meshes = mdl.GetEmbeddedMeshes().Select(x => x.Mesh).ToList();
                foreach (var (_, meshName, _) in mdl.GetReferenceMeshNamesAndLoD())
                {
                    var r = LoadRes(meshName + "_c"); if (r?.DataBlock is Mesh m2) meshes.Add(m2);
                }
                foreach (var mesh in meshes.Take(2))
                {
                    foreach (var mso in mesh.Data.GetArray("m_sceneObjects"))
                    {
                        foreach (var dc in mso.GetArray("m_drawCalls").Take(3))
                        {
                            Console.WriteLine("   draw: " + dc.GetStringProperty("m_material", "?"));
                            Console.WriteLine("     keys: " + string.Join(",", dc.Keys));
                            Console.WriteLine("     m_vTintColor: " + Floats(dc, "m_vTintColor"));
                            var vbIndex = (int)dc.GetArray("m_vertexBuffers")[0].GetIntegerProperty("m_hBuffer", 0);
                            var vb = mesh.VBIB.VertexBuffers[vbIndex];
                            Console.WriteLine("     layout: " + string.Join(",", vb.InputLayoutFields.Select(f => $"{f.SemanticName}{f.SemanticIndex}:{f.Format}")));
                            var col = vb.InputLayoutFields.FirstOrDefault(f => f.SemanticName == "COLOR");
                            if (col.SemanticName == "COLOR")
                            {
                                try
                                {
                                    var cs = ValveResourceFormat.Blocks.VBIB.GetVector4AttributeArray(vb, col);
                                    var baseV = (int)dc.GetIntegerProperty("m_nBaseVertex", 0);
                                    Console.WriteLine("     colours: " + string.Join(" ", cs.Skip(baseV).Take(6).Select(c => $"({c.X:0.##},{c.Y:0.##},{c.Z:0.##},{c.W:0.##})")));
                                }
                                catch (Exception ex) { Console.WriteLine("     colours: " + ex.Message); }
                            }
                        }
                    }
                }
            }
        }
    }
    Console.WriteLine($"{shown} object(s) shown");
    return 0;
}

// worldrects <mapVpk> <mainPak> <out.json> [materialPrefixes]
// Ground truth for the poster manifest: walk the compiled map's world nodes
// (world geometry + baked static props) and its entity models, and for every
// mesh draw call whose material starts with one of the prefixes (default
// "materials/overlays/,models/hideout/materials/") cluster the triangles into
// UV islands (each poster quad = one island) and emit each island's UV rect.
// The rects ARE the regions the map samples from the atlas - no mask guessing.
static int WorldRects(string[] args)
{
    if (args.Length < 4)
    {
        Console.Error.WriteLine("usage: worldrects <mapVpk> <mainPak> <out.json> [materialPrefixes,comma,separated] [extraModels.txt]");
        return 2;
    }
    var mapVpk = Path.GetFullPath(args[1]);
    var mainPak = Path.GetFullPath(args[2]);
    var outFile = Path.GetFullPath(args[3]);
    var prefixes = (args.Length > 4 ? args[4] : "materials/overlays/,models/hideout/materials/")
        .Split(',', StringSplitOptions.RemoveEmptyEntries | StringSplitOptions.TrimEntries)
        .Select(p => p.Replace('\\', '/').ToLowerInvariant()).ToArray();

    using var map = new Package();
    map.Read(mapVpk);
    using var main = new Package();
    main.Read(mainPak);

    byte[] ReadAny(string internalPath)
    {
        internalPath = internalPath.Replace('\\', '/').TrimStart('/');
        foreach (var pkg in new[] { map, main })
        {
            var e = pkg.FindEntry(internalPath);
            if (e != null) { pkg.ReadEntry(e, out var b); return b; }
        }
        return null;
    }
    Resource LoadRes(string internalPath)
    {
        var bytes = ReadAny(internalPath);
        if (bytes == null) return null;
        var r = new Resource { FileName = internalPath };
        r.Read(new MemoryStream(bytes));
        return r;
    }

    // 1) The world + its nodes -> every renderable model path.
    var worldEntry = map.Entries.Values.SelectMany(x => x).FirstOrDefault(e => e.GetFullPath().Replace('\\', '/').EndsWith("/world.vwrld_c"));
    // A vpk with no world - a pack of loose models, e.g. our own compiled
    // animated-art hosts - is fine when the caller lists the models to scan:
    // that is how a quad's placement is measured before it ships.
    var modelsOnly = worldEntry == null && args.Length > 5 && File.Exists(args[5]);
    if (worldEntry == null && !modelsOnly) { Console.Error.WriteLine("no world.vwrld_c in the map vpk"); return 1; }
    var worldPath = worldEntry == null ? "" : worldEntry.GetFullPath().Replace('\\', '/');
    using var worldRes = worldEntry == null ? null : LoadRes(worldPath);
    var world = worldRes == null ? null : (World)worldRes.DataBlock;
    var modelPaths = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
    var nodeCount = 0;
    foreach (var nodeName in world?.GetWorldNodeNames() ?? Enumerable.Empty<string>())
    {
        using var nodeRes = LoadRes(nodeName + ".vwnod_c");
        if (nodeRes == null) { Console.Error.WriteLine($"missing world node {nodeName}"); continue; }
        nodeCount++;
        var node = (WorldNode)nodeRes.DataBlock;
        foreach (var list in new[] { node.SceneObjects, node.AggregateSceneObjects, node.ClutterSceneObjects })
        {
            if (list == null) continue;
            foreach (var so in list)
            {
                var m = so.GetStringProperty("m_renderableModel", null);
                if (!string.IsNullOrEmpty(m)) modelPaths.Add(m.Replace('\\', '/'));
            }
        }
    }
    // Entity-placed models (prop_dynamic billboards etc.).
    var entModels = 0;
    try
    {
        foreach (var lumpName in world?.GetEntityLumpNames() ?? Enumerable.Empty<string>())
        {
            using var lumpRes = LoadRes(lumpName + ".vents_c");
            if (lumpRes == null) continue;
            var lump = (EntityLump)lumpRes.DataBlock;
            foreach (var ent in lump.GetEntities())
            {
                var m = ent.GetStringProperty("model", null);
                if (!string.IsNullOrEmpty(m) && m.EndsWith(".vmdl", StringComparison.OrdinalIgnoreCase))
                {
                    if (modelPaths.Add(m.Replace('\\', '/'))) entModels++;
                }
            }
        }
    }
    catch (Exception ex) { Console.Error.WriteLine("entity scan skipped: " + ex.Message); }
    // Models the walk above cannot reach: prop classes whose model comes from
    // game data (vdata subclasses - breakable props, sign props, banners)
    // instead of a world node or an entity `model` key. The caller mines every
    // `models/*.vmdl` string out of the map vpk and hands the list in, so a
    // poster shown only on such a prop still counts as placed (2026-10-04: the
    // subway advert posters, campus banners and theater posters were all
    // reported "unused" because of this).
    var extraModels = 0;
    if (args.Length > 5 && File.Exists(args[5]))
    {
        foreach (var line in File.ReadLines(args[5]))
        {
            var m = line.Trim().Replace('\\', '/');
            if (m.EndsWith(".vmdl", StringComparison.OrdinalIgnoreCase) && modelPaths.Add(m)) extraModels++;
        }
    }
    Console.Error.WriteLine($"{nodeCount} world node(s), {modelPaths.Count} distinct model(s) ({entModels} from entities, {extraModels} from the extra list)");

    // 2) Every mesh of every model: draw calls on matching materials -> UV islands.
    var rects = new Dictionary<string, Dictionary<string, (float u0, float v0, float u1, float v1, int quads, HashSet<string> models, float x0, float y0, float z0, float x1, float y1, float z1, bool hasPos)>>(StringComparer.OrdinalIgnoreCase);
    var meshesScanned = 0; var drawCallsHit = 0; var missingModels = 0;
    // Per placement: the draw call's tint (m_vTintColor). Overlays carry the
    // colour a mapper picked for that one decal there - Midtown's white
    // graffiti sheets show up orange, teal, grey... only through this.
    var tintOf = new Dictionary<string, Dictionary<string, float[]>>(StringComparer.OrdinalIgnoreCase);

    // Material groups ("skins") of the model being scanned: default-group
    // material -> the materials other groups put on the same triangles. A
    // poster case / banner model ships one material in its draw calls and
    // swaps the art per placement through a skin, so the alternates sample the
    // very same UV rects (2026-10-04: theater posters, campus banners and the
    // Broadway boards are only ever reached this way).
    Dictionary<string, List<string>> currentAlts = null;

    void ScanMesh(Mesh mesh, string modelPath)
    {
        var vbib = mesh.VBIB;
        var data = mesh.Data;
        if (vbib == null || data == null) return;
        meshesScanned++;
        var uvCache = new Dictionary<int, System.Numerics.Vector2[]>();
        var posCache = new Dictionary<int, System.Numerics.Vector3[]>();
        System.Numerics.Vector2[] UVsFor(int vbIndex)
        {
            if (uvCache.TryGetValue(vbIndex, out var cached)) return cached;
            var vb = vbib.VertexBuffers[vbIndex];
            var field = vb.InputLayoutFields.FirstOrDefault(f => f.SemanticName == "TEXCOORD" && f.SemanticIndex == 0);
            System.Numerics.Vector2[] uvs = null;
            if (field.SemanticName == "TEXCOORD")
            {
                try { uvs = ValveResourceFormat.Blocks.VBIB.GetVector2AttributeArray(vb, field); } catch { uvs = null; }
            }
            uvCache[vbIndex] = uvs;
            return uvs;
        }
        // Positions (model space) let the curation tell "one decal split by a
        // wall seam" from "two signs stacked in a gutterless atlas": the
        // former's pieces are adjacent in the world too, the latter aren't.
        System.Numerics.Vector3[] PosFor(int vbIndex)
        {
            if (posCache.TryGetValue(vbIndex, out var cached)) return cached;
            var vb = vbib.VertexBuffers[vbIndex];
            var field = vb.InputLayoutFields.FirstOrDefault(f => f.SemanticName == "POSITION");
            System.Numerics.Vector3[] pos = null;
            if (field.SemanticName == "POSITION")
            {
                try { pos = ValveResourceFormat.Blocks.VBIB.GetVector3AttributeArray(vb, field); } catch { pos = null; }
            }
            posCache[vbIndex] = pos;
            return pos;
        }
        foreach (var so in data.GetArray("m_sceneObjects"))
        {
            foreach (var dc in so.GetArray("m_drawCalls"))
            {
                var mat = dc.GetStringProperty("m_material", null) ?? dc.GetStringProperty("m_pMaterial", "");
                var matLower = mat.Replace('\\', '/').ToLowerInvariant();
                var targets = new List<string>();
                if (prefixes.Any(p => matLower.StartsWith(p))) targets.Add(mat);
                if (currentAlts != null && currentAlts.TryGetValue(matLower, out var alts))
                {
                    foreach (var alt in alts)
                    {
                        var altLower = alt.ToLowerInvariant();
                        if (prefixes.Any(p => altLower.StartsWith(p)) && !targets.Any(t => t.Equals(alt, StringComparison.OrdinalIgnoreCase)))
                            targets.Add(alt);
                    }
                }
                if (targets.Count == 0) continue;
                var vbInfos = dc.GetArray("m_vertexBuffers");
                if (vbInfos.Count == 0) continue;
                var vbIndex = (int)vbInfos[0].GetIntegerProperty("m_hBuffer", 0);
                var vbBind = (int)vbInfos[0].GetIntegerProperty("m_nBindOffsetBytes", 0);
                var ibInfo = dc.GetSubCollection("m_indexBuffer");
                var ibIndex = (int)ibInfo.GetIntegerProperty("m_hBuffer", 0);
                var ibBind = (int)ibInfo.GetIntegerProperty("m_nBindOffsetBytes", 0);
                var start = (int)dc.GetIntegerProperty("m_nStartIndex", 0);
                var count = (int)dc.GetIntegerProperty("m_nIndexCount", 0);
                var baseVertex = (int)dc.GetIntegerProperty("m_nBaseVertex", 0);
                if (vbIndex >= vbib.VertexBuffers.Count || ibIndex >= vbib.IndexBuffers.Count) continue;
                var uvs = UVsFor(vbIndex);
                if (uvs == null) continue;
                var vb = vbib.VertexBuffers[vbIndex];
                var vertexOffset = baseVertex + (vb.ElementSizeInBytes > 0 ? vbBind / (int)vb.ElementSizeInBytes : 0);
                var ib = vbib.IndexBuffers[ibIndex];
                var elem = (int)ib.ElementSizeInBytes;
                var idx = new int[count];
                for (var i = 0; i < count; i++)
                {
                    var at = ibBind + (start + i) * elem;
                    if (at + elem > ib.Data.Length) { count = i; break; }
                    idx[i] = elem == 2 ? BitConverter.ToUInt16(ib.Data, at) : (int)BitConverter.ToUInt32(ib.Data, at);
                }
                // Union-find over shared vertex indices -> islands (a poster quad).
                var parent = new Dictionary<int, int>();
                int Find(int a) { while (parent.TryGetValue(a, out var p) && p != a) { a = p; } return a; }
                void Union(int a, int b) { var ra = Find(a); var rb = Find(b); if (ra != rb) parent[ra] = rb; }
                for (var i = 0; i + 2 < count; i += 3)
                {
                    foreach (var k in new[] { idx[i], idx[i + 1], idx[i + 2] }) parent.TryAdd(k, k);
                    Union(idx[i], idx[i + 1]); Union(idx[i + 1], idx[i + 2]);
                }
                var pos = PosFor(vbIndex);
                var islands = new Dictionary<int, (float u0, float v0, float u1, float v1, int tris)>();
                var bounds = new Dictionary<int, (float x0, float y0, float z0, float x1, float y1, float z1)>();
                for (var i = 0; i + 2 < count; i += 3)
                {
                    var root = Find(idx[i]);
                    var cur = islands.TryGetValue(root, out var c) ? c : (float.MaxValue, float.MaxValue, float.MinValue, float.MinValue, 0);
                    var bb = bounds.TryGetValue(root, out var b) ? b : (float.MaxValue, float.MaxValue, float.MaxValue, float.MinValue, float.MinValue, float.MinValue);
                    foreach (var k in new[] { idx[i], idx[i + 1], idx[i + 2] })
                    {
                        var vi = k + vertexOffset;
                        if (vi < 0 || vi >= uvs.Length) continue;
                        var uv = uvs[vi];
                        cur.Item1 = Math.Min(cur.Item1, uv.X); cur.Item2 = Math.Min(cur.Item2, uv.Y);
                        cur.Item3 = Math.Max(cur.Item3, uv.X); cur.Item4 = Math.Max(cur.Item4, uv.Y);
                        if (pos != null && vi < pos.Length)
                        {
                            var p = pos[vi];
                            bb.Item1 = Math.Min(bb.Item1, p.X); bb.Item2 = Math.Min(bb.Item2, p.Y); bb.Item3 = Math.Min(bb.Item3, p.Z);
                            bb.Item4 = Math.Max(bb.Item4, p.X); bb.Item5 = Math.Max(bb.Item5, p.Y); bb.Item6 = Math.Max(bb.Item6, p.Z);
                        }
                    }
                    cur.Item5++;
                    islands[root] = cur;
                    bounds[root] = bb;
                }
                if (islands.Count == 0) continue;
                drawCallsHit++;
                float[] dcTint = null;
                try
                {
                    var t = dc.GetFloatArray("m_vTintColor");
                    if (t != null && t.Length >= 3) dcTint = new[] { t[0], t[1], t[2] };
                }
                catch { dcTint = null; }
                foreach (var target in targets)
                {
                    if (!rects.TryGetValue(target, out var perMat)) { perMat = new(); rects[target] = perMat; }
                    foreach (var (root, isl) in islands)
                    {
                        if (isl.u0 == float.MaxValue) continue;
                        var bb = bounds[root];
                        var hasPos = bb.x0 != float.MaxValue;
                        // One entry per (model, island): the curation needs each
                        // placement's pieces individually, with their world extents.
                        var key = modelPath + "|" + perMat.Count;
                        perMat[key] = (isl.u0, isl.v0, isl.u1, isl.v1, 1, new HashSet<string> { modelPath },
                            hasPos ? bb.x0 : 0, hasPos ? bb.y0 : 0, hasPos ? bb.z0 : 0, hasPos ? bb.x1 : 0, hasPos ? bb.y1 : 0, hasPos ? bb.z1 : 0, hasPos);
                        if (dcTint != null)
                        {
                            if (!tintOf.TryGetValue(target, out var tm)) { tm = new(); tintOf[target] = tm; }
                            tm[key] = dcTint;
                        }
                    }
                }
            }
        }
    }

    foreach (var modelPath in modelPaths.OrderBy(x => x))
    {
        using var mres = LoadRes(modelPath.EndsWith("_c") ? modelPath : modelPath + "_c");
        if (mres == null) { missingModels++; continue; }
        if (mres.DataBlock is not Model model) continue;
        currentAlts = null;
        try
        {
            var groups = model.Data.GetArray("m_materialGroups");
            if (groups != null && groups.Count > 1)
            {
                var first = groups[0].GetArray<string>("m_materials");
                var alts = new Dictionary<string, List<string>>(StringComparer.OrdinalIgnoreCase);
                for (var g = 1; g < groups.Count; g++)
                {
                    var other = groups[g].GetArray<string>("m_materials");
                    if (first == null || other == null) continue;
                    for (var i = 0; i < first.Length && i < other.Length; i++)
                    {
                        var from = (first[i] ?? "").Replace('\\', '/').ToLowerInvariant();
                        var to = (other[i] ?? "").Replace('\\', '/');
                        if (from.Length == 0 || to.Length == 0 || from == to.ToLowerInvariant()) continue;
                        if (!alts.TryGetValue(from, out var list)) { list = new List<string>(); alts[from] = list; }
                        if (!list.Any(x => x.Equals(to, StringComparison.OrdinalIgnoreCase))) list.Add(to);
                    }
                }
                if (alts.Count > 0) currentAlts = alts;
            }
        }
        catch (Exception ex) { Console.Error.WriteLine($"material groups skipped for {modelPath}: {ex.Message}"); }
        try
        {
            foreach (var (mesh, _, _) in model.GetEmbeddedMeshes()) ScanMesh(mesh, modelPath);
            foreach (var (_, meshName, _) in model.GetReferenceMeshNamesAndLoD())
            {
                using var meshRes = LoadRes(meshName + "_c");
                if (meshRes?.DataBlock is Mesh m) ScanMesh(m, modelPath);
            }
        }
        catch (Exception ex) { Console.Error.WriteLine($"skip {modelPath}: {ex.Message}"); }
    }
    Console.Error.WriteLine($"{meshesScanned} mesh(es) scanned, {drawCallsHit} draw call(s) on matching materials, {missingModels} model(s) not found");

    // 3) JSON out.
    var outDir = Path.GetDirectoryName(outFile);
    if (!string.IsNullOrEmpty(outDir)) Directory.CreateDirectory(outDir);
    using var fs = File.Create(outFile);
    using var w = new System.Text.Json.Utf8JsonWriter(fs, new System.Text.Json.JsonWriterOptions { Indented = true });
    w.WriteStartObject();
    w.WriteString("map", worldPath);
    w.WriteNumber("models", modelPaths.Count);
    w.WritePropertyName("materials");
    w.WriteStartObject();
    foreach (var (mat, perMat) in rects.OrderBy(k => k.Key))
    {
        w.WritePropertyName(mat);
        w.WriteStartArray();
        tintOf.TryGetValue(mat, out var matTints);
        foreach (var (rk, r) in perMat.OrderBy(kv => kv.Value.v0).ThenBy(kv => kv.Value.u0))
        {
            w.WriteStartObject();
            w.WriteNumber("u0", r.u0); w.WriteNumber("v0", r.v0); w.WriteNumber("u1", r.u1); w.WriteNumber("v1", r.v1);
            w.WriteNumber("quads", r.quads);
            w.WritePropertyName("models"); w.WriteStartArray(); foreach (var mp in r.models.OrderBy(x => x).Take(8)) w.WriteStringValue(mp); w.WriteEndArray();
            if (r.hasPos)
            {
                w.WritePropertyName("pos"); w.WriteStartArray();
                foreach (var v in new[] { r.x0, r.y0, r.z0, r.x1, r.y1, r.z1 }) w.WriteNumberValue(Math.Round(v, 2));
                w.WriteEndArray();
            }
            if (matTints != null && matTints.TryGetValue(rk, out var tint))
            {
                w.WritePropertyName("tint"); w.WriteStartArray();
                foreach (var c in tint) w.WriteNumberValue(Math.Round(c, 3));
                w.WriteEndArray();
            }
            w.WriteEndObject();
        }
        w.WriteEndArray();
    }
    w.WriteEndObject();
    w.WriteEndObject();
    w.Flush();
    Console.WriteLine($"wrote {rects.Count} material(s), {rects.Values.Sum(v => v.Count)} rect(s) -> {outFile}");
    return 0;
}

static int Heroes(string[] args)
{
    if (args.Length < 3)
    {
        Console.Error.WriteLine("usage: heroes <vpk> <destDir>");
        return 2;
    }
    var vpk = Path.GetFullPath(args[1]);
    var destDir = Path.GetFullPath(args[2]);
    Directory.CreateDirectory(destDir);

    using var package = new Package();
    package.Read(vpk);

    const string dirPrefix = "panorama/images/heroes/";
    // Lower rank = preferred.
    string[] suffixes = { "_card_psd", "_vertical_psd", "_sm_psd", "_mm_psd" };
    const string gloatSuffix = "_card_gloat_psd";
    var best = new Dictionary<string, (int rank, PackageEntry entry)>();
    var gloat = new Dictionary<string, PackageEntry>();

    foreach (var byExt in package.Entries)
    {
        foreach (var e in byExt.Value)
        {
            var full = e.GetFullPath();
            if (!full.StartsWith(dirPrefix, StringComparison.OrdinalIgnoreCase)) continue;
            if (!full.EndsWith(".vtex_c", StringComparison.OrdinalIgnoreCase)) continue;
            var name = full.Substring(dirPrefix.Length);
            if (name.Contains('/')) continue; // skip nested folders
            name = name[..^".vtex_c".Length];

            // The "gloat" card variant — decoded to <code>_gloat.png for the
            // hover effect. Collected separately from the primary card.
            if (name.EndsWith(gloatSuffix, StringComparison.OrdinalIgnoreCase))
            {
                gloat[name[..^gloatSuffix.Length]] = e;
                continue;
            }

            int rank = -1;
            string? code = null;
            for (int i = 0; i < suffixes.Length; i++)
            {
                if (name.EndsWith(suffixes[i], StringComparison.OrdinalIgnoreCase))
                {
                    code = name[..^suffixes[i].Length];
                    rank = i;
                    break;
                }
            }
            // No recognized suffix (e.g. hashed/critical variants) -> skip.
            if (code is null || code.Length == 0) continue;
            if (code.Contains("_card", StringComparison.OrdinalIgnoreCase)) continue;

            if (!best.TryGetValue(code, out var cur) || rank < cur.rank)
                best[code] = (rank, e);
        }
    }

    foreach (var kv in best.OrderBy(k => k.Key, StringComparer.Ordinal))
    {
        try
        {
            package.ReadEntry(kv.Value.entry, out var bytes);
            using var resource = new Resource();
            resource.Read(new MemoryStream(bytes));
            if (resource.DataBlock is not Texture tex) continue;
            var outPath = Path.Combine(destDir, kv.Key + ".png");
            WritePng(tex, outPath);
            Console.WriteLine(kv.Key + "\t" + outPath);

            // Decode the matching gloat card, if any.
            if (gloat.TryGetValue(kv.Key, out var ge))
            {
                try
                {
                    package.ReadEntry(ge, out var gbytes);
                    using var gres = new Resource();
                    gres.Read(new MemoryStream(gbytes));
                    if (gres.DataBlock is Texture gtex)
                        WritePng(gtex, Path.Combine(destDir, kv.Key + "_gloat.png"));
                }
                catch (Exception gex)
                {
                    Console.Error.WriteLine($"skip gloat {kv.Key}: {gex.Message}");
                }
            }
        }
        catch (Exception ex)
        {
            Console.Error.WriteLine($"skip {kv.Key}: {ex.Message}");
        }
    }
    return 0;
}

// Decode a Texture to a PNG file (creating parent dirs).
static void WritePng(Texture texture, string outFile)
{
    using var bitmap = texture.GenerateBitmap();
    var dir = Path.GetDirectoryName(outFile);
    if (!string.IsNullOrEmpty(dir))
        Directory.CreateDirectory(dir);
    using var image = SKImage.FromBitmap(bitmap);
    using var data = image.Encode(SKEncodedImageFormat.Png, 100);
    using var fs = File.Create(outFile);
    data.SaveTo(fs);
}

// Fallback lookup for when an exact .vsnd_c path isn't found: match by stem
// prefix. Handles version drift where a track gained a suffix (e.g. the events
// file references `music_idol_carry_lp.vsnd` but the pak has
// `music_idol_carry_lp_141bpm.vsnd_c`).
static PackageEntry? FindFuzzy(Package package, string internalPath)
{
    var noExt = internalPath.EndsWith(".vsnd_c", StringComparison.OrdinalIgnoreCase)
        ? internalPath[..^7]
        : internalPath;
    // Guard against a near-empty prefix matching (and returning) an arbitrary
    // short sound — that surfaces as a misleading "beep" preview.
    if (noExt.Trim('/').Length < 4)
        return null;
    PackageEntry? best = null;
    foreach (var byExt in package.Entries)
    {
        foreach (var e in byExt.Value)
        {
            var full = e.GetFullPath();
            if (full.EndsWith(".vsnd_c", StringComparison.OrdinalIgnoreCase) &&
                full.StartsWith(noExt, StringComparison.OrdinalIgnoreCase))
            {
                // Prefer the shortest match (closest to the requested stem).
                if (best is null || full.Length < best.GetFullPath().Length)
                    best = e;
            }
        }
    }
    return best;
}

// extractall <vpk> <destDir> [pathPrefix]
// Extracts every file (optionally only those under pathPrefix) into destDir,
// preserving the content-relative folder layout. Prints the count.
// decompileall <vpk> <destDir> [pathPrefix]
// Decompile EVERYTHING in a vpk into source form, preserving the folder
// structure: sounds → mp3/wav/aac, textures → png, other compiled resources →
// gltf <vpk> <internalPath.vmdl_c> <out.glb> — export a compiled model as glTF
// (mesh + skeleton + animations; materials skipped so Blender imports clean).
static int Gltf(string[] args)
{
    if (args.Length < 4)
    {
        Console.Error.WriteLine("usage: gltf <vpk> <internalPath.vmdl_c> <out.glb|.gltf> [--materials]");
        return 2;
    }
    var vpk = Path.GetFullPath(args[1]);
    var internalPath = args[2].Replace('\\', '/').TrimStart('/');
    var outFile = Path.GetFullPath(args[3]);
    // Textures make the export usable as a Blender starting point and let the
    // in-app 3D preview show the real thing; it costs a few seconds, so the
    // caller decides.
    var withMaterials = args.Any(a => a.Equals("--materials", StringComparison.OrdinalIgnoreCase));

    using var package = new Package();
    package.Read(vpk);
    var entry = package.FindEntry(internalPath);
    if (entry is null)
    {
        Console.Error.WriteLine($"entry not found: {internalPath}");
        return 1;
    }
    package.ReadEntry(entry, out var bytes);
    using var resource = new Resource { FileName = internalPath };
    resource.Read(new MemoryStream(bytes));

    var outDir = Path.GetDirectoryName(outFile);
    if (!string.IsNullOrEmpty(outDir))
        Directory.CreateDirectory(outDir);
    using var gameLoader = new GameFileLoader(package, vpk);
    var loader = new SafeShaderLoader(gameLoader);
    var exporter = new GltfModelExporter(loader)
    {
        ExportMaterials = withMaterials,
        ProgressReporter = new Progress<string>(s => Console.Error.WriteLine(s)),
    };
    exporter.Export(resource, outFile);
    Console.WriteLine($"exported {internalPath} -> {outFile}");
    return 0;
}

// decompiled text (KV3 etc.); anything that can't be decompiled is copied raw.
static int DecompileAll(string[] args)
{
    if (args.Length < 3)
    {
        Console.Error.WriteLine("usage: decompileall <vpk> <destDir> [pathPrefix]");
        return 2;
    }
    var vpk = Path.GetFullPath(args[1]);
    var destDir = Path.GetFullPath(args[2]);
    var prefix = args.Length >= 4 ? args[3].Replace('\\', '/').TrimStart('/') : "";

    using var package = new Package();
    package.Read(vpk);
    int decompiled = 0, raw = 0, fellBack = 0;

    string Prepare(string rel)
    {
        var dest = Path.Combine(destDir, rel.Replace('/', Path.DirectorySeparatorChar));
        var dir = Path.GetDirectoryName(dest);
        if (!string.IsNullOrEmpty(dir))
            Directory.CreateDirectory(dir);
        return dest;
    }

    foreach (var byExt in package.Entries)
    {
        foreach (var entry in byExt.Value)
        {
            var full = entry.GetFullPath();
            if (prefix.Length > 0 && !full.StartsWith(prefix, StringComparison.OrdinalIgnoreCase))
                continue;
            package.ReadEntry(entry, out var bytes);

            if (full.EndsWith("_c", StringComparison.OrdinalIgnoreCase))
            {
                try
                {
                    using var resource = new Resource();
                    resource.Read(new MemoryStream(bytes));
                    var noC = full[..^2]; // drop the trailing "_c"
                    if (resource.DataBlock is Sound snd)
                    {
                        var ext = snd.SoundType switch
                        {
                            Sound.AudioFileType.MP3 => "mp3",
                            Sound.AudioFileType.AAC => "aac",
                            _ => "wav",
                        };
                        var dest = Prepare(Path.ChangeExtension(noC, ext));
                        using var s = snd.GetSoundStream();
                        using var fs = File.Create(dest);
                        s.CopyTo(fs);
                    }
                    else if (resource.DataBlock is Texture tex)
                    {
                        WritePng(tex, Prepare(Path.ChangeExtension(noC, "png")));
                    }
                    else
                    {
                        using var content = FileExtract.Extract(resource, null, null);
                        File.WriteAllBytes(Prepare(noC), content.Data);
                    }
                    decompiled++;
                    continue;
                }
                catch
                {
                    fellBack++; // fall through to a raw copy
                }
            }
            File.WriteAllBytes(Prepare(full), bytes);
            raw++;
        }
    }
    Console.WriteLine($"decompiled {decompiled}, copied {raw} raw ({fellBack} fell back) -> {destDir}");
    return 0;
}

static int ExtractAll(string[] args)
{
    if (args.Length < 3)
    {
        Console.Error.WriteLine("usage: extractall <vpk> <destDir> [pathPrefix]");
        return 2;
    }
    var vpk = Path.GetFullPath(args[1]);
    var destDir = Path.GetFullPath(args[2]);
    var prefix = args.Length >= 4 ? args[3].Replace('\\', '/').TrimStart('/') : "";

    using var package = new Package();
    package.Read(vpk);
    var count = 0;
    foreach (var byExt in package.Entries)
    {
        foreach (var entry in byExt.Value)
        {
            var full = entry.GetFullPath();
            if (prefix.Length > 0 && !full.StartsWith(prefix, StringComparison.OrdinalIgnoreCase))
                continue;
            package.ReadEntry(entry, out var bytes);
            var dest = Path.Combine(destDir, full.Replace('/', Path.DirectorySeparatorChar));
            var dir = Path.GetDirectoryName(dest);
            if (!string.IsNullOrEmpty(dir))
                Directory.CreateDirectory(dir);
            File.WriteAllBytes(dest, bytes);
            count++;
        }
    }
    Console.WriteLine($"extracted {count} files -> {destDir}");
    return 0;
}

// list <vpk> [substring]
// crcs <vpk> [substring]
// Dump each entry's CRC32 (from the vpk index — no data is read) as
// "crc32hex<TAB>path", one per line. Used to detect pack files that are
// byte-identical to the game's originals.
static int Crcs(string[] args)
{
    if (args.Length < 2)
    {
        Console.Error.WriteLine("usage: crcs <vpk> [substring]");
        return 2;
    }
    var vpk = Path.GetFullPath(args[1]);
    string? filter = args.Length >= 3 ? args[2] : null;

    using var package = new Package();
    package.Read(vpk);

    var sb = new System.Text.StringBuilder();
    foreach (var byExt in package.Entries)
    {
        foreach (var entry in byExt.Value)
        {
            var full = entry.GetFullPath();
            if (filter is null || full.Contains(filter, StringComparison.OrdinalIgnoreCase))
                sb.Append(entry.CRC32.ToString("x8")).Append('\t').Append(full).Append('\n');
        }
    }
    Console.Out.Write(sb.ToString());
    return 0;
}

static int List(string[] args)
{
    if (args.Length < 2)
    {
        Console.Error.WriteLine("usage: list <vpk> [substring]");
        return 2;
    }
    var vpk = Path.GetFullPath(args[1]);
    string? filter = args.Length >= 3 ? args[2] : null;

    using var package = new Package();
    package.Read(vpk);

    foreach (var byExt in package.Entries)
    {
        foreach (var entry in byExt.Value)
        {
            var full = entry.GetFullPath();
            if (filter is null || full.Contains(filter, StringComparison.OrdinalIgnoreCase))
                Console.WriteLine(full);
        }
    }
    return 0;
}

// Decode an animated image (animated WebP above all: ffmpeg builds broadly
// fail on Twitter/Discord's animated WebP flavor, while Skia decodes exactly
// what Chrome does) into a PNG frame sequence. Prints "frames=N avg_ms=D".
static int WebpFrames(string[] args)
{
    if (args.Length < 3)
    {
        Console.Error.WriteLine("usage: webpframes <in.webp|image> <outDir> [maxFrames]");
        return 2;
    }
    var input = args[1];
    var outDir = args[2];
    var max = args.Length > 3 && int.TryParse(args[3], out var m) ? Math.Max(1, m) : 2000;
    using var codec = SKCodec.Create(input, out var codecResult);
    if (codec == null)
    {
        Console.Error.WriteLine($"cannot decode {input}: {codecResult}");
        return 1;
    }
    var frameInfo = codec.FrameInfo; // empty for still images
    var n = Math.Min(Math.Max(frameInfo.Length, 1), max);
    Directory.CreateDirectory(outDir);
    var info = new SKImageInfo(codec.Info.Width, codec.Info.Height, SKColorType.Rgba8888, SKAlphaType.Premul);
    using var bmp = new SKBitmap(info);
    long totalMs = 0;
    for (int i = 0; i < n; i++)
    {
        if (frameInfo.Length > 0)
        {
            // Sequential decode keeps the composited prior frame in bmp, so a
            // frame that builds on an earlier one has its base ready.
            var required = frameInfo[i].RequiredFrame;
            var opts = required >= 0 ? new SKCodecOptions(i, required) : new SKCodecOptions(i);
            if (required < 0) bmp.Erase(SKColors.Transparent);
            var r = codec.GetPixels(info, bmp.GetPixels(), opts);
            if (r != SKCodecResult.Success && r != SKCodecResult.IncompleteInput)
            {
                Console.Error.WriteLine($"frame {i}: {r}");
                return 1;
            }
            totalMs += Math.Max(frameInfo[i].Duration, 10);
        }
        else
        {
            var r = codec.GetPixels(info, bmp.GetPixels());
            if (r != SKCodecResult.Success && r != SKCodecResult.IncompleteInput)
            {
                Console.Error.WriteLine($"decode: {r}");
                return 1;
            }
        }
        using var img = SKImage.FromBitmap(bmp);
        using var data = img.Encode(SKEncodedImageFormat.Png, 100);
        using var fs = File.Create(Path.Combine(outDir, $"f_{i + 1:D5}.png"));
        data.SaveTo(fs);
    }
    Console.WriteLine($"frames={n} avg_ms={(frameInfo.Length > 0 ? totalMs / n : 0)}");
    return 0;
}

// Filter a model DMX's face sets by material (Dynamic Paintings combo models:
// each card ships arch mesh + its quad as ONE fused DMX; "keep dynpaint"
// yields a quad-only DMX - optionally retargeted to a per-card material so
// every sign can carry its own animation - while "drop dynpaint" yields the
// bare arch). Vertex data is left as-is; the compiler strips unreferenced
// vertices.
//
// Optional rigid move (yaw about Z in degrees, then a translation): re-hosts a
// quad authored in one prop's model space onto another prop. Baked into the
// vertices because the compiler ignores a RenderMeshFile's import_translation
// / import_rotation for DMX meshes (measured 2026-10-04: identity). Points get
// R*p + t, normals and tangents R*n.
static int DmxSplit(string[] args)
{
    if (args.Length < 5)
    {
        Console.Error.WriteLine("usage: dmxsplit <in.dmx> <out.dmx> <keep|drop|rename> <materialSubstring> [newMaterialPath] [yawDeg tx ty tz]");
        return 2;
    }
    var inPath = Path.GetFullPath(args[1]);
    var outPath = Path.GetFullPath(args[2]);
    var mode = args[3]; // keep | drop | rename (rename = keep all, retarget matches)
    var keepMode = mode == "keep";
    var needle = args[4];
    var newMat = args.Length > 5 ? args[5] : null;

    var dm = Datamodel.Datamodel.Load(inPath);
    int kept = 0, removed = 0, renamed = 0;
    foreach (var el in dm.AllElements.ToList())
    {
        if (el.ClassName != "DmeMesh")
        {
            continue;
        }
        if (el["faceSets"] is not Datamodel.ElementArray faceSets)
        {
            continue;
        }
        var keep = new List<Datamodel.Element>();
        foreach (var fsObj in faceSets.ToList())
        {
            if (fsObj is not Datamodel.Element fs)
            {
                continue;
            }
            var matEl = fs["material"] as Datamodel.Element;
            var mtl = matEl?["mtlName"] as string ?? "";
            var match = mtl.Contains(needle, StringComparison.OrdinalIgnoreCase);
            var keepThis = mode == "rename" || (keepMode ? match : !match);
            if (keepThis)
            {
                if (match && newMat != null && matEl != null)
                {
                    matEl["mtlName"] = newMat;
                    renamed++;
                }
                keep.Add(fs);
                kept++;
            }
            else
            {
                removed++;
            }
        }
        faceSets.Clear();
        foreach (var fs in keep)
        {
            faceSets.Add(fs);
        }
    }
    var moved = 0;
    if (args.Length > 9)
    {
        var inv = System.Globalization.CultureInfo.InvariantCulture;
        var yaw = double.Parse(args[6], inv) * Math.PI / 180.0;
        var (cs, sn) = ((float)Math.Cos(yaw), (float)Math.Sin(yaw));
        var t = new System.Numerics.Vector3(float.Parse(args[7], inv), float.Parse(args[8], inv), float.Parse(args[9], inv));
        System.Numerics.Vector3 Rot(System.Numerics.Vector3 v) => new(v.X * cs - v.Y * sn, v.X * sn + v.Y * cs, v.Z);
        foreach (var el in dm.AllElements.ToList())
        {
            if (el.ClassName != "DmeVertexData") continue;
            foreach (var name in el.Keys.ToList())
            {
                var isPoint = name.StartsWith("position", StringComparison.OrdinalIgnoreCase);
                var isDir = name.StartsWith("normal", StringComparison.OrdinalIgnoreCase)
                    || name.StartsWith("tangent", StringComparison.OrdinalIgnoreCase)
                    || name.StartsWith("binormal", StringComparison.OrdinalIgnoreCase);
                if (!isPoint && !isDir) continue;
                if (el[name] is IList<System.Numerics.Vector3> v3)
                {
                    for (var i = 0; i < v3.Count; i++) v3[i] = isPoint ? Rot(v3[i]) + t : Rot(v3[i]);
                    if (isPoint) moved += v3.Count;
                }
                else if (el[name] is IList<System.Numerics.Vector4> v4 && isDir)
                {
                    for (var i = 0; i < v4.Count; i++)
                    {
                        var r = Rot(new System.Numerics.Vector3(v4[i].X, v4[i].Y, v4[i].Z));
                        v4[i] = new System.Numerics.Vector4(r, v4[i].W);
                    }
                }
            }
        }
        if (moved == 0)
        {
            Console.Error.WriteLine("dmxsplit: move requested but no position data found");
            return 1;
        }
    }
    Directory.CreateDirectory(Path.GetDirectoryName(outPath)!);
    dm.Save(outPath, "binary", 9);
    Console.WriteLine($"facesets: kept {kept}, removed {removed}, retargeted {renamed}" + (moved > 0 ? $", moved {moved} vertex position(s)" : ""));
    return kept > 0 ? 0 : 1;
}


// matrefs <pak> <out.tsv> [pathPrefixes,comma,separated]
// One line per compiled material: "<material.vmat>\t<texture.vtex>;<texture.vtex>;...".
// A poster sheet's colour texture is usually sampled by SEVERAL materials (the
// wall overlay plus "_surface" / prop variants); replacing the art means
// recompiling every one of them, so the manifest needs the full list. The
// texture references sit as plain strings in each vmat_c's reference block, so
// this is a byte scan of every material in one process - no decompile.
static int MatRefs(string[] args)
{
    if (args.Length < 3)
    {
        Console.Error.WriteLine("usage: matrefs <pak> <out.tsv> [pathPrefixes,comma,separated]");
        return 2;
    }
    var pak = Path.GetFullPath(args[1]);
    var outFile = Path.GetFullPath(args[2]);
    var prefixes = (args.Length > 3 ? args[3] : "")
        .Split(',', StringSplitOptions.RemoveEmptyEntries | StringSplitOptions.TrimEntries)
        .Select(p => p.Replace('\\', '/').ToLowerInvariant()).ToArray();
    using var package = new Package();
    package.Read(pak);
    var rx = new System.Text.RegularExpressions.Regex(@"[A-Za-z0-9_/\-\.]+\.vtex", System.Text.RegularExpressions.RegexOptions.Compiled);
    var count = 0;
    using var w = new StreamWriter(outFile, false, new System.Text.UTF8Encoding(false));
    if (!package.Entries.TryGetValue("vmat_c", out var mats))
    {
        Console.Error.WriteLine("no vmat_c entries in the pak");
        return 1;
    }
    foreach (var e in mats)
    {
        var full = e.GetFullPath().Replace('\\', '/');
        var lower = full.ToLowerInvariant();
        if (prefixes.Length > 0 && !prefixes.Any(p => lower.StartsWith(p))) continue;
        byte[] bytes;
        try { package.ReadEntry(e, out bytes); } catch { continue; }
        // Latin1 keeps every byte as one char, so offsets and ASCII runs survive.
        var text = System.Text.Encoding.Latin1.GetString(bytes);
        var refs = new SortedSet<string>(StringComparer.OrdinalIgnoreCase);
        foreach (System.Text.RegularExpressions.Match m in rx.Matches(text))
        {
            var v = m.Value.TrimStart('/', '.');
            if (v.Contains('/')) refs.Add(v.ToLowerInvariant());
        }
        w.Write(full[..^2]); // drop "_c"
        w.Write('\t');
        w.WriteLine(string.Join(";", refs));
        count++;
    }
    Console.WriteLine($"{count} material(s) -> {outFile}");
    return 0;
}

/// <summary>
/// A file loader that never lets a compiled SHADER take the extract down.
/// Game patches ship newer .vcs versions before ValveResourceFormat learns
/// them (2026-09-29: Deadlock moved to vcs 72 while VRF 20.0 reads "59 through
/// 71"), and VRF's material/model extraction only consults the shader for
/// nicer texture-input names - its built-in basic provider covers the common
/// shaders. Everything else resolves through the real game loader unchanged.
/// A shader that fails to load is reported once on stderr and treated as
/// absent, so posters, hero textures and model kits keep working across a
/// shader-format bump instead of failing every material with "Only VCS file
/// versions N through M are supported".
/// </summary>
sealed class SafeShaderLoader : IFileLoader
{
    private readonly IFileLoader inner;
    /// <summary>Shaders to consult FIRST: the compiler's own (see MaterialCmd).</summary>
    private readonly IFileLoader? preferredShaders;
    private static readonly HashSet<string> warned = new(StringComparer.OrdinalIgnoreCase);

    public SafeShaderLoader(IFileLoader inner, IFileLoader? preferredShaders = null)
    {
        this.inner = inner;
        this.preferredShaders = preferredShaders;
    }

    public Resource? LoadFile(string file) => inner.LoadFile(file);
    public Resource? LoadFileCompiled(string file) => inner.LoadFileCompiled(file);
    public Stream? GetFileStream(string file) => inner.GetFileStream(file);

    public ValveResourceFormat.CompiledShader.ShaderCollection? LoadShader(string shaderName)
    {
        if (preferredShaders is not null)
        {
            try
            {
                var s = preferredShaders.LoadShader(shaderName);
                if (s is not null)
                    return s;
            }
            catch (Exception ex)
            {
                if (warned.Add("compiler:" + shaderName))
                    Console.Error.WriteLine($"warning: compiler shader {shaderName} unreadable ({ex.Message.Trim()}) - trying the game's");
            }
        }
        try
        {
            return inner.LoadShader(shaderName);
        }
        catch (Exception ex)
        {
            if (warned.Add(shaderName))
                Console.Error.WriteLine($"warning: shader {shaderName} unreadable ({ex.Message.Trim()}) - extracting without it");
            return null;
        }
    }
}
