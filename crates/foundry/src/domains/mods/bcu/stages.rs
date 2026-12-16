use codex::bcu::manifest::{Identifier, Line, Stage};
use codex::chapter::stage::{Battleground, BattlegroundEntry, MapStageDataEntry, StageOptionEntry, AMOUNT_CELL, ATTACK_CELL, ENEMY_CELL};
use codex::common::Column;
use serde_json::Value;

use crate::domains::stage::names;

use super::cells::Cells;
use super::{counted, plain, Ledger, Note};

const RANDOM: &str = "common.util.unit.EneRand";

const ENEMY_OFFSET: i64 = 2;
const HALF: i64 = 2;
const WHOLE: i64 = 100;
const NO_BASE: i64 = 0;
const NO_TRACK: i64 = -1;
const TABLE_HEADER: usize = 2;
const TABLE_DELIMITER: char = ',';
const ROW_CELLS: usize = 14;
const TITLE_DELIMITER: char = '|';
const TITLE_END: &str = "＠";

fn at<T>(columns: &[Column<T>], field: &str) -> Option<usize> {
    columns.iter().find(|column| column.field == field).map(|column| column.index)
}

fn set<T>(row: &mut Cells<'_>, columns: &[Column<T>], field: &str, value: i64) {
    if let Some(index) = at(columns, field) {
        row.put(index, value.to_string());
    }
}

struct Spawned {
    cells: Vec<i64>,
    odd: bool,
}

fn spawned(line: &Line, enemy: u32, base: bool) -> Spawned {
    let magnification = if line.multiple == 0 { WHOLE } else { i64::from(line.multiple) };
    let attack = if line.multiple == 0 || line.mult_atk == 0 { magnification } else { i64::from(line.mult_atk) };
    let start = i64::from(line.spawn_0).abs();
    let (least, most) = (i64::from(line.respawn_0), i64::from(line.respawn_1));
    let mut cells = vec![0; ROW_CELLS];
    let mut put = |field: &str, value: i64| {
        if let Some(cell) = at(BattlegroundEntry::COLUMNS, field).and_then(|index| cells.get_mut(index)) {
            *cell = value;
        }
    };

    put("start_frame", start / HALF);
    put("respawn_min", least / HALF);
    put("respawn_max", most / HALF);
    put("base_hp_perc", if base { WHOLE } else { i64::from(line.castle_0) });
    put("layer_min", i64::from(line.layer_0));
    put("layer_max", i64::from(line.layer_1));
    put("boss_type", i64::from(line.boss));
    put("magnification", magnification);
    put("score", i64::from(line.score));
    put("time_flag", i64::from(line.spawn_0 < 0));
    put("kill_count", i64::from(line.kill_count));

    cells[ENEMY_CELL] = i64::from(enemy) + ENEMY_OFFSET;
    cells[AMOUNT_CELL] = i64::from(line.number).max(0);
    cells[ATTACK_CELL] = attack;

    Spawned { cells, odd: [start, least, most].iter().any(|frames| frames % HALF != 0) }
}

const RULES: [&str; 5] = ["rare", "num", "line", "min", "max"];
const EVERY: i64 = -1;

fn number(held: &Value, field: &str) -> Option<i64> {
    held.get(field).and_then(Value::as_i64)
}

fn ruled(limit: &Value) -> bool {
    RULES.iter().any(|field| number(limit, field).is_some_and(|value| value != 0))
}

fn beyond(limit: &Value) -> bool {
    let flat = |held: &Value, field: &str, rest: i64| {
        held.get(field).and_then(Value::as_array).is_some_and(|cells| cells.iter().any(|cell| cell.as_i64() != Some(rest)))
    };

    let grouped = ["group", "lvr"].iter().any(|field| limit.get(*field).is_some_and(|held| !held.is_null()));

    let battle = limit.get("stageLimit").filter(|held| !held.is_null()).is_some_and(|held| {
        [("maxMoney", 0), ("globalCooldown", 0), ("globalCost", -1), ("maxUnitSpawn", -1), ("cannonMultiplier", 100), ("unitSpeedOverride", -1), ("enemySpeedOverride", -1)]
            .iter()
            .any(|(field, rest)| number(held, field).is_some_and(|value| value != *rest))
            || [("cooldownMultiplier", 100), ("costMultiplier", 100), ("rarityDeployLimit", -1), ("deployDuplicationTimes", 0), ("deployDuplicationDelay", 0)]
                .iter()
                .any(|(field, rest)| flat(held, field, *rest))
            || held.get("coolStart").and_then(Value::as_bool).unwrap_or(false)
            || held.get("bannedCatCombo").and_then(Value::as_array).is_some_and(|banned| !banned.is_empty())
    });

    grouped || battle
}

fn applying<'a>(stage: &'a Stage, shared: &'a [Value], slot: usize) -> impl Iterator<Item = &'a Value> {
    let aimed = move |limit: &&Value| number(limit, "sid").is_none_or(|sid| sid == EVERY || usize::try_from(sid).ok() == Some(slot));

    stage.lim.iter().filter(|held| !held.is_null()).chain(shared.iter().filter(aimed))
}

pub(super) fn limits(table: &[u8], global: u32, seat: u32, stage: &Stage, shared: &[Value], slot: usize) -> Option<Vec<u8>> {
    let text = std::str::from_utf8(table).ok()?;
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let map = at(StageOptionEntry::COLUMNS, "map_id")?;
    let target = at(StageOptionEntry::COLUMNS, "target_stage")?;

    let own = |line: &&str| {
        let cells: Vec<&str> = line.split("//").next().unwrap_or("").split(TABLE_DELIMITER).map(str::trim).collect();
        let read = |index: usize| cells.get(index).and_then(|cell| cell.parse::<i64>().ok());

        read(map) == Some(i64::from(global)) && read(target) == Some(i64::from(seat))
    };

    let rows: Vec<String> = applying(stage, shared, slot)
        .filter(|limit| ruled(limit))
        .map(|limit| {
            let read = |field: &str| number(limit, field).unwrap_or(0);
            let cells = [i64::from(global), number(limit, "star").unwrap_or(EVERY), i64::from(seat), read("rare"), read("num"), read("line"), read("min"), read("max"), 0];

            cells.iter().map(i64::to_string).collect::<Vec<String>>().join(&TABLE_DELIMITER.to_string())
        })
        .collect();

    if rows.is_empty() && !lines.iter().any(own) {
        return None;
    }

    let ending = lines.iter().map(|line| &line[line.trim_end_matches(['\r', '\n']).len()..]).find(|ending| !ending.is_empty()).unwrap_or("\n");
    let mut body: String = lines.iter().filter(|line| !own(line)).copied().collect();

    if !body.is_empty() && !body.ends_with('\n') {
        body.push_str(ending);
    }

    for row in rows {
        body.push_str(&row);
        body.push(TABLE_DELIMITER);
        body.push_str(ending);
    }

    Some(body.into_bytes())
}

pub(super) fn limit_notes(stage: &Stage, shared: &[Value], slot: usize, filed: bool) -> Vec<Note> {
    let mut notes = Vec::new();
    let held: Vec<&Value> = applying(stage, shared, slot).collect();

    if !filed && held.iter().any(|limit| ruled(limit)) {
        plain(&mut notes, "Limits: the map has no number to file them under, left out".to_owned());
    }

    if held.iter().any(|limit| beyond(limit)) {
        plain(&mut notes, "Limits: unit groups, level caps and battle rules are only in BCU, left out".to_owned());
    }

    notes
}

pub(super) fn titled(table: &[u8], code: &str, map: u32, seat: u32, name: &str) -> Option<Vec<u8>> {
    let text = std::str::from_utf8(table).ok()?;
    let mut lines: Vec<&str> = text.split_inclusive('\n').collect();
    let prefix = code.trim_end_matches(|held: char| held.is_ascii_digit() || held == '-');
    let (key, _) = names::stage_name_address(prefix, map, seat);
    let line = names::stage_name_rows(text, TITLE_DELIMITER).get(&key).copied().unwrap_or(key as usize);
    let mut row = Cells::read(lines.get(line).copied()?, TITLE_DELIMITER);
    let cell = row.cells.get_mut(seat as usize).filter(|cell| cell.trim() != TITLE_END)?;

    *cell = name.chars().filter(|held| !matches!(held, '\r' | '\n' | '\t')).map(|held| if held == TITLE_DELIMITER { ' ' } else { held }).collect::<String>().trim().to_owned();

    let rebuilt = row.write(TITLE_DELIMITER);

    lines[line] = &rebuilt;

    Some(lines.concat().into_bytes())
}

fn random(enemy: &Identifier) -> bool {
    enemy.cls == RANDOM
}

pub(super) fn ground(table: &[u8], stage: &Stage, ledger: &Ledger) -> Result<(Vec<u8>, Vec<Note>), String> {
    let rows = Battleground::rows(table, None).map_err(|err| format!("The stage file cannot be read: {err}"))?;
    let text = std::str::from_utf8(table).map_err(|_| "The stage file is not text".to_string())?;
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let config = lines.get(rows.config).copied().ok_or_else(|| "The stage file has no settings row".to_string())?;
    let separator = rows.separator;
    let mut notes = Vec::new();

    let listed = &stage.data.datas;
    let base = listed.last().filter(|line| line.castle_0 == 0).and_then(|line| line.enemy.as_ref()).and_then(|enemy| ledger.enemy(enemy));
    let (mut written, mut rolled, mut unplaced, mut odd) = (Vec::new(), 0, 0, 0);

    for (slot, line) in listed.iter().enumerate().rev() {
        let Some(enemy) = line.enemy.as_ref() else {
            continue;
        };

        if random(enemy) {
            rolled += 1;
            continue;
        }

        let Some(id) = ledger.enemy(enemy) else {
            unplaced += 1;
            continue;
        };

        let held = spawned(line, id, base.is_some() && slot + 1 == listed.len());

        odd += usize::from(held.odd);
        written.push(held.cells);
    }

    let mut settings = Cells::read(config, separator);
    let ending = if settings.ending().is_empty() { "\n" } else { settings.ending() };
    let backdrop = stage.bg.as_ref().and_then(|held| ledger.background(held));
    let castle = stage.castle.as_ref().and_then(|held| ledger.castle(held));

    set(&mut settings, Battleground::CONFIG_COLUMNS, "width", i64::from(stage.len));
    set(&mut settings, Battleground::CONFIG_COLUMNS, "base_hp", i64::from(stage.health));
    set(&mut settings, Battleground::CONFIG_COLUMNS, "min_spawn", i64::from(stage.min_spawn));
    set(&mut settings, Battleground::CONFIG_COLUMNS, "max_spawn", i64::from(stage.max_spawn));
    set(&mut settings, Battleground::CONFIG_COLUMNS, "max_enemies", i64::from(stage.max));
    set(&mut settings, Battleground::CONFIG_COLUMNS, "anim_base_id", base.map_or(NO_BASE, |id| i64::from(id) + ENEMY_OFFSET));
    set(&mut settings, Battleground::CONFIG_COLUMNS, "time_limit", i64::from(stage.time_limit));
    set(&mut settings, Battleground::CONFIG_COLUMNS, "is_base_indestructible", i64::from(stage.boss_guard));

    if let Some(id) = backdrop {
        set(&mut settings, Battleground::CONFIG_COLUMNS, "background_id", i64::from(id));
    }

    let mut body = String::with_capacity(table.len());

    for (index, line) in lines.iter().enumerate().take(rows.enemies.start) {
        match (Some(index) == rows.header, index == rows.config) {
            (true, _) => {
                let mut header = Cells::read(line, separator);

                set(&mut header, Battleground::HEADER_COLUMNS, "is_no_continues", i64::from(stage.non_con));

                if let Some(id) = castle {
                    set(&mut header, Battleground::HEADER_COLUMNS, "base_id", i64::from(id));
                }

                body.push_str(&header.write(separator));
            }
            (false, true) => body.push_str(&settings.write(separator)),
            (false, false) => body.push_str(line),
        }
    }

    if !body.is_empty() && !body.ends_with('\n') {
        body.push_str(ending);
    }

    for cells in &written {
        let row: Vec<String> = cells.iter().map(i64::to_string).collect();

        body.push_str(&row.join(&separator.to_string()));
        body.push(separator);
        body.push_str(ending);
    }

    for line in lines.iter().skip(rows.enemies.end) {
        body.push_str(line);
    }

    if rolled > 0 {
        plain(&mut notes, format!("Enemies: {} left out for drawing a random enemy, only BCU has those", counted(rolled, "line")));
    }

    if unplaced > 0 {
        notes.push(Note { text: format!("Enemies: {} left out for naming a pack enemy that was not imported first", counted(unplaced, "line")), grave: true });
    }

    if odd > 0 {
        plain(&mut notes, format!("Enemies: the game counts spawn times in twos, {} rounded down", counted(odd, "line")));
    }

    let wide = listed.iter().filter(|line| i64::from(line.spawn_1).abs() > i64::from(line.spawn_0).abs()).count();
    let floored = listed.iter().filter(|line| line.castle_1 > line.castle_0).count();
    let grouped = listed.iter().filter(|line| line.group != 0).count();

    if wide > 0 {
        plain(&mut notes, format!("Enemies: {} set to start at the earliest time, BCU picks a random one", counted(wide, "line")));
    }

    if floored > 0 {
        plain(&mut notes, format!("Enemies: {} tied to a band of base health, the game only has the upper edge", counted(floored, "line")));
    }

    if grouped > 0 {
        plain(&mut notes, format!("Enemies: {} in a spawn group, only BCU caps those", counted(grouped, "line")));
    }

    if stage.bg.is_some() && backdrop.is_none() {
        plain(&mut notes, "Background: the pack's own was not imported first, the stage keeps its background".to_owned());
    }

    if stage.castle.is_some() && castle.is_none() {
        plain(&mut notes, "Castle: the pack's own was not imported first, the stage keeps its castle".to_owned());
    }

    if stage.bg1.is_some() {
        plain(&mut notes, "Second background: only BCU swaps one in mid battle".to_owned());
    }

    if stage.trail {
        plain(&mut notes, "Timed score stage: BCU counts base damage its own way".to_owned());
    }

    Ok((body.into_bytes(), notes))
}

pub(super) fn tracks(table: &[u8], slot: u32, stage: &Stage, ledger: &Ledger) -> Option<(Vec<u8>, Vec<Note>)> {
    let text = std::str::from_utf8(table).ok()?;
    let mut lines: Vec<&str> = text.split_inclusive('\n').collect();
    let line = TABLE_HEADER + slot as usize;
    let mut row = Cells::read(lines.get(line).copied()?, TABLE_DELIMITER);
    let mut notes = Vec::new();

    let opening = stage.mus0.as_ref().map(|held| ledger.music(held));
    let boss = stage.mus1.as_ref().map(|held| ledger.music(held));

    match opening {
        Some(Some(id)) => set(&mut row, MapStageDataEntry::COLUMNS, "init_track", i64::from(id)),
        Some(None) => plain(&mut notes, "Music: the pack's own track was not imported first, the stage keeps its music".to_owned()),
        None => {}
    }

    match boss {
        Some(Some(id)) => {
            set(&mut row, MapStageDataEntry::COLUMNS, "boss_track", i64::from(id));
            set(&mut row, MapStageDataEntry::COLUMNS, "bgm_change_percent", i64::from(stage.mush));
        }
        Some(None) => plain(&mut notes, "Boss music: the pack's own track was not imported first, the stage keeps its music".to_owned()),
        None => {
            set(&mut row, MapStageDataEntry::COLUMNS, "boss_track", NO_TRACK);
            set(&mut row, MapStageDataEntry::COLUMNS, "bgm_change_percent", i64::from(stage.mush));
        }
    }

    let rebuilt = row.write(TABLE_DELIMITER);

    lines[line] = &rebuilt;

    Some((lines.concat().into_bytes(), notes))
}

#[cfg(test)]
mod tests {
    use codex::bcu::manifest::Manifest;

    use super::*;

    const PACK: &str = r#"{"desc": {"id": "abc"}, "mc": {"maps": {"data": [{"ind": 0, "val": {"list": {"data": [{"ind": 0, "val": {
        "len": 4200, "health": 90000, "max": 12, "minSpawn": 1, "maxSpawn": 30, "bossGuard": true, "non_con": true, "timeLimit": 0, "mush": 50,
        "bg": {"pack": "000000", "id": 39}, "castle": {"pack": "abc", "id": 0},
        "mus0": {"pack": "abc", "id": 3}, "mus1": null,
        "data": {"datas": [
            {"enemy": {"cls": "common.util.unit.Enemy", "pack": "000000", "id": 5}, "number": 3, "multiple": 200, "mult_atk": 150, "spawn_0": -61, "respawn_0": 60, "respawn_1": 120, "castle_0": 80, "layer_0": 1, "layer_1": 4, "boss": 1, "kill_count": 2},
            {"enemy": {"cls": "common.util.unit.EneRand", "pack": "abc", "id": 0}, "number": 1, "castle_0": 100},
            {"enemy": {"cls": "common.util.unit.Enemy", "pack": "abc", "id": 7}, "number": 0, "multiple": 0, "castle_0": 100, "spawn_0": 10, "spawn_1": 90},
            {"enemy": {"cls": "common.util.unit.Enemy", "pack": "abc", "id": 9}, "number": 1, "multiple": 100, "castle_0": 100},
            {"enemy": {"cls": "common.util.unit.Enemy", "pack": "abc", "id": 7}, "number": 1, "multiple": 300, "castle_0": 0}
        ]}
    }}]}}}]}}}"#;

    const GROUND: &str = "4,0,10,81,0,2,\t//head\r\n3000,60000,1,90,35,7,0,0,0,5,\r\n2,50,0,30,90,100,0,9,0,200,\r\n3,50,0,30,90,100,0,9,0,200,\r\n0,0,0,0,0,0,0,9,0,100,\r\nextra\r\n";

    fn stage() -> Stage {
        Manifest::parse(PACK).expect("json").maps.remove(0).stages.remove(0)
    }

    fn ledger() -> Ledger {
        let mut ledger = Ledger::default();

        ledger.enemies.insert(("abc".to_owned(), 7), 297);
        ledger.musics.insert(("abc".to_owned(), 3), 33);
        ledger
    }

    // The game lists a stage's enemies in the opposite order to BCU, puts the base first, and
    // only knows enemies that have a number in the game.
    #[test]
    fn a_stage_is_written_over_the_enemy_rows_and_nothing_else() {
        let (written, notes) = ground(GROUND.as_bytes(), &stage(), &ledger()).expect("written");

        assert_eq!(
            String::from_utf8_lossy(&written),
            "4,1,10,81,0,2,\t//head\r\n4200,90000,1,30,39,12,299,0,1,5,\r\n299,1,0,0,0,100,0,0,0,300,0,300,0,0,\r\n299,0,5,0,0,100,0,0,0,100,0,100,0,0,\r\n7,3,30,30,60,80,1,4,1,200,0,150,1,2,\r\n0,0,0,0,0,0,0,9,0,100,\r\nextra\r\n"
        );

        let said: Vec<(&str, bool)> = notes.iter().map(|note| (note.text.as_str(), note.grave)).collect();

        assert!(said.contains(&("Enemies: 1 line left out for drawing a random enemy, only BCU has those", false)), "{said:?}");
        assert!(said.contains(&("Enemies: 1 line left out for naming a pack enemy that was not imported first", true)), "{said:?}");
        assert!(said.contains(&("Enemies: the game counts spawn times in twos, 1 line rounded down", false)), "{said:?}");
        assert!(said.iter().any(|(text, _)| text.starts_with("Enemies: 1 line set to start at the earliest time")), "{said:?}");
        assert!(said.iter().any(|(text, _)| text.starts_with("Castle: the pack's own was not imported first")), "{said:?}");
    }

    const IDLE: &str = r#"{"star":-1,"sid":-1,"rich":0,"sniper":0,"rare":0,"num":0,"line":0,"min":0,"max":0,"group":null,"lvr":null,"stageLimit":{"maxMoney":0,"globalCooldown":0,"globalCost":-1,"maxUnitSpawn":-1,"cooldownMultiplier":[100,100],"costMultiplier":[100,100],"rarityDeployLimit":[-1,-1],"deployDuplicationTimes":[0,0],"deployDuplicationDelay":[0,0],"coolStart":false,"cannonMultiplier":100,"unitSpeedOverride":-1,"enemySpeedOverride":-1,"bannedCatCombo":[]}}"#;

    fn limit(edit: impl FnOnce(&mut Value)) -> Value {
        let mut held: Value = serde_json::from_str(IDLE).expect("json");

        edit(&mut held);
        held
    }

    // The game files a stage's deploy rules as rows keyed by map, crown and stage, so the pack's
    // rules replace the target stage's rows and leave every other stage's alone.
    #[test]
    fn deploy_rules_replace_the_target_stages_rows() {
        let table = "//map,crown,stage\n3006,0,1,61,0,0,0,0,0,\n3006,0,2,61,0,0,0,0,0,\n3006,-1,-1,0,10,0,0,0,0,\n7,0,1,3,0,0,0,0,0,\n";
        let rare = limit(|held| held["rare"] = Value::from(12));
        let costly = limit(|held| {
            held["star"] = Value::from(2);
            held["max"] = Value::from(1200);
            held["sid"] = Value::from(4);
        });
        let elsewhere = limit(|held| {
            held["num"] = Value::from(5);
            held["sid"] = Value::from(9);
        });

        let written = limits(table.as_bytes(), 3006, 1, &stage(), &[rare, costly, elsewhere, limit(|_| {})], 4).expect("written");

        assert_eq!(
            String::from_utf8_lossy(&written),
            "//map,crown,stage\n3006,0,2,61,0,0,0,0,0,\n3006,-1,-1,0,10,0,0,0,0,\n7,0,1,3,0,0,0,0,0,\n3006,-1,1,12,0,0,0,0,0,\n3006,2,1,0,0,0,0,1200,0,\n"
        );

        let cleared = limits(table.as_bytes(), 3006, 2, &stage(), &[], 0).expect("written");

        assert!(!String::from_utf8_lossy(&cleared).contains("3006,0,2,"), "a stage with no rules loses the ones it replaced");
        assert!(limits(table.as_bytes(), 3006, 5, &stage(), &[], 0).is_none(), "nothing to add and nothing to remove");
    }

    #[test]
    fn rules_only_bcu_has_are_said_once() {
        let capped = limit(|held| held["stageLimit"]["maxMoney"] = Value::from(18000));
        let rare = limit(|held| held["rare"] = Value::from(12));

        assert!(limit_notes(&stage(), &[limit(|_| {})], 0, true).is_empty());
        assert_eq!(limit_notes(&stage(), &[capped], 0, true).len(), 1);
        assert!(limit_notes(&stage(), std::slice::from_ref(&rare), 0, false)[0].text.contains("no number to file"));
        assert!(limit_notes(&stage(), &[rare], 0, true).is_empty());
    }

    // A map's stage names sit on one line, closed by a marker cell that is not a name.
    #[test]
    fn a_stage_name_lands_in_its_cell_of_the_maps_line() {
        let table = "A|B|\u{ff20}||\nC|D|E|\u{ff20}||\n";
        let written = titled(table.as_bytes(), "N001-02", 1, 2, "New|Name").expect("written");

        assert_eq!(String::from_utf8_lossy(&written), "A|B|\u{ff20}||\nC|D|New Name|\u{ff20}||\n");
        assert!(titled(table.as_bytes(), "N000-02", 0, 2, "x").is_none(), "the closing marker is never renamed");
        assert!(titled(table.as_bytes(), "N005-00", 5, 0, "x").is_none());
    }

    // A stage the app has just made is a two-cell header, a settings row and one placeholder enemy,
    // and it takes a pack's stage like any other.
    #[test]
    fn a_freshly_made_stage_takes_a_pack_stage() {
        let blank = crate::domains::stage::authoring::blank_battleground();
        let (written, _) = ground(&blank, &stage(), &ledger()).expect("written");
        let back = Battleground::parse(&written, None).expect("reads back");

        assert_eq!((back.width, back.base_hp, back.max_enemies, back.is_no_continues, back.is_base_indestructible), (4200, 90000, 12, true, true));
        assert_eq!(back.entries.iter().map(|entry| entry.enemy_id).collect::<Vec<u32>>(), [297, 297, 5]);
        assert_eq!(back.anim_base_id, 299);

        let table = crate::domains::stage::authoring::blank_map_data(3, 0);
        let (tracked, _) = tracks(&table, 0, &stage(), &ledger()).expect("written");

        assert!(String::from_utf8_lossy(&tracked).ends_with("30,500,33,50,-1,0,0,1,-1\n"));

        let named = titled(b"Map 060|Stage 01|Stage 02\n", "N000-01", 0, 1, "Day 2").expect("written");

        assert_eq!(String::from_utf8_lossy(&named), "Map 060|Day 2|Stage 02\n");
    }

    // The music lives in the map's own table, one row per stage under two header rows.
    #[test]
    fn the_tracks_land_on_the_stages_row_of_the_map_table() {
        let table = "4,-1,-1\n1,\n50,950,33,0,3,1,0,1,-1,\t//one\n55,1045,3,0,3,1,4,1,-1,\n";
        let (written, notes) = tracks(table.as_bytes(), 1, &stage(), &ledger()).expect("written");

        assert_eq!(String::from_utf8_lossy(&written), "4,-1,-1\n1,\n50,950,33,0,3,1,0,1,-1,\t//one\n55,1045,33,50,-1,1,4,1,-1,\n");
        assert!(notes.is_empty());
        assert!(tracks(table.as_bytes(), 9, &stage(), &ledger()).is_none());
    }
}
