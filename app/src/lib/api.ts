// Typed wrappers around the Tauri backend commands.
import { invoke } from "@tauri-apps/api/core";
import type { BiteMode, SongLayer, SoundFx } from "../types";
import type { AudioInfo, DerivedPaths, EventView, HeroMaterialLook, Project } from "../types";

export function probeAudio(
  path: string,
  ffmpegPath?: string,
): Promise<AudioInfo> {
  return invoke("probe_audio", { path, ffmpegPath });
}

export interface ProcessReq {
  sourcePath: string;
  trimStart: number;
  trimEnd: number;
  gainDb: number;
  fadeIn: number;
  fadeOut: number;
  /** Extra tracks mixed under the clip - preview matches the compile exactly. */
  layers?: LayerCompile[];
  /** Bite length + effects (flattened into the request). */
  biteMode?: BiteMode;
  biteSeconds?: number;
  fx?: SoundFx | null;
  startOffset?: number;
  ffmpegPath?: string;
}

/** A layer as the renderer sees it (see SongLayer for the editable form). */
export interface LayerCompile {
  sourceAudio: string;
  gainDb: number;
  /** Seconds into the bite where the layer starts. */
  offset: number;
  /** Clip window within the source; end <= start = to the file's end. */
  trimStart: number;
  trimEnd: number;
  fadeIn?: number;
  fadeOut?: number;
  duckDb?: number;
  muted?: boolean;
  fx?: SoundFx | null;
}

/** The render-relevant song fields beyond trim/gain/fades, in compile shape. */
export function renderSpecOf(song: {
  layers?: SongLayer[];
  biteMode?: BiteMode;
  biteSeconds?: number;
  fx?: SoundFx;
  startOffset?: number;
}): {
  layers: LayerCompile[];
  biteMode: BiteMode;
  biteSeconds: number;
  fx: SoundFx | null;
  startOffset: number;
} {
  return {
    layers: (song.layers ?? [])
      .filter((l) => l.sourceAudio)
      .map((l) => ({
        sourceAudio: l.sourceAudio,
        gainDb: l.gainDb,
        offset: l.offset ?? 0,
        trimStart: l.trimStart ?? 0,
        trimEnd: l.trimEnd ?? 0,
        fadeIn: l.fadeIn ?? 0,
        fadeOut: l.fadeOut ?? 0,
        duckDb: l.duckDb ?? 0,
        muted: !!l.muted,
        fx: l.fx && Object.keys(l.fx).length ? l.fx : null,
      })),
    biteMode: song.biteMode ?? "base",
    biteSeconds: song.biteSeconds ?? 0,
    fx: song.fx && Object.keys(song.fx).length ? song.fx : null,
    startOffset: Math.max(0, song.startOffset ?? 0),
  };
}

/** A clip's loudness: EBU integrated LUFS (null when the clip is too short
 *  for the meter) and its mean level in dB (always available). */
export interface Loudness {
  lufs: number | null;
  rms: number;
}
export function measureLoudness(path: string, ffmpegPath?: string): Promise<Loudness> {
  return invoke("measure_loudness", { path, ffmpegPath });
}

// (looping is carried on Song/SongCompile, not preview ProcessReq)

/** Render the processed (trimmed + gained) preview; resolves to its WAV path. */
export function processAudio(req: ProcessReq): Promise<string> {
  return invoke("process_audio", { req });
}

export function readEventPool(
  eventsPath: string,
  eventName: string,
): Promise<EventView> {
  return invoke("read_event_pool", { eventsPath, eventName });
}

export interface SlotRef {
  eventsPath: string;
  eventName: string;
  arrayKey: string;
}

/** Reads each slot from its own events file; returns one entry per slot (null if
 *  that slot's event/array wasn't found), in order. */
export function readEventPools(
  slots: SlotRef[],
): Promise<(EventView | null)[]> {
  return invoke("read_event_pools", { slots });
}

export function derivePaths(
  gameContentRoot: string,
  soundFolder: string,
  soundName: string,
): Promise<DerivedPaths> {
  return invoke("derive_paths", { gameContentRoot, soundFolder, soundName });
}

export function sanitizeName(input: string): Promise<string> {
  return invoke("sanitize_name", { input });
}

export interface SongCompile {
  soundName: string;
  sourceAudio: string;
  trimStart: number;
  trimEnd: number;
  gainDb: number;
  fadeIn: number;
  fadeOut: number;
  looping: boolean;
  /** Extra tracks mixed under this one at render (events never see layers). */
  layers?: LayerCompile[];
  biteMode?: BiteMode;
  biteSeconds?: number;
  fx?: SoundFx | null;
  startOffset?: number;
  /** Fingerprint of the current params; matches the skip check in the backend. */
  currentHash: string;
  /** Hash recorded after the last successful compile (null = never compiled). */
  lastCompiledHash: string | null;
}

export interface EventCompile {
  eventName: string;
  arrayKey: string;
  stockEntry: string;
  /** This event's "respective" content folder (from its stock sound's dir);
   *  omitted/empty = the global soundFolder. */
  soundFolder?: string;
  durationMode: string;
  durationManual: number | null;
  previousOwned: string[];
  excluded: string[];
  eventsRelpath: string;
  adopted: { reference: string; sourceVpk: string }[];
  songs: SongCompile[];
  /** Scalar event attributes to splice after the array merge. */
  attributes: { key: string; value: number | boolean | string }[];
  /** Write the array fresh when the vanilla event lacks it (soundstack-default
   *  slots) instead of skipping the slot as drifted. */
  createArray?: boolean;
  /** Duration-only edit: the audio ships at the stock path and outlasts the
   *  event, so only its vsnd_duration is raised to this many seconds. */
  extendDurationTo?: number;
}

export interface CompileConfig {
  contentRoot: string;
  compiledRoot: string;
  gameInfoDir: string;
  soundFolder: string;
  resourceCompiler: string;
  ffmpegPath?: string;
  vpkHelperPath?: string;
  vanillaRoot: string;
  /** Live game pak — lets compile auto-fetch a missing vanilla events file. */
  pakPath?: string;
  outputDir: string;
  outputMode: string;
  vpkName: string;
  /** Also write a ready-to-share .zip next to each packed variant vpk. */
  zipOutput?: boolean;
  writeEncodingTxt: boolean;
  skipCompile: boolean;
  importedMods: string[];
  importedModExcludes?: Record<string, string[]>;
  /** Attribution for bundled mods - written as combined/credits.txt when set. */
  creditsText?: string;
  /** One-off subset export into a user-chosen folder: skips build stamps and
   *  the "no imports -> delete stale combined/" cleanup (that folder may hold
   *  a real combined build). */
  exportOnly?: boolean;
  events: EventCompile[];
  iconMods?: IconCompile[];
  soundOverrides?: SoundOverrideCompile[];
  effectOverrides?: EffectCompile[];
  vdataOverrides?: VdataCompile[];
  globalOverrides?: GlobalCompile[];
  worldOverrides?: WorldCompile[];
  posterOverrides?: PosterCompile[];
  heroTextures?: HeroTexCompile[];
  /** Texture swaps inside bundled mod vpks (combined variant only). */
  modTextures?: ModTextureCompile[];
  /** Animated paintings (goldenboy44 technique, with permission). */
  dynpaints?: {
    id: string;
    sourceMedia: string;
    dwell: number;
    maxFrames: number;
    panel: string;
    fit: string;
    cropX: number;
    cropY: number;
  }[];
  /** Custom hero models: pre-built vmdl_c artifacts staged at vanilla paths. */
  modelOverrides?: ModelOverrideCompile[];
  digimod?: DigimodCompile | null;
  uiOverrides?: UiFileCompile[];
}

export interface ModTextureCompile {
  modVpk: string;
  internalPath: string;
  label: string;
  sourceImage?: string | null;
  hue: number;
  currentHash?: string | null;
  lastCompiledHash?: string | null;
}

export interface ModelOverrideCompile {
  targetRel: string;
  artifact: string;
  label: string;
  /** Custom-material files staged with the model at their own VPK paths. */
  materials?: { targetRel: string; artifact: string }[];
}

/** List the compiled textures inside a mod vpk (panorama images excluded -
 *  those belong to the Menu Art / icon pipeline). */
export function listVpkTextures(helperPath: string, vpkPath: string): Promise<string[]> {
  return invoke("list_vpk_textures", { helperPath, vpkPath });
}

export interface UiFileCompile {
  targetRel: string;
  text: string;
}

export interface DigimodCompile {
  rngInterval: number;
  scareChance: number;
  deathChance: number;
  scares: DigiEntryCompile[];
  deaths: DigiEntryCompile[];
  misses?: DigiEntryCompile[];
  missChance?: number;
  missDebug?: boolean;
  deathDebug?: boolean;
  sounds?: DigiSoundCompile[];
  mergeVpks?: string[];
}

export interface DigiSoundCompile {
  id: string;
  sourceAudio: string;
  volume: number;
  trimStart: number;
  trimEnd: number;
  gainDb: number;
  fadeIn: number;
  fadeOut: number;
}

export interface DigiEntryCompile {
  id: string;
  name: string;
  kind: string;
  sourceMedia: string;
  show: number;
  preset: string;
  soundId?: string | null;
  ability?: string | null;
  hero?: string | null;
  missUnder?: number;
  hitGrace?: number;
  onHit?: boolean;
  anim?: string | null;
  enterSecs?: number | null;
  exitSecs?: number | null;
  motion?: string | null;
  motionSecs?: number | null;
  posX?: number | null;
  posY?: number | null;
  size?: number | null;
  blink?: boolean;
  blinkOn?: number | null;
  blinkOff?: number | null;
  aboveHud?: boolean;
  killedBy?: string[];
}

/** True when an installed addon pak ships the MoonahMasterUI jumpscare engine (legacy DigiMaster paks count too). */
export function digimodDetected(addonsDir: string): Promise<boolean> {
  return invoke("digimod_detected", { addonsDir });
}

/** An installed pak overriding base_hud (a panorama UI mod) — a candidate
 *  for the Jumpscares tab's merge. `hasDigi` = it IS the MoonahMasterUI engine (current or legacy). */
export interface UiModVpk {
  path: string;
  fileName: string;
  hasDigi: boolean;
}

/** Scan the addons dir for base_hud-overriding paks (merge candidates). */
export function listUiMods(addonsDir: string): Promise<UiModVpk[]> {
  return invoke("list_ui_mods", { addonsDir });
}

/** An existing MoonahMasterUI/DigiMaster pak parsed back into an editable config: media is
 *  extracted to real files in app-data, sounds decoded to playable audio. */
export interface DigimodImport {
  /** Custom menu title recovered from the pak (null = the stock name). */
  title?: string | null;
  rngInterval: number;
  scareChance: number;
  deathChance: number;
  scares: DigiEntryImported[];
  deaths: DigiEntryImported[];
  misses: DigiEntryImported[];
  /** Deduped: one per engine sound event, shared by entries exactly like the pak. */
  sounds: DigiSoundImported[];
  warnings: string[];
}

export interface DigiEntryImported {
  id: string;
  name: string;
  kind: string;
  sourceMedia: string;
  show: number;
  preset: string;
  soundId?: string | null;
  ability?: string | null;
  hero?: string | null;
  missUnder?: number;
  hitGrace?: number;
  onHit?: boolean;
  anim?: string | null;
  enterSecs?: number | null;
  exitSecs?: number | null;
  motion?: string | null;
  motionSecs?: number | null;
  posX?: number | null;
  posY?: number | null;
  size?: number | null;
  blink?: boolean;
  blinkOn?: number | null;
  blinkOff?: number | null;
  aboveHud?: boolean;
  killedBy?: string[];
}

export interface DigiSoundImported {
  id: string;
  name: string;
  sourceAudio: string;
  volume: number;
}

/** Adopt an installed MoonahMasterUI (or legacy DigiMaster) pak into the Jumpscares tab. */
export function importDigimod(helperPath: string, vpk: string): Promise<DigimodImport> {
  return invoke("import_digimod", { helperPath, vpk });
}

/** UI Master: list the game's panorama layout/style files (editable set). */
export function listUiFiles(helperPath: string, pakPath: string): Promise<string[]> {
  return invoke("list_ui_files", { helperPath, pakPath });
}

/** UI Master: decompile one panorama layout/style to editable source text. */
export function readUiFile(
  helperPath: string,
  pakPath: string,
  internalPath: string,
): Promise<string> {
  return invoke("read_ui_file", { helperPath, pakPath, internalPath });
}

/** UI Master spike: compile UI edits and place them LOOSE in the game's
 *  grimoire dir (top-priority search path) — no vpk, no install. */
export function pushUiFiles(config: CompileConfig, citadelDir: string): Promise<string[]> {
  return invoke("push_ui_files", { config, citadelDir });
}

/** Undo push_ui_files (manifest-driven). Returns removed-file count. */
export function clearPushedUi(citadelDir: string): Promise<number> {
  return invoke("clear_pushed_ui", { citadelDir });
}

/** Extract a video's audio track to an mp3 (app-data cached); null when the
 *  video has no usable audio. Auto-pairs jumpscare videos with their sound. */
export function extractVideoAudio(
  mediaPath: string,
  ffmpegPath?: string,
): Promise<string | null> {
  return invoke("extract_video_audio", { mediaPath, ffmpegPath: ffmpegPath || null });
}

export interface PosterCompile {
  sheetId: string;
  materials: string[];
  label: string;
  x: number;
  y: number;
  w: number;
  h: number;
  alphaCoverage: number;
  sourceImage: string;
  fit: string;
  rotation: number;
  erase: boolean;
  currentHash: string;
  lastCompiledHash?: string | null;
}

export interface HeroTexCompile {
  /** Vanilla material path (no `_c`). */
  vmat: string;
  label: string;
  /** User art; null = vanilla art (hue-only recolor). */
  sourceImage?: string | null;
  hue: number;
  /** Material parameters (tint / glow / outline); null = vanilla values. */
  look?: HeroMaterialLook | null;
  currentHash: string;
  lastCompiledHash?: string | null;
}

export interface VdataCompile {
  abilityKey: string;
  propKey: string;
  value: string;
}

export interface GlobalCompile {
  key: string;
  value: string;
}

export interface WorldCompile {
  file: string;
  entity: string;
  field: string;
  value: string;
}

export interface IconCompile {
  sourceImage: string;
  targetVtexc: string;
  width: number;
  height: number;
  hue: number;
}

export interface EffectCompile {
  targetRef: string;
  hue: number;
  saturation: number;
  mode: string;
  /** Gradient driver for animated modes (age/noise/index/rope/time). */
  driver?: string | null;
  /** Custom gradient stops; null = the built-in rainbow wheel / pulse. */
  gradientStops?: { pos: number; color: [number, number, number] }[] | null;
  /** Loop period for the time driver, seconds. */
  cycleSecs?: number | null;
  currentHash: string;
  lastCompiledHash?: string | null;
}

export interface SoundOverrideCompile {
  targetRef: string;
  sourceAudio: string;
  /** Extra tracks mixed under this one (the direct-replace path carries a
   *  slot track's layers through; Replace-tab overrides leave it empty). */
  layers?: LayerCompile[];
  biteMode?: BiteMode;
  biteSeconds?: number;
  fx?: SoundFx | null;
  startOffset?: number;
  trimStart: number;
  trimEnd: number;
  gainDb: number;
  fadeIn: number;
  fadeOut: number;
  looping: boolean;
  currentHash: string;
  lastCompiledHash: string | null;
  /** Content-relative .vsnd_c of a previous identical render at another path
   *  (a slot's merge-path output from before it qualified for direct replace).
   *  When params are unchanged but the stock path was never compiled, the
   *  backend copies this instead of re-rendering, so the source audio file
   *  is not needed. */
  reuseFrom?: string;
}

export interface StepResult {
  name: string;
  ok: boolean;
  detail: string;
}

export interface CompileReport {
  ok: boolean;
  steps: StepResult[];
  outputPath?: string;
}

export function compileProject(config: CompileConfig): Promise<CompileReport> {
  return invoke("compile_project", { config });
}

export function newProject(): Promise<Project> {
  return invoke("new_project");
}

/** Check existence of each path; returns a bool per path, in order. */
export function checkPaths(paths: string[]): Promise<boolean[]> {
  return invoke("check_paths", { paths });
}

/** One Setup field's verdict: ok, else why, plus a corrected value when the
 *  app can derive one (the frontend applies it). */
export interface PathCheck {
  ok: boolean;
  reason: string | null;
  fix: string | null;
}

export interface SetupCheck {
  compiler: PathCheck;
  game: PathCheck;
  vpkHelper: PathCheck;
  events: PathCheck;
  deadlockPak: PathCheck;
  addonsDir: PathCheck;
  addonName: PathCheck;
  soundFolder: PathCheck;
}

export interface SetupPathsInput {
  csdkRoot: string;
  addonName: string;
  vpkHelperPath: string;
  deadlockPak: string;
  addonsDir: string;
  soundFolder: string;
  vanillaRoot: string;
}

/** Validate the Setup paths by KIND (a folder in the Game pak box exists but
 *  breaks every helper call): a reason + fix per failing field. */
export function validateSetup(paths: SetupPathsInput): Promise<SetupCheck> {
  return invoke("validate_setup", { paths });
}

/** Decode a stock track's .vsnd_c from the game pak; returns the audio path. */
export function decodeStock(
  helperPath: string,
  pakPath: string,
  stockRef: string,
): Promise<string> {
  return invoke("decode_stock", { helperPath, pakPath, stockRef });
}

/** Byte-identical file check (import dedupe: same name vs same sound). */
export function filesIdentical(a: string, b: string): Promise<boolean> {
  return invoke("files_identical", { a, b });
}

/** A stale decoded-audio source path + the .vsnd ref that produced it (when known). */
export interface HealItem {
  path: string;
  importedRef?: string;
}

export interface HealedSource {
  path: string;
  healed: string;
}

/** Repair song/layer sources whose decoded audio was cleaned out of the old
 *  %TEMP% cache: relink to the durable copy or re-decode from a cached pack /
 *  the game pak. Only healed items come back; existing files are skipped. */
export function healMissingSources(
  helperPath: string,
  pakPath: string,
  items: HealItem[],
): Promise<HealedSource[]> {
  return invoke("heal_missing_sources", { helperPath, pakPath, items });
}

/** Decode a compiled entry from a vpk and save a copy into Downloads. */
export function downloadEntry(
  helperPath: string,
  vpk: string,
  reference: string,
): Promise<string> {
  return invoke("download_entry", { helperPath, vpk, reference });
}

/** Copy an existing file (a source mp3, a decoded game image) into Downloads.
 *  `name` = friendly file stem (extension kept from the source); `folder` =
 *  a Downloads subfolder. Returns the saved path. */
export function copyToDownloads(
  srcPath: string,
  name?: string,
  folder?: string,
): Promise<string> {
  return invoke("copy_to_downloads", { srcPath, name: name ?? null, folder: folder ?? null });
}

export interface ArrayInfo {
  eventName: string;
  arrayKey: string;
  entries: string[];
}

/** Read every vsnd_files* array a mod's soundevents define (for adopting). */
export function readModArrays(
  helperPath: string,
  vpk: string,
): Promise<ArrayInfo[]> {
  return invoke("read_mod_arrays", { helperPath, vpk });
}

export interface RefreshResult {
  vanillaRoot: string;
  refreshed: string[];
  failed: string[];
}

/** Decompile the current game's events files from its pak into an app-managed
 *  vanilla dir, so compile merges into live game data (fixes drifted refs). */
export function refreshVanilla(
  helperPath: string,
  pakPath: string,
  relpaths: string[],
): Promise<RefreshResult> {
  return invoke("refresh_vanilla", { helperPath, pakPath, relpaths });
}

/** A moddable sound event found in the refreshed vanilla tree (primary
 *  `vsnd_files` only). Used to auto-discover events a new patch added. */
export interface DiscoveredEvent {
  eventsRelpath: string;
  eventName: string;
  arrayKey: string;
  stockEntry: string;
}

/** Enumerate every primary-`vsnd_files` event across `relpaths` under the
 *  refreshed `vanillaRoot` (files must already be decompiled there). */
export function listEditableEvents(
  vanillaRoot: string,
  relpaths: string[],
): Promise<DiscoveredEvent[]> {
  return invoke("list_editable_events", { vanillaRoot, relpaths });
}

/** One sound array of one event in the refreshed vanilla tree: the unit the
 *  "All sounds" lists work on. Every array counts - the primary `vsnd_files`,
 *  the `vsnd_files_<layer>` siblings and the per-track `track_N.track_vsnd_files`
 *  arrays (a slot is an (event, array) pair). */
export interface SoundInventoryEvent {
  eventsRelpath: string;
  eventName: string;
  arrayKey: string;
  /** First clip of the array (the stock sound, for previews). */
  stockEntry: string;
  /** How many clips the array carries. */
  entryCount: number;
}

export interface SoundInventory {
  events: SoundInventoryEvent[];
  /** Relpaths not decompiled under `vanillaRoot` yet (refresh them and re-list). */
  missing: string[];
}

/** The full sound-event inventory of the given files under `vanillaRoot`. */
export function listSoundEvents(
  vanillaRoot: string,
  relpaths: string[],
): Promise<SoundInventory> {
  return invoke("list_sound_events", { vanillaRoot, relpaths });
}

/** DEV BUILDS ONLY: write the shipped "Most used" baseline JSON into the
 *  repo (`app/src/data/soundBaseline.json`). Resolves to the written path;
 *  a release build rejects. */
export function writeSoundBaseline(json: string): Promise<string> {
  return invoke("write_sound_baseline", { json });
}

/** Dev-build only: write the edited tab flavor lines into the repo's
 *  shipped data file (app/src/data/tabFlavor.json). */
export function writeTabFlavor(json: string): Promise<string> {
  return invoke("write_tab_flavor", { json });
}

/** Enumerate every `.vsndevts` file in the game pak (relpaths, `_c` stripped),
 *  so the patch sweep accounts for every sound-event file. */
export function listSoundeventFiles(
  helperPath: string,
  pakPath: string,
): Promise<string[]> {
  return invoke("list_soundevent_files", { helperPath, pakPath });
}

/** Download + unpack the prebuilt tools bundle (trimmed CSDK compiler + static
 *  ffmpeg) into app-data `tools/`; resolves to the paths to point settings at. */
export function downloadTools(
  url: string,
): Promise<{ csdkRoot: string; ffmpegPath: string }> {
  return invoke("download_tools", { url });
}

/** Download + unpack the ffmpeg-only bundle into app-data `tools/ffmpeg/`;
 *  resolves to the ffmpeg.exe path. Used by the boot auto-setup when no
 *  ffmpeg exists anywhere on the machine. */
export function downloadFfmpeg(url: string): Promise<string> {
  return invoke("download_ffmpeg", { url });
}

/** One event's adoptable entries when importing a mod pack (the entries whose
 *  audio ships inside the pack). */
export interface ImportEvent {
  eventsRelpath: string;
  eventName: string;
  arrayKey: string;
  refs: string[];
}

/** Scan a mod pack vpk for the author's own sound entries to adopt, per event.
 *  `excludePrefixes` drops references under those internal paths; pack files at
 *  stock game paths (vanilla copies / rename-replacements) are never adoptable. */
export function importPackEvents(
  helperPath: string,
  pakPath: string,
  packVpk: string,
  excludePrefixes: string[],
): Promise<ImportEvent[]> {
  return invoke("import_pack_events", { helperPath, pakPath, packVpk, excludePrefixes });
}

/** What's inside a mod pack, classified for the import review UI. Every list
 *  holds the pack's raw internal paths (compiled `_c` names), usable verbatim
 *  as staging exclusions. */
export interface PackContents {
  /** Pack sounds that shadow REAL stock game sounds by identical path (the
   *  "rename to the original's name" replacement trick). */
  overwrites: string[];
  /** The author's own (new-path) sound files, referenced by its sound events. */
  ownSounds: string[];
  models: string[];
  particles: string[];
  materials: string[];
  panorama: string[];
  other: string[];
}

/** Decompile a whole vpk into source form at destDir (structure preserved):
 *  sounds → audio, textures → png, other resources → text, the rest raw. */
export function decompileVpkAll(
  helperPath: string,
  vpk: string,
  destDir: string,
): Promise<string> {
  return invoke("decompile_vpk_all", { helperPath, vpk, destDir });
}

/** Extract a pack ONCE into the app-managed cache; returns the cache dir. All
 *  later compiles/previews read from it — the original .vpk isn't needed again. */
export function cachePack(helperPath: string, packVpk: string): Promise<string> {
  return invoke("cache_pack", { helperPath, packVpk });
}

/** The cache dir a vpk maps to, if it already exists (no extraction). Lets a
 *  re-review by original .vpk path find settings keyed under the cache dir. */
export function packCacheLookup(packVpk: string): Promise<string | null> {
  return invoke("pack_cache_lookup", { packVpk });
}

/** Which of a pack's files are byte-identical to the game's originals at the
 *  same path (bundled-but-unchanged vanilla copies). */
export function packUnchangedFiles(
  helperPath: string,
  pakPath: string,
  source: string,
): Promise<string[]> {
  return invoke("pack_unchanged_files", { helperPath, pakPath, source });
}

/** One (file, event, array) that references a given `.vsnd`. */
export interface RefEventHit {
  reference: string;
  eventsRelpath: string;
  eventName: string;
  arrayKey: string;
}

/** Which events in the local vanilla merge base reference each of `refs`
 *  (best-effort — scans the already-decompiled soundevents files). */
export function eventsForRefs(vanillaRoot: string, refs: string[]): Promise<RefEventHit[]> {
  return invoke("events_for_refs", { vanillaRoot, refs });
}

/** Classify a pack's contents against the live game (overwrites + counts). */
export function scanPackContents(
  helperPath: string,
  pakPath: string,
  packVpk: string,
): Promise<PackContents> {
  return invoke("scan_pack_contents", { helperPath, pakPath, packVpk });
}

/** One shop item's reference to a sound event (from abilities.vdata). */
export interface ItemSoundRef {
  itemName: string;
  eventName: string;
  label: string;
}

/** Index of every enabled shop item's sound events — lets the importer route a
 *  `mods/*` sound event to the item(s) that use it. */
export function itemSoundIndex(
  helperPath: string,
  pakPath: string,
): Promise<ItemSoundRef[]> {
  return invoke("item_sound_index", { helperPath, pakPath });
}

export interface DetectedPaths {
  csdkRoot: string | null;
  resourceCompiler: string | null;
  deadlockPak: string | null;
  addonsDir: string | null;
  ffmpeg: string | null;
  vpkHelper: string | null;
  /** CS2 install with Workshop Tools (Model Replacement's compiler). */
  cs2Root: string | null;
}

// ---- Model Replacement (custom hero models via CS2 Workshop Tools) --------

export interface ModelWorkspace {
  dir: string;
  vmdl: string;
  bones: string[];
  /** Each bone's offset from its parent (game units), parallel to `bones` -
   *  preflight measures the FBX skeleton against it to catch unit slips. */
  boneLengths?: number[];
  materials: string[];
  /** The hero's stock gameplay-camera scalars (editable in the tab). */
  camera: CameraKey[];
  files: number;
}

export interface ModelPreflight {
  errors: string[];
  warnings: string[];
  info: string[];
  /** FBX material names, verbatim - drives the "My textures" assignment UI. */
  materials: string[];
}

export interface ModelMaterialArtifact {
  /** VPK-internal path (root-level vmat_c named after the Blender material, or a generated vtex under it). */
  targetRel: string;
  /** Cached compiled file, absolute. */
  artifact: string;
}

export interface ModelBuildReport {
  ok: boolean;
  steps: string[];
  artifact: string | null;
  /** Compiled custom-material files to ship with the model. */
  materials: ModelMaterialArtifact[];
}

/** One FBX material's treatment: a texture set (color at minimum) OR a
 *  mapping onto an existing game vmat path (kit meshes kept from the
 *  decompile - SourceIO names their materials after the real vmats). */
export interface ModelMaterialSpec {
  name: string;
  color: string | null;
  normal: string | null;
  roughness: string | null;
  metalness: string | null;
  /** Optional look: "space" = glowing, drifting starfield. */
  effect?: string | null;
  /** Pulse only: seconds per pulse. */
  fxPeriod?: number | null;
  /** Glow presets: peak brightness. */
  fxIntensity?: number | null;
  /** Space only: drift speed multiplier (1 = normal). */
  fxSpeed?: number | null;
  /** Space only: star set - null/"classic" = procedural, "hubble" = NASA. */
  fxVariant?: string | null;
  /** Space only: glow hue in degrees (null = warm white). */
  fxHue?: number | null;
  gameVmat?: string | null;
}

/** Material names across mesh files (FBX or DMX). DMX has no texture paths
 *  at all, so its materials always start unassigned. */
export function meshMaterials(paths: string[]): Promise<string[]> {
  return invoke("mesh_materials", { paths });
}

/** Textures the FBX already points at, assigned to its materials. Empty
 *  when the export carries no image links. */
export function fbxAutoTextures(
  fbxPath: string,
  materials: string[],
): Promise<MatchedMaterial[]> {
  return invoke("fbx_auto_textures", { fbxPath, materials });
}

/** Auto-matched texture set per material name (color may be missing). */
export interface MatchedMaterial {
  name: string;
  color: string | null;
  normal: string | null;
  roughness: string | null;
  metalness: string | null;
  effect?: string | null;
  fxPeriod?: number | null;
  fxIntensity?: number | null;
  fxSpeed?: number | null;
  fxVariant?: string | null;
  fxHue?: number | null;
  gameVmat?: string | null;
}

/** One CitadelCameraSettings_t scalar (stock value from the hero's vmdl,
 *  or an override to splice into the generated one). */
export interface CameraKey {
  key: string;
  value: number;
}

/** The hero's vanilla vmdl path from heroes.vdata (no `_c`). */
export function heroModelTarget(
  helperPath: string,
  pakPath: string,
  codename: string,
): Promise<string> {
  return invoke("hero_model_target", { helperPath, pakPath, codename });
}

/** Decompile the hero into the app-data Blender kit (bones + materials). */
export function modelWorkspace(
  helperPath: string,
  pakPath: string,
  vmdlInternal: string,
  refresh?: boolean,
): Promise<ModelWorkspace> {
  return invoke("model_workspace", { helperPath, pakPath, vmdlInternal, refresh });
}

/** Attachments of a built hero model that no longer match the live game's
 *  hero (empty = up to date) - a patch moved them, so the build needs a
 *  Rebuild. Cached per (artifact, game build) on the backend. */
export function modelOutdated(
  helperPath: string,
  pakPath: string,
  targetRel: string,
  artifact: string,
): Promise<string[]> {
  return invoke("model_outdated", { helperPath, pakPath, targetRel, artifact });
}

/** Name-level FBX sanity scan against the hero's bone list. */
export function modelPreflight(
  fbxPath: string,
  bones: string[],
  /** Objects aren't rigged - pass false so missing bones aren't an error. */
  requireRig = true,
  /** The workspace's boneLengths: enables the meters/centimeters check. */
  boneLengths?: number[],
): Promise<ModelPreflight> {
  return invoke("model_preflight", { fbxPath, bones, requireRig, boneLengths: boneLengths ?? null });
}

/** Generate the vmdl + compile + cache the vmdl_c artifact. Heroes compile
 *  via CS2 Workshop Tools, objects via the normal Deadlock compile tools. */
/** CS2 compiler processes already running from this CS2 install - in
 *  practice stuck ones an earlier model build left behind. */
export function modelCompilerLeftovers(cs2Root: string): Promise<number[]> {
  return invoke("model_compiler_leftovers", { cs2Root });
}

/** End those leftover CS2 compilers. Resolves to how many still run. */
export function endModelCompilers(cs2Root: string): Promise<number> {
  return invoke("end_model_compilers", { cs2Root });
}

export function modelBuild(req: {
  cs2Root: string;
  /** "hero" (CS2) or "prop" (CSDK). Omitted = hero, for older configs. */
  kind?: "hero" | "prop";
  workspaceDir: string;
  vmdlInternal: string;
  meshFile: string;
  /** Several mesh files (DMX flow: one per Blender collection). Wins over
   *  meshFile when non-empty; each becomes its own mesh named by stem. */
  meshFiles?: string[];
  materialOverride: string | null;
  /** Blender default FBX exports land x100 - 0.01 corrects; DMX is 1.0. */
  importScale: number;
  artifactOut: string;
  /** Custom texture sets (one pbr.vfx vmat per FBX material). Needs toolsRoot + materialsOut. */
  materials?: ModelMaterialSpec[];
  /** Deadlock compile-tools root (CSDK) - only it has the pbr.vfx shader. */
  toolsRoot?: string | null;
  /** Cache dir for the compiled material files. */
  materialsOut?: string | null;
  /** ffmpeg - textures are normalized to real PNGs before compiling. */
  ffmpegPath?: string | null;
  /** vpk helper + game pak - needed when an effect goes ON a game material
   *  (the vanilla vmat gets decompiled and the effect spliced into it). */
  helperPath?: string | null;
  pakPath?: string | null;
  /** Skip the baked animation list (community standard - heroes animate via
   *  their external graphs; cuts hero builds from ~20min to seconds). */
  skipAnims?: boolean;
  /** Compile the staged model AS IS - preserves manual ModelDoc edits made
   *  since the last build instead of restaging over them. */
  useStaged?: boolean;
  /** Camera value overrides spliced into the vmdl's CitadelCameraSettings_t. */
  camera?: CameraKey[];
}): Promise<ModelBuildReport> {
  return invoke("model_build", { req });
}

/** Stage the model exactly like a build and open it in CS2's ModelDoc for
 *  manual inspection (weights, skeleton, cameras). Same req as modelBuild. */
export function modelOpenModeldoc(req: Parameters<typeof modelBuild>[0]): Promise<string> {
  return invoke("model_open_modeldoc", { req });
}

/** Auto-rig a custom model onto a hero's skeleton via headless Blender.
 *  "transfer" copies skin weights from the hero's own body (humanoid-ish
 *  models); "rigid" binds everything solid to one bone (cars, props).
 *  Returns the build-ready FBX path + a note for the toast. */
export function modelAutorig(req: {
  blenderPath?: string | null;
  heroGlb: string;
  modelPath: string;
  outFbx: string;
  /** "transfer" = weight-transfer rig, "rigid" = one-bone bind,
   *  "clean" = rig-preserving cleanup (transforms/names/colors/loose parts). */
  mode: "transfer" | "rigid" | "clean";
  rigidBone?: string | null;
}): Promise<{ outFbx: string; note: string; blender: string }> {
  return invoke("model_autorig", {
    blenderPath: req.blenderPath ?? null,
    heroGlb: req.heroGlb,
    modelPath: req.modelPath,
    outFbx: req.outFbx,
    mode: req.mode,
    rigidBone: req.rigidBone ?? null,
  });
}

/** Export a game model as glTF (.glb + sibling texture PNGs). With no
 *  destDir it goes to an app-data cache (what the 3D preview loads); with
 *  one, it exports into `<destDir>/<model>/` for editing in Blender. */
export function modelGltf(
  helperPath: string,
  pakPath: string,
  modelInternal: string,
  destDir?: string | null,
): Promise<string> {
  return invoke("model_gltf", { helperPath, pakPath, modelInternal, destDir: destDir ?? null });
}

/** List the compiled models (.vmdl_c) inside any mod vpk - the "use a model
 *  from another mod" picker. */
export function listVpkModels(helperPath: string, vpkPath: string): Promise<string[]> {
  return invoke("list_vpk_models", { helperPath, vpkPath });
}

/** Store a rendered picture of a model as its card image (data: URL from
 *  the 3D preview). Returns the cached PNG path. */
export function savePropRender(modelInternal: string, dataUrl: string): Promise<string> {
  return invoke("save_prop_render", { modelInternal, dataUrl });
}

/** Card art for an object: its own color texture, decoded from the game
 *  files and cached in app-data. Rejects when the model has no material. */
export function propThumb(
  helperPath: string,
  pakPath: string,
  modelInternal: string,
): Promise<string> {
  return invoke("prop_thumb", { helperPath, pakPath, modelInternal });
}

/** Match texture files in a folder to FBX material names by filename prefix. */
export function matchMaterialTextures(
  folder: string,
  materials: string[],
): Promise<MatchedMaterial[]> {
  return invoke("match_material_textures", { folder, materials });
}

/** Best-effort auto-detection of tool/game paths (Steam, CSDK, ffmpeg, helper). */
export function autodetectPaths(): Promise<DetectedPaths> {
  return invoke("autodetect_paths");
}

export interface SlotScan {
  /** Slot numbers (1..99) currently occupied by some file in the addons folder. */
  used: number[];
  /** Lowest free slot, or null if all are taken. */
  nextFree: number | null;
  maxSlot: number;
  /** Size of the plain pakNN_dir.vpk in each used slot (the file our installs
   *  write) - lets the UI tell "still my last install" from "slot taken". */
  files: { slot: number; bytes: number }[];
  /** Does gameinfo.gi mount an addons folder at all? false = installed paks
   *  are not loading (a game update rewrites gameinfo.gi back to vanilla);
   *  null = gameinfo.gi could not be read. */
  addonsMounted: boolean | null;
}

/** Put the citadel/addons search path back into gameinfo.gi after a game
 *  update reset it. Resolves to [changed, note]. */
export function enableAddons(addonsDir: string): Promise<[boolean, string]> {
  return invoke("enable_addons_searchpath", { addonsDir });
}

/** Scan the Deadlock addons folder for used pakNN slots + the next free one. */
export function scanAddonSlots(addonsDir: string): Promise<SlotScan> {
  return invoke("scan_addon_slots", { addonsDir });
}

/** One sound event file whose loaded copy (the lowest pak slot that ships it)
 *  lacks events the game's own file has. */
export interface StaleSoundFile {
  /** e.g. `soundevents/music.vsndevts`. */
  path: string;
  hidden: number;
  examples: string[];
}
export interface StaleSoundPak {
  slot: number;
  fileName: string;
  hiddenTotal: number;
  files: StaleSoundFile[];
}
/** Installed paks that ship sound event files built from older game data,
 *  hiding the events a game update added. */
export interface StaleSounds {
  checkedPaks: number;
  hiddenTotal: number;
  paks: StaleSoundPak[];
}

/** Which installed paks hide game sounds (cached per game build and pak, so
 *  only the first scan after an update or install takes a few seconds). */
export function staleAddonSounds(addonsDir: string, helperPath: string, pakPath: string): Promise<StaleSounds> {
  return invoke("stale_addon_sounds", { addonsDir, helperPath, pakPath });
}

export interface InstallResult {
  slot: number;
  target: string;
  replaced: boolean;
  backup: string | null;
  gameinfoPatched: boolean;
  gameinfoNote: string;
  /** Installed file size - remember with the slot for the next auto install. */
  bytes: number;
}

/** Install a compiled .vpk into Deadlock's addons folder. `slot = null` auto-picks:
 *  the remembered `reuse` slot while its file still byte-matches our previous
 *  install, else the next free slot. A number overwrites that exact slot
 *  (backing up any occupant). */
export function installToGame(
  srcVpk: string,
  addonsDir: string,
  slot: number | null,
  patchGameinfo: boolean,
  reuse?: { slot: number; bytes: number } | null,
): Promise<InstallResult> {
  return invoke("install_to_game", {
    srcVpk,
    addonsDir,
    slot,
    reuseSlot: reuse?.slot ?? null,
    reuseBytes: reuse?.bytes ?? null,
    patchGameinfo,
  });
}

export interface HeroPortrait {
  codename: string;
  displayName: string;
  portraitPath: string;
  /** "Gloat" card shown on hover, if the game has one. */
  gloatPath: string | null;
  /** Disabled / in-development per the game data (hidden unless opted in). */
  experimental: boolean;
  /** In-game UI theme colors (#RRGGBB from m_colorUI), if any. */
  color: string | null;
  colorSecondary: string | null;
}

/** Decode (cached) + list the hero roster with card-portrait PNG paths. Pass
 *  refresh=true to re-decode from the game pak (e.g. after a game update). */
export function heroRoster(
  helperPath: string,
  pakPath: string,
  refresh = false,
): Promise<HeroPortrait[]> {
  return invoke("hero_roster", { helperPath, pakPath, refresh });
}

export interface HeroAbilitySound {
  eventName: string;
  arrayKey: string;
  eventsRelpath: string;
  label: string;
  /** Present when the event's stock file is borrowed from an item, a shared
   *  status effect or another hero's kit (Valve reuse) - explains the foreign
   *  file name shown as the slot's "Valve original". */
  sharedNote?: string;
}

export interface HeroAbility {
  slot: number;
  ability: string;
  iconPath: string | null;
  /** Compiled .vtex_c the game references — IconMod target for a custom icon. */
  iconTarget?: string | null;
  sounds: HeroAbilitySound[];
}

/** A hero's 4 signature abilities with icon + the sound events each triggers. */
export function heroDetail(
  helperPath: string,
  pakPath: string,
  codename: string,
  refresh = false,
): Promise<HeroAbility[]> {
  return invoke("hero_detail", { helperPath, pakPath, codename, refresh });
}

/** One editable numeric property of an ability (Custom Server config editor). */
export interface AbilityProp {
  key: string;
  label: string;
  value: string;
  number: number;
  unit: string;
}

/** A hero signature ability + its editable properties. */
export interface AbilityConfig {
  key: string;
  slot: number;
  name: string;
  iconPath: string;
  props: AbilityProp[];
}

/** A hero's signature abilities and their editable gameplay values. */
export function heroConfig(
  helperPath: string,
  pakPath: string,
  codename: string,
): Promise<AbilityConfig[]> {
  return invoke("hero_config", { helperPath, pakPath, codename });
}

/** One item's editable properties (same shape as an ability's props). */
export function itemConfig(
  helperPath: string,
  pakPath: string,
  itemName: string,
): Promise<AbilityProp[]> {
  return invoke("item_config", { helperPath, pakPath, itemName });
}

/** A curated global match value from generic_data.vdata. */
export interface GlobalStat {
  key: string;
  label: string;
  group: string;
  value: string;
  number: number;
  unit: string;
}

/** Curated match-wide values (gold, bonus health, durations). */
export function globalConfig(helperPath: string, pakPath: string): Promise<GlobalStat[]> {
  return invoke("global_config", { helperPath, pakPath });
}

/** Readiness of the install to host a custom dedicated game. */
export interface HostStatus {
  deadlockRoot: string;
  exeFound: boolean;
  gameinfoFound: boolean;
  p2pPatched: boolean;
  dedicatedPatched: boolean;
  ready: boolean;
}

export function hostStatus(deadlockRoot: string): Promise<HostStatus> {
  return invoke("host_status", { deadlockRoot });
}
/** Apply the gameinfo.gi edits that enable dedicated hosting (backed up). */
export function setupHosting(deadlockRoot: string): Promise<HostStatus> {
  return invoke("setup_hosting", { deadlockRoot });
}
export function revertHosting(deadlockRoot: string): Promise<HostStatus> {
  return invoke("revert_hosting", { deadlockRoot });
}
/** PID + the RCON password a freshly launched host was started with. */
export interface LaunchInfo {
  pid: number;
  rconPassword: string;
}
/** Launch the client as a dedicated host on `map`. Returns PID + RCON password.
 * `maxPlayers` opens extra server slots (for many bots) — experimental above 12. */
export function launchHost(
  deadlockRoot: string,
  map: string,
  maxPlayers?: number,
  autoPrep?: boolean,
): Promise<LaunchInfo> {
  return invoke("launch_host", { deadlockRoot, map, maxPlayers, autoPrep });
}
/** Launch Deadlock (normal client, via Steam) to test an installed mod in a real
 * match. `deadlockRoot` is only an exe fallback if Steam can't start. */
export function launchGame(deadlockRoot?: string): Promise<void> {
  return invoke("launch_game", { deadlockRoot });
}
/** Send one RCON command to the server launched from this app; returns output.
 * The password is held in the backend (set by launchHost), so any window can call this. */
export function rconExec(command: string): Promise<string> {
  return invoke("rcon_exec", { command });
}
/** Whether the app-launched server is reachable right now (launched AND
 *  something accepts TCP on the RCON port - not just "a password exists"). */
export function rconReady(): Promise<boolean> {
  return invoke("rcon_ready");
}

/** One-call snapshot of the app-launched server for panels/overlay. */
export interface HostInfo {
  /** A host was launched from this app session (RCON password stored). */
  launched: boolean;
  /** Something is accepting TCP on the RCON/game port right now. */
  listening: boolean;
  /** The map the server was launched on. */
  map: string | null;
  /** P2P connect id from console.log, once the server logged it. */
  connectId: string | null;
  /** Auto-prep progress: "waiting" | "done" | "failed" (null = prep off). */
  prep: string | null;
}
export function hostInfo(): Promise<HostInfo> {
  return invoke("host_info");
}

/** Enable/disable the global F8 overlay hotkey (on only while the Custom
 *  Server tab is enabled, so the overlay can't surprise anyone). */
export function setOverlayHotkey(enabled: boolean): Promise<void> {
  return invoke("set_overlay_hotkey", { enabled });
}
/** Tail the dedicated server's console.log (the in-app server console). */
export function readServerLog(deadlockRoot: string, maxBytes?: number): Promise<string> {
  return invoke("read_server_log", { deadlockRoot, maxBytes });
}
/** The server's P2P connect id ([A:1:…]) from console.log, or null until up. */
export function hostConnectId(deadlockRoot: string): Promise<string | null> {
  return invoke("host_connect_id", { deadlockRoot });
}

/** A flat-scalar world entity (minion / box / powerup) and its editable fields. */
export interface EntityConfig {
  key: string;
  name: string;
  file: string;
  fields: AbilityProp[];
}

/** World entities for a kind: "minions" | "boxes" | "powerups". */
export function worldConfig(
  helperPath: string,
  pakPath: string,
  kind: "minions" | "boxes" | "powerups",
): Promise<EntityConfig[]> {
  return invoke("world_config", { helperPath, pakPath, kind });
}

/** A full randomized override set (every positive gameplay number). */
export interface RandomConfig {
  vdata: { abilityKey: string; propKey: string; value: string }[];
  global: { key: string; value: string }[];
  world: { file: string; entity: string; field: string; value: string }[];
}

/** Options controlling what randomize touches. */
export interface RandomizerOpts {
  /** Leave jump / stamina / dash / sprint / move-speed stats alone. */
  skipMovement: boolean;
  /** Leave cast / channel / wind-up times alone. */
  skipCast: boolean;
  /** Leave world-entity model scale (minions/turrets) alone. */
  skipScale: boolean;
  /** Also randomize hero gun stats (bullet damage, clip, fire rate…). Off by default. */
  includeGuns: boolean;
  /** Don't randomize originally-negative values (keeps results ≥ 0). */
  noNegative: boolean;
  /** "Gamemode": give each shop item a random tier (1–4) and scale its stats to
   *  match (cost is tier-derived, so it re-prices too). Off by default. */
  randomizeItemTiers: boolean;
  /** Also randomize hero base stats (health, move speed, melee, stamina…). Off by default. */
  heroStats: boolean;
  /** Also randomize hero per-level scaling / "investment" (health/damage/tech-power per level). Off by default. */
  heroInvestment: boolean;
  /** Catch-all: also randomize every other uncategorized numeric value across the
   *  global + world-tree data files (minions, boxes, hero leftovers…). Off by default. */
  unsorted: boolean;
}

/** temperature: 0 = tame (±10%), 1 = insane (×0.03–30). */
export function randomizeConfig(
  helperPath: string,
  pakPath: string,
  temperature = 0.5,
  opts?: Partial<RandomizerOpts>,
): Promise<RandomConfig> {
  return invoke("randomize_config", {
    helperPath,
    pakPath,
    temperature,
    skipMovement: opts?.skipMovement ?? false,
    skipCast: opts?.skipCast ?? false,
    skipScale: opts?.skipScale ?? true,
    includeGuns: opts?.includeGuns ?? false,
    noNegative: opts?.noNegative ?? true,
    randomizeItemTiers: opts?.randomizeItemTiers ?? false,
    heroStats: opts?.heroStats ?? false,
    heroInvestment: opts?.heroInvestment ?? false,
    unsorted: opts?.unsorted ?? false,
  });
}

/** One of a hero's voicelines (single-clip soundevent). */
export interface VoiceLine {
  eventName: string;
  arrayKey: string;
  eventsRelpath: string;
  label: string;
  /** First stock clip reference, for preview. */
  stockRef: string | null;
}

/** All of a hero's voicelines (often 1000+). Cached per hero; refresh re-pulls. */
export function heroVoicelines(
  helperPath: string,
  pakPath: string,
  codename: string,
  refresh = false,
): Promise<VoiceLine[]> {
  return invoke("hero_voicelines", { helperPath, pakPath, codename, refresh });
}

/** Coarse bucket for a hero sound event. */
export type HeroSoundCategory = "gunfire" | "abilities" | "movement" | "other";

/**
 * One of a hero's non-VO sound events (gunfire, abilities, movement…). Same
 * shape as {@link VoiceLine} plus a `category`, so it reuses the voiceline
 * lazy-materialization path.
 */
export interface HeroSound {
  eventName: string;
  arrayKey: string;
  eventsRelpath: string;
  label: string;
  stockRef: string | null;
  category: HeroSoundCategory;
}

/** A hero's gunfire/ability/movement sound events. Cached per hero. */
export function heroSounds(
  helperPath: string,
  pakPath: string,
  codename: string,
  refresh = false,
): Promise<HeroSound[]> {
  return invoke("hero_sounds", { helperPath, pakPath, codename, refresh });
}

// ---- Effects (particle VFX) ----

export interface ParticleFolder {
  name: string;
  prefix: string;
  count: number;
}
export interface ParticleFile {
  /** The `.vpcf` reference (override target), e.g. `particles/abilities/x.vpcf`. */
  reference: string;
  label: string;
}
export interface ParticleBrowse {
  folders: ParticleFolder[];
  files: ParticleFile[];
  truncated: boolean;
  total: number;
}

/** Browse the game's particle tree (lazy folders, or recursive search). */
export function browseParticles(
  helperPath: string,
  pakPath: string,
  prefix: string,
  query?: string,
  refresh = false,
): Promise<ParticleBrowse> {
  return invoke("browse_particles", { helperPath, pakPath, prefix, query, refresh });
}

export interface RgbaColor {
  r: number;
  g: number;
  b: number;
  a: number;
}
export interface EffectPreview {
  particlePath: string;
  /** Absolute paths to decoded sprite PNGs the particle uses. */
  sprites: string[];
  /** Distinct colors found (for the base tint / dominant color). */
  colors: RgbaColor[];
}

/** Decompile a particle + decode its sprites for an approximate recolor preview. */
export function effectPreview(
  helperPath: string,
  pakPath: string,
  particlePath: string,
  refresh = false,
): Promise<EffectPreview> {
  return invoke("effect_preview", { helperPath, pakPath, particlePath, refresh });
}

export interface PackIcon {
  /** The pack-internal .vtex_c path (the override target). */
  targetVtexc: string;
  /** Decoded PNG in the app-data cache (usable as an IconMod source). */
  pngPath: string;
  width: number;
  height: number;
}

/** Decode every panorama image (item icons etc.) a mod pack ships, so an
 *  import can adopt them as editable Icon Mods. */
export function packIcons(helperPath: string, source: string): Promise<PackIcon[]> {
  return invoke("pack_icons", { helperPath, source });
}

/** Which of `names` (exe names) are currently running (lock-risk warning). */
export function runningProcesses(names: string[]): Promise<string[]> {
  return invoke("running_processes", { names });
}

/** One of the game's cursor files as it is on disk right now. */
export interface CursorSlotStatus {
  slot: string;
  file: string;
  exists: boolean;
  width: number;
  height: number;
  /** The hot spot the game will use, in pixels. */
  hotX: number;
  hotY: number;
  /** "yours" = this app wrote it; "changed" = it did, something replaced it
   *  since (game update / file verify); "game" = never ours. */
  state: "yours" | "changed" | "game" | "missing";
  hasBackup: boolean;
  /** PNG of the file for display ("" when unreadable). */
  preview: string;
  stockWidth: number;
  stockHeight: number;
  stockHotX: number;
  stockHotY: number;
}

export interface CursorStatus {
  dir: string;
  dirExists: boolean;
  slots: CursorSlotStatus[];
}

/** One ready-made cursor set inside a pack: slot id -> file. */
export interface CursorPackVariant {
  name: string;
  files: Record<string, string>;
}

/** What the game's cursor folder holds (derived from the game pak path). */
export function cursorStatus(pakPath: string): Promise<CursorStatus> {
  return invoke("cursor_status", { pakPath });
}

/** Write the set cursors into the game folder (backing up what they replace)
 *  and put back any cursor that is no longer set. */
export function applyCursors(
  pakPath: string,
  ffmpegPath: string,
  entries: import("../types").CursorEntry[],
): Promise<{ applied: string[]; restored: string[]; dir: string }> {
  return invoke("apply_cursors", { pakPath, ffmpegPath, entries });
}

/** Put back every cursor file this app replaced. */
export function restoreCursors(pakPath: string): Promise<{ restored: number; noBackup: string[] }> {
  return invoke("restore_cursors", { pakPath });
}

/** Open a community cursor pack (archive or folder) and list its cursor sets. */
export function importCursorPack(path: string): Promise<CursorPackVariant[]> {
  return invoke("import_cursor_pack", { path });
}

/** Save the set cursors as a shareable cursor pack zip; resolves to its path. */
export function exportCursorPack(
  ffmpegPath: string,
  entries: import("../types").CursorEntry[],
  outZip: string,
): Promise<string> {
  return invoke("export_cursor_pack", { ffmpegPath, entries, outZip });
}

/** Cheap file identity (`len|mtime`), "" if unreadable - game-update detection. */
export function fileStamp(path: string): Promise<string> {
  return invoke("file_stamp", { path });
}

export interface AppUpdate {
  current: string;
  latest: string;
  url: string;
  /** Direct installer download when the release ships one (one-click path). */
  setupAsset?: string | null;
  /** SHA-256 published with the release asset; verified before it's run. */
  setupSha256?: string | null;
}

/** Newer GitHub release, or null when up to date / offline. */
export function checkAppUpdate(): Promise<AppUpdate | null> {
  return invoke("check_app_update");
}

/** One-click update: downloads the installer, launches it, exits the app. */
export function installAppUpdate(
  setupUrl: string,
  setupSha256?: string | null,
): Promise<void> {
  return invoke("install_app_update", { setupUrl, setupSha256: setupSha256 ?? null });
}

export interface GbCredit {
  name: string;
  /** Their contribution; may be empty. */
  role: string;
  /** GameBanana profile or external URL; may be empty. */
  url: string;
}

/** A GameBanana mod page's attribution info (Mod Combiner credits). */
export interface GbModInfo {
  modId: number;
  pageUrl: string;
  name: string;
  author: string;
  authorUrl: string;
  credits: GbCredit[];
  /** The local vpk's MD5 matched one of the page's release files. Best
   *  effort: downloads are often zips, so false proves nothing. */
  md5Verified: boolean;
  /** Preview image, stashed frontend-side when a link is made via the search
   *  picker (the backend fetch doesn't return one). Old links lack it. */
  thumbUrl?: string;
}

/** Fetch a GameBanana mod page's name/author/credits for attribution.
 *  `vpkPath`, when given, is hashed against the page's release files. */
export function gamebananaModInfo(pageUrl: string, vpkPath?: string): Promise<GbModInfo> {
  return invoke("gamebanana_mod_info", { pageUrl, vpkPath: vpkPath ?? null });
}

export interface GbSearchItem {
  modId: number;
  /** Submission type ("Mod" | "Sound") - pass back to files/download calls. */
  model: string;
  name: string;
  author: string;
  category: string;
  /** Root-category id (0 = unknown) - a card's chip can browse the category. */
  categoryId: number;
  /** Direct subcategory when the root has one - for Mods usually the HERO the
   *  mod belongs to ("Skins · Drifter"). "" = none. */
  subCategory: string;
  subCategoryId: number;
  pageUrl: string;
  /** 220px preview on GameBanana's CDN; "" when the mod has none. */
  thumbUrl: string;
  likes: number;
  views: number;
  /** Page carries content ratings (mature) - hidden unless opted in. */
  nsfw: boolean;
  /** Sound submissions: preview MP3 on GameBanana's CDN ("" = none). */
  audioUrl: string;
}

export interface GbSearchPage {
  items: GbSearchItem[];
  /** False while more pages exist (drives "Load more"). */
  isComplete: boolean;
}

/** Browse Deadlock mods on GameBanana: the submission feed when `query` is
 *  empty, the site search scoped to Deadlock otherwise. `sort` reorders the
 *  browse feed ("downloads" | "likes" | "new"); searches are relevance-ranked.
 *  `model` picks the submission type: "Mod" (default) or "Sound". */
export function gamebananaSearch(
  query: string,
  page: number,
  sort?: string,
  model?: string,
  categoryId?: number,
): Promise<GbSearchPage> {
  return invoke("gamebanana_search", {
    query,
    page,
    sort: sort ?? null,
    model: model ?? null,
    category: categoryId ?? null,
  });
}

export interface GbCategory {
  id: number;
  name: string;
  /** Submissions filed under it (shown on the browse chip). */
  count: number;
}

/** The game's root categories for a submission type - Mods: Skins, HUD…;
 *  Sounds: In-Game Music, Abilities, VOs…. Drives the browse category chips. */
export function gamebananaCategories(model?: string): Promise<GbCategory[]> {
  return invoke("gamebanana_categories", { model: model ?? null });
}

export interface GbFile {
  name: string;
  size: number;
  downloadUrl: string;
  downloadCount: number;
  description: string;
  /** Upload time (unix secs) - 0 when the API didn't provide one. */
  date: number;
}

/** The downloadable files on a mod page (a page can ship several variants). */
export function gamebananaFiles(modId: number, model?: string): Promise<GbFile[]> {
  return invoke("gamebanana_files", { modId, model: model ?? null });
}

export interface GbDownloadResult {
  /** Mountable `_dir.vpk`s found inside the download. */
  vpks: string[];
  /** Loose audio files inside the download - Sound submissions often ship a
   *  bare mp3/wav (or a zip of them) instead of a pak. */
  audios: string[];
  /** Page attribution; md5Verified is true on a clean download. */
  info: GbModInfo;
}

/** Download through GameBanana's own URL (counts on the author's stats),
 *  unpack, and return the vpk(s) and/or audio files inside. */
export function gamebananaDownload(
  modId: number,
  downloadUrl: string,
  fileName: string,
  model?: string,
): Promise<GbDownloadResult> {
  return invoke("gamebanana_download", {
    modId,
    downloadUrl,
    fileName,
    model: model ?? null,
  });
}

/** Unpack a dropped/picked mod archive (.zip/.rar/.7z) into app-data and
 *  return the mountable vpk(s) + loose audio files inside. */
export function extractModArchive(path: string): Promise<{ vpks: string[]; audios: string[] }> {
  return invoke("extract_mod_archive", { path });
}

/** Copy an audio file into the app-data sound library; returns the copy. */
export function libraryAdd(sourcePath: string): Promise<{ path: string; name: string }> {
  return invoke("library_add", { sourcePath });
}

/** Delete a sound's library copy (refuses paths outside the library dir). */
export function libraryRemove(path: string): Promise<void> {
  return invoke("library_remove", { path });
}

export interface ExtractedAudio {
  path: string;
  /** The vpk-internal ref it came from (sounds/x.vsnd_c). */
  sourceRef: string;
}

/** Decode a mod vpk's sounds to playable audio files (capped at 64). */
export function vpkExtractAudio(helperPath: string, vpk: string): Promise<ExtractedAudio[]> {
  return invoke("vpk_extract_audio", { helperPath, vpk });
}

export interface EasyCompileReq {
  contentRoot: string;
  compiledRoot: string;
  gameInfoDir: string;
  resourceCompiler: string;
  ffmpegPath?: string;
  files: string[];
  outDir: string;
  /** Images: compile as world textures (a real .vtex source + .vtex_c) instead
   *  of panorama UI textures. The .vtex + .png sources land in outDir too. */
  vtexSource?: boolean;
}

export interface EasyCompiled {
  input: string;
  /** Where the compiled file landed in the output folder (null on failure). */
  output: string | null;
  error: string | null;
  /** Source files copied beside the output (.vtex + .png in vtex-source mode). */
  extras: string[];
}

/** Easy Compile (experimental): auto-detect each file and compile it to its
 *  `_c` form into `outDir` (images ride the panorama_image_list vtex trick). */
export function easyCompile(req: EasyCompileReq): Promise<EasyCompiled[]> {
  return invoke("easy_compile", { req });
}

export interface HeroImage {
  /** card | card_critical | card_gloat | vertical | sm | mm | background | logo */
  kind: string;
  /** Compiled path the game references (IconMod override target). */
  target: string;
  /** Decoded preview in the app-data cache (PNG; SVG for the logo). */
  preview: string;
  width: number;
  height: number;
  /** SVG assets (the name logo) are display-only for now. */
  svg: boolean;
}

export interface HeroMaterialInfo {
  /** Material stem, e.g. `abrams_upper_body`. */
  name: string;
  /** Vanilla material path (no `_c`), the compile target. */
  vmat: string;
  /** Decoded color map PNG (the UV template) in the app-data cache. */
  colorPng: string;
  width: number;
  height: number;
}

/** List a hero's model materials with their color maps decoded (cached).
 *  These are the swappable/recolorable skin textures. */
export function heroMaterials(
  helperPath: string,
  pakPath: string,
  codename: string,
  refresh = false,
): Promise<HeroMaterialInfo[]> {
  return invoke("hero_materials", { helperPath, pakPath, codename, refresh });
}

/** Decode a hero's replaceable panorama images (cards, icons, minimap,
 *  background, logo) into the app-data cache. */
export function heroImages(
  helperPath: string,
  pakPath: string,
  codename: string,
  displayStem: string,
): Promise<HeroImage[]> {
  return invoke("hero_images", { helperPath, pakPath, codename, displayStem });
}

export interface PosterSheet {
  /** Absolute path of the decoded sheet color texture (PNG). */
  colorPng: string;
  width: number;
  height: number;
}

/** Decompile a poster atlas material (cached) and return its color PNG for display. */
export function posterSheet(
  helperPath: string,
  pakPath: string,
  material: string,
  refresh = false,
): Promise<PosterSheet> {
  return invoke("poster_sheet", { helperPath, pakPath, material, refresh });
}

/** Decompile a particle from the game pak and return its KV3 source text
 *  (feeds the Inspector's outline view). */
export function readParticleText(
  helperPath: string,
  pakPath: string,
  particlePath: string,
): Promise<string> {
  return invoke("read_particle_text", { helperPath, pakPath, particlePath });
}

/** Stage a particle (+ its children) as sources into the CSDK's eim_inspect
 *  addon and launch the CSDK tools on it. Returns a summary line. */
export function openInParticleEditor(
  csdkRoot: string,
  helperPath: string,
  pakPath: string,
  particlePath: string,
): Promise<string> {
  return invoke("open_in_particle_editor", { csdkRoot, helperPath, pakPath, particlePath });
}

/** Copy a user-picked media file into the app-data vault (returns the vaulted
 *  path) so overrides survive the user tidying their Downloads folder. */
export function vaultFile(path: string): Promise<string> {
  return invoke("vault_file", { path });
}

export interface DecodedTexture {
  png: string;
  width: number;
  height: number;
}

/** Decode a texture from the game pak to a cached PNG (Menu Art previews). */
export function decodePakTexture(
  helperPath: string,
  pakPath: string,
  internalPath: string,
): Promise<DecodedTexture> {
  return invoke("decode_pak_texture", { helperPath, pakPath, internalPath });
}

export interface PackScan {
  /** Content kinds carried (sound/model/vfx/ui/texture/config/other). */
  kinds: string[];
  /** Local file/dir mtime (unix secs) - baseline for the GB update check. */
  mtime: number;
  /** Same-file overlaps with other bundled packs (real clobbers: the
   *  later-staged pack wins; merged soundevents are excluded). */
  overlaps: { other: string; count: number }[];
  /** True for a live folder import (a user-managed dir, not an app cache):
   *  re-read on every compile, edits inside land in the next build. */
  live: boolean;
}

/** Scan bundled packs: content kinds, mtimes, and pack-vs-pack overlaps. */
export function packScan(
  helperPath: string,
  paths: string[],
): Promise<Record<string, PackScan>> {
  return invoke("pack_scan", { helperPath, paths });
}

/** Open a particle in Source 2 Viewer with its child tree staged alongside,
 *  so the whole effect renders instead of just the one system. */
export function openInS2v(
  viewerPath: string,
  helperPath: string,
  pakPath: string,
  particlePath: string,
): Promise<string> {
  return invoke("open_in_s2v", { viewerPath, helperPath, pakPath, particlePath });
}

/** Open a particle in an external viewer (VRF's Source2Viewer). */
export function openInViewer(
  viewerPath: string,
  helperPath: string,
  pakPath: string,
  particlePath: string,
): Promise<void> {
  return invoke("open_in_viewer", { viewerPath, helperPath, pakPath, particlePath });
}

/** One sub-folder in the game's sound tree (lazy browse). */
export interface SoundFolder {
  name: string;
  prefix: string;
  count: number;
}

/** One game sound file (override target). */
export interface SoundFile {
  /** The `.vsnd` reference to override, e.g. `sounds/vo/atlas/x.vsnd`. */
  reference: string;
  label: string;
}

export interface SoundBrowse {
  folders: SoundFolder[];
  files: SoundFile[];
  truncated: boolean;
  total: number;
}

/** Browse the game's sound tree under `prefix` (lazy). With `query`, returns a
 *  flat recursive search; without, immediate subfolders + files at that level. */
export function browseGameSounds(
  helperPath: string,
  pakPath: string,
  prefix: string,
  query = "",
  refresh = false,
): Promise<SoundBrowse> {
  return invoke("browse_game_sounds", { helperPath, pakPath, prefix, query, refresh });
}

/** Which of `refs` do NOT exist as real sound files in the pak (placeholder /
 *  legacy refs whose preview would play a wrong or beep sound). */
export function checkSoundRefs(
  helperPath: string,
  pakPath: string,
  refs: string[],
): Promise<string[]> {
  return invoke("check_sound_refs", { helperPath, pakPath, refs });
}

/** A shop item card (icon + category + tier) for the Items tab. */
export interface ItemCard {
  name: string;
  displayName: string;
  /** "weapon" | "vitality" | "spirit" | "other" */
  category: string;
  /** 1..5 (0 = unknown) */
  tier: number;
  iconPath: string | null;
  /** Compiled vtex_c path the game references (override target for a custom icon). */
  iconInternal: string | null;
}

export function itemRoster(
  helperPath: string,
  pakPath: string,
  refresh = false,
): Promise<ItemCard[]> {
  return invoke("item_roster", { helperPath, pakPath, refresh });
}

/** The particle effects belonging to an item (by name convention). */
export function itemParticles(
  helperPath: string,
  pakPath: string,
  itemName: string,
): Promise<string[]> {
  return invoke("item_particles", { helperPath, pakPath, itemName });
}

/** An item's editable sound events (same shape as hero ability sounds). */
export function itemDetail(
  helperPath: string,
  pakPath: string,
  itemName: string,
  refresh = false,
): Promise<HeroAbilitySound[]> {
  return invoke("item_detail", { helperPath, pakPath, itemName, refresh });
}

export function loadProject(path: string): Promise<Project> {
  return invoke("load_project", { path });
}

/** Autosave the project to the app-data dir (no compile). */
export function saveState(project: Project): Promise<void> {
  return invoke("save_state", { project });
}

/** Load the autosaved project, or null if none yet. */
export function loadState(): Promise<Project | null> {
  return invoke("load_state");
}

export function saveProject(path: string, project: Project): Promise<void> {
  return invoke("save_project", { path, project });
}

/** Persist the settings blob to the app-data dir (durable, machine-scoped). */
export function saveSettings(settings: unknown): Promise<void> {
  return invoke("save_settings", { settings });
}

/** Load persisted settings, or null if none saved yet. */
export function loadSettings<T = unknown>(): Promise<T | null> {
  return invoke("load_settings");
}

/** Compile/install preferences that travel WITH a profile - above all the
 *  install-slot memory, so each profile keeps replacing the pakNN it
 *  installed to before instead of stealing whatever slot the last profile
 *  used. */
export interface ProfileCompilePrefs {
  /** null = Auto (reuse this profile's last install, else next free slot);
   *  a number = always that exact slot. */
  installSlot: number | null;
  /** Auto mode's memory: where the last install landed and how big the file
   *  was - reused only while the slot still holds that exact file. */
  lastInstall: { slot: number; bytes: number } | null;
  installAfterCompile: boolean;
  outputMode: "folder" | "vpk";
  vpkName: string;
}

/** A named build config: the project plus its imported mods. Machine paths are
 *  global (in settings), not part of a profile. */
export interface ProfileBlob {
  project: Project;
  importedMods: string[];
  /** Absent in profiles saved before per-profile compile settings shipped.
   *  Loaders then keep the current global values, except on a profile SWITCH,
   *  where the slot resets to auto (the global slot belongs to the profile
   *  being left, and must not get overwritten by this one). */
  compilePrefs?: ProfileCompilePrefs;
}

export function listProfiles(): Promise<string[]> {
  return invoke("list_profiles");
}

export function saveProfile(name: string, data: ProfileBlob): Promise<void> {
  return invoke("save_profile", { name, data });
}

export function loadProfile(name: string): Promise<ProfileBlob | null> {
  return invoke("load_profile", { name });
}

export function deleteProfile(name: string): Promise<void> {
  return invoke("delete_profile", { name });
}

export function renameProfile(from: string, to: string): Promise<void> {
  return invoke("rename_profile", { from, to });
}

/** What `export_shared_pack` copied and rewrote into the pack folder. */
export interface SharedPackReport {
  packed: number;
  copiedBytes: number;
  rewritten: number;
  warnings: string[];
  packJson: string;
}

/** A profile plus the path-keyed settings that must travel with it, flattened
 *  to arrays: the pack exporter rewrites path VALUES, not object keys. */
export interface SharedPackBlob extends ProfileBlob {
  modExcludes?: { path: string; excludes: string[] }[];
  modCredits?: { path: string; credit: GbModInfo }[];
}

export interface SharedPackImportResult {
  name: string;
  data: SharedPackBlob;
  warnings: string[];
}

/** Write the profile portably into a shared folder (a git clone): media copied
 *  under `assets/`, refs rewritten to pack:// form, pack.json on top. */
export function exportSharedPack(
  dir: string,
  name: string,
  data: SharedPackBlob,
): Promise<SharedPackReport> {
  return invoke("export_shared_pack", { dir, name, data });
}

/** Read a shared folder's pack.json with refs pointed at THIS machine's copy. */
export function importSharedPack(dir: string): Promise<SharedPackImportResult> {
  return invoke("import_shared_pack", { dir });
}

export interface ReleasePackage {
  zipPath: string;
  zipBytes: number;
  descriptionPath: string;
}

/** Pack Builder release helper: zip an exported module vpk (+ README) and
 *  write the paste-ready description next to it. */
export function packageModuleRelease(
  vpkPath: string,
  outDir: string,
  zipStem: string,
  description: string,
): Promise<ReleasePackage> {
  return invoke("package_module_release", { vpkPath, outDir, zipStem, description });
}
