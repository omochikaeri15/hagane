# Import
You import game files through the `Import` page. This page can read the game installed on this device, decrypt pack files you provide, and copy raw game files you provide.

## Obtaining Files
The `Import` page has three methods for obtaining game files: `Device`, `Pack`, and `Raw`. `Settings > Files > Source` offers a fourth.

### Source
Fetch the vanilla game files from a file host through `Settings > Files > Source`. This method requires the following:
- **A source link** to an asset payload served from a public bucket. Paste it into the link field and tap "Check for Files Now".
- **Accepting the acknowledgment** that appears when you first check for files, or when the check on launch first finds new ones. Disagreeing keeps your link but downloads nothing. A provider clears the import manifest and may not keep recent or up to date game data.

With `File Handling` set to `Prompt` the app checks the link on launch and offers newer files as a download. `Ignore` never checks on launch. Downloading replaces the contents of your `game` folder with the provider's files, so keep any changes you make inside of a mod.

### Device
Read the game installed on this same device. This method is only available on Android, and requires the following:
- **The cat game installed** for the region you pick, or any of them with `All Regions`.
- **Keys & IV** added through `Settings > General > Manage Keys` so the app can decrypt the game's `.pack` file format.

`Update Only` reads the installed update data, which every device can do without root. `All Content` also copies the game's own data folder, which holds the files the game downloaded after install, and that needs a rooted device that grants this app root access when asked.

If the update data is missing the app was modified or installed in an unusual way. The job stops there unless `Settings > Import > Ignore Modified App` is on, in which case the base app is imported instead.

### Pack
Decrypt `.pack` files provided to the app. This method requires the following:
- **Encrypted `.pack` and `.list` files** on your device. Tap "Select Files" and pick them together in the system file picker; they are copied into the app's own storage for the job.
- **Keys & IV** added through `Settings > General > Manage Keys` so the app can decrypt the game's `.pack` file format.

Choose the region the packs came from and start the job.

### Raw
Copy raw game files you provide to the app. This method requires the following:
- **Raw Game Files** inside of a folder, or a `.zst`, `.tar`, or `.zip` archive. Set `Source` to `Folder` or `Archive` to choose which one the system file picker opens.

Alternatively, you can copy files straight into the `game` folder on your device yourself, using any folder structure you like.

## Sorting Files
Files you import are sorted into the `game` folder for you. You can change how they are sorted using `Settings > Import > Import Structure`:
- **Hagane:** Sorts files into an understandable folder structure where assets are easy to find. The default option.
- **Flat:** Puts every file in the root of the `game` folder.
