import { useEffect, useRef, useState } from "react";
import { convertFileSrc } from "@tauri-apps/api/core";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { extractVideoAudio, importDigimod, probeAudio, processAudio, type HeroPortrait, type UiModVpk } from "../lib/api";
import { cHeroRoster, cListUiMods } from "../lib/dataCache";
import { videoThumb } from "../lib/videoThumbs";
import { playableSrc, releaseMediaUrl } from "../lib/mediaUrl";
import { Waveform } from "./Waveform";
import { useToast } from "./Toaster";
import type { DigiEntry, DigimodConfig, DigiSound } from "../types";

/**
 * Jumpscares/Deaths tab — configures the MoonahMasterUI HUD mod, which compiles
 * from embedded templates: drop in videos (any format — converted to VP9 webm
 * at compile) or PNGs, optional sounds, set the chances, done. Existing
 * MoonahMasterUI paks (and legacy DigiMaster ones) can be imported wholesale: config, webms, images, and
 * sounds all come back out as editable entries.
 */
const VIDEO_FILTERS = [
  { name: "Video", extensions: ["webm", "mp4", "mov", "mkv", "avi", "gif"] },
];
const IMAGE_FILTERS = [{ name: "Image (PNG)", extensions: ["png"] }];
const AUDIO_FILTERS = [
  { name: "Audio", extensions: ["mp3", "wav", "flac", "ogg", "m4a", "aac"] },
];
/** OS-drop routing (the picker filters, as tests). Images accept more than
 *  PNG because the compile sniffs and converts (see stage_as_png). */
const DROP_VIDEO = /\.(webm|mp4|mov|mkv|avi|gif)$/i;
const DROP_IMAGE = /\.(png|jpe?g|webp|bmp)$/i;
const DROP_AUDIO = /\.(mp3|wav|flac|ogg|m4a|aac)$/i;

/** The three trigger lists an entry can live in. */
type ListKey = "scares" | "deaths" | "misses";

/** Default watched ability for a new miss entry: Holliday's Spirit Lasso,
 *  the HUD class the progress bar carries while it runs. */
const DEFAULT_MISS_ABILITY = "ability_gravity_lasso";
const DEFAULT_MISS_HERO = "hero_astro";

/** Ready-made "what to watch" choices for a miss entry, one per supported
 *  hero ability with ITS tuned timing (the window/grace numbers are measured
 *  per ability, never shared). Only Holliday's Spirit Lasso so far; a free
 *  "Custom" / "Any ability" mode is deliberately not offered until it has
 *  been fleshed out. */
const MISS_PRESETS: {
  key: string;
  label: string;
  ability: string;
  hero: string;
  missUnder?: number;
  hitGrace?: number;
}[] = [
  // Live-tuned 2026-10-24: the lasso's cast window shows the bar for ~0.52 s
  // hit or miss (Miss window 0.55), and on a hit the bar is back within
  // ~0.27 s of the cast window ending (Hit grace). The hit video fires the
  // instant the bar returns; the miss video waits out the grace.
  { key: "lasso", label: "Holliday: Spirit Lasso", ability: DEFAULT_MISS_ABILITY, hero: DEFAULT_MISS_HERO, missUnder: 0.55, hitGrace: 0.27 },
];
/** The preset an entry's ability/hero match; the first preset when none does
 *  (an older entry), so the dropdown always shows a real choice. */
function missPresetOf(e: DigiEntry): string {
  const a = (e.ability ?? "").trim();
  const h = (e.hero ?? "").trim();
  return MISS_PRESETS.find((p) => p.ability === a && p.hero === h)?.key ?? MISS_PRESETS[0].key;
}

/** Stable empty list so `config.misses ?? EMPTY` keeps effect deps steady. */
const EMPTY: DigiEntry[] = [];

export const DEFAULT_DIGIMOD: DigimodConfig = {
  title: "",
  rngInterval: 60,
  scareChance: 3,
  deathChance: 100,
  scares: [],
  deaths: [],
  misses: [],
  missChance: 100,
  missDebug: true,
  sounds: [],
};

/** Inline player for a library sound. Linux can't stream asset:// into a
 *  media element, so it plays from a blob: URL made when first needed. */
function LibraryAudio({ path }: { path: string }) {
  const [src, setSrc] = useState<string | undefined>(undefined);
  useEffect(() => {
    let cancelled = false;
    let made: string | undefined;
    void playableSrc(convertFileSrc(path)).then((u) => {
      if (cancelled) return releaseMediaUrl(u);
      made = u;
      setSrc(u);
    });
    return () => {
      cancelled = true;
      releaseMediaUrl(made);
    };
  }, [path]);
  return <audio src={src} controls preload="none" className="h-7 w-36 shrink-0" />;
}

function baseName(p: string): string {
  return p.replace(/\\/g, "/").split("/").pop() ?? p;
}

function makeSoundId(path: string, existing: DigiSound[]): string {
  let base = baseName(path)
    .replace(/\.[^.]+$/, "")
    .replace(/[^a-z0-9]+/gi, "_")
    .toLowerCase()
    .replace(/^_+|_+$/g, "");
  if (!base) base = "sound";
  let id = base;
  let n = 2;
  while (existing.some((s) => s.id === id)) id = `${base}_${n++}`;
  return id;
}

function makeId(path: string, existing: DigiEntry[]): string {
  let base = baseName(path)
    .replace(/\.[^.]+$/, "")
    .replace(/[^a-z0-9]+/gi, "_")
    .toLowerCase()
    .replace(/^_+|_+$/g, "");
  if (!base) base = "entry";
  let id = base;
  let n = 2;
  while (existing.some((e) => e.id === id)) id = `${base}_${n++}`;
  return id;
}

/** Still-image video card: the backend renders a one-time ffmpeg thumbnail
 *  (disk-cached), so the webview NEVER decodes video at rest — only the one
 *  clip you're hovering plays. */
function VideoPreview({ path, ffmpegPath }: { path: string; ffmpegPath?: string }) {
  const [thumb, setThumb] = useState<string | null | "pending">("pending");
  const [hover, setHover] = useState(false);
  useEffect(() => {
    let live = true;
    setThumb("pending");
    videoThumb(path, ffmpegPath).then((t) => {
      if (live) setThumb(t);
    });
    return () => {
      live = false;
    };
  }, [path, ffmpegPath]);
  if (hover) {
    return (
      <video
        src={convertFileSrc(path)}
        // The thumb doubles as the poster: without it the element paints a
        // black frame for the instant before the first frame decodes.
        poster={typeof thumb === "string" ? thumb : undefined}
        muted
        loop
        autoPlay
        playsInline
        onMouseLeave={() => setHover(false)}
        className="h-full w-full object-cover"
      />
    );
  }
  return (
    <div
      onMouseEnter={() => setHover(true)}
      className="relative h-full w-full cursor-pointer"
      title="Hover to play"
    >
      {thumb === "pending" ? (
        <div className="h-full w-full animate-pulse bg-zinc-900" />
      ) : thumb === null ? (
        <div className="flex h-full w-full items-center justify-center bg-zinc-900 text-[11px] text-zinc-600">
          no preview
        </div>
      ) : (
        <img src={thumb} className="h-full w-full object-cover" alt="" />
      )}
      <span className="absolute inset-0 flex items-center justify-center">
        <span className="rounded-full bg-black/55 px-2.5 py-1 text-sm text-white/90">▶</span>
      </span>
    </div>
  );
}

/** Labeled control cell — same layout the other sound editors use. */
function Field({ label, children }: { label: string; children: React.ReactNode }) {
  return (
    <label className="flex flex-col gap-1">
      <span className="text-[11px] font-medium text-zinc-500">{label}</span>
      {children}
    </label>
  );
}

/** Slider + number pair for the settings row. */
function SettingSlider({
  label,
  suffix,
  min,
  max,
  value,
  onChange,
}: {
  label: string;
  suffix: string;
  min: number;
  max: number;
  value: number;
  onChange: (v: number) => void;
}) {
  return (
    <label className="flex min-w-[13rem] flex-1 flex-col gap-1">
      <span className="flex items-baseline justify-between text-[11px] text-zinc-400">
        {label}
        <span className="font-semibold text-zinc-200">
          {value}
          {suffix}
        </span>
      </span>
      <input
        type="range"
        min={min}
        max={max}
        value={value}
        onChange={(e) => onChange(Number(e.target.value))}
        className="h-1.5 w-full cursor-pointer accent-red-500"
      />
    </label>
  );
}

/** Per-tab copy: the sidebar splits the one MoonahMasterUI config into three
 *  tabs (Jumpscares / Death media / Ability misses) that each show their own
 *  list and knobs. Import, the shared sound library and the compile note
 *  appear on every tab because they belong to the whole pak. */
const SECTION_COPY: Record<ListKey, { title: string; hint: string; blurb: string }> = {
  scares: {
    title: "Jumpscares",
    hint: "random RNG rolls while you play",
    blurb: "random videos and images on a timer, rebuilt on compile",
  },
  deaths: {
    title: "Death media",
    hint: "plays when your respawn timer appears",
    blurb: "a video or image every time you die, rebuilt on compile",
  },
  misses: {
    title: "Ability hit / miss",
    hint: "plays when a watched ability misses, or hits",
    blurb: "a video when a watched ability misses or hits, rebuilt on compile",
  },
};

export function DigimodTab({
  section,
  showMissChance,
  registerDropHandler,
  dragOver,
  config,
  addonsDir,
  helperPath,
  pakPath,
  ffmpegPath,
  onChange,
}: {
  /** Which of the three lists this tab edits (see SECTION_COPY). */
  section: ListKey;
  /** Settings > "Ability video chance slider": off = the knob stays hidden
   *  and every watched hit/miss plays (100%). */
  showMissChance: boolean;
  /** OS-level file drops: the app forwards dropped paths while one of the
   *  UI mods tabs is open (videos/images -> this tab's list, audio -> the
   *  shared sound library). */
  registerDropHandler: (fn: ((paths: string[]) => void) | null) => void;
  /** True while files are being dragged over the window (drop highlight). */
  dragOver: boolean;
  config: DigimodConfig;
  addonsDir: string;
  helperPath: string;
  /** The game pak: the hero roster for death entries' "Killed by". */
  pakPath: string;
  ffmpegPath: string;
  onChange: (next: DigimodConfig) => void;
}) {
  const { push } = useToast();
  const copy = SECTION_COPY[section];
  const patch = (p: Partial<DigimodConfig>) => onChange({ ...config, ...p });
  const sounds = config.sounds ?? [];
  const misses = config.misses ?? EMPTY;
  const allEntries = [...config.scares, ...config.deaths, ...misses];
  const listOf = (list: ListKey): DigiEntry[] => (list === "misses" ? misses : config[list]);

  // Clip editor: which sound row is expanded + the shared preview player.
  const [editSound, setEditSound] = useState<string | null>(null);
  const [previewing, setPreviewing] = useState<string | null>(null);
  const playerRef = useRef<HTMLAudioElement | null>(null);
  useEffect(
    () => () => {
      playerRef.current?.pause();
    },
    [],
  );

  // Source durations, cached: sounds via ffprobe (also refreshed by the clip
  // editor's waveform decode), videos via a metadata-only <video> element.
  // Everything timing-related (clip lengths, sync buttons) reads these.
  const [audioDur, setAudioDur] = useState<Record<string, number>>({});
  const [videoDur, setVideoDur] = useState<Record<string, number>>({});
  // Death media: the playable heroes for "Killed by" (the game's own roster).
  const [heroes, setHeroes] = useState<HeroPortrait[]>([]);
  useEffect(() => {
    if (section !== "deaths" || !helperPath || !pakPath) return;
    let live = true;
    cHeroRoster(helperPath, pakPath)
      .then((r) => {
        if (!live) return;
        setHeroes(
          r.filter((h) => !h.experimental).sort((a, b) => a.displayName.localeCompare(b.displayName)),
        );
      })
      .catch(() => {});
    return () => {
      live = false;
    };
  }, [section, helperPath, pakPath]);
  const heroName = (code: string) => heroes.find((h) => h.codename === code)?.displayName ?? code;
  const probing = useRef<Set<string>>(new Set());
  useEffect(() => {
    for (const s of sounds) {
      if (audioDur[s.id] !== undefined || probing.current.has(s.id)) continue;
      probing.current.add(s.id);
      probeAudio(s.sourceAudio, ffmpegPath || undefined)
        .then((p) => setAudioDur((d) => ({ ...d, [s.id]: p.duration })))
        .catch(() => {});
    }
    for (const e of allEntries) {
      if (e.kind !== "video" || videoDur[e.id] !== undefined || probing.current.has(e.id)) continue;
      probing.current.add(e.id);
      const v = document.createElement("video");
      v.preload = "metadata";
      v.onloadedmetadata = () => {
        if (Number.isFinite(v.duration)) setVideoDur((d) => ({ ...d, [e.id]: v.duration }));
        v.src = "";
      };
      v.onerror = () => {
        v.src = "";
      };
      v.src = convertFileSrc(e.sourceMedia);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [sounds, config.scares, config.deaths, misses]);

  /** Effective clip length of a sound (trim window, else source length). */
  function clipLen(s: DigiSound): number | null {
    const start = s.trimStart ?? 0;
    if ((s.trimEnd ?? 0) > start) return (s.trimEnd ?? 0) - start;
    const dur = audioDur[s.id];
    return dur !== undefined ? Math.max(0, dur - start) : null;
  }

  const fmt = (n: number) => (Math.round(n * 100) / 100).toString();

  /** Clip the sound's trim window to `secs` (keeps the clip's start point). */
  function clipSoundTo(s: DigiSound, secs: number) {
    const start = s.trimStart ?? 0;
    updateSound(s.id, { trimEnd: Math.round((start + secs) * 100) / 100 });
    const uses = allEntries.filter((e) => e.soundId === s.id).length;
    if (uses > 1) push("info", `"${s.name}" is used by ${uses} videos - all of them get the ${fmt(secs)}s clip`);
  }

  /** Play a sound the way it will ship: trims, gain, and fades applied. */
  async function previewClip(s: DigiSound) {
    playerRef.current?.pause();
    setPreviewing(s.id);
    try {
      const end =
        s.trimEnd && s.trimEnd > (s.trimStart ?? 0)
          ? s.trimEnd
          : (await probeAudio(s.sourceAudio, ffmpegPath || undefined)).duration;
      const wav = await processAudio({
        sourcePath: s.sourceAudio,
        trimStart: s.trimStart ?? 0,
        trimEnd: end,
        gainDb: s.gainDb ?? 0,
        fadeIn: s.fadeIn ?? 0,
        fadeOut: s.fadeOut ?? 0,
        ffmpegPath: ffmpegPath || undefined,
      });
      const audio = new Audio(await playableSrc(convertFileSrc(wav)));
      playerRef.current = audio;
      audio.onended = () => setPreviewing((p) => (p === s.id ? null : p));
      await audio.play();
    } catch (e) {
      push("error", `Preview failed: ${e}`);
      setPreviewing(null);
    }
  }

  // One-time migration from the pre-library shape: entries that carried
  // their own sourceAudio get it lifted into a shared sound.
  useEffect(() => {
    const legacy = allEntries.filter(
      (e) => e.sourceAudio && !e.soundId,
    );
    if (legacy.length === 0) return;
    const lib: DigiSound[] = [...(config.sounds ?? [])];
    const soundFor = (e: DigiEntry): string => {
      const existing = lib.find((s) => s.sourceAudio === e.sourceAudio);
      if (existing) return existing.id;
      let id = makeSoundId(e.sourceAudio ?? "sound", lib);
      lib.push({
        id,
        name: baseName(e.sourceAudio ?? "sound").replace(/\.[^.]+$/, ""),
        sourceAudio: e.sourceAudio ?? "",
        volume: e.volume ?? 3,
      });
      return id;
    };
    const lift = (list: DigiEntry[]) =>
      list.map((e) =>
        e.sourceAudio && !e.soundId
          ? { ...e, soundId: soundFor(e), sourceAudio: null }
          : e,
      );
    onChange({
      ...config,
      scares: lift(config.scares),
      deaths: lift(config.deaths),
      misses: lift(misses),
      sounds: lib,
    });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [config]);

  function updateSound(id: string, p: Partial<DigiSound>) {
    patch({ sounds: sounds.map((s) => (s.id === id ? { ...s, ...p } : s)) });
  }

  function removeSound(id: string) {
    const strip = (list: DigiEntry[]) =>
      list.map((e) => (e.soundId === id ? { ...e, soundId: null } : e));
    onChange({
      ...config,
      sounds: sounds.filter((s) => s.id !== id),
      scares: strip(config.scares),
      deaths: strip(config.deaths),
      misses: strip(misses),
    });
  }

  /** File-pick sounds and build library rows (no state change — callers
   *  fold the result into ONE onChange so nothing races). */
  function soundsFromPaths(paths: string[]): DigiSound[] {
    const out: DigiSound[] = [];
    for (const p of paths) {
      const id = makeSoundId(p, [...sounds, ...out]);
      out.push({ id, name: baseName(p).replace(/\.[^.]+$/, ""), sourceAudio: p, volume: 3 });
    }
    return out;
  }

  async function pickSoundFiles(): Promise<DigiSound[]> {
    const picked = await openDialog({ multiple: true, filters: AUDIO_FILTERS });
    const paths = typeof picked === "string" ? [picked] : (picked ?? []);
    return soundsFromPaths(paths);
  }

  async function addSoundsToLibrary() {
    const ns = await pickSoundFiles();
    if (ns.length > 0) patch({ sounds: [...sounds, ...ns] });
  }

  /** Entry dropdown picked "add new": add to library + assign, atomically. */
  async function addSoundForEntry(list: ListKey, entryId: string) {
    const ns = await pickSoundFiles();
    if (ns.length === 0) return;
    const assigned = ns[ns.length - 1].id;
    onChange({
      ...config,
      sounds: [...sounds, ...ns],
      [list]: listOf(list).map((e) => (e.id === entryId ? { ...e, soundId: assigned } : e)),
    });
  }

  // Installed MoonahMasterUI/DigiMaster paks — offered for one-click import.
  const [digiPaks, setDigiPaks] = useState<UiModVpk[]>([]);
  const [importing, setImporting] = useState<string | null>(null);
  /** The shared sound library folds away: entries pick sounds from their own
   *  dropdown, so the full list only matters when editing clips. */
  const [libraryOpen, setLibraryOpen] = useState(false);

  // OS drops while this tab is open: media joins THIS tab's list, audio the
  // shared library, anything else gets told what is accepted. Re-registered
  // on every config change so the closure always adds onto current state.
  useEffect(() => {
    registerDropHandler((paths) => {
      const videos = paths.filter((p) => DROP_VIDEO.test(p));
      const images = paths.filter((p) => DROP_IMAGE.test(p));
      const audio = paths.filter((p) => DROP_AUDIO.test(p));
      if (videos.length === 0 && images.length === 0 && audio.length === 0) {
        push("error", "Drop videos (mp4/webm/mov/gif), images (png/jpg) or sounds (mp3/wav/ogg) here");
        return;
      }
      void addEntryPaths(
        section,
        [
          ...videos.map((path) => ({ path, kind: "video" as const })),
          ...images.map((path) => ({ path, kind: "image" as const })),
        ],
        soundsFromPaths(audio),
      );
    });
    return () => registerDropHandler(null);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [section, config]);

  useEffect(() => {
    if (!addonsDir) return;
    cListUiMods(addonsDir)
      .then((mods) => setDigiPaks(mods.filter((m) => m.hasDigi)))
      .catch(() => {});
  }, [addonsDir]);

  async function runImport(vpk: string) {
    if (!helperPath) {
      push("error", "vpk helper not configured (Setup)");
      return;
    }
    setImporting(vpk);
    try {
      const imp = await importDigimod(helperPath, vpk);
      const have = new Set(allEntries.map((e) => e.id));
      // Library first: imported sounds slot in unless the id is taken.
      const haveSounds = new Set(sounds.map((s) => s.id));
      const newSounds: DigiSound[] = imp.sounds
        .filter((s) => !haveSounds.has(s.id))
        .map((s) => ({ id: s.id, name: s.name, sourceAudio: s.sourceAudio, volume: s.volume }));
      const soundKnown = new Set([...haveSounds, ...newSounds.map((s) => s.id)]);
      const adopt = (list: typeof imp.scares): DigiEntry[] =>
        list
          .filter((e) => !have.has(e.id))
          .map((e) => ({
            id: e.id,
            name: e.name,
            kind: e.kind === "image" ? "image" : "video",
            sourceMedia: e.sourceMedia,
            show: e.show,
            preset: e.preset === "banner" || e.preset === "badge" ? e.preset : "fullscreen",
            soundId: e.soundId && soundKnown.has(e.soundId) ? e.soundId : null,
            ability: e.ability ?? undefined,
            hero: e.hero ?? undefined,
            missUnder: e.missUnder ?? 0.4,
            hitGrace: e.hitGrace ?? 0.6,
            onHit: e.onHit === true,
            anim: e.anim === "slide" || e.anim === "fade" || e.anim === "pop" ? e.anim : undefined,
            enterSecs: e.enterSecs ?? undefined,
            exitSecs: e.exitSecs ?? undefined,
            motion: e.motion === "spin" || e.motion === "orbit" ? e.motion : undefined,
            motionSecs: e.motionSecs ?? undefined,
            posX: e.posX ?? undefined,
            posY: e.posY ?? undefined,
            size: e.size ?? undefined,
            blink: e.blink === true,
            blinkOn: e.blinkOn ?? undefined,
            blinkOff: e.blinkOff ?? undefined,
            aboveHud: e.aboveHud === true,
            killedBy: e.killedBy && e.killedBy.length ? e.killedBy : undefined,
          }));
      const scares = adopt(imp.scares);
      const deaths = adopt(imp.deaths);
      const impMisses = imp.misses ?? [];
      const newMisses = adopt(impMisses);
      onChange({
        ...config,
        title: imp.title ?? config.title,
        rngInterval: imp.rngInterval,
        scareChance: imp.scareChance,
        deathChance: imp.deathChance,
        scares: [...config.scares, ...scares],
        deaths: [...config.deaths, ...deaths],
        misses: [...misses, ...newMisses],
        sounds: [...sounds, ...newSounds],
      });
      const skipped =
        imp.scares.length + imp.deaths.length + impMisses.length -
        scares.length - deaths.length - newMisses.length;
      push(
        "success",
        `Imported ${scares.length} scare(s) + ${deaths.length} death(s)` +
          (newMisses.length > 0 ? ` + ${newMisses.length} ability miss(es)` : "") +
          (skipped > 0 ? ` (${skipped} already here)` : ""),
      );
      for (const w of imp.warnings) push("error", w);
    } catch (e) {
      push("error", `Import failed: ${e}`);
    } finally {
      setImporting(null);
    }
  }

  async function addEntry(list: ListKey, kind: "video" | "image") {
    const picked = await openDialog({
      multiple: true,
      filters: kind === "video" ? VIDEO_FILTERS : IMAGE_FILTERS,
    });
    const paths = typeof picked === "string" ? [picked] : (picked ?? []);
    await addEntryPaths(
      list,
      paths.map((path) => ({ path, kind })),
    );
  }

  /** Add media files (picked or dropped) as entries of `list`, plus any
   *  library sounds dropped alongside, in ONE state write (two writes from
   *  the same closure would lose the first). */
  async function addEntryPaths(
    list: ListKey,
    items: { path: string; kind: "video" | "image" }[],
    extraSounds: DigiSound[] = [],
  ) {
    if (items.length === 0 && extraSounds.length === 0) return;
    const paths = items.map((it) => it.path);
    const videoCount = items.filter((it) => it.kind === "video").length;
    // Videos auto-pair with their own audio track: extracted to mp3 and
    // added as a library sound (webm conversion strips audio - the game
    // plays it through the soundevent instead). Silent videos get null.
    let audios: (string | null)[] = paths.map(() => null);
    if (videoCount > 0) {
      push("info", `Adding ${videoCount} video(s)... extracting audio`);
      audios = await Promise.all(
        items.map((it) =>
          it.kind === "video"
            ? extractVideoAudio(it.path, ffmpegPath || undefined).catch(() => null)
            : Promise.resolve(null),
        ),
      );
    }
    const newEntries: DigiEntry[] = [];
    const newSounds: DigiSound[] = [...extraSounds];
    const all = allEntries;
    const defaults: Partial<DigiEntry> =
      list === "scares"
        ? { show: 0.8, preset: "fullscreen" }
        : list === "deaths"
          ? { show: 5.0, preset: "banner" }
          : {
              show: 3.0,
              // A small spinning badge beside the ability 4 icon (the cast
              // that just hit or missed), fading in and out fast.
              preset: "badge",
              aboveHud: true,
              anim: "fade",
              motion: "spin",
              motionSecs: 2.0,
              ability: DEFAULT_MISS_ABILITY,
              hero: DEFAULT_MISS_HERO,
              missUnder: MISS_PRESETS[0].missUnder ?? 0.55,
              hitGrace: MISS_PRESETS[0].hitGrace ?? 0.27,
              onHit: false,
              // Ability videos are short reactions: in and out fast (the
              // banner preset's own 2 s slide suits death screens, not these).
              enterSecs: 0.25,
              exitSecs: 0.2,
            };
    for (let i = 0; i < items.length; i++) {
      const p = items[i].path;
      const name = baseName(p).replace(/\.[^.]+$/, "");
      let soundId: string | null = null;
      if (audios[i]) {
        soundId = makeSoundId(audios[i]!, [...sounds, ...newSounds]);
        newSounds.push({ id: soundId, name, sourceAudio: audios[i]!, volume: 3 });
      }
      newEntries.push({
        id: makeId(p, [...all, ...newEntries]),
        name,
        kind: items[i].kind,
        sourceMedia: p,
        show: 1,
        preset: "banner",
        ...defaults,
        soundId,
      });
    }
    onChange({
      ...config,
      [list]: [...listOf(list), ...newEntries],
      sounds: [...sounds, ...newSounds],
    });
    const withAudio = newSounds.length - extraSounds.length;
    if (extraSounds.length > 0) push("success", `Added ${extraSounds.length} sound(s) to the library`);
    if (videoCount > 0) {
      push(
        "success",
        withAudio > 0
          ? `Added ${videoCount} video(s) - ${withAudio} came with their own sound`
          : `Added ${videoCount} video(s) (no audio track found)`,
      );
    }
  }

  function updateEntry(list: ListKey, id: string, p: Partial<DigiEntry>) {
    patch({
      [list]: listOf(list).map((e) => (e.id === id ? { ...e, ...p } : e)),
    } as Partial<DigimodConfig>);
  }

  function removeEntry(list: ListKey, id: string) {
    patch({ [list]: listOf(list).filter((e) => e.id !== id) } as Partial<DigimodConfig>);
  }

  const empty = allEntries.length === 0;

  const renderList = (list: ListKey, title: string, hint: string) => (
    <div
      className={`rounded-xl border transition-colors ${
        dragOver ? "border-red-500/70 bg-red-500/5" : "border-zinc-800 bg-zinc-900/40"
      }`}
    >
      <div className="flex items-center gap-3 border-b border-zinc-800/70 px-4 py-2.5">
        <h3 className="text-sm font-semibold text-zinc-100">{title}</h3>
        <span className="rounded-full bg-red-500/10 px-2 py-0.5 text-[10px] font-semibold text-red-300">
          {listOf(list).length}
        </span>
        <span className="text-[11px] text-zinc-500">{hint}</span>
        <div className="ml-auto flex gap-2">
          <button
            onClick={() => void addEntry(list, "video")}
            className="rounded-lg bg-red-500/90 px-2.5 py-1 text-xs font-semibold text-white shadow-sm hover:bg-red-500"
          >
            ＋ Video
          </button>
          <button
            onClick={() => void addEntry(list, "image")}
            className="rounded-lg bg-zinc-800 px-2.5 py-1 text-xs font-semibold text-zinc-300 hover:bg-zinc-700"
          >
            ＋ PNG
          </button>
        </div>
      </div>
      {listOf(list).length === 0 ? (
        <p className="py-6 text-center text-xs text-zinc-600">
          {dragOver
            ? "Drop to add"
            : list === "misses"
              ? "Nothing yet - add or drop a video or PNG to play when Holliday's Spirit Lasso misses or hits."
              : "Nothing yet - add or drop a video (any format, it converts to webm) or a PNG."}
        </p>
      ) : (
        <div className="grid grid-cols-1 gap-3 p-3 md:grid-cols-2 xl:grid-cols-3 2xl:grid-cols-4">
          {listOf(list).map((e) => (
            <div
              key={e.id}
              className="group overflow-hidden rounded-lg border border-zinc-800 bg-zinc-950/60 transition-colors hover:border-red-500/40"
            >
              <div className="relative aspect-video w-full overflow-hidden bg-zinc-900">
                {e.kind === "video" ? (
                  <VideoPreview path={e.sourceMedia} ffmpegPath={ffmpegPath} />
                ) : (
                  <img
                    src={convertFileSrc(e.sourceMedia)}
                    className="h-full w-full object-contain"
                    alt=""
                  />
                )}
                <span className="absolute left-1.5 top-1.5 rounded bg-black/70 px-1.5 py-0.5 text-[10px] font-semibold uppercase tracking-wide text-zinc-300">
                  {e.kind === "video" ? "webm" : "png"}
                </span>
                {!e.sourceMedia.toLowerCase().endsWith(".webm") && e.kind === "video" && (
                  <span className="absolute right-1.5 top-1.5 rounded bg-sky-500/80 px-1.5 py-0.5 text-[10px] font-semibold text-white">
                    converts on compile
                  </span>
                )}
                <button
                  onClick={() => removeEntry(list, e.id)}
                  className="absolute bottom-1.5 right-1.5 rounded bg-black/70 px-2 py-0.5 text-xs text-red-300 opacity-0 transition-opacity hover:bg-red-500/20 group-hover:opacity-100"
                >
                  ✕ remove
                </button>
              </div>
              <div className="flex flex-col gap-1.5 p-2.5">
                <input
                  value={e.name}
                  onChange={(ev) => updateEntry(list, e.id, { name: ev.target.value })}
                  className="w-full rounded border border-transparent bg-transparent px-1 text-sm font-semibold text-zinc-200 hover:border-zinc-700 focus:border-zinc-500 focus:outline-none"
                />
                <div className="flex flex-wrap items-center gap-x-3 gap-y-1 text-[11px] text-zinc-400">
                  <label className="flex items-center gap-1">
                    show
                    <input
                      type="number"
                      step={0.1}
                      min={0.1}
                      value={e.show}
                      onChange={(ev) =>
                        updateEntry(list, e.id, { show: Number(ev.target.value) || 0.5 })
                      }
                      className="w-14 rounded border border-zinc-700 bg-zinc-950 px-1 text-zinc-200"
                    />
                    s
                  </label>
                  {e.kind === "video" &&
                    videoDur[e.id] !== undefined &&
                    Math.abs(videoDur[e.id] - e.show) > 0.1 && (
                      <button
                        onClick={() =>
                          updateEntry(list, e.id, {
                            show: Math.round(videoDur[e.id] * 10) / 10,
                          })
                        }
                        title="Show the video for exactly its own length"
                        className="rounded bg-zinc-800 px-1.5 py-0.5 text-zinc-400 hover:bg-zinc-700 hover:text-zinc-200"
                      >
                        video is {fmt(videoDur[e.id])}s
                      </button>
                    )}
                  <span className="flex gap-1">
                    {(["fullscreen", "banner", "badge"] as const).map((p) => (
                      <button
                        key={p}
                        onClick={() => updateEntry(list, e.id, { preset: p })}
                        className={`rounded px-1.5 py-0.5 ${
                          e.preset === p
                            ? "bg-red-500/90 font-semibold text-white"
                            : "bg-zinc-800 text-zinc-400 hover:bg-zinc-700"
                        }`}
                      >
                        {p === "fullscreen" ? "fullscreen" : p === "banner" ? "side banner" : "ability badge"}
                      </button>
                    ))}
                  </span>
                  <button
                    onClick={() => updateEntry(list, e.id, { aboveHud: !(e.aboveHud === true) })}
                    title="Draw above the player HUD (ability bar, health bar) instead of behind it. On for a badge that should sit on the ability icon; off keeps fullscreen scares under the HUD."
                    className={`rounded px-1.5 py-0.5 ${
                      e.aboveHud === true
                        ? "bg-red-500/90 font-semibold text-white"
                        : "bg-zinc-800 text-zinc-400 hover:bg-zinc-700"
                    }`}
                  >
                    over HUD
                  </button>
                </div>
                {list === "deaths" && (
                  <div
                    className="flex flex-wrap items-center gap-1 text-[11px] text-zinc-500"
                    title="Play this only when one of these heroes killed you, read from the kill feed and the top bar - gun kills count too. Leave it on 'any killer' for your normal death media: those play for every other death, including ones the game gives no hero for (troopers, guardians, yourself)."
                  >
                    <span className="shrink-0">Killed by</span>
                    {(e.killedBy ?? []).length === 0 ? (
                      <span className="text-zinc-400">any killer</span>
                    ) : (
                      (e.killedBy ?? []).map((code) => (
                        <button
                          key={code}
                          onClick={() =>
                            updateEntry(list, e.id, {
                              killedBy: (e.killedBy ?? []).filter((c) => c !== code),
                            })
                          }
                          title="Remove this hero"
                          className="rounded bg-red-500/90 px-1.5 py-0.5 font-semibold text-white hover:bg-red-500"
                        >
                          {heroName(code)} ✕
                        </button>
                      ))
                    )}
                    <select
                      value=""
                      onChange={(ev) => {
                        const code = ev.target.value;
                        if (!code) return;
                        const cur = e.killedBy ?? [];
                        if (!cur.includes(code)) updateEntry(list, e.id, { killedBy: [...cur, code] });
                      }}
                      disabled={heroes.length === 0}
                      className="min-w-0 rounded border border-zinc-700 bg-zinc-950 px-1 py-0.5 text-zinc-300 focus:border-zinc-500 focus:outline-none disabled:opacity-50"
                    >
                      <option value="">{heroes.length === 0 ? "loading heroes..." : "+ hero"}</option>
                      {heroes
                        .filter((h) => !(e.killedBy ?? []).includes(h.codename))
                        .map((h) => (
                          <option key={h.codename} value={h.codename}>
                            {h.displayName}
                          </option>
                        ))}
                    </select>
                  </div>
                )}
                {list === "misses" &&
                  (() => {
                    const derived = missPresetOf(e);
                    return (
                      <div className="flex flex-col gap-1 text-[11px] text-zinc-500">
                        <label className="flex items-center gap-1.5">
                          <span className="shrink-0">Watch</span>
                          <select
                            value={derived}
                            onChange={(ev) => {
                              const p = MISS_PRESETS.find((x) => x.key === ev.target.value);
                              if (p)
                                updateEntry(list, e.id, {
                                  ability: p.ability,
                                  hero: p.hero,
                                  ...(p.missUnder !== undefined ? { missUnder: p.missUnder } : {}),
                                  ...(p.hitGrace !== undefined ? { hitGrace: p.hitGrace } : {}),
                                });
                            }}
                            className="min-w-0 flex-1 rounded border border-zinc-700 bg-zinc-950 px-1 py-0.5 text-zinc-300 focus:border-zinc-500 focus:outline-none"
                          >
                            {MISS_PRESETS.map((p) => (
                              <option key={p.key} value={p.key}>
                                {p.label}
                              </option>
                            ))}
                          </select>
                          <span className="flex gap-1">
                            {([false, true] as const).map((hit) => (
                              <button
                                key={String(hit)}
                                onClick={() => updateEntry(list, e.id, { onHit: hit })}
                                title={
                                  hit
                                    ? "Plays the moment the ability connects (the bar comes back)"
                                    : "Plays when the ability misses (the bar never comes back)"
                                }
                                className={`rounded px-1.5 py-0.5 ${
                                  (e.onHit === true) === hit
                                    ? "bg-red-500/90 font-semibold text-white"
                                    : "bg-zinc-800 text-zinc-400 hover:bg-zinc-700"
                                }`}
                              >
                                {hit ? "on hit" : "on miss"}
                              </button>
                            ))}
                          </span>
                        </label>
                      </div>
                    );
                  })()}
                {/* Advanced: entrance/exit animation (every list) + the miss
                    timing knobs. Folded so a card stays one glance. */}
                <details className="group/adv text-[11px] text-zinc-500">
                  <summary className="cursor-pointer select-none list-none text-zinc-500 hover:text-zinc-300">
                    <span className="mr-1 inline-block text-[9px] text-red-500/70 transition-transform group-open/adv:rotate-90">
                      ▶
                    </span>
                    Advanced
                  </summary>
                  <div className="mt-1 flex flex-col gap-1 rounded border border-zinc-800 bg-zinc-900/40 p-1.5">
                    <div
                      className="flex flex-wrap items-center gap-x-2 gap-y-1"
                      title="How the media comes in and leaves. Unset = the preset's own look: a banner slides in over 2 s, fullscreen fades in 0.1 s."
                    >
                      <span className="shrink-0">Enter</span>
                      <select
                        value={e.anim ?? (e.preset === "banner" ? "slide" : "fade")}
                        onChange={(ev) =>
                          updateEntry(list, e.id, { anim: ev.target.value as DigiEntry["anim"] })
                        }
                        className="rounded border border-zinc-700 bg-zinc-950 px-1 py-0.5 text-zinc-300 focus:border-zinc-500 focus:outline-none"
                      >
                        <option value="slide">slide in</option>
                        <option value="fade">fade</option>
                        <option value="pop">pop</option>
                      </select>
                      <label className="flex items-center gap-1">
                        in
                        <input
                          type="number"
                          step={0.05}
                          min={0}
                          value={e.enterSecs ?? (e.preset === "banner" ? 2 : 0.1)}
                          onChange={(ev) =>
                            updateEntry(list, e.id, {
                              enterSecs: Math.max(0, Number(ev.target.value) || 0),
                            })
                          }
                          className="w-14 rounded border border-zinc-700 bg-zinc-950 px-1 text-zinc-200"
                        />
                        s
                      </label>
                      <label className="flex items-center gap-1">
                        out
                        <input
                          type="number"
                          step={0.05}
                          min={0}
                          value={e.exitSecs ?? e.enterSecs ?? (e.preset === "banner" ? 2 : 0.1)}
                          onChange={(ev) =>
                            updateEntry(list, e.id, {
                              exitSecs: Math.max(0, Number(ev.target.value) || 0),
                            })
                          }
                          className="w-14 rounded border border-zinc-700 bg-zinc-950 px-1 text-zinc-200"
                        />
                        s
                      </label>
                    </div>
                    <div
                      className="flex flex-wrap items-center gap-x-2 gap-y-1"
                      title="Keeps moving while shown: spin turns the image in place, orbit circles it around its spot. Works best with the fade entrance."
                    >
                      <span className="shrink-0">Motion</span>
                      <select
                        value={e.motion ?? "none"}
                        onChange={(ev) =>
                          updateEntry(list, e.id, { motion: ev.target.value as DigiEntry["motion"] })
                        }
                        className="rounded border border-zinc-700 bg-zinc-950 px-1 py-0.5 text-zinc-300 focus:border-zinc-500 focus:outline-none"
                      >
                        <option value="none">none</option>
                        <option value="spin">spin</option>
                        <option value="orbit">orbit</option>
                      </select>
                      {(e.motion ?? "none") !== "none" && (
                        <label className="flex items-center gap-1">
                          one turn every
                          <input
                            type="number"
                            step={0.1}
                            min={0.1}
                            value={e.motionSecs ?? 2}
                            onChange={(ev) =>
                              updateEntry(list, e.id, {
                                motionSecs: Math.max(0.1, Number(ev.target.value) || 2),
                              })
                            }
                            className="w-14 rounded border border-zinc-700 bg-zinc-950 px-1 text-zinc-200"
                          />
                          s
                        </label>
                      )}
                    </div>
                    <div
                      className="flex flex-wrap items-center gap-x-2 gap-y-1"
                      title="Blink while shown: visible for the on time, hidden for the off time, repeating until the show time ends. Stacks with motion."
                    >
                      <label className="flex items-center gap-1.5">
                        <input
                          type="checkbox"
                          checked={e.blink === true}
                          onChange={(ev) => updateEntry(list, e.id, { blink: ev.target.checked })}
                          className="accent-red-500"
                        />
                        Blink
                      </label>
                      {e.blink === true && (
                        <>
                          <label className="flex items-center gap-1">
                            on
                            <input
                              type="number"
                              step={0.05}
                              min={0.05}
                              value={e.blinkOn ?? 0.7}
                              onChange={(ev) =>
                                updateEntry(list, e.id, {
                                  blinkOn: Math.max(0.05, Number(ev.target.value) || 0.7),
                                })
                              }
                              className="w-14 rounded border border-zinc-700 bg-zinc-950 px-1 text-zinc-200"
                            />
                            s
                          </label>
                          <label className="flex items-center gap-1">
                            off
                            <input
                              type="number"
                              step={0.05}
                              min={0.05}
                              value={e.blinkOff ?? 0.3}
                              onChange={(ev) =>
                                updateEntry(list, e.id, {
                                  blinkOff: Math.max(0.05, Number(ev.target.value) || 0.3),
                                })
                              }
                              className="w-14 rounded border border-zinc-700 bg-zinc-950 px-1 text-zinc-200"
                            />
                            s
                          </label>
                        </>
                      )}
                    </div>
                    {e.preset === "badge" && (
                      <div
                        className="flex flex-wrap items-center gap-x-2 gap-y-1"
                        title="Where the badge sits, in the HUD's 1920x1080 reference space (top-left corner + size). The defaults put a 100 px badge beside the ability 4 icon. The in-game menu has live steppers for the same three numbers."
                      >
                        <span className="shrink-0">Badge at</span>
                        {(["posX", "posY", "size"] as const).map((k) => (
                          <label key={k} className="flex items-center gap-1">
                            {k === "posX" ? "x" : k === "posY" ? "y" : "size"}
                            <input
                              type="number"
                              step={10}
                              min={0}
                              value={e[k] ?? (k === "posX" ? 1042 : k === "posY" ? 970 : 100)}
                              onChange={(ev) =>
                                updateEntry(list, e.id, {
                                  [k]: Math.max(0, Number(ev.target.value) || 0),
                                })
                              }
                              className="w-16 rounded border border-zinc-700 bg-zinc-950 px-1 text-zinc-200"
                            />
                          </label>
                        ))}
                        <span className="text-zinc-600">px of 1920x1080</span>
                      </div>
                    )}
                    {list === "misses" && (
                      <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
                        <label
                          className="flex items-center gap-1"
                          title="Miss window: the HUD bar vanishing within this many seconds counts as a cast that may have missed. Measured per ability: Spirit Lasso 0.55 s. Tunable live from the in-game mod menu too (the gear in the ESC menu)."
                        >
                          Miss window
                          <input
                            type="number"
                            step={0.05}
                            min={0.05}
                            value={e.missUnder ?? 0.55}
                            onChange={(ev) =>
                              updateEntry(list, e.id, {
                                missUnder: Math.max(0.05, Number(ev.target.value) || 0.55),
                              })
                            }
                            className="w-14 rounded border border-zinc-700 bg-zinc-950 px-1 text-zinc-200"
                          />
                          s
                        </label>
                        <label
                          className="flex items-center gap-1"
                          title="Hit grace: after a short cast window ends, how long to wait for the bar to come back. Back within this time = hit (on-hit videos play); still gone = miss. Measured per ability: Spirit Lasso 0.27 s. 0 = fire at once."
                        >
                          Hit grace
                          <input
                            type="number"
                            step={0.05}
                            min={0}
                            value={e.hitGrace ?? 0.27}
                            onChange={(ev) =>
                              updateEntry(list, e.id, {
                                hitGrace: Math.max(0, Number(ev.target.value) || 0),
                              })
                            }
                            className="w-14 rounded border border-zinc-700 bg-zinc-950 px-1 text-zinc-200"
                          />
                          s
                        </label>
                      </div>
                    )}
                  </div>
                </details>
                <label className="flex items-center gap-1.5 text-[11px] text-zinc-500">
                  <span className="shrink-0">Sound</span>
                  <select
                    value={e.soundId ?? ""}
                    onChange={(ev) => {
                      const v = ev.target.value;
                      if (v === "__new__") void addSoundForEntry(list, e.id);
                      else updateEntry(list, e.id, { soundId: v || null });
                    }}
                    className="min-w-0 flex-1 rounded border border-zinc-700 bg-zinc-950 px-1 py-0.5 text-zinc-300 focus:border-zinc-500 focus:outline-none"
                  >
                    <option value="">- no sound -</option>
                    {sounds.map((s) => (
                      <option key={s.id} value={s.id}>
                        {s.name}
                      </option>
                    ))}
                    <option value="__new__">＋ add a new sound…</option>
                  </select>
                </label>
                {/* Timing: does the paired sound outlive (or undercut) the
                    on-screen time? One click makes them agree. */}
                {(() => {
                  const s = e.soundId ? sounds.find((x) => x.id === e.soundId) : null;
                  if (!s) return null;
                  const len = clipLen(s);
                  if (len === null) return null;
                  const diff = len - e.show;
                  if (Math.abs(diff) <= 0.1)
                    return (
                      <div className="flex items-center gap-1.5 text-[11px] text-emerald-400/70">
                        ⏱ sound and video are in sync ({fmt(e.show)}s)
                      </div>
                    );
                  return (
                    <div className="flex flex-wrap items-center gap-1.5 text-[11px] text-amber-300/80">
                      <span title="How long the assigned sound actually plays vs the on-screen time">
                        ⏱ sound {fmt(len)}s vs show {fmt(e.show)}s
                      </span>
                      <button
                        onClick={() =>
                          updateEntry(list, e.id, { show: Math.round(len * 10) / 10 })
                        }
                        title="Set the on-screen time to the sound's length"
                        className="rounded bg-zinc-800 px-1.5 py-0.5 text-zinc-300 hover:bg-zinc-700 hover:text-white"
                      >
                        show {fmt(len)}s
                      </button>
                      <button
                        onClick={() => clipSoundTo(s, e.show)}
                        title="Clip the sound to end with the video"
                        className="rounded bg-zinc-800 px-1.5 py-0.5 text-zinc-300 hover:bg-zinc-700 hover:text-white"
                      >
                        clip sound to {fmt(e.show)}s
                      </button>
                    </div>
                  );
                })()}
              </div>
            </div>
          ))}
        </div>
      )}
    </div>
  );

  return (
    <div className="flex flex-col gap-4">
      {/* Header: identity + this tab's knobs (the mod name is shared). */}
      <div
        className="rounded-xl border border-red-500/20 bg-gradient-to-br from-red-500/10 via-zinc-900/40 to-zinc-900/40 p-4"
        title="These compile in as the defaults. The in-game mod menu (the gear in the ESC menu) can still tweak them per session."
      >
        <div className="flex flex-wrap items-center gap-x-6 gap-y-3">
          <div className="min-w-[10rem]">
            <h2 className="text-base font-bold text-zinc-100">
              MoonahMasterUI <span className="text-zinc-500">/</span> {copy.title}
            </h2>
            <p className="text-[11px] leading-4 text-zinc-500">{copy.blurb}</p>
          </div>
          <Field label="Mod name (in-game mod menu)">
            <input
              value={config.title ?? ""}
              onChange={(e) => patch({ title: e.target.value })}
              placeholder="MoonahMasterUI (Mod Maker)"
              maxLength={48}
              className="w-52 rounded-lg border border-zinc-700 bg-zinc-900 px-2.5 py-1.5 text-xs text-zinc-100 outline-none placeholder:text-zinc-600 focus:border-red-500/60"
            />
          </Field>
          {section === "scares" && (
            <>
              <SettingSlider
                label="Scare roll every"
                suffix="s"
                min={5}
                max={300}
                value={config.rngInterval}
                onChange={(v) => patch({ rngInterval: v })}
              />
              <SettingSlider
                label="Scare chance per roll"
                suffix="%"
                min={1}
                max={100}
                value={config.scareChance}
                onChange={(v) => patch({ scareChance: v })}
              />
            </>
          )}
          {section === "deaths" && (
            <>
              <SettingSlider
                label="Death video chance"
                suffix="%"
                min={0}
                max={100}
                value={config.deathChance}
                onChange={(v) => patch({ deathChance: v })}
              />
              <label
                className="flex items-center gap-1.5 text-[11px] text-zinc-400"
                title="Groundwork for a 'killed by a specific hero' trigger. On every death, prints what the game's death screen and kill feed say about your killer to the game console ([MoonahUI] death-probe ...): the killing-blow ability, the killer's hero row and the newest kill feed entries. Compile, die to a few different heroes (gun and abilities), then send the console lines."
              >
                <input
                  type="checkbox"
                  checked={config.deathDebug ?? false}
                  onChange={(ev) => patch({ deathDebug: ev.target.checked })}
                  className="accent-red-500"
                />
                death probe log
              </label>
            </>
          )}
          {section === "misses" && (
            <>
              {showMissChance && (
                <SettingSlider
                  label="Ability video chance"
                  suffix="%"
                  min={0}
                  max={100}
                  value={config.missChance ?? 100}
                  onChange={(v) => patch({ missChance: v })}
                />
              )}
              <label
                className="flex items-center gap-1.5 text-[11px] text-zinc-400"
                title="Prints every watched ability window to the game console ([MoonahUI] ability ...): start, length, how far the bar got, and the hit/miss verdict. Leave on while tuning, off once it fires right."
              >
                <input
                  type="checkbox"
                  checked={config.missDebug ?? true}
                  onChange={(ev) => patch({ missDebug: ev.target.checked })}
                  className="accent-red-500"
                />
                ability debug log
              </label>
            </>
          )}
        </div>
      </div>

      {/* One-click adoption of an already-installed MoonahMasterUI (or legacy DigiMaster) pak. */}
      {digiPaks.length > 0 && (
        <div
          className={`rounded-xl border px-4 py-2.5 ${
            empty
              ? "border-emerald-500/40 bg-emerald-500/5"
              : "border-zinc-800 bg-zinc-900/40"
          }`}
        >
          <div className="flex flex-wrap items-center gap-3">
            <div className="min-w-[14rem] flex-1">
              <h3 className="text-sm font-semibold text-zinc-100">
                {empty ? "Your installed mod was detected" : "Import from an installed pak"}
              </h3>
              <p className="text-[11px] text-zinc-500">
                {empty
                  ? "Pull its videos, sounds and settings in here to edit them."
                  : "Adds what the pak has that you don't."}
              </p>
            </div>
            {digiPaks.map((m) => (
              <button
                key={m.path}
                onClick={() => void runImport(m.path)}
                disabled={importing !== null}
                title={m.path}
                className={`rounded-lg px-3 py-1.5 text-xs font-semibold ${
                  empty
                    ? "bg-emerald-500 text-emerald-950 hover:bg-emerald-400"
                    : "bg-zinc-800 text-zinc-200 hover:bg-zinc-700"
                } disabled:opacity-50`}
              >
                {importing === m.path ? "Importing…" : `Import ${m.fileName}`}
              </button>
            ))}
          </div>
        </div>
      )}

      {renderList(section, copy.title, copy.hint)}

      {/* Shared sound library: each row compiles to its own Digi.* event. */}
      <div className="rounded-xl border border-zinc-800 bg-zinc-900/40">
        <div
          className={`flex items-center gap-3 px-4 py-2.5 ${libraryOpen ? "border-b border-zinc-800/70" : ""}`}
        >
          <button
            onClick={() => setLibraryOpen((v) => !v)}
            className="flex items-center gap-2 text-left"
            title="Shared by all three UI mods tabs. Each sound becomes its own sound event; pick one from a video's Sound dropdown."
          >
            <span
              className={`text-[9px] text-red-500/80 transition-transform duration-200 ${
                libraryOpen ? "rotate-90" : ""
              }`}
            >
              ▶
            </span>
            <h3 className="text-sm font-semibold text-zinc-100">Sound library</h3>
            <span className="rounded-full bg-red-500/10 px-2 py-0.5 text-[10px] font-semibold text-red-300">
              {sounds.length}
            </span>
            <span className="text-[11px] text-zinc-500">shared, clip and trim here</span>
          </button>
          <button
            onClick={() => void addSoundsToLibrary()}
            className="ml-auto rounded-lg bg-red-500/90 px-2.5 py-1 text-xs font-semibold text-white shadow-sm hover:bg-red-500"
          >
            ＋ Add sounds
          </button>
        </div>
        {!libraryOpen ? null : sounds.length === 0 ? (
          <p className="py-5 text-center text-xs text-zinc-600">
            No sounds yet - add mp3/wav/ogg files here (or straight from a video's dropdown)
            and pick them per video.
          </p>
        ) : (
          <div className="grid grid-cols-1 gap-2 p-3 md:grid-cols-2">
            {sounds.map((s) => {
              const uses = allEntries.filter(
                (e) => e.soundId === s.id,
              ).length;
              const edited =
                (s.trimStart ?? 0) > 0 ||
                (s.trimEnd ?? 0) > (s.trimStart ?? 0) ||
                (s.gainDb ?? 0) !== 0 ||
                (s.fadeIn ?? 0) > 0 ||
                (s.fadeOut ?? 0) > 0;
              const num = (
                key: "trimStart" | "trimEnd" | "gainDb" | "fadeIn" | "fadeOut",
                step: number,
                min?: number,
              ) => (
                <input
                  type="number"
                  step={step}
                  min={min}
                  value={s[key] ?? 0}
                  onChange={(ev) => updateSound(s.id, { [key]: Number(ev.target.value) || 0 })}
                  className="w-full rounded border border-zinc-700 bg-zinc-950/60 px-2 py-1 text-zinc-200 outline-none focus:border-zinc-500"
                />
              );
              return (
                <div
                  key={s.id}
                  className={`rounded-lg border border-zinc-800 bg-zinc-950/60 px-3 py-2 ${
                    editSound === s.id ? "md:col-span-2" : ""
                  }`}
                >
                  <div className="flex items-center gap-2">
                    <div className="min-w-0 flex-1">
                      <input
                        value={s.name}
                        onChange={(ev) => updateSound(s.id, { name: ev.target.value })}
                        className="w-full rounded border border-transparent bg-transparent px-1 text-xs font-semibold text-zinc-200 hover:border-zinc-700 focus:border-zinc-500 focus:outline-none"
                      />
                      <div
                        className="truncate px-1 text-[10px] text-zinc-600"
                        title={s.sourceAudio}
                      >
                        {baseName(s.sourceAudio)}
                        {uses > 0 && (
                          <span className="ml-2 text-emerald-400/80">
                            used by {uses} video{uses === 1 ? "" : "s"}
                          </span>
                        )}
                        {edited && <span className="ml-2 text-sky-300/80">clipped</span>}
                      </div>
                    </div>
                    <LibraryAudio path={s.sourceAudio} />
                    <label className="flex shrink-0 items-center gap-1 text-[11px] text-zinc-500">
                      vol
                      <input
                        type="number"
                        step={0.5}
                        min={0}
                        max={10}
                        value={s.volume}
                        onChange={(ev) =>
                          updateSound(s.id, { volume: Number(ev.target.value) || 3 })
                        }
                        className="w-12 rounded border border-zinc-700 bg-zinc-950 px-1 text-zinc-200"
                      />
                    </label>
                    <button
                      onClick={() => setEditSound(editSound === s.id ? null : s.id)}
                      title="Trim / gain / fades"
                      className={`shrink-0 rounded px-1.5 text-xs ${
                        editSound === s.id || edited
                          ? "bg-sky-500/15 text-sky-300"
                          : "text-zinc-500 hover:bg-zinc-800 hover:text-zinc-200"
                      }`}
                    >
                      Clip
                    </button>
                    <button
                      onClick={() => removeSound(s.id)}
                      title={uses > 0 ? `Unassigns ${uses} video(s)` : "Remove sound"}
                      className="shrink-0 rounded px-1.5 text-xs text-red-400/80 hover:bg-red-500/10 hover:text-red-300"
                    >
                      ✕
                    </button>
                  </div>
                  {editSound === s.id && (
                    <div className="mt-2 flex flex-col gap-3 rounded-md border border-zinc-800 bg-zinc-900/50 p-3 text-sm">
                      {(() => {
                        const len = clipLen(s);
                        const dur = audioDur[s.id];
                        const users = allEntries.filter(
                          (e) => e.soundId === s.id,
                        );
                        return (
                          <div className="flex flex-wrap items-center gap-x-3 gap-y-1 text-[11px] text-zinc-500">
                            <span>
                              {dur !== undefined ? `source ${fmt(dur)}s` : "source ..."}
                              {len !== null && (
                                <span className="ml-2 font-semibold text-emerald-400/90">
                                  clip {fmt(len)}s
                                </span>
                              )}
                            </span>
                            {users
                              .filter((e) => len === null || Math.abs(clipLen(s)! - e.show) > 0.1)
                              .slice(0, 3)
                              .map((e) => (
                                <button
                                  key={e.id}
                                  onClick={() => clipSoundTo(s, e.show)}
                                  title={`Clip to end exactly when "${e.name}" leaves the screen`}
                                  className="rounded bg-zinc-800 px-1.5 py-0.5 text-zinc-300 hover:bg-zinc-700 hover:text-white"
                                >
                                  match "{e.name}" ({fmt(e.show)}s)
                                </button>
                              ))}
                          </div>
                        );
                      })()}
                      <Waveform
                        url={convertFileSrc(s.sourceAudio)}
                        trimStart={s.trimStart ?? 0}
                        trimEnd={s.trimEnd ?? 0}
                        onTrimChange={(a, b) =>
                          updateSound(s.id, {
                            trimStart: Math.round(a * 100) / 100,
                            trimEnd: Math.round(b * 100) / 100,
                          })
                        }
                        onDuration={(d) => setAudioDur((m) => ({ ...m, [s.id]: d }))}
                        timeline
                        zoomable
                      />
                      <div className="grid grid-cols-2 gap-x-4 gap-y-3 sm:grid-cols-6">
                        <Field label="Trim start (s)">{num("trimStart", 0.1, 0)}</Field>
                        <Field label="Trim end (s)">{num("trimEnd", 0.1, 0)}</Field>
                        <Field label="Length (s)">
                          <input
                            type="number"
                            step={0.1}
                            min={0.1}
                            value={clipLen(s) !== null ? Math.round(clipLen(s)! * 100) / 100 : ""}
                            placeholder="full"
                            onChange={(ev) => {
                              const v = Number(ev.target.value);
                              if (v > 0) clipSoundTo(s, v);
                            }}
                            className="w-full rounded border border-zinc-700 bg-zinc-950/60 px-2 py-1 text-zinc-200 outline-none focus:border-zinc-500"
                          />
                        </Field>
                        <Field label="Gain (dB)">{num("gainDb", 0.5)}</Field>
                        <Field label="Fade in (s)">{num("fadeIn", 0.1, 0)}</Field>
                        <Field label="Fade out (s)">{num("fadeOut", 0.1, 0)}</Field>
                      </div>
                      <div className="flex items-center gap-3">
                        <button
                          onClick={() => void previewClip(s)}
                          className="rounded-md bg-zinc-800 px-3 py-1 text-xs font-semibold text-zinc-200 hover:bg-zinc-700"
                        >
                          {previewing === s.id ? "▶ playing…" : "▶ Preview clip"}
                        </button>
                        <span className="text-[11px] text-zinc-600">
                          Drag the green window (or type exact times - the window follows).
                          Click the window to play that slice; preview plays exactly what
                          ships.
                        </span>
                      </div>
                    </div>
                  )}
                </div>
              );
            })}
          </div>
        )}
      </div>

      <p
        className="text-[11px] text-zinc-600"
        title="Videos become VP9 webm, PNGs compile to textures, sounds get their own Moonah.* sound events."
      >
        Compile builds all three tabs into one HUD mod. It replaces the game's base HUD layout,
        so merge other HUD mods in Mod combiner and remove any old jumpscare pak from addons.
      </p>
    </div>
  );
}
