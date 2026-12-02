# Peanuts Native FAQ

For version 0.1.9. Labels in **bold** are the words the app shows. "Settings" is the gear button on the home screen. "Hold the cover" means a long press on a game's cover (or Y on a controller).

## Quick answers

- **Build is off, or a game stops at startup:** add your keys and firmware in Settings › Console (**Keys**, **Firmware**), then build or play again. See [Keys and firmware](#keys-and-firmware).
- **Black screen, wrong picture or a crash at start:** pick another GPU driver in Settings › Graphics › **GPU driver**, then run Settings › Help › **Readiness check**. See [GPU drivers](#gpu-drivers).
- **A cover says Wrong version:** the update you have is not one this app version supports. See [What does "Wrong version" mean?](#what-does-wrong-version-mean-and-how-do-i-fix-it)
- **The app closes as soon as it opens, on version 0.1.1 or 0.1.2:** on Android 13 or older those two versions close when they find a newer release. Install 0.1.3 or later by hand from the project's [releases page](https://github.com/igawa6/peanuts-native/releases); your games, saves and settings stay. Until then the app opens with Wi-Fi off.
- **The companion is empty or keeps waiting after an app update:** hold the game's cover, open **Storage**, tap **Build again**, then **Rebuild**.

## First run, step by step

### How do I go from a fresh install to a running game?

You need three things from your own console first: your game dumps, your `prod.keys` and a firmware dump. Copy them to the device. Then:

1. Install the APK and open the app. The first screen is the setup's **Welcome**, with the app's peanut, still whole. Tap **Set up**. Four steps follow, one at a time; the peanut cracks a little further with each one you do (a step left for later cracks nothing). A controller works throughout: the D-pad, A, and B for the screen before.
2. **Allow file access:** tap **Allow access**. Android opens its All files access page for Peanuts Native: turn the switch on and go back to the app. The step reads **File access allowed**; tap **Continue**. The app needs it to read your game and firmware folders, so this step cannot be left for later.
3. **Add your keys:** tap **Choose prod.keys** and pick your `prod.keys`. The message **Keys loaded** comes, and the step reads **prod.keys added**. A file that is not a prod.keys is refused and changes nothing. **Later** goes on without keys: your games still show, and building asks for them.
4. **Add your firmware:** tap **A folder** or **A .zip file** and pick your firmware dump. A bar shows while the app reads it, then the step reads **Firmware added**. Do this after the keys: the fonts cannot be read without them. **Later** works here too.
5. **Where are your games?** Tap **Add a folder** and pick the folder that holds your dumps. Add as many folders as you have, on the phone and the SD card; each folder's chip says how many games it holds, and tapping it can remove it. If your update or DLC files are in folders of their own, add those with **Updates and DLC in a folder of their own? Add it too**. This is the one step you cannot leave out. Tap **Continue**.
6. The peanut springs open, its halves fall away and its kernels after them, **Setting up Peanuts Native** shows for a moment while the app reads your folders, and then you see a grid of covers. A game that can be built has a **Build** label on its cover. Everything from the setup is in Settings › Library and Settings › Console later.
7. Optional: install a GPU driver in Settings › Graphics › **GPU driver**. See [Which driver is recommended?](#which-driver-is-recommended)
8. Tap a cover. Its sheet opens with the rows **Base**, **Update**, **DLC** and **Dual-screen companion**. Check them and tap **Build**. Android asks to allow notifications: allow it, so you can see the progress outside the app.
9. Wait. The cover shows **Building · N %**. You can leave the app.
10. When the build ends you see **… is ready to play.** and the cover gets a green check. Tap the cover to play.

What you should see at the end: the game on the main screen and, on a dual-screen device, its companion on the second screen.

### Why are my games listed without covers, or not at all, before I add keys?

Without keys the app cannot read inside NSP and XCI files. It then lists a file only when its name contains the 16-digit title ID, without its cover, its real name or its version. Add your keys, then tap Settings › Library › **Rescan**.

## Basics

### What is Peanuts Native, and is it an emulator?

It runs your own Nintendo Switch game dumps on an Android handheld. When you add a game, the app builds it once on the device: it rewrites the game's code for the device's CPU and translates its shaders. After that the game runs directly.

It is not an emulator in the usual sense: it does not emulate the console's hardware while you play. The price is the build step, which takes minutes per game, and the fact that each game needs a profile inside the app.

### Which devices does it run on?

It is developed and tested on the AYN Thor (dual screen, Snapdragon 8 Gen 2, 16 GB). The stated needs are Android 13 or later, a 64-bit ARM device and a Snapdragon (Adreno) GPU with a Vulkan 1.3 driver. On Android 12 the app installs and opens (experimental): the library, settings, imports and saves work, but games need Android 13, and starting one says so. Other devices are untested. On a single-screen device the game still runs, without the companion.

### How much RAM do I need?

The documented requirement is 12 GB or more. On 8 GB devices, building large games crashed before 0.1.1. Since 0.1.1 the build uses fewer workers on devices with less memory, so it is slower but should finish. Playing on 8 GB is untested and may not work for every game.

### How much storage do I need?

Plan for the size of the game plus a few GB. Before a build, the game's sheet shows **Needs about … free (a rough estimate)**, or a **Low disk space** warning. The estimate is rough, and a low-space warning does not block the build.

A game compressed as a solid `.nsz` needs about its size once more while it is imported, for the temporary copy (see [Can I build from NSZ or XCZ files?](#can-i-build-from-nsz-or-xcz-files)). The sheet says how much of the estimate that is.

The app also keeps what a build made in its own storage, so that the next build of the game keeps what did not change: at most 4 GB for every game together, the games built longest ago going first, and none that would leave less than 2 GB free. Settings › **Storage** lists it under **Build caches**, one row a game.

### What do I need from my own console?

- Your own game dumps as NSP, XCI, `.nup` files or dump folders, with their updates and DLC if you use them. NSP and XCI files compressed with nsz (`.nsz`, `.xcz`) work too.
- Your own `prod.keys`.
- Your own firmware dump, as a folder or a `.zip`. The app extracts the fonts from it.

You dump your own games, keys and firmware from your own console. The app ships with none of them and does not link to any.

### Where do my files go?

- Your dumps stay where you put them, in the game folder you picked.
- Settings › Library › **Add folder** › **Builds** adds build folders on internal storage and the SD card. The game sheet's **Build destination** chooses where that game's new build goes.
- Keys and extracted fonts are kept inside the app.
- Saves are in the app's own storage. The game's **Saves** tab shows the exact path.

The setup screen says it plainly: **Keys, firmware and folders stay on this device. Nothing is uploaded.**

### Is it legal to use with my own dumps?

The app runs only dumps you made from your own console, and it contains no game code, firmware or keys. Whether dumping is allowed depends on where you live. This is not legal advice. Do not share built games or their shaders: both are made from your game's files.

### Can I play online?

Not in this version.

## Keys and firmware

Both come from your own console. The app contains no keys and no firmware, and it never downloads them.

### How do I add my keys?

1. Open Settings › Console › **Keys**. The first-run setup has the same as its second step, and a game's sheet has **Add keys…** while keys are missing.
2. The file picker opens with the hint **Pick your prod.keys**. Pick the `prod.keys` file from your own console. A file larger than 1 MB is refused.
3. The app checks the file and, when it is a usable `prod.keys`, keeps it in its own storage.

What you should see: the message **Keys loaded**. The row then reads **prod.keys is in the app (N bytes)**.

### The app says "That file is not a prod.keys the app can read". What is wrong?

The file you picked is not a usable `prod.keys` (the app's log names what is missing, for example **has no header_key**). Nothing was changed: keys you added before stay as they were. Pick the `prod.keys` from your own console.

### A build stops with "prod.keys has no titlekek_…" or "prod.keys has no key_area_key_…". What now?

Your keys do not have the key this game, update or DLC needs. The card names the file. This usually means the keys were dumped on an older firmware than that file needs. Dump the keys again from your own console after updating it, then pick the new file in Settings › Console › **Keys** and tap Retry. A `prod.keys` that lists `master_key_<nn>` and the key sources (as a full key dump does) also works when the derived keys of that generation are missing from it: the app derives them.

### How do I add the firmware?

1. Add your keys first. Without keys the firmware cannot be read.
2. Open Settings › Console › **Firmware**. The first-run setup has the same as its third step, and a game's sheet has **Choose firmware…** while fonts are missing.
3. A small sheet **Firmware** asks: **Folder** or **Zip file**.
   - **Folder**: pick the folder your firmware dump is extracted into (hint: **Pick your firmware folder**). The app looks for `.nca` files in it, up to three folders deep.
   - **Zip file**: pick the firmware `.zip` (hint: **Pick your firmware zip**), with the `.nca` files inside it.
4. The row reads **Reading the firmware…**. A zip that is not on the device's own storage is copied first (**Copying the firmware zip…**).

What you should see: **Firmware added from** followed by the folder or zip you picked.

The app keeps only two font files from the firmware. It does not copy or install the rest, and you can delete the firmware dump from the device afterwards.

### What do the firmware errors mean?

The row shows **Firmware not added:** and a reason. The last one in this table comes as a dialog instead.

| Reason | Meaning | Fix |
|---|---|---|
| **keys not loaded** | Keys were not added, or not yet read in this session. | Add **Keys** (pick the file again if needed), then pick the firmware again. |
| **no NCA files not found among 0 NCAs** | The folder or zip holds no firmware files the app could read. | Pick the folder or zip of a full firmware dump. |
| **the shared font archives were not found among N NCAs** | It is a firmware dump, but the font archives are missing from it, or your keys cannot open them. | Dump the firmware again, complete, and check your keys. |
| **cannot read FontStandard / FontNintendoExtended … prod.keys has no key_area_key_…** | The font archive is present, but the selected keys lack its encryption generation. | Select your keys that match the firmware, then pick the firmware again. Repeating the import with the same older keys cannot decrypt it. |
| **could not copy the zip** | The zip could not be read from where it is. | Copy the zip to the device's storage and pick it there. |
| **That folder is not on the phone's storage** | You picked a cloud folder. | Pick a folder on the device or its SD card. |

### Can I replace or remove the keys or the firmware?

Replace: pick again. The new file or firmware takes the place of the old one. The app has no button to remove them. They are stored in the app's private storage, not in your folders.

### When do I need the firmware, and why does the app ask for it?

Before the first build. **Build** stays off and the sheet shows **Setup needed** until both keys and firmware are added. The line beside it says which is missing, for example **Firmware is needed before building.**

Some games also need the fonts to start at all, for example Echoes of Wisdom. If such a game was built without them, Play shows the dialog **Firmware needed** instead of crashing:

- **Choose firmware…** opens the same Folder or Zip file choice. Add the fonts, then tap the cover again.
- **Play anyway** starts the game without them. Echoes of Wisdom stops at startup this way.
- **Cancel** goes back.

## Adding and building games

### How do I add and build my games?

1. Open the app. The first screen is the setup's **Welcome**: tap **Set up**.
2. Add your keys and your firmware, then your game folders, and the folders of your updates and DLC if they are in folders of their own.
3. Tap **Continue**. Home shows your games after a moment.

Then tap a game's cover to open its sheet. Check the **Base**, **Update**, **DLC** and **Dual-screen companion** rows and tap **Build**. The build imports the game, prepares it and installs the companion. Only one build runs at a time.

Later, add or remove folders in Settings › Library. **Rescan** reads them again.

### Does building a game use the internet?

The first build of a game needs its build kit, a small file with the game's shader list and fixes (usually under 1 MB), from the Peanuts Native releases on GitHub. The app asks first: nothing is downloaded until you tap **Allow build kit downloads** on the build card (or on the Builds page, where the notification of the stopped build leads), or turn on **Download build kits** in Settings › App › **Build kits**. After that the app keeps the kits of your games ready on Wi-Fi, so a build starts at once and works without internet. A kit holds data only, never code, and the app takes the releases' list of kits only when it carries their signature. GitHub sees your IP address and which game's kit was downloaded, as it does for app updates. No files, keys or saves are sent. Playing never needs the internet. To build without it, download the kit on another device from the releases page and pick it with **Use a kit file…**.

### How do I update the app, and what happens to my games?

The app asks GitHub at each start. A newer version opens its page once, and a button in Home's header and Settings › App › **App update** lead back to it. **Update** downloads it, checks it and hands it to Android, which asks before it installs. Games, builds, saves, mods and settings stay. Nothing is downloaded or installed on its own.

- **The download stopped:** tap **Go on**. It continues where it stopped, also after the app or the device was closed. On mobile data the app asks first.
- **A game or a build is running:** installing closes the app, so close the game or wait for the build first.
- **Not enough space:** the update needs about twice its size for a moment. The message says how much is missing.
- **Signed by someone else, or it does not fit the installed app:** the file is not from the same source as your app, and it was not installed. Get it from the project's releases page. Do not uninstall the app to get around it, that can delete your saves.
- **GitHub limits downloads:** GitHub allows a number of requests an hour for each address, and some networks share one. The message says when to try again.

Android does not install an older version over a newer one.

### Do my built games play after the app got smaller?

Yes. From a version that carried the tables of all games to one that downloads build kits, games that are built keep playing without a kit and without internet. The app asks once whether to download the kits of your games; without a yes each build asks. Android does not install an older version over a newer one.

### Where does the app look for my games?

In every folder listed in Settings › Library: each **Game folder**, **Update and DLC folder** and **Build folder**, each up to two folders deep. It finds `.nsp`, `.xci`, `.nsz`, `.xcz` and `.nup` files and dump folders: in the dump tools' layout (`base/`, `updates/<version>/`), in the console's layout as OunceCake serves it (`base/program/0/`), and one version's folder (`exefs` and `romfs` at its top). A dump folder's version is its `updates/<version>/`, else the version its `main` was built for, so a game updated on a PC shows as that update. Build prepares a dump from `base/` or `updates/<version>/`: for one version's folder, make a folder named `base` in it and move `exefs` and `romfs` there. Updates and DLC are matched to their game by title ID, wherever they are in those folders. A file deeper than two folders is not found: move it up, or point the folder setting at it. Mods for other emulators are skipped: folders named `mods`, `load` or `atmosphere`, and one version's folder whose `exefs` lacks the game's `main`, `main.npdm` or `sdk` (a mod may bring its own `main`, never `sdk`). To use a mod here, add it on the game's page, see [Mods](#mods).

If the home screen says **No games found in …**, put your files in that folder and tap Settings › Library › **Rescan**.

### Can I use several game folders?

Yes, and several folders for updates and DLC, and several build folders, for example one on internal storage and one on the microSD card. In Settings › Library, tap **Add folder**, choose what is in the folder (**Games**, **Updates and DLC** or **Builds**) and pick it. The sheet stays open, so you can add the next folder right away; tap **Done** when you have them all. Every folder is a row of its own in Settings › Library. Tap one to remove it from the list: its files stay where they are, and its games leave Home until you add it again. A game you build from an NSP or XCI without a build folder gets its `.nup` in the game folder its file is in.

If you set a game folder, an update folder and a DLC folder in an earlier version, they are in the list after the update, nothing to do.

### What do the labels on a cover mean?

| On the cover | Meaning |
|---|---|
| A green check | Ready. Built. Tap the cover to play. |
| **Build** | Found in your folder, not built yet. Tap to open its sheet. |
| **Building** with a percentage, or **Building** and **preparing** | A build is running. Tap to see its card. |
| **Build stopped** | The build failed or was stopped. Its card says why. |
| **Wrong version** | Your update is not one this app version supports. |
| **File gone** | A file of this game is no longer where the app found it. |
| **Not Supported Yet** | This app version has no profile for the game. |
| A green badge with two bars, bottom right | A companion is installed for this game. |

The filters at the top are **All**, **Building** (only while something builds), **Ready**, **Build needed** and **Not Supported Yet**. **Wrong version** and **File gone** games are under **Build needed**. **Find** searches by name.

**Sort** (the icon beside Find) orders the games by **Last played** (the default), **Name A–Z**, **Recently added** or **Play time**. Recently added goes by when the library first found the game (for games it already had before this, the time of the game's file), so importing a game again does not move it. With **Keep Ready, Build needed and Not supported yet apart** on (the default), **All** shows Ready games first, then Build needed, then Not Supported Yet, each in the chosen order; off, it shows one list. Games that are building stay at the top either way. The app remembers your choice.

### What does "Wrong version" mean, and how do I fix it?

Every supported game has a profile in the app, and the profile lists the game versions it was made for. The app compares the version of your update with that list. With no update, it compares the base game's version. **Wrong version** means your version is not on the list.

To see both sides, tap the cover. Under the **Update** row the sheet shows:

- **You have:** the version of the update the build will use;
- **This build supports:** the versions in the profile, with the best one marked **(recommended)**.

The usual causes and their fixes:

| Cause | How it looks | Fix |
|---|---|---|
| No update file was found | **Update** reads **None found · Choose…**, **You have: v0** | Put the update from your own console in a game folder or an **Update and DLC folder**, then **Rescan**. Or tap the **Update** row and pick the file. |
| The update is in a folder the app does not scan | The same | Add the folder in Settings › Library › **Add folder** › **Updates and DLC**, or tap the **Update** row and pick the file. |
| Your update is newer or older than the supported ones | **You have** shows a version that is not in **This build supports** | Use the update the app lists, dumped from your own console. If you have it, tap **Update** on the game's Build page and pick it. Is the base game itself the supported version? Tap **Update** and pick **No update**. |
| Keys are not added yet | Every version reads **v0** | Add **Keys**, then **Rescan**. |

What you should see when it is fixed: a green line **Matches this build's shader tables.** and the button reads **Build**. A yellow line **Supported, but builds slower the first time** is also fine: the version is supported, the first build just takes longer.

Two notes:

- The file picker behind **Update** › **Pick a file…** needs a file on the device's storage. A file from Recent or a cloud provider is refused.
- The label on the cover looks at the version the build would take: the newest update found in your folders, or what you chose under **Update**.

### How do I read the version numbers?

The app shows a short number such as **v5**, and for a version the profile knows, the game's own version in brackets: **v5 (1.2.0)**.

- **v0** is the base game with no update.
- The short number counts the game's updates. It is not the game's own version number: v5 is 1.2.0 for Fire Emblem: Three Houses and 1.0.5 for Octopath Traveler 0.
- Dump tools and file names often show the long form, for example `v327680`. Divide it by 65536 to get the short form: 327680 is v5, 1507328 is v23.

The project's README lists each tested game with the game version it needs.

### What does Build anyway do, and what can go wrong?

For a version that is not on the list, the button reads **Build anyway**. It asks first (**Build anyway?**) and then builds without the version check.

- The game may not start, may crash, or may draw parts wrongly.
- The first build is slower, because it scans every shader.
- Your dump and your saves are not changed.

It is a try, not a supported path. If it fails, use the supported update and build again. Do not report bugs for a game built this way without saying so.

### What does "Not Supported Yet" mean, and what can I do?

Every game needs a profile built into the app. This app version has none for that game, so it cannot be built or played. There is no Build button for it: its sheet only says **This app version does not include … Install a build that includes it.**

- To see which games this version includes: Settings › **About** › **Games**. Each card has the game's name and the version this app builds; **New in** shows the games that came with this version.
- Check for a newer app version: Settings › App › **Check for updates**, or the project's releases page.
- If no version includes it, you can ask in the GitHub issues. Give the game's name and its title ID (the sheet shows it).

How the three labels differ:

| Label | The problem | Can you fix it? |
|---|---|---|
| **Not Supported Yet** | The app has no profile for the game. | No. Only a newer app version can. |
| **Wrong version** | The app supports the game, but not the update you have. | Yes: use a supported update, or try **Build anyway**. |
| **File gone** | The app supports the game, but a file it found is missing now. | Yes: put the file back, or pick it again. |

### What does "File gone" mean?

The base game or its newest update was in your folder at the last scan and is not there now. Typical causes: the file was moved, renamed or deleted, or the microSD card was removed.

1. Put the file back, or insert the card.
2. Tap Settings › Library › **Rescan**. If the folder itself moved, add it again with Settings › Library › **Add folder** and remove the old row.
3. For an update, you can also tap the **Update** row in the sheet and pick the file again.

Until then the sheet says **Pick the file again above before building** and **Build** is off.

For a game that is already built, tapping the cover shows the dialog **Game file gone** with **Pick it again**, **Remove** and **Cancel**. **Remove** takes the game off the list only. If a built game's file stays missing, the app drops it from the list by itself after about a minute. Your saves and your other files are kept either way, and the game comes back when the file is found again.

### Which games are supported?

The project's README lists all 87 games included in 0.1.9, the updates each supports and which have an Eden Duo catalog entry.

The games tested for 0.1.1 were Link's Awakening, Echoes of Wisdom, Fire Emblem: Three Houses, Fire Emblem Engage, Metroid Dread, Super Mario Odyssey, Mario Kart 8 Deluxe, Animal Crossing: New Horizons, Persona 5 Royal, Castlevania: Belmont's Curse, Octopath Traveler 0, Pokémon Brilliant Diamond, Pokémon Sword and Breath of the Wild (new, little tested). Super Mario Bros. Wonder and Dragon Quest III HD-2D Remake are in the app too, but were not tested on a device yet. 0.1.2 adds Pokémon Shining Pearl, Pokémon Shield, Final Fantasy Resonance, Skyward Sword HD, Pokémon Legends: Arceus and Resident Evil 4, all new and little tested, and Kirby's Return to Dream Land Deluxe, which was run by its contributor on their own AYN Thor only. 0.1.4 adds Crash Team Racing Nitro-Fueled, Kirby and the Forgotten Land, Super Mario 3D World + Bowser's Fury, Chained Echoes, My Time at Sandrock, Monster Sanctuary and Yoru, Tomosu, all new and little tested, and Xenoblade Chronicles X: Definitive Edition as an experiment. Super Mario Bros. Wonder was checked on a device for 0.1.4, on its 1.2.1 update, the only one the app builds now.

0.1.5 adds Astral Chain, Captain Tsubasa 2: World Fighters, Dave the Diver, Demon Slayer: The Hinokami Chronicles 2, Diablo III: Eternal Collection, EA Sports FC 27, The Legend of Zelda: Tears of the Kingdom and Tomodachi Life: Living the Dream. Breath of the Wild supports updates 1.6.0 and 1.9.0.

0.1.6 adds Unicorn Overlord, Luigi's Mansion 3, Pokémon Legends: Z-A, STORY OF SEASONS: Grand Bazaar, Double Dragon Revive, Trails in the Sky 2nd Chapter, DRAGON BALL: Sparking! ZERO, Pokémon Scarlet, Pokémon Violet, DRAGON BALL Z: KAKAROT + A NEW POWER AWAKENS SET, STEINS;GATE RE:BOOT, NieR:Automata The End of YoRHa Edition and Hyrule Warriors: Age of Calamity. EA Sports FC 27 also supports update 1.8d.f570, Double Dragon Revive supports 1.0.0 and N1.10, and STEINS;GATE RE:BOOT supports 1.0.3 and 1.0.4.

0.1.7 adds Trails in the Sky 1st Chapter, Yoshi's Crafted World, Tetris Effect: Connected, New Pokémon Snap, Digimon Story Time Stranger, Hogwarts Legacy and Star Ocean The Second Story R. Build New Pokémon Snap on the phone: the PC builder cannot build it yet.

0.1.8 adds Stray, 13 Sentinels: Aegis Rim, Captain Toad: Treasure Tracker, Advance Wars 1+2: Re-Boot Camp, FANTASY LIFE i: The Girl Who Steals Time, Pokémon: Let's Go, Pikachu!, Pokémon: Let's Go, Eevee!, Viewfinder, SPY×ANYA: Operation Memories, Super Mario RPG, WarioWare: Get It Together!, LEGO 2K Drive, LEGO CITY UNDERCOVER, LEGO MARVEL Super Heroes, Minecraft Dungeons II, The Witcher 3: Wild Hunt Complete Edition and Pokémon Mystery Dungeon: Rescue Team DX. Play the two Pokémon: Let's Go games with a Turnip driver: Qualcomm's own driver draws the 3D scene of Let's Go, Pikachu! black, and Let's Go, Eevee! was not tried on it. Build Pokémon Mystery Dungeon: Rescue Team DX from its base game 1.0.0.

0.1.9 adds One Piece: Pirate Warriors 4, FINAL FANTASY XII THE ZODIAC AGE, FINAL FANTASY Pixel Remaster, Battle Brothers, The Hundred Line -Last Defense Academy-, DRAGON QUEST VII Reimagined, Sea of Stars, FANTASIAN Neo Dimension, CRISIS CORE FINAL FANTASY VII REUNION, Batman: Arkham Knight and OCTOPATH TRAVELER. Play The Hundred Line, Sea of Stars, CRISIS CORE and Batman: Arkham Knight with a Turnip driver: on Qualcomm's own driver The Hundred Line draws no 3D world, Sea of Stars draws broken graphics on drivers before 512.800, and CRISIS CORE and Batman: Arkham Knight crash. CRISIS CORE can look washed out white on its first start; start it again. DRAGON QUEST VII Reimagined was not tried on a phone yet. FANTASY LIFE i: The Girl Who Steals Time also supports update 2.2.0, and Trails in the Sky 1st Chapter supports update 1.0.8.

0.1.10 adds Xenoblade Chronicles 2 and Xenoblade Chronicles 3. Both were checked on an AYN Thor with a Turnip driver (30 fps through the first battle); Qualcomm's own driver was not tried. Xenoblade Chronicles 3 was checked with its European release.

0.1.10 also adds Cult of the Lamb, Super Smash Bros. Ultimate and OCTOPATH TRAVELER II, each checked on an AYN Thor with a Turnip driver at 60 fps. Cult of the Lamb's inventory menu draws wrong on one older Turnip build; Turnip 27.0.0-R2 and the system driver draw it right. Super Smash Bros. Ultimate crashed once on its first launch, after about 4 minutes, and not again. OCTOPATH TRAVELER II needs Turnip: on Qualcomm's own driver the game stops after New Game, and on a first launch Hikari's opening can draw bright green and white until the game's shaders are ready.

0.1.10 also adds THE HOUSE OF THE DEAD: Remake and THE HOUSE OF THE DEAD 2: Remake, each checked on a Samsung Galaxy Tab S8+ with a Turnip driver at about 60 fps; Qualcomm's own driver was not tried. And Trails through Daybreak II, base game 1.0.0, an early version: it was checked on an AYN Odin 2 with Turnip from New Game through the opening and the first field tutorials, and it needs Turnip, because on Qualcomm's own driver it stops before the title screen. Its water is not drawn yet, and saves, battles and later areas were not checked.

0.1.10 also adds Resident Evil 6, Ōkami HD, MotoGP 25, Bluey: The Videogame, DRAGON BALL FIGHTERZ and Crash Bandicoot N. Sane Trilogy. Resident Evil 6 and Bluey: The Videogame were checked on an AYN Thor with a Turnip driver and with Qualcomm's own driver, both at about 60 fps. Ōkami HD was checked on an AYN Thor at the game's own 30 fps and needs Turnip: on Qualcomm's own driver it stops within the first minute. MotoGP 25 was checked on a Samsung Galaxy S23 with 8 GB of RAM and a Turnip driver at 30 fps; Qualcomm's own driver was not tried. DRAGON BALL FIGHTERZ was checked on a POCO F7 with Turnip at 60 fps and plays offline only: choose Play offline on the title screen. Story Mode stops on its loading screen, and Qualcomm's own driver was not tried. Crash Bandicoot N. Sane Trilogy was checked on a Samsung Galaxy Tab S8+ with Turnip at 30 fps, and at 60 fps, which it holds in lighter areas; Qualcomm's own driver was not tried.

0.1.10 also adds NARUTO X BORUTO Ultimate Ninja STORM CONNECTIONS, Mega Man Star Force Legacy Collection and Untitled Goose Game. NARUTO X BORUTO Ultimate Ninja STORM CONNECTIONS builds from update 1.70, in its European and its US release. The European release was checked on an AYN Odin 2 with a Turnip driver and with Qualcomm's own driver at the game's own 30 fps, in Free Battle's Practice fights; the US release was only booted unattended, for about 3 minutes of the tutorial fight on an AYN Thor with Turnip. Mega Man Star Force Legacy Collection was checked on an AYN Thor with Turnip at 60 fps and needs Turnip: on Qualcomm's own driver its 3D background stays black. Untitled Goose Game was checked on a OnePlus 13R with Turnip and with Qualcomm's own driver with frame rate caps from 30 to 120 fps; above 60 fps it falls short under heat, and 2-player mode was not tried.

0.1.10 also adds Kirby Star Allies, Bayonetta 3 and Xenoblade Chronicles: Definitive Edition. Kirby Star Allies was checked on an AYN Thor with Turnip 27.0.0-R2: 19 minutes, 17 of them in play (World 1's first two stages, the first boss and a save), at 60 fps with the game at about 99.4 % of its speed, and a memory peak of 3.92 GB; its 30 and 20 fps caps were timed in short runs. On Qualcomm's own driver the app crashed after the first boss, in Android's own drawing library. Bayonetta 3 was checked on an AYN Thor with Turnip 27.0.0-R2 through Chapter 1, at the game's own 30 fps and at the 60 fps cap (about 54 fps in play, with two extra environment lines to keep the cutscene sound with the picture), and on a POCO Pad X1 for two chapters at 30 fps; on Qualcomm's own driver it stops at a loading screen after Chapter 1's Start. Xenoblade Chronicles: Definitive Edition was checked on an AYN Thor with Turnip v27.0.0-R1 at 30 fps, from the prologue to Colony 9; the profile turns on its Road fix option for the Colony 9 roads, and Qualcomm's own driver was not tried.

0.1.10 also adds Bayonetta, Bayonetta 2 and Dead Cells. Dead Cells was checked on an AYN Odin 2 with Turnip T30: about 20 minutes of play at 60 fps with the game at 99.6 % of its speed and a memory peak of 2.2 GB, and on the same phone with Qualcomm's own driver for about 33 minutes; a Retroid Pocket Flip 2 with Turnip played it to the final boss. Bayonetta and Bayonetta 2 were checked on a POCO Pad X1 (8 GB) with a Turnip driver, Bayonetta also with Qualcomm's own driver: both at 60 fps in short runs (Bayonetta about five minutes of Chapter 1 per driver), so they are still little tested on Android.

0.1.10 also adds SHIN MEGAMI TENSEI V: Vengeance. It was checked on an AYN Thor with Turnip 27.0.0-R2: about 40 minutes of play from a new game to the first battle in Da'at, at 60 fps with the game at its full speed and a memory peak of 5.2 GB, and its 60, 45, 40, 30 and 20 fps caps each held in a timed walk. Its first launch prepares its shaders for about a minute.

0.1.10 also adds Hollow Knight and Hollow Knight: Silksong. Both were played on an AYN Odin 2 with a Turnip driver (Hollow Knight about 20 minutes, Silksong 28.6 minutes) at 60 fps with memory peaks of 1.7 and 2.4 GB, and on the same phone with Qualcomm's own driver and on a Retroid Pocket Flip 2 with Turnip. On an AYN Thor with Turnip 27.0.0-R2, their 30, 60 and 120 fps caps and the game's own pacing were timed from a new game and kept full speed.

0.1.10 also adds Mega Man 11, Ori and the Will of the Wisps, Europa, No More Heroes 3, Master Detective Archives: RAIN CODE, Captain Tsubasa: Rise of New Champions, Mina the Hollower, One Piece Odyssey Deluxe Edition, The Binding of Isaac: Afterbirth+, AI: THE SOMNIUM FILES - nirvanA Initiative, DRAGON QUEST XI S and Hades. All twelve were checked on one device only, an AYN Thor (Snapdragon 8 Gen 2, Android 13) with Turnip 27.0.0-R2, and none with Qualcomm's own driver. Hades played for 10 minutes at 60 fps with a memory peak of 2.1 GB. The other runs were shorter, most under 10 minutes, and stayed in each game's opening: Mega Man 11 about 7 minutes into Block Man's stage at 60 fps (3.1 GB); Ori about 8 minutes into the forest at 60 fps, dropping to 36 to 45 fps in Swallow's Nest (4.1 GB); Europa, RAIN CODE and One Piece Odyssey to their first free walking at 60 fps (3.6, 3.6 and 3.5 GB); No More Heroes 3 only its prologue at 60 fps (2.4 GB); Rise of New Champions to its tutorial match, which runs the game's own 30 fps mode (1.8 GB); Mina the Hollower to the ship prologue at 60 fps; The Binding of Isaac to its first rooms at 50 to 60 fps; nirvanA to its first investigation at 60 fps; DRAGON QUEST XI S to Cobblestone Tor at 47 to 52 fps (2.6 GB). Game speed was timed per frame rate cap, at 40, 45 and 90 fps only on five of the games, and held at every cap the profiles offer; Rise of New Champions' 20 and 30 fps caps were not measured. nirvanA offers only 60 fps, since its camera turns by a step per frame, and so does Mega Man 11, since a 30 fps cap runs it slow. Ori and RAIN CODE prepare their shaders for about two minutes on their first launch.

0.1.10 also adds Metroid Prime Remastered, GrimGrimoire OnceMore, Broforce, Mario & Luigi: Brothership, BALL x PIT, Dispatch, Donkey Kong Country Returns HD, FINAL FANTASY RESONANCE (Asian release), Pepper Grinder and Mighty Morphin Power Rangers: Rita's Rewind. Contributors played each on an Adreno phone with a Turnip driver. Use Turnip for Metroid Prime Remastered, Mario & Luigi: Brothership, BALL x PIT and Dispatch: Qualcomm's own driver crashes or draws them wrong.

0.1.10 also adds Paper Mario: The Thousand-Year Door, TRIANGLE STRATEGY, DEAD OR ALIVE Xtreme 3 Scarlet, K-Pop Rising - Dream to Shine and six PICROSS games (S2, S5, S8, S, S4 and S6). Contributors played each on an Adreno phone, the PICROSS games for only a few puzzles and on Qualcomm's own driver alone. Use Turnip for TRIANGLE STRATEGY and K-Pop Rising: Qualcomm's own driver draws them wrong.

0.1.10 also adds four more PICROSS games (S3, S7, S9 and the GENESIS & Master System edition) and ASTLIBRA Revision. Contributors played each on an Adreno phone, the PICROSS games for only a few puzzles on Qualcomm's own driver alone, ASTLIBRA Revision for about 20 minutes on both Qualcomm's own driver and Turnip.

0.1.10 also adds Hades II and Tiebreak: Official Game of the ATP and WTA, both played on an AYN Thor with a Turnip driver.

The 0.1.5 verification build was checked on an AYN Thor with Turnip v26.2.0 R5. Demon Slayer 2 reached the playable rooftop fight against Daki at about 30 fps. Tears of the Kingdom reached the opening cave and responded to movement. Kirby and the Forgotten Land prepared all 418 pipeline keys on its first launch, then reused the cache on relaunch. The other six additions have earlier, game-specific device checks.

Settings › **About** › **Games** lists the games of the app you have installed, each with the version it builds.

### Why does building take so long?

The app rewrites all of the game's code and translates every shader on the device. Most games take 5 to 40 minutes on the Thor. The size of the game, the number of shaders, the device's memory and its temperature all change the time. Echoes of Wisdom (9.6 GB, 9,858 shaders) took about 50 minutes on the Thor.

### Can I use the device while it builds?

Yes. The build goes on if you leave the app. A second game you build waits in the build queue until the first one is done (see the next question). Some builds start the game once to capture shaders, so close any running game first.

While a build runs or waits, the home screen has a **Screens off** button left of the Settings gear. It makes every screen black at the lowest brightness and keeps the device awake, so a long build does not wear an OLED panel. A tap on a screen brings the app back, and the cover goes away by itself when the build ends. It is new in 0.1.2 and little tested.

### Can I build several games one after the other?

Yes. While a game builds, the sheet's button says **Add to queue**: the game waits in the build queue and starts when the games before it are done, one at a time. You can queue your games, put the device on its charger and go to sleep. **Build all…** on the home screen (beside Find) asks first, then queues every game that needs a build: those that say **Build needed**, those whose build stopped, and built games whose build is of an earlier version of the app. Games whose file is gone or whose version this app does not list are left out: their sheet asks first.

- A waiting game's cover says **Queued** and its place, such as **Queued, 3 of 5**. The **Builds** page lists them under **Up next**, each with **Remove**; the game's sheet (hold the cover, or Y) has **Remove from queue** too. Removing changes none of its files.
- While a game builds, the build pauses when the phone gets too hot and goes on by itself once it has cooled, from where it stopped. The card says so. If it keeps pausing (a phone on its charger heats up more), tap **Go on anyway** on the card: the build then goes on without pausing for heat, and later builds on this device do too.
- Before each game the queue waits while the device is hot, while the battery is below 20 % and not charging, while you play a game, while a build with mods runs, and while a pack of the next game is being imported (Import pack…). It goes on by itself. The notification says what it waits for.
- A game whose build fails, crashes or hangs, or that you stop, is marked **Build stopped**, and the next game starts by itself. A build that makes no progress and does no work for 30 minutes counts as hung, and so does a build with mods. Its card says why and offers **Resume** or **Retry**, and **Dismiss** removes the card. What the build made so far is kept, so **Resume** goes on from there.
- Before a game starts, the app checks that its `.nup` fits the free space, and that the pack has at least 0.5 GB to be made in. If not, it stops that game before writing anything and goes on with the next.
- **Stop** on the card, or **Cancel** in the notification, stops the game that builds; the queue goes on. **Cancel all** in the notification, or **Stop all** on the Builds page, stops everything. **Pause** on the Prepare card pauses the whole queue; **Resume** on the Up next card goes on where it stopped.
- If Android ends the app, or you restart the device, the queue goes on when Android starts the app's build service again or when you next open the app. The game that was building starts again where it stopped. If the app ended three times while building the same game, or crashed while importing its files, that game is marked **Build stopped** and the queue goes on without it.

### What notifications does a build show?

- While it builds: **Building** and the game's name, with the current step, a progress bar and a **Cancel** action. With more games in the build queue it says the game's place (**2 of 5**) and has **Cancel all**. It is silent.
- While the queue waits between two games: **Waiting to build** and the next game's name, with the reason. A wait for heat has **Go on anyway**.
- When it ends while the app is not in front: **… is ready to play**, or **Building … stopped** with the reason. A queue of several games sends one notification at its end instead, saying which games are ready and which stopped. This one vibrates.

The app asks for the notification permission at your first build. Without it the build still runs, but you see no progress outside the app. Android lists the two kinds as **Building games** and **Build finished**, so you can silence either one.

### What happens if the build is interrupted or the device sleeps?

What is written so far stays. The game's card shows **Build stopped** with **Resume** or **Retry**, and the next build picks up what it can. If it keeps stopping, send its build log with **Share log** › **Newest build** (see "A build failed, stopped or the app closed during it"). If the screen going off stops the build on your device, turn on Settings › **Keep the screen on while preparing** and keep the device charging. A build can also pause by itself for heat or battery and then continue.

### It sits at the same percentage for a long time. Is it stuck?

Probably not. Large games can stay on one step for many minutes. Open the **Building** filter: the card shows the step and what it is working on. If the packer reports nothing for 10 minutes, the app stops the build itself and offers **Resume**.

### Can I build on a microSD card?

Yes. Add folders on internal storage and the microSD card in Settings › Library › **Add folder** › **Builds**. Tap a build folder's row to make it the default or remove it from the list. Peanuts searches every configured folder for existing builds.

In the game's Build or Rebuild pop-up, tap **Build destination** above the space estimate. Choose **Default** or pick a folder for that game. You can also add a folder there. A newly imported `.nup` and its `pack/` go into the title-ID folder at the selected destination. If you start from an existing `.nup`, only the pack goes to the selected destination.

### What happens when I remove the microSD card?

- Built games on the card disappear from the grid. Nothing is deleted. A button **N hidden · Show** appears beside the filters and shows them again.
- Games on the card that are not built yet are simply not found.
- Put the card back and tap Settings › Library › **Rescan**. The games return.

Do not remove the card during a build or while a game from it runs.

### What is the difference between Build, Rebuild, Import again, Build again and Prepare again?

| Name | Where | What it does |
|---|---|---|
| **Build** | The sheet of a game that is not built | The first build: imports the game into one `.nup`, prepares it and installs the companion. |
| **Rebuild** | The same sheet, opened for a game that is already built | Makes again the parts of the built game that no longer fit this app version (its code, its shaders), and updates the companion. It keeps the `.nup`. |
| **Import again…** | The same sheet, under Build or Rebuild, for a game that has a `.nup` | Makes the `.nup` again from your dumps, with the update and DLC found now, then builds the game. See [below](#what-is-import-again-and-when-do-i-need-it). |
| **Build again** | Hold the cover › **Storage** tab | Opens that sheet for a built game. You then tap **Rebuild**. |
| **Prepare again** | Hold the cover › **Storage** tab, only for a game added as a dump folder | Remakes only the parts of the pack that do not fit, from the dump. It does not import or touch the companion. |
| **Build with mods** | Hold the cover › **Game** tab › **Mods** | Makes a separate build that carries code mods. See [Mods](#mods). |
| **Import pack…** | The sheet of a game that is not built, under Build; for a built game, hold the cover › **Storage** tab | Puts in a pack made on a computer or exported from another phone. See [below](#can-i-use-a-pack-made-on-a-computer-or-on-another-phone). |

A tap on a ready cover plays the game (or asks first, when a newer update or DLC was found beside it: see [How do updates and DLC work?](#how-do-updates-and-dlc-work)), so the way to its sheet is hold the cover › **Storage** › **Build again**.

### What is Build again, and when do I need it?

It opens the game's sheet, where **Rebuild** makes again what no longer fits this app version. Hold the game's cover, open the **Storage** tab, tap **Build again**, then **Rebuild** in the sheet. You need it:

- once after an app update, for a game whose companion uses map or helper features;
- when a message or a setting row asks for it.

It is quick when the game's code is otherwise current, and long when it is not. Rebuild does not read your dumps again: it uses the `.nup` that is there. For a newer game update or added DLC, use **Import again**.

### What is Import again, and when do I need it?

It makes the game's `.nup` again from your dumps (the base, the update, the DLC), then builds the game. Nothing else does: Build and Rebuild use the `.nup` that is already there. It is new in 0.1.2 and little tested, so a report helps if it does something else than described here. You need it:

- when DLC was not in the folders at the first build, and you have it now;
- after you add a newer game update;
- when a build says its shaders "come from files your import does not have".

Open the game's sheet (for a built game: hold the cover › **Storage** › **Build again**) and tap **Import again…**, or tap **Build** in the question a built game's cover asks when it found a newer update or DLC. It asks first, and says (from the cover's question only when it would take another update than the one the question named):

- what is deleted: the old `.nup`, with its size and where it is. It is replaced only when the new one is complete. If the import fails or you stop it, the game stays as it was;
- what is kept: your saves, mods and settings, and the built game until the new build replaces it;
- what it found: the base game, the update and how many DLC.

The dumps must still be in their folders. If one is missing, the app names it and the folders it read, and changes nothing. Every part the old `.nup` has must be found again: its base, an update at least as new, and each of its DLC.

The new file is written beside the old one, so for a while both are on the storage. If there is not enough room, the app says how much is needed. When deleting the old file first would make room, it offers that as a second choice. The risk: if the import then fails or is stopped, the game has no `.nup` and cannot be played until a build from its sheet has made one.

### The build says a game file is cut off or damaged

The import checks every part of the game against the sizes and the checksums the game's own files carry, as it reads them. A file that was copied or downloaded only in part ("is cut off"), or whose bytes changed on the way ("is damaged"), stops the build with its name, and nothing is changed. The check adds about a second to the import of a 6 GB game on an AYN Thor. Retry would stop at the same place, so the card offers the game's sheet instead: copy the file again from where you keep your dumps, or dump it again from your console, then build again.

A game imported with an older version of the app was not checked this way. If its build stops at **Finding the shaders** with "A game file is damaged", the damage is inside its `.nup`: put good files in place and tap **Import again** on the game's sheet.

### Can I build from NSZ or XCZ files?

Yes. Files compressed with nsz (`.nsz`, `.xcz`) build like `.nsp` and `.xci`, also mixed with them: a compressed base with an uncompressed update, for example. You do not need to keep an uncompressed copy of the game. The game's `.nup` comes out the same as from the uncompressed files.

- Before anything is written, the app rebuilds every compressed part of the game and checks it against the checksums the game's own files record. A damaged or incomplete file stops the build with its name, and nothing is changed: copy or compress the file again, or build from the uncompressed file.
- A **solid** `.nsz` (nsz's default for `.nsz`) cannot be read out of order, so the import first unpacks it into a temporary file in a hidden folder beside the `.nup`. That needs about the game's size in extra free space for the length of the import, and it is deleted when the import ends, also when it fails or you tap Stop. The game's sheet counts it in its estimate.
- A **block** file (nsz's default for `.xcz`, or `nsz -B`) is read where it is and needs no extra space. The check reads it once more, which takes a little longer.
- When a folder holds both the `.nsp` and the `.nsz` of a game, the app uses the `.nsp`.
- The app reads files made with nsz's own settings. A file compressed with settings it cannot read stops with a message that says so: compress it again with nsz's defaults.
- The keys are your own `prod.keys` and the file's ticket, as for an `.nsp`.

### Can I build on a PC or a Mac instead?

Yes. A script prepares the game on a computer and pushes it to the device over USB debugging. See [BUILDER.md](BUILDER.md). It is tested end to end on macOS and on Linux. Windows is written but not yet tested. Games that make shaders while they run, for example Fire Emblem: Three Houses and Octopath Traveler 0, must be built on the device.

### Can I use a pack made on a computer or on another phone?

Yes. A game's pack is what Build makes: its code for this app and its shaders. **Export pack…** on a built game's **Storage** tab writes it as one `.zip`, and the desktop builder makes one too ([BUILDER.md](BUILDER.md)).

- For a game that is not built yet, open its sheet and tap **Import pack…** under Build. Pick the `.zip`, or the pack's folder (the one with `pack.tsv` and `shaders/`).
- When the game is a dump folder or a `.nup`, the pack is checked against that file and the game is ready to play at once.
- When the game is still an `.nsp` or `.xci`, the pack must be made from the version Build uses: the update the sheet shows, or the base game. Then tap **Build**: it makes the `.nup` and uses the pack, so the shaders are not translated again.
- The app checks everything before it replaces anything. A pack of another game, of another version or of another build is refused with what to do next, and nothing is changed.
- A built game has **Import pack…** on its **Storage** tab.

### How do updates and DLC work?

Put them in a game folder, or add the folders they are in with Settings › Library › **Add folder** › **Updates and DLC** (as many as you have). They are matched to their games by title ID. The game's Build page shows the update it will use, the newest one found unless you chose another, and the DLC it found.

Tap **Update** to pick another update or **No update**, and **DLC** to leave some out. This works for one file that holds the game, its update and its DLC too: what you leave out of it does not go into the build, and the file stays as it is. **Pick a file…** and **Add a file…** take one from elsewhere. If the game's `.nup` was made with another choice, **Build** imports the game files again first. For a game that is built, use **Import again…** (it says what it leaves out and asks first).

For a game that is built already, the cover says when it found a newer update the app knows for the game, or DLC its `.nup` does not hold yet: an **Update** mark, and "Update 3.0.4 found" or "An add-on found" in its state. A tap asks first: **Build** takes them in with Import again, **Play** plays the game as it is, **Not now** asks no more for these (the mark then reads **Update later**). Nothing is built without the tap. Such a build keeps what did not change since the last build of the game (its shaders, its code, the game files the shader search read) and makes only the rest, so it takes a fraction of a first build; its ready message says what came from earlier builds. Later, while the device is plugged in and no game runs, the app checks every shader it kept against a translation made from the start.

### A build says shaders "come from files your import does not have". What now?

Some of the shaders the app knows for the game are in files your import does not have, and the import has no add-on content (DLC). The app's guess is that those files come with the game's DLC. It is a guess: no game is known to need this yet and the message was not seen on a real one, so if you see it, a report with the message's details helps. The message names one of the files.

This is not the message for a game the app knows in several versions. There the app's shader table holds every version's shaders, and a dump of one version simply does not have the others'. That is normal: the build goes on and only notes it in its log.

The build stops there and lets you choose. Its card has two buttons:

- **Import again with DLC**, when the app found DLC for the game. Without an update and DLC folder the button is **Add a DLC folder**: pick the folder with the DLC (or add the DLC file in the game's sheet, **DLC** row), then tap **Import again with DLC**. It makes the `.nup` again with the DLC and builds the game. Whether the missing shaders are then found is not known: no game has needed this yet. See [Import again](#what-is-import-again-and-when-do-i-need-it).
- **Try anyway** builds without those shaders: the base game runs, and what the add-on adds is drawn without those materials. The game's sheet then says "Built without DLC shaders", and **Import again** there is the way to try for them later.

Older versions of the app went on without asking here, so a game built by one of them can lack these shaders with no message. **Import again** is the thing to try there too.

### A built game has no cover, only a letter. How do I get it back?

The app puts a game's cover into the `.nup` it makes, so the cover stays when the original NSP or XCI is gone and the app's data is cleared. A `.nup` made by an older version of the app has no cover in it: the app then keeps the cover as a `.png` beside the `.nup`, as soon as it has one.

A game built by an older version whose original was deleted before that, and whose app data was cleared since, has no cover left anywhere. To get it back, put the original NSP or XCI, or one of the game's updates, into your game folder once and tap Settings › Library › **Rescan**. The cover is then kept beside the `.nup`, and you can delete the original again. **Import again** also makes a new `.nup` with the cover in it. The game plays the same either way.

### How do I free up storage?

- Settings › Library › **Free up space** deletes the original dump of a game that is already built. The game keeps playing from its built copy, and keeps its cover. Keep the original if you will add a later game update.
- Settings › Library › **Storage** removes leftovers and old files. It never removes saves.
- A game imported with an update by 0.1.6 or older: **Import again** makes its `.nup` smaller, see [Why is a `.nup` smaller since 0.1.7?](#why-is-a-nup-smaller-since-017).

### Why is a `.nup` smaller since 0.1.7?

With an update, the `.nup` now holds the update alone. The update already carries the whole game, so the base game inside was a second copy. A game whose data is one big file the update changes is about half the size: Yoshi's Crafted World went from 11.34 GB to 5.67 GB. An older `.nup` keeps working as it is. To get the smaller file, tap **Import again** on the game's sheet: it needs the base game's NSP or XCI and the update again, and builds the game again. Such a `.nup` plays its update only, not the base game: to build a game's base version, import it without an update. Version 0.1.6 opens the new `.nup` too.

## Playing

### How do I start and stop a game, and which controls work?

Tap a ready cover. To stop, open the game menu and choose **Stop the game**. The game menu opens with Back, a swipe in from the left edge, or on a controller with Home (on the AYN Thor: the controller's Back) or by holding − and + for half a second; held, Home or Back opens the quick menu with the game's settings.

Games take the handheld's own buttons and sticks, external controllers and on-screen touch controls. Settings has **On-screen controls** (Auto, On, Off), **Button mapping** and **Rumble**. Each game can override them in its own settings.

### What frame rate do games run at?

Most supported games run at 60 fps on the Thor. A few games that are 30 on the Switch run at 60 here because the app changes the game's frame step, for example Octopath Traveler 0 and Pokémon Sword. Some games lower their own rate in heavy scenes. The speed settings are **Frame rate cap**, **Hold 60 fps** and **Full game speed**.

**Frame rate cap** lists only the caps the game can hold. A cap above the highest refresh rate of your screen shows greyed out and says why; a cap you saved before stays saved and runs at the screen's rate. Some picks apply at the game's next start, and the row says so.

Games that used to start at their own rate (**Game owned**) until you picked a cap now start at **60 fps**, or 30 where the game has no 60. This covers, among others, Star Ocean The Second Story R, Hogwarts Legacy, Kirby and the Forgotten Land, Diablo III and Yoshi's Crafted World. **Game owned** is still in the list, and a cap you picked before stays.

Animal Crossing: New Horizons runs at 30 on the Switch. For update 3.0.3 it starts at **60 fps**: the game then runs with tmouh's ACNH 60 FPS + SpeedFix built in, which keeps the game at its normal speed at 60 fps. Nothing to install. Pick **Game owned** for the game's own 30. A build made before 0.1.8 does not have it yet: the game starts at 30 and the in-game panel says to build it again.

### What is Peanuts cracked?

The count on Settings › **About**. A peanut cracks open each time you tap one on the drifting background, and the count also grows as you use the app: 25 for building a game version you had not built before, 1 for every 1,000 shaders that build prepared, 5 for every hour you play (the time a game's **Played** row shows, which counts only while the game runs), 10 for a game's first start and 5 for your first own Mii. Building the same version again (**Import again**, **Rebuild**) adds nothing. The bananas you popped before are part of it. On a dual-screen device the second screen shows the count and the next milestone while About is open.

### How do I find a setting?

Settings has ten sections: Library, Console, Graphics, Controls, Screens, Users, App, Help, Developer and About. On a wide screen such as the AYN Thor they are listed on the left; on a tablet they are tiles across the screen (tap one, Back returns to the tiles); on a phone the button with three lines opens the list. The search button at the top of each section finds a row in any section by its name, a word of what it does or its value, and the matching switches of Advanced. Tap a result to go to it.

### Is there frame generation or upscaling?

- **Frame generation** needs your own `Lossless.dll` from Lossless Scaling. It is never part of the app.
- **Upscaler** offers Nearest neighbor, Bilinear, FSR 1, Native and SGSR 1, with **FSR sharpness**.
- **Resolution** and **Dynamic resolution** appear for games that support them.

Some of these rows show only with Settings › Developer › **Tester settings** on.

### Can I choose docked or handheld mode?

Yes. **Console mode** is in Settings › Graphics and in each game's settings (hold the cover › **Performance** › Picture). **Docked** makes the game draw as it does on a TV, up to 1080p. **Handheld** makes it draw as on the Switch's own screen, up to 720p: that is lighter, so it can hold a higher frame rate, and the app's upscaler fills the screen. Handheld also turns on the game's touch screen. With nothing chosen, each game uses its own mode, which is Docked for most.

The row applies from the next start. To change it while you play, open the quick menu: **Console mode** is at the top of its first tab, above **Frame rate cap**. It changes at once, as when a Switch leaves its dock, and is kept for that game. Some games take the new picture size only at their next scene or their next start.

A few games are fixed to Handheld because they need the touch screen or the pointer there. Games that have their own **Resolution** row do not show Console mode: their Resolution sets it.

### Can I make a game sharper, or lighter, than its own resolution?

Yes. **Resolution scale** is in Settings › Graphics and in each game's settings (hold the cover › **Performance** › Picture). It draws the game's picture at a multiple of the size the game itself asks for: **1.25x**, **1.5x** or **2x** is sharper and asks more of the GPU, **0.75x** or **0.5x** is lighter and the app's upscaler fills the screen. **1x** is the game's own size. A game in Handheld mode draws at 720p, so 1.5x gives it exactly a 1080p screen. The choice applies from the next start.

It works on the app's side, so it is there for every game, but not every part of a picture follows it. Some effects (a blur, an outline, anti-aliasing) are made for the game's own size and can look a little different, and a game that reads its picture back, or passes it through its own upscaler, keeps that part at 1x. If a game looks wrong with it, set it back to 1x for that game and tell us which game and which scale. Games that have their own **Resolution** and **Upscaling quality** rows do not show this one.

### Can I change how the overlay looks?

Yes. Settings › Graphics › **Overlay**, then tap the row. **Style** is **Table** (the default), **Pill** or **Classic**. The pill is one line that floats at the top centre, in the in-game menu's colours: the frame rate in a segment of its own (yellow while the game keeps its pace, orange or red when it is slow) and the temperature; the **Full** preset adds a short graph of the newest frames, the 1% low, the battery and RAM. **Preset** is **Minimal**, **Normal**, **Full** or **Custom** (each item by hand: tap **Items** to open the list). **Position** is top or bottom, and left, centre or right; **Size** is a slider from 75% to 200%, and **With bottom stats** hides the overlay while the second screen shows the game's stats.

### What do Fit, Stretch and Fill the screen do?

The game's page › **Graphics** › **Display** (the **Performance** tab on a narrow screen). **Fit (keep aspect)**, the default, keeps the game's 16:9 picture with bars on a screen of another shape. **Stretch to screen** fills the screen by stretching the picture. Some games also offer **Fill the screen**: the game draws for your screen's shape, with nothing stretched and no bars, from its next start. Most games that offer it have not been tried that way on a device yet, and the choice then says so: if the game looks wrong or does not start, pick **Fit** to go back.

### Is there a CRT look?

Yes. Settings › Graphics › **CRT filter** is **Off**, **Scanlines**, **CRT** (scanlines, a mask and a vignette) or **Curved CRT** for every game; each game can have its own in its page's **Graphics** area. The in-game panel's **Display** tab changes it while you play.

### Can I play on a TV or monitor?

By default the device decides what a connected TV or monitor shows, as for any other app, and Peanuts Native keeps its own pages off it: a TV is never taken for the second screen. Settings › Screens › **TV and monitors** › **Play on the TV** starts a game full screen on the TV or monitor instead. The screen the game left goes black while it plays there, and a companion stays on the second screen.

### What is Tester settings?

A switch in Settings › Developer. Off, a game that has **Resolution** choices shows just those. On, it also shows the rows made for testing: advanced resolution, **Upscaler** and **Dynamic resolution**. Leave it off unless you are trying things out or were asked to change one of those rows.

### Can a game start without the log lines and notices?

Yes. Turn on Settings › App › **Smooth Experience**. While a game starts you then see its cover and a peanut instead of log lines, and there is no **Preparing graphics** or graphics driver notice over the game. Each part has its own switch under it. Errors still show: a start that stops shows a card with **Share log**, and **Preparing shaders** still shows its progress. The log keeps everything. It is off by default.

### What is Developer view?

A switch in Settings › Developer. On, you also get the messages only testers need, such as a switch nothing reads or a command from another app that was ignored, and the in-game menu uses its technical words. Off, those messages go to the log only and the in-game menu says the same in plain words. Messages about your save, cheats, fonts and errors show either way. It is on if you had the app before 0.1.9 and off on a new install.

### Where are a game's own settings, such as its language?

Hold its cover. A game's settings override the defaults in Settings. **Reset to defaults** puts them back.

On a wide screen, such as the AYN Thor's top screen, a tablet or a phone on its side, the page shows the game at the left (its cover, version, play time and **Play**) and its settings as areas at the right: **Graphics**, **Mods & Cheats**, **Saves**, **Game options**, **Controls**, **Companion**, **Files**, **Help** and **Advanced**. A opens an area, L1 and R1 step through them, B goes back. On a narrow screen the page has four tabs instead: **Performance**, **Game**, **Saves** and **Storage**.

This FAQ names the tabs. On a wide screen: **Performance** is **Graphics**, the **Game** tab's rows are in **Game options**, **Mods & Cheats** and **Companion**, and **Storage** is **Files**. The game's language is **Game options** › **Game language** (**Game** tab › **Game language** on a narrow screen).

### Can I turn off the vibration and the animations in the app?

Yes. **Settings › App** has two rows. **Haptics** is **System** or **Off**. **Motion** is **System** or **Reduced**. With **System**, the app also follows Android's own touch feedback and remove animations settings.

### Where are my saves, and can I import one?

Saves are in the app's own storage, under `saves/<title ID>`. The **Saves** tab shows the path and has **Back up saves**, **Restore saves**, **Import save** (a `.zip` or a save folder) and **Delete save data**, which starts the game from the beginning. Stop the game first. Before a restore, an import or a delete, the app backs up the current save, so **Restore saves** can bring it back. For a game with code mods, the app also backs up the save before the first start after an app update, and before the first start of another build of the game, with or without mods: **Restore saves** lists it as "automatic, before the first start of a new build". The app never deletes a backup.

Each user in **Settings › Users** has a save of their own: the first user's is `saves/<title ID>`, another user's is `saves/<title ID>_user_<their ID>` beside it. With two or more users the **Saves** tab shows a card for each user at its top, starting at the user playing now; tap one, and the rows work on that user's save: a backup, a restore or an import goes to them only, and every question names them. **Copy to another user** gives the picked user's save to another user (theirs is backed up first). A game's device save, which some games keep apart (Mario Kart 8 Deluxe), is every user's and stays as it is. A removed user's saves stay on the phone and show as **Removed user**: back them up, copy them to a user or delete them. In **Settings › Users**, a user's card has **Show saves**: the games they have a save of; tap one to open its **Saves** tab with that user picked.

### Where is the game log?

Every run of a game writes a log. To send it:

- one game's newest log: hold its cover › **Storage** tab › **Share log…**;
- the newest log of any run, including a Graphics self-test: Settings › Help › **Share log**.

After a crash the app's notice has a **Share log** button for that run. When the game also has a build log, each of these asks which one you want: the newest game run or the newest build, each with when it happened and how it ended (for example "Stopped today at 14:32 after 18 min").

### A build failed, stopped or the app closed during it. What do I send?

The build log puts everything a build of one game left into one `.zip`, small enough to attach to an issue. It is behind every **Share log**:

- the game's card on Home while its build is stopped or failed;
- the Prepare card while its job has failed or is paused, and in its **⋯** menu;
- hold the game's cover › **Storage** tab › **Share log…**;
- Settings › Help › **Share log**.

When the game also has a game run's log, Share log asks which one you want: **Newest build** is the `.zip`, with when the build happened and how it ended (for example "Failed while translating shaders today at 14:32 after 22 min").

The sheet says how many files the `.zip` holds and how big it is. Tap **Share**, or **Save to a folder** and attach the file from there. It holds:

- the build's own log: what the import and the build did, from which files, with how much memory and space, and how the build ended;
- each step's log of the game's build, and of a build with mods when there is one;
- the job file and its test settings (`env.txt`; a value whose name looks like a password or a token is hidden);
- the app's own messages of the build and of crashes;
- a summary: the app's version, the device, its memory and free space, the build's state, and how Android ended the app's processes last (to free memory, a crash, or not responding).

It never holds your keys, game files, `.nup` files, saves or packs. Folder paths and game names are in it, as in the game log. Long logs are cut to their first and last part. The app writes a build's own log only since version 0.1.5: for a build made with an older version, the `.zip` has its step logs and the summary.

## GPU drivers

### What is a GPU driver here, and do I need a custom one?

The GPU driver is the software that draws the game's picture through Vulkan. Your device has one built in, shown as **System (the phone's own driver)**. A custom driver is another one that the app loads only for games, without changing the device. The usual custom driver is Turnip, the open-source driver for Adreno GPUs.

- The system driver is fine when it supports Vulkan 1.3 and your games draw correctly on it.
- You need a custom driver when the system driver is older than Vulkan 1.3. The Readiness check then says the game needs Vulkan 1.3. This is reported on the Adreno 650 (Snapdragon 865).
- Try a custom driver when a game is slow, draws wrongly or crashes on the system driver.

### Which driver is recommended?

A Turnip driver. Honest details:

- The developer's test device is the AYN Thor (Snapdragon 8 Gen 2, Adreno 740). It is used and tested with a Turnip driver. The one in the developer's logs is **Turnip Adreno Driver T30 (Mr. Purple)**, from the **Mr. Purple Turnip** entry of the app's Download list.
- A device whose stock driver is older than Vulkan 1.3 must use a custom driver. The one report so far is an Adreno 650 with the same T30 driver: the app's checks passed, but that game still showed a black screen. So older Adreno chips are not known to work yet.
- Other chips are untested. If the system driver passes the Readiness check and your games look right, you can stay on it.

The app does not mark any driver as recommended in its list. Whichever you use, name it when you report a bug.

### Why does the app say a driver draws broken on this phone?

Some driver builds are known to draw wrongly on some GPUs. The app marks such a driver in its GPU driver lists, and when a game starts with it you can tap **Play anyway** or **Change driver**. Nothing is blocked.

- **Turnip v27.0.0-R3** (StevenMXZ) on Adreno 7xx, such as the AYN Thor's Adreno 740: the game's picture is striped and the app's own screens (the stats page, the in-game panel) blink or break. Turnip 27.0.0-R2 or another driver works.

The app knows the build from what the driver reports about itself, not from the name of its folder.

### How do I install a driver from the app's Download list?

You need an internet connection. The app downloads nothing until you tap a file.

1. Open **GPU driver** from Settings or from a game's **Performance** tab.
2. Under **Add a driver**, open a source such as **Balemuni Turnip** for Adreno or **PanVK for Mali** for supported Mali and Immortalis devices.
3. Browse the release names, supported GPUs and file sizes. Tap **Install** on the file you want.

When you see **Installed and picked**, the driver is ready for the next game start. An install from a game's page picks the driver for that game only.

If you see **No network (cannot reach GitHub)** or **GitHub rate limit, try again later**, check the connection or wait and try again.

### How do I install a driver from a zip I already have?

1. Open **GPU driver**, then **From a file** › **Pick a zip file**.
2. Pick the driver zip. It must be a driver package with a `meta.json` inside, the format other Android emulators use.

The page shows **Installed and picked** with the driver's name, or **Not installed** with a reason.

### How do I pick a driver for all games, or for one game?

For all games:

1. Open Settings › Graphics › **GPU driver**.
2. Pick **System** or an installed driver, then go back.

For one game:

1. Hold the game's cover and open the **Performance** tab.
2. Tap **GPU driver**.
3. Pick **Default** to follow Settings, **Recommended** if a device-specific recommendation is available, **System**, or an installed driver.

What you should see: the row shows the name you picked. A game's own choice wins over the one in Settings. The change applies the next time the game starts, not to a running game.

### How do I go back to the system driver, or remove a driver?

Go back: Settings › Graphics › **GPU driver** › **System (the phone's own driver)**. For one game, set its own **GPU driver** row to **Default** or **System**.

Remove:

1. Open **GPU driver** and tap **Remove** beside the driver.
2. Confirm with **Remove driver**. This removes the driver's installed copy from the entire app.

### How do I check which driver a game really used?

- **Settings row.** Settings › Graphics › **GPU driver** shows **System** or the picked driver's name.
- **Readiness check.** Settings › Help › **Readiness check**, section **GPU**. The line **GPU and driver** names the GPU, its Vulkan version and the driver, and ends with **the system's driver** or **custom driver** and its name. **GPU driver picked** shows your choice. A game with its own driver has a line **Its own GPU driver**.
- **Graphics self-test.** Since 0.1.1 it runs on the driver picked in Settings. Its log has the line `graphics selftest: GPU driver: system` or `graphics selftest: GPU driver:` and the driver's name.
- **Game log.** Near the top, look for `GPU driver: system` or `GPU driver:` and the driver's name, followed by `(picked in the launcher; …)`. With a custom driver the log also has `[nxlaunch] env DM_VK_DRIVER=…` and `[vk] custom GPU driver: …`. The line `[vk] driver: …` names the driver that really ran. A line with `the system driver is used` means the custom driver could not be loaded.

### A driver made things worse. What can I try?

1. Go back to **System (the phone's own driver)** and start the game again, to confirm the driver is the cause.
2. Open a source under **Add a driver** to try a different release.
3. Try a driver from another source in the list.
4. If only one game is affected, give that game its own driver (hold the cover › **Performance** › **GPU driver**) and leave the others alone.
5. Run Settings › Help › **Readiness check** and **Graphics self-test** on the new driver.

The first start on a new driver can stutter or show objects late, because each driver builds its own pipeline cache. Judge it on the second start.

If the game closes with **The GPU driver stopped responding, so the game had to close.**, that driver does not work for this game: pick another.

### Can a Mali or other non-Adreno device use a custom driver?

Turnip is for Adreno GPUs only. A Mali or Immortalis GPU can use PanVK, the open Mesa driver for Arm GPUs, from **PanVK faux123** or **PanVK for Mali** under **Add a driver**. On a Xclipse or PowerVR GPU the system driver is the only choice.

On a Mali GPU the phone's own driver has no placed memory maps. The app needs them to show the game's picture: without them the screen stays black while the game runs, and the app says so before the game starts (**Not ready for this game**). So on a Mali phone, **System** is no way out. Not every PanVK build has placed memory maps either:

- **PanVK faux123** v1.1.5 and later: placed memory maps on Mali-G57 and G77, as its release notes say. On a Retroid Pocket 4 Pro (Mali-G77) v1.1.6 passed every check of the app and the game started. In Banana Native's device reports, a phone with a Mali-G720 ran Ocarina of Time on v1.1.6 at 50 to 60 fps.
- **PanVK for Mali**: its newer builds report placed memory maps, but with Arm's kernel driver mapping them fails. The app checks this before the game starts and says so.

When you try a PanVK build, open Settings › **Readiness check**. The line **GPU and driver** must end in **custom driver** and the driver's name. If it ends in **the system's driver**, the PanVK build did not load on this phone, and the start-up notice says so too.

Whether games draw correctly past the start on PanVK is not known yet. Mali devices are untested by the developer, so a report with the Readiness check's **Copy report** and the game's log helps.

### What do the Readiness check and the Graphics self-test tell me?

Settings › Help › **Readiness check** checks Android, memory, file access, the GPU, the picked driver and each game's needs. Its verdict is **Ready**, **Ready, with limits** or **Not ready**, and a failed item has a button that opens the fix, such as **Pick a GPU driver** or **Allow file access**. **Run again** repeats it, and **Copy report** copies the text for a bug report. If you change the driver while it is open, leave the screen and open it again.

Settings › Help › **Graphics self-test** needs no game. It draws a test picture for a few seconds and ends in **PASS** or **FAIL**, with a return code. Since 0.1.1 it runs on the driver you picked. A FAIL on the system driver with a PASS on a custom one means: use the custom one.

When a game starts, the app runs the same check for that game on that game's driver. If something required is missing you see **Not ready for this game** with **Try anyway**.

### What does "% of draws skipped" mean?

The driver could not draw part of the picture. If the message says **Part of the picture is not drawn on this GPU driver**, try another driver. If it says **This GPU has no mesh shading**, another driver may not change it.

### The picture is wrong. What can I try?

- Another GPU driver.
- **Recommended** at the top of the game's **Performance** tab, if it shows.
- Another **Upscaler**. FSR 1 is too bright on Qualcomm's driver in some games.
- **Build again**, if the game's page or a message asks for it.

The flickering title screen and black races in Mario Kart 8 Deluxe are fixed in 0.1.1. If you still see them, report it with the log.

### Objects are black or missing for a few seconds on the first launch after an update. Is that a bug?

No. After an app update that changes how shaders are made, the GPU driver has to compile each game's drawing pipelines again. Until a pipeline is ready, the things that need it are not drawn, so they look black or missing and then appear. This happens once per game. The second launch is back to normal. If it still happens on every launch, report it with the log.

### The device gets hot and the frame rate drops. What now?

That is thermal throttling. Let the device cool down; a cooler helps. A lower **Frame rate cap** or **Resolution** reduces the load.

## Audio

### Is the audio crackle fixed, and what do I send if it is not?

0.1.1 changes the pacing of the audio renderer, which fixes crackle in games that use it. Octopath Traveler 0 also got a fix for its six-channel output. Whether every game is clean is not known yet.

If it still crackles, open an issue with the game and its version, where in the game it happens, your device, and the log of that run (**Share log**).

## Second screen companions

### What is a companion, and what does it need?

A companion is a set of pages for one game, shown on the second screen while the game runs on the main one. The pages are read live from the running game: a map, your party, items or quests. It is a separate download per game, installed from a catalog.

It needs:

- a second display. The app uses the first display Android reports besides the one the game is on. That is the built-in second screen of a dual-screen handheld such as the AYN Thor. An external display should count too, but only the Thor is tested;
- a built game, with the game update the companion supports;
- the companion installed for that game.

On a single-screen device the game runs without it. A game without a companion leaves the second screen free for Android.

### What does the second screen show while I am in the app, not in a game?

The game the controller is on, and what you can do with it:

- a built game: its name, **Ready**, its companion and when you last played it, with **Play** and **Game page**;
- a game to build: what the app found for it, with **Build…** (it opens the game's sheet);
- a game that is building: the build's step and progress, with **Stop build** and **Screens off**;
- after **Play**, for a game with a companion: its cover until the companion is up. This also shows when the game starts from a home screen shortcut or a frontend;
- anything else (the first start, Settings and its pages, the Readiness check, a game's page): the Peanuts Native logo.

With a controller connected, each button shows the controller button that does the same: **A** is the main action, **Y** the second one, **X** opens Settings. Without one, they show the app's own icons (the gear for Settings). You can always tap them. The controller always stays on the main screen. While a question or a game's sheet is open on the main screen, the second screen dims and waits until it closes. The drifting peanuts behind both screens are one background: they carry on from one screen to the other.

In Settings, the second screen explains what the D-pad is on: a section with its rows and their values, or a row with what it does, its value now and the app default. A switch can be flipped there too.

During a game without a companion the second screen shows the game's live stats by default (Settings › Screens › **Games without a companion**, which can also show the game's cover or leave the screen to Android): the frame rate against the game's target and how many frames are on pace, a frame-time graph, the 1% low, the GPU's load and clock, the CPU's clock, the SoC's temperature, the battery's power in watts and the time left, the RAM, and whether the phone is throttling; tap it again for the game's cover. The gear in the stats card's corner picks what it shows (**Simple**, **Normal**, **Full**, or each item by hand) and the screen guards for an OLED panel: a black background, a pixel shifter that moves the page a pixel every 30 seconds, dimmer fixed labels, a dim after 10 minutes without a touch and a black screen after 30. A touch brings it back. The choices are kept for every game.

Tap the console mode (**DOCKED** or **HANDHELD**) or the frame rate on the stats page to change it for the running game, as the in-game panel does. While the stats page shows, the overlay over the game hides, since the same values are below; Settings › Graphics › **Overlay** › **With bottom stats** brings it back.

A four-finger tap on the game hides the companion or the stats page and gives the second screen to Android until the next four-finger tap, which shows it again.

On Home, open Settings with the top-screen gear or press **X**, as shown under the gear. The second screen also has a Settings button. To give the second screen back to Android while you are in the launcher, turn off Settings › Screens › **Bottom screen**. This setting controls the launcher and the optional cover shown while playing without a companion.

### Which games have a companion?

Settings › Screens › **Dual-screen companions** shows the catalog: **Your games** first, then **For games you have not added yet**. Most games on the tested list have a companion: the README's table says which. The catalog is read online, so the list can change without an app update.

### How do I install a companion for the first time?

With the build (the usual way):

1. Tap the game's cover to open its sheet.
2. Look at the **Dual-screen companion** row. It shows the companion's version and size, and **Installs after the build** while its switch is on.
3. Tap **Build**. The companion is downloaded and installed as the last step.

Later, for a game that is already built:

1. Open Settings › Screens › **Dual-screen companions**.
2. Find the game under **Your games** and tap **Install**.
3. Wait for the line at the top to read **Installed …**.

You can also do it from the game's own page: hold the cover › **Game** tab › **Companion** section › **Install**.

What you should see: the row reads **installed** with the version and **up to date**, and the game's cover has a green badge with two bars. Start the game: the companion appears on the second screen. Close the game before you install. A companion installed while the game runs loads at the game's next start.

### How do I see which version is installed, update it, or go back to an earlier one?

- **See the version:** the **Dual-screen companion** row in the game's sheet, in Settings › Screens › **Dual-screen companions**, or in the game's **Game** tab. It reads **installed** and the version, then **up to date** or the newer version that is available.
- **Update:** tap **Update** in Settings › Screens › **Dual-screen companions** or in the game's **Game** tab. **Rebuild** also updates it.
- **Go back to an earlier version:**
  1. Open the game's sheet and tap **Versions…** (in the game's **Game** tab the button is **Versions**).
  2. The sheet lists every release, newest first, with its date and size. The installed one is marked **installed**. Tap a row to read its release notes.
  3. Tap **Roll back** on an older version, or **Switch to** on a newer one.

What you should see: **… is active. It loads at the game's next start.** A version you used before is kept on the device (**on this device**) and switches without a download. **Forget** deletes such a kept version.

Each download is checked against its published checksum. A release without a checksum cannot be installed.

### How do I install a companion without the internet?

Install it from its `.dsmod.zip` file, the same file the catalog downloads (for example `010015100B514000-SuperMarioWonderDS-1.0.1.dsmod.zip` from the [eden-duo-companions](https://github.com/igawa6/eden-duo-companions) releases, copied to the device).

1. Open Settings › Screens › **Dual-screen companions** and tap **Install from file**. In a game's own page it is the **Companion** section › **Install from file**: that one takes only that game's companion.
2. Pick the `.dsmod.zip` file.
3. The app says what happened: **Installed** with the companion's name, version and game, **Updated … from version …**, or why it was not installed.

The file goes through the same installer as a catalog download: it must be a companion for one game, its zip must be whole and its module must match the checksum in its manifest, and it must not need a newer app. A file has no published checksum, so the companion shows as **unverified**. A file for a game that is not in your library yet is installed too: the app says so, and the companion is used once you add and build the game. A file older than the installed version asks first; the installed version stays on the device under **Versions**. Close the game before you install. **Update** and **Rebuild** later install the catalog's version when it is newer.

What the refusals mean:

- **This file is not a dual-screen companion:** it is not a `.dsmod.zip`, or not a whole one. Pick the companion's file.
- **This companion file is damaged:** download it again.
- **This companion is for another game:** you picked it from another game's page. Use that game's page, or Settings.
- **This companion needs a newer version of the app:** update the app first.

### How do I remove a companion, or turn the second screen off for one game?

Remove: tap **Remove** in Settings › Screens › **Dual-screen companions** or in the game's **Game** tab, or **Remove companion** in the Versions sheet. Close the game first. The game and its saves stay, and the catalog can install the companion again.

Turn it off without removing it:

1. Hold the game's cover and open the **Game** tab.
2. In the **Companion** section tap **Second screen**.
3. Pick **Off**. **Physical display** turns it back on.

What you should see: the row reads **Off: the companion does not load**. It applies at the game's next start, and the second screen is left to Android.

On a device without a second display the row starts at **Off: no second display found, the companion does not load**, and a new build does not install the companion unless you tick it. Pick **Physical display** to load it anyway, for a display you connect later.

### What can I do on a companion's pages?

It depends on the companion. In general:

- **Views.** Most pages only show the game's state and change nothing. Fire Emblem: Three Houses shows the chapter, turn and phase, the battle map with every unit, and the selected unit's card. Echoes of Wisdom shows your location and equipped items.
- **Touch.** Pages take taps and gestures, for example to switch pages, and give haptic feedback. Some send button presses to the game.
- **Settings inside a companion.** Some companions have their own options, such as hiding a part of the game's HUD on the main screen because the second screen already shows it. It is per companion and covers only the parts that companion handles. There is no app-wide switch for it.

The companions are published with screenshots and a description of each at https://github.com/igawa6/eden-duo-companions.

### Why is the companion empty or waiting?

- **After an app update:** a companion that uses map or helper features needs **Build again** once. Hold the cover › **Storage** › **Build again** › **Rebuild**.
- **Game update:** your game update must be the one the companion supports. Check **You have** in the game's sheet against the README's list. After switching to or installing a version that does not list your game's build, the app warns that it may fail to load.
- **Installed while the game was running:** it loads at the game's next start. Stop the game and start it again.
- **Second screen is Off** for that game: see the entry above.
- **No second display:** on a single-screen device nothing is shown.
- **App too old for the companion:** the install is refused with a message that asks you to update the app.

### What happens with companions when I am offline?

The catalog is read from the internet each time. Offline:

- Settings › Screens › **Dual-screen companions** says **The catalog could not be loaded** and you cannot install or update.
- A game's sheet may read **No dual-screen companion is available for this game** even though one exists. Go online and tap Settings › Library › **Rescan**.
- A build still finishes. The game is ready to play without the companion, and you can install it later.
- A companion that is already installed keeps working. It is on the device.
- The Versions sheet needs the catalog too, so you cannot switch versions offline.

### What are the current limits?

- A companion works only with the game update it was made for.
- A companion cannot be installed, switched or removed while the game runs.
- Octopath Traveler 0: the stats pages and hiding the map HUD work. Hiding the battle party cards and moving the command panel do not work yet.
- Only the AYN Thor is tested as a second screen.

## Mods

### What kinds of mods work?

Local mods only: `romfs` file replacements, cheats, `exefs` code and IPS patches (in `exefs_patches`, or beside the code in `exefs`). The emulators' `.pchtxt` text patches in `exefs` work as they are, without turning them into IPS first: the app applies their `@enabled` patches to the build their `@nsobid-` line names. The app downloads nothing and has no mod catalog.

A mod whose code is made for a 32-bit version of a game cannot run, because the app plays only the games' 64-bit versions; the app refuses it and says why. A mod the game's profile has a port for installs as that port lays it out, without its code. Mario Kart 8 Deluxe has one for CTGP Deluxe 1.1.1 (support by davdxpx): add the download as it comes from ctgpdx.com, and its tracks race in 4.0.1's cups. Its conversion is a mod kit with a version of its own: the app gets the kit when you add the mod, and Mods & Cheats shows it, with What's new, and updates it when you say so. CTGP Deluxe added by an earlier version of the app is converted where it is: Mods & Cheats and Play offer it ([the game's note](../../dm/games/0100152000022000/README.md#ctgp-deluxe-android)).

A mod for one of the game's DLC keeps its files in a folder named after the DLC's title ID (for Fire Emblem: Three Houses `010055D009F78000`, its second DLC is `010055D009F79002`). The app installs those files for that DLC, and the mod's row says **DLC 2 files**. They are read when the game opens that DLC, never in place of the game's own files. A mod installed before this change with such a folder was laid over the game's files: delete it and add it again.

A mod whose zip has other folders beside `atmosphere/`, such as Cobalt's `engage/` for Fire Emblem Engage, keeps them as files of the game's SD card, and its row says **SD card files**. A zip with nothing but such folders installs the same way: Cobalt's mods, made to be extracted to the card's root (`engage/mods/<name>/`). The game sees these files only when its code opens the SD card, which mods with code do; what it writes there goes into the game's own SD card folder. A plugin among them (an `.nro` file) makes the mod one with code, prepared by the [build with mods](#what-is-a-build-with-mods).

### How do I add or remove a mod?

Mods are in the game's page, not in the build sheet. The game must be built first: for a game that is not built the section reads **Build the game first**.

1. Hold the game's cover. Its page opens.
2. Open **Mods & Cheats** (on a narrow screen: the **Game** tab › **Mods & Cheats**), and pick **Mods** at its top.
3. Tap **Add** and pick the mod's folder or zip file. Atmosphère-layout folders and plain `romfs`/`exefs` folders are recognized.
4. The mod appears in the list, turned on. The line under its name says what it carries: **Files**, **Cheats** or **Code**. Files and cheats apply at the game's next start. A mod with code is built by itself, see [What is a build with mods?](#what-is-a-build-with-mods)

A mod made for another game, or for another version of the game, is refused with a message that names the build or title ID it is for. Nothing is installed then.

To remove a mod, tap the bin at the end of its row and confirm with **Delete**. Its files are deleted from the device. The game and its saves are not changed.

### How do I turn a mod on or off?

Use the switch in the mod's row. A change applies at the game's next start. When the switch changes which code mods are on, their build starts by itself. When two mods that are on touch the same file, the one higher in the list wins. A new mod goes to the end of the list. To move a mod up or down, tap **Change order** under the list, move it with the arrows and tap **Save**. The new order applies at the game's next start. When it changes the order of the code mods that are on, their build starts by itself.

### What is a build with mods?

File mods and cheats apply without a build. A mod that carries code reads **Code: needs a build with mods**. You do not start that build yourself: it starts when the mod is installed, and again whenever a switch, a new order or a delete leaves a set of code mods that has no build yet. The **Build with mods** row in the same **Mods** section shows the progress, then **Ready**, or **Failed** with the reason (tap the row to read all of it). The build is a separate variant: the normal build is kept as it is.

Only one build runs at a time. If another build is running, or a mod is still being installed or deleted, the row reads **Waiting** and the build starts when that has finished. Keep the app open while it waits. If the app was closed in between, open the game's **Mods** section again and the build starts.

A build that failed or was cancelled does not start again by itself. Tap **Build with mods** to try again, or change which code mods are on.

A mod that hooks the game through an `.ips` patch and a module of its own can work this way: Luminescent Platinum on Pokémon Brilliant Diamond builds and runs. A mod that patches the game's code while the game runs (exlaunch-style hooks) can work too: Pokémon Compass on Pokémon Scarlet builds and runs. The section then shows **A hook module: it changes the game's code while the game runs** with what to expect. A hook on a part of the code this app converts differently does not take effect, and the game's log names it in a `[RED] hooks:` line. If a set of mods cannot be built at all, it shows **Cannot build with these mods** and the reason.

Once it reads **Ready**, every start of the game uses the mods that are on: the page's **Play**, a tap on the cover, a home screen shortcut. Turn a mod off or delete it and the game starts without it. While code mods are on but their build is not ready (it is running, waiting or failed, or it was made by an older version of the app and is made again), **Play** does not start the game. It says how far the build is and when it should be ready, and starts the build if it has not started yet. A home screen shortcut or a frontend opens the app's home screen with the same message. The game without its code mods can read the save you made with the mods and write over it at its start, before its first picture: Pokémon Brilliant Diamond does this to a Luminescent Platinum save. **Play without mods** in that message starts the game without them once, after a warning. Nothing of a code mod is used then, not its files or cheats either: they belong to its code. Mods that are only files or cheats apply either way. If you change which code mods are on, the new set is built by itself, and a set that was built before is used again as it is. After you rebuild the game itself, replace a mod's files or update the app, tap **Rebuild with mods**: it redoes the parts that changed and keeps the rest.

### How do I use cheats?

Open the game's page › **Mods & Cheats**. Cheats that come with the app are listed there. **Add** takes a cheat file (`.txt`), a `.zip` or a folder, in the Atmosphère, Eden, Yuzu or Ryujinx layout. Each cheat has a switch; a switch works at once while the game runs and is kept for its next start. A file made for another game is refused, and one for another version of the game asks first.

To take your cheats with you, tap the name they were added under and pick **Save as a ZIP**. It holds your files as you added them, in Atmosphère's folders (`atmosphere/contents/<title ID>/cheats/<build ID>.txt`), for your Switch or for **Add** on another device.

While you play, the quick menu has **Cheats** and **Mods** tabs with the same switches, each with its state (**Running**, the buttons it waits for, **Not possible here** or **Next start**). A cheat that sets a number has a field to change it; the cheat file itself is never changed. Settings › App › **Mods tab** turns the tabs off.

### What happens to my cheats after a game update?

A cheat file is for one version of the game. While **Mods & Cheats** is open on that version, Peanuts notes the code around each cheat's place (**Getting ready for game updates.**). After an update, open **Mods & Cheats** once: Peanuts looks each place up in the new version, and a cheat runs there only where the code is the code it was made for. Such a cheat reads **Moved**. The others are listed, off, with the reason. To keep one cheat to the version it was made for, hold it (or press **Y** on it) and pick **Only for** that version.

Your cheat files are never changed or deleted by this. A file for the new version is always used as it is.

## Troubleshooting

### The game crashes at start or shows a black screen. What should I check?

1. Settings › Help › **Readiness check**.
2. The firmware (Settings › Console › **Firmware**).
3. Another GPU driver.
4. The game update: **You have** in the game's sheet must be a version under **This build supports**.
5. **Build again**, if the app was updated since the build.

After a crash the app shows the reason it knows, with a **Share log** button.

For a black screen, try another GPU driver first. On a device whose system driver is older than Vulkan 1.3, install a custom driver. On a Mali GPU, see **Can a Mali or other non-Adreno device use a custom driver?** Then run the **Graphics self-test**. If it passes and the game is still black, report it with the log.

### The build ran out of storage or memory. What now?

Out of storage: the card offers **Free up space** and **Retry**. Free space on the volume the build writes to, then retry. The build picks up what it can.

Out of memory, typically on an 8 GB device: update to 0.1.1 or later, which builds with fewer workers on low-memory devices. A build that Android ended for memory resumes with fewer workers, so tap **Resume**. Close other apps before a large build. If it still fails, build the game on a PC or a Mac, or report it with its build log (**Share log** › **Newest build**): its summary says whether Android ended the build for memory.

### How do I report a bug well?

Open an issue at https://github.com/igawa6/peanuts-native/issues and pick the form that fits:

- **Game problem**: a game crashes, freezes, shows a black screen, draws wrong, runs slowly, or its sound, controls or saves misbehave. It asks for the log of that run: hold the game's cover › **Storage** › **Share log** right after the problem, before you start the game again, or Settings › Help › **Share log**. Its file name starts with the game's title ID.
- **Build problem**: adding a game went wrong (the import, Prepare or the companion fails, stops, never finishes, or the app closes during it). It asks for the `.zip` of **Share log** › **Newest build**, attached as it is.
- **Setup or app problem**: keys, firmware, the game folder and the library (a missing game, **Wrong version**, **File gone**), storage, installing a driver, a companion or a mod, saves, the second screen, or the app itself.
- **Desktop builder problem**: building a game on a computer ([BUILDER.md](BUILDER.md)) fails.
- **Feature request**: one idea per post; search first and add a 👍 to an existing one.

**Requests for new games are not accepted** as issues, nor requests for another version or DLC of a game: such issues are closed. The games and versions the app supports are in the README's Supported games list.
- A companion's page shows something wrong: that goes to the [companions' own issues](https://github.com/igawa6/eden-duo-companions/issues).

The problem forms ask the rest mostly as picks from a list: the game with its version, the app version, the device, chip, RAM and Android version, the GPU driver, the Readiness check's verdict (its **Copy report** text goes in the last box), the settings you changed and whether it worked before. Before you report, update the app and build the game again (hold the cover › **Storage** › **Build again**): many reports are fixed by that.

A screenshot or a short video helps for a wrong picture. Never attach or link game files, keys or firmware.

## Updating the app

### Do I need to rebuild my games after an update?

After updating to 0.1.9, each game's shaders are made again once. This version translates shaders in a new way, so shaders made by 0.1.8 or 0.1.7 cannot be updated in place in a few seconds as before. Until they are made again, the game keeps playing with the shaders it has, without this version's graphics fixes. The game's page shows **Shader update · Optional** beside the game: tap it, then **Update shaders**, then **Rebuild** on the sheet that opens (or open **Build again** and tap **Rebuild**). The shaders are then made on the device in the background, and the game still plays meanwhile. It takes about as long as the shader part of a first build, from about 10 minutes for a small game to 40 minutes or more for one with many shaders, so keep the device charging. The game's code is kept, except for Trails in the Sky 1st Chapter and FANTASY LIFE i, whose code is made again too. A game with code mods waits for its build with mods: **Play** says when it is ready. The first start with the new shaders can show black or missing objects for a few seconds, once per game.

In general, rebuilding every game after an app update is recommended. An update can change how a game's code and shaders are prepared, and a game built by an older version keeps the old result until it is built again. Hold the game's cover, open **Storage**, tap **Build again**, then **Rebuild**. Your saves are not touched. It is quick when the game's code is otherwise current. What the update changed is made again, which can take as long as a first build (all the shaders, when the update changed how they are translated); what it did not change is kept from the last build.

The game's sheet, opened with **Build again**, says which app version made its graphics. "Built with this app version" is up to date. "Built with 0.1.8" or "Built with 0.1.7" comes with a plain note: the game's shaders are made again once after this update, with **Rebuild** or **Update shaders**, and it plays with the ones it has until then. A warning **Built with 0.1.3**, or any version before 0.1.7, means the game still plays but misses the graphics fixes since then, and only **Rebuild** brings them.

### Will I lose my saves?

No. An update keeps the app's storage, and saves are in it. For a game with code mods, the first start after an update backs up its save first, so **Restore saves** can bring back the save from before the update. For other games, use **Back up saves** before updating if you want a copy. A game with code mods waits for its build with mods after an update: **Play** says when it is ready. Uninstalling can delete saves: Android asks whether to keep the app's data. Use **Back up saves** first.

### How do I tell which version I have?

The build name is under the app's title on the home screen and in Settings › **About**. A release build reads `peanuts-native-0.1.9`. Every log starts with it too.

## Credits

Peanuts Native is a fork of Banana Native by moceure, which is based on nxnative by seedds. Companions run on the Eden Duo runtime.
