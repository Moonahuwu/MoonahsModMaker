import { useEffect, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { openUrl } from "@tauri-apps/plugin-opener";
import { validateSetup } from "../lib/api";
import type { SetupCheck } from "../lib/api";
import type { Settings } from "../lib/settings";

/** The tool's GameBanana page — the credits chip links here. */
const GAMEBANANA_URL = "https://gamebanana.com/tools/23422";

function Field({
  label,
  value,
  onChange,
  hint,
  onBrowse,
  error,
}: {
  label: string;
  value: string;
  onChange: (v: string) => void;
  hint?: string;
  /** Optional picker - typing paths by hand is where support cases start. */
  onBrowse?: () => void;
  /** Validation verdict for this field (why it's wrong) - shown in red. */
  error?: string;
}) {
  return (
    <label className="flex flex-col gap-1">
      <span className="text-xs font-medium text-zinc-400">{label}</span>
      <div className="flex gap-1.5">
        <input
          value={value}
          onChange={(e) => onChange(e.target.value)}
          spellCheck={false}
          className={`w-full rounded-md border bg-zinc-950 px-3 py-1.5 text-xs text-zinc-200 outline-none transition focus:border-violet-500/70 ${
            error ? "border-red-500/60" : "border-zinc-700/80"
          }`}
        />
        {onBrowse && (
          <button
            type="button"
            onClick={onBrowse}
            title="Browse…"
            className="shrink-0 rounded-md border border-zinc-700/80 px-2.5 text-xs text-zinc-300 transition hover:border-zinc-500 hover:text-white"
          >
            …
          </button>
        )}
      </div>
      {error ? (
        <span className="text-[10px] text-red-300/90">✗ {error}</span>
      ) : (
        hint && <span className="text-[10px] text-zinc-600">{hint}</span>
      )}
    </label>
  );
}

function Chip({ label, ok }: { label: string; ok: boolean | null }) {
  const cls =
    ok === null
      ? "border-zinc-700 text-zinc-500"
      : ok
        ? "border-emerald-600/40 bg-emerald-500/5 text-emerald-300"
        : "border-red-700/50 bg-red-500/5 text-red-300";
  return (
    <span
      className={`inline-flex items-center gap-1.5 rounded-full border px-2.5 py-1 text-[11px] font-medium ${cls}`}
    >
      <span>{ok === null ? "•" : ok ? "✓" : "✗"}</span>
      {label}
    </span>
  );
}

/** One settings card: uppercase mini-title + optional badge, content below. */
function Section({
  title,
  badge,
  hint,
  children,
}: {
  title: string;
  badge?: React.ReactNode;
  hint?: string;
  children: React.ReactNode;
}) {
  return (
    <section className="rounded-xl border border-zinc-800 bg-zinc-950/50 p-4">
      <h3 className="flex items-center gap-2 text-[11px] font-bold uppercase tracking-widest text-zinc-400">
        {title}
        {badge}
      </h3>
      {hint && <p className="mt-0.5 text-[10px] text-zinc-600">{hint}</p>}
      <div className="mt-3">{children}</div>
    </section>
  );
}

/** Checkbox row with an aligned title + description. */
function Toggle({
  checked,
  onChange,
  title,
  desc,
  accent = "accent-emerald-500",
}: {
  checked: boolean;
  onChange: (v: boolean) => void;
  title: string;
  desc: string;
  accent?: string;
}) {
  return (
    <label className="flex cursor-pointer items-start gap-2.5 rounded-lg px-2 py-1.5 transition hover:bg-zinc-900/60">
      <input
        type="checkbox"
        checked={checked}
        onChange={(e) => onChange(e.target.checked)}
        className={`mt-0.5 ${accent}`}
      />
      <span className="min-w-0">
        <span className="block text-xs font-medium text-zinc-300">{title}</span>
        <span className="block text-[10px] leading-4 text-zinc-600">{desc}</span>
      </span>
    </label>
  );
}

/** Discord mark (outline-style, currentColor). */
function DiscordIcon({ className }: { className?: string }) {
  return (
    <svg viewBox="0 0 24 24" fill="currentColor" className={className} aria-hidden>
      <path d="M20.317 4.37a19.79 19.79 0 0 0-4.885-1.515.074.074 0 0 0-.079.037c-.21.375-.444.865-.608 1.25a18.27 18.27 0 0 0-5.487 0 12.64 12.64 0 0 0-.617-1.25.077.077 0 0 0-.079-.037A19.736 19.736 0 0 0 3.677 4.37a.07.07 0 0 0-.032.027C.533 9.046-.32 13.58.099 18.058a.082.082 0 0 0 .031.056 19.9 19.9 0 0 0 5.993 3.03.078.078 0 0 0 .084-.028c.462-.63.873-1.295 1.226-1.994a.076.076 0 0 0-.041-.106 13.107 13.107 0 0 1-1.872-.892.077.077 0 0 1-.008-.128c.126-.094.252-.192.372-.291a.074.074 0 0 1 .077-.01c3.928 1.793 8.18 1.793 12.062 0a.074.074 0 0 1 .078.01c.12.098.246.198.373.292a.077.077 0 0 1-.006.127 12.3 12.3 0 0 1-1.873.892.077.077 0 0 0-.041.107c.36.698.772 1.362 1.225 1.993a.076.076 0 0 0 .084.028 19.84 19.84 0 0 0 6.002-3.03.077.077 0 0 0 .032-.054c.5-5.177-.838-9.674-3.549-13.66a.06.06 0 0 0-.031-.03ZM8.02 15.33c-1.183 0-2.157-1.085-2.157-2.419 0-1.333.956-2.419 2.157-2.419 1.21 0 2.176 1.096 2.157 2.42 0 1.333-.956 2.418-2.157 2.418Zm7.975 0c-1.183 0-2.157-1.085-2.157-2.419 0-1.333.955-2.419 2.157-2.419 1.21 0 2.176 1.096 2.157 2.42 0 1.333-.946 2.418-2.157 2.418Z" />
    </svg>
  );
}

/** Setup panel content (rendered inside the settings modal). */
export function SetupSection({
  settings,
  update,
  onClose,
  onRefreshVanilla,
  onAutodetect,
  onSavePack,
  onLoadPack,
}: {
  settings: Settings;
  update: (patch: Partial<Settings>) => void;
  onClose: () => void;
  onRefreshVanilla: () => Promise<unknown>;
  onAutodetect: () => Promise<unknown>;
  onSavePack: (dir: string) => Promise<void>;
  onLoadPack: (dir: string) => Promise<void>;
}) {
  const [checks, setChecks] = useState<Record<string, boolean | null>>({});
  const [busy, setBusy] = useState<null | "detect" | "refresh">(null);
  const [packBusy, setPackBusy] = useState<null | "save" | "load">(null);

  async function runPack(which: "save" | "load") {
    const dir = settings.sharedPackDir.trim();
    if (!dir) return;
    setPackBusy(which);
    try {
      await (which === "save" ? onSavePack(dir) : onLoadPack(dir));
    } finally {
      setPackBusy(null);
    }
  }

  async function browsePackDir() {
    const sel = await open({ directory: true, title: "Pick your shared pack folder (the repo clone)" });
    if (typeof sel === "string") update({ sharedPackDir: sel });
  }

  async function browseBlender() {
    const sel = await open({
      title: "Pick blender.exe (the program itself, not its folder)",
      filters: [{ name: "Blender", extensions: ["exe"] }],
    });
    if (typeof sel === "string") update({ blenderPath: sel });
  }

  async function run(which: "detect" | "refresh", fn: () => Promise<unknown>) {
    setBusy(which);
    try {
      await fn();
    } finally {
      setBusy(null);
    }
  }

  // Setup verdicts by KIND (a folder in the Game pak box "exists" but breaks
  // every helper call) - each failing field carries a reason and, where the
  // app can derive the right value, a one-click fix.
  const [verdicts, setVerdicts] = useState<SetupCheck | null>(null);
  const probe = [
    ["Compiler", "compiler"],
    ["Game", "game"],
    ["VPK helper", "vpkHelper"],
    ["Game data", "events"],
    ["Game pak", "deadlockPak"],
    ["Addons", "addonsDir"],
    ["Addon name", "addonName"],
    ["Sound folder", "soundFolder"],
  ] as const;

  useEffect(() => {
    let cancelled = false;
    validateSetup({
      csdkRoot: settings.csdkRoot,
      addonName: settings.addonName,
      vpkHelperPath: settings.vpkHelperPath,
      deadlockPak: settings.deadlockPak,
      addonsDir: settings.addonsDir,
      soundFolder: settings.soundFolder,
      vanillaRoot: settings.vanillaRoot,
    })
      .then((res) => {
        if (cancelled || !res) return;
        setVerdicts(res);
        const map: Record<string, boolean | null> = {};
        probe.forEach(([label, key]) => (map[label] = res[key]?.ok ?? null));
        setChecks(map);
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [
    settings.csdkRoot,
    settings.addonName,
    settings.vpkHelperPath,
    settings.deadlockPak,
    settings.addonsDir,
    settings.soundFolder,
    settings.vanillaRoot,
  ]);
  const reasonFor = (key: keyof SetupCheck): string | undefined => {
    const v = verdicts?.[key];
    return v && !v.ok ? (v.reason ?? "check this path") : undefined;
  };
  const fixFor = (key: keyof SetupCheck): string | undefined => {
    const v = verdicts?.[key];
    return v && !v.ok && v.fix ? v.fix : undefined;
  };
  const applyFix = (key: keyof SetupCheck) => {
    const fix = fixFor(key);
    if (!fix) return;
    if (key === "vpkHelper") update({ vpkHelperPath: fix });
    else if (key === "deadlockPak") update({ deadlockPak: fix });
    else if (key === "addonsDir") update({ addonsDir: fix });
    else if (key === "addonName") update({ addonName: fix });
    else if (key === "soundFolder") update({ soundFolder: fix });
  };

  return (
    <div className="flex max-h-[88vh] w-full max-w-2xl flex-col rounded-2xl border border-zinc-800 bg-zinc-900 shadow-2xl">
      <header className="flex items-center justify-between gap-4 border-b border-zinc-800 px-6 py-4">
        <h2 className="text-lg font-semibold text-zinc-100">Settings</h2>
        <button
          onClick={onClose}
          aria-label="Close settings"
          className="rounded-md px-2 py-1 text-zinc-500 transition hover:bg-zinc-800 hover:text-zinc-200"
        >
          ✕
        </button>
      </header>

      <div className="flex min-h-0 flex-1 flex-col gap-4 overflow-y-auto px-6 py-4">
        <Section title="Preferences">
          <div className="flex flex-col gap-1">
            <Toggle
              checked={settings.compareByDefault}
              onChange={(v) => update({ compareByDefault: v })}
              title="Compare to original by default"
              desc="Open the per-track original-vs-yours waveform panel automatically on each song."
            />
            <Toggle
              checked={settings.enableJumpscares}
              onChange={(v) => update({ enableJumpscares: v })}
              title="UI mods (MoonahMasterUI)"
              desc="Show the UI mods tabs (Jumpscares, Death media, Ability hit / miss) without the mod installed: start from a blank template, add your own videos and sounds, and compiling generates the whole mod for you. The tabs always show when the mod is detected in your addons."
            />
            <Toggle
              checked={settings.showAbilityChance}
              onChange={(v) => update({ showAbilityChance: v })}
              title="Ability video chance slider"
              desc="Show a chance slider on the Ability hit / miss tab. Off, every watched hit or miss plays its video (100%)."
            />
          </div>
        </Section>

        <Section
          title="Shared Pack"
          hint="Work on one mod pack with a friend: point both apps at a clone of the same GitHub repo (GitHub Desktop is the easy way). Save writes the current profile plus every file it uses into the folder; after they pull, Load brings it into their app as a profile."
        >
          <div className="flex flex-col gap-2">
            <Field
              label="Pack folder (your copy of the shared repo)"
              value={settings.sharedPackDir}
              onChange={(v) => update({ sharedPackDir: v })}
            />
            <div className="flex flex-wrap gap-2">
              <button
                onClick={() => void browsePackDir()}
                className="rounded-md border border-zinc-700 bg-zinc-800/60 px-3 py-1.5 text-xs font-medium text-zinc-300 transition hover:bg-zinc-700/60"
              >
                Browse…
              </button>
              <button
                onClick={() => void runPack("save")}
                disabled={packBusy !== null || !settings.sharedPackDir.trim()}
                title="Write the active profile and all its files into the pack folder, then commit and push it to share"
                className="rounded-md border border-emerald-500/40 bg-emerald-500/10 px-3 py-1.5 text-xs font-medium text-emerald-200 transition hover:bg-emerald-500/20 disabled:opacity-50"
              >
                {packBusy === "save" ? "Saving…" : "Save profile to pack"}
              </button>
              <button
                onClick={() => void runPack("load")}
                disabled={packBusy !== null || !settings.sharedPackDir.trim()}
                title="Read the pack folder's profile into this app (pull the repo first to get the latest)"
                className="rounded-md border border-sky-500/40 bg-sky-500/10 px-3 py-1.5 text-xs font-medium text-sky-200 transition hover:bg-sky-500/20 disabled:opacity-50"
              >
                {packBusy === "load" ? "Loading…" : "Load profile from pack"}
              </button>
            </div>
            <p className="text-[10px] text-zinc-600">
              Files over 100 MB need Git LFS on GitHub. The pack writes a .gitattributes covering the big types - run "git lfs install" once per machine before the first push.
            </p>
          </div>
        </Section>

        <Section
          title="Experimental"
          badge={
            <span className="rounded bg-amber-500/15 px-1.5 py-0.5 text-[10px] font-medium normal-case tracking-normal text-amber-300">
              WIP
            </span>
          }
          hint="Unfinished features, off by default. Expect rough edges."
        >
          <div className="flex flex-col gap-1">
            <Toggle
              checked={settings.experimentalEffects}
              onChange={(v) => update({ experimentalEffects: v })}
              title="Effects (VFX / particle recolor)"
              desc="Show the Effects tab and per-item effect recoloring. Very work-in-progress."
              accent="accent-amber-500"
            />
            <Toggle
              checked={settings.experimentalMaterialFx}
              onChange={(v) => update({ experimentalMaterialFx: v })}
              title="Material effects (space glow)"
              desc="Adds an fx dropdown to Model Replacement texture rows - e.g. a glowing, drifting starfield on any part. Ships with a built-in starfield, no texture needed."
              accent="accent-amber-500"
            />
            <Toggle
              checked={settings.experimentalAutoRig}
              onChange={(v) => update({ experimentalAutoRig: v })}
              title="Auto-rig and Fix model (Blender)"
              desc="Adds the Auto-rig a model and Fix model automatically buttons to Model Replacement. Both drive Blender headlessly. Results depend heavily on the input - pose, scale, existing rigging - so treat them as a starting point, not a guarantee."
              accent="accent-amber-500"
            />
            <Toggle
              checked={settings.experimentalServer}
              onChange={(v) => update({ experimentalServer: v })}
              title="Custom Server (config editor / randomizer / hosting)"
              desc="Show the Custom Server tab: gameplay config edits, the randomizer, one-click hosting and the F8 in-game menu."
              accent="accent-amber-500"
            />
            <Toggle
              checked={settings.experimentalUiMaster}
              onChange={(v) => update({ experimentalUiMaster: v })}
              title="UI Master (edit the game's UI files)"
              desc="Browse and edit the game's panorama layouts/styles directly. VERY experimental - a bad edit can break the in-game UI until the mod is removed."
              accent="accent-amber-500"
            />
            <Toggle
              checked={settings.experimentalEasyCompile}
              onChange={(v) => update({ experimentalEasyCompile: v })}
              title="Easy Compile (compile any file)"
              desc="Show the Easy Compile tab: drop images, audio, or panorama/config sources and get their compiled _c files in a folder of your choice."
              accent="accent-amber-500"
            />
            <Toggle
              checked={settings.experimentalModCombiner}
              onChange={(v) => update({ experimentalModCombiner: v })}
              title="Mod combiner (bundle other mods)"
              desc="Show the Mod combiner tab: bundle other mods' .vpk files into your compiled pack. The tab stays visible while mods are already bundled."
              accent="accent-amber-500"
            />
            <Toggle
              checked={settings.experimentalPatchFix}
              onChange={(v) => update({ experimentalPatchFix: v })}
              title="Fix for new patch button"
              desc="Show the one-click fix in the compile bar: after a game update it re-pulls the game's sound data, repairs tracks that drifted, finds new sound events and recompiles. Off, the button stays hidden - your compiles still pick up fresh game sound data by themselves."
              accent="accent-amber-500"
            />
            <Toggle
              checked={settings.showExperimentalHeroes}
              onChange={(v) => update({ showExperimentalHeroes: v })}
              title="Show experimental heroes"
              desc="Reveal disabled / in-development heroes (unreleased, may lack data) in the Heroes tab."
              accent="accent-amber-500"
            />
            <Toggle
              checked={settings.showUnusedPosters}
              onChange={(v) => update({ showUnusedPosters: v })}
              title="Show unused poster assets"
              desc="Reveal poster sheets/regions marked unused in the Wall Art tab. Unused means no MAP geometry samples them - but some still appear in game on sign props and models (camp signs, boards), which the map scan cannot see. Replacing an unused region still compiles and works; others are genuinely cut content (Neon Prime leftovers)."
              accent="accent-amber-500"
            />
          </div>
        </Section>

        <Section
          title="Paths & Tools"
          hint="Green = the path is the right kind of thing and exists. Red = what's wrong, with a Fix button when the app can tell where it should point."
        >
          <div className="flex flex-wrap items-center gap-1.5">
            {probe.map(([label, key]) =>
              (key === "addonName" || key === "soundFolder") && checks[label] !== false ? null : (
                <Chip key={label} label={label} ok={checks[label] ?? null} />
              ),
            )}
          </div>
          {verdicts && probe.some(([, key]) => !verdicts[key].ok) && (
            <ul className="mt-2 flex flex-col gap-1">
              {probe
                .filter(([, key]) => !verdicts[key].ok)
                .map(([label, key]) => (
                  <li
                    key={key}
                    className="flex flex-wrap items-center gap-2 text-[11px] text-red-300/90"
                  >
                    <span>
                      <span className="font-semibold">{label}:</span> {verdicts[key].reason}
                    </span>
                    {fixFor(key) && (
                      <button
                        onClick={() => applyFix(key)}
                        title={"Set it to " + fixFor(key)}
                        className="rounded border border-emerald-500/40 bg-emerald-500/10 px-2 py-0.5 text-[10px] font-medium text-emerald-200 transition hover:bg-emerald-500/20"
                      >
                        Fix it
                      </button>
                    )}
                  </li>
                ))}
            </ul>
          )}
          <div className="mt-3 flex flex-wrap gap-2">
            <button
              onClick={() => void run("detect", onAutodetect)}
              disabled={busy !== null}
              className="rounded-md border border-violet-500/40 bg-violet-500/10 px-3 py-1.5 text-xs font-medium text-violet-200 transition hover:bg-violet-500/20 disabled:opacity-50"
            >
              {busy === "detect" ? "Detecting…" : "✦ Auto-detect paths"}
            </button>
            <button
              onClick={() => void run("refresh", onRefreshVanilla)}
              disabled={busy !== null}
              title="Decompile the current game's soundevents so compile uses live data (fixes outdated stock tracks)"
              className="rounded-md border border-sky-500/40 bg-sky-500/10 px-3 py-1.5 text-xs font-medium text-sky-200 transition hover:bg-sky-500/20 disabled:opacity-50"
            >
              {busy === "refresh" ? "Refreshing…" : "⟳ Refresh game data"}
            </button>
          </div>
          <div className="mt-4 grid grid-cols-1 gap-3 md:grid-cols-2">
            <Field
              label="CSDK root"
              value={settings.csdkRoot}
              onChange={(v) => update({ csdkRoot: v })}
              hint="the compile tools folder (the one holding game/bin_tools) - the first-run setup downloads it"
              error={reasonFor("compiler") ?? reasonFor("game")}
            />
            <Field
              label="Addon name"
              value={settings.addonName}
              onChange={(v) => update({ addonName: v })}
              hint="just a name, e.g. eim_intro_music - the work folder the app creates under the CSDK (citadel_addons/<name>)"
              error={reasonFor("addonName")}
            />
            <Field
              label="VPK helper (.dll/.exe)"
              value={settings.vpkHelperPath}
              onChange={(v) => update({ vpkHelperPath: v })}
              error={reasonFor("vpkHelper")}
            />
            <Field
              label="CS2 install (Workshop Tools)"
              value={settings.cs2Root}
              onChange={(v) => update({ cs2Root: v })}
              hint="Only for Model Replacement - the Counter-Strike Global Offensive folder"
            />
            <Field
              label="Game pak (pak01_dir.vpk)"
              value={settings.deadlockPak}
              onChange={(v) => update({ deadlockPak: v })}
              hint="the pak01_dir.vpk FILE in Deadlock/game/citadel - all game data (sounds, heroes, textures) is read from it"
              error={reasonFor("deadlockPak")}
            />
            <Field
              label="ffmpeg path (blank = PATH)"
              value={settings.ffmpegPath}
              onChange={(v) => update({ ffmpegPath: v })}
            />
            <Field
              label="Source2Viewer path (optional)"
              value={settings.source2ViewerPath}
              onChange={(v) => update({ source2ViewerPath: v })}
              hint="VRF's Source2Viewer.exe - enables 'Open in real viewer' for effects"
            />
            <Field
              label="Blender path (optional)"
              value={settings.blenderPath}
              onChange={(v) => update({ blenderPath: v })}
              onBrowse={() => void browseBlender()}
              hint="blender.exe (the install folder also works) - powers auto-rig and Fix model. Blank = found automatically (Steam / Program Files). The Microsoft Store version can't be used - install from blender.org or Steam"
            />
            <Field
              label="Sound folder (content-relative)"
              value={settings.soundFolder}
              onChange={(v) => update({ soundFolder: v })}
              hint="where your tracks live INSIDE the mod, e.g. sounds/music/match_intro - not a folder on your disk"
              error={reasonFor("soundFolder")}
            />
            <Field
              label="Vanilla soundevents root"
              value={settings.vanillaRoot}
              onChange={(v) => update({ vanillaRoot: v })}
              hint="dir with soundevents/ - filled by Refresh game data (or your community files with other mods' entries)"
              error={reasonFor("events")}
            />
            <Field
              label="Output dir"
              value={settings.outputDir}
              onChange={(v) => update({ outputDir: v })}
            />
            <Field
              label="Deadlock addons folder"
              value={settings.addonsDir}
              onChange={(v) => update({ addonsDir: v })}
              hint="game/citadel/addons - where 'Install to game' copies the .vpk (created on first install if missing)"
              error={reasonFor("addonsDir")}
            />
          </div>
        </Section>
      </div>

      {/* Credits */}
      <footer className="flex flex-wrap items-center gap-3 border-t border-zinc-800 px-6 py-3">
        <span className="text-[11px] text-zinc-500">
          Made by <span className="font-semibold text-zinc-300">Moonah</span>
        </span>
        <span
          title="Discord"
          className="inline-flex items-center gap-1.5 rounded-full border border-indigo-500/40 bg-indigo-500/10 px-2.5 py-1 text-[11px] font-medium text-indigo-300"
        >
          <DiscordIcon className="h-3.5 w-3.5" />
          moonah00
        </span>
        {GAMEBANANA_URL ? (
          <button
            onClick={() => void openUrl(GAMEBANANA_URL)}
            className="inline-flex items-center gap-1.5 rounded-full border border-yellow-500/40 bg-yellow-500/10 px-2.5 py-1 text-[11px] font-medium text-yellow-300 transition hover:bg-yellow-500/20"
          >
            GameBanana
          </button>
        ) : (
          <span
            title="GameBanana page coming soon"
            className="inline-flex items-center gap-1.5 rounded-full border border-zinc-700 px-2.5 py-1 text-[11px] text-zinc-600"
          >
            GameBanana - soon
          </span>
        )}
        <span className="ml-auto text-[10px] text-zinc-700">Moonah's Mod Maker</span>
      </footer>
    </div>
  );
}
