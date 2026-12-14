import { useEffect, useMemo, useRef, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { convertFileSrc } from "@tauri-apps/api/core";
import { appDataDir } from "@tauri-apps/api/path";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { openUrl, revealItemInDir } from "@tauri-apps/plugin-opener";
import {
  autodetectPaths,
  checkPaths,
  validateSetup,
  checkSoundRefs,
  copyToDownloads,
  decodeStock as decodeStockApi,
  extractModArchive,
  filesIdentical,
  libraryAdd,
  healMissingSources,
  type HealItem,
  downloadEntry,
  openInViewer,
  itemParticles,
  itemDetail as itemDetailApi,
  randomizeConfig,
  type HeroAbility,
  type HeroAbilitySound,
  type HeroPortrait,
  type HeroSound,
  type VoiceLine,
  type ItemCard,
  loadState,
  newProject,
  probeAudio,
  vaultFile,
  readEventPools,
  refreshVanilla as refreshVanillaApi,
  listEditableEvents,
  writeSoundBaseline,
  writeTabFlavor,
  importPackEvents,
  scanPackContents,
  eventsForRefs,
  type RefEventHit,
  setOverlayHotkey,
  cachePack,
  packCacheLookup,
  packIcons,
  checkAppUpdate,
  digimodDetected,
  installAppUpdate,
  type AppUpdate,
  type HeroImage,
  type HeroMaterialInfo,
  type ImportEvent,
  listSoundeventFiles,
  downloadTools,
  downloadFfmpeg,
  sanitizeName,
  vpkExtractAudio,
  listProfiles,
  saveProfile,
  loadProfile,
  deleteProfile,
  renameProfile,
  type ProfileBlob,
  exportSharedPack,
  importSharedPack,
  compileProject,
  packageModuleRelease,
} from "./lib/api";
import type { PathCheck, SetupCheck } from "./lib/api";
import {
  cHeroDetail as heroDetailApi,
  cHeroImages,
  cHeroMaterials,
  cHeroSounds as heroSoundsApi,
  cHeroVoicelines as heroVoicelinesApi,
  cItemSoundIndex as itemSoundIndex,
  cItemRoster,
  clearDataCache,
  heroStem,
  preloadGameData,
  type PreloadProgress,
} from "./lib/dataCache";
import { SidePanel } from "./components/SidePanel";
import { SoundEventRows, type SoundRowView } from "./components/SoundEventRows";
import { SoundFinder, type FinderRow } from "./components/SoundFinder";
import {
  useSoundInventory,
  sweepableSoundeventFiles,
  isItemSoundFile,
  eventLabel,
  soundRowLabel,
  slotKey,
  parseSoundKey,
} from "./lib/soundInventory";
import { effectivePins, togglePinPatch, movePinPatch, baselineDocument } from "./lib/soundPins";
import { Backdrop } from "./components/Backdrop";
import shippedTabFlavor from "./data/tabFlavor.json";
import { ImportReview, type PackReview, type ReviewEvent, type ReviewGroup } from "./components/ImportReview";
import { SlotSoundPicker, type PickClip, type PickGroup } from "./components/SlotSoundPicker";
import { useEscape } from "./lib/useEscape";
import { SetupSection } from "./components/SetupSection";
import { FirstRunWizard } from "./components/FirstRunWizard";
import { ImportedMods } from "./components/ImportedMods";
import { CompileBar } from "./components/CompileBar";
import { HeroGrid } from "./components/HeroGrid";
import { HeroDetail } from "./components/HeroDetail";
import { VoicelinesPanel } from "./components/VoicelinesPanel";
import { ItemsTab } from "./components/ItemsTab";
import { SoundBrowser } from "./components/SoundBrowser";
import { OverrideEditor } from "./components/OverrideEditor";
import { EffectsBrowser } from "./components/EffectsBrowser";
import { ParticleReference } from "./components/ParticleReference";
import { ParticleOutline } from "./components/ParticleOutline";
import { MenuArtTab } from "./components/MenuArtTab";
import { CursorsTab } from "./components/CursorsTab";
import { PostersTab } from "./components/PostersTab";
import { AnimatedArt } from "./components/AnimatedArt";
import { liveDynpaints } from "./data/dynpaintTargets";
import { hasMaterialLook } from "./data/materialParams";
import { DigimodTab, DEFAULT_DIGIMOD } from "./components/DigimodTab";
import { UiMasterTab } from "./components/UiMasterTab";
import { getCopiedSound } from "./lib/soundClipboard";
import { CustomServer } from "./components/CustomServer";
import { ProfileSwitcher } from "./components/ProfileSwitcher";
import { useToast } from "./components/Toaster";
import { useSettings, slotSoundFolder, sheetSiblingsKey, compilePrefsOf, buildCompileConfig, buildCreditsText, directDurationBump, directReplaceTarget, slotNeedsEventsMerge, worldOverrideCategory, FFMPEG_BUNDLE_URL, TOOLS_BUNDLE_URL, type Settings, type SoundPin } from "./lib/settings";
import { songHash, overrideHash, effectHash, posterHash, heroTexHash, modTexHash } from "./lib/songHash";
import type { AttributeOverride, EffectOverride, EventProject, EventView, HeroMaterialLook, HeroTextureOverride, LibraryItem, PackModule, PosterOverride, Project, Song, SongLayer, SoundOverride } from "./types";
import { GameBananaBrowser } from "./components/GameBananaBrowser";
import { LibraryTab } from "./components/LibraryTab";
import { EasyCompileTab } from "./components/EasyCompileTab";
import { PackBuilderTab, type PackItem } from "./components/PackBuilderTab";
import { ModelSwapTab } from "./components/ModelSwapTab";
import "./index.css";
import "./App.css";

const AUDIO_EXT = /\.(mp3|wav|flac|ogg|m4a|aac)$/i;
const IMAGE_EXT = /\.(png|jpe?g|webp|bmp)$/i;
/** Mod archives the backend can unpack (extract_mod_archive). */
const ARCHIVE_EXT = /\.(zip|rar|7z)$/i;
const DEFAULT_GAIN_DB = 6;

const MOD_COMBINER = "modcombiner";
/** Browse + one-click download Deadlock mods from GameBanana. */
const GAMEBANANA = "gamebanana";
/** The sound library: reusable audio files kept in app-data. */
const LIBRARY = "library";
/** Special always-present tab for shop items (scaffold; sounds wired later). */
const ITEMS = "items";
/** Special always-present tab for loose-file sound replacement (any game sound). */
const REPLACE_SOUNDS = "replacesounds";
/** Special always-present tab for recoloring particle (VFX) effects. */
const EFFECTS = "effects";
/** Reference docs: every particle function class with what it does and the
 *  values vanilla uses (generated by tools/particle-catalog). */
const PARTICLE_GUIDE = "particleguide";
/** Special always-present tab for dedicated-server hosting + config editor. */
const CUSTOM_SERVER = "customserver";
/** Special always-present tab for replacing in-world posters/signs/graffiti. */
const POSTERS = "posters";
/** Animated paintings & signs (goldenboy44's Dynamic Paintings, with permission). */
const ANIMATED_ART = "animatedart";
/** Replace the game's screen art (play-mode cards, any panorama image). */
const MENU_ART = "menuart";
/** Custom mouse cursors: loose files in the game folder, applied from the
 *  tab (never by a compile - the game reads them off disk, not from a pak). */
const CURSORS = "cursors";
/** MoonahMasterUI (the generated HUD mod) splits into three sidebar tabs under
 *  one "UI mods" master: random jumpscares, death media, ability misses. They
 *  all edit the same `project.digimod` config and ship as ONE pak; each tab
 *  shows its own list + knobs (DigimodTab `section`). Shown when the engine
 *  is detected installed, the project configures it, or the toggle opts in. */
const JUMPSCARES = "jumpscares";
const DEATH_MEDIA = "deathmedia";
const ABILITY_MISSES = "abilitymisses";
/** UI Master (experimental): edit the game's panorama layouts/styles. */
const UIMASTER = "uimaster";
/** Easy Compile (experimental): one-off source → `_c` conversion. */
const EASY_COMPILE = "easycompile";
/** Pack Builder: organize the pack's content into named modules (the future
 *  split points for standalone releases). */
const PACK_BUILDER = "packbuilder";
/** Model Replacement: custom hero models compiled via CS2 Workshop Tools. */
const MODEL_SWAP = "modelswap";
/** Catch-all tab for events auto-discovered from a new patch. */
const UNSORTED = "unsorted";

/** Curated top categories for the particle (VFX) browser. */
const PARTICLE_CATEGORIES: { key: string; label: string; prefix: string; hint?: string }[] = [
  {
    key: "abilities",
    label: "Hero Abilities",
    prefix: "particles/abilities",
    hint: "Per-hero ability VFX",
  },
  {
    key: "upgrades",
    label: "Items & Upgrades",
    prefix: "particles/upgrades",
    hint: "Item effects (Cursed Relic = upgrade_glitch)",
  },
  { key: "weapons", label: "Weapons & Gunfire", prefix: "particles/weapons" },
  { key: "world", label: "World & Map", prefix: "particles/world" },
  { key: "status", label: "Status Effects", prefix: "particles/status_effects" },
  { key: "all", label: "Everything (all particles)", prefix: "particles", hint: "Full tree - power users" },
];

/** Curated top categories for the loose-file sound browser (path prefixes into
 *  the game's sound tree). Keeps 79k sounds navigable instead of a flat dump. */
const SOUND_CATEGORIES: { key: string; label: string; prefix: string; hint?: string }[] = [
  { key: "vo", label: "Announcer & Hero VO", prefix: "sounds/vo", hint: "Voice lines (by hero)" },
  { key: "abilities", label: "Hero Abilities", prefix: "sounds/abilities", hint: "Ability SFX (by hero)" },
  { key: "weapons", label: "Weapons & Gunfire", prefix: "sounds/weapons", hint: "Per-hero + shared" },
  { key: "music", label: "Music", prefix: "sounds/music", hint: "Stingers, menu, intro" },
  { key: "ui", label: "UI & Menus", prefix: "sounds/ui" },
  { key: "mods", label: "Items", prefix: "sounds/mods", hint: "Weapon / armor / tech" },
  { key: "hit", label: "Hit Markers", prefix: "sounds/hit_indicators" },
  { key: "player", label: "Player & Foley", prefix: "sounds/player", hint: "Footsteps, movement" },
  { key: "world", label: "World & Objectives", prefix: "sounds/world" },
  { key: "gameplay", label: "Gameplay", prefix: "sounds/gameplay" },
  { key: "guardian", label: "Guardians & NPCs", prefix: "sounds/npc" },
  { key: "ambient", label: "Ambience", prefix: "sounds/ambient" },
  { key: "cosmetics", label: "Cosmetics", prefix: "sounds/cosmetics" },
  { key: "all", label: "Everything (all sounds)", prefix: "sounds", hint: "Full tree - power users" },
];

/** The built-in, undeletable empty profile = stock game (no tracks). */
const VANILLA_NAME = "Vanilla";

/** Mirror the backend's profile-name sanitize so the display name matches the
 *  stored file stem (keeps the active-profile checkmark in sync). */
function cleanProfileName(s: string): string {
  // eslint-disable-next-line no-control-regex
  const out = s.replace(/[<>:"/\\|?*\x00-\x1f]/g, " ").replace(/^\.+|\.+$/g, "").trim();
  return out || "profile";
}

const TAB_LABELS: Record<string, string> = {
  intro: "Match Intro",
  urn: "Urn Music",
  rift: "Rift",
  midboss: "Midboss",
  powerups: "Powerups",
  teamobj: "Team Objectives",
  sinners: "Sinners",
  heroes: "Heroes",
  shop: "Shop Music",
  ui: "UI",
  hideout: "Hideout",
  match: "Match Music",
  stingers: "Stingers",
  brawl: "Brawl Mode",
  gameplay: "Gameplay",
  combat: "Combat",
  mapsfx: "Map SFX",
  ambience: "Ambience",
  npcs: "NPCs",
  [UNSORTED]: "Misc / Search",
  [ITEMS]: "Items",
  [REPLACE_SOUNDS]: "All Sounds",
  [EFFECTS]: "Effects",
  [PARTICLE_GUIDE]: "Particle Guide",
  [POSTERS]: "Static Art",
  [ANIMATED_ART]: "Animated Art",
  [MENU_ART]: "Menu Art",
  [CURSORS]: "Cursors",
  [JUMPSCARES]: "Jumpscares",
  [DEATH_MEDIA]: "Death media",
  [ABILITY_MISSES]: "Ability hit / miss",
  [UIMASTER]: "UI Master",
  [EASY_COMPILE]: "Easy Compile",
  [PACK_BUILDER]: "Pack Builder",
  [MODEL_SWAP]: "Model Replacement",
  [CUSTOM_SERVER]: "Custom Server",
  [MOD_COMBINER]: "Mod combiner",
  [GAMEBANANA]: "GameBanana",
  [LIBRARY]: "Sound Library",
};

/** Canonical sidebar order: Heroes (+Items) on top, curated categories next,
 *  Misc last. Shared by the sidebar and the import review's group sorting. */
const SIDEBAR_ORDER = [
  "heroes", ITEMS,
  "hideout", "intro", "match", "stingers", "brawl",
  "urn", "rift", "midboss", "powerups", "teamobj", "sinners", "shop",
  "gameplay", "combat", "mapsfx", "ambience", "npcs",
  "ui", UNSORTED,
];

/** Parent groupings in the sidebar: a collapsible header over related tabs. */
const TAB_CATEGORIES: { label: string; tabs: string[] }[] = [
  { label: "In-game", tabs: ["urn", "rift", "midboss", "powerups", "teamobj", "sinners", "shop"] },
  { label: "Match", tabs: ["hideout", "intro", "match", "stingers", "brawl"] },
  // Gameplay/Combat carry curated slots; every tab also lists the rest of its
  // files' events under "All" (see routeGroupFor for which files feed which).
  { label: "Game SFX", tabs: ["gameplay", "combat", "mapsfx", "ambience", "npcs"] },
];

/** The ♪ "Sound" master header: every sound-event category/tab nests under
 *  it, with the loose-file browser (All Sounds) as the catch-all at the
 *  bottom — child order follows the `tabs` array, and that one is pushed
 *  last. */
const SOUND_MASTER = "Sounds";
const SOUND_MASTER_CATEGORIES = ["In-game", "Match", "Game SFX"];
const SOUND_MASTER_TABS = ["ui", UNSORTED, LIBRARY, REPLACE_SOUNDS];

/** The Wall Art master header: static sheet painting + animated surfaces
 *  nest under one violet parent, mirroring the ♪ Sound master. */
const WALL_MASTER = "Wall Art";
const WALL_MASTER_TABS = [POSTERS, ANIMATED_ART];

/** The UI mods master header: the three MoonahMasterUI triggers nest under
 *  one red parent (same render path as Sounds / Wall Art). */
const UI_MODS_MASTER = "UI mods";
const UI_MODS_TABS = [JUMPSCARES, DEATH_MEDIA, ABILITY_MISSES];

/** Tabs an auto-discovered/imported slot can be manually moved between. The
 *  id-keyed drill-in tabs (Heroes, Items) are excluded — their UIs render
 *  slots by their own id scheme and wouldn't show a foreign slot. */
const MOVE_TARGETS: { value: string; label: string }[] = [
  "hideout",
  "intro",
  "urn",
  "rift",
  "midboss",
  "powerups",
  "teamobj",
  "sinners",
  "shop",
  "ui",
  "match",
  "stingers",
  "brawl",
  "gameplay",
  "combat",
  "mapsfx",
  "ambience",
  "npcs",
  UNSORTED,
].map((g) => ({ value: g, label: TAB_LABELS[g] ?? g }));

function baseName(path: string): string {
  const file = path.split(/[\\/]/).pop() ?? path;
  return file.replace(/\.[^.]+$/, "");
}

/** Natural pixel size of an image URL (falls back to 200×200 on error). */
function imageNaturalSize(src: string): Promise<{ w: number; h: number }> {
  return new Promise((resolve) => {
    const img = new Image();
    img.onload = () => resolve({ w: img.naturalWidth || 200, h: img.naturalHeight || 200 });
    img.onerror = () => resolve({ w: 200, h: 200 });
    img.src = src;
  });
}

/** Dynamic per-hero ability-sound slots (created on demand, not in the default
 *  schema) are id-prefixed so reconcile can recognize and keep them. */
const HERO_SLOT_PREFIX = "heroabil_";

function heroAbilSlotId(codename: string, eventName: string): string {
  return `${HERO_SLOT_PREFIX}${codename}_${eventName
    .replace(/[^a-z0-9]+/gi, "_")
    .toLowerCase()}`;
}

/** Hero voiceline soundevents file → the owning hero's codename. Voicelines
 *  live in their own per-hero vo file, NOT soundevents/hero/<code>.vsndevts,
 *  so imports must recognize this path too or they land in Misc. */
const VO_HERO_FILE_RE = /^soundevents\/vo\/generated_vo_hero_(.+)\.vsndevts$/;

/** Dynamic per-item sound slots (Items tab), id-prefixed like hero slots. */
const ITEM_SLOT_PREFIX = "itemsnd_";

function itemSndSlotId(itemName: string, eventName: string): string {
  return `${ITEM_SLOT_PREFIX}${itemName}_${eventName
    .replace(/[^a-z0-9]+/gi, "_")
    .toLowerCase()}`;
}

/** Lazily materialized sound slots: a row of a tab's "All" list the user
 *  opened, or a "Most used" pin (shipped baseline + personal pins). Keyed by
 *  the sound's full key (`relpath::event::arrayKey`), never by tab, so a pin
 *  that moves tabs keeps its slot. Persist only with content - while pinned
 *  they are re-injected as defaults on every load instead. */
const SOUND_SLOT_PREFIX = "snd_";

function soundSlotId(relpath: string, eventName: string, arrayKey: string): string {
  return `${SOUND_SLOT_PREFIX}${`${relpath}_${eventName}_${arrayKey}`
    .replace(/[^a-z0-9]+/gi, "_")
    .toLowerCase()}`;
}

function isSoundSlot(id: string): boolean {
  return id.startsWith(SOUND_SLOT_PREFIX);
}

/** A dynamically-created (hero, item or sound-list) slot that should persist only with content. */
function isDynamicSlot(id: string): boolean {
  return id.startsWith(HERO_SLOT_PREFIX) || id.startsWith(ITEM_SLOT_PREFIX) || isSoundSlot(id);
}

/** A curated default slot from the shipped schema (project.rs): always part
 *  of "Most used", never pinnable. */
function isCuratedSlot(id: string): boolean {
  return !isAutoSlot(id) && !isDynamicSlot(id);
}

/** Auto-discovered slots (events a new patch added, surfaced into the
 *  "New / Unsorted" tab). Persisted even when empty so the tab is stable. */
const AUTO_SLOT_PREFIX = "auto_";
/** Slots created by importing an old mod pack (adopted entries). Persisted like
 *  auto slots. */
const IMPORT_SLOT_PREFIX = "imp_";

function isAutoSlot(id: string): boolean {
  return id.startsWith(AUTO_SLOT_PREFIX) || id.startsWith(IMPORT_SLOT_PREFIX);
}

function isImportSlot(id: string): boolean {
  return id.startsWith(IMPORT_SLOT_PREFIX);
}

/** Import artifacts (adopt-only slots with no user edits) the importer creates. */
function isImportArtifact(e: EventProject): boolean {
  return (
    e.songs.length === 0 &&
    (isImportSlot(e.id) ||
      e.id.startsWith(HERO_SLOT_PREFIX) ||
      e.id.startsWith(ITEM_SLOT_PREFIX) ||
      isSoundSlot(e.id) ||
      isAutoSlot(e.id))
  );
}

/** Event names / soundevent files to skip when importing a pack (matched as a
 *  lowercase substring of the event name or its file). "priest" = the Half-Life
 *  crossbow hero mod built on gordon audio; not wanted. "moonah."/"digi." = the
 *  Jumpscares engine's generated sound events (one per library sound, legacy
 *  Digi.* prefix) — they belong to the Jumpscares tab, not sound slots, and
 *  would otherwise flood Ambience via world_ambient_emitters. Ask to add more. */
const EXCLUDED_IMPORT_TERMS = ["priest", "moonah.", "digi."];

function isExcludedImport(relpath: string, eventName: string): boolean {
  const r = relpath.toLowerCase();
  const n = eventName.toLowerCase();
  return EXCLUDED_IMPORT_TERMS.some((t) => r.includes(t) || n.includes(t));
}

function autoSlotId(relpath: string, eventName: string): string {
  return `${AUTO_SLOT_PREFIX}${`${relpath}_${eventName}`
    .replace(/[^a-z0-9]+/gi, "_")
    .toLowerCase()}`;
}

function importSlotId(relpath: string, eventName: string, arrayKey: string): string {
  return `${IMPORT_SLOT_PREFIX}${`${relpath}_${eventName}_${arrayKey}`
    .replace(/[^a-z0-9]+/gi, "_")
    .toLowerCase()}`;
}

/** Best-effort home tab for a discovered/imported event with no curated slot:
 *  ui.vsndevts → UI, and well-known event-name families in the main music/world
 *  files → their curated tab. Anything unrecognized lands in Unsorted (the
 *  catch-all). Slot ids never encode the group, so re-routing an event in a
 *  later version moves it (with its content) instead of duplicating it. Hero
 *  and item events are routed by their own id-aware branches before this. */
function routeGroupFor(relpath: string, eventName: string): string {
  const n = eventName.toLowerCase();
  // Whole-file homes first.
  if (relpath === "soundevents/powerups.vsndevts") return "powerups";
  if (
    relpath.startsWith("soundevents/ambience/") ||
    relpath.includes("world_ambient_emitters")
  )
    return "ambience";
  // The Sinner's Sacrifice soul vault has its own curated tab - route its
  // whole file there (new-patch events included), not to the NPCs catch-all.
  if (relpath === "soundevents/npc/neut_vaults.vsndevts") return "sinners";
  if (relpath.startsWith("soundevents/npc/")) return "npcs";
  // Combat = the hit/hurt/status feedback files; Gameplay = gameplay.vsndevts
  // (last hits, denies, souls, match flow). The midboss's own SFX
  // (horn/low-health/death) live in gameplay.vsndevts but belong with the
  // Midboss tab, not general feedback.
  if (/soundevents\/(player|damage|status_effects)\.vsndevts$/.test(relpath))
    return n.includes("midboss") ? "midboss" : "combat";
  if (relpath === "soundevents/gameplay.vsndevts")
    return n.includes("midboss") ? "midboss" : "gameplay";
  if (/soundevents\/(ziplines|breakables)\.vsndevts$/.test(relpath)) return "mapsfx";
  // Chat-wheel pings and hero-poster cosmetics are menu-feedback sounds; they
  // ride with the UI tab (and its includeUiSounds build gate).
  if (/soundevents\/(chat_wheel|cosmetics)\.vsndevts$/.test(relpath)) return "ui";
  if (relpath === "soundevents/music_arpeggiator.vsndevts") return "match";
  // soundevents/mods/* are shop-item sounds: imports route them into the Items
  // tab per owning item (via the item index); only unindexed/new-patch ones
  // fall through to Misc, where the move-to-tab control covers them.
  if (
    relpath === "soundevents/music.vsndevts" ||
    relpath === "soundevents/world.vsndevts"
  ) {
    // Hideout/queue music has its own tab (the curated Connecting slot lives
    // there too, but new MatchIntro.* events still belong with the intro).
    if (n.includes("hideout")) return "hideout";
    if (n.includes("matchintro")) return "intro";
    // Idol = the music events; Soul.Urn.* = the urn's own SFX (pickup/carry/
    // cash-in). Segment match, NOT includes("urn") — "returned" contains "urn".
    if (n.includes("idol") || /(^|\.)urn(\.|$)/.test(n)) return "urn";
    if (n.includes("koth")) return "rift";
    if (n.includes("midboss") || n.includes("rejuv")) return "midboss";
    if (n.includes("powerup")) return "powerups";
    if (/tier\d|titan/.test(n)) return "teamobj";
    if (n.includes("shop")) return "shop";
    if (
      n.startsWith("ui.") ||
      n.includes("mainmenu") ||
      n.includes("pause") ||
      n.includes("matchmake")
    )
      return "ui";
    if (n.includes("brawl")) return "brawl";
    if (n.startsWith("stinger.")) return "stingers";
    // Every remaining music-file event is match-flow music; world-file
    // leftovers are map interactables (teleporters, bounce pads, zap towers).
    return relpath === "soundevents/music.vsndevts" ? "match" : "mapsfx";
  }
  if (relpath.endsWith("ui.vsndevts") && !relpath.includes("soundevents/base/")) return "ui";
  return UNSORTED;
}

/** Misc-tab card: what the bundled mods put in the final pack that has no
 *  editor tab (models, effects, textures, raw files) - so nothing ships
 *  invisibly. Counts load lazily per mod. */
function BundledExtrasCard({
  mods,
  names,
  helperPath,
  pakPath,
}: {
  mods: string[];
  names: Record<string, string>;
  helperPath: string;
  pakPath: string;
}) {
  const [rows, setRows] = useState<Record<string, string>>({});
  useEffect(() => {
    let live = true;
    void (async () => {
      for (const m of mods) {
        try {
          const c = await scanPackContents(helperPath, pakPath, m);
          const parts = (
            [
              [c.overwrites.length, "replaced original sounds"],
              [c.ownSounds.length, "own sound files"],
              [c.models.length, "model files"],
              [c.particles.length, "effect files"],
              [c.materials.length, "texture files"],
              [c.panorama.length, "UI files"],
              [c.other.length, "other files"],
            ] as [number, string][]
          )
            .filter(([n]) => n > 0)
            .map(([n, label]) => `${n} ${label}`)
            .join(" · ");
          if (!live) return;
          setRows((p) => ({ ...p, [m]: parts || "nothing beyond its sound events" }));
        } catch {
          if (live) setRows((p) => ({ ...p, [m]: "couldn't scan this pack" }));
        }
      }
    })();
    return () => {
      live = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [mods.join("|")]);
  if (mods.length === 0) return null;
  return (
    <div className="mb-4 rounded-lg border border-zinc-800 bg-zinc-900/40 p-3">
      <span className="text-xs font-semibold text-zinc-300">Also in your final pack</span>
      <p className="mt-0.5 text-[11px] leading-relaxed text-zinc-500">
        Bundled mods ship files with no editor tab here (models, effects, textures…) -
        they ride along byte-for-byte. Full file tree + per-file excludes: Options, then
        Preview build, in the bottom bar. Remove a whole mod in the Mod combiner.
      </p>
      <div className="mt-2 flex flex-col gap-1">
        {mods.map((m) => (
          <div key={m} className="flex items-baseline gap-2 text-[11px]">
            <span className="shrink-0 font-medium text-zinc-300" title={m}>
              {names[m] || m.split(/[\\/]/).pop()}
            </span>
            <span className="min-w-0 truncate text-zinc-500">{rows[m] ?? "scanning…"}</span>
          </div>
        ))}
      </div>
    </div>
  );
}

/** A slot carries user content worth persisting. */
function slotHasContent(e: EventProject): boolean {
  return (
    e.songs.length > 0 ||
    e.adopted.length > 0 ||
    e.excludedEntries.length > 0 ||
    e.removedEntries.length > 0 ||
    (e.attributeOverrides?.length ?? 0) > 0
  );
}

/** Pack Builder content key for a bundled vpk: keyed by basename, not path, so
 *  module layouts survive Shared Pack sync between machines. */
function bundledModKey(vpkPath: string): string {
  return `mod:${(vpkPath.split(/[\\/]/).pop() ?? vpkPath).toLowerCase()}`;
}

/** The slice of the project one Pack Builder module owns, with the SAME
 *  experimental gating the CompileBar applies (hidden tabs' content must not
 *  ship in a module export either). */
function modulePartsFor(p: Project, s: Settings, mod: PackModule) {
  const keys = new Set(mod.items);
  return {
    events: p.events.filter((e) => keys.has(`slot:${e.id}`)),
    iconMods: (p.iconMods ?? []).filter((m) => keys.has(`icon:${m.id}`)),
    soundOverrides: (p.soundOverrides ?? []).filter((o) => keys.has(`sound:${o.id}`)),
    effectOverrides: s.experimentalEffects
      ? (p.effectOverrides ?? []).filter((o) => keys.has(`effect:${o.id}`))
      : [],
    posterOverrides: (p.posterOverrides ?? []).filter((o) => keys.has(`poster:${o.id}`)),
    heroTextures: (p.heroTextures ?? []).filter((t) => keys.has(`herotex:${t.id}`)),
    uiOverrides: s.experimentalUiMaster
      ? (p.uiOverrides ?? []).filter((u) => keys.has(`ui:${u.targetRel}`))
      : [],
    digimod: keys.has("digimod") ? (p.digimod ?? null) : null,
    hasGameplay: keys.has("gameplay") && s.experimentalServer,
    importedMods: s.importedMods.filter((m) => keys.has(bundledModKey(m))),
    modTextureOverrides: (p.modTextureOverrides ?? []).filter((o) =>
      keys.has(`modtex:${o.id}`),
    ),
    modelOverrides: (p.modelOverrides ?? []).filter((o) => keys.has(`model:${o.id}`)),
  };
}

/** Paste-ready release description for one exported module: what's inside,
 *  how to install, credits for its bundled mods. Plain text so it drops into
 *  a GameBanana page (or anywhere) unchanged. */
function buildModuleReleaseText(
  modName: string,
  parts: ReturnType<typeof modulePartsFor>,
  s: Settings,
): string {
  const inside: string[] = [];
  const bullet = (n: number, what: string, names: string[] = []) => {
    if (n === 0) return;
    let line = `- ${n} ${what}${n === 1 ? "" : "s"}`;
    if (names.length > 0) {
      const shown = names.slice(0, 8);
      line += `: ${shown.join(", ")}${names.length > shown.length ? ", ..." : ""}`;
    }
    inside.push(line);
  };
  const slots = parts.events.filter(slotHasContent);
  bullet(slots.length, "custom sound slot", slots.map((e) => e.side || e.eventName));
  bullet(parts.soundOverrides.length, "replaced sound file");
  bullet(parts.iconMods.filter((m) => m.enabled !== false).length, "custom image/icon");
  bullet(parts.posterOverrides.length, "wall art replacement");
  bullet(
    parts.heroTextures.length,
    "hero skin",
    parts.heroTextures.map((t) => t.label || t.hero),
  );
  bullet(parts.effectOverrides.length, "effect recolor");
  bullet(parts.uiOverrides.length, "UI edit");
  if (parts.digimod) inside.push("- Jumpscares (MoonahMasterUI)");
  if (parts.hasGameplay) inside.push("- Gameplay config edits (custom/private servers only)");
  for (const m of parts.importedMods) {
    const info = s.importedModCredits?.[m];
    inside.push(`- Bundled mod: ${info?.name || (m.split(/[\\/]/).pop() ?? m)}`);
  }
  const credits = buildCreditsText({ ...s, importedMods: parts.importedMods });
  return [
    modName,
    "",
    "WHAT'S INSIDE",
    ...(inside.length > 0 ? inside : ["- (empty module)"]),
    "",
    "HOW TO INSTALL",
    "Copy pak01_dir.vpk into Deadlock's game/citadel/addons folder, renamed to the",
    "next free slot (pak01_dir.vpk, pak02_dir.vpk, ...). Or one-click install it",
    "with Moonahs Mod Maker. If mods don't load, gameinfo.gi is missing the",
    "citadel/addons search path - the app can patch that for you.",
    ...(credits ? ["", "CREDITS", credits] : []),
    "",
    "----",
    "Built with Moonahs Mod Maker: https://gamebanana.com/tools/23422",
  ].join("\n");
}

/** Align a saved project to the current slot schema: ordered by the default,
 *  preferring saved slot data (songs, refreshed stock) where the id still exists,
 *  dropping saved slots no longer in the schema, and adding any new default slots.
 *  Dynamic hero ability slots are kept only when they hold content (empty ones,
 *  created just by browsing a hero, are pruned). */
function reconcileProject(savedIn: Project, defIn: Project, pins: Map<string, SoundPin>): Project {
  const saved = { ...savedIn, events: migrateLegacyHeroSlots(savedIn.events) };
  // "Most used" pins (shipped baseline + personal) are default slots too: an
  // empty `snd_` slot per pin whose sound no curated/auto/import slot already
  // covers. Deterministic ids mean a previously materialized row with content
  // merges by id below and keeps everything.
  const def = withPinnedDefaults(defIn, saved, pins);
  const savedById = new Map(saved.events.map((e) => [e.id, e]));
  const defIds = new Set(def.events.map((e) => e.id));
  // Saved content wins, but a curated slot's tab home, label and TARGET
  // (event, array, file, merge mode) follow the CURRENT defaults - so a new
  // app version can re-home slots (e.g. the queue/loading music moving from
  // UI into the Hideout tab) or re-target them (the Rift loop layers moving
  // from single-file direct replacement to per-layer merge pools) without
  // stranding users' saved tracks. Only `stockEntry` stays saved: the
  // "Fix for new patch" refresh re-pins it to the live game.
  const merged = def.events.map((d) => {
    const s = savedById.get(d.id);
    return s
      ? {
          ...s,
          group: d.group,
          side: d.side,
          eventName: d.eventName,
          arrayKey: d.arrayKey,
          eventsRelpath: d.eventsRelpath,
          directOnly: d.directOnly,
          stackDefault: d.stackDefault,
        }
      : d;
  });
  const extras = saved.events.filter(
    (e) =>
      !defIds.has(e.id) &&
      // Auto-discovered slots persist always (keep the catch-all tab stable);
      // hero/item slots persist only when they hold content. A CURATED slot
      // that left the defaults (a patch removed its event - Stinger.KillStreak
      // on 2026-09-29) also stays while it holds content: the compile skips it
      // as drifted and "Fix for new patch" reports it, but the user's track
      // is never silently dropped from the project.
      (isAutoSlot(e.id) ||
        (isDynamicSlot(e.id) && slotHasContent(e)) ||
        (!isAutoSlot(e.id) && !isDynamicSlot(e.id) && slotHasContent(e))) &&
      // Excluded imports (EXCLUDED_IMPORT_TERMS, e.g. the priest mod or the
      // Jumpscares engine's Moonah./Digi. events) are purged on load — adopted
      // refs and importer-absorbed songs (importedRef) go with them, but never
      // a song the user added by hand (autosave would make that permanent).
      !(
        isExcludedImport(e.eventsRelpath, e.eventName) &&
        e.songs.every((s) => !!s.importedRef)
      ),
  );
  // Re-home previously-Unsorted auto/import/sound slots whose event family the
  // router now recognizes. Ids are group-independent, so this moves the slot
  // (with all its content) to its proper tab instead of duplicating it. The
  // Combat split (damage/status/player files used to route to Gameplay) is a
  // one-time re-home of the same kind: only group "gameplay" is touched, so a
  // slot the user moved elsewhere by hand stays put.
  const combatFile = /soundevents\/(player|damage|status_effects)\.vsndevts$/;
  const events = [...merged, ...extras].map((e) => {
    if (!(isAutoSlot(e.id) || isImportSlot(e.id) || isSoundSlot(e.id))) return e;
    if (e.group === UNSORTED) return { ...e, group: routeGroupFor(e.eventsRelpath, e.eventName) };
    if (e.group === "gameplay" && combatFile.test(e.eventsRelpath))
      return { ...e, group: routeGroupFor(e.eventsRelpath, e.eventName) };
    return e;
  });
  const finalEvents = enforceSoundNames(dedupeReimportedSongs(migrateVoicelineSlots(events)));
  return {
    ...saved,
    events: finalEvents,
    modules: migrateLegacyModuleKeys(saved.modules),
  };
}

/** An empty sound slot for one inventory entry / pin. */
function makeSoundSlot(
  sound: { eventsRelpath: string; eventName: string; arrayKey: string },
  group: string,
  side: string,
  stockEntry: string,
): EventProject {
  return {
    id: soundSlotId(sound.eventsRelpath, sound.eventName, sound.arrayKey),
    group,
    side,
    eventName: sound.eventName,
    arrayKey: sound.arrayKey,
    stockEntry,
    vsndDurationMode: "auto",
    vsndDurationManual: null,
    songs: [],
    previousOwnedNames: [],
    excludedEntries: [],
    removedEntries: [],
    adopted: [],
    eventsRelpath: sound.eventsRelpath,
  };
}

/** The default schema plus one empty `snd_` slot per "Most used" pin whose
 *  sound isn't covered by a curated default or a saved auto/import slot. */
function withPinnedDefaults(def: Project, saved: Project, pins: Map<string, SoundPin>): Project {
  if (pins.size === 0) return def;
  const covered = new Set<string>([
    ...def.events.map(slotKey),
    ...saved.events.filter((e) => !isSoundSlot(e.id)).map(slotKey),
  ]);
  const extra: EventProject[] = [];
  for (const [key, pin] of pins) {
    if (covered.has(key)) continue;
    const parsed = parseSoundKey(key);
    if (!parsed) continue;
    extra.push(
      makeSoundSlot(parsed, pin.group, pin.label ?? soundRowLabel(parsed.eventName, parsed.arrayKey), ""),
    );
  }
  return extra.length ? { ...def, events: [...def.events, ...extra] } : def;
}

/** Fold other slots' content into `target` (same event): songs, adopted
 *  entries, exclusions and removals union in; a song/adoption already carried
 *  (same pack ref) is not doubled. Hand-added songs are never deduped. */
function foldSlots(target: EventProject, extras: EventProject[]): EventProject {
  return extras.reduce((t, e) => {
    const have = new Set([
      ...t.adopted.map((a) => a.reference),
      ...t.songs.map((s) => s.importedRef).filter((r): r is string => !!r),
    ]);
    return {
      ...t,
      songs: [...t.songs, ...e.songs.filter((s) => !s.importedRef || !have.has(s.importedRef))],
      adopted: [...t.adopted, ...e.adopted.filter((a) => !have.has(a.reference))],
      excludedEntries: [...new Set([...t.excludedEntries, ...e.excludedEntries])],
      removedEntries: [...new Set([...t.removedEntries, ...e.removedEntries])],
      previousOwnedNames: [...new Set([...t.previousOwnedNames, ...e.previousOwnedNames])],
    };
  }, target);
}

/** One-time cleanup: older imports parked hero voiceline events in Misc under
 *  imp_/auto_ ids, but the Heroes drill-in looks slots up by heroAbilSlotId -
 *  those edits were invisible there. Re-id them to the drill-in slot, folding
 *  content into an existing one (adopted refs dedupe against what it carries). */
function migrateVoicelineSlots(events: EventProject[]): EventProject[] {
  const moved = new Map<string, EventProject[]>();
  const rest: EventProject[] = [];
  for (const e of events) {
    const m = isAutoSlot(e.id) ? e.eventsRelpath.match(VO_HERO_FILE_RE) : null;
    if (m) {
      const id = heroAbilSlotId(m[1], e.eventName);
      moved.set(id, [...(moved.get(id) ?? []), e]);
    } else rest.push(e);
  }
  if (!moved.size) return events;
  const out = rest.map((e) => (moved.has(e.id) ? foldSlots(e, moved.get(e.id)!) : e));
  for (const [id, list] of moved) {
    if (rest.some((e) => e.id === id)) continue;
    const [first, ...more] = list;
    out.push(foldSlots({ ...first, id, group: "heroes" }, more));
  }
  return out;
}

/** Curated hero slots that predate the Heroes drill-in (they lived in the
 *  old flat Heroes tab). The drill-in looks slots up by heroAbilSlotId, so a
 *  legacy slot's tracks were invisible there - and a second, empty slot for
 *  the same event got created next to it. id -> the hero's codename + the
 *  drill-in's label for that event. */
const LEGACY_HERO_SLOTS: Record<string, { codename: string; eventName: string; side: string }> = {
  // "Billy - Blasted (E)" = Punkgoat.Blasted.Lp, the Blasted ambient loop.
  hero_billy_blasted: {
    codename: "punkgoat",
    eventName: "Punkgoat.Blasted.Lp",
    side: "Ambient Looping",
  },
};

/** The drill-in slot id a legacy curated hero slot maps to. */
function legacyHeroSlotTarget(id: string): string | null {
  const legacy = LEGACY_HERO_SLOTS[id];
  return legacy ? heroAbilSlotId(legacy.codename, legacy.eventName) : null;
}

/** One-time migration: re-id legacy curated hero slots to their drill-in id,
 *  folding into the drill-in slot when both exist (the user may have added
 *  tracks in both places), so the Heroes tab shows every track. */
function migrateLegacyHeroSlots(events: EventProject[]): EventProject[] {
  if (!events.some((e) => LEGACY_HERO_SLOTS[e.id])) return events;
  const moved = new Map<string, EventProject[]>();
  const rest: EventProject[] = [];
  for (const e of events) {
    const legacy = LEGACY_HERO_SLOTS[e.id];
    const id = legacyHeroSlotTarget(e.id);
    if (legacy && id) {
      moved.set(id, [
        ...(moved.get(id) ?? []),
        { ...e, id, group: "heroes", side: legacy.side, eventName: legacy.eventName },
      ]);
    } else rest.push(e);
  }
  const out = rest.map((e) => (moved.has(e.id) ? foldSlots(e, moved.get(e.id)!) : e));
  for (const [id, list] of moved) {
    if (rest.some((e) => e.id === id)) continue;
    const [first, ...more] = list;
    out.push(foldSlots(first, more));
  }
  return out;
}

/** Pack Builder membership keys follow a migrated slot id. */
function migrateLegacyModuleKeys(modules: PackModule[] | undefined): PackModule[] | undefined {
  if (!modules?.length) return modules;
  let changed = false;
  const out = modules.map((m) => {
    const items = m.items.map((k) => {
      const target = k.startsWith("slot:") ? legacyHeroSlotTarget(k.slice(5)) : null;
      if (!target) return k;
      changed = true;
      return `slot:${target}`;
    });
    return { ...m, items: [...new Set(items)] };
  });
  return changed ? out : modules;
}

/** One-time cleanup: re-importing a pack used to re-convert already-absorbed
 *  tracks, doubling every one as a `name_2`-style copy. Drop songs that are a
 *  numbered-name duplicate of an earlier track in the same slot converted
 *  from the SAME pack ref - `importedRef` is what identifies a re-import
 *  double. Tracks without one are the user's own (a deliberate copy-paste
 *  into the same slot to double its pool weight looks identical otherwise)
 *  and must never be deduped. */
function dedupeReimportedSongs(events: EventProject[]): EventProject[] {
  return events.map((e) => {
    if (e.songs.length < 2) return e;
    const kept: Song[] = [];
    for (const s of e.songs) {
      const isDup = kept.some((k) => {
        if (!k.importedRef || k.importedRef !== s.importedRef) return false;
        if (k.label !== s.label) return false;
        if (Math.abs((k.trimEnd - k.trimStart) - (s.trimEnd - s.trimStart)) > 0.01) return false;
        const esc = k.soundName.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
        return new RegExp(`^${esc}_\\d+$`).test(s.soundName);
      });
      if (!isDup) kept.push(s);
    }
    return kept.length === e.songs.length ? e : { ...e, songs: kept };
  });
}

/** Mirror the backend rule: sound names become game file paths, so they must
 *  be lowercase letters/numbers (runs of anything else collapse to `_`). */
function cleanSoundName(input: string): string {
  const out = input
    .trim()
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "_")
    .replace(/^_+|_+$/g, "");
  return out || "track";
}

/** Migrate legacy data: rename any track whose soundName breaks the rule
 *  (uppercase / special characters), keeping names unique project-wide. A
 *  renamed track drops its compiled hash so the next compile re-renders it. */
function enforceSoundNames(events: EventProject[]): EventProject[] {
  const used = new Set<string>();
  const claim = (base: string): string => {
    if (!used.has(base)) {
      used.add(base);
      return base;
    }
    let i = 2;
    while (used.has(`${base}_${i}`)) i++;
    const n = `${base}_${i}`;
    used.add(n);
    return n;
  };
  return events.map((e) => {
    if (e.songs.length === 0) return e;
    let changed = false;
    const songs = e.songs.map((s) => {
      const name = claim(cleanSoundName(s.soundName));
      if (name === s.soundName) return s;
      changed = true;
      return { ...s, soundName: name, lastCompiledHash: null };
    });
    return changed ? { ...e, songs } : e;
  });
}

/** A track named exactly like an original sound OVERWRITES that file — auto-
 *  exclude the colliding original entry so the array doesn't double-play the
 *  replacement (this also flips the panel's "replace" switch on). Applied when
 *  a track is added, renamed or absorbed; one-shot, so re-enabling by hand is
 *  never fought. */
function withAutoReplace(
  e: EventProject,
  soundNames: string[],
  globalFolder: string,
  poolEntries: string[] | undefined,
): EventProject {
  const folder = slotSoundFolder(e, globalFolder).replace(/\/+$/, "");
  const originals = new Set([...(poolEntries ?? []), ...(e.stockEntry ? [e.stockEntry] : [])]);
  const hits = soundNames
    .map((n) => `${folder}/${n}.vsnd`)
    .filter(
      (r) => originals.has(r) && !e.excludedEntries.includes(r) && !e.removedEntries.includes(r),
    );
  return hits.length ? { ...e, excludedEntries: [...e.excludedEntries, ...hits] } : e;
}

function accentFor(ev: { group: string; side: string }): string {
  if (ev.group === "intro") return ev.side === "Mother" ? "#3974ae" : "#ffac10";
  if (ev.group === "urn") return "#a855f7"; // violet
  if (ev.group === "rift") return "#22d3ee"; // cyan (KotH rift)
  if (ev.group === "midboss") return "#f97316"; // orange
  if (ev.group === "powerups") return "#84cc16"; // lime
  if (ev.group === "teamobj") return "#60a5fa"; // blue
  if (ev.group === "sinners") return "#d4a017"; // slot-machine gold (soul vault)
  if (ev.group === "shop") return "#10b981"; // emerald (souls/shop)
  if (ev.group === "ui") return "#38bdf8"; // sky (menus)
  if (ev.group === "hideout") return "#a5b4fc"; // periwinkle (hideout at night)
  if (ev.group === "match") return "#f472b6"; // pink (match flow)
  if (ev.group === "stingers") return "#facc15"; // yellow (kill streaks)
  if (ev.group === "brawl") return "#fb7185"; // rose (brawl mode)
  if (ev.group === "mapsfx") return "#4ade80"; // green (map interactables)
  if (ev.group === "ambience") return "#2dd4bf"; // teal (ambience)
  if (ev.group === "npcs") return "#e879f9"; // fuchsia (NPCs)
  if (ev.group === "gameplay") return "#f87171"; // red (hit feedback)
  if (ev.group === "combat") return "#fb923c"; // orange (combat SFX)
  if (ev.group === UNSORTED) return "#fbbf24"; // amber (new/unsorted)
  if (ev.group === "heroes") return "#a7fff1"; // mint (heroes)
  if (ev.group === ITEMS) return "#fb923c"; // orange (items)
  if (ev.group === EFFECTS) return "#c084fc"; // violet (VFX)
  if (ev.group === PARTICLE_GUIDE) return "#818cf8"; // indigo (VFX docs)
  if (ev.group === POSTERS) return "#8b5cf6"; // deep violet (posters)
  if (ev.group === ANIMATED_ART) return "#a78bfa"; // lighter violet (animated art)
  if (ev.group === MENU_ART) return "#67e8f9"; // light cyan (menu art)
  if (ev.group === CURSORS) return "#bef264"; // lime (cursors)
  if (ev.group === JUMPSCARES) return "#ef4444"; // red (spooky)
  if (ev.group === DEATH_MEDIA) return "#f87171"; // lighter red (deaths)
  if (ev.group === ABILITY_MISSES) return "#fb7185"; // rose-red (ability misses)
  if (ev.group === UIMASTER) return "#f59e0b"; // amber (experimental UI editing)
  if (ev.group === EASY_COMPILE) return "#fbbf24"; // amber (compiler utility)
  if (ev.group === PACK_BUILDER) return "#5eead4"; // teal (pack organization)
  if (ev.group === MODEL_SWAP) return "#fda4af"; // rose (custom models)
  if (ev.group === CUSTOM_SERVER) return "#38bdf8"; // sky (server)
  if (ev.group === GAMEBANANA) return "#eab308"; // GameBanana yellow
  if (ev.group === LIBRARY) return "#93c5fd"; // light blue (library shelf)
  return "#e0564f"; // heroes
}

/** decoded-file path -> blob: URL (Linux playback workaround, see decodeStock). */
const stockBlobUrls = new Map<string, string>();

export default function App() {
  const [project, setProject] = useState<Project | null>(null);
  const [pools, setPools] = useState<Record<string, EventView>>({});
  // Pool/stock refs that don't exist as real files in the game pak — their
  // "preview" would play a beep or a wrong clip, so the UI hides it.
  const [missingSoundRefs, setMissingSoundRefs] = useState<Set<string>>(new Set());
  // Global "modified only" filter: sidebar, slot lists and the hero/item grids
  // show only what carries the user's changes, for quick navigation.
  const [modifiedOnly, setModifiedOnly] = useState(false);
  // Mod-import review modal state (+ the scanned events awaiting confirm).
  const [packReview, setPackReview] = useState<PackReview | null>(null);
  const pendingImportEvents = useRef<ImportEvent[] | null>(null);
  // Picking/dropping several vpks queues them here: reviews run one at a
  // time, the next opening when the current one closes (confirm, cancel, or
  // a failed scan). Stamped with the profile so a mid-queue profile switch
  // drops the leftovers instead of importing into the wrong profile.
  const importQueue = useRef<{ profile: string; vpks: string[] }>({ profile: "", vpks: [] });
  // Packs that got bundled without credits during this run - once the whole
  // queue is done, the combiner's link picker offers them one at a time.
  const pendingAutoLink = useRef<string[]>([]);
  const [autoLink, setAutoLink] = useState<string | null>(null);
  // A compile is running (the Backdrop sigil glows + spins faster).
  const [compileBusy, setCompileBusy] = useState(false);
  // Particle Guide deep link: class to scroll to + expand on next render.
  const [guideFocus, setGuideFocus] = useState<string | null>(null);
  // Effect Inspector modal (outline any particle; ref null = start on search).
  const [inspector, setInspector] = useState<{ open: boolean; ref: string | null }>({
    open: false,
    ref: null,
  });
  // Refs sourced from stock-path replacement files: always converted into the
  // user's own tracks on import (there's nothing to "link" — the ref IS the
  // original's path), with the pack's file dropped from the bundle after.
  const pendingOverwriteRefs = useRef<Set<string>>(new Set());
  // Per-song expand state, kept here (not in the card) so it survives tab
  // switches. Default = collapsed; a song is expanded when freshly dropped/
  // created, or once the user opens it — and stays that way on return.
  const [expandedSongs, setExpandedSongs] = useState<Record<string, boolean>>({});
  const [dropTarget, setDropTarget] = useState<string | null>(null);
  /** True while OS files are dragged over the window (tabs show a drop hint). */
  const [fileDragging, setFileDragging] = useState(false);
  const [activeTab, setActiveTab] = useState<string>("intro");
  // Tab flavor text (the one-liner under each tab title): shipped JSON,
  // editable in DEV builds only - the editor writes the repo data file so
  // edits ship with the next release (same pattern as the sound baseline).
  const [tabFlavor, setTabFlavor] = useState<Record<string, string>>(
    shippedTabFlavor as Record<string, string>,
  );
  const [flavorEdit, setFlavorEdit] = useState<string | null>(null);
  useEffect(() => setFlavorEdit(null), [activeTab]);
  // Selected hero in the Heroes grid (codename, e.g. "punkgoat") -> opens the
  // per-hero menu (background + ability bar + inline sounds).
  const [selectedHero, setSelectedHero] = useState<string | null>(null);
  const [selectedHeroInfo, setSelectedHeroInfo] = useState<HeroPortrait | null>(null);
  const [heroAbilities, setHeroAbilities] = useState<HeroAbility[] | null>(null);
  const [heroDetailLoading, setHeroDetailLoading] = useState(false);
  const [selectedAbility, setSelectedAbility] = useState<string | null>(null);
  // Voicelines view for the selected hero (toggled from the hero menu).
  const [showVoicelines, setShowVoicelines] = useState(false);
  const [voicelines, setVoicelines] = useState<VoiceLine[] | null>(null);
  const [voicelinesLoading, setVoicelinesLoading] = useState(false);
  // The hero's full non-VO sound set (gunfire/abilities/movement), shown in the
  // hero detail under the ability bar.
  const [heroSounds, setHeroSounds] = useState<HeroSound[] | null>(null);
  const [heroSoundsLoading, setHeroSoundsLoading] = useState(false);
  // The selected hero's replaceable panorama images (cards/icons/minimap/bg/logo).
  const [heroImgs, setHeroImgs] = useState<HeroImage[] | null>(null);
  useEffect(() => {
    setHeroImgs(null);
    if (!selectedHero) return;
    const s = settingsRef.current;
    // backgrounds + hero_names use the display-name stem (abrams, grey_talon…);
    // cards/icons use the internal codename (selectedHero).
    const stem = heroStem(selectedHeroInfo?.displayName ?? selectedHero);
    let cancelled = false;
    cHeroImages(s.vpkHelperPath, s.deadlockPak, selectedHero, stem)
      .then((r) => !cancelled && setHeroImgs(r))
      .catch(() => !cancelled && setHeroImgs([]));
    return () => {
      cancelled = true;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [selectedHero, selectedHeroInfo]);

  // Replace / clear one hero image slot (rides the icon-mod pipeline).
  async function pickHeroImage(img: HeroImage) {
    if (!selectedHero) return;
    const chosen = await openDialog({
      multiple: false,
      filters: [{ name: "Image", extensions: ["png", "jpg", "jpeg", "webp", "bmp"] }],
    });
    if (typeof chosen !== "string") return;
    // Vault the art into app-data so a Downloads cleanup can't break compiles.
    const picked = await vaultFile(chosen).catch(() => chosen);
    const id = `heroimg_${selectedHero}_${img.kind}`;
    // Slots without known dimensions (name logo, ability icons) take the
    // user art's own size so nothing gets squashed to a square.
    let w = img.width;
    let h = img.height;
    if (!w || !h) {
      try {
        const dims = await new Promise<{ w: number; h: number }>((resolve, reject) => {
          const el = new Image();
          el.onload = () => resolve({ w: el.naturalWidth, h: el.naturalHeight });
          el.onerror = reject;
          el.src = convertFileSrc(picked);
        });
        w = dims.w;
        h = dims.h;
      } catch {
        w = w || 512;
        h = h || 512;
      }
    }
    setProject((prev) =>
      prev
        ? {
            ...prev,
            iconMods: [
              ...(prev.iconMods ?? []).filter((m) => m.id !== id),
              {
                id,
                name: `${selectedHeroInfo?.displayName ?? selectedHero} - ${img.kind}`,
                targetVtexc: img.target,
                sourceImage: picked,
                width: w || 512,
                height: h || 512,
                hue: 0,
                enabled: true,
              },
            ],
          }
        : prev,
    );
    push("success", "Hero image set - compile to apply");
  }

  function removeHeroImage(img: HeroImage) {
    if (!selectedHero) return;
    const id = `heroimg_${selectedHero}_${img.kind}`;
    setProject((prev) =>
      prev ? { ...prev, iconMods: (prev.iconMods ?? []).filter((m) => m.id !== id) } : prev,
    );
  }

  const heroCustomImages = useMemo(() => {
    const out: Record<string, { src: string; enabled: boolean }> = {};
    if (selectedHero) {
      const p = `heroimg_${selectedHero}_`;
      for (const m of project?.iconMods ?? []) {
        if (m.id.startsWith(p)) {
          out[m.id.slice(p.length)] = { src: m.sourceImage, enabled: m.enabled !== false };
        }
      }
    }
    return out;
  }, [project?.iconMods, selectedHero]);

  // The selected hero's swappable skin textures (model material color maps).
  // Loaded on first drill-in: each hero is several material decompiles, so
  // it's not part of the boot warm-up.
  const [heroMats, setHeroMats] = useState<HeroMaterialInfo[] | null>(null);
  const [heroMatsLoading, setHeroMatsLoading] = useState(false);
  useEffect(() => {
    setHeroMats(null);
    if (!selectedHero) return;
    const s = settingsRef.current;
    let cancelled = false;
    setHeroMatsLoading(true);
    cHeroMaterials(s.vpkHelperPath, s.deadlockPak, selectedHero)
      .then((r) => !cancelled && setHeroMats(r))
      .catch(() => !cancelled && setHeroMats([]))
      .finally(() => !cancelled && setHeroMatsLoading(false));
    return () => {
      cancelled = true;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [selectedHero]);

  /** Replace one hero material's color map (keeps any hue already set). */
  async function pickHeroTexture(mat: HeroMaterialInfo) {
    if (!selectedHero) return;
    const chosen = await openDialog({
      multiple: false,
      filters: [{ name: "Image", extensions: ["png", "jpg", "jpeg", "webp", "bmp"] }],
    });
    if (typeof chosen !== "string") return;
    const picked = await vaultFile(chosen).catch(() => chosen);
    const hero = selectedHero;
    const id = `herotex_${hero}_${mat.name}`;
    setProject((prev) => {
      if (!prev) return prev;
      const existing = (prev.heroTextures ?? []).find((t) => t.id === id);
      return {
        ...prev,
        heroTextures: [
          ...(prev.heroTextures ?? []).filter((t) => t.id !== id),
          {
            id,
            hero,
            label: `${selectedHeroInfo?.displayName ?? hero} - ${mat.name}`,
            vmat: mat.vmat,
            sourceImage: picked,
            hue: existing?.hue ?? 0,
            lastCompiledHash: existing?.lastCompiledHash ?? null,
          },
        ],
      };
    });
    push("success", "Hero texture set - compile to apply");
  }

  /** Set the hue rotation on one hero material (creates the override if the
   *  slot only has a hue so far; hue 0 with no art drops it entirely). */
  function setHeroTextureHue(mat: HeroMaterialInfo, hue: number) {
    if (!selectedHero) return;
    const hero = selectedHero;
    const id = `herotex_${hero}_${mat.name}`;
    setProject((prev) => {
      if (!prev) return prev;
      const existing = (prev.heroTextures ?? []).find((t) => t.id === id);
      const rest = (prev.heroTextures ?? []).filter((t) => t.id !== id);
      if (Math.abs(hue) < 0.01 && !existing?.sourceImage) {
        return { ...prev, heroTextures: rest };
      }
      return {
        ...prev,
        heroTextures: [
          ...rest,
          {
            id,
            hero,
            label: existing?.label ?? `${selectedHeroInfo?.displayName ?? hero} - ${mat.name}`,
            vmat: mat.vmat,
            sourceImage: existing?.sourceImage ?? null,
            hue,
            lastCompiledHash: existing?.lastCompiledHash ?? null,
          },
        ],
      };
    });
  }

  /** Set the material look (tint / glow / outline) on one hero material.
   *  null, or a look with nothing in it, clears it; an override left with no
   *  art, no hue and no look is dropped entirely. */
  function setHeroTextureLook(mat: HeroMaterialInfo, look: HeroMaterialLook | null) {
    if (!selectedHero) return;
    const hero = selectedHero;
    const id = `herotex_${hero}_${mat.name}`;
    const next = hasMaterialLook(look) ? look : null;
    setProject((prev) => {
      if (!prev) return prev;
      const existing = (prev.heroTextures ?? []).find((t) => t.id === id);
      const rest = (prev.heroTextures ?? []).filter((t) => t.id !== id);
      if (!next && !existing?.sourceImage && Math.abs(existing?.hue ?? 0) < 0.01) {
        return { ...prev, heroTextures: rest };
      }
      return {
        ...prev,
        heroTextures: [
          ...rest,
          {
            id,
            hero,
            label: existing?.label ?? `${selectedHeroInfo?.displayName ?? hero} - ${mat.name}`,
            vmat: mat.vmat,
            sourceImage: existing?.sourceImage ?? null,
            hue: existing?.hue ?? 0,
            look: next,
            lastCompiledHash: existing?.lastCompiledHash ?? null,
          },
        ],
      };
    });
  }

  function removeHeroTexture(mat: HeroMaterialInfo) {
    if (!selectedHero) return;
    const id = `herotex_${selectedHero}_${mat.name}`;
    setProject((prev) =>
      prev ? { ...prev, heroTextures: (prev.heroTextures ?? []).filter((t) => t.id !== id) } : prev,
    );
  }

  /** Master hue: set the same rotation on EVERY material of the selected hero
   *  (whole-character recolor). Custom art is kept; hue 0 drops overrides that
   *  only existed for their hue. */
  function setHeroTextureHueAll(hue: number) {
    if (!selectedHero || !heroMats) return;
    const hero = selectedHero;
    const mats = heroMats;
    setProject((prev) => {
      if (!prev) return prev;
      const all = prev.heroTextures ?? [];
      const ids = new Set(mats.map((m) => `herotex_${hero}_${m.name}`));
      // Other heroes' overrides (and any stale ids) ride along untouched.
      const rest = all.filter((t) => !ids.has(t.id));
      const next: HeroTextureOverride[] = [];
      for (const mat of mats) {
        const id = `herotex_${hero}_${mat.name}`;
        const existing = all.find((t) => t.id === id);
        if (Math.abs(hue) < 0.01 && !existing?.sourceImage) continue;
        next.push({
          id,
          hero,
          label: existing?.label ?? `${selectedHeroInfo?.displayName ?? hero} - ${mat.name}`,
          vmat: mat.vmat,
          sourceImage: existing?.sourceImage ?? null,
          hue,
          lastCompiledHash: existing?.lastCompiledHash ?? null,
        });
      }
      return { ...prev, heroTextures: [...rest, ...next] };
    });
  }

  /** name -> the selected hero's override for that material (UI lookup). */
  const heroTextureBySlot = useMemo(() => {
    const out: Record<string, HeroTextureOverride> = {};
    if (selectedHero) {
      const p = `herotex_${selectedHero}_`;
      for (const t of project?.heroTextures ?? []) {
        if (t.id.startsWith(p)) out[t.id.slice(p.length)] = t;
      }
    }
    return out;
  }, [project?.heroTextures, selectedHero]);
  // Selected shop item (Items tab) -> drill-in to its sound events.
  const [selectedItem, setSelectedItem] = useState<ItemCard | null>(null);
  const [itemSounds, setItemSounds] = useState<HeroAbilitySound[] | null>(null);
  const [itemDetailLoading, setItemDetailLoading] = useState(false);
  // The selected item's particle effects (for the "open in viewer" buttons).
  const [itemFx, setItemFx] = useState<string[] | null>(null);
  // Soundevents files already decompiled into the vanilla merge base this session.
  const ensuredFiles = useRef<Set<string>>(new Set());
  const [settingsOpen, setSettingsOpen] = useState(false);
  useEscape(() => setSettingsOpen(false), settingsOpen);
  const { settings, update: updateSettings, ready: settingsReady } = useSettings();
  const { push } = useToast();

  // ---- "Most used" vs "All" sound lists --------------------------------
  // Per-tab "All" toggle (a UI preference, kept in localStorage like the
  // voicelines select mode), the rows currently expanded into editors, the
  // tab bar's search, a pending jump from Find-a-sound, and row elements for
  // scrolling a jump into view.
  const [showAll, setShowAll] = useState<Record<string, boolean>>(() => {
    try {
      const raw = localStorage.getItem("eim.soundShowAll");
      return raw ? (JSON.parse(raw) as Record<string, boolean>) : {};
    } catch {
      return {};
    }
  });
  const setShowAllFor = (tab: string, on: boolean) =>
    setShowAll((prev) => {
      const next = { ...prev, [tab]: on };
      try {
        localStorage.setItem("eim.soundShowAll", JSON.stringify(next));
      } catch {
        /* preference only */
      }
      return next;
    });
  const [expandedRows, setExpandedRows] = useState<Set<string>>(new Set());
  const [rowQuery, setRowQuery] = useState("");
  const [soundFocus, setSoundFocus] = useState<{ group: string; key: string } | null>(null);
  const rowEls = useRef<Record<string, HTMLElement | null>>({});
  // Bumped after "Fix for new patch" so the inventory re-lists the fresh tree.
  const [inventoryTick, setInventoryTick] = useState(0);
  // Files the load() heal already tried this session (never loop on a file
  // the game doesn't ship).
  const healedFiles = useRef<Set<string>>(new Set());
  // The game's sound inventory (every array of every non-hero event), loaded
  // once a sound tab is open and the app is set up; `ensureVanillaFiles` is
  // hoisted (function declaration below).
  const soundTabOpen = SIDEBAR_ORDER.includes(activeTab) && activeTab !== "heroes" && activeTab !== ITEMS;
  const inventory = useSoundInventory({
    enabled: settingsReady && settings.firstRunDone && soundTabOpen,
    helperPath: settings.vpkHelperPath,
    pakPath: settings.deadlockPak,
    vanillaRoot: settings.vanillaRoot,
    knownSweepFiles: settings.knownSweepFiles ?? [],
    refreshTick: inventoryTick,
    ensureFiles: (files) => ensureVanillaFiles(files),
  });
  const pins = useMemo(() => effectivePins(settings.soundPins), [settings.soundPins]);
  // Every inventory entry the tabs can show, with its home tab - item sounds
  // (soundevents/mods/*) belong to the Items tab and are left out.
  const inventoryRows = useMemo(() => {
    const out: Omit<SoundRowView, "slotId" | "modded" | "pinned">[] = [];
    for (const e of inventory.events ?? []) {
      if (isItemSoundFile(e.eventsRelpath)) continue;
      out.push({
        key: slotKey(e),
        eventsRelpath: e.eventsRelpath,
        eventName: e.eventName,
        arrayKey: e.arrayKey,
        label: soundRowLabel(e.eventName, e.arrayKey),
        stockEntry: e.stockEntry,
        entryCount: e.entryCount,
      });
    }
    return out;
  }, [inventory.events]);
  const rowGroups = useMemo(() => {
    const m = new Map<string, string>();
    for (const r of inventoryRows) m.set(r.key, routeGroupFor(r.eventsRelpath, r.eventName));
    return m;
  }, [inventoryRows]);
  const slotByKey = useMemo(() => {
    const m = new Map<string, EventProject>();
    for (const e of project?.events ?? []) {
      const k = slotKey(e);
      // A curated/auto/import slot wins over a lazily materialized twin.
      if (!m.has(k) || isSoundSlot(m.get(k)!.id)) m.set(k, e);
    }
    return m;
  }, [project?.events]);

  // Profiles = named build configs (project + imported mods). The active one is
  // tracked in settings.activeProfile; this is just the list for the picker.
  const [profiles, setProfiles] = useState<string[]>([]);
  const [profileBusy, setProfileBusy] = useState(false);

  const panelEls = useRef<Record<string, HTMLElement | null>>({});
  const projectRef = useRef<Project | null>(null);
  projectRef.current = project;
  const settingsRef = useRef(settings);
  settingsRef.current = settings;
  // Refs for the global drag-drop handler (which has stable deps).
  const selectedItemRef = useRef<ItemCard | null>(null);
  selectedItemRef.current = selectedItem;
  const activeTabRef = useRef(activeTab);
  activeTabRef.current = activeTab;
  // Set by the Posters tab so OS-level image drops can land on a poster rect.
  const posterDropRef = useRef<((paths: string[], cssX: number, cssY: number) => boolean) | null>(
    null,
  );
  // Set by the UI mods tabs (Jumpscares / Death media / Ability hit / miss):
  // dropped videos, images and sounds go straight into the open tab.
  const digimodDropRef = useRef<((paths: string[]) => void) | null>(null);
  // Set by the Sound Library tab so audio dropped there is shelved, not slotted.
  const libraryDropRef = useRef<((paths: string[]) => void) | null>(null);
  // Set by Easy Compile: files dropped on that tab queue for one-off compiles.
  const easyDropRef = useRef<((paths: string[]) => void) | null>(null);
  // Expanded song-card bodies: audio dropped on an OPEN card becomes a layer
  // of that track instead of a new track in the slot.
  const songEls = useRef<Record<string, HTMLElement | null>>({});
  // A slot's "Find on GameBanana": the search the browser screen runs on
  // open. `sounds` locks it to GameBanana's dedicated sound-mod section;
  // `slotId` makes Get extract a pack's audio straight into that slot.
  const [gbSeed, setGbSeed] = useState<{
    query: string;
    sounds: boolean;
    slotId?: string;
    slotLabel?: string;
  } | null>(null);
  // Where the jump came from, so the browser's back button can return there.
  const [gbReturn, setGbReturn] = useState<string>("intro");
  // Slot-mode download turned out to change more than the chosen slot: the
  // picker modal's contents (which sounds go where, or install the whole vpk).
  const [slotPick, setSlotPick] = useState<{
    modName: string;
    slotId: string;
    slotLabel: string;
    vpks: string[];
    groups: PickGroup[];
    truncated: boolean;
  } | null>(null);

  // ---- Startup game-data preload ----------------------------------------
  // Warm every tab's data (rosters, the sound index, then each hero's detail
  // in the background) once per session so opening a category is instant.
  // A loading card covers the core steps; the hero warm-up runs quietly after.
  const [preload, setPreload] = useState<PreloadProgress | null>(null);
  const [preloadDismissed, setPreloadDismissed] = useState(false);
  const preloadedFor = useRef<string | null>(null);
  useEffect(() => {
    if (!settingsReady || !settings.firstRunDone) return;
    const helper = settings.vpkHelperPath;
    const pak = settings.deadlockPak;
    if (!helper || !pak) return;
    const key = `${helper}|${pak}`;
    if (preloadedFor.current === key) return;
    preloadedFor.current = key;
    setPreloadDismissed(false);
    // Warm only the curated categories — skip the "Everything (all sounds)"
    // catch-all so launch doesn't walk the full 79k tree.
    const prefixes = SOUND_CATEGORIES.filter((c) => c.key !== "all").map((c) => c.prefix);
    void preloadGameData(helper, pak, prefixes, setPreload);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [settingsReady, settings.firstRunDone, settings.vpkHelperPath, settings.deadlockPak]);

  // Slot-group tabs in a canonical sidebar order: Heroes (+Items) on top, the
  // curated categories next, dynamic/unknown groups after, and the utility
  // tabs at the bottom (Replace Sounds last).
  // Item-name → custom-icon lookup for the Items grid/detail overlays.
  const customItemIcons = useMemo(() => {
    const out: Record<string, { src: string; hue: number; enabled: boolean }> = {};
    for (const m of project?.iconMods ?? []) {
      if (m.id.startsWith("icon_") && !m.id.startsWith("icon_import_")) {
        out[m.id.slice(5)] = {
          src: m.sourceImage,
          hue: m.hue ?? 0,
          enabled: m.enabled !== false,
        };
      }
    }
    return out;
  }, [project?.iconMods]);

  // Jumpscares tab gate: does any installed pak ship the MoonahMasterUI engine?
  const [digimodOn, setDigimodOn] = useState(false);
  useEffect(() => {
    if (!settings.addonsDir) return;
    digimodDetected(settings.addonsDir)
      .then(setDigimodOn)
      .catch(() => {});
  }, [settings.addonsDir]);

  const tabs = useMemo(() => {
    const seen: string[] = [];
    for (const e of project?.events ?? []) {
      if (!seen.includes(e.group)) seen.push(e.group);
    }
    const out = [
      // Every sound tab always shows: each lists the rest of its files'
      // events under "All", so none is ever truly empty.
      ...SIDEBAR_ORDER,
      // Anything discovery/import routed into a group we don't know yet.
      ...seen.filter((g) => !SIDEBAR_ORDER.includes(g)),
    ];
    // Wall Art rides directly under the Sounds block: its violet master is
    // the visual sibling of the sky Sounds master.
    out.push(POSTERS);
    out.push(ANIMATED_ART);
    // Effects is experimental (VFX recolor): the toggle is authoritative.
    // Recolors in the project stop compiling while it's off (see the
    // CompileBar effectOverrides prop), so nothing ships invisibly.
    if (settings.experimentalEffects) out.push(EFFECTS);
    // The guide is read-only docs (nothing compiles from it), so it shows
    // whenever Effects does OR on its own for editor users - always.
    out.push(PARTICLE_GUIDE);
    if (settings.experimentalUiMaster) out.push(UIMASTER);
    if (settings.experimentalEasyCompile) out.push(EASY_COMPILE);
    out.push(MENU_ART);
    out.push(CURSORS);
    out.push(MODEL_SWAP);
    // Jumpscares when the MoonahMasterUI engine is in the user's mods, this
    // project already configures it, or the settings toggle opts in (build
    // your own from the blank template, no installed mod needed).
    if (
      digimodOn ||
      settings.enableJumpscares ||
      (project?.digimod &&
        (project.digimod.scares.length > 0 ||
          project.digimod.deaths.length > 0 ||
          (project.digimod.misses?.length ?? 0) > 0 ||
          (project.digimod.mergeVpks?.length ?? 0) > 0))
    )
      out.push(JUMPSCARES, DEATH_MEDIA, ABILITY_MISSES);
    // Custom Server is experimental: the toggle is authoritative (gameplay
    // edits only compile behind the separate includeGameplay option anyway).
    if (settings.experimentalServer) out.push(CUSTOM_SERVER);
    // GameBanana deliberately has NO sidebar tab (GRIMOIRE etc. already do
    // generic browsing) - it opens contextually via a slot's "Find on
    // GameBanana" split-button.
    // Mod combiner is experimental: hidden behind the toggle, but it stays
    // visible while mods are already bundled (they still compile into
    // combined/, so hiding their management UI would ship them invisibly).
    if (settings.experimentalModCombiner || settings.importedMods.length > 0)
      out.push(MOD_COMBINER);
    // Pack Builder: always visible - organizing content into modules is
    // harmless when unused and the foundation for splitting releases.
    out.push(PACK_BUILDER);
    out.push(LIBRARY, REPLACE_SOUNDS);
    // Belt-and-braces: a tab listed twice (a discovery group colliding with a
    // built-in id, or a mid-edit hot-reload) would double its sidebar row.
    return [...new Set(out)];
  }, [
    project,
    settings.experimentalEffects,
    settings.experimentalServer,
    settings.experimentalUiMaster,
    settings.experimentalEasyCompile,
    settings.experimentalModCombiner,
    settings.importedMods,
    settings.enableJumpscares,
    digimodOn,
  ]);

  // The global F8 overlay hotkey exists only while the Custom Server tab is
  // enabled - a mystery mod-menu popping over the game would scare anyone who
  // never opted into the server feature. Applied on load + on every toggle
  // (disabling also hides an open overlay).
  useEffect(() => {
    if (!settingsReady) return;
    setOverlayHotkey(settings.experimentalServer).catch(() => {});
  }, [settingsReady, settings.experimentalServer]);

  // If the active tab vanishes (e.g. turning off an experimental feature while
  // viewing it), fall back to the first tab. GameBanana is exempt: it's a
  // contextual screen (slot jump), never in the sidebar.
  useEffect(() => {
    if (!tabs.includes(activeTab) && activeTab !== GAMEBANANA) setActiveTab("intro");
  }, [tabs, activeTab]);

  // Fresh tab = fresh scroll position. (Playing audio stops via each player's
  // unmount cleanup when the old tab's content unmounts.)
  const mainRef = useRef<HTMLDivElement | null>(null);
  useEffect(() => {
    mainRef.current?.scrollTo({ top: 0 });
  }, [activeTab]);

  // Esc closes the settings modal.
  useEffect(() => {
    if (!settingsOpen) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") setSettingsOpen(false);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [settingsOpen]);

  // Sidebar nav structure: standalone tabs, with category tabs collapsed under
  // a single parent header (rendered at the position of the first member tab).
  // All sound-event tabs additionally nest under one colored ♪ "Sound" master.
  // Pack Builder inventory: every piece of pack content flattened to a stable
  // key + display info (the tab itself only moves keys between modules).
  // Keys deliberately avoid machine paths so modules survive Shared Pack sync;
  // bundled mods are keyed by vpk basename for the same reason.
  const packItems = useMemo<PackItem[]>(() => {
    if (!project) return [];
    const out: PackItem[] = [];
    for (const e of project.events)
      if (slotHasContent(e))
        out.push({
          key: `slot:${e.id}`,
          kind: "Sound slot",
          label: e.side || e.eventName,
          detail: TAB_LABELS[e.group] ?? e.group,
        });
    for (const m of project.iconMods ?? [])
      out.push({ key: `icon:${m.id}`, kind: "Image", label: m.name || m.id });
    for (const o of project.soundOverrides ?? [])
      out.push({ key: `sound:${o.id}`, kind: "Sound replace", label: o.label || o.targetRef });
    for (const o of project.effectOverrides ?? [])
      out.push({ key: `effect:${o.id}`, kind: "Effect", label: o.label || o.targetRef });
    for (const o of project.posterOverrides ?? [])
      out.push({ key: `poster:${o.id}`, kind: "Wall art", label: o.label || o.posterId });
    for (const t of project.heroTextures ?? [])
      out.push({ key: `herotex:${t.id}`, kind: "Hero skin", label: t.label || t.id });
    for (const u of project.uiOverrides ?? [])
      out.push({
        key: `ui:${u.targetRel}`,
        kind: "UI file",
        label: u.targetRel.split("/").pop() ?? u.targetRel,
      });
    for (const o of project.modTextureOverrides ?? [])
      out.push({
        key: `modtex:${o.id}`,
        kind: "Mod texture",
        label: o.label,
        detail: (o.modVpk.split(/[\\/]/).pop() ?? "").replace(/\.vpk$/i, ""),
      });
    for (const o of project.modelOverrides ?? [])
      out.push({ key: `model:${o.id}`, kind: "Hero model", label: o.label });
    const d = project.digimod;
    if (
      d &&
      (d.scares.length > 0 ||
        d.deaths.length > 0 ||
        (d.misses?.length ?? 0) > 0 ||
        (d.mergeVpks?.length ?? 0) > 0)
    )
      out.push({ key: "digimod", kind: "Jumpscares", label: "Jumpscares / Deaths mod" });
    if (
      (project.vdataOverrides?.length ?? 0) > 0 ||
      (project.globalOverrides?.length ?? 0) > 0 ||
      (project.worldOverrides?.length ?? 0) > 0
    )
      out.push({ key: "gameplay", kind: "Gameplay", label: "Gameplay config edits" });
    for (const p of settings.importedMods) {
      const base = p.split(/[\\/]/).pop() ?? p;
      // path drives the row's "contents" viewer (see inside the vpk).
      out.push({ key: bundledModKey(p), kind: "Bundled mod", label: base, path: p });
    }
    return out;
  }, [project, settings.importedMods]);

  /** Pack Builder's direct remove: strip one piece out of the pack from the
   *  one place that lists everything. Slots are structural, so their remove
   *  CLEARS the slot's songs/edits (the slot stays); bundled mods drop from
   *  this profile's list only (the vpk file and its credits/excludes stay,
   *  same as the combiner tab's remove); override entries delete outright.
   *  Jumpscares/Gameplay are aggregates managed in their own tabs. */
  function removePackItem(item: PackItem) {
    const sep = item.key.indexOf(":");
    const kind = sep < 0 ? item.key : item.key.slice(0, sep);
    const id = sep < 0 ? "" : item.key.slice(sep + 1);
    if (kind === "mod") {
      updateSettings({
        importedMods: settingsRef.current.importedMods.filter(
          (p) => bundledModKey(p) !== item.key,
        ),
      });
    }
    setProject((prev) => {
      if (!prev) return prev;
      const next = { ...prev };
      switch (kind) {
        case "slot":
          next.events = prev.events.map((e) =>
            e.id === id
              ? {
                  ...e,
                  songs: [],
                  adopted: [],
                  excludedEntries: [],
                  removedEntries: [],
                  attributeOverrides: [],
                }
              : e,
          );
          break;
        case "icon":
          next.iconMods = (prev.iconMods ?? []).filter((m) => m.id !== id);
          break;
        case "sound":
          next.soundOverrides = (prev.soundOverrides ?? []).filter((o) => o.id !== id);
          break;
        case "effect":
          next.effectOverrides = (prev.effectOverrides ?? []).filter((o) => o.id !== id);
          break;
        case "poster":
          next.posterOverrides = (prev.posterOverrides ?? []).filter((o) => o.id !== id);
          break;
        case "herotex":
          next.heroTextures = (prev.heroTextures ?? []).filter((t) => t.id !== id);
          break;
        case "ui":
          next.uiOverrides = (prev.uiOverrides ?? []).filter((u) => u.targetRel !== id);
          break;
        case "modtex":
          next.modTextureOverrides = (prev.modTextureOverrides ?? []).filter(
            (o) => o.id !== id,
          );
          break;
        case "model":
          next.modelOverrides = (prev.modelOverrides ?? []).filter((o) => o.id !== id);
          break;
        case "mod":
          break; // settings-side removal above; still clean module layouts
        default:
          return prev;
      }
      // Ghost keys must not linger in module layouts.
      if (prev.modules?.some((m) => m.items.includes(item.key)))
        next.modules = (prev.modules ?? []).map((m) =>
          m.items.includes(item.key)
            ? { ...m, items: m.items.filter((k) => k !== item.key) }
            : m,
        );
      return next;
    });
    push(
      "success",
      kind === "slot"
        ? `${item.label}: slot cleared (the slot itself stays)`
        : `Removed from the pack: ${item.label}`,
    );
  }

  // Pack Builder conflict check: two modules that ship the SAME output file
  // can't be installed together - separate addon paks both carry the file and
  // the lower slot silently wins (the jumpscare-gone-quiet bug). Warn early,
  // while organizing, and never block (the combined build is unaffected).
  // Mirrors compile reality: direct-replace slots ship at the stock sound
  // path, everything else with content merges its shared events file.
  const moduleConflicts = useMemo(() => {
    const mods = project?.modules ?? [];
    if (!project || mods.length < 2) return [];
    const claims = new Map<string, { file: string; kind: string; modules: string[] }>();
    const claim = (key: string, file: string, kind: string, modName: string) => {
      const c = claims.get(key);
      if (c) {
        if (!c.modules.includes(modName)) c.modules.push(modName);
      } else {
        claims.set(key, { file, kind, modules: [modName] });
      }
    };
    for (const mod of mods) {
      const parts = modulePartsFor(project, settings, mod);
      const explicitRefs = new Set(parts.soundOverrides.map((o) => o.targetRef));
      for (const ev of parts.events) {
        // Mirror buildCompileConfig: soundstack-driven slots always replace
        // their stock file directly and never touch the events file.
        if (ev.directOnly) {
          if (ev.stockEntry && ev.songs.length > 0)
            claim(`snd:${ev.stockEntry}`, ev.stockEntry, "replaced sound", mod.name);
          continue;
        }
        const direct = directReplaceTarget(ev, explicitRefs, pools);
        if (direct) {
          claim(`snd:${direct}`, direct, "replaced sound", mod.name);
          if (directDurationBump(ev, pools) !== null)
            claim(`evts:${ev.eventsRelpath}`, ev.eventsRelpath, "shared sound-events file", mod.name);
        } else if (slotNeedsEventsMerge(ev))
          claim(`evts:${ev.eventsRelpath}`, ev.eventsRelpath, "shared sound-events file", mod.name);
      }
      for (const o of parts.soundOverrides)
        claim(`snd:${o.targetRef}`, o.targetRef, "replaced sound", mod.name);
      for (const m of parts.iconMods)
        if (m.enabled !== false) claim(`img:${m.targetVtexc}`, m.targetVtexc, "image", mod.name);
      for (const o of parts.modTextureOverrides)
        claim(`img:${o.internalPath}`, o.internalPath, "image", mod.name);
      for (const o of parts.modelOverrides)
        if (o.enabled !== false)
          claim(`mdl:${o.targetPath}`, o.targetPath, "hero model", mod.name);
      for (const e of parts.effectOverrides)
        claim(`fx:${e.targetRef}`, e.targetRef, "effect", mod.name);
      for (const po of parts.posterOverrides)
        claim(`sheet:${po.sheetId}`, po.sheetId, "shared wall-art sheet", mod.name);
      for (const t of parts.heroTextures)
        claim(`mat:${t.vmat}`, t.vmat, "hero material", mod.name);
      for (const u of parts.uiOverrides) {
        claim(`ui:${u.targetRel}`, u.targetRel, "UI file", mod.name);
        // UI Master edits of the HUD hook file collide with the jumpscare engine.
        if (u.targetRel.includes("base_hud"))
          claim("hud:base_hud", "panorama HUD (base_hud)", "HUD hook", mod.name);
      }
      if (parts.digimod)
        claim("hud:base_hud", "panorama HUD (base_hud)", "HUD hook", mod.name);
    }
    return [...claims.values()].filter((c) => c.modules.length > 1);
  }, [project, settings, pools]);

  const navItems = useMemo(() => {
    type Child = { type: "tab"; key: string } | { type: "category"; label: string; tabs: string[] };
    type Master = { type: "master"; label: string; tint: "sky" | "violet" | "red"; items: Child[] };
    const items: (Child | Master)[] = [];
    const usedCats = new Set<string>();
    let soundMaster: Master | null = null;
    let wallMaster: Master | null = null;
    let uiModsMaster: Master | null = null;
    const pushSound = (child: Child) => {
      if (!soundMaster) {
        soundMaster = { type: "master", label: SOUND_MASTER, tint: "sky", items: [] };
        items.push(soundMaster);
      }
      soundMaster.items.push(child);
    };
    const pushWall = (child: Child) => {
      if (!wallMaster) {
        wallMaster = { type: "master", label: WALL_MASTER, tint: "violet", items: [] };
        items.push(wallMaster);
      }
      wallMaster.items.push(child);
    };
    const pushUiMods = (child: Child) => {
      if (!uiModsMaster) {
        uiModsMaster = { type: "master", label: UI_MODS_MASTER, tint: "red", items: [] };
        items.push(uiModsMaster);
      }
      uiModsMaster.items.push(child);
    };
    for (const g of tabs) {
      const cat = TAB_CATEGORIES.find((c) => c.tabs.includes(g));
      if (cat) {
        if (usedCats.has(cat.label)) continue;
        usedCats.add(cat.label);
        const entry: Child = {
          type: "category",
          label: cat.label,
          tabs: cat.tabs.filter((t) => tabs.includes(t)),
        };
        if (SOUND_MASTER_CATEGORIES.includes(cat.label)) pushSound(entry);
        else items.push(entry);
      } else if (SOUND_MASTER_TABS.includes(g)) {
        pushSound({ type: "tab", key: g });
      } else if (WALL_MASTER_TABS.includes(g)) {
        pushWall({ type: "tab", key: g });
      } else if (UI_MODS_TABS.includes(g)) {
        pushUiMods({ type: "tab", key: g });
      } else {
        items.push({ type: "tab", key: g });
      }
    }
    return items;
  }, [tabs]);

  // Which parent categories are collapsed (default: all expanded).
  const [collapsedCats, setCollapsedCats] = useState<Set<string>>(new Set());

  // Sidebar width: user-adjustable via the drag handle (persists locally).
  const [sidebarW, setSidebarW] = useState<number>(() => {
    const saved = Number(localStorage.getItem("eim:sidebarW"));
    return Number.isFinite(saved) && saved >= 176 && saved <= 420 ? saved : 208;
  });

  const hydrated = useRef(false);

  // Bootstrap profiles once settings (which hold the active-profile name) load.
  // Ensures the built-in Vanilla profile exists, migrates the legacy single
  // project.json (+ old settings.importedMods) into "Superpack" on first run,
  // then loads the active profile into the editor.
  useEffect(() => {
    if (!settingsReady || hydrated.current) return;
    hydrated.current = true;
    (async () => {
      try {
        const def = await newProject();
        let list = await listProfiles();

        if (!list.includes(VANILLA_NAME)) {
          await saveProfile(VANILLA_NAME, { project: def, importedMods: [] });
          list = await listProfiles();
        }

        let active = settings.activeProfile;
        const userProfiles = list.filter((n) => n !== VANILLA_NAME);
        if (userProfiles.length === 0) {
          const legacy = await loadState().catch(() => null);
          // Existing content migrates into "Superpack"; a brand-new install gets
          // a plain "Default".
          const firstName = legacy ? "Superpack" : "Default";
          await saveProfile(firstName, {
            project: legacy ?? def,
            importedMods: settings.importedMods ?? [],
            // The migrated profile is the one that owns the currently pinned
            // game slot - adopt the global values as its compile prefs.
            compilePrefs: compilePrefsOf(settings),
          });
          active = firstName;
          list = await listProfiles();
        }

        if (!active || !list.includes(active)) {
          active = list.find((n) => n !== VANILLA_NAME) ?? list[0];
        }

        const blob = await loadProfile(active);
        const pins = effectivePins(settingsRef.current.soundPins);
        const proj = reconcileProject(blob?.project ?? def, def, pins);
        setProfiles(list);
        setProject(proj);
        updateSettings({
          activeProfile: active,
          importedMods: blob?.importedMods ?? settings.importedMods ?? [],
          // A profile saved before compile prefs existed keeps the current
          // global values here (at boot they're this profile's own - it was
          // the last one used); the next autosave stamps them in.
          ...(blob?.compilePrefs ?? {}),
        });
        void load(proj);
        void healProjectSources(proj);
      } catch (e) {
        hydrated.current = false;
        push("error", String(e));
      }
    })();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [settingsReady]);

  // Fresh-install path bootstrap: released builds start with EMPTY paths (no
  // phantom dev-machine defaults). Heal installs that already SAVED those
  // phantom defaults (clear any that don't exist on this machine), fill
  // outputDir/vanillaRoot from app-data, and auto-detect the game/tool paths
  // right away on first run (and after a heal) so the wizard opens showing
  // real results instead of waiting for a click.
  useEffect(() => {
    if (!settingsReady) return;
    (async () => {
      const s = settingsRef.current;
      const OLD_DEFAULTS: [keyof Settings & string, string][] = [
        ["csdkRoot", "C:/Users/ethob/Desktop/DeadlockModding/Reduced_CSDK_12"],
        [
          "vpkHelperPath",
          "C:/Users/ethob/Desktop/DeadlockModding/EasyIntroModder/tools/vpk-helper/dist/vpk-helper.exe",
        ],
        [
          "deadlockPak",
          "D:/SteamLibrary/steamapps/common/Deadlock/game/citadel/pak01_dir.vpk",
        ],
        ["vanillaRoot", "C:/Users/ethob/Desktop/DeadlockModding/EasyIntroModder/ModFiles"],
        ["outputDir", "C:/Users/ethob/Desktop/DeadlockModding/EasyIntroModder/output"],
        ["addonsDir", "D:/SteamLibrary/steamapps/common/Deadlock/game/citadel/addons"],
      ];
      const cleared = new Set<string>();
      const stored = OLD_DEFAULTS.filter(([k, v]) => s[k] === v);
      if (stored.length) {
        try {
          const there = await checkPaths(stored.map(([, v]) => v));
          const patch: Record<string, string> = {};
          stored.forEach(([k], i) => {
            if (there[i] === false) {
              patch[k] = "";
              cleared.add(k);
            }
          });
          if (cleared.size) updateSettings(patch as Partial<Settings>);
        } catch {
          /* browser preview: no backend */
        }
      }
      if (!s.outputDir || !s.vanillaRoot || cleared.has("outputDir") || cleared.has("vanillaRoot")) {
        try {
          const base = (await appDataDir()).replace(/[\\/]+$/, "").replace(/\\/g, "/");
          updateSettings({
            ...(s.outputDir && !cleared.has("outputDir") ? {} : { outputDir: `${base}/output` }),
            ...(s.vanillaRoot && !cleared.has("vanillaRoot")
              ? {}
              : { vanillaRoot: `${base}/vanilla` }),
          });
        } catch {
          /* browser preview: no Tauri path API */
        }
      }
      if (!s.firstRunDone || cleared.size > 0) {
        await autodetect(true);
      } else {
        // Every-boot self-heal: fill any EMPTY paths (e.g. ffmpeg after the
        // tools bundle was downloaded but never wired up) without touching
        // paths the user set deliberately.
        await autodetect(true, true);
      }
      // The compile tools and ffmpeg are REQUIRED - the app can't build or
      // even read audio without them. Whenever they're missing (wizard was
      // skipped, download failed once, settings reset), install them
      // automatically on boot. First-run is excluded only because the wizard
      // itself runs the same download as part of its one-click setup.
      if (s.firstRunDone) {
        try {
          const det = await autodetectPaths();
          const cur = settingsRef.current;
          const compilerOk =
            !!det.csdkRoot ||
            (!!cur.csdkRoot &&
              (
                await checkPaths([`${cur.csdkRoot}/game/bin_tools/win64/resourcecompiler.exe`])
              )[0] === true);
          if (!compilerOk) {
            // Full bundle: compiler + ffmpeg in one go.
            push("info", "Setting up the required compile tools (~430 MB)… the app can't build mods without them");
            await downloadToolsBundle();
          } else if (!cur.ffmpegPath && !det.ffmpeg) {
            // Compiler is fine, only ffmpeg is missing - small bundle.
            push("info", "Setting up audio tools: downloading ffmpeg (~110 MB)…");
            const p = await downloadFfmpeg(FFMPEG_BUNDLE_URL);
            updateSettings({ ffmpegPath: p });
            push("success", "ffmpeg installed - audio is ready");
          }
        } catch (e) {
          push("error", `Couldn't set up the tools automatically: ${e}`);
        }
      }
    })();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [settingsReady]);

  // Debounced autosave of the active profile (project + imported mods +
  // compile prefs) on change.
  useEffect(() => {
    if (!project || !hydrated.current || !settings.activeProfile) return;
    const name = settings.activeProfile;
    const blob: ProfileBlob = {
      project,
      importedMods: settings.importedMods,
      compilePrefs: {
        installSlot: settings.installSlot,
        lastInstall: settings.lastInstall,
        installAfterCompile: settings.installAfterCompile,
        outputMode: settings.outputMode,
        vpkName: settings.vpkName,
      },
    };
    const id = setTimeout(() => void saveProfile(name, blob), 600);
    return () => clearTimeout(id);
  }, [
    project,
    settings.importedMods,
    settings.activeProfile,
    // The mirrored compile prefs - an install's slot memory must reach the
    // profile file, or the memory dies on the next switch.
    settings.installSlot,
    settings.lastInstall,
    settings.installAfterCompile,
    settings.outputMode,
    settings.vpkName,
  ]);

  // One-time migration: UI-tab edits used to always compile; the new
  // includeUiSounds gate defaults OFF. If this project already carries UI
  // content, enable the gate once so existing mods keep building unchanged.
  useEffect(() => {
    if (!project || !hydrated.current || settings.uiSoundsMigrated) return;
    const hasUi = project.events.some((e) => e.group === "ui" && slotHasContent(e));
    updateSettings({ uiSoundsMigrated: true, ...(hasUi ? { includeUiSounds: true } : {}) });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [project, settings.uiSoundsMigrated]);

  // One-click compile-tools install: download the prebuilt bundle (trimmed
  // CSDK compiler + static ffmpeg) into app-data and point settings at it.
  async function downloadToolsBundle() {
    try {
      push("info", "Downloading compile tools (~430 MB)… this can take a few minutes");
      const res = await downloadTools(TOOLS_BUNDLE_URL);
      updateSettings({
        csdkRoot: res.csdkRoot,
        ...(res.ffmpegPath ? { ffmpegPath: res.ffmpegPath } : {}),
      });
      push("success", "Compile tools installed - you're ready to build");
    } catch (e) {
      push("error", `Tools download failed: ${e}`);
    }
  }

  // Persist the active profile immediately (autosave is debounced).
  async function flushActiveProfile() {
    const name = settingsRef.current.activeProfile;
    if (name && projectRef.current) {
      await saveProfile(name, {
        project: projectRef.current,
        importedMods: settingsRef.current.importedMods,
        compilePrefs: compilePrefsOf(settingsRef.current),
      });
    }
  }

  // Repair song/layer sources that point at a decoded-audio cache file that
  // no longer exists (the pre-durable cache lived in %TEMP% and Windows
  // cleanup deletes it): relink to the durable copy, or re-decode from a
  // cached pack / the game pak when the track still knows its ref. Runs on
  // every profile load; healed paths persist via the normal autosave.
  async function healProjectSources(proj: Project) {
    const stale = /[\\/]stock_[0-9a-f]{16}\.[a-z0-9]+$/i;
    const items: HealItem[] = [];
    for (const e of proj.events) {
      for (const song of e.songs) {
        if (stale.test(song.sourceMp3)) {
          items.push({ path: song.sourceMp3, importedRef: song.importedRef ?? undefined });
        }
        for (const l of song.layers ?? []) {
          if (stale.test(l.sourceAudio)) {
            // "+ Original" layers are decodes of the slot's stock entry.
            items.push({ path: l.sourceAudio, importedRef: e.stockEntry || undefined });
          }
        }
      }
    }
    if (items.length === 0) return;
    const s = settingsRef.current;
    try {
      const fixes = await healMissingSources(s.vpkHelperPath, s.deadlockPak, items);
      if (fixes.length === 0) return;
      const map = new Map(fixes.map((f) => [f.path, f.healed]));
      setProject((prev) =>
        prev
          ? {
              ...prev,
              events: prev.events.map((e) => ({
                ...e,
                songs: e.songs.map((song) => {
                  const src = map.get(song.sourceMp3);
                  const touchedLayer = song.layers?.some((l) => map.has(l.sourceAudio));
                  if (!src && !touchedLayer) return song;
                  return {
                    ...song,
                    ...(src ? { sourceMp3: src } : {}),
                    ...(touchedLayer
                      ? {
                          layers: song.layers?.map((l) =>
                            map.has(l.sourceAudio) ? { ...l, sourceAudio: map.get(l.sourceAudio)! } : l,
                          ),
                        }
                      : {}),
                  };
                }),
              })),
            }
          : prev,
      );
      push("success", `Repaired ${map.size} track source(s) - decoded audio relinked`);
    } catch {
      /* best effort - the per-track error message still explains the fix */
    }
  }

  // Load a profile blob into the editor (resets transient hero UI), and point
  // settings at it. The autosave effect persists from here on.
  function applyProfile(name: string, blob: ProfileBlob | null, def: Project) {
    const proj = reconcileProject(
      blob?.project ?? def,
      def,
      effectivePins(settingsRef.current.soundPins),
    );
    setSelectedHero(null);
    setSelectedHeroInfo(null);
    setHeroAbilities(null);
    setSelectedAbility(null);
    setProject(proj);
    updateSettings({
      activeProfile: name,
      importedMods: blob?.importedMods ?? [],
      // Restore this profile's compile prefs. A profile that never recorded
      // any (pre-feature saves) gets its slot reset to auto: the global slot
      // belongs to the profile being left, and installing over it would
      // replace that profile's mod in the game.
      installSlot: null,
      lastInstall: null,
      ...(blob?.compilePrefs ?? {}),
    });
    void load(proj);
    void healProjectSources(proj);
  }

  async function switchProfile(name: string) {
    if (name === settingsRef.current.activeProfile) return;
    setProfileBusy(true);
    try {
      await flushActiveProfile();
      const def = await newProject();
      const blob = await loadProfile(name);
      applyProfile(name, blob, def);
      push("success", `Switched to "${name}"`);
    } catch (e) {
      push("error", `Couldn't switch profile: ${e}`);
    } finally {
      setProfileBusy(false);
    }
  }

  async function createProfile(rawName: string) {
    const name = cleanProfileName(rawName);
    setProfileBusy(true);
    try {
      await flushActiveProfile();
      const def = await newProject();
      const blob: ProfileBlob = {
        project: def,
        importedMods: [],
        // Fresh profile, fresh slot: auto picks the next free one on its
        // first install and keeps replacing that install from then on.
        compilePrefs: { ...compilePrefsOf(settingsRef.current), installSlot: null, lastInstall: null },
      };
      await saveProfile(name, blob);
      setProfiles(await listProfiles());
      applyProfile(name, blob, def);
      push("success", `Created "${name}"`);
    } catch (e) {
      push("error", `Couldn't create profile: ${e}`);
    } finally {
      setProfileBusy(false);
    }
  }

  async function duplicateProfile(rawName: string) {
    const name = cleanProfileName(rawName);
    setProfileBusy(true);
    try {
      await flushActiveProfile();
      const def = await newProject();
      const blob: ProfileBlob = {
        project: projectRef.current ?? def,
        importedMods: settingsRef.current.importedMods,
        // The copy keeps every pref EXCEPT the pinned slot - two profiles
        // sharing a slot would overwrite each other's install.
        compilePrefs: { ...compilePrefsOf(settingsRef.current), installSlot: null, lastInstall: null },
      };
      await saveProfile(name, blob);
      setProfiles(await listProfiles());
      applyProfile(name, blob, def);
      push("success", `Duplicated to "${name}"`);
    } catch (e) {
      push("error", `Couldn't duplicate profile: ${e}`);
    } finally {
      setProfileBusy(false);
    }
  }

  // ---- Shared Pack: sync the active profile with a friend through a shared
  // folder (typically a GitHub repo clone; git or a synced drive does the
  // transport, the exporter makes the profile portable).

  async function savePackTo(dir: string) {
    if (!projectRef.current) return;
    setProfileBusy(true);
    try {
      await flushActiveProfile();
      const s = settingsRef.current;
      const name = s.activeProfile || "Shared Pack";
      const rep = await exportSharedPack(dir, name, {
        project: projectRef.current,
        importedMods: s.importedMods,
        compilePrefs: compilePrefsOf(s),
        modExcludes: s.importedMods
          .map((p) => ({ path: p, excludes: s.importedModExcludes[p] ?? [] }))
          .filter((e) => e.excludes.length > 0),
        modCredits: s.importedMods
          .filter((p) => s.importedModCredits[p])
          .map((p) => ({ path: p, credit: s.importedModCredits[p] })),
      });
      const mb = rep.copiedBytes / (1024 * 1024);
      const copied =
        rep.copiedBytes > 0
          ? `, ${mb < 1 ? "under 1" : Math.round(mb)} MB copied`
          : ", already up to date";
      push("success", `Saved "${name}" to the pack folder: ${rep.packed} file(s)${copied} - commit and push to share it`);
      for (const w of rep.warnings.slice(0, 3)) push("error", w);
      if (rep.warnings.length > 3)
        push("error", `...and ${rep.warnings.length - 3} more file(s) were missing`);
    } catch (e) {
      push("error", `Couldn't save to the pack folder: ${e}`);
    } finally {
      setProfileBusy(false);
    }
  }

  async function loadPackFrom(dir: string) {
    setProfileBusy(true);
    try {
      await flushActiveProfile();
      const res = await importSharedPack(dir);
      const def = await newProject();
      const { modExcludes, modCredits, ...rest } = res.data;
      // Path-keyed import prefs ride the pack as arrays; fold them back into
      // the settings maps under the rewritten (local) paths.
      if (modExcludes?.length || modCredits?.length) {
        updateSettings({
          importedModExcludes: {
            ...settingsRef.current.importedModExcludes,
            ...Object.fromEntries((modExcludes ?? []).map((e) => [e.path, e.excludes])),
          },
          importedModCredits: {
            ...settingsRef.current.importedModCredits,
            ...Object.fromEntries((modCredits ?? []).map((e) => [e.path, e.credit])),
          },
        });
      }
      const blob: ProfileBlob = {
        project: rest.project,
        importedMods: rest.importedMods ?? [],
        // The author's pinned install slot is their machine's, not this one's.
        compilePrefs: { ...(rest.compilePrefs ?? compilePrefsOf(settingsRef.current)), installSlot: null, lastInstall: null },
      };
      await saveProfile(res.name, blob);
      setProfiles(await listProfiles());
      applyProfile(res.name, blob, def);
      push("success", `Loaded "${res.name}" from the pack folder`);
      for (const w of res.warnings.slice(0, 3)) push("error", w);
      if (res.warnings.length > 3)
        push("error", `...and ${res.warnings.length - 3} more file(s) were missing - pull the repo fully, then load again`);
    } catch (e) {
      push("error", `Couldn't load from the pack folder: ${e}`);
    } finally {
      setProfileBusy(false);
    }
  }

  // ---- Pack Builder phase 2: compile one module into its own standalone
  // vpk under `<baseDir>/<module name>/`. Same pipeline as a normal compile,
  // but only the module's content, exportOnly (no build stamps, no install),
  // and credits scoped to the module's own bundled vpks.
  async function exportModule(
    mod: PackModule,
    baseDir: string,
    packRelease: boolean,
  ): Promise<{
    ok: boolean;
    outputPath: string | null;
    failed: number;
    error?: string;
    zipPath?: string | null;
    description?: string;
  }> {
    const p = projectRef.current;
    const s = settingsRef.current;
    if (!p) return { ok: false, outputPath: null, failed: 0, error: "no project loaded" };
    try {
      const parts = modulePartsFor(p, s, mod);
      // Gameplay gating mirrors the CompileBar exactly: the includeGameplay
      // master switch plus per-key / per-category exclusions.
      let gameplay = [] as NonNullable<Project["vdataOverrides"]>;
      let globals = [] as NonNullable<Project["globalOverrides"]>;
      let world = [] as NonNullable<Project["worldOverrides"]>;
      if (parts.hasGameplay && s.includeGameplay) {
        const ex = new Set(s.excludedConfigKeys);
        let itemNames = new Set<string>();
        if (ex.has("__cat:heroes") || ex.has("__cat:items")) {
          try {
            itemNames = new Set((await cItemRoster(s.vpkHelperPath, s.deadlockPak)).map((i) => i.name));
          } catch {
            /* roster unavailable: keep everything, like the CompileBar */
          }
        }
        gameplay = (p.vdataOverrides ?? []).filter((o) => {
          if (ex.has(o.abilityKey)) return false;
          const isItem = itemNames.has(o.abilityKey);
          if (isItem && ex.has("__cat:items")) return false;
          if (!isItem && ex.has("__cat:heroes")) return false;
          return true;
        });
        globals = !ex.has("__cat:global") ? (p.globalOverrides ?? []) : [];
        world = (p.worldOverrides ?? []).filter((o) => {
          if (ex.has(`${o.file}::${o.entity}`)) return false;
          const cat = worldOverrideCategory(o.file, o.entity);
          return cat === "other" || !ex.has(`__cat:${cat}`);
        });
      }
      const dirName =
        // eslint-disable-next-line no-control-regex
        mod.name.replace(/[<>:"/\\|?*\x00-\x1f]/g, " ").trim() || "module";
      const s2: Settings = {
        ...s,
        outputDir: `${baseDir}/${dirName}`,
        outputMode: "vpk",
        vpkName: "pak01_dir.vpk",
        importedMods: parts.importedMods,
        installAfterCompile: false,
      };
      const config = {
        ...buildCompileConfig(
          s2,
          parts.events,
          false,
          parts.iconMods,
          parts.soundOverrides,
          parts.effectOverrides,
          gameplay,
          globals,
          world,
          parts.posterOverrides,
          parts.digimod,
          parts.uiOverrides,
          pools,
          parts.heroTextures,
          parts.modTextureOverrides,
          parts.modelOverrides,
        ),
        exportOnly: true,
      };
      const r = await compileProject(config);
      const failed = r.steps.filter((st) => !st.ok && !st.name.startsWith("⚠")).length;
      // Release helper: only a CLEAN build gets zipped - a partial vpk must
      // not end up upload-ready by accident.
      let zipPath: string | null = null;
      let description: string | undefined;
      if (packRelease && r.ok && r.outputPath) {
        description = buildModuleReleaseText(mod.name, parts, s);
        try {
          const pkg = await packageModuleRelease(
            r.outputPath,
            `${baseDir}/${dirName}`,
            dirName,
            description,
          );
          zipPath = pkg.zipPath;
        } catch (e) {
          return {
            ok: false,
            outputPath: r.outputPath,
            failed,
            error: `built fine, but release packaging failed: ${e}`,
            description,
          };
        }
      }
      return { ok: r.ok, outputPath: r.outputPath ?? null, failed, zipPath, description };
    } catch (e) {
      return { ok: false, outputPath: null, failed: 0, error: String(e) };
    }
  }

  async function renameActiveProfile(rawName: string) {
    const from = settingsRef.current.activeProfile;
    const to = cleanProfileName(rawName);
    if (!from || from === VANILLA_NAME || to === from) return;
    setProfileBusy(true);
    try {
      await flushActiveProfile();
      await renameProfile(from, to);
      setProfiles(await listProfiles());
      updateSettings({ activeProfile: to });
      push("success", `Renamed to "${to}"`);
    } catch (e) {
      push("error", `Couldn't rename profile: ${e}`);
    } finally {
      setProfileBusy(false);
    }
  }

  async function deleteActiveProfile() {
    const name = settingsRef.current.activeProfile;
    if (!name || name === VANILLA_NAME) return;
    setProfileBusy(true);
    try {
      await deleteProfile(name);
      const list = await listProfiles();
      setProfiles(list);
      const next = list.find((n) => n !== VANILLA_NAME) ?? VANILLA_NAME;
      const def = await newProject();
      const blob = await loadProfile(next);
      applyProfile(next, blob, def);
      push("info", `Deleted "${name}"`);
    } catch (e) {
      push("error", `Couldn't delete profile: ${e}`);
    } finally {
      setProfileBusy(false);
    }
  }

  function pickSide(x: number, y: number): { side: string | null; how: string } {
    const dpr = window.devicePixelRatio || 1;
    const panels = Object.entries(panelEls.current).filter(([, el]) => !!el) as [
      string,
      HTMLElement,
    ][];
    if (panels.length === 0) return { side: null, how: "no-panels" };
    const candidates: [number, number, string][] = [
      [x, y, "raw"],
      [x / dpr, y / dpr, "dpr"],
    ];
    for (const [cx, cy, tag] of candidates) {
      for (const [id, el] of panels) {
        const r = el.getBoundingClientRect();
        if (cx >= r.left && cx <= r.right && cy >= r.top && cy <= r.bottom) {
          return { side: id, how: `hit:${tag}` };
        }
      }
    }
    let best = panels[0][0];
    let bestD = Infinity;
    for (const [id, el] of panels) {
      const r = el.getBoundingClientRect();
      const dx = x / dpr - (r.left + r.right) / 2;
      const dy = y / dpr - (r.top + r.bottom) / 2;
      const d = dx * dx + dy * dy;
      if (d < bestD) {
        bestD = d;
        best = id;
      }
    }
    return { side: best, how: "closest" };
  }

  useEffect(() => {
    // Browser preview (no Tauri runtime): getCurrentWebview() throws and
    // would unmount the whole app. Skipping native drag-drop lets the UI
    // render at localhost:1420 in a plain browser for visual debugging —
    // backend calls just no-op there.
    if (!("__TAURI_INTERNALS__" in window)) return;
    const unlistenP = getCurrentWebview().onDragDropEvent((event) => {
      const p = event.payload;
      if (p.type === "enter" || p.type === "over") {
        const { side } = pickSide(p.position.x, p.position.y);
        setDropTarget(side);
        setFileDragging(true);
      } else if (p.type === "leave") {
        setDropTarget(null);
        setFileDragging(false);
      } else if (p.type === "drop") {
        const { side } = pickSide(p.position.x, p.position.y);
        setDropTarget(null);
        setFileDragging(false);
        // Easy Compile tab: ANY dropped file queues for a one-off compile.
        if (activeTabRef.current === EASY_COMPILE && easyDropRef.current && p.paths.length > 0) {
          easyDropRef.current(p.paths);
          return;
        }
        // UI mods tabs: videos / images / sounds all belong to the open tab.
        if (
          UI_MODS_TABS.includes(activeTabRef.current) &&
          digimodDropRef.current &&
          p.paths.length > 0
        ) {
          digimodDropRef.current(p.paths);
          return;
        }

        const vpks = p.paths.filter((pp) => /\.vpk$/i.test(pp) || ARCHIVE_EXT.test(pp));
        const audio = p.paths.filter((pp) => AUDIO_EXT.test(pp));
        const images = p.paths.filter((pp) => IMAGE_EXT.test(pp));

        // Dropped image → poster rect under the cursor (Posters tab) or the
        // open item's icon (Items tab).
        if (images.length > 0) {
          const dpr = window.devicePixelRatio || 1;
          if (
            activeTabRef.current === POSTERS &&
            posterDropRef.current?.(images, p.position.x / dpr, p.position.y / dpr)
          ) {
            // handled by the Posters tab
          } else if (activeTabRef.current === POSTERS) {
            push("info", "Drop the image onto a poster region on the sheet");
          } else if (activeTabRef.current === ITEMS && selectedItemRef.current) {
            void setItemIcon(selectedItemRef.current, images[0]);
          } else {
            push("info", "Open an item in the Items tab, then drop a PNG/JPG to set its icon");
          }
        }

        // Dropped mod .vpk(s) or archives → open the import review. Several
        // at once queue up and review one at a time (same flow as the
        // multi-select picker); archives unpack in queuePackImports.
        if (vpks.length > 0) {
          setActiveTab(MOD_COMBINER);
          queuePackImports(vpks);
        }

        // Dropped audio → the library shelf when that tab is open, an OPEN
        // song card under the cursor (added as layers of that track), else
        // the slot under the cursor (new tracks).
        if (audio.length > 0) {
          const dpr = window.devicePixelRatio || 1;
          const hitSong = (() => {
            for (const [cx, cy] of [
              [p.position.x, p.position.y],
              [p.position.x / dpr, p.position.y / dpr],
            ]) {
              for (const [id, el] of Object.entries(songEls.current)) {
                if (!el || !el.isConnected) continue;
                const r = el.getBoundingClientRect();
                if (cx >= r.left && cx <= r.right && cy >= r.top && cy <= r.bottom) {
                  return id;
                }
              }
            }
            return null;
          })();
          if (activeTabRef.current === LIBRARY && libraryDropRef.current) {
            libraryDropRef.current(audio);
          } else if (hitSong) {
            addLayersToSong(hitSong, audio);
          } else if (side) {
            for (const path of audio) void addSong(side, path);
          } else {
            push("error", "Drop the .mp3 onto a track slot");
          }
        }

        if (vpks.length === 0 && audio.length === 0 && images.length === 0) {
          push("error", "Drop an .mp3 (onto a slot), an image (onto an item), or a mod .vpk / .zip / .rar / .7z");
        }
      }
    });
    return () => {
      void unlistenP.then((f) => f());
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  async function load(proj?: Project) {
    const p = proj ?? projectRef.current;
    if (!p) return;
    try {
      const root = settingsRef.current.vanillaRoot.replace(/[/\\]+$/, "");
      const slots = p.events.map((e) => ({
        eventsPath: `${root}/${e.eventsRelpath}`,
        eventName: e.eventName,
        arrayKey: e.arrayKey,
      }));
      const views = await readEventPools(slots);
      const map: Record<string, EventView> = {};
      p.events.forEach((e, i) => {
        const v = views[i];
        if (v) map[e.id] = v;
      });
      setPools(map);
      // Pinned / sound-list slots can point at a file the vanilla tree doesn't
      // hold yet (a tree from before the full-pak sweep only has the main
      // files): decompile those once and pool just them.
      const unpooled = p.events.filter((e, i) => isSoundSlot(e.id) && !views[i]);
      const needFiles = Array.from(new Set(unpooled.map((e) => e.eventsRelpath))).filter(
        (f) => !healedFiles.current.has(f),
      );
      if (needFiles.length) {
        needFiles.forEach((f) => healedFiles.current.add(f));
        void ensureVanillaFiles(needFiles).then(() => poolSlots(unpooled));
      }
      // Flag pool/stock refs the pak doesn't actually ship (placeholder/legacy
      // refs) so their rows show "no sound" instead of a beeping preview.
      void (async () => {
        const s = settingsRef.current;
        if (!s.vpkHelperPath || !s.deadlockPak) return;
        try {
          const refs = new Set<string>();
          for (const e of p.events) if (e.stockEntry) refs.add(e.stockEntry);
          for (const v of Object.values(map)) for (const r of v.entries) refs.add(r);
          if (refs.size === 0) return;
          const missing = await checkSoundRefs(s.vpkHelperPath, s.deadlockPak, [...refs]);
          setMissingSoundRefs(new Set(missing));
        } catch {
          /* best effort — previews just stay enabled */
        }
      })();
      // Sync dynamic hero ability slots' stock to the live first entry, so the
      // existing game sound shows as the stock row. Re-synced each load (not just
      // when empty) so a stale pinned ref from an earlier session self-heals
      // instead of previewing the wrong sound.
      setProject((prev) => {
        if (!prev) return prev;
        let changed = false;
        const events = prev.events.map((e) => {
          let ev = e;
          if (isDynamicSlot(ev.id)) {
            const first = map[ev.id]?.entries?.[0];
            if (first && first !== ev.stockEntry) {
              changed = true;
              ev = { ...ev, stockEntry: first };
            }
          }
          // Adopted refs that are already in the vanilla base file are vanilla
          // sounds a pack happened to bundle (or stock-named replacements) —
          // not the mod's own tracks. Drop the bogus adoption; the pool rows
          // show those entries already.
          const pool = map[ev.id]?.entries;
          if (pool && ev.adopted.length > 0) {
            const inPool = new Set(pool);
            const kept = ev.adopted.filter((a) => !inPool.has(a.reference));
            if (kept.length !== ev.adopted.length) {
              changed = true;
              ev = { ...ev, adopted: kept };
            }
          }
          return ev;
        });
        return changed ? { ...prev, events } : prev;
      });
    } catch (e) {
      push("error", `Couldn't read events file: ${e}`);
    }
  }

  function toggleSongExpanded(id: string) {
    setExpandedSongs((m) => ({ ...m, [id]: !m[id] }));
  }

  function uniqueSoundName(base: string, proj: Project, exceptId?: string): string {
    const taken = new Set(
      proj.events.flatMap((e) =>
        e.songs.filter((s) => s.id !== exceptId).map((s) => s.soundName),
      ),
    );
    if (!taken.has(base)) return base;
    let i = 2;
    while (taken.has(`${base}_${i}`)) i++;
    return `${base}_${i}`;
  }

  async function addSong(slotId: string, path: string, preset?: Partial<Song>) {
    const proj = projectRef.current;
    if (!proj) return;
    try {
      const ffmpegPath = settingsRef.current.ffmpegPath || undefined;
      // A paste (preset) already knows its trim window — skip the probe.
      const trimEnd =
        preset?.trimEnd !== undefined ? preset.trimEnd : (await probeAudio(path, ffmpegPath)).duration;
      const sanitized = await sanitizeName(preset?.label ?? baseName(path));
      const soundName = uniqueSoundName(sanitized, proj);
      const slot = proj.events.find((e) => e.id === slotId);
      const order = slot ? slot.songs.length : 0;
      const song: Song = {
        label: baseName(path),
        sourceMp3: path,
        trimStart: 0,
        trimEnd,
        gainDb: DEFAULT_GAIN_DB,
        fadeIn: 0,
        fadeOut: 0,
        looping:
          (slot?.eventName.endsWith(".Lp") || /_lp(_|\.|$)/i.test(slot?.stockEntry ?? "")) ??
          false,
        lastCompiledHash: null,
        // Pasted tracks carry their copied settings over the defaults; the
        // identity fields below always win.
        ...preset,
        soundName,
        order,
        id: crypto.randomUUID(),
      };
      setProject((prev) =>
        prev
          ? {
              ...prev,
              events: prev.events.map((e) =>
                e.id === slotId
                  ? withAutoReplace(
                      { ...e, songs: [...e.songs, song] },
                      [song.soundName],
                      settingsRef.current.soundFolder,
                      pools[e.id]?.entries,
                    )
                  : e,
              ),
            }
          : prev,
      );
      setExpandedSongs((m) => ({ ...m, [song.id]: true })); // open the new drop
      push("success", `Added "${baseName(path)}" to ${slot?.side ?? "slot"}`);
    } catch (e) {
      push("error", `Could not add ${baseName(path)}: ${e}`);
    }
  }

  /** Paste the sound-clipboard track into a slot: same file + all its edits
   *  (trims/gain/fades/loop), fresh identity. */
  function pasteSong(slotId: string) {
    const c = getCopiedSound();
    if (!c) return;
    void addSong(slotId, c.sourceMp3, {
      label: c.label,
      trimStart: c.trimStart,
      trimEnd: c.trimEnd,
      gainDb: c.gainDb,
      fadeIn: c.fadeIn,
      fadeOut: c.fadeOut,
      looping: c.looping,
      ...(c.fx ? { fx: c.fx } : {}),
      ...(c.biteMode ? { biteMode: c.biteMode, biteSeconds: c.biteSeconds } : {}),
      ...(c.startOffset ? { startOffset: c.startOffset } : {}),
    });
  }

  function updateSong(songId: string, patch: Partial<Song>) {
    setProject((prev) =>
      prev
        ? {
            ...prev,
            events: prev.events.map((e) => ({
              ...e,
              songs: e.songs.map((s) => (s.id === songId ? { ...s, ...patch } : s)),
            })),
          }
        : prev,
    );
  }

  async function renameSong(songId: string, raw: string) {
    const clean = (await sanitizeName(raw)) || "track";
    setProject((prev) => {
      if (!prev) return prev;
      const name = uniqueSoundName(clean, prev, songId);
      return {
        ...prev,
        events: prev.events.map((e) => {
          if (!e.songs.some((s) => s.id === songId)) return e;
          const next = {
            ...e,
            songs: e.songs.map((s) => (s.id === songId ? { ...s, soundName: name } : s)),
          };
          // Renamed to exactly match an original → auto-engage replace.
          return withAutoReplace(next, [name], settingsRef.current.soundFolder, pools[e.id]?.entries);
        }),
      };
    });
  }

  // Persist a new drag order: each song's `order` becomes its index in the list.
  function reorderSongs(slotId: string, orderedIds: string[]) {
    setProject((prev) =>
      prev
        ? {
            ...prev,
            events: prev.events.map((e) =>
              e.id === slotId
                ? {
                    ...e,
                    songs: e.songs.map((s) => {
                      const idx = orderedIds.indexOf(s.id);
                      return idx === -1 ? s : { ...s, order: idx };
                    }),
                  }
                : e,
            ),
          }
        : prev,
    );
  }

  function removeSong(songId: string) {
    // Keep what was removed so the toast's Undo can put it straight back
    // (same slot, same settings; `order` still sorts it near its old spot).
    const holder = projectRef.current?.events.find((e) => e.songs.some((s) => s.id === songId));
    const song = holder?.songs.find((s) => s.id === songId);
    setProject((prev) =>
      prev
        ? {
            ...prev,
            events: prev.events.map((e) => ({
              ...e,
              songs: e.songs.filter((s) => s.id !== songId),
            })),
          }
        : prev,
    );
    if (holder && song) {
      push("info", `Removed "${song.label || song.soundName}"`, {
        label: "Undo",
        onClick: () =>
          setProject((prev) =>
            prev
              ? {
                  ...prev,
                  events: prev.events.map((e) =>
                    e.id === holder.id && !e.songs.some((s) => s.id === song.id)
                      ? { ...e, songs: [...e.songs, song] }
                      : e,
                  ),
                }
              : prev,
          ),
      });
    }
  }

  // Decode a compiled entry to a playable URL. `vpk` defaults to the game pak
  // (stock tracks); pass a mod vpk for adopted entries.
  async function decodeStock(ref: string, vpk?: string): Promise<string> {
    const s = settingsRef.current;
    const path = await decodeStockApi(s.vpkHelperPath, vpk ?? s.deadlockPak, ref);
    const url = convertFileSrc(path);
    // WebKitGTK can't stream media from the asset:// scheme (play() resolves
    // but stays silent), so hand the element an in-memory blob URL. Images
    // fetch whole over asset:// fine, so the same path works for the bytes.
    if (!/linux/i.test(navigator.userAgent)) return url;
    const hit = stockBlobUrls.get(path);
    if (hit) return hit;
    try {
      const blob = await (await fetch(url)).blob();
      const b = URL.createObjectURL(blob);
      stockBlobUrls.set(path, b);
      return b;
    } catch {
      return url;
    }
  }

  // Same decode, but the raw file path: layer mixing feeds it to ffmpeg
  // (asset URLs only work for in-app playback).
  function decodeStockPath(ref: string, vpk?: string): Promise<string> {
    const s = settingsRef.current;
    return decodeStockApi(s.vpkHelperPath, vpk ?? s.deadlockPak, ref);
  }

  function shortRef(ref: string): string {
    return (ref.split("/").pop() ?? ref).replace(/\.vsnd$/, "");
  }

  /** Friendly mod name for a pack path: the vpk/cache-dir stem, minus the app
   *  cache's `_hash` suffix (or the parent folder for a generic pakNN_dir.vpk). */
  function packDisplayName(vpk: string): string {
    const parts = vpk.replace(/\\/g, "/").split("/").filter(Boolean);
    const file = parts.pop() ?? vpk;
    const stem = file.replace(/\.vpk$/i, "").replace(/_[0-9a-f]{8}$/i, "");
    return /^pak\d+_dir$/i.test(stem) ? (parts.pop() ?? stem) : stem;
  }

  // Download a copy of an existing entry (decoded from its vpk) into Downloads.
  async function downloadEntryTo(ref: string, vpk?: string) {
    const s = settingsRef.current;
    try {
      const dest = await downloadEntry(s.vpkHelperPath, vpk ?? s.deadlockPak, ref);
      push("success", `Saved to ${dest}`);
    } catch (e) {
      push("error", `Download failed: ${e}`);
    }
  }

  // Batch-download stock sounds into Downloads (sequential; one toast at the end).
  async function downloadManyEntries(refs: string[]) {
    const s = settingsRef.current;
    if (refs.length > 1) push("info", `Downloading ${refs.length} sound(s)…`);
    let ok = 0;
    let fail = 0;
    let dest = "";
    for (const r of refs) {
      try {
        dest = await downloadEntry(s.vpkHelperPath, s.deadlockPak, r);
        ok++;
      } catch {
        fail++;
      }
    }
    const folder = dest.replace(/[\\/][^\\/]*$/, "");
    push(
      fail > 0 ? "error" : "success",
      `Downloaded ${ok} sound(s)${fail > 0 ? `, ${fail} failed` : ""}${folder ? ` → ${folder}` : ""}`,
    );
  }

  // Copy one of your source mp3s into Downloads.
  async function downloadSong(sourceMp3: string) {
    try {
      const dest = await copyToDownloads(sourceMp3);
      push("success", `Saved to ${dest}`);
    } catch (e) {
      push("error", `Download failed: ${e}`);
    }
  }

  // event name -> owning shop item(s), so item sounds land in the Items tab.
  async function buildItemIndex(): Promise<Map<string, { item: string; label: string }[]>> {
    const s = settingsRef.current;
    const itemIndex = new Map<string, { item: string; label: string }[]>();
    try {
      for (const r of await itemSoundIndex(s.vpkHelperPath, s.deadlockPak)) {
        const arr = itemIndex.get(r.eventName) ?? [];
        arr.push({ item: r.itemName, label: r.label });
        itemIndex.set(r.eventName, arr);
      }
    } catch {
      /* item routing is best-effort; fall back to Misc if it fails */
    }
    return itemIndex;
  }

  // Step 1 of importing a mod: scan the pack and open the review modal — the
  // user picks which sound events to break out and whether to bundle the rest.
  /** Kick off reviews for one or more picked/dropped vpks. The first opens
   *  now; the rest wait in the queue (appended to anything already waiting
   *  in the same profile) and open one at a time as reviews close. */
  function queuePackImports(paths: string[]) {
    void (async () => {
      // Archives (.zip/.rar/.7z) unpack first and are replaced by the vpk(s)
      // inside; an audio-only archive shelves its sounds in the Sound Library
      // instead (the same treatment a GameBanana Sound download gets).
      const vpks: string[] = [];
      for (const p of paths) {
        if (!ARCHIVE_EXT.test(p)) {
          vpks.push(p);
          continue;
        }
        const name = baseName(p);
        push("info", `Unpacking "${name}"…`);
        try {
          const res = await extractModArchive(p);
          vpks.push(...res.vpks);
          if (res.vpks.length === 0 && res.audios.length > 0) {
            const added: LibraryItem[] = [];
            for (const a of res.audios) {
              try {
                const copy = await libraryAdd(a);
                added.push({
                  id: crypto.randomUUID(),
                  name: copy.name,
                  path: copy.path,
                  source: name,
                  addedAt: new Date().toISOString(),
                });
              } catch (e) {
                push("error", `${a.split(/[\\/]/).pop()}: ${e}`);
              }
            }
            if (added.length > 0) {
              updateSettings((prev) => ({ soundLibrary: [...(prev.soundLibrary ?? []), ...added] }));
              push(
                "success",
                `"${name}" has no pak, just audio - added ${added.length} sound(s) to your Sound Library`,
              );
            }
          }
        } catch (e) {
          push("error", `Couldn't unpack "${name}": ${e}`);
        }
      }
      if (vpks.length === 0) return;
      const [first, ...rest] = vpks;
      const profile = settingsRef.current.activeProfile;
      const carry = importQueue.current.profile === profile ? importQueue.current.vpks : [];
      importQueue.current = { profile, vpks: [...carry, ...rest] };
      if (importQueue.current.vpks.length > 0) {
        push(
          "info",
          `${importQueue.current.vpks.length} more mod(s) waiting - the next review opens when this one closes`,
        );
      }
      void startPackImport(first);
    })();
  }

  /** Open the next queued review, if any. Returns false when the run is over. */
  function advanceImportQueue(): boolean {
    const q = importQueue.current;
    if (q.vpks.length === 0) return false;
    if (settingsRef.current.activeProfile !== q.profile) {
      importQueue.current = { profile: "", vpks: [] };
      pendingAutoLink.current = [];
      push("info", "Dropped the queued mod imports - the profile changed. Re-pick them in the target profile.");
      return false;
    }
    const [next, ...rest] = q.vpks;
    importQueue.current = { ...q, vpks: rest };
    void startPackImport(next);
    return true;
  }

  /** A review closed (confirm/skip/cancel/failed scan): open the next queued
   *  one, or - with the whole run over - offer credits for any pack that came
   *  in without them (the combiner's "who made this?" picker). */
  function reviewClosed() {
    if (!advanceImportQueue()) setAutoLink(pendingAutoLink.current.shift() ?? null);
  }

  async function startPackImport(vpk: string) {
    const proj = projectRef.current;
    const s = settingsRef.current;
    if (!proj) return;
    try {
      push("info", "Scanning pack… this can take a moment");
      const [events, contents, itemIndex] = await Promise.all([
        importPackEvents(s.vpkHelperPath, s.deadlockPak, vpk, []),
        scanPackContents(s.vpkHelperPath, s.deadlockPak, vpk),
        buildItemIndex(),
      ]);
      // Folder imports: quick sanity before the review opens. An empty scan
      // means the pick isn't a mod tree; a .vpk inside means they grabbed the
      // parent folder of a packed mod instead of the pack itself.
      if (!/\.vpk$/i.test(vpk)) {
        const total =
          events.length +
          contents.overwrites.length +
          contents.ownSounds.length +
          contents.models.length +
          contents.particles.length +
          contents.materials.length +
          contents.panorama.length +
          contents.other.length;
        const inner = contents.other.find((f) => /\.vpk$/i.test(f));
        if (inner) {
          push(
            "info",
            `This folder contains "${baseName(inner)}" - if that's the mod, import the .vpk itself instead of the folder.`,
          );
        }
        if (total === 0) {
          push(
            "error",
            "That folder doesn't look like a mod - expected game-layout folders like sounds/, particles/, materials/.",
          );
          reviewClosed();
          return;
        }
      }
      // Stock-path replacement files are the mod's own audio parked at an
      // original's path. Find the event(s) that reference each one and offer
      // them as importable events too — on import the audio becomes YOUR
      // track appended to the array (merge), not a raw file overwrite.
      const overwriteKeys = new Set<string>();
      pendingOverwriteRefs.current = new Set();
      try {
        const stockRefs = contents.overwrites.map((f) => f.replace(/_c$/, ""));
        if (stockRefs.length > 0) {
          // Make sure the soundevents files this pack touches — and any file
          // its replacement sounds could belong to — are decompiled locally,
          // so the reverse lookup can actually find the owning events:
          // hero files for ability/weapon sounds, the per-hero VO file for
          // voicelines (they do NOT live in hero/<name>.vsndevts), and every
          // file the project's own slots use (covers the shared player/
          // gameplay/music/world families, e.g. a parry-sound mod).
          const ensure = new Set<string>(events.map((e) => e.eventsRelpath));
          for (const e of proj.events) ensure.add(e.eventsRelpath);
          for (const f of contents.overwrites) {
            const m = f.match(/^sounds\/(?:abilities|weapons)\/([a-z0-9_]+)\//);
            if (m) ensure.add(`soundevents/hero/${m[1]}.vsndevts`);
            const vo = f.match(/^sounds\/vo\/([a-z0-9_]+)\//);
            if (vo) ensure.add(`soundevents/vo/generated_vo_hero_${vo[1]}.vsndevts`);
          }
          const vroot = await ensureVanillaFiles([...ensure]);
          const hits = await eventsForRefs(vroot, stockRefs);
          const byKey = new Map(
            events.map((e) => [`${e.eventsRelpath}::${e.eventName}::${e.arrayKey}`, e]),
          );
          for (const h of hits) {
            const key = `${h.eventsRelpath}::${h.eventName}::${h.arrayKey}`;
            const existing = byKey.get(key);
            if (existing) {
              if (!existing.refs.includes(h.reference)) existing.refs.push(h.reference);
            } else {
              const ie: ImportEvent = {
                eventsRelpath: h.eventsRelpath,
                eventName: h.eventName,
                arrayKey: h.arrayKey,
                refs: [h.reference],
              };
              events.push(ie);
              byKey.set(key, ie);
            }
            overwriteKeys.add(key);
            pendingOverwriteRefs.current.add(h.reference);
          }
        }
      } catch {
        /* best-effort — unmapped replacements stay plain bundle overwrites */
      }
      pendingImportEvents.current = events;
      const curated = new Map<string, EventProject>(
        proj.events.map((e) => [`${e.eventsRelpath}::${e.eventName}::${e.arrayKey}`, e]),
      );
      const groupsMap = new Map<string, ReviewEvent[]>();
      for (const ie of events) {
        if (isExcludedImport(ie.eventsRelpath, ie.eventName)) continue;
        const key = `${ie.eventsRelpath}::${ie.eventName}::${ie.arrayKey}`;
        const cur = curated.get(key);
        // `_shared.vsndevts` isn't a real hero — those events fall through to
        // the family router (a "_shared" drill-in would never render).
        // Voicelines live in per-hero vo files and belong to Heroes too.
        const heroMatch =
          ie.eventsRelpath.match(/^soundevents\/hero\/(?!_shared\.)(.+)\.vsndevts$/) ??
          ie.eventsRelpath.match(VO_HERO_FILE_RE);
        let group: string;
        let folds = false;
        let label = eventLabel(ie.eventName);
        if (cur && !isImportSlot(cur.id)) {
          group = cur.group;
          folds = true;
          label = cur.side || label;
        } else if (heroMatch) {
          group = "heroes";
        } else if (itemIndex.has(ie.eventName)) {
          group = ITEMS;
          label = itemIndex.get(ie.eventName)![0].label;
        } else {
          group = routeGroupFor(ie.eventsRelpath, ie.eventName);
        }
        const list = groupsMap.get(group) ?? [];
        list.push({
          key,
          eventName: ie.eventName,
          label,
          trackCount: ie.refs.length,
          foldsIntoExisting: folds,
          overwrite: overwriteKeys.has(key),
        });
        groupsMap.set(group, list);
      }
      const orderIdx = (g: string) => {
        const i = SIDEBAR_ORDER.indexOf(g);
        return i === -1 ? SIDEBAR_ORDER.length : i;
      };
      const groups: ReviewGroup[] = [...groupsMap.entries()]
        .sort((a, b) => orderIdx(a[0]) - orderIdx(b[0]))
        .map(([group, evs]) => ({
          group,
          label: TAB_LABELS[group] ?? group,
          accent: accentFor({ group, side: "" }),
          events: evs.sort((x, y) => x.label.localeCompare(y.label)),
        }));
      // Prior excludes are keyed by the CACHE DIR after a first import - a
      // re-review started from the original .vpk path must find them there,
      // or every previously-deselected file comes back checked (and confirm
      // then overwrites the real exclude list).
      let priorExcludes = s.importedModExcludes?.[vpk] ?? [];
      if (priorExcludes.length === 0) {
        try {
          const cached = await packCacheLookup(vpk);
          if (cached && cached !== vpk) {
            priorExcludes = s.importedModExcludes?.[cached] ?? [];
          }
        } catch {
          /* lookup is best-effort */
        }
      }
      setPackReview({
        vpk,
        name: baseName(vpk),
        groups,
        contents,
        priorExcludes,
      });
    } catch (e) {
      push("error", `Pack scan failed: ${e}`);
      reviewClosed();
    }
  }

  // Step 2: apply the reviewed import. Selected events are broken out as
  // editable, adopted slots (matching events fold into existing tabs, hero
  // sounds into their hero, item sounds into the Items tab, UI behind its
  // toggle, the rest to Misc); `bundle` registers the whole vpk in the combine
  // list so all its other files (incl. stock-named replacements) ride along.
  async function applyPackImport(
    vpk: string,
    selectedKeys: Set<string>,
    bundle: boolean,
    excludedFiles: string[],
    mode: "linked" | "absorb",
    zeroGain: boolean,
  ) {
    const proj = projectRef.current;
    const s = settingsRef.current;
    if (!proj) return;
    setPackReview(null);
    // Snapshot the scan results NOW: dragging another pack onto the window
    // mid-confirm refills these refs, and the awaits below are long.
    const pendingEvents = pendingImportEvents.current ?? [];
    const overwriteRefsSnapshot = new Set(pendingOverwriteRefs.current);
    // The import commits into whatever profile was active when it started -
    // a profile switch during the long cache/decode awaits must abort the
    // remaining commits, or the OLD profile's slots land in the NEW profile.
    const startProfile = s.activeProfile;
    let profileAbortToasted = false;
    const profileChanged = () => {
      if (settingsRef.current.activeProfile === startProfile) return false;
      if (!profileAbortToasted) {
        profileAbortToasted = true;
        push("error", "Import stopped - the profile changed while it was running. Re-import in the target profile.");
      }
      return true;
    };
    try {
      // One-off import: extract the pack into the app-managed cache and use
      // THAT as the source from here on — the original .vpk is never needed
      // again (move it, delete it, whatever). Skipped when nothing will
      // reference the pack later (pure absorb, no bundle). Folder imports
      // pass through untouched (cachePack returns a dir as-is): they stay
      // LIVE on purpose, re-read from the user's folder on every compile.
      let source = vpk;
      const needsCache = bundle || mode === "linked";
      if (needsCache) {
        try {
          if (/\.vpk$/i.test(vpk)) {
            push("info", "Caching pack files (one-time - the .vpk won't be needed again)…");
          }
          source = await cachePack(s.vpkHelperPath, vpk);
        } catch (e) {
          push("error", `Couldn't cache the pack - keeping the original .vpk as the source: ${e}`);
        }
      }
      if (profileChanged()) return;
      if (bundle) {
        // Register the bundle + remember which of its files were deselected
        // (compile drops them from the combined stage). Functional form: the
        // cachePack await above is long, and a plain patch from the entry
        // snapshot would clobber any settings change made meanwhile (another
        // import's excludes, a removed mod, linked credits).
        updateSettings((cur) => {
          const excludes = { ...(cur.importedModExcludes ?? {}) };
          delete excludes[vpk];
          if (excludedFiles.length > 0) excludes[source] = excludedFiles;
          else delete excludes[source];
          // The one-off cache re-keys the mod by its cached dir: GameBanana
          // credits were attached under the downloaded vpk's path, so move
          // them too (credits.txt looks up by the importedMods entry).
          const credits = { ...(cur.importedModCredits ?? {}) };
          if (source !== vpk && credits[vpk]) {
            credits[source] = credits[vpk];
            delete credits[vpk];
          }
          return {
            importedMods: [
              ...(cur.importedMods ?? []).filter((m) => m !== vpk && m !== source),
              source,
            ],
            importedModExcludes: excludes,
            importedModCredits: credits,
          };
        });
      }
      // Adopt the pack's panorama images (item icons etc.) as editable Icon
      // Mods — otherwise they'd ship invisibly inside the pack (and be missing
      // from the "mine" build entirely).
      let adoptedIcons = 0;
      try {
        const excludedSet = new Set(excludedFiles);
        const icons = (await packIcons(s.vpkHelperPath, source)).filter(
          (ic) => !excludedSet.has(ic.targetVtexc),
        );
        if (icons.length > 0) {
          let byInternal = new Map<string, ItemCard>();
          try {
            const roster = await cItemRoster(s.vpkHelperPath, s.deadlockPak);
            byInternal = new Map(
              roster.filter((r) => r.iconInternal).map((r) => [r.iconInternal!, r]),
            );
          } catch {
            /* roster is only used for friendly names */
          }
          const existing = projectRef.current?.iconMods ?? [];
          const additions = icons
            .map((ic) => {
              const item = byInternal.get(ic.targetVtexc);
              const id = item
                ? `icon_${item.name}`
                : `icon_import_${ic.targetVtexc.replace(/[^a-z0-9]+/gi, "_").toLowerCase()}`;
              return { ic, item, id };
            })
            .filter(
              ({ ic, id }) =>
                !existing.some((m) => m.id === id || m.targetVtexc === ic.targetVtexc),
            );
          if (profileChanged()) return;
          if (additions.length > 0) {
            adoptedIcons = additions.length;
            setProject((prev) =>
              prev
                ? {
                    ...prev,
                    iconMods: [
                      ...(prev.iconMods ?? []),
                      ...additions.map(({ ic, item, id }) => ({
                        id,
                        name:
                          item?.displayName ?? ic.targetVtexc.split("/").pop() ?? "imported icon",
                        targetVtexc: ic.targetVtexc,
                        sourceImage: ic.pngPath,
                        width: ic.width,
                        height: ic.height,
                        hue: 0,
                        enabled: true,
                      })),
                    ],
                  }
                : prev,
            );
          }
        }
      } catch {
        /* icon adoption is best-effort — sounds still import */
      }
      const iconNote = adoptedIcons > 0 ? ` · ${adoptedIcons} icon(s) adopted` : "";

      const events = pendingEvents.filter((ie) =>
        selectedKeys.has(`${ie.eventsRelpath}::${ie.eventName}::${ie.arrayKey}`),
      );
      if (events.length === 0) {
        push(
          "success",
          (bundle ? "Pack added - it'll be bundled on compile" : "Nothing imported") + iconNote,
        );
        return;
      }
      const itemIndex = await buildItemIndex();

      // Start from the current slots minus pure import artifacts (adopt-only
      // imp_ slots with no songs) so re-importing re-sorts cleanly instead of
      // leaving stale Misc copies. User-edited slots are always kept.
      const keptIds = new Set<string>();
      const slotsById = new Map<string, EventProject>();
      const order: string[] = [];
      let removedExcluded = 0;
      for (const e of proj.events) {
        // Drop excluded (e.g. priest) import artifacts entirely, and drop
        // adopt-only imp_ slots so this run re-sorts them fresh. User-edited
        // slots (with songs) are always kept.
        if (isImportArtifact(e) && isExcludedImport(e.eventsRelpath, e.eventName)) {
          removedExcluded++;
          continue;
        }
        // Adopt-only imp_ slots re-sort fresh, but never drop one carrying
        // user edits (songs OR removals/exclusions — re-import must not
        // resurrect sounds the user pruned).
        if (isImportSlot(e.id) && !slotHasContent(e)) continue;
        slotsById.set(e.id, e);
        order.push(e.id);
        keptIds.add(e.id);
      }
      const curatedId = new Map(
        [...slotsById.values()].map(
          (e) => [`${e.eventsRelpath}::${e.eventName}::${e.arrayKey}`, e.id] as const,
        ),
      );
      const additions = new Map<string, { reference: string; sourceVpk: string; label: string }[]>();

      // Refs skipped because a prior import already brought them in - lets the
      // summary say "already in your project" instead of a confusing "0".
      let alreadyPresent = 0;
      // Same REF as an existing converted track, possibly different AUDIO (two
      // mods replacing the same stock sound): compared byte-for-byte after the
      // main pass - identical stays skipped, different is ADDED as an extra
      // "_2"-style variant next to the existing track.
      const collisions: { slotId: string; reference: string; label: string }[] = [];
      // Same REF as an existing LINKED (adopted) entry from another pack - the
      // common shape of "re-imported the updated version of a mod". Compared
      // the same way; different audio re-points the entry at this pack.
      const adoptedCollisions: { slotId: string; reference: string; oldVpk: string }[] = [];
      // Get-or-create a target slot by id and fold in fresh adopted refs.
      const adoptInto = (id: string, make: () => EventProject, refs: string[]): number => {
        if (!slotsById.has(id)) {
          slotsById.set(id, make());
          order.push(id);
        }
        const slot = slotsById.get(id)!;
        const have = new Set([
          ...slot.adopted.map((a) => a.reference),
          // Tracks previously CONVERTED from a pack (absorb / edit-adopted)
          // count as already-imported — re-importing must not double them.
          ...slot.songs.map((x) => x.importedRef).filter((r): r is string => !!r),
          ...(additions.get(id)?.map((a) => a.reference) ?? []),
        ]);
        const fresh = refs.filter((r) => !have.has(r));
        alreadyPresent += refs.length - fresh.length;
        for (const r of refs) {
          if (!have.has(r)) continue;
          const existing = slot.songs.find((x) => x.importedRef === r);
          if (existing && !collisions.some((c) => c.slotId === id && c.reference === r)) {
            collisions.push({ slotId: id, reference: r, label: shortRef(r) });
          }
          const linked = slot.adopted.find((a) => a.reference === r);
          if (
            linked &&
            linked.sourceVpk !== source &&
            !adoptedCollisions.some((c) => c.slotId === id && c.reference === r)
          ) {
            adoptedCollisions.push({ slotId: id, reference: r, oldVpk: linked.sourceVpk });
          }
        }
        if (!fresh.length) return 0;
        const add = additions.get(id) ?? [];
        add.push(...fresh.map((r) => ({ reference: r, sourceVpk: source, label: shortRef(r) })));
        additions.set(id, add);
        return fresh.length;
      };
      const mkSlot = (
        id: string,
        group: string,
        ie: { eventName: string; arrayKey: string; eventsRelpath: string },
        label?: string,
      ): EventProject => ({
        id,
        group,
        side: label ?? eventLabel(ie.eventName),
        eventName: ie.eventName,
        arrayKey: ie.arrayKey,
        stockEntry: "",
        vsndDurationMode: "auto",
        vsndDurationManual: null,
        songs: [],
        previousOwnedNames: [],
        excludedEntries: [],
        removedEntries: [],
        adopted: [],
        eventsRelpath: ie.eventsRelpath,
      });

      let adoptedRefs = 0;
      let skipped = 0;
      const counts = { folded: 0, hero: 0, item: 0, ui: 0, sorted: 0, misc: 0 };
      for (const ie of events) {
        if (isExcludedImport(ie.eventsRelpath, ie.eventName)) {
          skipped++;
          continue;
        }
        // `_shared.vsndevts` isn't a real hero — those events fall through to
        // the family router (a "_shared" drill-in would never render).
        // Voicelines live in per-hero vo files and belong to Heroes too.
        const heroMatch =
          ie.eventsRelpath.match(/^soundevents\/hero\/(?!_shared\.)(.+)\.vsndevts$/) ??
          ie.eventsRelpath.match(VO_HERO_FILE_RE);
        const curated = curatedId.get(`${ie.eventsRelpath}::${ie.eventName}::${ie.arrayKey}`);
        if (curated && !isImportSlot(curated)) {
          // Fold into a curated/hero/item slot that already exists.
          const n = adoptInto(curated, () => slotsById.get(curated)!, ie.refs);
          if (n) (adoptedRefs += n), counts.folded++;
        } else if (heroMatch) {
          // Hero ability sound / voiceline → that hero's drill-in (Heroes tab).
          const codename = heroMatch[1];
          const id = heroAbilSlotId(codename, ie.eventName);
          const n = adoptInto(id, () => mkSlot(id, "heroes", ie), ie.refs);
          if (n) (adoptedRefs += n), counts.hero++;
        } else if (itemIndex.has(ie.eventName)) {
          // Item sound → the Items tab, once per owning item.
          for (const owner of itemIndex.get(ie.eventName)!) {
            const id = itemSndSlotId(owner.item, ie.eventName);
            const n = adoptInto(id, () => mkSlot(id, ITEMS, ie, owner.label), ie.refs);
            if (n) (adoptedRefs += n), counts.item++;
          }
        } else {
          // Route by file/name family: UI → UI tab (behind its build toggle),
          // known music/world families → their curated tab, the rest → Misc.
          const group = routeGroupFor(ie.eventsRelpath, ie.eventName);
          const id = importSlotId(ie.eventsRelpath, ie.eventName, ie.arrayKey);
          const n = adoptInto(id, () => mkSlot(id, group, ie), ie.refs);
          if (n) {
            adoptedRefs += n;
            if (group === "ui") counts.ui++;
            else if (group === UNSORTED) counts.misc++;
            else counts.sorted++;
          }
        }
      }

      if (profileChanged()) return;
      // Commit FUNCTIONALLY against the live project, not the entry snapshot:
      // the cache/decode awaits above take long enough for the user to keep
      // editing, and a wholesale events replace from the snapshot silently
      // reverted anything they did meanwhile.
      setProject((prev) => {
        if (!prev) return prev;
        const known = new Set(prev.events.map((e) => e.id));
        const out = prev.events
          .filter((e) => {
            // Same pruning the snapshot pass did, evaluated on CURRENT state.
            if (isImportArtifact(e) && isExcludedImport(e.eventsRelpath, e.eventName)) return false;
            if (isImportSlot(e.id) && !slotHasContent(e) && !additions.has(e.id)) return false;
            return true;
          })
          .map((e) => {
            const add = additions.get(e.id);
            if (!add?.length) return e;
            // Re-dedupe against the live slot - it may have changed since the
            // snapshot (and this also hardens two overlapping imports).
            const have = new Set([
              ...e.adopted.map((a) => a.reference),
              ...e.songs.map((x) => x.importedRef).filter((r): r is string => !!r),
            ]);
            const fresh = add.filter((a) => !have.has(a.reference));
            return fresh.length ? { ...e, adopted: [...e.adopted, ...fresh] } : e;
          });
        for (const id of order) {
          if (known.has(id)) continue;
          const slot = slotsById.get(id);
          if (!slot) continue;
          const add = additions.get(id) ?? [];
          out.push(add.length ? { ...slot, adopted: [...slot.adopted, ...add] } : slot);
        }
        return { ...prev, events: out };
      });

      // Pool the newly-created slots so they render. Decompile their soundevents
      // files into the merge base first (import touches files we may not have
      // pulled yet, e.g. hero/*, mods/*, gameplay/player/damage).
      const created = order
        .filter((id) => !keptIds.has(id))
        .map((id) => {
          const slot = slotsById.get(id)!;
          const add = additions.get(id) ?? [];
          return add.length ? { ...slot, adopted: [...slot.adopted, ...add] } : slot;
        });
      // Freshly-pooled entries for slots created this import (the `pools`
      // closure predates them) - the replacement pass below needs them.
      const freshPools = new Map<string, string[]>();
      if (created.length) {
        await ensureVanillaFiles(Array.from(new Set(created.map((e) => e.eventsRelpath))));
        const root = settingsRef.current.vanillaRoot.replace(/[/\\]+$/, "");
        const newViews = await readEventPools(
          created.map((e) => ({
            eventsPath: `${root}/${e.eventsRelpath}`,
            eventName: e.eventName,
            arrayKey: e.arrayKey,
          })),
        );
        setPools((prev) => {
          const next = { ...prev };
          created.forEach((e, i) => {
            const v = newViews[i];
            if (v) next[e.id] = v;
            if (v?.entries) freshPools.set(e.id, v.entries);
          });
          return next;
        });
      }

      // Replacement intent: most mods REPLACE a sound rather than add a
      // variant next to it. An imported sound named exactly like one of the
      // event's original entries is a replacement - flip that original off
      // so both don't play. Differently-named sounds keep merging in as
      // extra variants. (Stock-path overwrites are handled in the convert
      // pass below - there the imported ref IS the original.) One-shot:
      // re-enabling an entry by hand is never fought.
      let autoReplaced = 0;
      const stemOf = (r: string) => r.split("/").pop()?.toLowerCase() ?? r;
      const replaceHits = new Map<string, string[]>();
      for (const [id, adds] of additions) {
        const slot = slotsById.get(id);
        const originals = freshPools.get(id) ?? pools[id]?.entries ?? [];
        if (!slot || originals.length === 0) continue;
        const addedRefs = new Set(adds.map((a) => a.reference));
        const stems = new Set([...addedRefs].map(stemOf));
        const hits = originals.filter(
          (r) =>
            !addedRefs.has(r) &&
            stems.has(stemOf(r)) &&
            !slot.excludedEntries.includes(r) &&
            !slot.removedEntries.includes(r),
        );
        if (hits.length) replaceHits.set(id, hits);
      }
      if (replaceHits.size > 0) {
        autoReplaced += [...replaceHits.values()].reduce((n, h) => n + h.length, 0);
        setProject((prev) =>
          prev
            ? {
                ...prev,
                events: prev.events.map((e) => {
                  const hits = replaceHits
                    .get(e.id)
                    ?.filter(
                      (r) => !e.excludedEntries.includes(r) && !e.removedEntries.includes(r),
                    );
                  return hits?.length
                    ? { ...e, excludedEntries: [...e.excludedEntries, ...hits] }
                    : e;
                }),
              }
            : prev,
        );
      }
      // Convert adopted entries into editable songs (decoded from the pack,
      // renamed to a clean sound name), dropping the adoption — the result
      // looks exactly like audio you added yourself. In "absorb" mode this
      // covers everything; in "linked" mode only the stock-path replacement
      // refs, which must become your tracks (their ref IS the original's
      // path). Un-decodable entries stay adopted (linked) instead.
      let absorbed = 0;
      {
        const jobs = [...additions.entries()].flatMap(([slotId, adds]) =>
          adds
            .filter((a) => mode === "absorb" || overwriteRefsSnapshot.has(a.reference))
            .map((a) => ({ slotId, reference: a.reference, label: a.label })),
        );
        if (jobs.length > 0) {
          push("info", `Converting ${jobs.length} track(s) into your own…`);
          const done: { slotId: string; reference: string; label: string; mp3: string; duration: number }[] = [];
          let next = 0;
          const worker = async () => {
            while (next < jobs.length) {
              const j = jobs[next++];
              try {
                const mp3 = await decodeStockApi(s.vpkHelperPath, source, j.reference);
                const info = await probeAudio(mp3, s.ffmpegPath || undefined);
                done.push({ ...j, mp3, duration: info.duration });
              } catch {
                /* un-decodable → stays adopted/linked */
              }
            }
          };
          await Promise.all(Array.from({ length: 3 }, () => worker()));
          if (profileChanged()) return;
          absorbed = done.length;
          autoReplaced += done.filter((d) => overwriteRefsSnapshot.has(d.reference)).length;
          if (done.length > 0) {
            setProject((prev) => {
              if (!prev) return prev;
              const used = new Set(prev.events.flatMap((e) => e.songs.map((x) => x.soundName)));
              const claim = (base: string): string => {
                if (!used.has(base)) {
                  used.add(base);
                  return base;
                }
                let i = 2;
                while (used.has(`${base}_${i}`)) i++;
                const n = `${base}_${i}`;
                used.add(n);
                return n;
              };
              const bySlot = new Map<string, typeof done>();
              for (const d of done) {
                const l = bySlot.get(d.slotId) ?? [];
                l.push(d);
                bySlot.set(d.slotId, l);
              }
              return {
                ...prev,
                events: prev.events.map((e) => {
                  const list = bySlot.get(e.id);
                  if (!list) return e;
                  const drop = new Set(list.map((d) => d.reference));
                  let order = e.songs.length;
                  const addedNames: string[] = [];
                  const songs = [
                    ...e.songs,
                    ...list.map((d) => {
                      const soundName = claim(cleanSoundName(d.label));
                      addedNames.push(soundName);
                      return {
                        id: crypto.randomUUID(),
                        label: d.label,
                        sourceMp3: d.mp3,
                        soundName,
                        trimStart: 0,
                        trimEnd: d.duration,
                        // Mod audio is already mastered — the +6 dB new-track
                        // boost is opt-out at import time.
                        gainDb: zeroGain ? 0 : DEFAULT_GAIN_DB,
                        fadeIn: 0,
                        fadeOut: 0,
                        looping: e.eventName.endsWith(".Lp"),
                        order: order++,
                        lastCompiledHash: null,
                        importedRef: d.reference,
                      };
                    }),
                  ];
                  // A stock-path overwrite's ref IS the original entry - now
                  // that its audio is the user's track, flip the original off
                  // so the stock copy doesn't play alongside it. (That's the
                  // mod's whole intent: replace, not add a variant.)
                  const stockTwins = list
                    .map((d) => d.reference)
                    .filter(
                      (r) =>
                        overwriteRefsSnapshot.has(r) &&
                        !e.excludedEntries.includes(r) &&
                        !e.removedEntries.includes(r),
                    );
                  const next = {
                    ...e,
                    songs,
                    adopted: e.adopted.filter((a) => !drop.has(a.reference)),
                    excludedEntries: stockTwins.length
                      ? [...e.excludedEntries, ...stockTwins]
                      : e.excludedEntries,
                  };
                  // A converted replacement keeps the original's name — auto-
                  // engage "replace" so the array doesn't double-play it.
                  return withAutoReplace(
                    next,
                    addedNames,
                    settingsRef.current.soundFolder,
                    pools[e.id]?.entries,
                  );
                }),
              };
            });
            // The absorbed audio now compiles from YOUR tracks — drop the
            // pack's copies from the bundle so they don't ship twice.
            // Functional form: `cur` already includes the bundle write above
            // (setSettings updaters chain), so no manual recompose is needed
            // and nothing done meanwhile gets clobbered.
            if (bundle) {
              updateSettings((cur) => {
                const merged = { ...(cur.importedModExcludes ?? {}) };
                if (vpk !== source) delete merged[vpk];
                const extra = done.map((d) => d.reference.replace(/\.vsnd$/, ".vsnd_c"));
                merged[source] = Array.from(
                  new Set([...(merged[source] ?? excludedFiles), ...extra]),
                );
                return { importedModExcludes: merged };
              });
            }
          }
        }
      }

      // Same-name collisions: this pack ships audio at a ref an earlier import
      // already claimed. Compare the actual bytes - identical means truly
      // already-imported (skip stands); different means a DIFFERENT mod over
      // the same stock sound. The existing track is kept; the new audio is
      // ADDED next to it as an extra variant named "<original>_2" style and
      // labeled with the mod's name, so both mods' sounds play in rotation.
      let addedVariants = 0;
      if (collisions.length > 0) {
        const packLabel = packDisplayName(source);
        const adds: {
          slotId: string;
          reference: string;
          label: string;
          mp3: string;
          duration: number;
          baseName: string;
          looping: boolean;
        }[] = [];
        let next = 0;
        const worker = async () => {
          while (next < collisions.length) {
            const c = collisions[next++];
            try {
              // Every track already carrying this ref (the original import plus
              // any variants added by earlier packs): identical to ANY of them
              // means this exact audio is already in the slot.
              const twins =
                projectRef.current?.events
                  .find((e) => e.id === c.slotId)
                  ?.songs.filter((x) => x.importedRef === c.reference) ?? [];
              if (twins.length === 0) continue;
              const mp3 = await decodeStockApi(s.vpkHelperPath, source, c.reference);
              let dup = false;
              for (const t of twins) {
                if (await filesIdentical(t.sourceMp3, mp3)) {
                  dup = true;
                  break;
                }
              }
              if (dup) continue;
              const info = await probeAudio(mp3, s.ffmpegPath || undefined);
              adds.push({
                slotId: c.slotId,
                reference: c.reference,
                label: `${c.label} (${packLabel})`,
                mp3,
                duration: info.duration,
                baseName: twins[0].soundName,
                looping: twins[0].looping,
              });
            } catch {
              /* un-decodable - leave the slot alone */
            }
          }
        };
        await Promise.all(Array.from({ length: 3 }, () => worker()));
        if (profileChanged()) return;
        addedVariants = adds.length;
        if (adds.length > 0) {
          const bySlot = new Map<string, typeof adds>();
          for (const a of adds) {
            const l = bySlot.get(a.slotId) ?? [];
            l.push(a);
            bySlot.set(a.slotId, l);
          }
          setProject((prev) => {
            if (!prev) return prev;
            // Sound names are unique project-wide (they become file names).
            const used = new Set(prev.events.flatMap((e) => e.songs.map((x) => x.soundName)));
            const claim = (base: string): string => {
              let i = 2;
              while (used.has(`${base}_${i}`)) i++;
              const n = `${base}_${i}`;
              used.add(n);
              return n;
            };
            return {
              ...prev,
              events: prev.events.map((e) => {
                const list = bySlot.get(e.id);
                if (!list) return e;
                let order = e.songs.length;
                return {
                  ...e,
                  songs: [
                    ...e.songs,
                    ...list.map((a) => ({
                      id: crypto.randomUUID(),
                      label: a.label,
                      sourceMp3: a.mp3,
                      soundName: claim(a.baseName),
                      trimStart: 0,
                      trimEnd: a.duration,
                      gainDb: zeroGain ? 0 : DEFAULT_GAIN_DB,
                      fadeIn: 0,
                      fadeOut: 0,
                      looping: a.looping,
                      order: order++,
                      lastCompiledHash: null,
                      importedRef: a.reference,
                    })),
                  ],
                };
              }),
            };
          });
          // The variant compiles from YOUR new track - drop this pack's raw
          // copy at the original path from the bundle so it doesn't also
          // overwrite the file your FIRST track compiles to.
          if (bundle) {
            updateSettings((cur) => {
              const merged = { ...(cur.importedModExcludes ?? {}) };
              const extra = adds.map((x) => x.reference.replace(/\.vsnd$/, ".vsnd_c"));
              merged[source] = Array.from(
                new Set([...(merged[source] ?? excludedFiles), ...extra]),
              );
              return { importedModExcludes: merged };
            });
          }
        }
      }

      // Linked-entry collisions: same ref, another pack. Different audio means
      // the user imported an updated (or competing) mod - re-point the adopted
      // entry at this pack so compile extracts the NEW audio. A vanished old
      // cache also re-points (heals). Identical audio is left alone.
      let updatedAdopted = 0;
      if (adoptedCollisions.length > 0) {
        const changed: typeof adoptedCollisions = [];
        let nextA = 0;
        const workerA = async () => {
          while (nextA < adoptedCollisions.length) {
            const c = adoptedCollisions[nextA++];
            try {
              const newMp3 = await decodeStockApi(s.vpkHelperPath, source, c.reference);
              let same = false;
              try {
                const oldMp3 = await decodeStockApi(s.vpkHelperPath, c.oldVpk, c.reference);
                same = await filesIdentical(oldMp3, newMp3);
              } catch {
                /* old pack gone - treat as changed so the entry heals to this pack */
              }
              if (!same) changed.push(c);
            } catch {
              /* this pack's copy un-decodable - leave the entry alone */
            }
          }
        };
        await Promise.all(Array.from({ length: 3 }, () => workerA()));
        if (profileChanged()) return;
        updatedAdopted = changed.length;
        if (changed.length > 0) {
          const bySlot = new Map<string, Set<string>>();
          for (const c of changed) {
            const set = bySlot.get(c.slotId) ?? new Set<string>();
            set.add(c.reference);
            bySlot.set(c.slotId, set);
          }
          setProject((prev) =>
            prev
              ? {
                  ...prev,
                  events: prev.events.map((e) => {
                    const refsToSwap = bySlot.get(e.id);
                    if (!refsToSwap) return e;
                    return {
                      ...e,
                      adopted: e.adopted.map((a) =>
                        refsToSwap.has(a.reference) ? { ...a, sourceVpk: source } : a,
                      ),
                    };
                  }),
                }
              : prev,
          );
          // The old pack's raw copy at this path must not ship over the new
          // one in the combined build - exclude it from the old bundle.
          if (bundle) {
            updateSettings((cur) => {
              const merged = { ...(cur.importedModExcludes ?? {}) };
              for (const c of changed) {
                const rel = c.reference.replace(/\.vsnd$/, ".vsnd_c");
                merged[c.oldVpk] = Array.from(new Set([...(merged[c.oldVpk] ?? []), rel]));
              }
              return { importedModExcludes: merged };
            });
          }
        }
      }

      const exclNote =
        removedExcluded || skipped
          ? ` · skipped ${skipped + removedExcluded} excluded (${EXCLUDED_IMPORT_TERMS.join(", ")})`
          : "";
      const absorbNote = absorbed > 0 ? ` · ${absorbed} converted into your own tracks` : "";
      const replaceNote =
        autoReplaced > 0 ? ` · ${autoReplaced} original(s) auto-replaced (same name)` : "";
      const identical = Math.max(0, alreadyPresent - addedVariants - updatedAdopted);
      const dupNote = identical > 0 ? ` · ${identical} already in your project` : "";
      const variantNote =
        addedVariants > 0
          ? ` · ${addedVariants} added as "_2" variant(s) next to your existing track (same name, different sound)`
          : "";
      const adoptNote =
        updatedAdopted > 0
          ? ` · ${updatedAdopted} linked sound(s) updated to this pack's version`
          : "";
      if (adoptedRefs === 0 && addedVariants === 0 && updatedAdopted === 0 && alreadyPresent > 0) {
        push(
          "success",
          `Nothing new to add - all ${alreadyPresent} sound(s) from this pack are already in your project with identical audio (a previous import placed them)${exclNote}${iconNote}`,
        );
      } else {
        push(
          "success",
          `Import done - ${adoptedRefs} sound(s): ${counts.hero} hero, ${counts.item} item, ${counts.ui} UI, ${counts.sorted} sorted to tabs, ${counts.misc} misc, ${counts.folded} folded into existing${absorbNote}${replaceNote}${variantNote}${adoptNote}${dupNote}${exclNote}${iconNote}`,
        );
      }
      // Bundled with no attribution (GameBanana downloads arrive pre-linked):
      // remember it for the "who made this?" pass once the run is over.
      if (bundle && !settingsRef.current.importedModCredits?.[source]) {
        pendingAutoLink.current.push(source);
      }
    } catch (e) {
      push("error", `Import failed: ${e}`);
    } finally {
      // Queued multi-imports proceed only after this one fully commits -
      // overlapping applies would race the settings writes above.
      reviewClosed();
    }
  }

  // Convert an adopted entry into an editable mp3 song card.
  async function editAdopted(slotId: string, ref: string, vpk: string, label: string) {
    const s = settingsRef.current;
    try {
      const mp3 = await decodeStockApi(s.vpkHelperPath, vpk, ref);
      const info = await probeAudio(mp3, s.ffmpegPath || undefined);
      const sanitized = await sanitizeName(label);
      const newId = crypto.randomUUID();
      setProject((prev) => {
        if (!prev) return prev;
        const soundName = uniqueSoundName(sanitized, prev);
        const slot = prev.events.find((e) => e.id === slotId);
        const order = slot ? slot.songs.length : 0;
        const song: Song = {
          id: newId,
          label,
          sourceMp3: mp3,
          soundName,
          trimStart: 0,
          trimEnd: info.duration,
          gainDb: DEFAULT_GAIN_DB,
          fadeIn: 0,
          fadeOut: 0,
          looping:
          (slot?.eventName.endsWith(".Lp") || /_lp(_|\.|$)/i.test(slot?.stockEntry ?? "")) ??
          false,
          order,
          lastCompiledHash: null,
          importedRef: ref,
        };
        return {
          ...prev,
          events: prev.events.map((e) =>
            e.id === slotId
              ? {
                  ...e,
                  songs: [...e.songs, song],
                  adopted: e.adopted.filter((x) => x.reference !== ref),
                }
              : e,
          ),
        };
      });
      setExpandedSongs((m) => ({ ...m, [newId]: true })); // open it for editing
      push("success", `Now editing "${label}"`);
    } catch (e) {
      push("error", `Couldn't edit ${label}: ${e}`);
    }
  }

  // After a successful compile, stamp each song with its current hash so the
  // next compile can skip unchanged tracks (and the badge reads "Compiled").
  function markAllCompiled() {
    setProject((prev) =>
      prev
        ? {
            ...prev,
            events: prev.events.map((e) => ({
              ...e,
              songs: e.songs.map((s) => ({ ...s, lastCompiledHash: songHash(s) })),
            })),
            soundOverrides: (prev.soundOverrides ?? []).map((o) => ({
              ...o,
              lastCompiledHash: overrideHash(o),
            })),
            effectOverrides: (prev.effectOverrides ?? []).map((e) => ({
              ...e,
              lastCompiledHash: effectHash(e),
            })),
            posterOverrides: (prev.posterOverrides ?? []).map((p, _, all) => ({
              ...p,
              lastCompiledHash: posterHash(p, sheetSiblingsKey(all, p.sheetId)),
            })),
            heroTextures: (prev.heroTextures ?? []).map((t) => ({
              ...t,
              lastCompiledHash: heroTexHash(t),
            })),
            modTextureOverrides: (prev.modTextureOverrides ?? []).map((o) => ({
              ...o,
              lastCompiledHash: modTexHash(o),
            })),
          }
        : prev,
    );
  }

  // Loudness leveling: nudge EVERY track's + sound replacement's gain by delta
  // dB (clamped ±24). Changed items lose their compile stamp so they re-render.
  function bulkGain(delta: number) {
    const cur = projectRef.current;
    const touched =
      (cur?.events.reduce((n, e) => n + e.songs.length, 0) ?? 0) +
      (cur?.soundOverrides?.length ?? 0);
    if (touched === 0) return push("info", "No tracks or replacements to adjust");
    const clamp = (v: number) => Math.max(-24, Math.min(24, v + delta));
    setProject((prev) =>
      prev
        ? {
            ...prev,
            events: prev.events.map((e) => ({
              ...e,
              songs: e.songs.map((s) => ({
                ...s,
                gainDb: clamp(s.gainDb),
                lastCompiledHash: null,
              })),
            })),
            soundOverrides: (prev.soundOverrides ?? []).map((o) => ({
              ...o,
              gainDb: clamp(o.gainDb),
              lastCompiledHash: null,
            })),
          }
        : prev,
    );
    push("success", `Adjusted gain ${delta > 0 ? "+" : ""}${delta} dB on ${touched} item(s)`);
  }

  // Slot-targeted toggles (slots can share an event name, so key by slot id).
  function patchSlot(slotId: string, fn: (e: EventProject) => EventProject) {
    setProject((prev) =>
      prev
        ? { ...prev, events: prev.events.map((e) => (e.id === slotId ? fn(e) : e)) }
        : prev,
    );
  }

  function toggleEntry(slotId: string, ref: string) {
    patchSlot(slotId, (e) => ({
      ...e,
      excludedEntries: e.excludedEntries.includes(ref)
        ? e.excludedEntries.filter((r) => r !== ref)
        : [...e.excludedEntries, ref],
    }));
  }

  function removeEntry(slotId: string, ref: string) {
    patchSlot(slotId, (e) =>
      e.removedEntries.includes(ref)
        ? e
        : { ...e, removedEntries: [...e.removedEntries, ref] },
    );
  }

  // Replace a slot's event-attribute overrides (Sound settings section).
  function setSlotAttributes(slotId: string, attrs: AttributeOverride[]) {
    patchSlot(slotId, (e) => ({ ...e, attributeOverrides: attrs }));
  }

  function restoreEntry(slotId: string, ref: string) {
    patchSlot(slotId, (e) => ({
      ...e,
      removedEntries: e.removedEntries.filter((r) => r !== ref),
      excludedEntries: e.excludedEntries.filter((r) => r !== ref),
    }));
  }

  // Refresh the merge base from the live game pak and reconcile every slot
  // against the new patch:
  //  • re-decompiles ALL main soundevent files (music/world/ui) + any others the
  //    project references (hero/item files), so the fix looks through every sound
  //    event we could own — not only files that already have a slot;
  //  • re-pins each slot's stockEntry to the live first entry (kills drifted refs)
  //    WITHOUT touching the user's own songs/adopted entries — mods don't break;
  //  • detects slots whose event the patch DELETED: kept + flagged when they still
  //    hold your content, counted as cleaned when they were unused.
  // Returns the reconciled events + the refreshed vanillaRoot on success (so a
  // one-click "fix + recompile" builds its compile config from fresh data
  // instead of racing React state/settings), or null on failure.
  async function refreshVanilla(opts?: {
    helper?: string;
    pak?: string;
  }): Promise<{ events: EventProject[]; vanillaRoot: string } | null> {
    const proj = projectRef.current;
    const s = settingsRef.current;
    if (!proj) return null;
    // Allow freshly-detected values to be passed in directly (first-run setup
    // runs detect then refresh in one tick, before settingsRef has updated).
    const helper = opts?.helper ?? s.vpkHelperPath;
    const pak = opts?.pak ?? s.deadlockPak;
    try {
      // Sweep EVERY soundevents file in the pak so all sound events are
      // accounted for (the same file set the tabs' "All" lists show - see
      // sweepableSoundeventFiles for what's excluded and why). Falls back to
      // the main three files if the pak listing fails.
      let sweepFiles = sweepableSoundeventFiles([]);
      try {
        sweepFiles = sweepableSoundeventFiles(await listSoundeventFiles(helper, pak));
      } catch {
        /* pak listing is best-effort; the main files still sweep */
      }
      const relpaths = Array.from(
        new Set([...sweepFiles, ...proj.events.map((e) => e.eventsRelpath)]),
      );
      const res = await refreshVanillaApi(helper, pak, relpaths);
      // The game data changed — every cached roster/detail/browse is stale.
      clearDataCache();
      updateSettings({ vanillaRoot: res.vanillaRoot });
      const refreshedFiles = new Set(res.refreshed);

      const root = res.vanillaRoot.replace(/[/\\]+$/, "");
      const slots = proj.events.map((e) => ({
        eventsPath: `${root}/${e.eventsRelpath}`,
        eventName: e.eventName,
        arrayKey: e.arrayKey,
      }));
      const views = await readEventPools(slots);
      const map: Record<string, EventView> = {};
      proj.events.forEach((e, i) => {
        const v = views[i];
        if (v) map[e.id] = v;
      });

      // Reconcile every existing slot against the refreshed data.
      let corrected = 0; // drifted stock refs re-pinned
      let removedKept = 0; // event the patch deleted, but slot holds your content
      let removedUnused = 0; // event the patch deleted, slot was empty (safe)
      const removedNames: string[] = [];
      const reconciled: EventProject[] = [];
      for (const e of proj.events) {
        const view = map[e.id];
        // A null view means the event/array isn't in the file. Trust that as a
        // "removed by patch" signal ONLY when the file itself refreshed — a file
        // that failed to decompile also yields null, which is NOT a removal.
        // Soundstack-default slots have no array in vanilla BY DESIGN (the
        // compile creates it), so a missing array there means nothing.
        if (!view && refreshedFiles.has(e.eventsRelpath) && !e.stackDefault) {
          if (slotHasContent(e)) {
            removedKept++;
            removedNames.push(e.eventName);
            reconciled.push(e); // keep your content; compile just skips it
          } else if (isAutoSlot(e.id)) {
            removedUnused++; // drop a stale auto-discovered slot (nothing lost)
          } else {
            removedUnused++;
            reconciled.push(e); // keep curated default slots even when empty
          }
          continue;
        }
        // Re-pin the stock track to the live first entry (vanilla's first entry is
        // always the stock track). Leaves songs/adopted/exclusions untouched.
        const first = view?.entries?.[0];
        if (first && first !== e.stockEntry) {
          corrected++;
          reconciled.push({ ...e, stockEntry: first });
        } else {
          reconciled.push(e);
        }
      }

      // Auto-discover events a NEW patch added: enumerate every primary
      // vsnd_files event in the main files and diff against a stored baseline.
      // First run just seeds the baseline (no flood of ~300 stock events); later
      // runs route each new event to its home tab when the name/file family is
      // recognized, else into the "New / Unsorted" catch-all.
      let added = 0;
      const newAutoSlots: EventProject[] = [];
      let pendingBaseline: { knownSoundEvents: string[]; knownSweepFiles: string[] } | null =
        null;
      try {
        const discovered = await listEditableEvents(root, sweepFiles);
        const liveKeys = new Set(discovered.map((d) => `${d.eventsRelpath}::${d.eventName}`));
        const baseline = new Set(s.knownSoundEvents ?? []);
        const seeding = baseline.size === 0;
        // Files contributing to the baseline so far. On the full-pak sweep's
        // FIRST run (knownSweepFiles empty) unknown files seed silently — they
        // hold pre-existing stock events, and surfacing them would flood Misc
        // with hundreds of slots. After that, a file we've never swept means
        // the PATCH added it, so its events surface like any other new event.
        const baselineFiles = new Set(Array.from(baseline, (k) => k.split("::")[0]));
        const knownFiles = new Set(s.knownSweepFiles ?? []);
        // Events already represented by any slot (curated or auto) are never re-added.
        const slotted = new Set(reconciled.map((e) => `${e.eventsRelpath}::${e.eventName}`));
        if (!seeding) {
          for (const d of discovered) {
            const key = `${d.eventsRelpath}::${d.eventName}`;
            if (baseline.has(key) || slotted.has(key)) continue;
            const newPatchFile =
              knownFiles.size > 0 && !knownFiles.has(d.eventsRelpath);
            if (!baselineFiles.has(d.eventsRelpath) && !newPatchFile) continue;
            newAutoSlots.push({
              id: autoSlotId(d.eventsRelpath, d.eventName),
              group: routeGroupFor(d.eventsRelpath, d.eventName),
              side: eventLabel(d.eventName),
              eventName: d.eventName,
              arrayKey: "vsnd_files",
              stockEntry: d.stockEntry,
              vsndDurationMode: "auto",
              vsndDurationManual: null,
              songs: [],
              previousOwnedNames: [],
              excludedEntries: [],
              removedEntries: [],
              adopted: [],
              eventsRelpath: d.eventsRelpath,
            });
            slotted.add(key);
            added++;
          }
        }
        // Re-baseline to the current live set (so removed events drop out too,
        // and so a deleted auto slot doesn't keep re-appearing), and record
        // which files this sweep covered. Applied AFTER the project (with the
        // new slots) is persisted below — saving the baseline first would make
        // the new events permanently invisible if the app closed before the
        // debounced project autosave flushed.
        pendingBaseline = {
          knownSoundEvents: Array.from(liveKeys),
          knownSweepFiles: Array.from(new Set(sweepFiles)),
        };
        // Pool the new slots so they're immediately editable.
        if (newAutoSlots.length) {
          const newViews = await readEventPools(
            newAutoSlots.map((e) => ({
              eventsPath: `${root}/${e.eventsRelpath}`,
              eventName: e.eventName,
              arrayKey: e.arrayKey,
            })),
          );
          newAutoSlots.forEach((e, i) => {
            const v = newViews[i];
            if (v) map[e.id] = v;
          });
        }
        if (seeding) {
          push(
            "info",
            `Indexed ${liveKeys.size} game sound events - from the next patch on, brand-new events appear automatically under “New / Unsorted”.`,
          );
        }
      } catch (e) {
        // Discovery is best-effort; a failure must not break the core fix.
        push("error", `New-event discovery skipped: ${e}`);
      }

      const finalEvents = [...reconciled, ...newAutoSlots];
      setPools(map);
      // Merge into the CURRENT project rather than overwriting with the
      // snapshot-derived list: the fix runs for many seconds with the UI live,
      // so a slot the user edited mid-fix keeps their version (it only misses
      // this round's stock re-pin), slots created mid-fix survive, and a slot
      // the user deleted mid-fix stays deleted.
      const beforeById = new Map(proj.events.map((e) => [e.id, e]));
      const reconciledById = new Map(finalEvents.map((e) => [e.id, e]));
      setProject((prev) => {
        if (!prev) return prev;
        const next: EventProject[] = [];
        for (const p of prev.events) {
          const snap = beforeById.get(p.id);
          const rec = reconciledById.get(p.id);
          const untouched = !!snap && JSON.stringify(p) === JSON.stringify(snap);
          if (untouched) {
            if (rec) next.push(rec); // else: reconcile dropped it (removed by patch)
          } else {
            next.push(p); // edited or created while the fix ran - user wins
          }
        }
        const have = new Set(next.map((e) => e.id));
        for (const r of finalEvents) {
          // Append only genuinely new slots (discovery); ids the snapshot had
          // but prev lacks were deleted by the user mid-fix — leave them out.
          if (!have.has(r.id) && !beforeById.has(r.id)) next.push(r);
        }
        return { ...prev, events: next };
      });
      // Persist the project with the new slots FIRST, then commit the baseline
      // (see the pendingBaseline note above for why this order matters).
      const profileName = settingsRef.current.activeProfile;
      if (profileName) {
        await saveProfile(profileName, {
          project: { ...proj, events: finalEvents },
          importedMods: settingsRef.current.importedMods,
          compilePrefs: compilePrefsOf(settingsRef.current),
        });
      }
      if (pendingBaseline) updateSettings(pendingBaseline);

      const failNote = res.failed.length ? ` · ${res.failed.length} file(s) missing` : "";
      push(
        "success",
        `Fixed for patch: refreshed ${res.refreshed.length} file(s), re-pinned ${corrected} stock ref(s)` +
          (added ? ` · ${added} new event(s) → New/Unsorted` : "") +
          (removedUnused ? ` · cleaned ${removedUnused} removed unused event(s)` : "") +
          failNote,
      );
      if (removedKept > 0) {
        const shown = removedNames.slice(0, 4).join(", ");
        push(
          "info",
          `Heads up: ${removedKept} event(s) you've modded were removed in this patch (${shown}${removedNames.length > 4 ? "…" : ""}). Your tracks are kept, not deleted - they just won't apply until the event returns.`,
        );
      }
      // The tabs' "All" lists re-read the refreshed tree.
      setInventoryTick((t) => t + 1);
      return { events: finalEvents, vanillaRoot: root };
    } catch (e) {
      push("error", `Refresh failed: ${e}`);
      return null;
    }
  }

  // Best-effort auto-detect of tool/game paths; fills in what it finds.
  // `silent` = no toasts (the first-run auto-pass, where empty results are
  // expected and the wizard's checklist already shows the outcome).
  // `onlyEmpty` = never overwrite a path the user already has set - the
  // every-boot self-heal pass, so e.g. a downloaded-but-never-wired ffmpeg
  // gets picked up without stomping deliberate custom paths.
  async function autodetect(silent = false, onlyEmpty = false) {
    try {
      const d = await autodetectPaths();
      const s = settingsRef.current;
      const patch: Partial<typeof settings> = {};
      if (d.csdkRoot && !(onlyEmpty && s.csdkRoot)) patch.csdkRoot = d.csdkRoot;
      if (d.deadlockPak && !(onlyEmpty && s.deadlockPak)) patch.deadlockPak = d.deadlockPak;
      if (d.addonsDir && !(onlyEmpty && s.addonsDir)) patch.addonsDir = d.addonsDir;
      if (d.vpkHelper && !(onlyEmpty && s.vpkHelperPath)) patch.vpkHelperPath = d.vpkHelper;
      if (d.ffmpeg && d.ffmpeg !== "ffmpeg" && !(onlyEmpty && s.ffmpegPath))
        patch.ffmpegPath = d.ffmpeg;
      if (d.cs2Root && !(onlyEmpty && s.cs2Root)) patch.cs2Root = d.cs2Root;
      const found = Object.keys(patch).length;
      // Then repair what's wrong by KIND - a folder pasted where the
      // pak01_dir.vpk file belongs, a disk path in the addon-name box. The
      // corrected values are unambiguous, so they're applied, not just shown.
      const fixes = await setupFixes({ ...s, ...patch });
      Object.assign(patch, fixes.patch);
      if (Object.keys(patch).length > 0) updateSettings(patch);
      for (const note of fixes.notes) push("info", note);
      if (found > 0) {
        if (!silent) push("success", `Auto-detected ${found} path(s)`);
      } else if (!silent && fixes.notes.length === 0) {
        push("info", "Couldn't auto-detect any paths - set them manually");
      }
    } catch (e) {
      if (!silent) push("error", `Auto-detect failed: ${e}`);
    }
  }

  /** Validate the setup paths by kind (validate_setup) and collect the
   *  unambiguous corrections: the settings patch to apply plus a note per
   *  fix. Never touches a field the check accepts. Wrong-KIND paths are the
   *  top support case (a folder in the Game pak box makes every helper call
   *  fail with ".NET Access to the path is denied" and Refresh report
   *  "not in cache" for every file). */
  async function setupFixes(
    v: typeof settings,
  ): Promise<{ patch: Partial<typeof settings>; notes: string[] }> {
    const patch: Partial<typeof settings> = {};
    const notes: string[] = [];
    let res: SetupCheck | undefined;
    try {
      res = await validateSetup({
        csdkRoot: v.csdkRoot,
        addonName: v.addonName,
        vpkHelperPath: v.vpkHelperPath,
        deadlockPak: v.deadlockPak,
        addonsDir: v.addonsDir,
        soundFolder: v.soundFolder,
        vanillaRoot: v.vanillaRoot,
      });
    } catch {
      return { patch, notes };
    }
    if (!res) return { patch, notes };
    const take = (
      check: PathCheck | undefined,
      key: "vpkHelperPath" | "deadlockPak" | "addonsDir" | "addonName" | "soundFolder",
      label: string,
    ) => {
      if (!check || check.ok || !check.fix || check.fix === v[key]) return;
      patch[key] = check.fix;
      notes.push(`Fixed ${label}: ${check.reason ?? "wrong value"} → now ${check.fix}`);
    };
    take(res.vpkHelper, "vpkHelperPath", "VPK helper");
    take(res.deadlockPak, "deadlockPak", "Game pak");
    take(res.addonsDir, "addonsDir", "Addons folder");
    take(res.addonName, "addonName", "Addon name");
    take(res.soundFolder, "soundFolder", "Sound folder");
    return { patch, notes };
  }

  // First-run / one-click setup: detect tool+game paths, download the compile
  // tools when none exist (they're REQUIRED - nothing compiles without them,
  // so it's part of the automatic flow, not an optional extra click), then
  // pull the current game's music data in as the merge base — a new user is
  // ready to compile without typing any paths or supplying a ModFiles snapshot.
  async function runFirstSetup() {
    let helper = settingsRef.current.vpkHelperPath;
    let pak = settingsRef.current.deadlockPak;
    let csdk = settingsRef.current.csdkRoot;
    try {
      const d = await autodetectPaths();
      const patch: Partial<typeof settings> = {};
      if (d.csdkRoot) (patch.csdkRoot = d.csdkRoot), (csdk = d.csdkRoot);
      if (d.deadlockPak) (patch.deadlockPak = d.deadlockPak), (pak = d.deadlockPak);
      if (d.addonsDir) patch.addonsDir = d.addonsDir;
      if (d.vpkHelper) (patch.vpkHelperPath = d.vpkHelper), (helper = d.vpkHelper);
      if (d.ffmpeg && d.ffmpeg !== "ffmpeg") patch.ffmpegPath = d.ffmpeg;
      if (Object.keys(patch).length) updateSettings(patch);
      // Repair wrong-kind paths too (see setupFixes) - and use the repaired
      // pak/helper for the refresh below.
      const fixes = await setupFixes({ ...settingsRef.current, ...patch });
      if (Object.keys(fixes.patch).length) {
        updateSettings(fixes.patch);
        if (fixes.patch.deadlockPak) pak = fixes.patch.deadlockPak;
        if (fixes.patch.vpkHelperPath) helper = fixes.patch.vpkHelperPath;
      }
      for (const note of fixes.notes) push("info", note);
    } catch (e) {
      push("error", `Auto-detect failed: ${e}`);
    }
    // No compiler found anywhere? Download the tools bundle as part of setup.
    try {
      const compilerOk =
        !!csdk &&
        (await checkPaths([`${csdk}/game/bin_tools/win64/resourcecompiler.exe`]))[0] === true;
      if (!compilerOk) await downloadToolsBundle();
    } catch {
      /* downloadToolsBundle already toasts its own errors */
    }
    // Pull live game music data in as the merge base (fixes the need for a local
    // ModFiles snapshot + drifted stock refs). Uses the just-detected paths.
    await refreshVanilla({ helper, pak });
  }

  /** Read the live pools for just these slots (not the whole project) and
   *  merge them in; dynamic slots take the pool's first entry as their stock
   *  ref, like load() does for everything. */
  async function poolSlots(slots: EventProject[]) {
    if (!slots.length) return;
    const root = settingsRef.current.vanillaRoot.replace(/[/\\]+$/, "");
    const views = await readEventPools(
      slots.map((e) => ({
        eventsPath: `${root}/${e.eventsRelpath}`,
        eventName: e.eventName,
        arrayKey: e.arrayKey,
      })),
    );
    setPools((prev) => {
      const next = { ...prev };
      slots.forEach((e, i) => {
        const v = views[i];
        if (v) next[e.id] = v;
      });
      return next;
    });
    const stock = new Map<string, string>();
    slots.forEach((e, i) => {
      const first = views[i]?.entries?.[0];
      if (isDynamicSlot(e.id) && first && first !== e.stockEntry) stock.set(e.id, first);
    });
    if (stock.size) {
      setProject((prev) =>
        prev
          ? {
              ...prev,
              events: prev.events.map((e) =>
                stock.has(e.id) ? { ...e, stockEntry: stock.get(e.id)! } : e,
              ),
            }
          : prev,
      );
    }
  }

  // Decompile the given soundevents files into the vanilla merge base (once each),
  // so ability-sound pools can be read and merged. Points vanillaRoot at the
  // app-managed copy.
  /** Returns the (possibly refreshed) vanilla root, so callers that need to
   *  read it immediately don't race the async settings update. */
  async function ensureVanillaFiles(relpaths: string[]): Promise<string> {
    const s = settingsRef.current;
    const todo = relpaths.filter((r) => r && !ensuredFiles.current.has(r));
    if (todo.length === 0) return s.vanillaRoot;
    try {
      const res = await refreshVanillaApi(s.vpkHelperPath, s.deadlockPak, todo);
      todo.forEach((r) => ensuredFiles.current.add(r));
      if (res.vanillaRoot && res.vanillaRoot !== s.vanillaRoot) {
        updateSettings({ vanillaRoot: res.vanillaRoot });
      }
      return res.vanillaRoot || s.vanillaRoot;
    } catch (e) {
      push("error", `Couldn't load game sound data: ${e}`);
      return s.vanillaRoot;
    }
  }

  // Ensure project slots exist for an ability's sound events (created empty;
  // pruned on next launch if still empty). Lets the user add sounds to them.
  // Returns the updated project (with any new slots) so the caller can read pools
  // for them immediately — setProject alone is async, so a load() right after
  // would otherwise miss the just-added slots and they'd show no stock sound.
  function ensureAbilitySlots(codename: string, ability: HeroAbility): Project | null {
    const prev = projectRef.current;
    if (!prev) return null;
    const have = new Set(prev.events.map((e) => e.id));
    const add: EventProject[] = [];
    // Existing slots keep their content but take the card's CURRENT label
    // (a migrated legacy slot, or a vdata label Valve renamed).
    const relabel = new Map<string, string>();
    for (const snd of ability.sounds) {
      const id = heroAbilSlotId(codename, snd.eventName);
      if (have.has(id)) {
        const cur = prev.events.find((e) => e.id === id);
        if (cur && snd.label && cur.side !== snd.label) relabel.set(id, snd.label);
        continue;
      }
      add.push({
        id,
        group: "heroes",
        side: snd.label,
        eventName: snd.eventName,
        arrayKey: snd.arrayKey,
        stockEntry: "",
        vsndDurationMode: "auto",
        vsndDurationManual: null,
        songs: [],
        previousOwnedNames: [],
        excludedEntries: [],
        removedEntries: [],
        adopted: [],
        eventsRelpath: snd.eventsRelpath,
      });
    }
    if (!add.length && !relabel.size) return prev;
    const next = {
      ...prev,
      events: [
        ...prev.events.map((e) => (relabel.has(e.id) ? { ...e, side: relabel.get(e.id)! } : e)),
        ...add,
      ],
    };
    setProject(next);
    return next;
  }

  // Load a hero's abilities when selected; decompile its sound files into vanilla.
  useEffect(() => {
    setShowVoicelines(false);
    setVoicelines(null);
    setHeroSounds(null);
    if (!selectedHero) {
      setHeroAbilities(null);
      setSelectedAbility(null);
      return;
    }
    let cancelled = false;
    setHeroDetailLoading(true);
    setSelectedAbility(null);
    setHeroAbilities(null);
    (async () => {
      const s = settingsRef.current;
      try {
        const abilities = await heroDetailApi(
          s.vpkHelperPath,
          s.deadlockPak,
          selectedHero,
        );
        if (cancelled) return;
        setHeroAbilities(abilities);
        const relpaths = Array.from(
          new Set(abilities.flatMap((a) => a.sounds.map((x) => x.eventsRelpath))),
        );
        await ensureVanillaFiles(relpaths);
        if (!cancelled) void load();
      } catch (e) {
        if (!cancelled) push("error", `Couldn't load ${selectedHero}: ${e}`);
      } finally {
        if (!cancelled) setHeroDetailLoading(false);
      }
    })();
    return () => {
      cancelled = true;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [selectedHero]);

  // When an ability is opened, materialize its sound slots + read their pools.
  // load() is given the project that already includes the new slots so they get
  // their stock sound on the first open (not just after a later reload).
  useEffect(() => {
    if (!selectedHero || !selectedAbility || !heroAbilities) return;
    const ability = heroAbilities.find((a) => a.ability === selectedAbility);
    if (!ability) return;
    const next = ensureAbilitySlots(selectedHero, ability);
    void load(next ?? undefined);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [selectedHero, selectedAbility, heroAbilities]);

  // Load the selected hero's voicelines the first time the Voicelines view opens.
  useEffect(() => {
    if (!selectedHero || !showVoicelines || voicelines) return;
    let cancelled = false;
    setVoicelinesLoading(true);
    (async () => {
      const s = settingsRef.current;
      try {
        const lines = await heroVoicelinesApi(s.vpkHelperPath, s.deadlockPak, selectedHero);
        if (!cancelled) setVoicelines(lines);
      } catch (e) {
        if (!cancelled) push("error", `Couldn't load voicelines: ${e}`);
      } finally {
        if (!cancelled) setVoicelinesLoading(false);
      }
    })();
    return () => {
      cancelled = true;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [selectedHero, showVoicelines]);

  // Load the selected hero's non-VO sound set (gunfire/abilities/movement) for
  // the "More sounds" section. Cheap (one decompile + parse), cached per hero.
  useEffect(() => {
    if (!selectedHero) return;
    let cancelled = false;
    setHeroSoundsLoading(true);
    (async () => {
      const s = settingsRef.current;
      try {
        const list = await heroSoundsApi(s.vpkHelperPath, s.deadlockPak, selectedHero);
        if (!cancelled) setHeroSounds(list);
      } catch (e) {
        if (!cancelled) push("error", `Couldn't load hero sounds: ${e}`);
      } finally {
        if (!cancelled) setHeroSoundsLoading(false);
      }
    })();
    return () => {
      cancelled = true;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [selectedHero]);

  // Materialize a single voiceline's editor slot (lazy, on first expand) and
  // make sure its VO soundevents file is decompiled into the merge base.
  function ensureVoicelineSlot(codename: string, vl: VoiceLine): Project | null {
    const prev = projectRef.current;
    if (!prev) return null;
    const id = heroAbilSlotId(codename, vl.eventName);
    if (prev.events.some((e) => e.id === id)) return prev;
    const slot: EventProject = {
      id,
      group: "heroes",
      side: vl.label,
      eventName: vl.eventName,
      arrayKey: vl.arrayKey,
      stockEntry: "",
      vsndDurationMode: "auto",
      vsndDurationManual: null,
      songs: [],
      previousOwnedNames: [],
      excludedEntries: [],
      removedEntries: [],
      adopted: [],
      eventsRelpath: vl.eventsRelpath,
    };
    const next = { ...prev, events: [...prev.events, slot] };
    setProject(next);
    return next;
  }

  async function openVoiceline(vl: VoiceLine) {
    if (!selectedHero) return;
    await ensureVanillaFiles([vl.eventsRelpath]);
    const next = ensureVoicelineSlot(selectedHero, vl);
    void load(next ?? undefined);
  }

  // ---- "All sounds" rows + "Most used" pins ------------------------------

  /** The slot for one inventory row: an existing slot keyed by the same sound
   *  (curated / auto / import / earlier row) or a fresh `snd_` slot in the
   *  row's home tab. Returns the slot and whether it was just created. */
  function ensureSoundSlot(
    row: Omit<SoundRowView, "slotId" | "modded" | "pinned">,
    group: string,
  ): { slot: EventProject; created: boolean } | null {
    const prev = projectRef.current;
    if (!prev) return null;
    const existing = slotByKey.get(row.key) ?? prev.events.find((e) => slotKey(e) === row.key);
    if (existing) return { slot: existing, created: false };
    const pin = pins.get(row.key);
    const slot = makeSoundSlot(row, pin?.group ?? group, pin?.label ?? row.label, row.stockEntry);
    const next = { ...prev, events: [...prev.events, slot] };
    projectRef.current = next;
    setProject(next);
    return { slot, created: true };
  }

  /** Expand a row into its editor (materializing + pooling its slot). */
  async function openSoundRow(row: SoundRowView, group: string) {
    await ensureVanillaFiles([row.eventsRelpath]);
    const res = ensureSoundSlot(row, group);
    if (!res) return;
    setExpandedRows((prev) => new Set(prev).add(row.key));
    if (res.created || !pools[res.slot.id]) void poolSlots([res.slot]);
  }

  function closeSoundRow(key: string) {
    setExpandedRows((prev) => {
      const next = new Set(prev);
      next.delete(key);
      return next;
    });
  }

  /** Pin/unpin a sound in "Most used". Pinning a bare row also materializes
   *  its slot so it shows up in Most used right away. */
  function toggleSoundPin(
    key: string,
    group: string,
    label: string,
    row?: Omit<SoundRowView, "slotId" | "modded" | "pinned">,
  ) {
    const wasPinned = pins.has(key);
    updateSettings((prev) => togglePinPatch(prev.soundPins, key, group, label));
    if (!wasPinned && row && !slotByKey.has(key)) {
      const res = ensureSoundSlot(row, group);
      if (res?.created) void poolSlots([res.slot]);
    }
    push("success", wasPinned ? "Unpinned" : "Pinned to Most used");
  }

  /** Find-a-sound jump: open the sound's tab (All mode when it's a bare row)
   *  and scroll to it once the tab has rendered. */
  function jumpToSound(r: FinderRow) {
    const slot = slotByKey.get(r.key);
    const isPanel = !!slot && (!isSoundSlot(slot.id) || pins.has(r.key) || slotHasContent(slot));
    if (!isPanel) setShowAllFor(r.group, true);
    setRowQuery("");
    setActiveTab(r.group);
    setSoundFocus({ group: r.group, key: r.key });
  }
  useEffect(() => {
    if (!soundFocus || activeTab !== soundFocus.group) return;
    const slot = slotByKey.get(soundFocus.key);
    const isPanel = !!slot && (!isSoundSlot(slot.id) || pins.has(soundFocus.key) || slotHasContent(slot));
    if (!isPanel) {
      const row = inventoryRows.find((x) => x.key === soundFocus.key);
      if (!row) return; // inventory still loading - the effect re-runs when it lands
      if (!expandedRows.has(row.key))
        void openSoundRow({ ...row, slotId: slot?.id ?? null, modded: false, pinned: false }, soundFocus.group);
    }
    // Land after the tab's motion mount + the scroll-reset effect.
    const t = setTimeout(() => {
      const el = isPanel && slot ? panelEls.current[slot.id] : rowEls.current[soundFocus.key];
      el?.scrollIntoView({ behavior: "smooth", block: "center" });
      setSoundFocus(null);
    }, 120);
    return () => clearTimeout(t);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [soundFocus, activeTab, inventoryRows, slotByKey]);

  /** DEV BUILDS: fold the current pin set into the repo's shipped baseline. */
  async function saveShippedBaseline() {
    const doc = baselineDocument(pins, SIDEBAR_ORDER);
    try {
      const path = await writeSoundBaseline(JSON.stringify(doc, null, 2));
      // The shipped file now IS the effective set: local pins would only
      // double it. Vite reloads the JSON import on its own.
      updateSettings({ soundPins: {} });
      push("success", `Saved ${doc.entries.length} pinned sounds to soundBaseline.json - they ship as everyone's Most used (${path})`);
    } catch (e) {
      push("error", `Couldn't save the baseline: ${e}`);
    }
  }

  /** Bulk replace: ONE audio file into MANY voicelines at once. Each selected
   *  line gets its slot materialized, any existing custom track swapped for
   *  the file, and its stock clip disabled - so each one qualifies for the
   *  direct-replace shortcut (compiles at the stock path, no events-file
   *  edit). Returns true when it applied (the panel clears its selection). */
  async function bulkReplaceVoicelines(vls: VoiceLine[]): Promise<boolean> {
    const codename = selectedHero;
    if (!codename || vls.length === 0) return false;
    const file = await openDialog({
      multiple: false,
      filters: [{ name: "Audio", extensions: ["mp3", "wav", "flac", "ogg", "m4a", "aac"] }],
      title: `Replace ${vls.length} voiceline(s) with which audio file?`,
    });
    if (!file || Array.isArray(file)) return false;
    try {
      // If a slot ever falls back to a real merge, its VO events file must
      // exist in the merge base - ensure them all up front.
      await ensureVanillaFiles([...new Set(vls.map((v) => v.eventsRelpath))]);
      const ffmpegPath = settingsRef.current.ffmpegPath || undefined;
      const dur = (await probeAudio(file, ffmpegPath)).duration;
      const sanitized = await sanitizeName(baseName(file));
      const prev = projectRef.current;
      if (!prev) return false;
      // Reserve unique compile names up front - all N songs land in ONE
      // setProject pass, so uniqueSoundName's project scan can't see them.
      const taken = new Set(prev.events.flatMap((e) => e.songs.map((s) => s.soundName)));
      const nameFor = () => {
        let n = sanitized;
        let i = 2;
        while (taken.has(n)) n = `${sanitized}_${i++}`;
        taken.add(n);
        return n;
      };
      const byId = new Map(vls.map((v) => [heroAbilSlotId(codename, v.eventName), v]));
      const have = new Set(prev.events.map((e) => e.id));
      const newSlots: EventProject[] = [...byId.entries()]
        .filter(([id]) => !have.has(id))
        .map(([id, v]) => ({
          id,
          group: "heroes",
          side: v.label,
          eventName: v.eventName,
          arrayKey: v.arrayKey,
          stockEntry: "",
          vsndDurationMode: "auto" as const,
          vsndDurationManual: null,
          songs: [],
          previousOwnedNames: [],
          excludedEntries: [],
          removedEntries: [],
          adopted: [],
          eventsRelpath: v.eventsRelpath,
        }));
      const applyTo = (e: EventProject): EventProject => {
        const v = byId.get(e.id);
        if (!v) return e;
        const song: Song = {
          id: crypto.randomUUID(),
          label: baseName(file),
          soundName: nameFor(),
          sourceMp3: file,
          trimStart: 0,
          trimEnd: dur,
          gainDb: DEFAULT_GAIN_DB,
          fadeIn: 0,
          fadeOut: 0,
          looping: false,
          lastCompiledHash: null,
          order: 0,
        };
        const excluded =
          v.stockRef &&
          !e.excludedEntries.includes(v.stockRef) &&
          !e.removedEntries.includes(v.stockRef)
            ? [...e.excludedEntries, v.stockRef]
            : e.excludedEntries;
        // Replace, not stack: bulk apply swaps out any existing custom track.
        return { ...e, songs: [song], excludedEntries: excluded };
      };
      const next = { ...prev, events: [...prev.events.map(applyTo), ...newSlots.map(applyTo)] };
      setProject(next);
      void load(next);
      push("success", `Replaced ${vls.length} voiceline(s) with "${baseName(file)}"`);
      return true;
    } catch (e) {
      push("error", `Bulk replace failed: ${e}`);
      return false;
    }
  }

  /** Bulk silence: REMOVE the stock audio from many voicelines at once - the
   *  lines play nothing in game (any custom audio goes too). The kv3 merge
   *  deletes the stock refs from the shared events file; "Remove audio"
   *  reverts everything back to stock. */
  async function bulkSilenceVoicelines(vls: VoiceLine[]): Promise<boolean> {
    const codename = selectedHero;
    const prev = projectRef.current;
    if (!codename || !prev || vls.length === 0) return false;
    const withStock = vls.filter((v): v is VoiceLine & { stockRef: string } => !!v.stockRef);
    if (withStock.length === 0) {
      push("info", "The selected lines have no stock clip to remove");
      return true;
    }
    try {
      // Silencing edits the shared VO events file - its vanilla copy must
      // exist in the merge base.
      await ensureVanillaFiles([...new Set(withStock.map((v) => v.eventsRelpath))]);
      const byId = new Map(withStock.map((v) => [heroAbilSlotId(codename, v.eventName), v]));
      const have = new Set(prev.events.map((e) => e.id));
      const newSlots: EventProject[] = [...byId.entries()]
        .filter(([id]) => !have.has(id))
        .map(([id, v]) => ({
          id,
          group: "heroes",
          side: v.label,
          eventName: v.eventName,
          arrayKey: v.arrayKey,
          stockEntry: "",
          vsndDurationMode: "auto" as const,
          vsndDurationManual: null,
          songs: [],
          previousOwnedNames: [],
          excludedEntries: [],
          removedEntries: [],
          adopted: [],
          eventsRelpath: v.eventsRelpath,
        }));
      const applyTo = (e: EventProject): EventProject => {
        const v = byId.get(e.id);
        if (!v) return e;
        return {
          ...e,
          songs: [],
          excludedEntries: [],
          removedEntries: e.removedEntries.includes(v.stockRef)
            ? e.removedEntries
            : [...e.removedEntries, v.stockRef],
        };
      };
      const next = { ...prev, events: [...prev.events.map(applyTo), ...newSlots.map(applyTo)] };
      setProject(next);
      void load(next);
      push("success", `Silenced ${withStock.length} voiceline(s) - they play nothing in game now`);
      return true;
    } catch (e) {
      push("error", `Silencing failed: ${e}`);
      return false;
    }
  }

  /** Bulk revert: strip the custom audio (and the stock-clip exclusions that
   *  came with it) from many voicelines at once - the lines fall back to the
   *  stock clips. Emptied slots get pruned on the next launch. */
  async function bulkClearVoicelines(vls: VoiceLine[]): Promise<boolean> {
    const codename = selectedHero;
    const prev = projectRef.current;
    if (!codename || !prev || vls.length === 0) return false;
    const ids = new Set(vls.map((v) => heroAbilSlotId(codename, v.eventName)));
    let touched = 0;
    const next = {
      ...prev,
      events: prev.events.map((e) => {
        if (!ids.has(e.id) || !slotHasContent(e)) return e;
        touched++;
        return { ...e, songs: [], excludedEntries: [], removedEntries: [] };
      }),
    };
    if (touched === 0) {
      push("info", "Nothing to remove - the selected lines have no custom audio");
      return true;
    }
    setProject(next);
    void load(next);
    push("success", `Removed audio from ${touched} voiceline(s) - back to stock`);
    return true;
  }

  // Materialize an item's sound slots (created empty, pruned if unused). Returns
  // the updated project so the caller can pool the new slots immediately.
  function ensureItemSlots(itemName: string, sounds: HeroAbilitySound[]): Project | null {
    const prev = projectRef.current;
    if (!prev) return null;
    const have = new Set(prev.events.map((e) => e.id));
    const add: EventProject[] = [];
    for (const snd of sounds) {
      const id = itemSndSlotId(itemName, snd.eventName);
      if (have.has(id)) continue;
      add.push({
        id,
        group: ITEMS,
        side: snd.label,
        eventName: snd.eventName,
        arrayKey: snd.arrayKey,
        stockEntry: "",
        vsndDurationMode: "auto",
        vsndDurationManual: null,
        songs: [],
        previousOwnedNames: [],
        excludedEntries: [],
        removedEntries: [],
        adopted: [],
        eventsRelpath: snd.eventsRelpath,
      });
    }
    if (!add.length) return prev;
    const next = { ...prev, events: [...prev.events, ...add] };
    setProject(next);
    return next;
  }

  // Load a selected item's sounds, decompile their files into vanilla, and
  // materialize the slots (all sounds shown at once — no sub-abilities).
  useEffect(() => {
    if (!selectedItem) {
      setItemSounds(null);
      return;
    }
    let cancelled = false;
    setItemDetailLoading(true);
    setItemSounds(null);
    (async () => {
      const s = settingsRef.current;
      try {
        const sounds = await itemDetailApi(s.vpkHelperPath, s.deadlockPak, selectedItem.name);
        if (cancelled) return;
        setItemSounds(sounds);
        const relpaths = Array.from(new Set(sounds.map((x) => x.eventsRelpath)));
        await ensureVanillaFiles(relpaths);
        if (cancelled) return;
        const next = ensureItemSlots(selectedItem.name, sounds);
        void load(next ?? undefined);
      } catch (e) {
        if (!cancelled) push("error", `Couldn't load ${selectedItem.displayName}: ${e}`);
      } finally {
        if (!cancelled) setItemDetailLoading(false);
      }
    })();
    return () => {
      cancelled = true;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [selectedItem]);

  // Load the selected item's particle effects (for "open in viewer"). Skipped
  // unless the experimental Effects feature is on (the UI is hidden otherwise).
  useEffect(() => {
    if (!selectedItem || !settings.experimentalEffects) {
      setItemFx(null);
      return;
    }
    let cancelled = false;
    setItemFx(null);
    const s = settingsRef.current;
    itemParticles(s.vpkHelperPath, s.deadlockPak, selectedItem.name)
      .then((fx) => !cancelled && setItemFx(fx))
      .catch(() => !cancelled && setItemFx([]));
    return () => {
      cancelled = true;
    };
  }, [selectedItem, settings.experimentalEffects]);

  // Set a custom icon for an item: scale to the icon's native size on compile.
  async function setItemIcon(item: ItemCard, imagePath: string) {
    if (!item.iconInternal) {
      push("error", `No icon target for ${item.displayName}`);
      return;
    }
    const size = item.iconPath
      ? await imageNaturalSize(convertFileSrc(item.iconPath))
      : { w: 200, h: 200 };
    const id = `icon_${item.name}`;
    setProject((prev) => {
      if (!prev) return prev;
      // Keep any hue the user already dialed in when they swap the image.
      const prevHue = (prev.iconMods ?? []).find((m) => m.id === id)?.hue ?? 0;
      const mods = (prev.iconMods ?? []).filter((m) => m.id !== id);
      mods.push({
        id,
        name: item.displayName,
        targetVtexc: item.iconInternal!,
        sourceImage: imagePath,
        width: size.w,
        height: size.h,
        hue: prevHue,
      });
      return { ...prev, iconMods: mods };
    });
    push("success", `Custom icon set for ${item.displayName} - compile to apply`);
  }

  // Tick/untick an item's custom icon: kept in the project, excluded from the
  // compile when off (and the base icon shows again in previews).
  function toggleItemIconEnabled(itemName: string) {
    const id = `icon_${itemName}`;
    setProject((prev) =>
      prev
        ? {
            ...prev,
            iconMods: (prev.iconMods ?? []).map((m) =>
              m.id === id ? { ...m, enabled: m.enabled === false } : m,
            ),
          }
        : prev,
    );
  }

  // Live-adjust the hue of an item's custom icon (no-op if no icon is set yet).
  function setItemHue(itemName: string, hue: number) {
    const id = `icon_${itemName}`;
    setProject((prev) =>
      prev
        ? {
            ...prev,
            iconMods: (prev.iconMods ?? []).map((m) => (m.id === id ? { ...m, hue } : m)),
          }
        : prev,
    );
  }

  function removeItemIcon(itemName: string) {
    const id = `icon_${itemName}`;
    setProject((prev) =>
      prev ? { ...prev, iconMods: (prev.iconMods ?? []).filter((m) => m.id !== id) } : prev,
    );
  }

  // Click-to-pick an image file for the selected item's icon.
  async function pickItemIcon(item: ItemCard) {
    try {
      const sel = await openDialog({
        multiple: false,
        filters: [{ name: "Image", extensions: ["png", "jpg", "jpeg", "webp", "bmp"] }],
      });
      if (typeof sel === "string") await setItemIcon(item, sel);
    } catch (e) {
      push("error", `Couldn't pick image: ${e}`);
    }
  }

  // ---- Loose-file sound overrides (Replace Sounds tab) --------------------
  const AUDIO_PICK = [
    { name: "Audio", extensions: ["mp3", "wav", "flac", "ogg", "m4a", "aac"] },
  ];

  async function pickAudioFile(): Promise<string | null> {
    const sel = await openDialog({ multiple: false, filters: AUDIO_PICK });
    return typeof sel === "string" ? sel : null;
  }

  async function audioDuration(path: string): Promise<number> {
    try {
      return (await probeAudio(path, settings.ffmpegPath || undefined)).duration;
    } catch {
      return 0;
    }
  }

  // Start a replacement for a game sound: pick audio, create the override.
  /** One audio file onto MANY slots at once: swaps each selected slot's
   *  custom tracks for the picked file. Stock sounds are untouched - each
   *  card's "replace" toggle still owns those. */
  async function bulkReplaceSlots(ids: string[]): Promise<boolean> {
    const prev = projectRef.current;
    if (!prev || ids.length === 0) return false;
    try {
      const file = await pickAudioFile();
      if (!file) return false;
      const dur = await audioDuration(file);
      const sanitized = await sanitizeName(baseName(file));
      // Compile names must be unique across the project; reserve up front
      // since all N songs land in one setProject pass.
      const taken = new Set(prev.events.flatMap((e) => e.songs.map((s) => s.soundName)));
      const nameFor = () => {
        let n = sanitized;
        let i = 2;
        while (taken.has(n)) n = `${sanitized}_${i++}`;
        taken.add(n);
        return n;
      };
      const targets = new Set(ids);
      const next = {
        ...prev,
        events: prev.events.map((e) => {
          if (!targets.has(e.id)) return e;
          const song: Song = {
            id: crypto.randomUUID(),
            label: baseName(file),
            soundName: nameFor(),
            sourceMp3: file,
            trimStart: 0,
            trimEnd: dur,
            gainDb: DEFAULT_GAIN_DB,
            fadeIn: 0,
            fadeOut: 0,
            looping: false,
            lastCompiledHash: null,
            order: 0,
          };
          // Replace, not stack - the point of the bulk is "make these all
          // play this".
          return { ...e, songs: [song] };
        }),
      };
      setProject(next);
      void load(next);
      push("success", `"${baseName(file)}" set on ${ids.length} slot(s)`);
      return true;
    } catch (e) {
      push("error", `Bulk replace failed: ${e}`);
      return false;
    }
  }

  /** One audio file onto MANY sounds at once: pick the file once, then set
   *  a replacement for every ticked sound. Returns true when applied (the
   *  browser clears its selection then). */
  async function replaceSoundsWithOne(references: string[]): Promise<boolean> {
    if (references.length === 0) return false;
    try {
      const sel = await pickAudioFile();
      if (!sel) return false;
      const dur = await audioDuration(sel);
      const name = baseName(sel);
      setProject((prev) => {
        if (!prev) return prev;
        const targets = new Set(references);
        const list = (prev.soundOverrides ?? []).filter((o) => !targets.has(o.targetRef));
        for (const reference of references) {
          list.push({
            id: `snd_${reference.replace(/[^a-z0-9]+/gi, "_").toLowerCase()}`,
            targetRef: reference,
            // No per-sound label here (the browser knows them) - the file
            // name reads better in the overrides list than a raw path.
            label: reference.split("/").pop() ?? reference,
            sourceAudio: sel,
            trimStart: 0,
            trimEnd: dur || 0,
            gainDb: 0,
            fadeIn: 0,
            fadeOut: 0,
            // Same looping rule as the single replace: `_lp` sounds must
            // keep looping or the ambience cuts out after one play.
            looping: /_lp(_|\.|$)/i.test(reference),
            lastCompiledHash: null,
          });
        }
        return { ...prev, soundOverrides: list };
      });
      push("success", `"${name}" set on ${references.length} sound(s) - compile to apply`);
      return true;
    } catch (e) {
      push("error", `Couldn't pick audio: ${e}`);
      return false;
    }
  }

  async function replaceSound(reference: string, label: string) {
    try {
      const sel = await pickAudioFile();
      if (!sel) return;
      const dur = await audioDuration(sel);
      const id = `snd_${reference.replace(/[^a-z0-9]+/gi, "_").toLowerCase()}`;
      // Valve's looping sounds carry an `_lp` marker in the file name (they
      // compile with a loop block) — replacing one should loop by default or
      // the ambience/engine/whatever cuts out after one play.
      const looping = /_lp(_|\.|$)/i.test(reference);
      setProject((prev) => {
        if (!prev) return prev;
        const list = (prev.soundOverrides ?? []).filter((o) => o.targetRef !== reference);
        list.push({
          id,
          targetRef: reference,
          label,
          sourceAudio: sel,
          trimStart: 0,
          trimEnd: dur || 0,
          gainDb: 0,
          fadeIn: 0,
          fadeOut: 0,
          looping,
          lastCompiledHash: null,
        });
        return { ...prev, soundOverrides: list };
      });
      push("success", `Replacement set for ${label} - compile to apply`);
    } catch (e) {
      push("error", `Couldn't pick audio: ${e}`);
    }
  }

  function updateOverride(id: string, patch: Partial<SoundOverride>) {
    setProject((prev) =>
      prev
        ? {
            ...prev,
            soundOverrides: (prev.soundOverrides ?? []).map((o) =>
              o.id === id ? { ...o, ...patch, lastCompiledHash: null } : o,
            ),
          }
        : prev,
    );
  }

  function removeOverrideByRef(reference: string) {
    setProject((prev) =>
      prev
        ? {
            ...prev,
            soundOverrides: (prev.soundOverrides ?? []).filter((o) => o.targetRef !== reference),
          }
        : prev,
    );
  }

  // Swap the source audio file for an existing override.
  async function pickOverrideFile(o: SoundOverride) {
    try {
      const sel = await pickAudioFile();
      if (!sel) return;
      const dur = await audioDuration(sel);
      updateOverride(o.id, { sourceAudio: sel, trimStart: 0, trimEnd: dur || o.trimEnd });
    } catch (e) {
      push("error", `Couldn't pick audio: ${e}`);
    }
  }

  // ---- VFX recolor overrides (Effects tab) --------------------------------
  function addEffectOverride(reference: string, label: string) {
    const id = `fx_${reference.replace(/[^a-z0-9]+/gi, "_").toLowerCase()}`;
    setProject((prev) => {
      if (!prev) return prev;
      if ((prev.effectOverrides ?? []).some((e) => e.targetRef === reference)) return prev;
      return {
        ...prev,
        effectOverrides: [
          ...(prev.effectOverrides ?? []),
          { id, targetRef: reference, label, hue: 0, saturation: 1, mode: "static", lastCompiledHash: null },
        ],
      };
    });
  }

  function updateEffectOverride(reference: string, patch: Partial<EffectOverride>) {
    setProject((prev) =>
      prev
        ? {
            ...prev,
            effectOverrides: (prev.effectOverrides ?? []).map((e) =>
              e.targetRef === reference ? { ...e, ...patch, lastCompiledHash: null } : e,
            ),
          }
        : prev,
    );
  }

  function removeEffectOverride(reference: string) {
    setProject((prev) =>
      prev
        ? { ...prev, effectOverrides: (prev.effectOverrides ?? []).filter((e) => e.targetRef !== reference) }
        : prev,
    );
  }

  // Posters tab: upsert / patch / remove one poster-art replacement.
  function addPosterOverride(ov: PosterOverride) {
    setProject((prev) =>
      prev
        ? {
            ...prev,
            posterOverrides: [...(prev.posterOverrides ?? []).filter((p) => p.id !== ov.id), ov],
          }
        : prev,
    );
  }

  function updatePosterOverride(id: string, patch: Partial<PosterOverride>) {
    setProject((prev) =>
      prev
        ? {
            ...prev,
            posterOverrides: (prev.posterOverrides ?? []).map((p) =>
              p.id === id ? { ...p, ...patch, lastCompiledHash: null } : p,
            ),
          }
        : prev,
    );
  }

  function removePosterOverride(id: string) {
    setProject((prev) =>
      prev
        ? { ...prev, posterOverrides: (prev.posterOverrides ?? []).filter((p) => p.id !== id) }
        : prev,
    );
  }

  // Gameplay config (Custom Server tab): upsert/clear one ability-property edit.
  function setVdataOverride(abilityKey: string, propKey: string, value: string) {
    setProject((prev) => {
      if (!prev) return prev;
      const list = prev.vdataOverrides ?? [];
      const idx = list.findIndex((o) => o.abilityKey === abilityKey && o.propKey === propKey);
      const next = idx >= 0 ? list.map((o, i) => (i === idx ? { ...o, value } : o)) : [...list, { abilityKey, propKey, value }];
      return { ...prev, vdataOverrides: next };
    });
  }

  function clearVdataOverride(abilityKey: string, propKey: string) {
    setProject((prev) =>
      prev
        ? {
            ...prev,
            vdataOverrides: (prev.vdataOverrides ?? []).filter(
              (o) => !(o.abilityKey === abilityKey && o.propKey === propKey),
            ),
          }
        : prev,
    );
  }

  // Global match-wide stats (Custom Server → Global): upsert/clear by field key.
  function setGlobalOverride(key: string, value: string) {
    setProject((prev) => {
      if (!prev) return prev;
      const list = prev.globalOverrides ?? [];
      const idx = list.findIndex((o) => o.key === key);
      const next = idx >= 0 ? list.map((o, i) => (i === idx ? { ...o, value } : o)) : [...list, { key, value }];
      return { ...prev, globalOverrides: next };
    });
  }

  function clearGlobalOverride(key: string) {
    setProject((prev) =>
      prev ? { ...prev, globalOverrides: (prev.globalOverrides ?? []).filter((o) => o.key !== key) } : prev,
    );
  }

  // World entities (Custom Server → Minions/Boxes/Powerups): upsert/clear by
  // (file, entity, field).
  function setWorldOverride(file: string, entity: string, field: string, value: string) {
    setProject((prev) => {
      if (!prev) return prev;
      const list = prev.worldOverrides ?? [];
      const idx = list.findIndex((o) => o.file === file && o.entity === entity && o.field === field);
      const next = idx >= 0 ? list.map((o, i) => (i === idx ? { ...o, value } : o)) : [...list, { file, entity, field, value }];
      return { ...prev, worldOverrides: next };
    });
  }

  function clearWorldOverride(file: string, entity: string, field: string) {
    setProject((prev) =>
      prev
        ? {
            ...prev,
            worldOverrides: (prev.worldOverrides ?? []).filter(
              (o) => !(o.file === file && o.entity === entity && o.field === field),
            ),
          }
        : prev,
    );
  }

  // Randomize EVERY gameplay number (abilities, items, global). Replaces all
  // current gameplay edits and auto-enables the include-in-build toggle.
  const [randomizing, setRandomizing] = useState(false);
  async function randomizeGameplay(temperature = 0.5) {
    if (!settings.vpkHelperPath || !settings.deadlockPak) {
      push("error", "Set the VPK helper and game pak in Setup first");
      return;
    }
    setRandomizing(true);
    try {
      // Snapshot what the roll replaces so the toast's Undo can restore it.
      const before = projectRef.current
        ? {
            vdata: projectRef.current.vdataOverrides ?? [],
            global: projectRef.current.globalOverrides ?? [],
            world: projectRef.current.worldOverrides ?? [],
          }
        : null;
      const hadGameplay = settingsRef.current.includeGameplay;
      const rolled = await randomizeConfig(settings.vpkHelperPath, settings.deadlockPak, temperature, settings.randomizer);
      setProject((prev) =>
        prev ? { ...prev, vdataOverrides: rolled.vdata, globalOverrides: rolled.global, worldOverrides: rolled.world } : prev,
      );
      updateSettings({ includeGameplay: true });
      const n = rolled.vdata.length + rolled.global.length + rolled.world.length;
      push(
        "success",
        `Randomized ${n} values${hadGameplay ? "" : " - include-in-build turned ON"}`,
        before
          ? {
              label: "Undo",
              onClick: () => {
                setProject((prev) =>
                  prev
                    ? {
                        ...prev,
                        vdataOverrides: before.vdata,
                        globalOverrides: before.global,
                        worldOverrides: before.world,
                      }
                    : prev,
                );
                if (!hadGameplay) updateSettings({ includeGameplay: false });
              },
            }
          : undefined,
      );
    } catch (e) {
      push("error", `Randomize failed: ${e}`);
    } finally {
      setRandomizing(false);
    }
  }

  // Clear all gameplay + global edits (back to vanilla). Also clears the
  // per-entity/category exclusion keys - they describe edits that no longer
  // exist, and leftovers would silently drop the NEXT edit of the same thing.
  function resetGameplay() {
    setProject((prev) => (prev ? { ...prev, vdataOverrides: [], globalOverrides: [], worldOverrides: [] } : prev));
    updateSettings({ excludedConfigKeys: [] });
    push("info", "Gameplay config reset to default");
  }

  // "Open in real viewer": launch VRF's Source2Viewer on the particle (extracted
  // from the pak). Needs the viewer path set in Setup.
  async function openEffectInViewer(reference: string) {
    const viewer = settings.source2ViewerPath;
    if (!viewer) {
      push("info", "Set the Source2Viewer path in Setup to open effects in the real viewer.");
      return;
    }
    try {
      await openInViewer(viewer, settings.vpkHelperPath, settings.deadlockPak, reference);
    } catch (e) {
      push("error", `Couldn't open viewer: ${e}`);
    }
  }

  // Slot multi-select ("one file onto many slots") - session-scoped.
  const [slotSelectMode, setSlotSelectMode] = useState(false);
  const [slotSel, setSlotSel] = useState<Set<string>>(new Set());
  const toggleSlotSel = (id: string) =>
    setSlotSel((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });

  // Most used = every slot in the tab except lazily materialized `snd_` ones
  // that are neither pinned nor carry content. All = those panels plus one
  // compact row per remaining inventory sound the tab covers (an expanded row
  // stays a row until closed, then joins the grid).
  const tabSlots = (project?.events ?? []).filter((e) => e.group === activeTab);
  const mostUsedSlot = (e: EventProject) =>
    !isSoundSlot(e.id) || pins.has(slotKey(e)) || slotHasContent(e);
  const tabShowAll = !!showAll[activeTab] && !modifiedOnly;
  const panelSlots = tabSlots.filter(
    (e) =>
      (!modifiedOnly || slotHasContent(e)) &&
      mostUsedSlot(e) &&
      !(tabShowAll && expandedRows.has(slotKey(e))),
  );
  const panelKeys = new Set(panelSlots.map(slotKey));
  const extraRows = inventoryRows.filter((r) => {
    if (rowGroups.get(r.key) !== activeTab || panelKeys.has(r.key)) return false;
    const slot = slotByKey.get(r.key);
    // A slot that lives in ANOTHER tab (moved, or pinned elsewhere) is that
    // tab's; a Most-used slot here is already a panel.
    return !slot || (slot.group === activeTab && !mostUsedSlot(slot)) || expandedRows.has(r.key);
  });
  const rowMatches = (r: { label: string; eventName: string; eventsRelpath: string; stockEntry: string }) => {
    const q = rowQuery.trim().toLowerCase();
    if (!q) return true;
    const hay = `${r.label} ${r.eventName} ${r.eventsRelpath} ${r.stockEntry.split("/").pop() ?? ""}`.toLowerCase();
    return q.split(/\s+/).every((t) => hay.includes(t));
  };
  const tabRows: SoundRowView[] = tabShowAll
    ? extraRows.filter(rowMatches).map((r) => {
        const slot = slotByKey.get(r.key);
        return {
          ...r,
          slotId: slot?.id ?? null,
          modded: !!slot && slotHasContent(slot),
          pinned: pins.has(r.key),
        };
      })
    : [];
  const showSoundToggle =
    soundTabOpen && !modifiedOnly && (extraRows.length > 0 || tabShowAll || inventory.loading);
  // Find-a-sound searches every inventory row plus every slot that isn't a
  // hero/item drill-in (curated names included).
  const finderRows: FinderRow[] = useMemo(() => {
    if (activeTab !== UNSORTED) return [];
    const seen = new Set<string>();
    const out: FinderRow[] = [];
    for (const e of project?.events ?? []) {
      if (e.group === "heroes" || e.group === ITEMS) continue;
      const key = slotKey(e);
      seen.add(key);
      out.push({
        key,
        group: e.group,
        label: soundRowLabel(e.eventName, e.arrayKey || "vsnd_files"),
        slotLabel: e.side,
        eventName: e.eventName,
        eventsRelpath: e.eventsRelpath,
        arrayKey: e.arrayKey || "vsnd_files",
        stockEntry: e.stockEntry,
        modded: slotHasContent(e),
      });
    }
    for (const r of inventoryRows) {
      if (seen.has(r.key)) continue;
      out.push({ ...r, group: rowGroups.get(r.key) ?? UNSORTED, modded: false });
    }
    return out;
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [activeTab, project?.events, inventoryRows, rowGroups]);
  const songCount = (project?.events ?? []).reduce((n, e) => n + e.songs.length, 0);

  /** Whether a tab carries any of the user's changes (drives "modified only"). */
  const groupModified = (g: string): boolean => {
    const p = project;
    if (!p) return false;
    if (g === MOD_COMBINER) return settings.importedMods.length > 0;
    if (g === REPLACE_SOUNDS) return (p.soundOverrides ?? []).length > 0;
    if (g === EFFECTS) return (p.effectOverrides ?? []).length > 0;
    if (g === POSTERS) return (p.posterOverrides ?? []).length > 0;
    if (g === ANIMATED_ART)
      return liveDynpaints(p.dynpaints ?? []).some((d) => d.enabled !== false && !!d.sourceMedia);
    if (g === CURSORS)
      return (p.cursors ?? []).some((c) => c.enabled !== false && !!c.sourceImage);
    if (g === JUMPSCARES) return (p.digimod?.scares ?? []).length > 0;
    if (g === DEATH_MEDIA) return (p.digimod?.deaths ?? []).length > 0;
    if (g === ABILITY_MISSES) return (p.digimod?.misses ?? []).length > 0;
    if (g === CUSTOM_SERVER)
      return (
        (p.vdataOverrides ?? []).length > 0 ||
        (p.globalOverrides ?? []).length > 0 ||
        (p.worldOverrides ?? []).length > 0
      );
    if (g === ITEMS)
      return (
        (p.iconMods ?? []).length > 0 ||
        p.events.some((e) => e.id.startsWith(ITEM_SLOT_PREFIX) && slotHasContent(e))
      );
    return p.events.some((e) => e.group === g && slotHasContent(e));
  };

  /** Grid filters for "modified only": which heroes / items carry changes. */
  const heroModified = (codename: string): boolean =>
    (project?.events ?? []).some(
      (e) => e.id.startsWith(`${HERO_SLOT_PREFIX}${codename}_`) && slotHasContent(e),
    );
  const itemModified = (name: string): boolean =>
    (project?.iconMods ?? []).some((m) => m.id === `icon_${name}`) ||
    (project?.events ?? []).some(
      (e) => e.id.startsWith(`${ITEM_SLOT_PREFIX}${name}_`) && slotHasContent(e),
    );

  // Manual override for the routing heuristics: move an auto/import slot to a
  // different tab. Slot ids never encode the group, so everything (songs,
  // adopted entries, exclusions) moves with it.
  function moveSlotToTab(slotId: string, group: string) {
    const slot = projectRef.current?.events.find((e) => e.id === slotId);
    setProject((prev) =>
      prev
        ? { ...prev, events: prev.events.map((e) => (e.id === slotId ? { ...e, group } : e)) }
        : prev,
    );
    // A pinned sound's pin records its tab: keep it in step so the next load
    // re-injects the slot where the user put it.
    if (slot) {
      const patch = movePinPatch(settingsRef.current.soundPins, slotKey(slot), group);
      if (patch) updateSettings(patch);
    }
    push("success", `Moved to ${TAB_LABELS[group] ?? group}`);
  }

  // "Add from your PC": the add split-button's left half - file picker into
  // the slot (same path as dropping the files on it).
  async function addSlotFiles(slotId: string) {
    const sel = await openDialog({
      multiple: true,
      title: "Add which audio file(s)?",
      filters: [
        { name: "Audio", extensions: ["mp3", "wav", "flac", "ogg", "m4a", "aac"] },
      ],
    });
    if (!sel) return;
    for (const p of Array.isArray(sel) ? sel : [sel]) void addSong(slotId, p);
  }

  // Audio dropped on an OPEN song card: mix in as timeline layers of that
  // track (events/pools untouched - layers bake into the one rendered file).
  function addLayersToSong(songId: string, paths: string[]) {
    const proj = projectRef.current;
    const song = proj?.events
      .flatMap((ev) => ev.songs)
      .find((s) => s.id === songId);
    if (!song) return;
    const added: SongLayer[] = paths.map((f) => ({
      id: crypto.randomUUID(),
      sourceAudio: f,
      gainDb: 0,
      offset: 0,
      trimStart: 0,
      trimEnd: 0,
    }));
    setProject((prev) =>
      prev
        ? {
            ...prev,
            events: prev.events.map((ev) => ({
              ...ev,
              songs: ev.songs.map((s) =>
                s.id === songId ? { ...s, layers: [...(s.layers ?? []), ...added] } : s,
              ),
            })),
          }
        : prev,
    );
    push(
      "success",
      `Added ${added.length} layer${added.length > 1 ? "s" : ""} to "${song.label || song.soundName}" - they play together`,
    );
  }

  // The split-button's right half: jump to GameBanana searching for this
  // sound - locked to the site's dedicated Sounds section (it's a sound slot,
  // so skins/HUDs are never what you want). Hero/item names are the reliable
  // search handles; other slots fall back to their tab's name.
  function findSoundOnline(ev: EventProject) {
    const q =
      ev.group === "heroes" && selectedHeroInfo
        ? selectedHeroInfo.displayName
        : ev.group === ITEMS && selectedItem
          ? selectedItem.displayName
          : ev.group === UNSORTED
            ? "" // no useful handle - browse the whole Sounds section
            : (TAB_LABELS[ev.group] ?? ev.group);
    setGbSeed({ query: q, sounds: true, slotId: ev.id, slotLabel: ev.side });
    setGbReturn(activeTab);
    setActiveTab(GAMEBANANA);
  }

  // Add picked slot-mode sounds as tracks (each pick already knows its slot).
  async function addPickedSounds(picks: { slotId: string; path: string }[], modName: string) {
    let added = 0;
    for (const p of picks) {
      // Decoded files carry a "00_" index prefix - strip it from the label so
      // a stock-named replacement still triggers the exact-name auto-replace.
      await addSong(p.slotId, p.path, { label: baseName(p.path).replace(/^\d+_/, "") });
      added++;
    }
    if (added > 0) {
      push(
        "success",
        `Added ${added} sound${added > 1 ? "s" : ""} from "${modName}" - credit the author if you release this`,
      );
      setActiveTab(gbReturn);
    }
  }

  // The picker's "Install the whole mod": hand the vpk(s) to the normal import
  // flow instead - review, bundling, event routing and credits all come along,
  // and nothing the mod ships is dropped.
  function installWholeModFromPick() {
    const pick = slotPick;
    if (!pick) return;
    setSlotPick(null);
    setActiveTab(gbReturn);
    if (pick.vpks.length === 1) {
      void startPackImport(pick.vpks[0]);
    } else {
      const cur = settingsRef.current.importedMods;
      const next = [...cur];
      for (const v of pick.vpks) if (!next.includes(v)) next.push(v);
      updateSettings({ importedMods: next });
      push(
        "success",
        `Added ${pick.vpks.length} vpks from "${pick.modName}" - review them in the Mod combiner`,
      );
    }
  }

  // GameBanana slot mode: decode a downloaded pack's sounds. A pack that is
  // clearly just tracks for the chosen slot adds one-click like before; one
  // that changes other events too opens a picker so the user decides what
  // lands where (or installs the whole vpk via the import review). Loose
  // audio files (Sound submissions ship a bare mp3/wav or a zip of them
  // instead of a pak) are tracks by definition - they add straight in.
  async function addPackSoundsToSlot(
    slotId: string,
    vpks: string[],
    modName: string,
    audios: string[] = [],
  ) {
    if (audios.length > 0) {
      await addPickedSounds(audios.map((p) => ({ slotId, path: p })), modName);
    }
    if (vpks.length === 0) return;
    push("info", `Extracting sounds from "${modName}"…`);
    const clips: { path: string; ref: string }[] = [];
    let truncated = false;
    for (const v of vpks) {
      try {
        const res = await vpkExtractAudio(settingsRef.current.vpkHelperPath, v);
        if (res.length >= 64) truncated = true; // the decode cap
        for (const c of res) clips.push({ path: c.path, ref: c.sourceRef.replace(/_c$/, "") });
      } catch (e) {
        push("error", `${modName}: ${e}`);
      }
    }
    if (clips.length === 0) return;
    const proj = projectRef.current;
    const slot = proj?.events.find((e) => e.id === slotId);
    if (clips.length === 1 || !proj || !slot) {
      await addPickedSounds(clips.map((c) => ({ slotId, path: c.path })), modName);
      return;
    }

    // Which event owns each sound (reverse lookup against the vanilla merge
    // base, best effort): decides between "tracks for my slot" and a
    // multi-event mod that needs the picker.
    let hits: RefEventHit[] = [];
    try {
      const ensure = new Set<string>(proj.events.map((e) => e.eventsRelpath));
      for (const c of clips) {
        const m = c.ref.match(/^sounds\/(?:abilities|vo|weapons)\/([a-z0-9_]+)\//);
        if (m) ensure.add(`soundevents/hero/${m[1]}.vsndevts`);
      }
      const vroot = await ensureVanillaFiles([...ensure]);
      hits = await eventsForRefs(vroot, clips.map((c) => c.ref));
    } catch {
      /* no lookup - everything falls into the "other sounds" bucket below */
    }
    const slotByKey = new Map(
      proj.events.map((e) => [`${e.eventsRelpath}::${e.eventName}::${e.arrayKey}`, e]),
    );
    const chosenKey = `${slot.eventsRelpath}::${slot.eventName}::${slot.arrayKey}`;
    const hitsByRef = new Map<string, RefEventHit[]>();
    for (const h of hits) {
      const list = hitsByRef.get(h.reference) ?? [];
      list.push(h);
      hitsByRef.set(h.reference, list);
    }
    const clipName = (c: { path: string }) => baseName(c.path).replace(/^\d+_/, "");
    const mine: PickClip[] = [];
    const bySlot = new Map<string, PickClip[]>();
    const other: PickClip[] = [];
    for (const c of clips) {
      const pc: PickClip = { path: c.path, name: clipName(c), ref: c.ref };
      const keys = (hitsByRef.get(c.ref) ?? []).map(
        (h) => `${h.eventsRelpath}::${h.eventName}::${h.arrayKey}`,
      );
      if (keys.includes(chosenKey)) {
        mine.push(pc);
        continue;
      }
      const owned = keys.map((k) => slotByKey.get(k)).find((s) => s && s.id !== slotId);
      if (owned) {
        const list = bySlot.get(owned.id) ?? [];
        list.push(pc);
        bySlot.set(owned.id, list);
      } else {
        other.push(pc);
      }
    }
    // Everything belongs to the chosen slot: keep the one-click magic.
    if (mine.length === clips.length) {
      await addPickedSounds(mine.map((c) => ({ slotId, path: c.path })), modName);
      return;
    }
    const groups: PickGroup[] = [];
    if (mine.length > 0) {
      groups.push({
        key: "mine",
        label: `For ${slot.side}`,
        accent: accentFor(slot),
        targetSlotId: slotId,
        note: "These sounds belong to the event this slot edits.",
        clips: mine,
        defaultOn: true,
      });
    }
    for (const [sid, list] of bySlot) {
      const s = proj.events.find((e) => e.id === sid)!;
      groups.push({
        key: sid,
        label: `${TAB_LABELS[s.group] ?? s.group}: ${s.side}`,
        accent: accentFor(s),
        targetSlotId: sid,
        note: "Selected sounds are added to that slot, not this one.",
        clips: list,
        defaultOn: false,
      });
    }
    if (other.length > 0) {
      groups.push({
        key: "other",
        label: "Other sounds",
        accent: "#71717a",
        targetSlotId: slotId,
        note: `Not matched to any of your tabs - selected ones are added to ${slot.side}. "Install the whole mod" places every file properly instead.`,
        clips: other,
        // A pack where nothing was recognized is usually just track variants
        // for this slot - start those checked; otherwise leave them off.
        defaultOn: mine.length === 0 && bySlot.size === 0,
      });
    }
    setSlotPick({ modName, slotId, slotLabel: slot.side, vpks, groups, truncated });
  }

  // One SidePanel for a slot, with all its handlers wired (shared by the normal
  // tabs and the Heroes drill-in).
  const renderPanel = (ev: EventProject) => (
    <SidePanel
      key={ev.id}
      ev={ev}
      selectMode={slotSelectMode}
      selected={slotSel.has(ev.id)}
      onToggleSelect={toggleSlotSel}
      onPasteSong={pasteSong}
      view={pools[ev.id]}
      moveTargets={isAutoSlot(ev.id) || isImportSlot(ev.id) || isSoundSlot(ev.id) ? MOVE_TARGETS : undefined}
      onMoveToTab={moveSlotToTab}
      pinned={pins.has(slotKey(ev))}
      onTogglePin={
        ev.group !== "heroes" && ev.group !== ITEMS && !isCuratedSlot(ev.id)
          ? () => toggleSoundPin(slotKey(ev), ev.group, ev.side)
          : undefined
      }
      soundFolder={slotSoundFolder(ev, settings.soundFolder)}
      ffmpegPath={settings.ffmpegPath || undefined}
      accent={accentFor(ev)}
      compareByDefault={settings.compareByDefault}
      dropActive={dropTarget === ev.id}
      expandedSongs={expandedSongs}
      onToggleSongExpanded={toggleSongExpanded}
      panelRef={(el) => (panelEls.current[ev.id] = el)}
      onSongChange={updateSong}
      onSongRename={renameSong}
      onSongRemove={removeSong}
      onReorderSongs={reorderSongs}
      onToggleEntry={toggleEntry}
      onRemoveEntry={removeEntry}
      onRestoreEntry={restoreEntry}
      onDecodeStock={decodeStock}
      onDecodeStockPath={decodeStockPath}
      onEditAdopted={editAdopted}
      onDownloadEntry={downloadEntryTo}
      onDownloadSong={downloadSong}
      missingRefs={missingSoundRefs}
      onAddFiles={(slotId) => void addSlotFiles(slotId)}
      onFindOnline={findSoundOnline}
      onAttributesChange={setSlotAttributes}
      registerSongEl={(songId, el) => (songEls.current[songId] = el)}
    />
  );

  // One ability-sound slot, rendered as a panel once its (lazily-created) project
  // slot exists.
  const renderSound = (sound: { eventName: string; label: string }) => {
    const id = selectedHero ? heroAbilSlotId(selectedHero, sound.eventName) : "";
    const slot = project?.events.find((e) => e.id === id);
    if (!slot) {
      return (
        <div key={id || sound.eventName} className="text-xs text-zinc-600">
          preparing {sound.label}…
        </div>
      );
    }
    return renderPanel(slot);
  };

  // Same, for the selected shop item's sound slots.
  const renderItemSound = (sound: { eventName: string; label: string }) => {
    const id = selectedItem ? itemSndSlotId(selectedItem.name, sound.eventName) : "";
    const slot = project?.events.find((e) => e.id === id);
    if (!slot) {
      return (
        <div key={id || sound.eventName} className="text-xs text-zinc-600">
          preparing {sound.label}…
        </div>
      );
    }
    return renderPanel(slot);
  };

  // Track count for a tab (imported-mod count for the combiner, else songs).
  const tabCount = (g: string): number =>
    g === MOD_COMBINER
      ? settings.importedMods.length
      : g === PACK_BUILDER
      ? (project?.modules ?? []).length
      : g === MODEL_SWAP
      ? (project?.modelOverrides ?? []).filter((o) => o.enabled !== false).length
      : g === POSTERS
      ? (project?.posterOverrides ?? []).length
      : g === ANIMATED_ART
      ? liveDynpaints(project?.dynpaints ?? []).filter((d) => d.enabled !== false && !!d.sourceMedia).length
      : g === CURSORS
      ? (project?.cursors ?? []).filter((c) => c.enabled !== false && !!c.sourceImage).length
      : g === JUMPSCARES
      ? (project?.digimod?.scares ?? []).length
      : g === DEATH_MEDIA
      ? (project?.digimod?.deaths ?? []).length
      : g === ABILITY_MISSES
      ? (project?.digimod?.misses ?? []).length
      : g === REPLACE_SOUNDS
        ? (project?.soundOverrides ?? []).length
        : g === EFFECTS
          ? (project?.effectOverrides ?? []).length
          : (project?.events ?? [])
              .filter((e) => e.group === g)
              .reduce((n, e) => n + e.songs.length, 0);

  // Update check on launch: when a newer release exists, a prompt offers
  // one-click install (download installer → run → app exits); the sidebar
  // chip stays available if dismissed. Never nags on network errors.
  const [appUpdate, setAppUpdate] = useState<AppUpdate | null>(null);
  const [updatePromptOpen, setUpdatePromptOpen] = useState(false);
  const [updating, setUpdating] = useState(false);
  useEffect(() => {
    checkAppUpdate()
      .then((u) => {
        setAppUpdate(u);
        if (u) setUpdatePromptOpen(true);
      })
      .catch(() => {});
  }, []);
  async function runAppUpdate() {
    if (!appUpdate) return;
    if (!appUpdate.setupAsset) {
      void openUrl(appUpdate.url);
      return;
    }
    setUpdating(true);
    try {
      // On success the app exits and the installer takes over.
      await installAppUpdate(appUpdate.setupAsset, appUpdate.setupSha256);
    } catch (e) {
      push("error", `Update failed: ${e} - opening the release page instead`);
      void openUrl(appUpdate.url);
      setUpdating(false);
    }
  }

  // Boot animation: on a fresh launch the sidebar slides open and its entries
  // cascade in. The show waits for the launch cache warm (the preload's core
  // steps) so it plays on a settled app instead of during the load: `bootPlay`
  // starts it, and `booted` flips once it's over so later re-renders (new
  // tabs, count changes) don't replay it.
  const [bootPlay, setBootPlay] = useState(false);
  const [booted, setBooted] = useState(false);
  useEffect(() => {
    if (bootPlay) return;
    if (preload?.coreDone) {
      setBootPlay(true);
      return;
    }
    // The preload may never run (first-run wizard, paths missing) or could
    // stall - don't hold the reveal hostage. Every progress report re-arms
    // the timer, so a running warm gets its full 20s between steps.
    const t = setTimeout(() => setBootPlay(true), preload ? 20000 : 2500);
    return () => clearTimeout(t);
  }, [preload, bootPlay]);
  useEffect(() => {
    if (!bootPlay) return;
    const t = setTimeout(() => setBooted(true), 1800);
    return () => clearTimeout(t);
  }, [bootPlay]);
  const bootCls = booted ? "" : bootPlay ? " eim-boot-item" : " eim-boot-hold-item";
  const bootStyle = (i: number): React.CSSProperties | undefined =>
    booted || !bootPlay ? undefined : { animationDelay: `${0.35 + i * 0.05}s` };

  // One sidebar tab button (indented when nested under a parent category).
  // Heroes/Items get their own tint (like the sky ♪ Sound master) so the big
  // three sections read at a glance: mint / orange / sky.
  const renderTabButton = (g: string, indented: boolean, bootIdx?: number) => {
    const count = tabCount(g);
    const active = g === activeTab;
    const tint =
      !indented && (g === "heroes" || g === ITEMS)
        ? accentFor({ group: g, side: "" })
        : null;
    if (tint) {
      return (
        <button
          key={g}
          onClick={() => setActiveTab(g)}
          style={{
            ...(bootIdx !== undefined ? bootStyle(bootIdx) : {}),
            borderColor: active ? `${tint}80` : `${tint}33`,
            backgroundColor: active ? `${tint}1f` : `${tint}0d`,
            color: tint,
          }}
          className={`mt-1 flex items-center justify-between rounded-lg border px-3 py-1.5 text-left text-[11px] font-bold uppercase tracking-widest transition hover:brightness-125 ${
            bootIdx !== undefined ? bootCls : ""
          }`}
        >
          <span>{TAB_LABELS[g] ?? g}</span>
          {count > 0 && (
            <span
              style={{ backgroundColor: `${tint}26`, color: tint }}
              className="rounded px-1.5 text-[10px] font-semibold"
            >
              {count}
            </span>
          )}
        </button>
      );
    }
    return (
      <button
        key={g}
        onClick={() => setActiveTab(g)}
        style={bootIdx !== undefined ? bootStyle(bootIdx) : undefined}
        className={`flex items-center justify-between rounded-lg py-2 pr-3 text-left text-sm transition ${
          bootIdx !== undefined ? bootCls : ""
        } ${indented ? "pl-3" : "px-3"} ${
          active
            ? "bg-zinc-800 text-zinc-100"
            : "text-zinc-400 hover:bg-zinc-900 hover:text-zinc-200"
        }`}
      >
        <span className="flex items-center gap-2">
          {indented && (
            <span
              className="h-1.5 w-1.5 shrink-0 rounded-full"
              style={{ backgroundColor: accentFor({ group: g, side: "" }) }}
            />
          )}
          {TAB_LABELS[g] ?? g}
        </span>
        {count > 0 && (
          <span className="rounded bg-emerald-500/15 px-1.5 text-[10px] font-semibold text-emerald-300">
            {count}
          </span>
        )}
      </button>
    );
  };

  // One collapsible category header + its member tabs (top-level or nested
  // inside the ♪ Sound master). Returns null when modified-only hides it all.
  const renderCategory = (
    item: { label: string; tabs: string[] },
    bootIdx?: number,
  ): React.ReactNode => {
    const memberTabs = modifiedOnly
      ? item.tabs.filter((t) => groupModified(t) || t === activeTab)
      : item.tabs;
    if (modifiedOnly && memberTabs.length === 0) return null;
    const collapsed = collapsedCats.has(item.label);
    const catCount = memberTabs.reduce((n, t) => n + tabCount(t), 0);
    const hasActive = item.tabs.includes(activeTab);
    return (
      <div
        key={item.label}
        className={`flex flex-col gap-1${bootIdx !== undefined ? bootCls : ""}`}
        style={bootIdx !== undefined ? bootStyle(bootIdx) : undefined}
      >
        <button
          onClick={() =>
            setCollapsedCats((prev) => {
              const next = new Set(prev);
              if (next.has(item.label)) next.delete(item.label);
              else next.add(item.label);
              return next;
            })
          }
          className={`mt-1 flex items-center justify-between rounded-lg border px-3 py-1.5 text-left text-[11px] font-bold uppercase tracking-widest transition ${
            hasActive
              ? "border-zinc-700 bg-zinc-900 text-zinc-100"
              : "border-zinc-800/80 bg-zinc-900/40 text-zinc-400 hover:border-zinc-700 hover:text-zinc-200"
          }`}
        >
          <span className="flex items-center gap-1.5">
            <span
              className={`text-[9px] text-zinc-600 transition-transform duration-200 ${
                collapsed ? "" : "rotate-90"
              }`}
            >
              ▶
            </span>
            {item.label}
          </span>
          {catCount > 0 && (
            <span className="rounded bg-emerald-500/15 px-1.5 text-[10px] font-semibold text-emerald-300">
              {catCount}
            </span>
          )}
        </button>
        <AnimatePresence initial={false}>
          {!collapsed && (
            <motion.div
              initial={{ height: 0, opacity: 0 }}
              animate={{ height: "auto", opacity: 1 }}
              exit={{ height: 0, opacity: 0 }}
              transition={{ duration: 0.18, ease: "easeOut" }}
              className="overflow-hidden"
            >
              <div className="ml-3 flex flex-col gap-1 border-l border-zinc-800/70 pl-1.5">
                {memberTabs.map((t) => renderTabButton(t, true))}
              </div>
            </motion.div>
          )}
        </AnimatePresence>
      </div>
    );
  };

  return (
    <div className="flex h-screen overflow-hidden">
      {/* Animated backdrop for the content pane (the opaque sidebar covers its
          own strip). Swap the placeholder inside Backdrop for the game-style
          animation when it lands. */}
      <Backdrop accent={accentFor({ group: activeTab, side: "" })} busy={compileBusy} />
      {/* Left sidebar: brand + tabs — fixed, never scrolls. Opaque so the
          backdrop animation only shows through the main content area.
          Width is user-adjustable via the drag handle on its right edge. */}
      <aside
        style={{ width: sidebarW }}
        className={`relative z-30 flex h-screen shrink-0 flex-col gap-1 border-r border-zinc-800 bg-zinc-950 p-4${
          booted ? "" : bootPlay ? " eim-boot-aside" : " eim-boot-hold-aside"
        }`}
      >
        {/* Resize handle: drag to adjust, double-click to reset. */}
        <div
          onMouseDown={(e) => {
            e.preventDefault();
            const startX = e.clientX;
            const startW = sidebarW;
            const move = (ev: MouseEvent) => {
              setSidebarW(Math.min(420, Math.max(176, startW + ev.clientX - startX)));
            };
            const up = () => {
              window.removeEventListener("mousemove", move);
              window.removeEventListener("mouseup", up);
              setSidebarW((w) => {
                localStorage.setItem("eim:sidebarW", String(w));
                return w;
              });
            };
            window.addEventListener("mousemove", move);
            window.addEventListener("mouseup", up);
          }}
          onDoubleClick={() => {
            setSidebarW(208);
            localStorage.setItem("eim:sidebarW", "208");
          }}
          title="Drag to resize the sidebar (double-click to reset)"
          className="absolute -right-1 top-0 z-40 h-full w-2 cursor-col-resize transition-colors hover:bg-emerald-500/25 active:bg-emerald-500/40"
        />
        <div className={`my-3 mb-4${bootCls}`} style={bootStyle(0)}>
          <img
            src="/MMMlogo.svg"
            alt="Moonah's Mod Maker"
            title="Moonah's Mod Maker"
            className="mx-auto h-16 w-auto max-w-full"
            draggable={false}
          />
        </div>
        <nav className="flex min-h-0 flex-1 flex-col gap-1 overflow-y-auto">
          {navItems.map((item, navIdx) => {
            if (item.type === "tab") {
              if (modifiedOnly && !groupModified(item.key) && item.key !== activeTab) return null;
              return renderTabButton(item.key, false, navIdx + 2);
            }
            if (item.type === "category") return renderCategory(item, navIdx + 2);
            // ♪ Sound master: one colored parent over every sound-event
            // category/tab (the "this whole block is sounds" divider).
            const allTabs = item.items.flatMap((c) => (c.type === "tab" ? [c.key] : c.tabs));
            const visibleTabs = modifiedOnly
              ? allTabs.filter((t) => groupModified(t) || t === activeTab)
              : allTabs;
            if (modifiedOnly && visibleTabs.length === 0) return null;
            const collapsed = collapsedCats.has(item.label);
            const soundCount = visibleTabs.reduce((n, t) => n + tabCount(t), 0);
            const hasActive = allTabs.includes(activeTab);
            // Tailwind needs literal class names, so each master tint is a
            // spelled-out skin (sky = Sounds, violet = Wall Art, red = UI mods).
            const skin =
              item.tint === "red"
                ? {
                    act: "border-red-500/50 bg-red-500/10 text-red-100",
                    idle: "border-red-500/25 bg-red-500/5 text-red-300/90 hover:border-red-400/50 hover:text-red-200",
                    chev: "text-red-500/80",
                    badge: "bg-red-500/15 text-red-300",
                    rail: "border-red-500/25",
                  }
                : item.tint === "violet"
                ? {
                    act: "border-violet-500/50 bg-violet-500/10 text-violet-100",
                    idle: "border-violet-500/25 bg-violet-500/5 text-violet-300/90 hover:border-violet-400/50 hover:text-violet-200",
                    chev: "text-violet-500/80",
                    badge: "bg-violet-500/15 text-violet-300",
                    rail: "border-violet-500/25",
                  }
                : {
                    act: "border-sky-500/50 bg-sky-500/10 text-sky-100",
                    idle: "border-sky-500/25 bg-sky-500/5 text-sky-300/90 hover:border-sky-400/50 hover:text-sky-200",
                    chev: "text-sky-500/80",
                    badge: "bg-sky-500/15 text-sky-300",
                    rail: "border-sky-500/25",
                  };
            return (
              <div
                key={item.label}
                className={`flex flex-col gap-1${bootCls}`}
                style={bootStyle(navIdx + 2)}
              >
                <button
                  onClick={() =>
                    setCollapsedCats((prev) => {
                      const next = new Set(prev);
                      if (next.has(item.label)) next.delete(item.label);
                      else next.add(item.label);
                      return next;
                    })
                  }
                  className={`mt-1 flex items-center justify-between rounded-lg border px-3 py-1.5 text-left text-[11px] font-bold uppercase tracking-widest transition ${
                    hasActive ? skin.act : skin.idle
                  }`}
                >
                  <span className="flex items-center gap-1.5">
                    <span
                      className={`text-[9px] ${skin.chev} transition-transform duration-200 ${
                        collapsed ? "" : "rotate-90"
                      }`}
                    >
                      ▶
                    </span>
                    {item.label}
                  </span>
                  {soundCount > 0 && (
                    <span className={`rounded ${skin.badge} px-1.5 text-[10px] font-semibold`}>
                      {soundCount}
                    </span>
                  )}
                </button>
                <AnimatePresence initial={false}>
                  {!collapsed && (
                    <motion.div
                      initial={{ height: 0, opacity: 0 }}
                      animate={{ height: "auto", opacity: 1 }}
                      exit={{ height: 0, opacity: 0 }}
                      transition={{ duration: 0.2, ease: "easeOut" }}
                      className="overflow-hidden"
                    >
                      <div className={`ml-3 flex flex-col gap-1 border-l ${skin.rail} pl-1.5`}>
                        {item.items.map((c) =>
                          c.type === "tab" ? (
                            (!modifiedOnly || groupModified(c.key) || c.key === activeTab) &&
                              renderTabButton(c.key, true)
                          ) : (
                            renderCategory(c)
                          ),
                        )}
                      </div>
                    </motion.div>
                  )}
                </AnimatePresence>
              </div>
            );
          })}
        </nav>
        <div
          className={`mt-auto flex items-center justify-between pt-2${bootCls}`}
          style={bootStyle(navItems.length + 2)}
        >
          <button
            onClick={() => setSettingsOpen(true)}
            aria-label="Settings"
            title="Settings"
            className="flex items-center gap-2 rounded-lg px-2.5 py-2 text-sm text-zinc-400 transition hover:bg-zinc-900 hover:text-zinc-200"
          >
            <span className="text-base">⚙</span>
            <span>Settings</span>
          </button>
          {appUpdate ? (
            <button
              onClick={() => setUpdatePromptOpen(true)}
              title={`You have v${appUpdate.current} - v${appUpdate.latest} is out`}
              className="rounded bg-violet-500/15 px-1.5 py-0.5 text-[10px] font-semibold text-violet-300 transition hover:bg-violet-500/25"
            >
              ⬆ v{appUpdate.latest} available
            </button>
          ) : (
            <span className="text-[10px] text-zinc-700">
              {songCount} track{songCount === 1 ? "" : "s"}
            </span>
          )}
        </div>
      </aside>

      {/* Main content: a fixed-height column — the tab content scrolls in the
          inner pane and the CompileBar is a real (non-scrolling) footer, so
          there's no sticky/negative-margin gap under it. (relative so it
          paints above the fixed backdrop layer) */}
      <main className="relative flex h-screen min-w-0 flex-1 flex-col">
        <div ref={mainRef} className="flex min-h-0 flex-1 flex-col gap-5 overflow-y-auto p-6 pb-4">
        <header className="flex items-start justify-between gap-4">
          <div>
            <h2 className="bg-gradient-to-r from-zinc-50 to-zinc-400 bg-clip-text text-xl font-bold tracking-tight text-transparent">
              {TAB_LABELS[activeTab] ?? activeTab}
            </h2>
            {/* One-line explainer under the title, from data/tabFlavor.json
                ("soundTabs" = the shared line for the Most used | All sound
                tabs). Dev builds edit any tab's line in place; Save writes
                the repo data file so the text ships with the next release. */}
            {(() => {
              const own = tabFlavor[activeTab];
              const key =
                own !== undefined
                  ? activeTab
                  : showSoundToggle && tabFlavor.soundTabs !== undefined
                    ? "soundTabs"
                    : null;
              const sub = key ? tabFlavor[key] : undefined;
              if (import.meta.env.DEV && flavorEdit !== null) {
                const saveFlavor = async () => {
                  const editKey = key ?? activeTab;
                  const next = { ...tabFlavor };
                  const t = flavorEdit.trim();
                  if (t) next[editKey] = t;
                  else delete next[editKey];
                  setTabFlavor(next);
                  setFlavorEdit(null);
                  try {
                    const p = await writeTabFlavor(JSON.stringify(next));
                    push("success", `Flavor text saved to ${p}`);
                  } catch (e) {
                    push("error", `${e}`);
                  }
                };
                return (
                  <div className="mt-1 w-[36rem] max-w-full">
                    <textarea
                      value={flavorEdit}
                      onChange={(e) => setFlavorEdit(e.target.value)}
                      rows={3}
                      autoFocus
                      className="w-full rounded border border-amber-500/40 bg-zinc-950 p-2 text-sm text-zinc-200"
                    />
                    <div className="mt-1 flex items-center gap-2">
                      <button
                        onClick={() => void saveFlavor()}
                        className="rounded bg-amber-500/20 px-2 py-0.5 text-xs font-medium text-amber-200 hover:bg-amber-500/30"
                      >
                        Save
                      </button>
                      <button
                        onClick={() => setFlavorEdit(null)}
                        className="rounded px-2 py-0.5 text-xs text-zinc-500 hover:text-zinc-300"
                      >
                        Cancel
                      </button>
                      <span className="text-[10px] text-zinc-600">
                        dev only - saves "{key ?? activeTab}" to app/src/data/tabFlavor.json;
                        empty removes the line
                      </span>
                    </div>
                  </div>
                );
              }
              if (!sub && !import.meta.env.DEV) return null;
              return (
                <p className="mt-1 text-sm text-zinc-500">
                  {sub}
                  {import.meta.env.DEV && (
                    <button
                      onClick={() => setFlavorEdit(sub ?? "")}
                      title="Edit this tab's flavor text (dev build only; Save writes the repo file)"
                      className={`text-xs text-zinc-700 transition hover:text-amber-300 ${sub ? "ml-2" : ""}`}
                    >
                      ✎
                    </button>
                  )}
                </p>
              );
            })()}
          </div>
          <div className="flex shrink-0 items-center gap-2">
            {/* "Modified only": hide everything without your changes. */}
            <button
              onClick={() => setModifiedOnly((v) => !v)}
              title="Show only the tabs, heroes, items and slots that carry your changes"
              className={`flex items-center gap-2 rounded-lg border px-3 py-1.5 text-xs font-medium transition ${
                modifiedOnly
                  ? "border-emerald-500/50 bg-emerald-500/10 text-emerald-300"
                  : "border-zinc-800 text-zinc-500 hover:border-zinc-600 hover:text-zinc-300"
              }`}
            >
              <span className="text-[10px]">{modifiedOnly ? "◉" : "○"}</span>
              Modified only
            </button>
          {profiles.length > 0 && (
            <ProfileSwitcher
              profiles={profiles}
              active={settings.activeProfile}
              vanillaName={VANILLA_NAME}
              busy={profileBusy}
              onSwitch={(n) => void switchProfile(n)}
              onCreate={(n) => void createProfile(n)}
              onDuplicate={(n) => void duplicateProfile(n)}
              onRename={(n) => void renameActiveProfile(n)}
              onDelete={() => void deleteActiveProfile()}
            />
          )}
          </div>
        </header>

        {/* Tab content, keyed so switching tabs fades the new content in. */}
        <motion.div
          key={activeTab}
          initial={{ opacity: 0, y: 10 }}
          animate={{ opacity: 1, y: 0 }}
          transition={{ duration: 0.18, ease: "easeOut" }}
          className="flex flex-col gap-5"
        >
        {activeTab === MOD_COMBINER ? (
          <ImportedMods
            settings={settings}
            update={updateSettings}
            onImportPack={(v) => queuePackImports(Array.isArray(v) ? v : [v])}
            modTextureOverrides={project?.modTextureOverrides ?? []}
            onModTexturesChange={(next) =>
              setProject((prev) => (prev ? { ...prev, modTextureOverrides: next } : prev))
            }
            digimod={project?.digimod ?? null}
            onDigimodChange={(next) =>
              setProject((prev) => (prev ? { ...prev, digimod: next } : prev))
            }
            autoLinkFor={autoLink}
            onAutoLinkDone={() => setAutoLink(pendingAutoLink.current.shift() ?? null)}
            onBrowseGameBanana={() => {
              setGbSeed(null);
              setGbReturn(MOD_COMBINER);
              setActiveTab(GAMEBANANA);
            }}
          />
        ) : activeTab === GAMEBANANA ? (
          <GameBananaBrowser
            update={updateSettings}
            onImportPack={(v) => queuePackImports(Array.isArray(v) ? v : [v])}
            seed={gbSeed}
            onSeedConsumed={() => setGbSeed(null)}
            onAddToSlot={(slotId, vpks, modName, audios) =>
              void addPackSoundsToSlot(slotId, vpks, modName, audios)
            }
            onBack={() => setActiveTab(gbReturn)}
          />
        ) : activeTab === LIBRARY ? (
          <LibraryTab
            settings={settings}
            update={updateSettings}
            ffmpegPath={settings.ffmpegPath || undefined}
            dropRef={libraryDropRef}
          />
        ) : activeTab === EASY_COMPILE ? (
          <EasyCompileTab settings={settings} update={updateSettings} dropRef={easyDropRef} />
        ) : activeTab === MODEL_SWAP ? (
          <ModelSwapTab
            settings={settings}
            overrides={project?.modelOverrides ?? []}
            onChange={(next) =>
              setProject((prev) => (prev ? { ...prev, modelOverrides: next } : prev))
            }
            onAutodetect={autodetect}
          />
        ) : activeTab === PACK_BUILDER ? (
          <PackBuilderTab
            items={packItems}
            modules={project?.modules ?? []}
            conflicts={moduleConflicts}
            onChange={(mods) =>
              setProject((prev) => (prev ? { ...prev, modules: mods } : prev))
            }
            onExportModule={exportModule}
            onRemoveItem={removePackItem}
            helperPath={settings.vpkHelperPath}
            pakPath={settings.deadlockPak}
            modExcludes={settings.importedModExcludes ?? {}}
            onModExcludes={(vpk, excluded) => {
              // Same store the Preview build's Save writes - compiles and
              // module exports honor it with zero extra plumbing.
              const merged = { ...(settingsRef.current.importedModExcludes ?? {}) };
              if (excluded.length > 0) merged[vpk] = excluded;
              else delete merged[vpk];
              updateSettings({ importedModExcludes: merged });
            }}
          />
        ) : activeTab === ITEMS ? (
          <ItemsTab
            helperPath={settings.vpkHelperPath}
            pakPath={settings.deadlockPak}
            selected={selectedItem}
            onSelect={setSelectedItem}
            onBack={() => setSelectedItem(null)}
            sounds={itemSounds}
            loading={itemDetailLoading}
            renderSound={renderItemSound}
            customIconSource={
              selectedItem
                ? (project?.iconMods ?? []).find((m) => m.id === `icon_${selectedItem.name}`)
                    ?.sourceImage ?? null
                : null
            }
            customHue={
              selectedItem
                ? (project?.iconMods ?? []).find((m) => m.id === `icon_${selectedItem.name}`)
                    ?.hue ?? 0
                : 0
            }
            iconEnabled={
              selectedItem
                ? (project?.iconMods ?? []).find((m) => m.id === `icon_${selectedItem.name}`)
                    ?.enabled !== false
                : true
            }
            onToggleIconEnabled={() =>
              selectedItem && toggleItemIconEnabled(selectedItem.name)
            }
            customIcons={customItemIcons}
            onHueChange={(hue) => selectedItem && setItemHue(selectedItem.name, hue)}
            onPickIcon={() => selectedItem && void pickItemIcon(selectedItem)}
            onRemoveIcon={() => selectedItem && removeItemIcon(selectedItem.name)}
            experimentalEffects={settings.experimentalEffects}
            effects={itemFx}
            onOpenEffectViewer={(ref) => void openEffectInViewer(ref)}
            onRecolorEffect={() => setActiveTab(EFFECTS)}
            modifiedFilter={modifiedOnly ? itemModified : null}
          />
        ) : activeTab === REPLACE_SOUNDS ? (
          <SoundBrowser
            helperPath={settings.vpkHelperPath}
            pakPath={settings.deadlockPak}
            categories={SOUND_CATEGORIES}
            overrides={project?.soundOverrides ?? []}
            modifiedOnly={modifiedOnly}
            accent="#f472b6"
            onPreview={(ref) => decodeStock(ref)}
            onReplace={(ref, label) => void replaceSound(ref, label)}
            onRemoveOverride={removeOverrideByRef}
            onDownloadMany={downloadManyEntries}
            onReplaceMany={replaceSoundsWithOne}
            renderEditor={(o) => (
              <OverrideEditor
                override={o}
                onChange={(patch) => updateOverride(o.id, patch)}
                onPickFile={() => void pickOverrideFile(o)}
              />
            )}
          />
        ) : activeTab === CUSTOM_SERVER ? (
          <CustomServer
            helperPath={settings.vpkHelperPath}
            pakPath={settings.deadlockPak}
            deadlockRoot={
              settings.deadlockPak
                ? settings.deadlockPak.replace(/[\\/]/g, "/").split("/").slice(0, -3).join("/")
                : ""
            }
            showExperimental={settings.showExperimentalHeroes}
            includeGameplay={settings.includeGameplay}
            onToggleGameplay={(on) => updateSettings({ includeGameplay: on })}
            excludedKeys={settings.excludedConfigKeys}
            onSetExcluded={(keys, excluded) =>
              // Functional: rapid chip toggles each build on the previous
              // update instead of a shared stale snapshot.
              updateSettings((prev) => {
                const cur = new Set(prev.excludedConfigKeys);
                if (excluded) keys.forEach((k) => cur.add(k));
                else keys.forEach((k) => cur.delete(k));
                return { excludedConfigKeys: [...cur] };
              })
            }
            overrides={project?.vdataOverrides ?? []}
            onSet={setVdataOverride}
            onClear={clearVdataOverride}
            globalOverrides={project?.globalOverrides ?? []}
            onSetGlobal={setGlobalOverride}
            onClearGlobal={clearGlobalOverride}
            worldOverrides={project?.worldOverrides ?? []}
            onSetWorld={setWorldOverride}
            onClearWorld={clearWorldOverride}
            onRandomize={randomizeGameplay}
            onReset={resetGameplay}
            randomizing={randomizing}
            randomizerOpts={settings.randomizer}
            onSetRandomizerOpts={(patch) =>
              updateSettings({ randomizer: { ...settings.randomizer, ...patch } })
            }
            hostAutoPrep={settings.hostAutoPrep}
            onSetHostAutoPrep={(on) => updateSettings({ hostAutoPrep: on })}
          />
        ) : activeTab === EFFECTS ? (
          <EffectsBrowser
            helperPath={settings.vpkHelperPath}
            pakPath={settings.deadlockPak}
            categories={PARTICLE_CATEGORIES}
            overrides={project?.effectOverrides ?? []}
            accent="#c084fc"
            onAdd={addEffectOverride}
            onUpdate={updateEffectOverride}
            onRemove={removeEffectOverride}
            onOpenViewer={(ref) => void openEffectInViewer(ref)}
            onInspect={(ref) => setInspector({ open: true, ref })}
          />
        ) : activeTab === MENU_ART ? (
          <MenuArtTab
            helperPath={settings.vpkHelperPath}
            pakPath={settings.deadlockPak}
            iconMods={project?.iconMods ?? []}
            accent="#67e8f9"
            onChange={(next) =>
              setProject((prev) => (prev ? { ...prev, iconMods: next } : prev))
            }
          />
        ) : activeTab === CURSORS ? (
          <CursorsTab
            pakPath={settings.deadlockPak}
            ffmpegPath={settings.ffmpegPath}
            cursors={project?.cursors ?? []}
            accent="#bef264"
            onChange={(next) =>
              setProject((prev) => (prev ? { ...prev, cursors: next } : prev))
            }
          />
        ) : activeTab === PARTICLE_GUIDE ? (
          <ParticleReference
            accent="#818cf8"
            focusClass={guideFocus}
            onFocusHandled={() => setGuideFocus(null)}
            onOpenInspector={() => setInspector({ open: true, ref: null })}
          />
        ) : activeTab === UIMASTER ? (
          <UiMasterTab
            settings={settings}
            overrides={project?.uiOverrides ?? []}
            onChange={(next) =>
              setProject((prev) => (prev ? { ...prev, uiOverrides: next } : prev))
            }
          />
        ) : activeTab === JUMPSCARES || activeTab === DEATH_MEDIA || activeTab === ABILITY_MISSES ? (
          <DigimodTab
            section={
              activeTab === JUMPSCARES ? "scares" : activeTab === DEATH_MEDIA ? "deaths" : "misses"
            }
            showMissChance={settings.showAbilityChance}
            registerDropHandler={(fn) => {
              digimodDropRef.current = fn;
            }}
            dragOver={fileDragging}
            config={project?.digimod ?? DEFAULT_DIGIMOD}
            addonsDir={settings.addonsDir}
            helperPath={settings.vpkHelperPath}
            pakPath={settings.deadlockPak}
            ffmpegPath={settings.ffmpegPath}
            onChange={(next) => setProject((prev) => (prev ? { ...prev, digimod: next } : prev))}
          />
        ) : activeTab === ANIMATED_ART ? (
          <AnimatedArt
            dynpaints={project?.dynpaints ?? []}
            onDynpaintsChange={(list) =>
              setProject((prev) => (prev ? { ...prev, dynpaints: list } : prev))
            }
            ffmpegPath={settings.ffmpegPath}
          />
        ) : activeTab === POSTERS ? (
          <PostersTab
            helperPath={settings.vpkHelperPath}
            pakPath={settings.deadlockPak}
            overrides={project?.posterOverrides ?? []}
            accent="#8b5cf6"
            rectEdits={settings.posterRectEdits}
            hidden={settings.posterHidden}
            hiddenSheets={settings.posterHiddenSheets}
            showUnused={settings.showUnusedPosters}
            customRegions={settings.posterCustomRegions}
            onCustomChange={(sheetId, regions) => {
              updateSettings({
                posterCustomRegions: {
                  ...settingsRef.current.posterCustomRegions,
                  [sheetId]: regions,
                },
              });
            }}
            onAdd={addPosterOverride}
            onUpdate={updatePosterOverride}
            onRemove={removePosterOverride}
            onRectEdit={(id, rect) => {
              const edits = { ...settingsRef.current.posterRectEdits };
              if (rect) edits[id] = rect;
              else delete edits[id];
              updateSettings({ posterRectEdits: edits });
            }}
            onToggleHidden={(id) => {
              const cur = settingsRef.current.posterHidden;
              updateSettings({
                posterHidden: cur.includes(id) ? cur.filter((h) => h !== id) : [...cur, id],
              });
            }}
            onToggleSheetHidden={(sheetId) => {
              const cur = settingsRef.current.posterHiddenSheets;
              updateSettings({
                posterHiddenSheets: cur.includes(sheetId)
                  ? cur.filter((s) => s !== sheetId)
                  : [...cur, sheetId],
              });
            }}
            registerDropHandler={(fn) => {
              posterDropRef.current = fn;
            }}
          />
        ) : activeTab === "heroes" ? (
          selectedHero && showVoicelines ? (
            <VoicelinesPanel
              heroName={selectedHeroInfo?.displayName ?? selectedHero}
              accent={selectedHeroInfo?.color ?? "#e0564f"}
              voicelines={voicelines}
              loading={voicelinesLoading}
              onBack={() => setShowVoicelines(false)}
              onPreview={(ref) => decodeStock(ref)}
              onOpen={(vl) => void openVoiceline(vl)}
              onBulkReplace={bulkReplaceVoicelines}
              onBulkClear={bulkClearVoicelines}
              onBulkSilence={bulkSilenceVoicelines}
              renderSound={renderSound}
              // Highlight only lines with actual custom AUDIO. slotHasContent
              // also counts exclusion-only slots (e.g. the disabled stock ref
              // left behind after deleting a track), which read as phantom
              // edits in a 1400-line list. Deliberately-removed stock audio
              // gets its own "silenced" marker instead (isSilenced below) so
              // the state stays visible when the list is reopened.
              hasContent={(name) => {
                if (!selectedHero) return false;
                const slot = project?.events.find(
                  (e) => e.id === heroAbilSlotId(selectedHero, name),
                );
                return !!slot && (slot.songs.length > 0 || slot.adopted.length > 0);
              }}
              isSilenced={(name) => {
                if (!selectedHero) return false;
                const slot = project?.events.find(
                  (e) => e.id === heroAbilSlotId(selectedHero, name),
                );
                return !!slot && slot.removedEntries.length > 0;
              }}
              modifiedFilter={
                modifiedOnly && selectedHero
                  ? (name) => {
                      const slot = project?.events.find(
                        (e) => e.id === heroAbilSlotId(selectedHero, name),
                      );
                      return (
                        !!slot &&
                        (slot.songs.length > 0 ||
                          slot.adopted.length > 0 ||
                          slot.removedEntries.length > 0)
                      );
                    }
                  : null
              }
            />
          ) : selectedHero ? (
            <HeroDetail
              heroName={selectedHeroInfo?.displayName ?? selectedHero}
              backgroundSrc={selectedHeroInfo?.portraitPath ?? null}
              accent={selectedHeroInfo?.color ?? "#e0564f"}
              accent2={selectedHeroInfo?.colorSecondary ?? selectedHeroInfo?.color ?? "#e0564f"}
              abilities={heroAbilities}
              loading={heroDetailLoading}
              selectedAbility={selectedAbility}
              onSelectAbility={setSelectedAbility}
              onShowVoicelines={() => setShowVoicelines(true)}
              onBack={() => {
                setSelectedHero(null);
                setSelectedHeroInfo(null);
              }}
              renderSound={renderSound}
              sounds={heroSounds}
              soundsLoading={heroSoundsLoading}
              images={heroImgs}
              customImages={heroCustomImages}
              onPickImage={(img) => void pickHeroImage(img)}
              onRemoveImage={removeHeroImage}
              materials={heroMats}
              materialsLoading={heroMatsLoading}
              textures={heroTextureBySlot}
              onPickTexture={(mat) => void pickHeroTexture(mat)}
              onRemoveTexture={removeHeroTexture}
              onTextureHue={setHeroTextureHue}
              onTextureHueAll={setHeroTextureHueAll}
              onTextureLook={setHeroTextureLook}
              onShowTemplate={(mat) => void revealItemInDir(mat.colorPng)}
              onPreviewSound={(ref) => decodeStock(ref)}
              onOpenSound={(s) => void openVoiceline(s)}
              hasContent={(eventName) => {
                if (!selectedHero) return false;
                const slot = project?.events.find(
                  (e) => e.id === heroAbilSlotId(selectedHero, eventName),
                );
                return !!slot && (slot.adopted.length > 0 || slot.songs.length > 0);
              }}
              modifiedOnly={modifiedOnly}
            />
          ) : (
            <HeroGrid
              helperPath={settings.vpkHelperPath}
              pakPath={settings.deadlockPak}
              warmup={
                preload && preload.bgTotal > 0 && preload.bgDone < preload.bgTotal
                  ? { done: preload.bgDone, total: preload.bgTotal }
                  : null
              }
              showExperimental={settings.showExperimentalHeroes}
              selected={selectedHero}
              onSelect={(h) => {
                setSelectedHero(h.codename);
                setSelectedHeroInfo(h);
              }}
              modifiedFilter={modifiedOnly ? heroModified : null}
            />
          )
        ) : (
          <>
            {activeTab === UNSORTED && (
              <SoundFinder
                rows={finderRows}
                loading={inventory.loading}
                onJump={jumpToSound}
                onPreview={(ref) => decodeStock(ref)}
                tabLabels={TAB_LABELS}
                tabOrder={SIDEBAR_ORDER}
              />
            )}
            {activeTab === UNSORTED && settings.importedMods.length > 0 && (
              <BundledExtrasCard
                mods={settings.importedMods}
                names={Object.fromEntries(
                  settings.importedMods.map((m) => [
                    m,
                    settings.importedModCredits?.[m]?.name || "",
                  ]),
                )}
                helperPath={settings.vpkHelperPath}
                pakPath={settings.deadlockPak}
              />
            )}
            {activeTab === "ui" && (
              <label className="mb-4 flex cursor-pointer items-start gap-2.5 rounded-lg border border-amber-500/30 bg-amber-500/5 p-3">
                <input
                  type="checkbox"
                  checked={settings.includeUiSounds}
                  onChange={(e) => updateSettings({ includeUiSounds: e.target.checked })}
                  className="mt-0.5 accent-amber-500"
                />
                <span className="text-xs text-zinc-300">
                  <span className="font-semibold text-amber-300">Apply UI sound changes in the build</span>
                  <br />
                  <span className="text-zinc-500">
                    Off by default - UI soundevent edits make broad menu changes that can
                    break things. Your edits are kept either way; this only controls
                    whether they're compiled in.
                  </span>
                </span>
              </label>
            )}
            {showSoundToggle && (
              <div className="mb-3 flex flex-wrap items-center gap-2">
                {/* Most used / All: the tab's curated + pinned + edited slots,
                    or every sound event it covers. */}
                <div
                  className="flex overflow-hidden rounded-md border border-zinc-700 text-xs"
                  title="Most used = curated + pinned + anything you changed. All = every sound event this tab covers."
                >
                  <button
                    onClick={() => setShowAllFor(activeTab, false)}
                    className={`px-2.5 py-1 transition ${
                      !tabShowAll ? "bg-zinc-700/70 text-zinc-100" : "text-zinc-400 hover:text-zinc-200"
                    }`}
                  >
                    Most used <span className="ml-1 text-[10px] text-zinc-500">{panelSlots.length + (tabShowAll ? expandedRows.size : 0)}</span>
                  </button>
                  <button
                    onClick={() => setShowAllFor(activeTab, true)}
                    className={`border-l border-zinc-700 px-2.5 py-1 transition ${
                      tabShowAll ? "bg-zinc-700/70 text-zinc-100" : "text-zinc-400 hover:text-zinc-200"
                    }`}
                  >
                    All <span className="ml-1 text-[10px] text-zinc-500">{panelSlots.length + extraRows.length}</span>
                  </button>
                </div>
                {tabShowAll && (
                  <input
                    value={rowQuery}
                    onChange={(e) => setRowQuery(e.target.value)}
                    placeholder={`Search sounds in ${TAB_LABELS[activeTab] ?? activeTab}...`}
                    className="w-56 rounded-md border border-zinc-700 bg-zinc-900/70 px-2.5 py-1 text-xs text-zinc-200 placeholder-zinc-600 outline-none focus:border-zinc-500"
                  />
                )}
                {Object.keys(settings.soundPins ?? {}).length > 0 && (
                  <button
                    onClick={() => {
                      updateSettings({ soundPins: {} });
                      push("success", "Pins reset to the shipped set");
                    }}
                    title="Forget your own pins and unpins; back to the Most used set the app ships with"
                    className="rounded-md border border-zinc-800 px-2 py-0.5 text-[11px] text-zinc-500 transition hover:border-zinc-600 hover:text-zinc-300"
                  >
                    Reset pins to shipped
                  </button>
                )}
                {import.meta.env.DEV && (
                  <button
                    onClick={() => void saveShippedBaseline()}
                    title="Dev build: write the current pin set into app/src/data/soundBaseline.json so it ships as everyone's Most used"
                    className="ml-auto rounded-md border border-amber-500/40 px-2 py-0.5 text-[11px] text-amber-300/90 transition hover:border-amber-400"
                  >
                    Save as shipped baseline
                  </button>
                )}
              </div>
            )}
            {panelSlots.length > 1 && (
              <div className="mb-3 flex flex-wrap items-center gap-2">
                <button
                  onClick={() => {
                    setSlotSelectMode((v) => !v);
                    setSlotSel(new Set());
                  }}
                  title="Pick several slots, then put one audio file on all of them"
                  className={`rounded-md border px-2.5 py-1 text-xs transition ${
                    slotSelectMode
                      ? "border-emerald-500/50 bg-emerald-500/10 text-emerald-300"
                      : "border-zinc-700 text-zinc-400 hover:border-zinc-500 hover:text-zinc-200"
                  }`}
                >
                  {slotSelectMode ? "✕ Cancel select" : "☑ Select multiple"}
                </button>
                {slotSelectMode && (
                  <>
                    <span className="text-xs font-medium text-zinc-300">
                      {slotSel.size} selected
                    </span>
                    <button
                      onClick={() =>
                        setSlotSel(new Set(panelSlots.map((e) => e.id)))
                      }
                      className="rounded-md border border-zinc-700 px-2 py-0.5 text-xs text-zinc-400 transition hover:border-zinc-500 hover:text-zinc-200"
                    >
                      Select all {panelSlots.length}
                    </button>
                    <button
                      onClick={() => setSlotSel(new Set())}
                      disabled={slotSel.size === 0}
                      className="rounded-md border border-zinc-700 px-2 py-0.5 text-xs text-zinc-400 transition hover:border-zinc-500 hover:text-zinc-200 disabled:opacity-40"
                    >
                      Deselect
                    </button>
                    <button
                      onClick={() =>
                        void bulkReplaceSlots([...slotSel]).then((ok) => {
                          if (ok) {
                            setSlotSel(new Set());
                            setSlotSelectMode(false);
                          }
                        })
                      }
                      disabled={slotSel.size === 0}
                      className="ml-auto rounded-md bg-emerald-400 px-3 py-1 text-xs font-semibold text-zinc-950 transition hover:opacity-90 disabled:opacity-40"
                    >
                      Replace {slotSel.size || ""} with one file…
                    </button>
                  </>
                )}
              </div>
            )}
            <div className="grid grid-cols-1 gap-5 md:grid-cols-2">
              {panelSlots.map(renderPanel)}
            </div>
            {tabShowAll && (
              <SoundEventRows
                rows={tabRows}
                loading={inventory.loading}
                error={inventory.error}
                expanded={expandedRows}
                onOpen={(row) => void openSoundRow(row, activeTab)}
                onClose={closeSoundRow}
                onPreview={(ref) => decodeStock(ref)}
                onTogglePin={(row) => toggleSoundPin(row.key, activeTab, row.label, row)}
                renderSlot={(slotId, row) => {
                  const slot = slotId
                    ? project?.events.find((e) => e.id === slotId)
                    : slotByKey.get(row.key);
                  return slot ? (
                    renderPanel(slot)
                  ) : (
                    <div className="text-xs text-zinc-600">preparing {row.label}…</div>
                  );
                }}
                registerRowEl={(key, el) => (rowEls.current[key] = el)}
                accent={accentFor({ group: activeTab, side: "" })}
                query={rowQuery}
              />
            )}
          </>
        )}
        </motion.div>

        <div className="flex-1" />
        </div>

        {project && (
          <CompileBar
            settings={settings}
            update={updateSettings}
            onRunningChange={setCompileBusy}
            events={project.events}
            iconMods={project.iconMods ?? []}
            soundOverrides={project.soundOverrides ?? []}
            effectOverrides={settings.experimentalEffects ? (project.effectOverrides ?? []) : []}
            // Custom Server hidden = gameplay edits stay OUT of the build,
            // like effects/UI Master: the experimental toggle is
            // authoritative, and includeGameplay's own switch lives inside
            // the hidden tab where nobody can reach it.
            vdataOverrides={settings.experimentalServer ? (project.vdataOverrides ?? []) : []}
            globalOverrides={settings.experimentalServer ? (project.globalOverrides ?? []) : []}
            worldOverrides={settings.experimentalServer ? (project.worldOverrides ?? []) : []}
            posterOverrides={project.posterOverrides ?? []}
            dynpaints={project.dynpaints ?? []}
            heroTextures={project.heroTextures ?? []}
            digimod={project.digimod ?? null}
            uiOverrides={settings.experimentalUiMaster ? (project.uiOverrides ?? []) : []}
            pools={pools}
            modTextureOverrides={project.modTextureOverrides ?? []}
            modelOverrides={project.modelOverrides ?? []}
            onCompiled={markAllCompiled}
            onBulkGain={bulkGain}
            onFixForNewPatch={refreshVanilla}
            tabLabels={TAB_LABELS}
          />
        )}
      </main>

      {project && !settings.firstRunDone && (
        <FirstRunWizard
          settings={settings}
          onRunSetup={runFirstSetup}
          onDownloadTools={downloadToolsBundle}
          onDone={() => updateSettings({ firstRunDone: true })}
        />
      )}

      {/* Effect Inspector: outline any particle, jump to Guide docs, open the
          CSDK editor on it. Opened from the Guide tab or an Effects row. */}
      {inspector.open && (
        <ParticleOutline
          initialRef={inspector.ref}
          helperPath={settings.vpkHelperPath}
          pakPath={settings.deadlockPak}
          csdkRoot={settings.csdkRoot}
          viewerPath={settings.source2ViewerPath}
          accent="#818cf8"
          onClose={() => setInspector({ open: false, ref: null })}
          onOpenGuide={(cls) => {
            setInspector({ open: false, ref: null });
            setActiveTab(PARTICLE_GUIDE);
            setGuideFocus(cls);
          }}
        />
      )}

      {/* Update prompt: shown once per launch when a newer release exists. */}
      {updatePromptOpen && appUpdate && (
        <div className="fixed inset-0 z-[10000] flex items-center justify-center bg-black/60 backdrop-blur-sm">
          <div className="w-[26rem] rounded-2xl border border-violet-500/30 bg-zinc-950 p-5 shadow-2xl">
            <h3 className="text-base font-bold text-zinc-100">⬆ Update available</h3>
            <p className="mt-1 text-sm text-zinc-400">
              Moonahs Mod Maker <span className="font-semibold text-violet-300">v{appUpdate.latest}</span>{" "}
              is out - you have v{appUpdate.current}.
            </p>
            <p className="mt-2 text-[11px] text-zinc-600">
              {appUpdate.setupAsset
                ? '"Install now" downloads the new installer and runs it - the app closes itself; your projects and settings are kept.'
                : "This release has no installer attached, so the release page opens in your browser instead."}
            </p>
            <div className="mt-4 flex justify-end gap-2">
              <button
                onClick={() => setUpdatePromptOpen(false)}
                className="rounded-lg border border-zinc-700 px-3 py-1.5 text-xs text-zinc-400 transition hover:text-zinc-200"
              >
                Later
              </button>
              <button
                onClick={() => void openUrl(appUpdate.url)}
                className="rounded-lg border border-zinc-700 px-3 py-1.5 text-xs text-zinc-300 transition hover:border-zinc-500"
              >
                What's new
              </button>
              <button
                onClick={() => void runAppUpdate()}
                disabled={updating}
                className="rounded-lg bg-violet-500 px-3.5 py-1.5 text-xs font-semibold text-white transition hover:bg-violet-400 disabled:opacity-50"
              >
                {updating ? "Downloading…" : appUpdate.setupAsset ? "Install now" : "Open release page"}
              </button>
            </div>
          </div>
        </div>
      )}

      {/* Mod-import review: pick what to bring in from a scanned pack. */}
      <AnimatePresence>
        {packReview && (
          <ImportReview
            review={packReview}
            queuedCount={importQueue.current.vpks.length}
            defaults={{
              mode: settings.importMode,
              zeroGain: settings.importZeroGain,
              bundle: settings.importBundle,
            }}
            onCancel={() => {
              setPackReview(null);
              // Cancel bails on the whole run - Skip is the per-pack out.
              const dropped = importQueue.current.vpks.length;
              importQueue.current = { profile: "", vpks: [] };
              if (dropped > 0) push("info", `Import cancelled - dropped ${dropped} queued mod(s)`);
              reviewClosed();
            }}
            onSkip={() => {
              setPackReview(null);
              reviewClosed();
            }}
            onConfirm={(sel, bundle, excluded, mode, zeroGain) => {
              // Remember the footer choices for next time.
              updateSettings({ importMode: mode, importZeroGain: zeroGain, importBundle: bundle });
              void applyPackImport(packReview.vpk, sel, bundle, excluded, mode, zeroGain);
            }}
          />
        )}
      </AnimatePresence>

      {/* GameBanana slot mode: the pack changes more than the chosen slot. */}
      <AnimatePresence>
        {slotPick && (
          <SlotSoundPicker
            modName={slotPick.modName}
            slotLabel={slotPick.slotLabel}
            groups={slotPick.groups}
            truncated={slotPick.truncated}
            onCancel={() => setSlotPick(null)}
            onAdd={(picks) => {
              const name = slotPick.modName;
              setSlotPick(null);
              void addPickedSounds(picks, name);
            }}
            onWholeMod={installWholeModFromPick}
          />
        )}
      </AnimatePresence>

      {/* Startup preload: loading card while the core game data warms up. */}
      <AnimatePresence>
        {settings.firstRunDone && preload && !preload.coreDone && !preloadDismissed && (
          <motion.div
            className="fixed inset-0 z-30 flex items-center justify-center bg-black/60 backdrop-blur-sm"
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0 }}
          >
            <motion.div
              className="w-80 rounded-2xl border border-zinc-800 bg-zinc-950 p-6 shadow-2xl"
              initial={{ scale: 0.97, y: 8 }}
              animate={{ scale: 1, y: 0 }}
              exit={{ scale: 0.97, y: 8 }}
            >
              <div className="mb-4 flex items-center gap-3">
                <span className="h-5 w-5 animate-spin rounded-full border-2 border-zinc-700 border-t-emerald-400" />
                <h3 className="text-sm font-semibold text-zinc-100">Loading game data…</h3>
              </div>
              <ul className="flex flex-col gap-2">
                {preload.steps.map((s) => (
                  <li key={s.key} className="flex items-center gap-2 text-xs">
                    <span
                      className={`w-4 text-center ${
                        s.status === "done"
                          ? "text-emerald-400"
                          : s.status === "error"
                            ? "text-red-400"
                            : "text-zinc-600"
                      }`}
                    >
                      {s.status === "done" ? "✓" : s.status === "error" ? "✕" : s.status === "loading" ? "…" : "·"}
                    </span>
                    <span className={s.status === "done" ? "text-zinc-300" : "text-zinc-500"}>{s.label}</span>
                  </li>
                ))}
              </ul>
              <p className="mt-4 text-[11px] leading-relaxed text-zinc-500">
                The first launch takes a moment while portraits, icons and the sound index are
                pulled from the game - after that it's cached and quick.
              </p>
              <button
                onClick={() => setPreloadDismissed(true)}
                className="mt-3 w-full rounded-lg border border-zinc-800 py-1.5 text-xs text-zinc-400 transition hover:border-zinc-600 hover:text-zinc-200"
              >
                Continue in background
              </button>
            </motion.div>
          </motion.div>
        )}
      </AnimatePresence>

      {/* Quiet background warm-up progress (per-hero data), bottom-left. */}
      {preload && preload.coreDone && preload.bgTotal > 0 && preload.bgDone < preload.bgTotal && (
        <div className="fixed bottom-3 left-3 z-20 flex items-center gap-2 rounded-full border border-zinc-800 bg-zinc-900/90 px-3 py-1.5 text-[11px] text-zinc-500 shadow-lg">
          <span className="h-3 w-3 animate-spin rounded-full border-2 border-zinc-700 border-t-emerald-400" />
          Caching hero data {preload.bgDone}/{preload.bgTotal}
        </div>
      )}

      <AnimatePresence>
        {settingsOpen && (
          <motion.div
            className="fixed inset-0 z-40 flex items-center justify-center bg-black/60 p-6 backdrop-blur-sm"
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0 }}
            onClick={() => setSettingsOpen(false)}
          >
            <motion.div
              className="w-full max-w-2xl"
              initial={{ scale: 0.97, y: 8 }}
              animate={{ scale: 1, y: 0 }}
              exit={{ scale: 0.97, y: 8 }}
              transition={{ type: "spring", stiffness: 400, damping: 32 }}
              onClick={(e) => e.stopPropagation()}
            >
              <SetupSection
                settings={settings}
                update={updateSettings}
                onClose={() => setSettingsOpen(false)}
                onRefreshVanilla={refreshVanilla}
                onAutodetect={autodetect}
                onSavePack={savePackTo}
                onLoadPack={loadPackFrom}
              />
            </motion.div>
          </motion.div>
        )}
      </AnimatePresence>
    </div>
  );
}
