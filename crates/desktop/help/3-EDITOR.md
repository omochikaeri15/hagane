# Editor
You can invoke the Editor using the **Context Menu**, allowing you to modify and create modded files for a currently enabled Mod. Mods are created through `Mods > Add Mod`, and are enabled through `Mods > YourModHere > Enable`, where `YourModHere` is the name of the mod you'd like to enable.

You can also edit the vanilla game files directly by turning on `Settings > Files > Editor > Unlock "game" Mount`. Mods take priority over this while they are enabled.

## Context Menu
To select files you want to work with, you must right-click to open the Context Menu. You can select a specific file to handle, and select an action to take with it. There are two different options driving Context Menu file access under `Settings > Files > Editor > Context Scope`: `Broad` and `Specific`.

### Broad
Gives the Context Menu access to all currently loaded files related to the page you are seeing on your screen. Makes access easy and quick, but can feel bloated or confusing due to an abundant amount of options the Context Menu provides upfront. The default option.

### Specific
Gives the Context Menu access to files related only to what you right-clicked on. Allows you to decide what to edit by scanning the UI instead of scanning a verbose Context Menu list for your specific file. Requires basic knowledge of what files are used where in Hagane for an efficient workflow.

### Actions
What you can do with a file depends on what the file is:
- **Edit:** Opens the file inside of Hagane's own editor. Animation files open in `Studio` instead.
- **Replace:** Replaces the file with one from your disk.
- **Create:** Creates an image for you, either from a unit's sprite or from text you type.
- **Open:** Opens the file in your default program for it.
- **Find:** Reveals the file in your file manager.
- **Sync:** Replaces the file in your mod with the one from the game.
- **Delete:** Deletes the file from your disk.

The `Stages` page can also create new maps and stages, as well as remove the ones you made.

## Edit Button
The "Edit" button on the page of an enabled mod opens a popup that lists everything your mod can change, regardless of what page you are on. You can search for an entry, select it, and click the button under the list to edit it.

Entries your mod changes are tinted yellow, and entries your mod adds are tinted green. Select a tinted entry and click `Sync With "game"` to put it back to vanilla.

## Editing Mode
There are two editing modes: `Raw` and `Resolved`. The mode can be changed under `Settings > Files > Editor > Editor Mode`. It also decides whether the "Edit" popup names its entries by what they are or by their file name.

### Raw
The real raw file values, with no fancy UI, options, or normalization. It's essentially a text editor that attaches a name to every column and/or row.

### Resolved
Abstracts away from raw file values to provide an easy-to-use but slightly more restrictive editing experience. It displays flags as buttons, clamps input to prevent unreasonable or impossible values, and transforms magic numbers into human-readable words and selections. The default option.

## Buffer Character
When editing a clamped field, you may sometimes notice that Hagane resolves the value mid-write, making it difficult to write the value you want as it transforms inputs such as `100` into `200` when you start writing the value at `1`.

Numeric input fields accept a buffer character: `!`. When this character is included at the start of a field, your value will not be resolved or written until the field is "unfocused." Fields become "unfocused" when you click anywhere outside the input field.