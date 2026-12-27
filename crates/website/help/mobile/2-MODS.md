# Mods
You can create, edit, and package mods using the `Mods` page.

## Initialize
Open the mod list and tap "Add Mod." The popup offers the following options:
- **New:** Creates an empty mod for you using the name you provide.
- **BCM:** Imports a mod from a `.bcm` archive.

Mods are kept inside of your browser's storage, which your browser can clear at any time. Export your mods to keep a copy of them.

## Develop
All files within a mod act as an **override** that replaces the vanilla asset, and only that one asset. This means a mod only holds the files it changes, not the whole database. This behavior mimics how the game behaves when custom assets are injected.

Tap "Enable" to browse the game and use the `Sandbox` page with your mod applied. Only one mod can be enabled at a time, and no mod is enabled when you open the website.

### Edit
Tap "Edit" on the page of an enabled mod to open a popup that lists everything a mod can change, sorted into folders. Tap a folder to open it, or type into the search field to narrow the list down. Tap an entry to select it, then tap "Edit Attribute."

This opens a form that lists every value by name. Type a number, flip a switch, or pick an option, and the change is written to your mod right away.

An entry your mod changes is tinted yellow, and an entry your mod adds is tinted green. To put an entry back to vanilla, select it and tap "Sync With "game"" twice.

### Manage
The "Manage" button holds everything that works on the mod as a whole. Everything besides `Backup` and `Restore` requires the mod to be enabled.
- **Backup:** Saves the whole mod as a backup, replacing the last one. A backup is deleted with its mod.
- **Restore:** Deletes every file in the mod and brings the backup back.
- **BCM:** Merges another mod into this one. Files that both mods changed are shown so you can pick what to keep.
- **BCU:** Brings the units, enemies, stages, and art of a BCU pack into this mod. Everything is listed so you can say what each one replaces.
- **Audit:** Compares every table in the mod to the game's, and shows what changed so you can pick what to take.
- **Append:** Adds every row and column that the game has and the mod doesn't. Never changes what is already in the mod.

`Audit` and `Append` are what you use to bring a mod up to date after a game update.

## Export
You can export a mod by selecting your mod and tapping "Export." This packages the mod into a `.bcm` archive, which is an archive format optimized for low file sizes. The archive can be imported into the website and the app alike.

## Desktop
There are more ways to edit a mod on a desktop browser, such as the `Studio` page for editing animations and a right-click menu for editing what you see on the page.
