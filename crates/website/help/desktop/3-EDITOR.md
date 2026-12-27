# Editor
You can modify and create files for a currently enabled Mod using the Editor. Mods are created through `Mods > Add Mod`, and are enabled through `Mods > YourModHere > Enable`, where `YourModHere` is the name of the mod you'd like to enable.

There are two ways to open the Editor: the **Context Menu** and the **Edit** button. Both of them write to your mod as you make changes.

## Context Menu
Right-click on the `Cats`, `Enemies`, or `Stages` page to open the Context Menu. You can select a specific file to handle, and select an action to take with it. The Context Menu only opens while a mod is enabled, besides on animations, which are covered under the `Studio` page.
- **Edit in app:** Opens the file in its editor.
- **Replace from disk:** Replaces an image using a file on your computer.
- **Create with sprite:** Creates an icon or banner by posing the unit's own sprite.
- **Create with text:** Creates a nameplate for a map or stage using the text you type.
- **Sync from game:** Replaces your mod's file with the vanilla file.
- **Delete from mod:** Removes your mod's file, bringing the vanilla file back.

Right-clicking on the stage list also allows you to create new maps and stages, and to remove the ones your mod added.

### Context Scope
There are two different options driving Context Menu file access under `Settings > Mods > Context Scope`: `Broad` and `Specific`.
- **Broad:** Gives the Context Menu access to all files related to the page you are seeing on your screen. Makes access easy and quick, but can feel bloated due to the amount of options it provides upfront. The default option.
- **Specific:** Gives the Context Menu access to files related only to what you right-clicked on. Requires basic knowledge of what files are used where for an efficient workflow.

## Edit Button
Click "Edit" on the page of an enabled mod to open a popup that lists everything a mod can change, sorted into folders. Search for what you want to change, select it, and click "Edit Attribute."

An entry your mod changes is tinted yellow, and an entry your mod adds is tinted green. To put an entry back to vanilla, select it and click "Sync With "game"" twice.

## Buffer Character
When editing a clamped field, you may sometimes notice that Hagane resolves the value mid-write, making it difficult to write the value you want as it transforms inputs such as `100` into `200` when you start writing the value at `1`.

Numeric input fields accept a buffer character: `!`. When this character is included at the start of a field, your value will not be resolved or written until the field is "unfocused." Fields become "unfocused" when you click anywhere outside the input field.
