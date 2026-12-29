# Sandbox
You can emulate in-game battles and gameplay using the `Sandbox` page.

## Lineup
You can create and manage many lineups using the lineup list, with create, duplicate, delete, and rename capabilities. On a phone, tap the "Lineups" button to open the list.

### Unit
Open the cat list and tap a unit to add it to the lineup. You can also tap an empty cell to open the list. The Bench is a store detached from the battle where you can put units you often swap between.

Drag a unit to another cell to move it, or drag it outside the lineup to remove it.

To change a unit, tap on their icon. This opens a popup where you can change its form, level, talents, and talent orbs. In Versus Mode, tap and hold an orb to turn it on or off. Changes to a Unit are remembered, and the next time you add that unit to another lineup, its status will be restored.

### Combos
You can add a cat combo to the lineup by double tapping it. Any cat combos that a stage restricts will be highlighted red, and active cat combos will be highlighted green.

### Sharing
The "Manage" button under the lineup list can export the current lineup or import another one. A lineup can be exported as an image, `YAML`, or `WikiText`, and all three can be imported again. You can import a lineup by selecting its file or by pasting its text.

### Roguelike
This mode has special behaviors specific to it. There are "Bonuses" as well as "Registration" that can be attached to units.

Selecting a Roguelike map causes you to automatically enter Roguelike mode. In this mode, the lineup behaves differently, the list of available cats narrows, and many configuration options are disabled.

The lineup in this mode is replace-only. Dragging units outside of the lineup does not remove them, and dragging units on top of the lineup swaps them.

There are two buttons within the lineup: "Global Bonus" and "Cat Bonus." One is for the bonuses that apply to groups of cats or other attributes, and the other is for cat-specific bonuses.

To "register" a cat on a lineup, tap and hold on their Deploy Icon for 0.7 seconds. Registered cats get a +5 boost to plus level as well as a point drop boost for the respective event stages.

The lineups made under each Roguelike map are also contained to that specific map, as each map has a unique roster and unique mechanics.

There are limits that the game enforces for recruits and bonuses, which are counted under the cat list and within the bonus popups. If you go over a limit for the cat list, the offending cats will be outlined in red. Going over a bonus limit will turn the buttons that open the bonus popups red. When you exceed a limit, "Play" is disabled.

## Stage
Mirror of the `Stages` page and determines what stage you lead into when you tap `Play`.

## Config
Manage game settings using the sections on its sidebar.
- **Settings:** In-game battle settings, as well as how the battle is drawn on your screen. Lowering `Quality` makes the battle run faster on a slow device.
- **Treasure:** Treasure completion percentages for every chapter.
- **Tech:** The tech upgrades you find alongside the Normal cats.
- **Base:** Cat Base Cannon, Style, and Foundation types as well as levels.
- **Items:** Which battle items you have equipped. Some stages block some battle items.
- **Gimmick:** Special mechanics, such as the Cat God's miracles and the Aku Altar's level cap.
- **Invasions:** Which stages the Filibuster Invasion takes over.
- **Tutorial:** Which tutorials are already cleared.

## Battle
Battles are controlled the same way they are in the game. Drag to move the camera and pinch to zoom. If the battle faults, you can continue past the fault or terminate the battle.

## Replay
Your last battle is recorded automatically, and is overwritten by the next one. If you wish to opt out of Replays, you can turn them off using `Settings > Sandbox > Replay > Disable Replays`.

To keep your last battle, tap on the `Latest Battle` button above your saved replays and tap `Save to Library` under `Manage`, or turn on `Settings > Sandbox > Replay > Auto-Save BCV` to save every battle as you leave it. `Saved BCV Name` picks what those replays get called.

When on this tab, the "Play" button instead becomes "Watch" which allows you to watch the replay. To exit the replay, hold a finger on the screen for two seconds.

### Folders
Saved replays can be organized into folders, which can go up to four levels deep. `Create Folder` makes one inside the selected folder, and its name is edited in the title field like a replay's. `Delete Folder` deletes the selected folder and every replay inside it, and asks you to tap it again to continue.

To move a replay or folder, press and hold it for a moment to pick it up, then drag it into another folder, or onto an empty spot to take it back out.

### Sharing
A saved replay only keeps the battle itself and the files it used from your mod. Everything else comes from the file host when you watch it, which means a later game update can change how it plays.

`Export to BCV` writes every file the battle loaded into a single file. This means the replay can be shared with users that don't have your mod, and that it is not affected by game updates. To watch a `BCV` file somebody gave you, tap `Upload`.

You can change where a replay gets its files from using `Settings > Sandbox > Replay > Replay Source`:
- **Hybrid:** Uses the files inside of the replay, and the current game files for the units that were not part of the lineup. The default option.
- **BCV:** Only uses the files inside of the replay.
- **VFS:** Only uses the current game files.

`Export to MP4` turns the replay into a video, which requires a browser that can encode video.
