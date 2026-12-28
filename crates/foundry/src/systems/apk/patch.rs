use std::collections::{BTreeMap, BTreeSet};

use base64::{engine::general_purpose::STANDARD as BASE64_STANDARD, Engine as _};
use codex::library::Library;

use crate::common::game::region::Region;

const OWNER: &str = "Habaki";
const KIND: u32 = 1;
const FORMAT: u32 = 1;
const DOWNLOADS: &str = "downloads";
const LANGUAGES: [&str; 9] = ["en", "ja", "tw", "ko", "fr", "it", "de", "es", "th"];
const EDITABLE: &str = "editable";
const CULL: &str = "cull";
const MINIMUM: &str = "minimum";
const TABLES: [(&str, u8); 2] = [("tsv", b'\t'), ("csv", b',')];
const UNSAFE: [char; 3] = ['/', '\\', ','];
const ESCAPE: char = '%';
const ESCAPED: usize = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Change {
    Add,
    Remove,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Build {
    pub(super) id: String,
    pub(super) region: Region,
    pub(super) version: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Edit {
    pub(crate) file: String,
    pub(crate) key: Vec<u8>,
    pub(crate) column: usize,
    pub(crate) value: Vec<u8>,
    pub(crate) separator: u8,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Lines {
    pub(crate) permissions: BTreeSet<(Change, String)>,
    pub(crate) downloads: Vec<&'static str>,
    pub(crate) files: BTreeMap<String, Vec<u8>>,
    pub(crate) edits: Vec<Edit>,
    pub(crate) assets: BTreeSet<String>,
    pub(crate) editable: bool,
    pub(crate) cull: bool,
    pub(crate) strings: BTreeMap<String, String>,
    pub(crate) meta: BTreeMap<String, String>,
    pub(crate) floor: Option<u32>,
    pub(crate) trim: bool,
}

impl Lines {
    pub(super) fn differs(&self, other: &Self) -> Option<&'static str> {
        if self.permissions != other.permissions {
            Some("permissions to change")
        } else if self.downloads != other.downloads {
            Some("bundle downloads line")
        } else if self.files != other.files {
            Some("files to place")
        } else if self.edits != other.edits {
            Some("edits")
        } else if self.assets != other.assets {
            Some("assets to copy")
        } else if self.editable != other.editable {
            Some("packs editable line")
        } else if self.cull != other.cull {
            Some("packs cull line")
        } else if self.strings != other.strings {
            Some("strings to set")
        } else if self.meta != other.meta {
            Some("meta-data to set")
        } else if self.floor != other.floor {
            Some("sdk minimum line")
        } else if self.trim != other.trim {
            Some("libraries cull line")
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Manifest {
    pub(super) name: Option<String>,
    pub(super) required: bool,
    pub(super) builds: Vec<Build>,
    pub(super) lines: Lines,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Support<'a> {
    Exact(&'a Build),
    Region(BTreeSet<Region>),
    Version(BTreeSet<&'a str>),
    Build,
}

impl Manifest {
    pub(super) fn read(library: &Library) -> Result<Self, String> {
        let note = library.note(OWNER, KIND).ok_or_else(|| "has no list of supported game builds".to_string())?;

        Self::parse(&note.descriptor)
    }

    pub(super) fn parse(descriptor: &[u8]) -> Result<Self, String> {
        let text = std::str::from_utf8(descriptor).map_err(|_| "has an unreadable list of supported game builds".to_string())?;
        let mut rows = text.trim_end_matches('\0').lines();

        let format = rows
            .next()
            .and_then(|line| line.strip_prefix("format "))
            .and_then(|number| number.trim().parse::<u32>().ok())
            .ok_or_else(|| "has a list of supported game builds with no format".to_string())?;

        if format > FORMAT {
            return Err(format!("uses patch format {format}, which needs a newer Hagane"));
        }

        if format < FORMAT {
            return Err(format!("uses an unknown patch format {format}"));
        }

        let mut name = None;
        let mut required = None;
        let mut builds = Vec::new();
        let mut lines = Lines::default();
        let mut bundled = BTreeSet::new();

        for row in rows {
            let Some((key, value)) = row.split_once(' ') else { continue; };

            match key {
                "name" => name = Some(value.trim().to_string()),
                "required" => {
                    let flag = match value.trim() {
                        "true" => true,
                        "false" => false,
                        other => return Err(format!("says required is '{other}', not true or false")),
                    };

                    if required.replace(flag).is_some() {
                        return Err("says whether it is required twice".to_string());
                    }
                }
                "build" => builds.push(Self::build(value)?),
                "permission" => {
                    lines.permissions.insert(Self::permission(value)?);
                }
                "bundle" => {
                    let mut words = value.split_whitespace();
                    let what = words.next().unwrap_or_default();

                    if what != DOWNLOADS {
                        return Err(format!("asks to bundle '{what}', which Hagane cannot do"));
                    }

                    let named: Vec<&str> = words.collect();

                    if named.is_empty() {
                        return Err("asks to bundle downloads without naming a language".to_string());
                    }

                    for code in named {
                        let index = LANGUAGES
                            .iter()
                            .position(|language| *language == code)
                            .ok_or_else(|| format!("asks to bundle downloads for '{code}', which is not one of the game's languages"))?;

                        bundled.insert(index);
                    }
                }
                "file" => {
                    let (name, content) = Self::file(value)?;

                    if lines.files.get(&name).is_some_and(|held| *held != content) {
                        return Err(format!("places two different files called {name}"));
                    }

                    lines.files.insert(name, content);
                }
                "edit" => lines.edits.push(Self::edit(value)?),
                "asset" => {
                    lines.assets.insert(Self::asset(value)?);
                }
                "packs" => match value.trim() {
                    EDITABLE => lines.editable = true,
                    CULL => lines.cull = true,
                    _ => {}
                },
                "string" => {
                    let (name, text) = Self::string(value)?;

                    if lines.strings.get(&name).is_some_and(|held| *held != text) {
                        return Err(format!("sets the string {name} twice to different text"));
                    }

                    lines.strings.insert(name, text);
                }
                "meta" => {
                    let (name, value) = Self::meta(value)?;

                    if lines.meta.get(&name).is_some_and(|held| *held != value) {
                        return Err(format!("sets the meta-data {name} twice to different values"));
                    }

                    lines.meta.insert(name, value);
                }
                "libraries" => {
                    if value.trim() == CULL {
                        lines.trim = true;
                    }
                }
                "sdk" => {
                    if let Some(level) = Self::floor(value)?
                        && lines.floor.replace(level).is_some_and(|held| held != level)
                    {
                        return Err("sets the minimum sdk twice to different levels".to_string());
                    }
                }
                _ => {}
            }
        }

        let required = required.ok_or_else(|| "does not say whether it is required".to_string())?;

        lines.downloads = bundled.into_iter().map(|index| LANGUAGES[index]).collect();

        if builds.is_empty() {
            return Err("lists no supported game builds".to_string());
        }

        let permissions = &lines.permissions;

        if let Some((_, name)) = permissions.iter().find(|(change, name)| *change == Change::Add && permissions.iter().any(|(other, held)| *other == Change::Remove && held == name)) {
            return Err(format!("both adds and removes the permission {name}"));
        }

        Ok(Self { name: name.filter(|name| !name.is_empty()), required, builds, lines })
    }

    fn file(value: &str) -> Result<(String, Vec<u8>), String> {
        let fields: Vec<&str> = value.split_ascii_whitespace().collect();
        let [name, content] = fields[..] else {
            return Err(format!("has a file line '{value}' that is not a name and its content"));
        };

        let content = BASE64_STANDARD.decode(content).map_err(|_| format!("places {name} with content that is not base64"))?;

        Ok((Self::placeable(name, "file")?, content))
    }

    fn edit(value: &str) -> Result<Edit, String> {
        let fields: Vec<&str> = value.split_ascii_whitespace().collect();
        let [file, key, column, cell] = fields[..] else {
            return Err(format!("has an edit line '{value}' that is not a file, a key, a column and a value"));
        };

        let file = Self::placeable(file, "edit")?;
        let separator = separator(&file).ok_or_else(|| format!("edits {file}, which is not a .tsv or .csv table"))?;
        let column = column.parse().map_err(|_| format!("edits column '{column}' of {file}, which is not a number"))?;

        Ok(Edit { file, key: unescape(key)?, column, value: unescape(cell)?, separator })
    }

    fn asset(value: &str) -> Result<String, String> {
        let fields: Vec<&str> = value.split_ascii_whitespace().collect();
        let [name] = fields[..] else {
            return Err(format!("has an asset line '{value}' that is not one file name"));
        };

        Self::placeable(name, "asset")
    }

    fn string(value: &str) -> Result<(String, String), String> {
        Self::named(value, "string", "a resource name")
    }

    fn meta(value: &str) -> Result<(String, String), String> {
        Self::named(value, "meta", "a meta-data name")
    }

    fn named(value: &str, line: &str, noun: &str) -> Result<(String, String), String> {
        let fields: Vec<&str> = value.split_ascii_whitespace().collect();
        let [name, text] = fields[..] else {
            return Err(format!("has a {line} line '{value}' that is not {noun} and its value"));
        };

        let decoded = |word: &str| unescape(word).and_then(|bytes| String::from_utf8(bytes).map_err(|_| format!("has a {line} line for '{name}' that is not UTF-8 text")));
        let name = decoded(name)?;

        if name.is_empty() || name.chars().any(|mark| mark.is_whitespace() || mark.is_control()) {
            return Err(format!("has a {line} line for '{name}', which cannot be {noun}"));
        }

        Ok((name, decoded(text)?))
    }

    fn floor(value: &str) -> Result<Option<u32>, String> {
        let fields: Vec<&str> = value.split_whitespace().collect();
        let refused = || format!("has an sdk line '{value}' that is not a minimum and its API level");

        match fields[..] {
            [MINIMUM, level] if level.bytes().all(|digit| digit.is_ascii_digit()) => level.parse().map(Some).map_err(|_| refused()),
            [MINIMUM, ..] => Err(refused()),
            _ => Ok(None),
        }
    }

    fn placeable(word: &str, line: &str) -> Result<String, String> {
        let refused = || format!("has a {line} line for '{word}', which cannot be a file name in the game's data");
        let name = String::from_utf8(unescape(word)?).map_err(|_| refused())?;

        if name.contains(UNSAFE) || name.chars().any(char::is_control) || name == "." || name == ".." {
            return Err(refused());
        }

        Ok(name)
    }

    fn permission(value: &str) -> Result<(Change, String), String> {
        let fields: Vec<&str> = value.split_whitespace().collect();
        let [change, name] = fields[..] else {
            return Err(format!("has a permission line '{value}' that is not an action and a permission"));
        };

        let change = match change {
            "add" => Change::Add,
            "remove" => Change::Remove,
            other => return Err(format!("asks to '{other}' a permission, which Hagane cannot do")),
        };

        Ok((change, name.to_string()))
    }

    fn build(value: &str) -> Result<Build, String> {
        let fields: Vec<&str> = value.split_whitespace().collect();
        let [id, region, version] = fields[..] else {
            return Err(format!("has a build line '{value}' that is not an ID, a region and a version"));
        };

        let region = region.parse().map_err(|_| format!("has a build for an unknown region '{region}'"))?;

        Ok(Build { id: id.to_ascii_lowercase(), region, version: version.to_string() })
    }

    pub(super) fn matches(&self, other: &Self) -> bool {
        let ours: BTreeSet<&Build> = self.builds.iter().collect();
        let theirs: BTreeSet<&Build> = other.builds.iter().collect();

        self.name == other.name && self.required == other.required && self.lines == other.lines && ours == theirs
    }

    pub(super) fn label<'a>(&'a self, file: &'a str) -> &'a str {
        self.name.as_deref().unwrap_or(file)
    }

    pub(super) fn support(&self, id: &str, region: Region, version: Option<&str>) -> Support<'_> {
        if let Some(build) = self.builds.iter().find(|build| build.id == id) {
            return Support::Exact(build);
        }

        let regional: Vec<&Build> = self.builds.iter().filter(|build| build.region == region).collect();

        if regional.is_empty() {
            return Support::Region(self.builds.iter().map(|build| build.region).collect());
        }

        if version.is_none_or(|version| regional.iter().all(|build| build.version != version)) {
            return Support::Version(regional.iter().map(|build| build.version.as_str()).collect());
        }

        Support::Build
    }
}

fn unescape(word: &str) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::with_capacity(word.len());
    let mut rest = word.as_bytes();

    while let Some((&first, tail)) = rest.split_first() {
        if first != ESCAPE as u8 {
            bytes.push(first);
            rest = tail;
            continue;
        }

        let byte = tail
            .get(..ESCAPED)
            .filter(|pair| pair.iter().all(u8::is_ascii_hexdigit))
            .and_then(|pair| std::str::from_utf8(pair).ok())
            .and_then(|pair| u8::from_str_radix(pair, 16).ok())
            .ok_or_else(|| format!("has a '{ESCAPE}' in '{word}' that is not followed by two hex digits"))?;

        bytes.push(byte);
        rest = &tail[ESCAPED..];
    }

    Ok(bytes)
}

fn separator(file: &str) -> Option<u8> {
    let (_, extension) = file.rsplit_once('.')?;

    TABLES.iter().find(|(kind, _)| extension.eq_ignore_ascii_case(kind)).map(|(_, separator)| *separator)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOTE: &[u8] = b"format 1\nname Offline\nrequired true\nbuild 11B681F0 en 15.7.0\nbuild d0fb41f0 en 15.7.0\nbuild 0ff1ce00 jp 15.7.0\npermission remove android.permission.INTERNET\nbundle downloads fr en\nfile key.pem aGVsbG8=\nedit Set.tsv 3 2 99\nedit set.csv 4 0 x\nasset event.tsv\nfuture thing\n\0\0";
    const HEAD: &str = "format 1\nrequired true\nbuild aa en 1.0.0\n";

    fn with(line: &str) -> Result<Manifest, String> {
        Manifest::parse(format!("{HEAD}{line}\n").as_bytes())
    }

    #[test]
    fn the_note_is_read() {
        let manifest = Manifest::parse(NOTE).expect("the note parses");

        assert_eq!(manifest.name.as_deref(), Some("Offline"));
        assert!(manifest.required);
        assert_eq!(manifest.builds.len(), 3);
        assert_eq!(manifest.builds[0], Build { id: "11b681f0".to_string(), region: Region::En, version: "15.7.0".to_string() });
        assert_eq!(manifest.lines.permissions, BTreeSet::from([(Change::Remove, "android.permission.INTERNET".to_string())]));
        assert_eq!(manifest.lines.downloads, ["en", "fr"]);
        assert_eq!(manifest.lines.files, BTreeMap::from([("key.pem".to_string(), b"hello".to_vec())]));
        assert_eq!(manifest.lines.edits[0], Edit { file: "Set.tsv".to_string(), key: b"3".to_vec(), column: 2, value: b"99".to_vec(), separator: b'\t' });
        assert_eq!(manifest.lines.edits[1].separator, b',');
        assert_eq!(manifest.lines.assets, BTreeSet::from(["event.tsv".to_string()]));
    }

    // A field cannot hold a space, so a patch writes one as %20 and a percent sign as %25.
    #[test]
    fn an_escaped_field_holds_any_byte() {
        let manifest = with("edit a%20b.tsv row%09one 1 100%25%20off\u{3000}now\nasset my%20notes.tsv").expect("the note parses");
        let edit = &manifest.lines.edits[0];

        assert_eq!(edit.file, "a b.tsv");
        assert_eq!(edit.key, b"row\tone");
        assert_eq!(edit.value, "100% off\u{3000}now".as_bytes());
        assert_eq!(edit.separator, b'\t');
        assert!(manifest.lines.assets.contains("my notes.tsv"));

        assert!(with("edit a.tsv 1 2 50%").is_err());
        assert!(with("edit a.tsv 1 2 50%2").is_err());
        assert!(with("edit a.tsv 1 2 50%+1").is_err());
        assert!(with("asset a%2Fb.tsv").is_err());
        assert!(with("asset a%0Ab.tsv").is_err());
        assert!(with("asset a%FF.tsv").is_err());
    }

    // The popup text the offline patch sets: escaped spaces and line breaks, with the mark left as is.
    #[test]
    fn a_string_line_carries_any_text_and_packs_editable_is_a_flag() {
        let manifest = with("string language_popup_en ※Can%20change.%0A※Second%20line.\npacks editable").expect("the note parses");

        assert_eq!(manifest.lines.strings, BTreeMap::from([("language_popup_en".to_string(), "※Can change.\n※Second line.".to_string())]));
        assert!(manifest.lines.editable);
        assert!(!with("packs something").expect("an unknown packs line is ignored").lines.editable);
        assert!(with("packs cull").expect("the cull line parses").lines.cull);
        assert!(!with("packs cull").expect("the cull line parses").lines.trim);
        assert!(with("libraries cull").expect("the libraries line parses").lines.trim);
        assert!(!with("libraries everything").expect("an unknown libraries line is ignored").lines.trim);

        assert!(with("string a.b one\nstring a.b one").is_ok());
        assert!(with("string a.b one\nstring a.b two").is_err());
        assert!(with("string only_a_name").is_err());
        assert!(with("string a%20b text").is_err());
        assert!(with("string name bad%FF").is_err());
    }

    #[test]
    fn a_meta_line_is_read_like_a_string_line() {
        let manifest = with("meta firebase_analytics_collection_deactivated true\nmeta a.b two%20words\nmeta a.b two%20words").expect("the note parses");

        assert_eq!(
            manifest.lines.meta,
            BTreeMap::from([("a.b".to_string(), "two words".to_string()), ("firebase_analytics_collection_deactivated".to_string(), "true".to_string())])
        );
        assert!(with("meta a.b one\nmeta a.b two").is_err());
        assert!(with("meta only_a_name").is_err());
    }

    // An older Hagane skips the whole line, so only a minimum that cannot be read is refused.
    #[test]
    fn an_sdk_minimum_is_one_level_and_any_other_sdk_line_is_skipped() {
        assert_eq!(with("sdk minimum 24").expect("the note parses").lines.floor, Some(24));
        assert_eq!(with("sdk minimum 24\nsdk minimum 24").expect("the same level twice parses").lines.floor, Some(24));
        assert_eq!(with("sdk target 35").expect("an unknown sdk line is ignored").lines.floor, None);
        assert_eq!(with("asset a.tsv").expect("the note parses").lines.floor, None);

        assert!(with("sdk minimum 24\nsdk minimum 26").is_err());
        assert!(with("sdk minimum").is_err());
        assert!(with("sdk minimum +24").is_err());
        assert!(with("sdk minimum 0x18").is_err());
        assert!(with("sdk minimum 24 26").is_err());
        assert!(with("sdk minimum 99999999999").is_err());
    }

    #[test]
    fn a_placing_line_hagane_cannot_apply_refuses_the_patch() {
        assert!(with("bundle everything").is_err());
        assert!(with("bundle downloads").is_err());
        assert!(with("bundle downloads en xx").is_err());
        assert!(with("file a.pem").is_err());
        assert!(with("file a.pem not*base64").is_err());
        assert!(with("file a.pem aGVsbG8=\nfile a.pem d29ybGQ=").is_err());
        assert!(with("file a.pem aGVsbG8=\nfile a.pem aGVsbG8=").is_ok());
        assert!(with("file ../a.pem aGVsbG8=").is_err());
        assert!(with("edit a.png 1 2 3").is_err());
        assert!(with("edit a.tsv 1 two 3").is_err());
        assert!(with("edit a.tsv 1 2").is_err());
        assert!(with("asset a,b.tsv").is_err());
        assert!(with("asset a.tsv b.tsv").is_err());
    }

    #[test]
    fn a_broken_or_newer_note_is_refused() {
        assert!(Manifest::parse(b"format 2\nrequired true\nbuild aa en 1.0.0\n").is_err_and(|error| error.contains("newer Hagane")));
        assert!(Manifest::parse(b"format 1\nbuild aa en 1.0.0\n").is_err());
        assert!(Manifest::parse(b"format 1\nrequired true\n").is_err());
        assert!(Manifest::parse(b"format 1\nrequired true\nbuild aa xx 1.0.0\n").is_err());
        // Permission lines are never skipped: a line Hagane cannot apply refuses the patch.
        assert!(Manifest::parse(b"format 1\nrequired true\nbuild aa en 1.0.0\npermission grant a.B\n").is_err());
        assert!(Manifest::parse(b"format 1\nrequired true\nbuild aa en 1.0.0\npermission remove\n").is_err());
        assert!(Manifest::parse(b"format 1\nrequired true\nbuild aa en 1.0.0\npermission add a.B\npermission remove a.B\n").is_err());
    }

    #[test]
    fn support_says_why_a_game_does_not_fit() {
        let manifest = Manifest::parse(NOTE).expect("the note parses");

        assert!(matches!(manifest.support("d0fb41f0", Region::En, Some("15.7.0")), Support::Exact(_)));
        // The build ID decides, even when the package points at another region.
        assert!(matches!(manifest.support("d0fb41f0", Region::Ko, None), Support::Exact(_)));
        assert_eq!(manifest.support("12345678", Region::Tw, Some("15.7.0")), Support::Region(BTreeSet::from([Region::Ja, Region::En])));
        assert_eq!(manifest.support("12345678", Region::En, Some("15.6.0")), Support::Version(BTreeSet::from(["15.7.0"])));
        assert_eq!(manifest.support("12345678", Region::En, Some("15.7.0")), Support::Build);
    }
}
