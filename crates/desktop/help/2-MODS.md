# Mods
You can create, view, and inject mods into APKs using the `Mods` page.

## Initialize
To initialize a mod, there are two paths: `Automatic` or `Manual`.

### Automatic
Under the `Mods` page there is a button on the top left labeled "Add Mod." Click on this button, it will open a popup with the following options:
- **New**: Creates a new mod folder for you using the name you provide.
- **Android**: Import an existing mod from an installed APK on an Android device. Requires Keys & IV as well as the Android Bridge.
- **BCM**: Import files from a `.zip` or `.bcm` archive.
- **Pack**: Import from an APK, or from the game's proprietary `.pack` and `.list` format. Requires Keys & IV.

All mods initialized through this avenue keep their files inside of a folder named `assets`.

### Manual
Enter the `mods` folder next to the Hagane binary (create it if it doesn't exist) and create a new folder inside of it. The folder name will be the name of your Mod in the Mods list. You can structure the files inside of it however you like.

## Page
Selecting a mod from the list opens its page, where you can change its name, information, and description. The page has the following buttons:
- **Enable:** Applies the mod to every page in Hagane. Only one mod can be enabled at a time, and no mod is enabled when you open Hagane.
- **Browse:** Opens the folder of the mod.
- **Edit:** Opens a popup that lists everything the mod can change. The mod must be enabled.
- **Manage:** Opens a popup with tools that work on the entire mod, which are covered below.
- **Export:** Covered under "Export" at the bottom of this page.
- **Delete:** Deletes the mod. The mod must be disabled.

### Manage
- **Backup:** Saves the entire mod as a backup, which replaces the last backup you made of it. You can manage your backups using `Settings > Files > Disk > Manage Backups`.
- **Restore:** Deletes every file in the mod and brings the backup back.
- **BCM:** Merges another mod into this one. You choose what to keep for files that both mods changed.
- **BCU:** Imports a `.bcuzip` pack. You choose what each unit, enemy, and stage inside of it replaces.
- **Audit:** Compares every table in the mod to the game, and allows you to choose which changes to take. Useful after a game update.
- **Append:** Adds every row and column that the game has and the mod does not, without changing what is already in the mod.

## Develop
There are multiple different avenues that you can take to develop your Mod in different ways. Detailed below is information on how modified assets are handled by Hagane as well as avenues Hagane can help you modify.

### Assets
Within a mod's directory, all files act as an **override** that replaces the vanilla asset, and only that one asset. This means the **only** files you need inside this directory are your **custom** modified assets, not the whole database. This behavior mimics how the game behaves when custom assets are injected.

All files edited under a mod are automatically added to that mod for you. Replacing existing files will always ask you for confirmation before destroying the original.

### Editor
If you are looking to modify data such as Cat & Enemy Abilities, Cat & Enemy Images, as well as Stage Data, read the `Editor` page available on the left sidebar.

### Studio
If you are looking to modify data such as Entity Spritesheets, Models, as well as Animations, read the `Studio` page available on the left sidebar.

## Export
You can export a mod under the `Mods` page by selecting your mod and clicking "Export," in which you are given 3 options:
- **APK**: Patch a `.apk` file you select and export it with the mod applied. Split `.xapk`, `.apkm`, and `.apks` files work as well, and are merged into one APK first. Requires Keys & IV.
- **BCM**: Export into a `.bcm` archive, which is an archive format optimized for low file sizes.
- **Pack**: Export into the game's proprietary `.pack` and `.list` format for pack-specific injection. Requires Keys & IV.

Modified or custom `libnative-lib.so` files can also be injected through an export. These files behave uniquely in that their identity is defined in their file contents and file extension and not by full file name. This allows you to inject custom code for multiple architectures at once without causing file name conflict errors. You will still get conflict errors if they are the same name however, so make sure to rename them off of their original file name if you intend to support multiple architectures.
