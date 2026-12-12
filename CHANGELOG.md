# Moonahs Mod Maker - Changelog

All notable changes since 1.0.4. Download: https://gamebanana.com/tools/23422

## 1.5.5 (2026-10-20)

### New: a warning when installed mods hide new game sounds
- A mod that ships its own copy of a shared sound file (music, gameplay, UI, a hero's sounds) replaces the game's copy completely. After a game update that copy is out of date, so every sound the update added stays silent, with nothing telling you why. The compile bar now checks your installed mods against the game and shows "N game sounds can't play" with the mods and files responsible. Details lists them, for example "pak02_dir.vpk hides 41: breakables (13), music (8), gameplay (6)...".
- Usually the fix is to compile and install again: your fresh build in a lower slot covers the files it ships. For someone else's mod, update it or take it out of the addons folder.

### "Fix for new patch" moved to Settings
- The one-click "Game updated - fix my mods" button no longer pops up in the compile bar after a game update; it was too unreliable to put in front of everyone. Turn it on under Settings > Experimental > "Fix for new patch button" to get it (and its copy under the compile bar's options) back. Your compiles still pick up fresh game sound data by themselves.

### Deadlock update 2026-11-27
- Checked against the new game build (version 6880): every hero's cards, ability icons, sounds, voice lines and name logo; every curated sound slot and pin; hero textures, posters, icons, animated paintings, model attachments and the sound compile all still build. No new playable hero (Fortuna, Graf and Opera are in the files but disabled).
- Particle Guide data regenerated: 95 new effects, 156 removed ones dropped.

### Wall Art: up to date with the 2026-11-27 game, coloured graffiti, and fewer false "unused"
- Re-mined from the current maps (game version 6880).
- Graffiti and decals now show the colours the map actually draws them in. Most graffiti sheets are white in the texture and get their colour from each spot on the map, so the green tag by the base was only ever white in the app. Regions get coloured dots, and the region panel lists its in-game colours: click one to preview the art in it. The game multiplies your art by that colour too, so light art takes it on.
- Art the maps show as part of a bigger placement (one tag on a composite sheet, one sign in a strip) is no longer marked unused, and those smaller regions can be clicked even where they sit inside a bigger one.
- The illuminated signs come in blue, orange, purple, yellow and a tintable version that all share one sheet. A replacement now changes every colour version instead of only the first.

### New: ability-miss videos (Jumpscares tab)
- A third trigger next to Jumpscares and Deaths: "Ability misses". The mod watches the HUD's ability progress bar (the one that shows the ability name while it runs, for example Holliday's Spirit Lasso) and plays a video when that bar ends well before it fills, which is what a wasted cast looks like. Deaths that cut a window short are ignored.
- Each entry says which ability to watch (the bar's HUD class such as `ability_gravity_lasso`, or the name it displays, or empty for any ability) and optionally the hero (`hero_astro` for Holliday). Side banner or fullscreen, with a sound from the shared library, like the other entries.
- An "ability debug log" option prints every watched window (length, how far the bar got, hit or miss verdict) to the game console as `[MoonahUI] ability ...`, and the in-game mod menu (the gear in the ESC menu) gets matching controls plus test buttons. Every watched hit or miss plays its video; an "Ability video chance slider" preference in Settings adds a chance knob for those who want one.
- Importing an installed MoonahMasterUI pak brings these entries back too.
- The miss rule is time, in two steps: the ability bar vanishing within the entry's "Miss window" is a cast that may have missed, then the mod waits the "Hit grace" for the bar to come back, which it does on a hit (Spirit Lasso shows the bar for the cast and again for the pull). Back = hit, still gone = miss, and every video chooses "on miss" or "on hit", so a hit can play its own video the instant the lasso connects. Each entry has a Watch dropdown of supported abilities, each with its own measured timing (Holliday's Spirit Lasso: 0.55 s window, 0.27 s grace; more heroes as they get measured), and the in-game mod menu gets "Miss window ms" and "Hit grace ms" steppers per video so both can be tuned live while the debug log shows what each cast measured.
- Every video and image (jumpscares, deaths, ability videos) gets an Advanced fold with how it comes in: slide, fade or pop, with separate in and out lengths, so a reaction clip can snap in and leave fast while a death screen keeps its slow slide. Ability videos default to a quick 0.25 s in / 0.2 s out.
- Fix: ability hit / miss videos stopped working after loading into a match or the sandbox (they only worked in the lobby). The mod had latched onto the lobby HUD's ability bars, and the map load could kill its timer outright. It now re-checks the live HUD every few seconds, follows the new bars, and every trigger loop recovers from errors instead of stopping silently.
- Every entry can draw "over HUD": above the ability bar and health bar instead of behind them, so a badge really sits on the ability icon. New ability entries have it on; jumpscares and death media keep drawing under the HUD unless you flip it.
- A Blink option on every entry: visible for the on time, hidden for the off time (0.7 s / 0.3 s by default), repeating for the whole show time. Stacks with motion.
- New "ability badge" placement: a small image or video beside the ability 4 icon (position and size editable, with live steppers in the in-game menu), plus a Motion option for any entry: spin in place or orbit the spot, with a revolution time. New ability hit / miss entries start as a spinning badge that fades in and out.
- Drag and drop works on the UI mods tabs: drop videos or images onto the open tab to add them there, and sound files to add them to the shared library.
- The in-game mod menu's gear (ESC menu, top right) is drawn at full strength instead of a faint 28% ghost, and the console says when the menu is ready or when it could not come up.
- Death media can now depend on who killed you: each death card has a "Killed by" picker. Add Sinclair, and that video plays only when Sinclair kills you, by gun or ability, bot or real player. Cards left on "any killer" play for every other death, including troopers, guardians and dying to yourself. The mod reads your killer from the kill feed and the match's top bar, and the hero names come from your game language.
- Death media has a "death probe log" checkbox that writes what the game shows about your killer to the console, for troubleshooting the above.
- Fix: importing an installed MoonahMasterUI pak lost each ability badge's vertical position.
- A "Mods" button in the game's ESC menu, right next to Settings and styled like it, opens the in-game mod menu. No more hunting for the gear.
- In-game settings now stick between game launches: every stepper and toggle in the mod menu (enable, chances, interval, miss window, hit grace, badge position and size) is saved on this PC and restored the next time the HUD loads. The game's UI has no storage of its own, so the mod keeps the values in a tiny page it opens in the game's built-in browser panel, first the copy shipped inside the pak, and if the game will not open that one, the identical copy on Moonah's GitHub Pages. The page holds the settings in its local storage and sends nothing anywhere. If neither answers within a few seconds, the menu opens on the compiled values as before. The most recent edit wins: a value you later change in Moonahs Mod Maker and recompile replaces the in-game one, and a value you only changed in game survives recompiles.
- Fix: jumpscare videos were re-encoded to webm on every compile after any change to the UI mod, even when the video itself had not changed. Each converted video is now kept until its source file changes.
- The sidebar now has a "UI mods" section with one tab per trigger: Jumpscares, Death media, Ability misses. Each tab shows its own list and settings; the sound library, pak import and mod name are shared across the three because they all build the same HUD mod.

### Heroes: a Look panel on every hero texture
- Each hero material card has a "Look" fold with three things the game's own shader can do beyond a texture swap: a colour tint over the map, a self-illum glow (strength, colour, whole material or the material's own glow mask) that blooms in game, and a solid outline colour with an optional thickness. They write the shader's real parameters into the recompiled material; everything else in the material stays as the game shipped it.

### Sounds: replacing a sound with a longer clip
- Fix: a voice line replaced by a clip longer than the original could keep playing the original in game. Hero-select lines are also played from a shared pool that asks for the original file by name, and a longer clip was saved under a new name, so that pool never saw it. A replacement now always lands on the original file, whatever its length, and a longer clip just raises that one line's length value. Recompile to pick this up.

### Model Replacement: ragdoll checks before you die in game
- The FBX check now warns when a mesh is skin-weighted to a bone the death ragdoll never simulates (root, root_motion, weapon bones): those vertices would stay frozen where the hero died and stretch across the falling body. It names the bones and meshes.
- Every build reports its ragdoll: the staged body and joint counts against the vanilla hero's, and a warning if the model somehow carries two shape or joint lists (the cause of ragdolls exploding on death).
- Fix: a model exported with "Download for Blender (.glb)" and brought back as an FBX showed up in game as a stretched, spaghetti-like skeleton. The .glb is in meters, 1/39 of the hero's size, so every vertex collapsed onto its bone. The FBX check now measures your skeleton against the hero's and stops the build with a clear "the model is in METERS" (or CENTIMETERS) message and how to fix it, and picking a .glb directly (or a model from another mod) now converts it to game units instead of building it tiny. Models built from a .glb before this need a rebuild.
- Auto-rig is much better on heroes that carry weapons or cloth, Yamato first. It used to fit your model to the hero's body plus their sword and scabbard, so on Yamato the model came out 6% too tall, sunk into the floor and shifted sideways, and its weights came from the wrong body parts. It now fits to the body alone, and weights that would land on the hero's cloth-simulation, root or weapon bones go to the body bone they belong to instead, so nothing is left hanging when the hero moves or dies. Re-rigging Yamato's own body as a test now lines up exactly (it was 2.4 units off on average).
- Fix: a hero build could sit on "compiling via the Workshop Tools" forever. The CS2 compiler runs with its window hidden, so when it stopped to wait on something (Steam not running or signed in, an open CS2 or Workshop Tools window) nothing showed, and every retry piled another stuck compiler on top. Now the build feed shows elapsed time and whether the compiler is working every 20 seconds, a compiler that does nothing for 5 minutes is stopped with a message saying what to check, everything it started is ended with it, and before each build the tab offers to end stuck compilers left from earlier tries. The feed also warns up front when Steam is not running or CS2 is open.

### Deadlock update 2026-10-20 (Nurse Harrow)
- Checked against the new game build: Nurse Harrow shows up in Heroes with her cards, ability icons, sounds and voicelines; every curated sound slot and pin still exists; hero textures, posters, name logos, animated paintings and the sound compile all still build against the new files.
- Particle Guide data regenerated from the new game files.

### New: "Enable mods" when a game update turns mods off
- Every Deadlock update writes a fresh gameinfo.gi, which removes the addons line the app added. Your installed paks stay in the addons folder but the game stops loading them, with no message anywhere.
- The compile bar now notices this and shows "Mods are not loading" with an Enable mods button that puts the line back (the old file is backed up). Pressing Install again keeps working too.

### Wall Art: Midtown diner sign
- The new diner's sign sheet (7 regions) is paintable under Signage.

## 1.5.4 (2026-10-20)

### New: save the game's original images
- Every game image the app shows can now be saved to your Downloads folder as a PNG, as a reference for making replacements.
- Heroes: hover any tile under "Hero images" (portrait cards, small and minimap icons, menu background, name logo, ability icons) and press ⤓, or "Save all" for the whole set into a "<Hero> images" folder. Hero textures have the same button. The hero grid has "Save all portraits".
- Items: "Save all icons" on the shop, and a Save button on each item's page.
- Menu Art: ⤓ on every card, and "Save original" for any `panorama/images/` path you type.
- Mod retexture: Save button for the texture you're previewing.
- Files get readable names ("Haze - Ability 1 icon.png"), never overwrite an existing file, and Wall Art keeps its existing sheet download.

### Fix: installs now work alongside Deadlock Mod Manager
- With a Deadlock Mod Manager profile active, the game only loads mods from that profile's folder (for example `addons/profile_default`), not from `addons` itself. The app used to install into `addons`, where the game never looked, so nothing changed in game.
- Install now finds the folder the game actually loads mods from and puts your pak there, next to your Mod Manager mods, without touching Mod Manager's settings. The install message says where it went.

### Fix: replaced hero name logos were invisible
- The game draws hero name logos with its own SVG renderer, which can't show pictures embedded in an SVG, so a replaced logo came out invisible on character select.
- Your logo art is now converted into shapes the game can draw. Recompile to update a logo you already replaced.

### Fix: hero names match the game
- Hero names now come from the game's own name list, so newer heroes show their real names: Deadman Danny (was "Deadpack"), Rat King (was "Ratking"), The Doorman. The hero grid sorts the way the game does.

## 1.5.3 (2026-10-18)

### Fix: game crash on launch after installing a mod
- Since the 2026-10-16 game update, installing a mod with "patch gameinfo" on made Deadlock stop at launch with "FATAL ERROR: Unable to read default keybinding configuration (user_keys_default)!". The app added the addons folder to the game's search paths in a way that made the game look for its own settings inside the addons folder, and the update made that fatal.
- The app now adds the addons folder the same way other mod managers do (with `Mod citadel` and `Write citadel`), so the game keeps reading its settings from its own folder. Verified on the live game: no error, mods load.
- Already hit by this? Update, then Install once more (with "patch gameinfo" on, the default): the app repairs the line it added before. A gameinfo that already has the full set of lines is left alone.
- The UI Master test push had the same problem and gets the same fix.

## 1.5.2 (2026-10-16)

### Game update 2026-10-16
- The update changed the format of the game's hero, ability and model data, and the app's file reader could not open it: the Heroes and Items tabs and Model Replacement failed on this patch. The reader is updated (ValveResourceFormat 20.1) and everything reads again.
- New heroes: Violet, Baba, Solomon and Deadman Danny show up in the Heroes tab with their ability cards, icons, sounds, voice lines and card art, all checked against the live game. The game still marks Violet and Baba "in development" even though they are playable, so the app now goes by whether a hero has a full kit and card art instead of that flag.
- Model Replacement: the update moved every hero's camera anchors (`standing_pivot` and `crouching_pivot` changed from -90 -90 0 to 0 0 0, and the aim and weapon attachments moved with them). The hero kits the app keeps were made from the old models, so a new build would have carried the old anchors. Kits now remember which game version they came from and re-read the hero model after an update, and a build refreshes an old kit by itself first.
- Model swaps built before an update are now marked "outdated - rebuild" in Model Replacement, and Compile warns about them, listing the anchors the game moved. Click Rebuild to fix the camera.

### New: Cursors tab
- Give the game your own mouse cursors. Since the 2026-09-29 patch Deadlock draws four cursors from image files (the pointer, the ping pointer, the shop hand and the post-game commend), and the new Cursors tab replaces any of them.
- Choose any image (PNG, JPG, WebP, GIF, BMP, TGA) per cursor, pick its size, and click on the preview to set where the cursor actually clicks. "Use for all" puts one image on all four.
- Load a cursor pack someone made: a .zip, .rar or .7z of cursor files, or a folder. Packs with several looks (for example "Player 1" to "Player 4") ask which one you want.
- "Apply to game" converts everything to the game's exact file format and writes it into the game's cursor folder. Cursors are loose files, not part of your mod pak, so they are applied from the tab and not by Compile.
- The files your cursors replace are backed up next to them, and "Restore originals" puts them back. A game update or a Steam file verify resets the cursors; the tab notices and asks you to apply again.
- "Save as a pack" writes your cursors as a zip in the shape cursor mods are shared in, with install notes.

## 1.5.1 (2026-10-04)

### Wall Art: what the game shows now, and the fireplace portrait is back
- The hideout's big fireplace painting (the Patron Portrait) was hidden as "unused": its picture overshoots the edge of its texture by a sliver, and the scan that decides what is in the game threw such placements away. It is offered again.
- Art shown on props is now counted as in game. The scan only looked at wall geometry, so posters shown on prop models (the subway advert posters: Crab Eyes, Rescue Beam, White Crow, the subway map; the campus and museum banners; a billboard) were marked unused or had no region. It now checks every model the maps reference, including the alternate skins a model can wear.
- Seven sheets the rebuilt Midtown uses were never offered and are added: the Chinatown signs (23 signs), three newer sign composites, a garage decal sheet and a campus banner under Signs & Billboards, and a new tag sheet under Graffiti. 50 new regions in total.
- Used and unused are re-checked against the 2026-10-02 maps. Every one of the 85 sheets, hideout paintings included, was compiled against the live game as a check.

### Animated Art: Midtown paintings moved to a new host after the map rebuild
- The hideout's animated portrait is unaffected by the patch: the prop it rides on is unchanged, and it was compiled against the live game again as a check.
- The 2026-09-29 Midtown rebuild baked the two props the Midtown animated signs rode on (the church archway and a trash can lid) into the map's scenery, so none of the 16 signs showed any more. 1.5 wrongly said the host was still in the map.
- The Hidden King side is back for the five surfaces the rebuilt map still has: Library Paintings #1 to #4 and the T2 Camp Painting. They now ride the plaza gate, the one prop left in the map that can host animated art. Every painting's position is measured against the map on a real compile (within 0.01 units), and art you had set on those five carries over. Not checked in game yet, so the group is marked beta.
- The other six Hidden King surfaces (the ad frames and the standee) are gone from the rebuilt map. Art saved on them is kept and shown dimmed so you can remove it, and is left out of your packs.
- The five Archmother signs stay switched off: that side of the map has no prop that can host them. The tab says so, takes no new art there, and leaves saved art out of your packs.

### Heroes: Vindicta's Small icon can be replaced
- Vindicta's Small icon slot was missing (only Minimap showed). Hers is the one hero image the game builds from a PNG instead of a PSD, and the app assembled every slot's file name assuming PSD, so it never found it. Each image slot now reads its real file from the game's own hero data, with the old naming as a fallback. Checked against the live game for all 39 heroes: every declared card, critical, gloat, small and minimap image resolves.

### Heroes: unreleased heroes no longer clutter the grid
- Since the 2026-09-29 patch the game data carries five heroes that are not out yet (no abilities, only a small placeholder portrait). They showed up on the Heroes grid and their page could only fail with "no bound abilities". A hero with no abilities is not playable and is now left off the roster; Ratking, who did get his kit on 2026-10-02, shows as normal.

### Heroes: Abrams, Lady Geist and Pocket get their "More sounds" back
- Those three heroes' sound files live under older names in the game (abrams, geist, pocket) while their internal codenames differ (atlas, ghost, synth). The "More sounds" section looked for a file named after the codename, found nothing, and cached that empty answer, so the Gunfire / Movement / other rows never appeared for them. The file is now found the same way the ability cards find their sounds. Ratking (added 2026-10-02) was checked end to end: roster, 4 ability cards with icons, 36 sound events, voice lines and card art all resolve with no changes.

## 1.5 (2026-09-30)

### Reverb no longer makes the sound almost silent
- Room, Hall and Cave reverb dropped the whole track by 28 to 35 dB in the compiled file (fine in the preview, "plays nothing" in game). The convolution filter has no dry/wet mix of its own, so the entire sound went through the impulse response and its very conservative normalization. The render now keeps the dry sound untouched, adds only the reverb tail on top with a unit-energy impulse, and finishes with a transparent safety limiter. Measured on a bell, a hit, a voice line and a broadband burst: the level now stays within about 2 dB of the dry sound at any wet amount (Cave at 100% adds up to 3 dB). The live preview uses the same mix, so what you hear is what compiles. Recompile any track that uses reverb.

### Updated for the 2026-09-29 Deadlock patch
- Every compile now merges into the game's CURRENT sound-event files: if the app's local copy of an events file is older than the game pak, it is re-fetched from the pak before merging (the compile log says "refreshed from the game pak"). Before, a copy from before the patch was used as the merge base, so the built file lacked every sound the patch added to it - those played nothing in game until "Fix for new patch" was run. Verified against the live game with a deliberately stale copy.
- Heroes and Items now follow the game automatically: the app notices when Deadlock's game files changed and rebuilds every hero / item / sound-preview cache from the live game once, so the six new heroes (Artist, Baba, Chessmaster, Deadpack, Nurse, Ratking) appear, the two removed ones (Airheart, Tokamak) disappear, and renamed ability sounds (Vindicta's whole kit, Grey Talon, Lady Geist, Pocket, Yamato, Chrono, Holliday, Mo & Krill, Viscous, Wraith, Abrams and more) show their new events. Before, those caches only ever rebuilt by hand, so a patch left the Heroes tab showing the old game forever.
- Wall Art and hero recolors work again on the new game files. The patch moved the game's shaders to a format the extraction library cannot read yet, which failed every poster and hero-texture compile with "Only VCS file versions 59 through 70 are supported". The app now reads the compile tools' own shaders instead (the ones the compiler actually uses), and falls back to generic texture names when neither is readable, so a future shader-format bump cannot take the feature down again. Verified against the real compiler: posters, Abrams and all four Ivy materials compile with the right textures.
- Sinner's Sacrifice: the game split the jackpot hit into Light and Heavy variants, moved the payout burst onto the hit's second track and gave the vault's destruction its own event. The tab follows: "Final hit (jackpot)" is now the Light twin (your track carries over), plus new Heavy, "Payout burst (heavy)", "Vault destroyed" and two "Powerup gained" slots. The generic "Kill streak" stinger no longer exists in the game (the numbered kill streak stingers remain); a track you had there stays in the project, marked as removed by the patch, instead of vanishing.
- Menu Art follows the new Play screen: the main card went square, Custom / Explore / Sandbox became compact tiles, Tutorial became Learn, and new Cancel, Roster and small Bots cards were added; the retired "Play menu rows" images are gone from the game and from the tab.
- Wall Art regions re-mined from the rebuilt Midtown, Hideout and tutorial maps (49 regions moved, 13 found, and 170 that only the retired Streets-era maps placed are now marked unused). Particle Guide data re-mined from the patch. The "weapon stat pickup" shipped pin follows its renamed event.
- Animated art: the Midtown hosts are still in the rebuilt map, but those surfaces have not been re-checked in game since the patch - the tab says so.

### Animated art: see where every surface lives
- Every empty surface tile now shows an in-game photo of its location (goldenboy44's preview shots, used with permission), and the Midtown sections carry his Hidden King and ArchMother logos - no more guessing which adframe is which. Your art still replaces the photo the moment you fill a tile.

## 1.4.1 (2026-09-04)

### Animated art: Twitter/Discord "gifs" that are secretly WebP now work
- Media saved from Twitter or Discord is often an animated WebP file (sometimes even named .gif), and ffmpeg cannot read those at all - every surface using one failed with "Cannot determine format of input". The app now detects animated WebP by its actual bytes and decodes it with the same engine Chrome uses, so those files just work - real frame timing included. Nothing to convert, nothing to rename.

## 1.4 (2026-09-03)

### Animated paintings and signs (NEW)
- Wall Art can now play a GIF or video on in-world surfaces: the big painting above the hideout fireplace, plus 16 Midtown sign surfaces across two hosts (library paintings, the item ads outside the T1 camps, adframes, standees, a square billboard) - pick a surface, pick the file, compile, done. The animation is compiled into your pack like everything else: installs with your addon, joins Shared Pack sync, no separate files. Frames pack into a texture grid and a shader expression steps through them in game; the hideout bakes the room's dim warm light in so the picture sits naturally.
- Wall Art is now its own sidebar section with two tabs, Static Art and Animated Art, and you can fill AS MANY animated surfaces as you like - every sign gets its own art, speed and fit at once (the compile rebuilds the host model with one quad and one material per animated surface). The Wall Art section sits right under Sounds, and a filled wall stays tidy: click a tile to open its settings in one compact panel, with "Apply look to all" to copy one tile's fit and speed across the whole wall. Per-surface texture size is tiered by how many surfaces animate on one host (1-2: 8192px, 3-4: 4096px, 5+: 2048px) so a fully filled wall stays easy on video memory, and hover-played video previews release their memory as soon as you move away.
- "Modified only" now correctly keeps Wall Art visible when you have poster art queued (it used to hide the tab). The Animated tab shows every surface as a tile with its REAL in-game shape, grouped by host - your art renders inside the tile exactly as it will be cropped in game (GIFs animate right in the tile, videos play on hover), the hideout tile can preview the room's lighting.
- Fit options like regular posters: Fill (crop the overflow, with a position pick), Fit (letterbox), or Stretch - plus speed (or the source's own rate) and a frame cap. A still image works too: it becomes a static picture on the surface (handy for the Midtown signs, which have no regular region). The static hideout portrait sheet points at the Animated tab with a "can be animated" tag.
- A surface that cannot be read no longer sinks the wall: the compile drops just that surface, builds the rest, and retries the dropped one automatically on your next compile. Failed extractions now report the actual ffmpeg error (and the exact command) instead of three lines of progress noise, and leftover frames from an interrupted run can never pad a later build.
- Technique, host research and surface data by goldenboy44 (leonyarov), used with permission - check out the original Dynamic Paintings web tool at gamebanana.com/tools/23828. Midtown surfaces are marked beta, matching his own tool.

### Wall Art: missing signs found, hideout paintings fixed, "unused" explained
- 13 new sheets under Signs & Billboards: the street poster collages, billboards, the museum banner, hologram and six neon boards (the game's materials/signage/ tree) were never scanned into the manifest, so a whole family of in-world posters and signs simply was not offered. They start without pre-drawn regions - use the region editor to outline the poster you want (or replace the whole sheet).
- Hideout painting sheets load again: "Couldn't load the sheet texture: no color texture in models/hideout/..." was the tab rejecting color textures that live under models/ (all four hideout sheets were hit).
- "Unused" now says what it means: no MAP geometry samples that art - but sign props and models can still show it in game (the map scan cannot see those), and replacing an unused region still compiles and works. The toggle description and the amber chips explain this now; some unused entries really are cut content.

### Jumpscares: compiling on the downloaded tools
- Compiling a Jumpscares/Deaths mod with the app-downloaded compile tools failed ("resourcecompiler exit 1" with only localization warnings shown). Two fixes: the app now stages the one tiny file the download bundle is missing (core's panorama_config.txt, taken from your own game files) before compiling - panorama UI, images and the sounds batched after them all compile again; and compile errors now show the compiler's ACTUAL error lines instead of the first warnings it printed, so the next report says what really broke. Same fix applies to UI Master pushes.

## 1.3 (2026-08-25)

### Model Replacement: ragdolls work again
- Models built through the tool had no ragdoll: the decompile that produces the editing kit reconstructs the physics BODIES (hulls and per-bone capsules) but never the JOINTS between them, so the rebuilt model compiled with an empty joint list and reviewers rejected submissions for it. The tool now reads the joints straight from the original compiled model and regenerates them into the build (cone and twist limits, friction, collision flags, exact anchors). Verified against the real compiler: the rebuilt model has the same 18 joints as vanilla Haze to within 0.0002 units. Existing kits pick this up automatically - re-pick the hero once if the build log says the kit predates the physics cache.
- "Open in ModelDoc" (and the particle editor) now tell you up front when the compile tools are the downloaded compile-only bundle: those editors need the full Deadlock SDK with the game content (game/core and the citadel pak), which the bundle does not include - before, the tools opened and died on "can't open a citadel file".

### Model Replacement: mesh files with spaces in the name
- A mesh file named with spaces or other odd characters ("Harlem Ivy after rigging.fbx") failed every build with "RenderMeshFile: ... Node ... resolve failure". The mesh is now staged under a plain name (Harlem_Ivy_after_rigging.fbx) and the build log says so - rename nothing, just build again. Reproduced and verified against the real CS2 compiler.

### Settings: paths are checked properly, and fixed for you
- Pasting a folder where the pak01_dir.vpk file belongs (or a chunk like pak01_000.vpk, a disk path in Addon name, an absolute Sound folder) used to show a green check and then fail everywhere with baffling errors ("Access to the path ... is denied", "not in cache" for every sound file). Settings now checks each path for what it needs to BE, says what is wrong right under the field, and offers a one-click Fix when it can tell where the path should point - the Game pak is found from any folder inside your Deadlock install. Auto-detect (and every start of the app) applies those fixes automatically.
- Auto-detect also finds Steam libraries on other drives (D:\SteamLibrary, F:\Games\Steam, ...) that the registry lookup misses, e.g. when the app was started as a different admin account.
- Refresh game data tells you when the Game pak is not the pak file (and where it found the real one) instead of listing every file as "not in cache". The Events chip is now "Game data" and says how to fill it.
- Installing into a fresh Deadlock that has no addons folder yet creates it instead of failing.

### Hero textures: Ivy's hollow black eyes fixed
- Recoloring or reskinning some heroes (reported on Ivy) could turn parts of them solid black - most visibly her eyes. The recompile sometimes creates small helper textures with new names, and the build left them out of the vpk; when the game couldn't find one anywhere the whole material broke. Every texture a recompiled material actually uses now ships in the vpk (verified against the real compiler on all four of Ivy's materials). Heroes like Paige only worked by luck - their helper textures happened to match files the game already has. Just recompile, nothing else to change.

### Mod combiner: import a folder, live
- Import a FOLDER of loose mod files (game layout: sounds/, particles/, materials/, ...), not just a .vpk - new "Import a folder…" button, or paste the folder path. The folder stays linked live: it is re-read on every compile, so edits you make in it land in the next build automatically - perfect for a mod you are still working on. Its card shows a "live folder" tag.
- Works with the existing "Decompile a .vpk" button as a full edit loop: decompile any mod into a folder, import that folder, then open and tweak its files freely - great for merging mods and adjusting what they override.
- Housekeeping files a working folder can carry (.git, .vscode, __MACOSX) never ship in the built vpk and stay out of the review list.

### Track editor: layers, effects, live preview
- Layers got a proper mixer: a "Length" choice per track (your clip / longest layer / custom seconds) so a long original can ring out under a short hit (anything past the end shows red-hatched), per-layer fade in/out and "duck" (lower your track while the layer plays), mute, a label column with the game's original marked as "Original", and a "Yours starts at" delay so your track can come in after the original.
- Effects on any track or layer: Reverse, Pitch (semitones and speed independently), EQ presets (radio, telephone, muffled, bass, bright, or custom), Crush, Chorus/Flanger/Tremolo, Compress, Reverb (room, hall, cave, slapback), plus Limiter and "Match loudness" (measures the game's original and matches your bite to it - works on very short clips too). Effects apply live while the preview plays; the compiled sound is rendered by ffmpeg with the same settings.
- Editor feel: typed start/end fields, Space to play, [ and ] to set the trim at the playhead, arrow-key nudging, Ctrl+Z undo, loop tracks preview looped, a level meter with a clip warning, and "Match length" to trim exactly to the original.

### Sounds: every sound event, Most used vs All
- Every sound tab now has a "Most used | All" switch. Most used is the curated set plus anything you pinned or changed; All lists every sound event the tab covers (grouped by game file, searchable, with a preview button) and turns any of them into a normal slot the moment you open it. Layered and per-track sounds (the hideout ambience close/mid/far layers, the 8-track events) are listed as their own rows.
- Pin any sound (the flag on a row or a slot) to put it in Most used. "Reset pins to shipped" goes back to the set the app ships with. The shipped set now includes the stat-box and crate breaks, the stat / soul pickups, souls gained, hit / kill / death feedback, parry, shield break, stun, zipline, trooper and guardian sounds, and two ambience loops.
- New Combat tab: the hit, hurt, status-effect and player feedback sounds (damage, status_effects and player files) live there now; the crit slots moved over with their tracks. Gameplay keeps last hit, deny, souls and the rest of gameplay.vsndevts. Map SFX, Ambience and NPCs are always visible too.
- Misc / Search: one "Find a sound" box over every sound event in the game (event name, file, or a plain word like crate or gold), grouped by tab, with a Go-to-tab jump that opens the sound right where it lives.

### Sounds: Rift
- The four "In the rift" loop slots (main, contested, blocked, approaching/FX) are real random pools now: add several tracks to a layer and the game picks one at random each time it starts, like every other slot. Before, only the first track of a layer ever played. Your existing rift tracks carry over untouched - just recompile. (Loop tracks still want Looping turned on.)

### Heroes
- Billy: the tracks you had on "Blasted (E)" from the old flat Heroes tab now show up on Billy's Blasted card (Ambient Looping) - they were compiling but invisible in the drill-in, with an empty twin slot next to them. Pack Builder module membership follows.
- Ability cards no longer pull a hero's regular gun, reload, zoom and landing sounds onto an ability just because the ability also fires the gun (Grey Talon's Rain of Arrows listed his whole rifle; Werewolf's Slamfire listed the regular rifle shots). Those live in "More sounds" under Gunfire / Movement.
- Sounds whose Valve original is a file borrowed from somewhere else (Billy's Blasted healing plays Rescue Beam's heal clip; Slork's invisibility uses Haze's smoke bomb; Ivy's air drop uses Stasis Bomb / Silence Wave) now say so under the slot instead of looking mis-filed. They are the real game data: replacing one only changes that hero event.
- Three ability sounds that showed with an empty title (Grey Talon / Shiv / Slork impact rows) are named now.

## 1.2 (2026-08-18)

### Model Replacement
- Use models from other mods: pick any mod's pak01_dir.vpk, choose a model inside, and the app extracts it with its textures and converts it for your target - e.g. turn a soul container mod into an urn mod. No fbx/dmx needed. The mesh picker also accepts .glb/.gltf files directly (converted via Blender).
- The Build button now streams every step live and tells you the expected time (fast build 1 to 3 minutes, full 10 to 20) - it looked stuck before. A genuinely stuck compiler is stopped after 40 minutes with what to check.
- The CS2 Workshop Tools banner now checks that the Workshop Tools DLC is actually installed, not just that CS2 is (a CS2 install without the DLC used to fail only at Build), and has one-click Steam buttons to install CS2 and the DLC.
- Auto-rig and Fix model moved behind Settings > Experimental ("Auto-rig and Fix model (Blender)"), off by default. Two fixes for how they broke models: Auto-rig refuses a model that is already rigged to the hero instead of throwing the rigging away, and Fix model converts meter/centimeter scenes to game units so the result isn't tiny or huge.
- Fixed: a pack containing only a model swap could not compile (the Compile button stayed off until some unrelated content existed).

### Heroes
- Fixed missing hero backgrounds for Paige and Lady Geist (the game stores them under different names).
- Fixed the Textures section disappearing for Infernus: his materials live in a different folder than his model. Material lists now come straight from the model, which also makes them more accurate for a few other heroes.

### Pack Builder
- Bundled mod rows have a "contents" expander: see every model, particle, sound and file inside the vpk, and exclude the parts you don't want shipped (per file or per category). Exclusions apply to compiles and module exports; the vpk on disk is never changed.
- Search box: find any content by name, kind or tab, shown inside whichever module holds it.

### Compile
- Model swaps count in the "Your pack" summary.

## 1.1.1 (2026-08-13)

- Auto-rig / Fix model: a Blender path pointing at the install FOLDER now finds blender.exe inside it automatically - the "Access is denied (os error 5)" error this caused is gone. Quotes from Explorer's "Copy as path" are handled too.
- If Blender came from the Microsoft Store (which Windows blocks other apps from launching), the error now says exactly that and points at blender.org / Steam instead of "os error 5".
- The Blender path setting gained a Browse button that picks blender.exe directly.
- Wall Art: new "Reset sheet" button removes every replacement and hidden decal on a sheet at once (with a confirm step).
- Wall Art: every removal now tells you the original poster is back after the next Compile + Install - on Remove, Unhide, and deleting a custom region.

## 1.1 (2026-08-12)

### Model Replacement
- Replace the game's OBJECTS too, not just heroes: the urn, crates, soul containers and map props, with a picker that shows real renders of each object. The original's physics and behaviour are kept.
- Auto-rig: pick any model (fbx/obj/glb) and the app binds it to the hero's skeleton for you via Blender, found automatically - no rigging skills needed. Works best on humanoid-ish models.
- 3D preview of the real in-game model, plus "Download for Blender (.glb)" to start modeling from the original. The turntable is opt-in so the app stays smooth.
- Extra bones are officially fine: tails and physics chains build in and ride with their parent bone (proven against the real compiler). The old advice telling you to remove them is gone.
- New "Fix model automatically" button when a model fails the checks: Blender bakes un-applied transforms, strips vertex colors, fixes .001 names and binds loose physics meshes - your rigging and meshes are kept, nothing is deleted.
- Material FX: give any part a "space glow" (the animated starfield look, with classic or NASA Hubble star sets, a color slider, and speed/brightness tuning), cosmic veil, pulse glow, glass, ghost, fabric sheen or flat toon - on your own textures or on top of the game's materials.
- My Textures fixes: .jpeg and odd-sized images now work (auto-rescaled), textures auto-detect from the model file and its folder, and the app says so when a model carries none.
- Fast build is on by default (skips the baked animation list heroes don't use - saves 10 to 20 minutes per build).
- ModelDoc round trip for advanced users: open the staged model in the Deadlock tools, edit anything (bodygroups, ragdoll), then "Build keeping ModelDoc edits". Heroes now open in ModelDoc without the NmSkeletonList error, and Inspect no longer hangs on the Valve splash screen.
- Multi-file DMX exports (one file per Blender collection) are supported alongside FBX.

### Jumpscares / Deaths
- The Deaths half is now available to everyone: videos that play when your respawn timer appears, alongside the random jumpscares.
- Name your mod: the in-game F8 menu title is now editable, so your pack shows up under its own name.
- The in-game menu only shows controls for what your build actually ships (no death rows in a jumpscare-only mod, and vice versa).

### Sounds
- Replace MANY sounds with one file: multi-select in All Sounds and in the slot tabs, then "Replace N with one file" - great for silencing or meme-ing whole categories at once.

### Compile and install
- The Auto install slot now stays on Auto: it remembers which pak slot is yours and keeps replacing that same install instead of filling a new slot every compile (and never overwrites another mod's slot).
- New "Open folder" button on the compile success banner: shows the built .vpk in Explorer right away when you compile without installing.
- New "zip the .vpk too" option: writes a ready-to-upload .zip next to the build (the combined build's zip includes your credits.txt).

### Pack Builder and Menu Art
- Remove content directly from the Pack Builder rows (two-step confirm). Sound slots clear their songs but stay in their tab; bundled mods leave the profile without touching the file on disk.
- Menu Art now lists images adopted from imported packs (tagged "imported") and images whose home tab is hidden, so nothing is stuck in your pack invisibly.

## 1.0.9 (2026-08-04)

- Model Replacement: exact vanilla attachment transforms are restored on every build - the real fix for the centered/offset third-person camera on custom models.
- Model Replacement: in-tab camera editor (distance, side offset, heights) and "Inspect in ModelDoc".
- Security hardening, thanks to Sirsyorrz (first community PR): download URL and filename handling hardened against injection and path traversal, SHA-256 verification of app updates, and a stricter webview content policy.

## 1.0.8 (2026-08-04)

- Menu Art: the new Ranked play-mode card slots from the game patch.
- Hero backgrounds and name logos now resolve for heroes whose internal names don't match (Venator, Holliday, Sinclair and friends).

## 1.0.7 (2026-08-03)

- Model Replacement shipped: put a custom Blender model on any hero. The app decompiles a per-hero Blender kit, checks your export before building, compiles through CS2 Workshop Tools, and ships the result with your normal compile. Includes rig checklist, build feed, and rebuild support.
- My Textures mode: your PNGs become real game materials (color, normal, roughness, metalness per material).
- Retexture bundled mods: swap any texture inside an imported mod's vpk - drop your art or hue-shift the original, no Blender needed.
- Wall Art: the hideout's paintings joined as a new category.
- Voicelines: bulk Silence (removes the stock audio) and silenced lines stay visible in the list.

## 1.0.6 (2026-07-28)

- Shared Pack: work on one modpack with a friend through any shared folder (a GitHub clone works great). Save writes the whole profile plus every file it uses; their Load imports it as a profile.
- Pack Builder: organize your pack into named modules, export each module as its own standalone vpk (with a conflict warning when two modules ship the same file), and package clean builds into release zips with a paste-ready GameBanana description.
- Menu Art tab: replace the game's screen art - play-mode cards, their hero portraits, or any menu image by path.
- Hideout: its own music slots (queue, ambient layers, build loop, load-in) plus queue-music slots in the UI tab.
- Rift: in-capture music is now moddable via direct-replace slots.
- Particle Guide: every particle function in the game with descriptions and the values Valve actually uses, plus an effect Inspector that outlines any effect and links its functions into the guide. Effect recolors gained gradient drivers.
- Easy Compile: world-texture mode (png to .vtex_c) with automatic power-of-two rescaling.
- Picked art is vaulted into app-data so moving or deleting the original file no longer breaks your pack.
- Fixed a boot crash: combined builds no longer ship a bundled pack's cfg or bin folders.

## 1.0.5 (2026-07-23)

- Hero textures: per-hero skin swap and hue shift with a master slider.
- Per-slot Sound settings: edit event attributes like volume and pitch, including per-team hearing offsets.
- Imports that collide with your tracks now add a "_2" variant instead of replacing yours, and identical files are detected by content so re-imports stay clean.
- Fixed imported stock-path replacements compiling into a silent empty array.
- Fixed Grey Talon images (and other heroes whose asset names differ from their codenames).
