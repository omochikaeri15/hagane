use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::PathBuf;
use std::sync::{Arc, PoisonError, RwLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};
use tracing::{error, info, warn};

const FILE: &str = "wiki.json";
const PARTIAL: &str = "json.partial";
const CATS: &str = "https://battlecats.miraheze.org/w/api.php?action=bucket&format=json&query=bucket('cat').select('id','name_index').limit(5000).run()";
const ENEMIES: &str =
    "https://battlecats.miraheze.org/w/index.php?title=Module:Enemies.csv&action=raw";
const MUSIC: &str = "https://battlecats.miraheze.org/w/index.php?title=Music&action=raw";
const AGENT: &str = "Hagane Discord Bot";
const TIMEOUT: Duration = Duration::from_secs(60);
const FRESH: Duration = Duration::from_secs(24 * 60 * 60);
const FEWEST_CATS: usize = 500;
const FEWEST_ENEMIES: usize = 400;
const FEWEST_TRACKS: usize = 100;
const ENEMY_MARK: &str = "E-";
const TRACK_MARK: &str = "snd";
const HEADING: &str = "==";
const SUBHEADING: &str = "===";
const ROW: &str = "|-";
const TABLE_START: &str = "{|";
const TABLE_END: &str = "|}";
const LINK_START: &str = "[[";
const LINK_END: &str = "]]";
const FILE_LINK: &str = "File:";
const EMPHASIS: [&str; 2] = ["'''", "''"];
const QUOTES: [char; 3] = ['"', '\u{201C}', '\u{201D}'];
const VARIANTS: [&str; 2] = ["old", "new"];
const UNUSED: &str = "unused";

#[derive(Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Names {
    fetched: u64,
    cats: HashMap<u32, Vec<String>>,
    enemies: HashMap<u32, String>,
    tracks: HashMap<u32, Vec<String>>,
}

impl Names {
    pub(crate) fn cat(&self, id: u32, form: usize) -> Option<&str> {
        self.cats
            .get(&id)?
            .get(form)
            .map(String::as_str)
            .filter(|name| !name.is_empty())
    }

    pub(crate) fn enemy(&self, id: u32) -> Option<&str> {
        self.enemies.get(&id).map(String::as_str)
    }

    pub(crate) fn track(&self, id: u32) -> &[String] {
        self.tracks.get(&id).map_or(&[], Vec::as_slice)
    }

    pub(crate) fn tracks(&self) -> impl Iterator<Item = (u32, &[String])> {
        self.tracks
            .iter()
            .map(|(id, names)| (*id, names.as_slice()))
    }
}

#[derive(Deserialize)]
struct Bucket {
    bucket: Vec<Row>,
}

#[derive(Deserialize)]
struct Row {
    id: u32,
    #[serde(default)]
    name_index: Vec<String>,
}

fn numbered(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|glyph| glyph.is_ascii_digit() || glyph == '-')
}

fn cats_from(text: &str) -> Result<HashMap<u32, Vec<String>>, String> {
    let rows = serde_json::from_str::<Bucket>(text)
        .map_err(|err| format!("the cat table is not what it used to be: {err}"))?
        .bucket;

    if rows.len() < FEWEST_CATS {
        return Err(format!("the cat table only has {} cats", rows.len()));
    }

    Ok(rows
        .into_iter()
        .map(|row| {
            (
                row.id,
                row.name_index
                    .into_iter()
                    .map(|name| {
                        if numbered(name.trim()) {
                            String::new()
                        } else {
                            name.trim().to_owned()
                        }
                    })
                    .collect(),
            )
        })
        .collect())
}

fn enemies_from(text: &str) -> Result<HashMap<u32, String>, String> {
    let rows: Vec<(u32, &str)> = text
        .lines()
        .filter_map(|line| {
            line.split('\t')
                .collect::<Vec<_>>()
                .get(..2)
                .and_then(|held| Some((held[0].trim().parse::<u32>().ok()?, held[1].trim())))
        })
        .collect();

    if rows.len() < FEWEST_ENEMIES {
        return Err(format!("the enemy table only has {} enemies", rows.len()));
    }

    Ok(rows
        .into_iter()
        .filter(|(_, name)| {
            !name.is_empty() && !name.strip_prefix(ENEMY_MARK).is_some_and(numbered)
        })
        .map(|(id, name)| (id, name.to_owned()))
        .collect())
}

fn shown(text: &str) -> String {
    let mut plain = String::new();
    let mut rest = text;

    while let Some((before, linked)) = rest.split_once(LINK_START) {
        let (inner, after) = linked.split_once(LINK_END).unwrap_or((linked, ""));

        plain.push_str(before);

        if !inner.starts_with(FILE_LINK) {
            plain.push_str(inner.rsplit('|').next().unwrap_or(inner));
        }

        rest = after;
    }

    plain.push_str(rest);
    EMPHASIS
        .iter()
        .fold(plain, |held, mark| held.replace(mark, ""))
}

fn apart(text: &str, mark: char) -> Vec<&str> {
    let (mut links, mut rounds, mut quoted) = (0_usize, 0_usize, false);
    let mut pieces = Vec::new();
    let mut start = 0;
    let mut glyphs = text.char_indices().peekable();

    while let Some((at, glyph)) = glyphs.next() {
        let doubled = glyphs.peek().is_some_and(|(_, next)| *next == glyph);

        match glyph {
            '[' if doubled => links += 1,
            ']' if doubled => links = links.saturating_sub(1),
            '(' => rounds += 1,
            ')' => rounds = rounds.saturating_sub(1),
            '"' => quoted = !quoted,
            _ if glyph == mark && links == 0 && rounds == 0 && !quoted => {
                pieces.push(&text[start..at]);
                start = at + glyph.len_utf8();
            }
            _ => {}
        }
    }

    pieces.push(&text[start..]);
    pieces
}

fn spoken(name: &str) -> Option<String> {
    let bare: String = name.chars().filter(|glyph| !QUOTES.contains(glyph)).collect();
    let tidy = bare.split_whitespace().collect::<Vec<_>>().join(" ");

    tidy.chars().any(char::is_alphanumeric).then_some(tidy)
}

fn english(name: &str) -> bool {
    name.chars()
        .all(|glyph| glyph.is_ascii() || !glyph.is_alphabetic())
}

fn serial(name: &str) -> bool {
    name.split('#')
        .skip(1)
        .any(|rest| rest.starts_with(|glyph: char| glyph.is_ascii_digit()))
}

fn titled(names: Vec<(String, bool)>) -> Vec<String> {
    let shortest = |wanted: fn(&(String, bool)) -> bool| {
        names
            .iter()
            .enumerate()
            .filter(|(_, held)| wanted(held))
            .min_by_key(|(at, (name, _))| (serial(name), name.chars().count(), *at))
            .map(|(at, _)| at)
    };
    let lead = shortest(|(_, translated)| *translated)
        .or_else(|| shortest(|(name, _)| english(name)))
        .unwrap_or(0);
    let mut names: Vec<String> = names.into_iter().map(|(name, _)| name).collect();

    names[..=lead].rotate_right(1);
    names
}

fn names_in(piece: &str) -> Vec<(String, bool)> {
    let plain = shown(piece);
    let mut outside = String::new();
    let mut asides: Vec<String> = Vec::new();
    let mut depth = 0_usize;

    for glyph in plain.chars() {
        match (glyph, depth) {
            ('(', 0) => asides.push(String::new()),
            (')', 0) => {}
            (')', 1) => {}
            (_, 0) => outside.push(glyph),
            _ => asides.last_mut().into_iter().for_each(|aside| aside.push(glyph)),
        }

        depth = match glyph {
            '(' => depth + 1,
            ')' => depth.saturating_sub(1),
            _ => depth,
        };
    }

    let kept: Vec<String> = asides
        .iter()
        .filter(|aside| !VARIANTS.contains(&aside.trim().to_lowercase().as_str()))
        .flat_map(|aside| apart(aside, ','))
        .filter_map(spoken)
        .collect();
    let romanized = kept.iter().any(|name| !english(name));
    let head = spoken(&outside).map(|name| {
        let translated = !romanized && english(&name);

        (name, translated)
    });

    head.into_iter()
        .chain(kept.into_iter().map(|name| {
            let translated = english(&name);

            (name, translated)
        }))
        .collect()
}

fn tracks_from(text: &str) -> Result<HashMap<u32, Vec<String>>, String> {
    let mut headings = 0;
    let own = text.lines().take_while(|line| {
        headings += usize::from(line.starts_with(HEADING) && !line.starts_with(SUBHEADING));
        headings < 2
    });
    let mut rows: Vec<Vec<String>> = vec![Vec::new()];

    for line in own {
        let Some(row) = rows.last_mut() else { break };

        if line.starts_with(ROW) || line.starts_with(TABLE_END) {
            rows.push(Vec::new());
        } else if let Some(cell) = line.strip_prefix('|') {
            row.push(cell.to_owned());
        } else if !line.starts_with('!')
            && !line.starts_with(TABLE_START)
            && let Some(cell) = row.last_mut()
        {
            cell.push(' ');
            cell.push_str(line);
        }
    }

    let mut tracks: HashMap<u32, Vec<(String, bool)>> = HashMap::new();

    for row in &rows {
        let [id, named, ..] = row.as_slice() else {
            continue;
        };
        let Some(id) = id
            .trim()
            .to_lowercase()
            .strip_prefix(TRACK_MARK)
            .and_then(|digits| digits.parse::<u32>().ok())
        else {
            continue;
        };

        if shown(named).trim_start().to_lowercase().starts_with(UNUSED) {
            continue;
        }

        for (name, translated) in apart(named, '/').into_iter().flat_map(names_in) {
            let held = tracks.entry(id).or_default();

            match held
                .iter_mut()
                .find(|(known, _)| known.eq_ignore_ascii_case(&name))
            {
                Some((_, known)) => *known |= translated,
                None => held.push((name, translated)),
            }
        }
    }

    tracks.retain(|_, names| !names.is_empty());

    if tracks.len() < FEWEST_TRACKS {
        return Err(format!("the music table only has {} tracks", tracks.len()));
    }

    Ok(tracks
        .into_iter()
        .map(|(id, names)| (id, titled(names)))
        .collect())
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

fn page(client: &Client, link: &str) -> Result<String, String> {
    client
        .get(link)
        .send()
        .and_then(|reply| reply.error_for_status())
        .and_then(|reply| reply.text())
        .map_err(|err| err.to_string())
}

pub(crate) struct Wiki {
    path: PathBuf,
    held: RwLock<Arc<Names>>,
}

impl Wiki {
    pub(crate) fn open() -> Self {
        Self::at(PathBuf::from(FILE))
    }

    fn at(path: PathBuf) -> Self {
        let held = match fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|err| {
                error!(
                    "The saved wiki names could not be read, fetching them again: {}",
                    err
                );
                Names::default()
            }),
            Err(_) => Names::default(),
        };

        Self {
            path,
            held: RwLock::new(Arc::new(held)),
        }
    }

    pub(crate) fn names(&self) -> Arc<Names> {
        Arc::clone(&self.held.read().unwrap_or_else(PoisonError::into_inner))
    }

    pub(crate) fn wait(&self) -> Duration {
        FRESH.saturating_sub(Duration::from_secs(
            now().saturating_sub(self.names().fetched),
        ))
    }

    fn keep(&self, names: Names) -> io::Result<()> {
        let bytes = serde_json::to_vec(&names)?;

        *self.held.write().unwrap_or_else(PoisonError::into_inner) = Arc::new(names);
        let partial = self.path.with_extension(PARTIAL);

        fs::write(&partial, bytes)?;
        fs::rename(&partial, &self.path)
    }

    pub(crate) fn refresh(&self) -> bool {
        let client = match Client::builder().user_agent(AGENT).timeout(TIMEOUT).build() {
            Ok(client) => client,
            Err(err) => {
                error!(
                    "The wiki names could not be fetched, no http client: {}",
                    err
                );
                return false;
            }
        };
        let cats = page(&client, CATS)
            .and_then(|text| cats_from(&text))
            .inspect_err(|reason| {
                warn!(
                    "The wiki's cat names could not be fetched, keeping the ones held: {}",
                    reason
                )
            });
        let enemies = page(&client, ENEMIES)
            .and_then(|text| enemies_from(&text))
            .inspect_err(|reason| {
                warn!(
                    "The wiki's enemy names could not be fetched, keeping the ones held: {}",
                    reason
                )
            });
        let tracks = page(&client, MUSIC)
            .and_then(|text| tracks_from(&text))
            .inspect_err(|reason| {
                warn!(
                    "The wiki's track names could not be fetched, keeping the ones held: {}",
                    reason
                )
            });
        let held = self.names();
        let whole = cats.is_ok() && enemies.is_ok() && tracks.is_ok();
        let names = Names {
            fetched: if whole { now() } else { held.fetched },
            cats: cats.unwrap_or_else(|_| held.cats.clone()),
            enemies: enemies.unwrap_or_else(|_| held.enemies.clone()),
            tracks: tracks.unwrap_or_else(|_| held.tracks.clone()),
        };

        info!(
            cats = names.cats.len(),
            enemies = names.enemies.len(),
            tracks = names.tracks.len(),
            whole,
            "Wiki names refreshed"
        );

        if let Err(err) = self.keep(names) {
            error!(
                "The wiki names could not be saved, they will be fetched again after a restart: {}",
                err
            );
        }

        whole
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cats(extra: &str) -> String {
        let filler: Vec<String> = (1000..1000 + FEWEST_CATS)
            .map(|id| format!(r#"{{"id":{id},"name_index":["Filler {id}"]}}"#))
            .collect();

        format!(
            r#"{{"bucketQuery":"","bucket":[{extra},{}]}}"#,
            filler.join(",")
        )
    }

    // A form the wiki has not named yet is written as its ID there, and that is not a name to search by.
    #[test]
    fn cat_names_keep_their_form_and_drop_placeholders() {
        let held = cats_from(&cats(r#"{"id":54,"name_index":["Type 10","Cat-Riding Type 10"]},{"id":882,"name_index":["882-1","882-2"]},{"id":68,"name_index":["Reaper","Reaper 999"]}"#)).unwrap();
        let names = Names {
            cats: held,
            ..Names::default()
        };

        assert_eq!(
            (names.cat(54, 0), names.cat(54, 1), names.cat(54, 2)),
            (Some("Type 10"), Some("Cat-Riding Type 10"), None)
        );
        assert_eq!((names.cat(882, 0), names.cat(882, 1)), (None, None));
        assert_eq!(names.cat(68, 1), Some("Reaper 999"));
        assert_eq!(names.cat(7, 0), None);
    }

    #[test]
    fn enemy_names_drop_placeholders() {
        let filler: String = (1000..1000 + FEWEST_ENEMIES)
            .map(|id| format!("{id}\tFiller {id}\t\t1\t1\n"))
            .collect();
        let held = enemies_from(&format!("Image\tName\tLink\tHP\tAttack\n068\tMonkey King\t\t90\t8\n797\tE-797\t\t1\t1\n799\t14th Anniv. Doge Cake\t\t30\t1\n{filler}")).unwrap();
        let names = Names {
            enemies: held,
            ..Names::default()
        };

        assert_eq!(
            (names.enemy(68), names.enemy(797), names.enemy(799)),
            (Some("Monkey King"), None, Some("14th Anniv. Doge Cake"))
        );
    }

    fn music(rows: &str) -> String {
        let filler: String = (1000..1000 + FEWEST_TRACKS)
            .map(|id| format!("|-\n|snd{id}\n|Filler {id}\n|[[File:Snd{id}.ogg|300px]]\n|1.0\n"))
            .collect();

        format!(
            "Intro text.\n\n==[[The Battle Cats]]==\n===Music===\n{{| class=\"article-table\"\n!colspan=\"4\"|Music\n|-\n! scope=\"col\" |ID\n! scope=\"col\" |Name\n{rows}{filler}|}}\n\n==[[Games#Main|Ports]]==\n{{|\n|-\n|snd000\n|Some Other Game\n|}}\n"
        )
    }

    // Every way the wiki writes a track's name finds that one track: each side of a slash,
    // the Japanese in brackets and its translation. The shortest English one leads, since
    // that is the one shown when nobody has asked for the track by name yet.
    #[test]
    fn every_name_on_a_row_belongs_to_its_track() {
        let held = tracks_from(&music(concat!(
            "|-\n|snd049\n|\"Apollo Kessen\" (アポロ決戦, \"Apollo Showdown\")\n|[[File:Snd049.ogg|300px]]\n|4.0\n",
            "|-\n|snd000\n|\"[[Beginning of the Invasion]]\"/\"Shinryaku no Hajimari\" (侵略の始まり, \"Beginning of the Invasion\")\n|[[File:Snd000.ogg|300px]]\n|1.0\n",
            "|-\n|snd129\n|Hatsune Miku Collab Battle Theme #6/Fondant Step/Heavenz\n|[[File:Snd129.ogg|300px]]\n|9.4\n",
            "|-\n|snd142\n|[[Mount Aku (Aku Realm)/Invasion|Mount Aku Invasion]]\n|[[File:Snd142.ogg|300px]]\n|10.0\n",
            "|-\n|snd157\n|Zero Legends Theme #2 (\"The Great Tribal March\" remix)\n|[[File:Snd157.ogg|300px]]\n|13.0\n",
            "|-\n|snd034\n|\"Kamisama Kōrin\" (神様降臨, \"God's Descent\") (old)\n|[[File:CarminaBurana.ogg|300px]]\n|1.0\n",
            "|-\n|snd034\n|\"Kamisama Kōrin\" (神様降臨, \"God's Descent\") (new)\n|[[File:Snd034 2.ogg|300px]]\n|10.7\n",
            "|-\n|snd026\n|[[Wave Attack]]/[[Cat Cannon|Cat Cannon Firing]]\n|[[File:Snd026.ogg|300px]]\n|1.0\n",
            "|-\n|snd156\n|Evangelion Collab Battle Theme #6\n|[[File:Snd156.ogg|300px]]\n|13.0\n",
            "|-\n|snd033\n|\"Naniwa no Koibito\" (なにわの恋人)\n|[[File:Snd033.ogg|300px]]\n|1.0\n",
            "|-\n|snd195\n|?\n|[[File:Snd195.ogg|300px]]\n|15.6\n",
            "|-\n|snd012\n|Unused (used in [[The Battle Cats POP!]] when backing out of a menu)\n|[[File:Snd012.ogg|300px]]\n|1.0\n",
            "|-\n|snd016\n|Originally unused, now used when donating to the [[Cat Shrine]]\n|[[File:Snd016.ogg|300px]]\n|1.0\n",
        )))
        .unwrap();
        let names = Names {
            tracks: held,
            ..Names::default()
        };
        let named = |id: u32| names.tracks.get(&id).cloned().unwrap_or_default();

        assert_eq!(named(49), ["Apollo Showdown", "Apollo Kessen", "アポロ決戦"]);
        assert_eq!(
            named(0),
            ["Beginning of the Invasion", "Shinryaku no Hajimari", "侵略の始まり"],
            "the other game's table further down the page is not ours"
        );
        assert_eq!(
            named(129),
            ["Heavenz", "Hatsune Miku Collab Battle Theme #6", "Fondant Step"]
        );
        assert_eq!(named(142), ["Mount Aku Invasion"]);
        assert_eq!(
            named(157),
            ["The Great Tribal March remix", "Zero Legends Theme #2"],
            "a numbered name only leads when there is no other"
        );
        assert_eq!(named(156), ["Evangelion Collab Battle Theme #6"]);
        assert_eq!(named(34), ["God's Descent", "Kamisama Kōrin", "神様降臨"]);
        assert_eq!(named(33), ["Naniwa no Koibito", "なにわの恋人"], "with no translation the romanized name leads");
        assert_eq!(named(26), ["Wave Attack", "Cat Cannon Firing"]);
        assert_eq!(named(16), ["Originally unused, now used when donating to the Cat Shrine"]);
        assert!(
            names.track(195).is_empty() && names.track(12).is_empty(),
            "a question mark or an unused sound is no name, so those keep their ID"
        );
    }

    // What was fetched is there again after a restart, so the wiki is not asked on every boot.
    #[test]
    fn names_survive_a_restart() {
        let path = std::env::temp_dir().join(format!("hagane-wiki-{}.json", std::process::id()));
        let wiki = Wiki::at(path.clone());

        assert_eq!(
            wiki.wait(),
            Duration::ZERO,
            "nothing held yet, so it is due at once"
        );

        wiki.keep(Names {
            fetched: now(),
            enemies: HashMap::from([(68, "Monkey King".to_owned())]),
            ..Names::default()
        })
        .unwrap();

        let reopened = Wiki::at(path.clone());

        assert_eq!(reopened.names().enemy(68), Some("Monkey King"));
        assert!(reopened.wait() > FRESH - Duration::from_secs(60));

        fs::remove_file(path).unwrap();
    }

    // A page that stopped being the table must not wipe the names already held.
    #[test]
    fn a_changed_page_is_refused() {
        assert!(cats_from(r#"{"error":{"code":"badvalue"}}"#).is_err());
        assert!(cats_from(r#"{"bucket":[{"id":1,"name_index":["Tank Cat"]}]}"#).is_err());
        assert!(enemies_from("no update this page bad evil").is_err());
        assert!(tracks_from("==Music==\n{|\n|-\n|snd000\n|Only One\n|}").is_err());
    }
}
