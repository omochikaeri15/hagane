use std::collections::BTreeSet;

use codex::library::Library;

use crate::common::region::Region;

const OWNER: &str = "Habaki";
const KIND: u32 = 1;
const FORMAT: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Change {
    Add,
    Remove,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Build {
    pub(super) id: String,
    pub(super) region: Region,
    pub(super) version: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Manifest {
    pub(super) name: Option<String>,
    pub(super) required: bool,
    pub(super) builds: Vec<Build>,
    pub(super) permissions: BTreeSet<(Change, String)>,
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

    fn parse(descriptor: &[u8]) -> Result<Self, String> {
        let text = std::str::from_utf8(descriptor).map_err(|_| "has an unreadable list of supported game builds".to_string())?;
        let mut lines = text.trim_end_matches('\0').lines();

        let format = lines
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
        let mut permissions = BTreeSet::new();

        for line in lines {
            let Some((key, value)) = line.split_once(' ') else { continue; };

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
                    permissions.insert(Self::permission(value)?);
                }
                _ => {}
            }
        }

        let required = required.ok_or_else(|| "does not say whether it is required".to_string())?;

        if builds.is_empty() {
            return Err("lists no supported game builds".to_string());
        }

        if let Some((_, name)) = permissions.iter().find(|(change, name)| *change == Change::Add && permissions.iter().any(|(other, held)| *other == Change::Remove && held == name)) {
            return Err(format!("both adds and removes the permission {name}"));
        }

        Ok(Self { name: name.filter(|name| !name.is_empty()), required, builds, permissions })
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

#[cfg(test)]
mod tests {
    use super::*;

    const NOTE: &[u8] = b"format 1\nname Offline\nrequired true\nbuild 11B681F0 en 15.7.0\nbuild d0fb41f0 en 15.7.0\nbuild 0ff1ce00 jp 15.7.0\npermission remove android.permission.INTERNET\nfuture thing\n\0\0";

    #[test]
    fn the_note_is_read() {
        let manifest = Manifest::parse(NOTE).expect("the note parses");

        assert_eq!(manifest.name.as_deref(), Some("Offline"));
        assert!(manifest.required);
        assert_eq!(manifest.builds.len(), 3);
        assert_eq!(manifest.builds[0], Build { id: "11b681f0".to_string(), region: Region::En, version: "15.7.0".to_string() });
        assert_eq!(manifest.permissions, BTreeSet::from([(Change::Remove, "android.permission.INTERNET".to_string())]));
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
