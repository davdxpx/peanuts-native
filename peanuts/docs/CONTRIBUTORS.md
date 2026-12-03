# Contributors

<!-- Written by peanuts/scripts/credits.py from peanuts/contributors.tsv and the game catalog. To add someone, or something: a row in
contributors.tsv, then run the script. A game needs no row, its contributor is in peanuts/games.tsv. -->

Everyone who brought code, games and tools to Peanuts Native, with what they made. The README has the same list under
[Credits](../../README.md#credits-and-license). What they made is also listed [by feature](#features).

## People

### [intermission88](https://github.com/intermission88)

- **Brought to Peanuts Native:** 13 Sentinels: Aegis Rim, Advance Wars 1+2: Re-Boot Camp, Captain Toad: Treasure Tracker, Digimon Story Time Stranger, EA Sports FC 27, Kirby and the Forgotten Land, Kirby Star Allies, Kirby's Return to Dream Land Deluxe, LEGO 2K Drive, LEGO CITY UNDERCOVER, LEGO MARVEL Super Heroes, Mario Kart 8 Deluxe, Minecraft Dungeons II, STORY OF SEASONS: Grand Bazaar, Super Mario 3D World + Bowser's Fury, Super Mario RPG, Tetris Effect: Connected, Tomodachi Life: Living the Dream, WarioWare: Get It Together!
- **The builder for PC, Mac and Linux:** With packs on every thread on Windows, and Oodle and Unreal shaders on macOS and Apple Silicon. (#13, #70, #72, #328, #481, #889)
- **Stats on the bottom screen:** Play time, the stats page, its console mode and frame rate cap, and its new look. (#282, #289, #523, #955 to #957, #1410)
- **The overlay's pill:** And an overlay that hides while the stats page shows, the in-game menu's look, and its settings on one row each. (#516, #538, #1201, #1419)
- **Sort on Home:** By last played, name, recently added and play time. (#557)
- **Graphics:** The CRT filter's Dot matrix and LCD3x looks, and the filter on the bottom screen's companion too. (#1543, #1548)
- **Project:** The guide for adding a game (`peanuts/docs/NEW-GAME.md`). (#34)
- **Graphics:** Multisample resolves into a smaller texture, Resolution scale for integer targets, images viewed in the format the shader declares, and movie colours by the stream. (#629, #734, #962, #1094)
- **Speed:** Kirby and the Forgotten Land's frame limits on its own clock, caps for games that pace by whole refreshes, and a lock that can spin before it sleeps. (#624, #963, #992)
- **Games:** LEGO MARVEL Super Heroes' streets, EA SPORTS FC 27's second controller, names in STORY OF SEASONS: Grand Bazaar, small Unreal heap blocks, and the release notes popup on Android 13. (#35, #551, #729)
- **Tools:** The on-device packer keeps ptcl shaders, the Unreal shader step on exFAT drives, the NVN sampler builder's getters, and a title's icon beside its .nup. (#37, #38, #71, #268)
- **The overlay:** A live frame-time graph, 1% low and chip temperature.
- **Games:** Kirby's frame stalls through texture placement, Mario Kart 8 Deluxe packs with update 4.0.1, Tomodachi Life on the AYN Thor, Digimon Story Time Stranger's errors and Tetris Effect's launch crash. (#40, #86, #114)

### [davdxpx](https://github.com/davdxpx)

- **Brought to Peanuts Native:** Tomodachi Life: Living the Dream
- **Peanuts Local:** Local wireless play on the same Wi-Fi: the co-op module, the host's side, player IDs, rooms to host and join, the Players tab with Remove, and the guide. Big packets go over the room's own link, and every player runs on the host's clock, so phones with different screens stay in step. (#1221 to #1226, #1483, #1505)
- **CTGP Deluxe in Mario Kart 8 Deluxe:** Converts the original download on the device: all 64 tracks, 16 extra cups beside the game's own, title screen, speedometer, second music, song titles, records and trophies of their own. Add again and a picked atmosphere folder never make a second copy. (#1135, #1256, #1489, #1493)
- **amiibo:** A stand of the host's own with no keys, the amiibo area of a game's page with import, and the card, tab and show while a game looks for one. (#711 to #713, #1329)
- **Home:** Five views, the phone dock, filter tabs only where there are games, Continue and New, the jump by letter, the tablet split, the pad's own buttons, and long libraries that stay quick. (#897, #1115)
- **Themes and pictures:** Ten themes beside Classic over both screens, and a cover and banner of your own for every game. (#1095, #1107)
- **Incremental builds:** Each stage of a phone build keeps what an earlier build made, by its exact inputs, checks a sample byte for byte and makes again only what changed, with a full check later while the phone charges. An Import again of Animal Crossing: New Horizons went from 7 min 31 s to 1 min 2 s on an AYN Thor. (#150)
- **Faster shader split and rewrite:** Yaz0 in C (Mario Kart 8 Deluxe's split from 8:09 to 16 s on the phone), the walk of a .nup by its nodes, and the code rewrite on the fast cores. (#150)
- **Build queue:** Games build one after the other while you are away, wait for heat, battery and play, and a game that crashes, hangs or fills the storage never holds the next one. (#448, #555, #813)
- **Build from the game page:** Base, update and DLC as cards, the Builds page that follows every build, a percent that follows the time, Only while charging and Overnight. (#1037, #1039, #1131)
- **Update found:** A newer update or DLC beside a built game says so on its cover, and one tap builds it in. (#150)
- **Build kits:** Each game's tables as a signed kit with no code in it, fetched only once the player allows it, for an app of 35 MB instead of 86. (#1104, #1140, #1228, #1261)
- **Build kit versions:** Every game's build kit says what each of its versions brought and who made it. (#1347)
- **From the big app to the small one:** Built games keep playing without a kit and without internet, and the first build asks in plain words. (#1346)
- **Building from .nsz and .xcz:** Compressed files in the app and in the desktop builder, rebuilt below the reader. (#186)
- **Share build log:** One zip with everything a build left. (#139)
- **Import pack:** A pack made on a computer or another phone, before the first build. (#260, #404)
- **Builds:** One packer job at a time, XCI files read from their secure partition (Hyrule Warriors: Age of Calamity), damaged files named at the import, one progress bar for every build, about 10 MB less app, and the pack's pairs made on the phone. (#151, #404, #764, #1089)
- **Builds:** The 0.1.11 hotfix: Hogwarts Legacy and other big games find their shaders without running out of memory, Xenoblade Chronicles: Definitive Edition and Hades build on the phone again, DLC of a newer key generation imports, a stopped build offers the kit download and says where and why it stopped, and a game's page no longer stalls. Sparking! ZERO's code rewrite runs first and alone again, a stopped build stays stopped after a restart, Pause and Build all say what they do, and the build kit download shows how far it is, with Hide and Cancel. (#1474, #1475, #1477, #1478, #1484, #1506, #1508, #1510, #1514, #1518, #1523, #1528, #1529)
- **Storage:** Clear storage says what goes first and shows that it counts, Free up space says that it deletes, and backups leave out the keys. (#1485, #1520, #1530)
- **Builds:** A build that fails says why, with an ID of its own and Retry only where a retry can help; a game that closes is told by where it happened, and crash logs name the game's thread and the code it was in. (#1498, #1500, #1501)
- **App:** Allow file access as one row on Home, and a companion's Remove, its versions list, a mod's switch and an amiibo import that show they are working. (#1522, #1531, #1532)
- **Cheats for every game:** Code cheats on Android, live status and reload, import of zip, txt and folders in every common layout, the Mods & Cheats page, the in-game tab and number fields. (#436 to #441)
- **Cheats after a game update:** A cheat file keeps working on a newer version of the game: each place is found again by the code around it and checked before a cheat writes there. (#677)
- **Save cheats as a ZIP:** The cheats you added leave the app again, byte for byte, in the folders a Switch with Atmosphère reads. (#1330)
- **Mod kits:** A ported mod's conversion as a signed kit with versions, What's new, Update and Go back, CTGP Deluxe first. (#1343)
- **Code mods with hooks:** exlaunch modules start, their hooks work and the Mods card says so (Pokémon Compass), and Cobalt for Fire Emblem Engage gets an SD card and its plugins. (#1101, #1133, #1497)
- **.pchtxt patches:** Applied as they are, no PC and no IPS, and Ryujinx zips install as they are packed. (#1092)
- **A mod's own shaders:** Models and effects a mod brings draw completely, its shaders are translated once. (#1147)
- **DLC mods and the order of mods:** A mod for a DLC changes that DLC, and you choose which mod wins. (#1091, #1253)
- **In-game menus:** The game menu for the session, the quick menu with its tabs, two menus, one menu or the bottom screen, and a quick menu button of your own. (#678 to #680)
- **Smooth Experience:** Games start with their cover instead of logs and notices, and tester messages only in Developer view. (#852)
- **Pop-ups:** Short messages that slide in over the game and go on their own. (#1139)
- **The cover lifts into the game:** It grows out of Home into the start screen. (#1099)
- **Game page:** The game at the left and its areas at the right, the same on phones, explained on the second screen, opened with a quick Y, with the shader update as one quiet line. (#445 to #447, #704, #840)
- **Settings:** Ten sections, one search, the bottom screen that explains each row, About with Peanuts cracked, and an icon of its own for every row and folder. (#312, #315, #405, #827, #1118)
- **Users and Miis:** Users with pictures, Miis drawn from your own firmware, an editor, import from other emulators, and the question Who's playing? at the start. (#321, #400)
- **Saves for each user:** The Saves tab and Settings work on the save of the user you pick, and a save can be copied to another user. (#432, #442)
- **First-run setup:** One question at a time, and the peanut cracks open as you go. After an update Set up works and built games stay, and a phone whose folder picker shows nothing has a way past. (#698, #1464, #1504)
- **Several game folders:** Games, updates and DLC from the phone and the SD card in one library. (#696, #1024)
- **Frontends:** The Frontend folder for Cocoon and others, and covers and banners from ES-DE and Cocoon. (#681, #1137)
- **Menu sounds:** A soft tone for each step, choice and Play, with one switch shared with the in-game menus. (#1019)
- **App updates:** A page with the whole notes, a download that goes on where it stopped, every failure in words, and a Changelog in Settings. Hotfix versions and a Beta channel: the update page marks a beta, and the switch works at once. (#1344, #1345, #1481, #1502)
- **GPU driver page:** Picking and adding a driver, and Mali phones pointed to a PanVK build that can run games. (#106, #296)
- **The launcher on the second screen:** The focused game, its build or the logo on the bottom screen, with motion, a start page and the pad's buttons. (#94)
- **Swap screens:** The game on the other display and the companion on the built-in one, also after Recents. (#136)
- **Companions on every device:** From the in-game menu, beside the game with a controller, on a TV, and Settings, Screens that fits the device. (#1134, #1146, #1200)
- **TV and monitors:** A TV is never taken for the second screen, Play on the TV is a choice, and the AYN Odin 2's hidden screen is not used. (#407, #1217, #1342)
- **Companion versions:** A page for each version with its notes as text, and a companion screen without system bars or a frozen Back. (#104, #191)
- **App:** Covers that outlive their NSP, controller focus on Home's filters, dump folders in every layout, mod folders kept out of the library, builds known by their build, and a wrong keys file that changes nothing. (#101, #105, #171, #249, #404, #862)
- **Sound:** Sound that follows the game's pace, so games that slow down no longer drop it. (#399)
- **Speed:** The GPU clock floor that reaches 8 Gen 2 and 8 Gen 3, and pipelines and transform feedback captures learned and made before the next start. (#457, #710)
- **Graphics:** Breath of the Wild's blocky glow. (#178)
- **Games:** Tomodachi Life: Living the Dream: its clock through sleep and restarts, and its boot crash. (#336, #345, #365)
- **Issue forms and the game catalog:** Seven forms and the Supported games table from one source, kept up to date by themselves. (#175)
- **Project:** Reviews of pull requests and answers to issues, the publishing checks in CI and for a contributor's clone, the pull request template, tests that never reach the real repository, the list of protected files, the launcher icon, and this list. (#102, #1111 to #1113, #1129, #1262, #1337)

### [tapionallanaire](https://github.com/tapionallanaire)

- **Brought to Peanuts Native:** Batman: Arkham Knight, CRISIS CORE –FINAL FANTASY VII– REUNION, Double Dragon Revive, DRAGON QUEST VII Reimagined, FANTASIAN Neo Dimension, FANTASY LIFE i: The Girl Who Steals Time, Hogwarts Legacy, NARUTO X BORUTO Ultimate Ninja STORM CONNECTIONS, NARUTO X BORUTO Ultimate Ninja STORM CONNECTIONS (US release), The Legend of Heroes: Trails through Daybreak II, Trails in the Sky 1st Chapter, Trails in the Sky 2nd Chapter, Xenoblade Chronicles 2, Xenoblade Chronicles 3, Xenoblade Chronicles: Definitive Edition
- **Load NSP and XCI directly:** Uncompressed files build and play in place, without a second copy. (#1183)
- **Guest Vulkan:** The presentation path for games that bring their own Vulkan renderer. (#996)
- **EGL and OpenGL ES:** Forwarded on Android and shared with NVN, for STORM CONNECTIONS. (#843, #844, #847, #850, #853)
- **Xenoblade Chronicles:** Definitive Edition, 2 and 3 on Android. (#639 to #642, #645)
- **Graphics:** Texture and sampler handles against the executing pools, bindless handles from local memory, 64 KB packaged tiles, small layered targets that wait for their pipeline, cheaper texel buffers, and no NaN in FINAL FANTASY RESONANCE's light. (#567, #572, #785, #838, #1079, #1172)
- **Games:** Hogwarts Legacy with its thermal cap and Hogsmeade at 60 fps, the Trails games, FANTASY LIFE i, Batman: Arkham Knight's roads, and groundwork for Trails beyond the Horizon and Borderlands 3. (#513, #580, #657, #1157 to #1159, #1173)
- **Import:** An update that carries the whole game imports over a base without its own, and a game starts in a language it has. (#639, #881)
- **Tools:** Readers for Level-5 and PH3 archives, the APK built on Windows, and the pull request readiness checks. (#54, #836, #1000, #1128)
- **Games:** FINAL FANTASY TACTICS 1.2.0, Advance Wars 1+2's memory pool, the Unreal 4.27 allocator's page alignment, new versions of Trails in the Sky 1st Chapter and FANTASY LIFE i, and code builds and notes for DRAGON QUEST VII, CRISIS CORE and FANTASIAN. (#228, #231, #236, #575, #578, #579, #783, #800)
- **Host:** Occlusion and flush options, and pausing a thread that waits inside the system. (#818, #1214)

### [g0giberry](https://github.com/g0giberry)

- **Speed:** A Vulkan series for Android: push descriptor updates that write only what changed, scoped barriers, deferred uniform updates, remembered descriptors, and the GPU clock floor under a cap. (#503 to #506, #562, #563, #1145)
- **Graphics:** Super Mario Odyssey's flashing samplers, bright flashes outdoors, DOOM's depth passes, primitive restart and geometry shaders. (#521, #978, #982, #1142, #1143)
- **Controls:** Stick anti-deadzone. (#1055)
- **Host:** Frame generation pacing, unmounting add-on content, an unfenced sync, and quieter logs. (#526, #528, #976, #1144)
- **Games:** Hyrule Warriors: Age of Calamity finds its Expansion Pass.

### [elliott-groves](https://github.com/elliott-groves)

- **Tools:** Development builds beside the app. (#60)

### [dnyan007](https://github.com/dnyan007)

- **Brought to Peanuts Native:** DRAGON BALL FIGHTERZ, DRAGON BALL: Sparking! ZERO, Stray, Viewfinder
- **Games:** DRAGON BALL: Sparking! ZERO's start and 60 fps, and Stray and Viewfinder at 60 fps. (#167, #168, #290, #379, #426)
- **Graphics:** GPU-written terrain in block-compressed textures. (#302)

### [skyhong2002](https://github.com/skyhong2002)

- **Brought to Peanuts Native:** STEINS;GATE RE:BOOT
- **App:** Standalone .nup updates in the library, and Prepare surviving a missed status read. (#181, #185)

### [ssv0225](https://github.com/ssv0225)

- **Brought to Peanuts Native:** New Pokémon Snap
- **Tools:** DRPF archives, and the shader tools on Linux. (#307 to #310)

### [999sian](https://github.com/999sian)

- **Brought to Peanuts Native:** Yoshi's Crafted World
- **Graphics:** Samplers by the view's format, streamed mip levels and buffer-texture classes (Yoshi's Crafted World). (#140)

### [ts-miller](https://github.com/ts-miller)

- **Speed:** The frame rate cap in the GPU clock floor, and textures written one texel at a time without stalls. (#220, #403)
- **Graphics:** Occlusion query opcodes. (#263)
- **Games:** Metroid Dread's long black screens on loading, and games that watch textures they write.

### [shamonj03](https://github.com/shamonj03)

- **Brought to Peanuts Native:** FINAL FANTASY (Pixel Remaster), FINAL FANTASY XII THE ZODIAC AGE, Pokémon Mystery Dungeon: Rescue Team DX
- **Graphics:** Textures filled before their first use, dual-source outputs, handles split over two words, and FINAL FANTASY XII's sharp picture. (#419, #420, #950, #951)
- **Tools:** Virtuos archives and programs embedded in a game's code. (#417, #418)

### [fireworksordie](https://github.com/fireworksordie)

- **Brought to Peanuts Native:** Pokémon: Let's Go, Eevee!, Pokémon: Let's Go, Pikachu!
- **Graphics:** Depth and stencil state set again in each render pass on Qualcomm's driver. (#252)

### [nomnomab](https://github.com/nomnomab)

- **Brought to Peanuts Native:** SPY×ANYA: Operation Memories

### [danielcamilo1](https://github.com/danielcamilo1)

- **The CRT filter:** Scanlines, CRT and Curved CRT, live from the in-game menu. (#397)
- **Host:** Socket waits that no longer hold up a stop of all threads. (#611)

### [gerdguerrero](https://github.com/gerdguerrero)

- **Games:** Fire Emblem Engage 2.0.0's memory alignment. (#540)

### [thehobbit85](https://github.com/thehobbit85)

- **Import:** Games with more than 64 add-on files, files cut off in the copy named on the card, shaders on a microSD card, and solid .nsz files on every shared storage. (#689, #692, #697, #877)
- **App:** Home-screen shortcuts with the whole cover, Fill only where it works, and the console's own controls that stay connected. (#701, #874, #875)
- **Tools:** Shader libraries only with the package they were built from, and the upstream marker check. (#690, #708)
- **Builds:** Hades and the other games without shader_groups build again, Polish and Thai only for a game that can list them, and each version once in the issue forms. (#1465, #1467, #1468)

### [zelkibuilds](https://github.com/zelkibuilds)

- **Brought to Peanuts Native:** OCTOPATH TRAVELER II, TRIANGLE STRATEGY
- **Tools:** The importer and large .nup files on macOS. (#549, #1053)
- **Speed:** A game's own default frame rate at its start. (#1052)

### [Tauburn42](https://github.com/Tauburn42)

- **Games:** Trails in the Sky 1st Chapter out of its lowest resolution. (#822)

### [Alliance-Sky](https://github.com/Alliance-Sky)

- **Brought to Peanuts Native:** OCTOPATH TRAVELER, Sea of Stars, Untitled Goose Game
- **Graphics:** Dynamic state and push descriptors on Qualcomm's driver before 512.800, and background pipelines as a recommended setting. (#767, #907, #981)
- **Speed:** Frame rates up to 120 fps in Sea of Stars and up to 60 in OCTOPATH TRAVELER, memory given back without stalls, and the memory saving mode only where it is needed. (#886, #937, #1194, #1239)
- **Games:** Persona 4 Golden's Android results.

### [buinghia98](https://github.com/buinghia98)

- **Brought to Peanuts Native:** The Hundred Line -Last Defense Academy-
- **App:** Restart options as one choice, the log panel after the first frame, and caps without a variant. (#859)
- **Tools:** MVGL archives with 24-byte entries. (#751)

### [bryan-era24](https://github.com/bryan-era24)

- **Brought to Peanuts Native:** Cult of the Lamb, Super Smash Bros. Ultimate
- **Games:** Hyrule Warriors: Age of Calamity at 60 fps: the menu's GPU hang, cutscenes in step with their voices, and the interface's speed. (#878, #936, #964)

### [marojiro](https://github.com/marojiro)

- **Brought to Peanuts Native:** Battle Brothers, DEAD OR ALIVE Xtreme 3 Scarlet
- **Tools:** KTGL archives that carry their index. (#1244)

### [aldotms89](https://github.com/aldotms89)

- **Brought to Peanuts Native:** Resident Evil 6
- **Tools:** MT Framework archives in both forms, and the rewriter's scheduled jump tables. (#653, #654, #1031)

### [Sed-El](https://github.com/Sed-El)

- **Brought to Peanuts Native:** Crash Bandicoot N. Sane Trilogy, THE HOUSE OF THE DEAD 2: Remake, THE HOUSE OF THE DEAD: Remake
- **Host:** Audio buffers flushed for stopped streams, and movie colours per game. (#974, #975)
- **Tools:** Alchemy archives version 12, a table base between check and load, and Devil May Cry 3 Special Edition's profile. (#793, #863, #973)

### [ridhanwara](https://github.com/ridhanwara)

- **Brought to Peanuts Native:** MotoGP 25
- **Graphics:** Block-compressed copies only when a read needs them. (#824)

### [darth0n3](https://github.com/darth0n3)

- **Brought to Peanuts Native:** Ōkami HD

### [Filip722](https://github.com/Filip722)

- **Brought to Peanuts Native:** Bluey: The Videogame, K-Pop Rising - Dream to Shine, Mighty Morphin Power Rangers: Rita's Rewind, Paper Mario: The Thousand-Year Door
- **Speed:** Attachment checks reused within a draw, and descriptor updates only for what was removed. (#1054, #1059)

### [ddagent](https://github.com/ddagent)

- **Brought to Peanuts Native:** Mega Man Star Force Legacy Collection
- **Graphics:** Virtual-pool buffers across the GPU and CPU paths. (#883)
- **Host:** The two-part gesture call. (#912)
- **Games:** Mega Man Star Force Legacy Collection's launch crash in 0.1.10. (#1527)

### [ArchOwlen](https://github.com/ArchOwlen)

- **Project:** The first issue and discussion forms. (#5)

### [rossmessing](https://github.com/rossmessing)

- **Brought to Peanuts Native:** BALL x PIT, Broforce, Dead Cells, Hollow Knight, Hollow Knight: Silksong, Pepper Grinder
- **Import:** Good dumps with unused hash levels are no longer called damaged. (#1149)
- **Host:** Touch history as on the console, the window's origin, the .hvp shader reader (groundwork for Brotato), and a game's own error text that no longer keeps the log open. (#1062, #1274 to #1276)

### [raptaml](https://github.com/raptaml)

- **Brought to Peanuts Native:** Metroid Prime Remastered
- **Graphics:** Metroid Prime Remastered's fog and holograms, in every game that uses the same. (#924, #926)
- **Host:** H.264 movies with pictures that share a packet. (#1252)

### [ydorb-design](https://github.com/ydorb-design)

- **Brought to Peanuts Native:** ASTLIBRA Revision, GrimGrimoire OnceMore
- **Graphics:** Short ranges of their own for small descriptor pools. (#895)

### [aaron4567891-prog](https://github.com/aaron4567891-prog)

- **Brought to Peanuts Native:** Donkey Kong Country Returns HD, Mario & Luigi: Brothership
- **Host:** Movies in decode order with low latency, and Pokémon Scarlet and Violet's pace. (#998, #1308)
- **Mods:** More memory for large mods in Pokémon Shining Pearl. (#1007)
- **Tools:** Groundwork for Spyro Reignited Trilogy. (#1309, #1310)

### [delusional-png](https://github.com/delusional-png)

- **Brought to Peanuts Native:** Dispatch

### [joonhyuk](https://github.com/joonhyuk)

- **Brought to Peanuts Native:** FINAL FANTASY RESONANCE (Asian release)

### [zeedif](https://github.com/zeedif)

- **Brought to Peanuts Native:** PICROSS S, PICROSS S GENESIS & Master System edition, PICROSS S2, PICROSS S3, PICROSS S4, PICROSS S5, PICROSS S6, PICROSS S7, PICROSS S8, PICROSS S9
- **Host:** Play statistics without a user, so PICROSS S4 to S9 start. (#1064)

### [andradereyes](https://github.com/andradereyes)

- **Speed:** The Vulkan replay's hot paths, and a frame rate cap that holds at once when it changes. (#1248, #1254)
- **Controls:** Rumble, and the focus after pause and continue. (#1245, #1246)
- **Games:** Pokémon Legends: Z-A's physics timing. (#1247)

### [vhoxha08](https://github.com/vhoxha08)

- **Crash-safe saves:** A save is written in place with a recovery journal, and only changed files are copied. (#732, #733)

### [2435520275](https://github.com/2435520275)

- **Graphics:** A sampler table for every pool's span. (#1002)
- **Tools:** LINKDATA archives with their own index. (#1004)

### [bombastompa](https://github.com/bombastompa)

- **Graphics:** Combined-handle tables beyond 32 entries. (#1167)
- **Tools:** Compressed Retro shader records (Metroid Prime). (#1163)

### [catmona](https://github.com/catmona)

- **Mods:** Code mods across modules at every frame rate, and a mod's copy of a variant's file. (#635, #685)

### [Eduard-Golub](https://github.com/Eduard-Golub)

- **Graphics:** Frame generation without black bands, and type-2 texture handles (The Witcher 3). (#772, #1114)

### [kenccc](https://github.com/kenccc)

- **Graphics:** Raw image views per game. (#1106)
- **Tools:** EA archives, groundwork for FIFA 18. (#1105)

### [ltkien0105](https://github.com/ltkien0105)

- **Graphics:** Shader keys of copied programs and blending that keeps no NaN (Ori and the Will of the Wisps). (#914, #1211)

### [trefeon](https://github.com/trefeon)

- **Import:** Shaders in a game's DLC. (#1032)

### [arlomonroe](https://github.com/arlomonroe)

- **Tools:** The Mac host builds and boots again. (#1278)

### [beep124214eaw](https://github.com/beep124214eaw)

- **Play beside other apps' sound:** Music or a video goes on while a game runs. (#819)

### [darkwuta](https://github.com/darkwuta)

- **Speed:** Opt-in host frame pacing and handoff. (#969)

### [Ezequiel-CE](https://github.com/Ezequiel-CE)

- **Games:** DRAGON BALL: Sparking! ZERO 2.0.76 at 60 fps. (#1086)

### [frankzzz](https://github.com/frankzzz)

- **Games:** ANIMAL WELL's Android results. (#1080)

### [jhuerta27](https://github.com/jhuerta27)

- **Games:** Mario + Rabbids Kingdom Battle's Android results. (#1238)

### [JoeGeC](https://github.com/JoeGeC)

- **Games:** Fire Emblem: Three Houses without black flickering tiles. (#833)

### [nckstwrt](https://github.com/nckstwrt)

- **Graphics:** Depth textures drawn through a colour view (Luigi's Mansion 3). (#1119)

### [Shape6253](https://github.com/Shape6253)

- **Tools:** ZIP packages with mixed path separators. (#1268)

### [SolberLight](https://github.com/SolberLight)

- **Tools:** Unreal updates that delete files. (#1264)

### [Unknown15u](https://github.com/Unknown15u)

- **Tools:** Snowdrop shader caches. (#1005)

### [virizar](https://github.com/virizar)

- **Host:** Movies of older SDK 4 games. (#1302)

## Features

| Feature | What it is | Made by | Pull requests |
|---|---|---|---|
| .pchtxt patches | Applied as they are, no PC and no IPS, and Ryujinx zips install as they are packed. | [davdxpx](https://github.com/davdxpx) | #1092 |
| A mod's own shaders | Models and effects a mod brings draw completely, its shaders are translated once. | [davdxpx](https://github.com/davdxpx) | #1147 |
| amiibo | A stand of the host's own with no keys, the amiibo area of a game's page with import, and the card, tab and show while a game looks for one. | [davdxpx](https://github.com/davdxpx) | #711 to #713, #1329 |
| App updates | A page with the whole notes, a download that goes on where it stopped, every failure in words, and a Changelog in Settings. Hotfix versions and a Beta channel: the update page marks a beta, and the switch works at once. | [davdxpx](https://github.com/davdxpx) | #1344, #1345, #1481, #1502 |
| Build from the game page | Base, update and DLC as cards, the Builds page that follows every build, a percent that follows the time, Only while charging and Overnight. | [davdxpx](https://github.com/davdxpx) | #1037, #1039, #1131 |
| Build kit versions | Every game's build kit says what each of its versions brought and who made it. | [davdxpx](https://github.com/davdxpx) | #1347 |
| Build kits | Each game's tables as a signed kit with no code in it, fetched only once the player allows it, for an app of 35 MB instead of 86. | [davdxpx](https://github.com/davdxpx) | #1104, #1140, #1228, #1261 |
| Build queue | Games build one after the other while you are away, wait for heat, battery and play, and a game that crashes, hangs or fills the storage never holds the next one. | [davdxpx](https://github.com/davdxpx) | #448, #555, #813 |
| Building from .nsz and .xcz | Compressed files in the app and in the desktop builder, rebuilt below the reader. | [davdxpx](https://github.com/davdxpx) | #186 |
| Cheats after a game update | A cheat file keeps working on a newer version of the game: each place is found again by the code around it and checked before a cheat writes there. | [davdxpx](https://github.com/davdxpx) | #677 |
| Cheats for every game | Code cheats on Android, live status and reload, import of zip, txt and folders in every common layout, the Mods & Cheats page, the in-game tab and number fields. | [davdxpx](https://github.com/davdxpx) | #436 to #441 |
| Code mods with hooks | exlaunch modules start, their hooks work and the Mods card says so (Pokémon Compass), and Cobalt for Fire Emblem Engage gets an SD card and its plugins. | [davdxpx](https://github.com/davdxpx) | #1101, #1133, #1497 |
| Companion versions | A page for each version with its notes as text, and a companion screen without system bars or a frozen Back. | [davdxpx](https://github.com/davdxpx) | #104, #191 |
| Companions on every device | From the in-game menu, beside the game with a controller, on a TV, and Settings, Screens that fits the device. | [davdxpx](https://github.com/davdxpx) | #1134, #1146, #1200 |
| Crash-safe saves | A save is written in place with a recovery journal, and only changed files are copied. | [vhoxha08](https://github.com/vhoxha08) | #732, #733 |
| CTGP Deluxe in Mario Kart 8 Deluxe | Converts the original download on the device: all 64 tracks, 16 extra cups beside the game's own, title screen, speedometer, second music, song titles, records and trophies of their own. Add again and a picked atmosphere folder never make a second copy. | [davdxpx](https://github.com/davdxpx) | #1135, #1256, #1489, #1493 |
| DLC mods and the order of mods | A mod for a DLC changes that DLC, and you choose which mod wins. | [davdxpx](https://github.com/davdxpx) | #1091, #1253 |
| EGL and OpenGL ES | Forwarded on Android and shared with NVN, for STORM CONNECTIONS. | [tapionallanaire](https://github.com/tapionallanaire) | #843, #844, #847, #850, #853 |
| Faster shader split and rewrite | Yaz0 in C (Mario Kart 8 Deluxe's split from 8:09 to 16 s on the phone), the walk of a .nup by its nodes, and the code rewrite on the fast cores. | [davdxpx](https://github.com/davdxpx) | #150 |
| First-run setup | One question at a time, and the peanut cracks open as you go. After an update Set up works and built games stay, and a phone whose folder picker shows nothing has a way past. | [davdxpx](https://github.com/davdxpx) | #698, #1464, #1504 |
| From the big app to the small one | Built games keep playing without a kit and without internet, and the first build asks in plain words. | [davdxpx](https://github.com/davdxpx) | #1346 |
| Frontends | The Frontend folder for Cocoon and others, and covers and banners from ES-DE and Cocoon. | [davdxpx](https://github.com/davdxpx) | #681, #1137 |
| Game page | The game at the left and its areas at the right, the same on phones, explained on the second screen, opened with a quick Y, with the shader update as one quiet line. | [davdxpx](https://github.com/davdxpx) | #445 to #447, #704, #840 |
| GPU driver page | Picking and adding a driver, and Mali phones pointed to a PanVK build that can run games. | [davdxpx](https://github.com/davdxpx) | #106, #296 |
| Guest Vulkan | The presentation path for games that bring their own Vulkan renderer. | [tapionallanaire](https://github.com/tapionallanaire) | #996 |
| Home | Five views, the phone dock, filter tabs only where there are games, Continue and New, the jump by letter, the tablet split, the pad's own buttons, and long libraries that stay quick. | [davdxpx](https://github.com/davdxpx) | #897, #1115 |
| Import pack | A pack made on a computer or another phone, before the first build. | [davdxpx](https://github.com/davdxpx) | #260, #404 |
| In-game menus | The game menu for the session, the quick menu with its tabs, two menus, one menu or the bottom screen, and a quick menu button of your own. | [davdxpx](https://github.com/davdxpx) | #678 to #680 |
| Incremental builds | Each stage of a phone build keeps what an earlier build made, by its exact inputs, checks a sample byte for byte and makes again only what changed, with a full check later while the phone charges. An Import again of Animal Crossing: New Horizons went from 7 min 31 s to 1 min 2 s on an AYN Thor. | [davdxpx](https://github.com/davdxpx) | #150 |
| Issue forms and the game catalog | Seven forms and the Supported games table from one source, kept up to date by themselves. | [davdxpx](https://github.com/davdxpx) | #175 |
| Load NSP and XCI directly | Uncompressed files build and play in place, without a second copy. | [tapionallanaire](https://github.com/tapionallanaire) | #1183 |
| Menu sounds | A soft tone for each step, choice and Play, with one switch shared with the in-game menus. | [davdxpx](https://github.com/davdxpx) | #1019 |
| Mod kits | A ported mod's conversion as a signed kit with versions, What's new, Update and Go back, CTGP Deluxe first. | [davdxpx](https://github.com/davdxpx) | #1343 |
| Peanuts Local | Local wireless play on the same Wi-Fi: the co-op module, the host's side, player IDs, rooms to host and join, the Players tab with Remove, and the guide. Big packets go over the room's own link, and every player runs on the host's clock, so phones with different screens stay in step. | [davdxpx](https://github.com/davdxpx) | #1221 to #1226, #1483, #1505 |
| Play beside other apps' sound | Music or a video goes on while a game runs. | [beep124214eaw](https://github.com/beep124214eaw) | #819 |
| Pop-ups | Short messages that slide in over the game and go on their own. | [davdxpx](https://github.com/davdxpx) | #1139 |
| Save cheats as a ZIP | The cheats you added leave the app again, byte for byte, in the folders a Switch with Atmosphère reads. | [davdxpx](https://github.com/davdxpx) | #1330 |
| Saves for each user | The Saves tab and Settings work on the save of the user you pick, and a save can be copied to another user. | [davdxpx](https://github.com/davdxpx) | #432, #442 |
| Settings | Ten sections, one search, the bottom screen that explains each row, About with Peanuts cracked, and an icon of its own for every row and folder. | [davdxpx](https://github.com/davdxpx) | #312, #315, #405, #827, #1118 |
| Several game folders | Games, updates and DLC from the phone and the SD card in one library. | [davdxpx](https://github.com/davdxpx) | #696, #1024 |
| Share build log | One zip with everything a build left. | [davdxpx](https://github.com/davdxpx) | #139 |
| Smooth Experience | Games start with their cover instead of logs and notices, and tester messages only in Developer view. | [davdxpx](https://github.com/davdxpx) | #852 |
| Sort on Home | By last played, name, recently added and play time. | [intermission88](https://github.com/intermission88) | #557 |
| Stats on the bottom screen | Play time, the stats page, its console mode and frame rate cap, and its new look. | [intermission88](https://github.com/intermission88) | #282, #289, #523, #955 to #957, #1410 |
| Swap screens | The game on the other display and the companion on the built-in one, also after Recents. | [davdxpx](https://github.com/davdxpx) | #136 |
| The builder for PC, Mac and Linux | With packs on every thread on Windows, and Oodle and Unreal shaders on macOS and Apple Silicon. | [intermission88](https://github.com/intermission88) | #13, #70, #72, #328, #481, #889 |
| The cover lifts into the game | It grows out of Home into the start screen. | [davdxpx](https://github.com/davdxpx) | #1099 |
| The CRT filter | Scanlines, CRT and Curved CRT, live from the in-game menu. | [danielcamilo1](https://github.com/danielcamilo1) | #397 |
| The launcher on the second screen | The focused game, its build or the logo on the bottom screen, with motion, a start page and the pad's buttons. | [davdxpx](https://github.com/davdxpx) | #94 |
| The overlay | A live frame-time graph, 1% low and chip temperature. | [intermission88](https://github.com/intermission88) |  |
| The overlay's pill | And an overlay that hides while the stats page shows, the in-game menu's look, and its settings on one row each. | [intermission88](https://github.com/intermission88) | #516, #538, #1201, #1419 |
| Themes and pictures | Ten themes beside Classic over both screens, and a cover and banner of your own for every game. | [davdxpx](https://github.com/davdxpx) | #1095, #1107 |
| TV and monitors | A TV is never taken for the second screen, Play on the TV is a choice, and the AYN Odin 2's hidden screen is not used. | [davdxpx](https://github.com/davdxpx) | #407, #1217, #1342 |
| Update found | A newer update or DLC beside a built game says so on its cover, and one tap builds it in. | [davdxpx](https://github.com/davdxpx) | #150 |
| Users and Miis | Users with pictures, Miis drawn from your own firmware, an editor, import from other emulators, and the question Who's playing? at the start. | [davdxpx](https://github.com/davdxpx) | #321, #400 |
| Xenoblade Chronicles | Definitive Edition, 2 and 3 on Android. | [tapionallanaire](https://github.com/tapionallanaire) | #639 to #642, #645 |
