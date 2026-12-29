# Sandbox
You can emulate in-game battles and gameplay using the `Sandbox` page.

## Lineup
You can create and manage many lineups using the list on the right, with create, duplicate, delete, and rename capabilities.

### Unit
You can add Units by using the cat list on the left, through either click or drag. The Bench is a store detached from the battle where you can put units you often swap between. Cats will show their level, cost, talent orbs, and whether they have any talents, as well as if the stage's current restriction affects them.

To change a unit, click on their icon. Any changes made under this page will apply to the Unit in your lineup. Under "Abilities" there is also a custom Orbs section that lets you set talent orbs for your Units. In Versus Mode, click and hold an orb to turn it on or off.

Changes to a Unit are remembered, and the next time you select that unit under another lineup, its status will be restored. For mods, this behavior persists for the last 3 enabled mods only.

To remove a unit from a lineup, right-click on them and the context menu will give you an option to do so, or you can drag the unit to any space outside the "Lineup" area.

### Combos
You can add a cat combo to the lineup by double-clicking it. You can also search cat combos by name, type, and strength. Any cat combos that a stage restricts will be highlighted red, and active cat combos will be highlighted green.

### Sharing
The "Manage" button under the lineup list can export the current lineup or import another one. A lineup can be exported as an image, `YAML`, or `WikiText`, and all three can be imported again. You can import a lineup by selecting its file or by pasting its text.

### Roguelike
This mode has special behaviors specific to it. There are "Bonuses" as well as "Registration" that can be attached to units.

Selecting a Roguelike map causes you to automatically enter Roguelike mode. In this mode: lineup behavior changes, the available cats on the cat list narrows, and many configuration options are disabled.

The lineup in this mode is replace-only. Dragging units outside of the lineup does not remove them and dragging units on top of the lineup swaps them.

Provided within the lineup are two buttons: "Global Bonus" and "Cat Bonus." They are self-explanatory: one is for the global bonuses that apply to groups of cats or other attributes, and the other is for cat-specific bonuses.

To "register" a cat on a lineup, click and hold on their Deploy Icon for 0.7 seconds. Registered cats get a +5 boost to plus level as well as a point drop boost for the respective event stages.

The lineups made under each Roguelike map are also contained to that specific map. This is due to each map having a unique roster as well as unique ability-changing mechanics detached from the regular game.

There are limits that the game enforces for recruits and bonuses. Provided under the cat list and within the bonus popups are counters for these limits. If you go over a limit for the cat list, the offending cats will be outlined in red. Separately, going over a bonus limit will cause the buttons that open the bonus popups to become red. When you exceed a limit, "Play" is disabled.

## Stage
Mirror of the `Stages` page and determines what stage you lead into when you click `Play`.

## Config
Manage game settings using dedicated sections on a left sidebar.

- **Settings:** In-game battle settings alongside a meta `Device` section that dictates the HUD layout and how the battle is drawn.
- **Treasure:** Treasure completion percentages for all 9 chapters, defaults to 100%.
- **Tech:** The tech upgrades you find alongside the Normal cats.
- **Base:** Cat Base Cannon, Style, and Foundation types as well as levels.
- **Items:** Which battle items you have equipped, note that some stages block some battle items.
- **Gimmick:** Cat God's behavior, the level cap of the Aku Altar, and the War and Expenses Trust Funds. An option is only available on stages that use it.
- **Invasions:** Which stages the Filibuster Invasion and its Zombie Outbreak take over.
- **Tutorial:** Which in-game tutorials are already cleared.

## Replay
Save gameplay to lightweight `bcv` format, or export to other video formats.

### Body
- **Name:** An input field that changes and displays the name of the replay.
- **Meta:** Lists non-game details about the session.
- **Game:** Lists details that pertain to the game specifically.
- **Lineup:** The lineup that the replay uses, click units for read-only information. It can also be exported from here.
- **Manage:** Allows you to save the replay to disk and export it to specific formats.

### Behavior
Replays are saved automatically, which may increase load times. If you wish to opt-out of Replays and reclaim your load times, you can turn Replays off using `Settings > Sandbox > Replay > Disable Replays`.

Only your last gameplay session is saved. Said session is saved in a temporary folder, and is overwritten by the next session. To save it to a permanent file, you can click on the `Latest Battle` button and click `Save to Disk` under `Manage`, or turn on `Settings > Sandbox > Replay > Auto-Save BCV` to save every battle as you leave it. `Saved BCV Name` picks what those files get called.

Saved replays live in the `sandbox` folder and can be organized into sub-folders. `Create Folder` makes one inside the selected folder, and its name is edited in the title field like a replay's. Click and hold a replay or folder to drag it into another folder, or onto an empty spot to take it back out. `Delete Folder` deletes the selected folder and every replay inside it, and asks you to press it again to continue.

When on this tab, the "Play" button instead becomes "Watch" which allows you to watch the replay. Exit the replay by clicking and holding the "Pause" keybind (default `Esc`).

Every file that the game loads is saved in the `.bcv` file. This means any Replay from any mod can be shared to other users that don't have that mod installed.

You can change where a Replay gets its files from using `Settings > Sandbox > Replay > Replay Source`:
- **Hybrid:** Uses the files inside of the Replay, and your on-disk files for the units that were not part of the lineup. The default option.
- **BCV:** Only uses the files inside of the Replay.
- **VFS:** Only uses your on-disk files.

Exporting to video formats requires the FFMPEG Add-On, which you can install under `Settings > Add-Ons > FFMPEG`.

Continuing past a Fault is saved in the replay, and the replay will continue past the same Fault when you watch it. If the replay encounters a different Fault it will end, and a toast will tell you so.

## Keybinds
Battle can be controlled using Keybinds defined under `Settings > Sandbox > Keybinds`. There are even some Keybind exclusive behaviors, such as quickly restarting or ending a battle, or opening the Live Diagnostics popup.
