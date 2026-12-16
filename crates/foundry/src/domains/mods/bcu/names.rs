use super::cells::Cells;

const BREAK: &str = "<br>";
const DELIMITER: char = '|';

const LANGUAGES: [(&str, &str); 9] = [
    ("en", "en"),
    ("zh", "tw"),
    ("kr", "ko"),
    ("jp", "ja"),
    ("de", "de"),
    ("fr", "fr"),
    ("es", "es"),
    ("it", "it"),
    ("th", "th"),
];

pub(super) fn language(key: &str) -> Option<&'static str> {
    let lowered = key.to_ascii_lowercase();

    LANGUAGES.iter().find(|(held, _)| *held == lowered).map(|(_, code)| *code)
}

pub(super) fn localized(base: &str, code: &str) -> String {
    match base.rsplit_once('.') {
        Some((stem, extension)) => format!("{stem}_{code}.{extension}"),
        None => format!("{base}_{code}"),
    }
}

pub(super) fn relocalized(file: &str, code: &str) -> String {
    let (stem, extension) = file.rsplit_once('.').map_or((file, None), |(stem, extension)| (stem, Some(extension)));
    let bare = LANGUAGES.iter().find_map(|(_, held)| stem.strip_suffix(held).and_then(|rest| rest.strip_suffix('_'))).unwrap_or(stem);

    match extension {
        Some(extension) => format!("{bare}_{code}.{extension}"),
        None => format!("{bare}_{code}"),
    }
}

fn plain(text: &str) -> String {
    text.chars().filter(|held| !matches!(held, '\r' | '\n' | '\t')).map(|held| if held == DELIMITER { ' ' } else { held }).collect::<String>().trim().to_owned()
}

fn lines(description: &str) -> Vec<String> {
    let mut told: Vec<String> = description.split(BREAK).map(plain).collect();

    while told.last().is_some_and(String::is_empty) {
        told.pop();
    }

    told
}

fn replaced(table: &[u8], line: usize, rebuild: impl FnOnce(&str) -> String) -> Option<Vec<u8>> {
    let text = std::str::from_utf8(table).ok()?;
    let mut rows: Vec<&str> = text.split_inclusive('\n').collect();
    let rebuilt = rebuild(rows.get(line).copied()?);

    rows[line] = &rebuilt;

    Some(rows.concat().into_bytes())
}

pub(super) fn title(table: &[u8], id: u32, name: &str) -> Option<Vec<u8>> {
    replaced(table, id as usize, |held| {
        let ending = &held[held.trim_end_matches(['\r', '\n']).len()..];

        format!("{}{ending}", plain(name))
    })
}

pub(super) fn entry(table: &[u8], line: usize, name: Option<&str>, description: Option<&str>) -> Option<Vec<u8>> {
    replaced(table, line, |held| {
        let mut row = Cells::read(held, DELIMITER);

        if let Some(name) = name {
            row.put(0, plain(name));
        }

        if let Some(description) = description {
            let told = lines(description);
            let reach = row.cells.len().max(told.len() + 1);

            for at in 1..reach {
                row.put(at, told.get(at - 1).cloned().unwrap_or_default());
            }
        }

        row.write(DELIMITER)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pack_language_becomes_the_games_file_code() {
        assert_eq!(language("en"), Some("en"));
        assert_eq!(language("JP"), Some("ja"));
        assert_eq!(language("zh"), Some("tw"));
        assert_eq!(language("ru"), None);
        assert_eq!(localized("Enemyname.tsv", "ja"), "Enemyname_ja.tsv");
        assert_eq!(localized("Unit_Explanation1.csv", "en"), "Unit_Explanation1_en.csv");
        assert_eq!(relocalized("StageName_RN_ja.csv", "en"), "StageName_RN_en.csv");
        assert_eq!(relocalized("StageName_RN.csv", "en"), "StageName_RN_en.csv");
    }

    // An enemy's name is a whole line; a cat's is the first cell of its form's row, with the
    // description in the cells after it. The picture book keeps its own first cell.
    #[test]
    fn names_and_descriptions_land_on_their_own_line() {
        let named = title(b"Doge\r\nSnache\r\nThose Guys\r\n", 1, " Dog|gy\t").expect("written");

        assert_eq!(String::from_utf8_lossy(&named), "Doge\r\nDog gy\r\nThose Guys\r\n");
        assert!(title(b"Doge\n", 4, "x").is_none());

        let form = entry(b"Cat|Basic.|||\nMacho Cat|Charm.|Otherwise.||\n", 1, Some("Dog"), Some("Barks.<br>Loud<br>")).expect("written");

        assert_eq!(String::from_utf8_lossy(&form), "Cat|Basic.|||\nDog|Barks.|Loud||\n");

        let book = entry(b"%s|one|two|three|four\n", 0, None, Some("only")).expect("written");

        assert_eq!(String::from_utf8_lossy(&book), "%s|only|||\n");

        let blank = entry(b"Macho Cat|Charm.|Otherwise.||\n", 0, None, Some("<br><br><br>")).expect("written");

        assert_eq!(String::from_utf8_lossy(&blank), "Macho Cat||||\n", "a blank description clears the lines and adds none");
    }
}
