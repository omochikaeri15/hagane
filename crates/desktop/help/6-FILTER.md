# Filter
You can filter the `Cats` and `Enemies` lists using the "Filter" button above each list. The cat list on the `Sandbox` page uses the same filter, and the `Stages` filter uses the Enemy filter for each enemy's "Attributes."

## Key
There are three rules you can give to anything in the filter: `Must Have`, `Can Have`, and `Cannot Have`. You change the rule by clicking on an icon, a button, or the name of a stat. Each click moves to the next rule, and a fourth click turns it back off.

### Must Have
Outlined in green. The unit must have this to be listed. If you select more than one, the unit must have all of them.

### Can Have
Outlined in orange. The unit must have at least one of the things you outlined in orange. This is counted per section, which is covered under "Sections" below.

### Cannot Have
Outlined in red. Any unit that has this is removed from the list.

## Sections
`Can Have` only looks at the other selections inside of its own section. The sections are `Rarity`, `Form`, `Stats`, `Traits`, `Attack Type`, `Abilities`, and `Combo`.

For example, if you set `Red` and `Floating` to `Can Have`, and also set `Freeze` and `Slow` to `Can Have`, you get units that target Red **or** Floating that also Freeze **or** Slow.

## Stats
Stats have a minimum and a maximum that you can type into. Typing a value sets the stat to `Must Have` for you, and you can click on the name of the stat to change its rule. A stat with nothing typed into it is ignored, no matter what its outline is.

If a stat is set to `Cannot Have`, any unit inside of the range is removed. For example, `Hitpoints` with a minimum of `100000` set to `Cannot Have` removes every unit with 100000 Hitpoints or more.

Stats use your treasures from `Settings > General > Treasures`. The cat list on the `Sandbox` page uses the treasures from `Sandbox > Config > Treasure` instead.

Cats use the `Target Level`. If you leave it empty, it uses level 50, or the unit's max level if that is lower. Enemies use the `Target Magnification`. If you leave it empty, it uses 100%, or the stage's own magnification if you are in the `Stages` filter.

## Abilities
Some abilities have their own values, such as `Freeze` having a chance and a duration. These abilities expand when you give them a rule, and each value inside can be given a range and a rule the same way a stat can. The values decide whether the ability counts as a match or not:
- **Green `Freeze`, green `Duration` minimum of 120:** Lists units that Freeze for 120 frames or more.
- **Green `Freeze`, red `Duration` minimum of 120:** Lists units that Freeze, but for less than 120 frames.
- **Red `Freeze`, green `Duration` minimum of 120:** Removes units that Freeze for 120 frames or more. Units with a shorter Freeze stay.

Durations use your treasures, the same way the ability text does. If a duration changes depending on the trait, the range matches if any of them are inside of it.

## Forms
Cats are checked per form. A unit is listed if one of its forms passes every `Must Have` and `Can Have` by itself. `Cannot Have` is different: if any form has it, the entire unit is removed.

You can also give rules to the form buttons, which changes what forms are checked:
- **Must Have:** The unit needs to have this form, and this form needs to pass the filter.
- **Can Have:** Only these forms are checked, and one of them needs to pass.
- **Cannot Have:** Any unit that has this form is removed. Setting `True Form` to this lists every unit that does not have a True Form.

If you set any form to `Must Have` or `Can Have`, every other `Cannot Have` in the filter only checks those forms.

## Talents
There are two options that decide how talents are handled: `Talents` and `Ultra Talents`. Both have the same three modes:
- **Ignore:** Talents are not counted. The default option.
- **Consider:** Abilities count if the unit has them or can get them through a talent. Stats match anywhere between no talents and max talents.
- **Only:** Only lists units that have talents, with all of them at max level. Abilities only count if a talent gives them.
