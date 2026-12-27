# Import
You import game files through the `Import` page. This page can both import game files and sort existing files on disk.

## Obtaining Files
The `Import` page has three methods for obtaining game files: `Android`, `Pack`, and `Raw`. There is also a fourth method, `Source`, under `Settings > Files > Source`.

### Android
Pull game files from the installed app on an Android device or emulator. This method requires the following:
- **Root Access** to the device you are pulling the game from so Hagane can access all of its files. Only `All Content` requires this.
- **Android Bridge** downloaded through `Settings > Add-Ons > Android Bridge` so Hagane has access to ADB.
- **ADB Debugging** on your device so Hagane can see and pull files using ADB.
- **Keys & IV** added through `Settings > General > Manage Keys` so Hagane can decrypt the game's `.pack` file format.

There are two types of import:
- **All Content:** Pulls the installed app as well as the files the game downloaded after it was installed.
- **Update Only:** Pulls only the update data that was installed alongside the app.

If the update data is missing, the app was modified or installed in an unusual way, and Hagane will refuse to import it. You can import the base app instead by turning on `Settings > Import > Ignore Modified App`.

If you are interfacing with a real Android device using Windows, you may need to download the device's associated OEM driver under `Settings > Add-Ons > ADB OEM Drivers` or by finding it yourself through a search engine.

Known supported emulators are **MuMuPlayer** and **LDPlayer**. Emulators that I cannot support include **BlueStacks**.

### Pack
Decrypt `.pack` files provided to Hagane. This method requires the following:
- **Encrypted `.pack` and `.list` Files** inside of a folder for Hagane to decrypt for raw game files.
- **Keys & IV** added through `Settings > General > Manage Keys` so Hagane can decrypt the game's `.pack` file format.

### Raw
Copy raw game files you provide to Hagane. This method requires the following:
- **Raw Game Files** for Hagane to copy into its database. These can be inside of a folder, or a `.zst`, `.tar`, or `.zip` archive.

Alternatively, you can create the `game` folder next to Hagane's binary and move the files there yourself.

### Source
Download game files from a file host using `Settings > Files > Source`. This method requires the following:
- **A Source Link** to an asset payload served from a public bucket. Paste it into the link field and click "Check for Files Now."
- **Accepting the Acknowledgment** that appears the first time you check for files.

Hagane checks the link for newer files on launch and asks you before downloading them. You can turn this off by setting `File Handling` to `Ignore`. Downloading replaces the contents of your `game` folder with the provider's files, so keep any changes you make inside of a mod.

## Sorting Files
There are two methods for sorting an existing database, using the `Raw` import method targeting specifically `game` or `game/raw`:

### `game`
Targeting `game` with `Raw` import will flatten the entire database into `raw` and then proceed to run the database sorter on the now flattened database.

### `game/raw`
Targeting `game/raw` with `Raw` import will skip the flattening, only moving unsorted files within `raw` to their new locations.

### Structure
You can change how imported files are sorted using `Settings > Import > Import Structure`:
- **Hagane:** Sorts files into an understandable folder structure where assets are easy to find. The default option.
- **Flat:** Puts every file in the root of the `game` folder.
