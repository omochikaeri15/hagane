use codex::bcu::manifest::Talents;

use super::{plain, Note};

const DELIMITER: char = ',';
const HEADER_LINES: usize = 1;

const GROUPS: usize = 11;
const WIDTH: usize = 14;
const PARAMS: usize = 4;
const EMPTY: [i32; WIDTH] = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, -1, 0];

const ABILITY: usize = 0;
const LEVELS: usize = 1;
const VALUES: usize = 2;
const TEXT: usize = 10;
const COST: usize = 11;
const NAME: usize = 12;
const LIMIT: usize = 13;

const LAST_TALENT: i32 = 72;
const WHOLE: i32 = 100;
const QUARTER: i32 = 4;
const SURGE_STEP: i32 = 20;

const WEAKEN: i32 = 1;
const WARP: i32 = 9;
const STRENGTHEN: i32 = 10;
const SURGE: i32 = 56;
const BEHEMOTH: i32 = 64;
const MINI_SURGE: i32 = 65;
const EXPLOSION: i32 = 67;

const TRAIT_BITS: [(i32, i32); 12] = [(0, 1), (1, 2), (2, 4), (3, 8), (4, 16), (5, 32), (6, 64), (7, 2048), (8, 128), (9, 256), (10, 512), (11, 1024)];
const IMMUNITIES: [(i32, i32); 9] = [(18, 44), (19, 45), (20, 46), (21, 47), (22, 48), (24, 49), (30, 29), (52, 53), (54, 55)];
const FLAGS: [i32; 33] = [4, 5, 6, 7, 12, 14, 16, 23, 29, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 53, 55, 57, 59, 63, 66, 68];
const DIRECT: [i32; 10] = [25, 26, 27, 28, 31, 32, 61, 70, 71, 72];
const MULTIPLIERS: [i32; 4] = [31, 32, 70, 71];

pub(super) struct Base {
    pub(super) weakens: bool,
    pub(super) strengthens: bool,
    pub(super) surge_time: i32,
    pub(super) mini_surge_time: i32,
    pub(super) behemoth: (i32, i32),
}

fn read(id: i32) -> usize {
    match id {
        WEAKEN | EXPLOSION => 3,
        WARP | SURGE | MINI_SURGE => 4,
        2 | 3 | STRENGTHEN | 17 | 50 | 51 | 60 | 62 | BEHEMOTH => 2,
        _ if FLAGS.contains(&id) || id == 69 => 0,
        _ => 1,
    }
}

fn label(id: i32) -> String {
    match id {
        WEAKEN => "Weaken".to_owned(),
        WARP => "Warp".to_owned(),
        STRENGTHEN => "Strengthen".to_owned(),
        SURGE => "Surge".to_owned(),
        BEHEMOTH => "Behemoth Slayer".to_owned(),
        MINI_SURGE => "Mini-Surge".to_owned(),
        EXPLOSION => "Explosion".to_owned(),
        _ => format!("Talent {id}"),
    }
}

fn cell(row: &[i32], at: usize) -> i32 {
    row.get(at).copied().unwrap_or(0)
}

fn lerp(low: i32, high: i32, levels: i32, level: i32) -> i32 {
    let span = i64::from(high) - i64::from(low);
    let step = (span * i64::from(level - 1)) / i64::from(levels - 1);

    (i64::from(low) + step) as i32
}

fn shown(row: &[i32], level: i32) -> [i32; PARAMS] {
    let id = cell(row, ABILITY);
    let levels = cell(row, LEVELS);

    std::array::from_fn(|param| {
        let (low, high) = (cell(row, VALUES + param * 2), cell(row, VALUES + param * 2 + 1));

        match levels {
            _ if levels > 1 => lerp(low, high, levels, level),
            1 if MULTIPLIERS.contains(&id) => 0,
            _ => high,
        }
    })
}

fn wanted(id: i32, shown: [i32; PARAMS], base: &Base) -> [i32; PARAMS] {
    let up = shown.map(|value| value.max(0));
    let [first, second, third, fourth] = shown;
    let (near, far) = (second.min(third), second.max(third));

    match id {
        WEAKEN => [up[0], up[1], if base.weakens { -up[2] } else { WHOLE - up[2] }, 0],
        STRENGTHEN => [if base.strengthens { -up[0] } else { WHOLE - up[0] }, up[1], 0, 0],
        WARP => [up[0], up[1], up[2] * QUARTER, up[3] * QUARTER],
        SURGE | MINI_SURGE => {
            let time = if id == SURGE { base.surge_time } else { base.mini_surge_time };

            [first, (time + fourth) / SURGE_STEP - time / SURGE_STEP, near * QUARTER, (far - near) * QUARTER]
        }
        EXPLOSION => [first, near * QUARTER, (far - near) * QUARTER, 0],
        BEHEMOTH => [first - base.behemoth.0, second - base.behemoth.1, 0, 0],
        _ if DIRECT.contains(&id) => [first, 0, 0, 0],
        _ => up,
    }
}

fn immune(id: i32, row: &[i32]) -> Option<i32> {
    let (_, shield) = IMMUNITIES.iter().find(|(resist, _)| *resist == id)?;
    let levels = cell(row, LEVELS).max(1);

    (1..=levels).all(|level| shown(row, level)[0] >= WHOLE).then_some(*shield)
}

fn group(row: &[i32], base: &Base, notes: &mut Vec<Note>) -> Option<[i32; WIDTH]> {
    let id = cell(row, ABILITY);

    if !(1..=LAST_TALENT).contains(&id) {
        return None;
    }

    let mut written = EMPTY;

    written[TEXT] = cell(row, TEXT);
    written[COST] = cell(row, COST);
    written[NAME] = cell(row, NAME);
    written[LIMIT] = cell(row, LIMIT).clamp(0, 1);

    if let Some(shield) = immune(id, row) {
        written[ABILITY] = shield;
        written[LEVELS] = 1;

        return Some(written);
    }

    let levels = cell(row, LEVELS).max(1);
    let count = read(id);
    let first = wanted(id, shown(row, 1), base);
    let last = wanted(id, shown(row, levels), base);

    written[ABILITY] = id;
    written[LEVELS] = levels;

    for param in 0..count {
        written[VALUES + param * 2] = first[param];
        written[VALUES + param * 2 + 1] = if levels > 1 { last[param] } else { first[param] };
    }

    let drift = (2..levels)
        .flat_map(|level| {
            let target = wanted(id, shown(row, level), base);

            (0..count).map(move |param| (i64::from(lerp(first[param], last[param], levels, level)) - i64::from(target[param])).abs())
        })
        .max()
        .unwrap_or(0);

    if drift > 0 {
        plain(notes, format!("Talents: {} lands up to {drift} off BCU on the levels between its first and last", label(id)));
    }

    Some(written)
}

pub(super) fn row(unit: u32, talents: &Talents, base: &Base) -> (Vec<i32>, Vec<Note>) {
    let mut notes = Vec::new();
    let groups: Vec<(i32, [i32; WIDTH])> = talents.info.iter().filter_map(|row| group(row, base, &mut notes).map(|written| (cell(row, NAME), written))).collect();

    if groups.len() > GROUPS {
        plain(&mut notes, format!("Talents: the game holds {GROUPS}, {} left out", groups.len() - GROUPS));
    }

    let kept = &groups[..groups.len().min(GROUPS)];
    let mask = talents.traits.iter().filter(|held| held.vanilla()).filter_map(|held| TRAIT_BITS.iter().find(|(id, _)| *id == held.id)).fold(0, |mask, (_, bit)| mask | bit);

    if mask != 0 {
        let switches = |id: i32| (1..=9).contains(&id) || id == 51 || id == 60;
        let agreed = kept.iter().all(|(name, written)| (*name > 0) == switches(written[ABILITY]));

        if !agreed {
            plain(&mut notes, "Talents: the game turns their target traits on with other talents than BCU does".to_owned());
        }
    }

    let mut cells = vec![unit as i32, mask];

    for at in 0..GROUPS {
        cells.extend(kept.get(at).map_or(EMPTY, |(_, written)| *written));
    }

    (cells, notes)
}

fn lead(line: &str) -> Option<u32> {
    line.split(DELIMITER).next()?.trim().parse().ok()
}

pub(super) fn written(table: &[u8], unit: u32, cells: Option<&[i32]>) -> Option<Vec<u8>> {
    let text = std::str::from_utf8(table).ok()?;
    let mut lines: Vec<String> = text.split_inclusive('\n').map(str::to_owned).collect();
    let ending = lines.first().map_or("\n", |line| &line[line.trim_end_matches(['\r', '\n']).len()..]).to_owned();
    let ending = if ending.is_empty() { "\n".to_owned() } else { ending };
    let found = lines.iter().enumerate().skip(HEADER_LINES).find(|(_, line)| lead(line) == Some(unit)).map(|(at, _)| at);
    let body = cells.map(|cells| cells.iter().map(i32::to_string).collect::<Vec<String>>().join(&DELIMITER.to_string()));

    match (found, body) {
        (Some(at), Some(body)) => {
            let held = &lines[at];
            let kept = held[held.trim_end_matches(['\r', '\n']).len()..].to_owned();

            lines[at] = format!("{body}{kept}");
        }
        (Some(at), None) => {
            lines.remove(at);
        }
        (None, Some(body)) => {
            if let Some(last) = lines.last_mut().filter(|last| !last.ends_with('\n')) {
                last.push_str(&ending);
            }

            let at = lines.iter().enumerate().skip(HEADER_LINES).find(|(_, line)| lead(line).is_some_and(|id| id > unit)).map_or(lines.len(), |(at, _)| at);

            lines.insert(at, format!("{body}{ending}"));
        }
        (None, None) => return None,
    }

    Some(lines.concat().into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use codex::bcu::manifest::Identifier;

    fn bare() -> Base {
        Base { weakens: false, strengthens: false, surge_time: 0, mini_surge_time: 0, behemoth: (0, 0) }
    }

    fn pick(cells: &[i32], slot: usize) -> &[i32] {
        &cells[2 + slot * WIDTH..2 + (slot + 1) * WIDTH]
    }

    fn talents(info: Vec<Vec<i32>>) -> Talents {
        Talents { info, ..Talents::default() }
    }

    // A talent the game reads the way BCU does is copied as it is.
    #[test]
    fn a_plain_talent_is_copied() {
        let (cells, notes) = row(11, &talents(vec![vec![8, 10, 3, 30, 0, 0, 0, 0, 0, 0, 73, 13, 304, 0]]), &bare());

        assert_eq!(cells.len(), 2 + GROUPS * WIDTH);
        assert_eq!(&cells[..2], [11, 0]);
        assert_eq!(pick(&cells, 0), [8, 10, 3, 30, 0, 0, 0, 0, 0, 0, 73, 13, 304, 0]);
        assert_eq!(pick(&cells, 1), EMPTY);
        assert!(notes.is_empty());
    }

    // On a custom unit BCU adds a weaken talent's percentage to the unit's own, while the game
    // takes it off 100 when the unit has no weaken, and off the unit's own when it has one.
    #[test]
    fn weaken_and_strengthen_count_from_where_the_game_starts() {
        let info = vec![vec![1, 10, 5, 50, 20, 60, 10, 30, 0, 0, 1, 2, -1, 0], vec![10, 10, 10, 50, 50, 100, 0, 0, 0, 0, 3, 4, -1, 0]];
        let (cells, _) = row(3, &talents(info.clone()), &bare());

        assert_eq!(&pick(&cells, 0)[..8], [1, 10, 5, 50, 20, 60, 90, 70]);
        assert_eq!(&pick(&cells, 1)[..6], [10, 10, 90, 50, 50, 100]);

        let held = Base { weakens: true, strengthens: true, ..bare() };
        let (cells, _) = row(3, &talents(info), &held);

        assert_eq!(&pick(&cells, 0)[6..8], [-10, -30]);
        assert_eq!(&pick(&cells, 1)[2..4], [-10, -50]);
    }

    // BCU keeps a custom surge as two distances and a time, the game as a start, a width and a
    // level, four times finer and twenty frames a level.
    #[test]
    fn a_surge_is_laid_out_the_games_way() {
        let (cells, notes) = row(5, &talents(vec![vec![56, 1, 10, 10, 100, 100, 300, 300, 40, 40, 68, 4, -1, 1]]), &bare());

        assert_eq!(pick(&cells, 0), [56, 1, 10, 10, 2, 2, 400, 400, 800, 800, 68, 4, -1, 1]);
        assert!(notes.is_empty());

        let (cells, notes) = row(5, &talents(vec![vec![67, 3, 10, 20, 100, 102, 300, 300, 0, 0, 0, 0, -1, 0]]), &bare());

        assert_eq!(&pick(&cells, 0)[..8], [67, 3, 10, 20, 400, 408, 800, 792]);
        assert!(notes.is_empty());

        let (_, notes) = row(5, &talents(vec![vec![67, 5, 0, 0, 100, 103, 300, 300, 0, 0, 0, 0, -1, 0]]), &bare());

        assert!(notes[0].text.contains("Explosion"), "{notes:?}");
    }

    #[test]
    fn a_full_resist_becomes_the_games_immunity_and_strays_are_dropped() {
        let info = vec![vec![19, 1, 100, 100, 0, 0, 0, 0, 0, 0, 1, 1, -1, 0], vec![0, 1, 5, 5, 0, 0, 0, 0, 0, 0, 0, 0, -1, 0], vec![73, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, -1, 0]];
        let (cells, notes) = row(7, &talents(info), &bare());

        assert_eq!(&pick(&cells, 0)[..4], [45, 1, 0, 0]);
        assert_eq!(pick(&cells, 1), EMPTY);
        assert!(notes.is_empty());
    }

    // Only the game's own traits become the talent's targets, and the game turns them on with
    // its status talents, where BCU waits for a marked one.
    #[test]
    fn targets_come_from_the_games_traits() {
        let marked = Talents {
            traits: vec![Identifier { pack: "000000".to_owned(), id: 6, ..Identifier::default() }, Identifier { pack: "abc".to_owned(), id: 0, ..Identifier::default() }],
            info: vec![vec![8, 10, 3, 30, 0, 0, 0, 0, 0, 0, 73, 13, 304, 0]],
            ..Talents::default()
        };
        let (cells, notes) = row(11, &marked, &bare());

        assert_eq!(cells[1], 64);
        assert!(notes.is_empty());

        let unmarked = Talents { info: vec![vec![8, 10, 3, 30, 0, 0, 0, 0, 0, 0, 73, 13, -1, 0]], ..marked };

        assert!(row(11, &unmarked, &bare()).1[0].text.contains("target traits"));
    }

    #[test]
    fn a_row_is_replaced_added_in_order_or_removed() {
        let table = "ID,typeID\r\n9,0,1\r\n11,64,8\r\n";

        assert_eq!(String::from_utf8_lossy(&written(table.as_bytes(), 11, Some(&[11, 0, 2])).expect("w")), "ID,typeID\r\n9,0,1\r\n11,0,2\r\n");
        assert_eq!(String::from_utf8_lossy(&written(table.as_bytes(), 10, Some(&[10, 0, 3])).expect("w")), "ID,typeID\r\n9,0,1\r\n10,0,3\r\n11,64,8\r\n");
        assert_eq!(String::from_utf8_lossy(&written(table.as_bytes(), 12, Some(&[12, 0, 4])).expect("w")), "ID,typeID\r\n9,0,1\r\n11,64,8\r\n12,0,4\r\n");
        assert_eq!(String::from_utf8_lossy(&written(table.as_bytes(), 9, None).expect("w")), "ID,typeID\r\n11,64,8\r\n");
        assert!(written(table.as_bytes(), 10, None).is_none());
        assert_eq!(String::from_utf8_lossy(&written(b"ID\n9,0", 12, Some(&[12])).expect("w")), "ID\n9,0\n12\n");
    }
}
