use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

use codex::library::{Library, Machine};
use tracing::{debug, error, info, warn};
use zip::ZipArchive;

use crate::common::system::console;
use crate::common::game::region::Region;

use super::bcx::Bcx;
use super::patch::{Lines, Manifest, Support};

const LIBRARY: &str = "libnative-lib.so";
pub(super) const ORIGINAL: &str = "libponos-lib.so";
const FOLDER: &str = "lib/";
const EXTENSION: &str = "so";
const JOINED: &str = " + ";

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Abi {
    Arm64,
    Arm32,
    X64,
    X86,
}

impl Abi {
    const ALL: [Self; 4] = [Self::Arm64, Self::Arm32, Self::X64, Self::X86];

    fn directory(self) -> &'static str {
        match self {
            Self::Arm64 => "arm64-v8a",
            Self::Arm32 => "armeabi-v7a",
            Self::X64 => "x86_64",
            Self::X86 => "x86",
        }
    }

    fn of(machine: Machine) -> Self {
        match machine {
            Machine::Aarch64 => Self::Arm64,
            Machine::Arm => Self::Arm32,
            Machine::X86_64 => Self::X64,
            Machine::X86 => Self::X86,
        }
    }

    fn entry(self, file: &str) -> String {
        format!("{FOLDER}{}/{file}", self.directory())
    }

    fn folder(name: &str) -> Option<(Self, &str)> {
        let (directory, file) = name.strip_prefix(FOLDER)?.split_once('/')?;

        Self::ALL.into_iter().find(|abi| abi.directory() == directory).map(|abi| (abi, file))
    }
}

#[derive(Default)]
struct Folder {
    library: bool,
    original: bool,
    entries: Vec<String>,
}

#[derive(Default)]
pub(crate) struct Shelf {
    folders: BTreeMap<Abi, Folder>,
}

impl Shelf {
    pub(crate) fn note(&mut self, name: &str) {
        let Some((abi, file)) = Abi::folder(name) else { return; };
        let folder = self.folders.entry(abi).or_default();

        match file {
            LIBRARY => folder.library = true,
            ORIGINAL => folder.original = true,
            _ => {}
        }

        folder.entries.push(name.to_string());
    }

    fn ships(&self, abi: Abi) -> bool {
        self.folders.get(&abi).is_some_and(|folder| folder.library)
    }
}

pub(crate) struct Game<'a> {
    pub(crate) region: Region,
    pub(crate) version: Option<&'a str>,
}

#[derive(Default, Debug, PartialEq, Eq)]
pub(crate) struct Plan {
    pub(crate) extra: Vec<(String, PathBuf)>,
    pub(crate) renames: Vec<(String, String)>,
    pub(crate) dropped: Vec<String>,
    pub(crate) lines: Lines,
    pub(crate) library: Option<String>,
    pub(crate) applied: Vec<Applied>,
    pub(crate) culled: Vec<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Applied {
    pub(crate) source: String,
    pub(crate) patches: Vec<String>,
    pub(crate) abis: Vec<&'static str>,
}

struct Candidate {
    name: String,
    source: String,
    path: PathBuf,
    abi: Abi,
    manifest: Option<Manifest>,
}

enum Choice {
    Patch(Candidate),
    Replace(Candidate),
    Vanilla,
    Unpatched,
    Drop,
}

pub(crate) fn patched<'a>(names: impl Iterator<Item = &'a str>) -> Vec<(&'static str, String)> {
    names
        .filter_map(Abi::folder)
        .filter(|(_, file)| *file == ORIGINAL)
        .map(|(abi, _)| (abi.directory(), abi.entry(LIBRARY)))
        .collect()
}

pub(crate) fn is_library(name: &str) -> bool {
    Path::new(name)
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case(EXTENSION))
}

pub(crate) fn plan(
    apk: &Path,
    candidates: Vec<(String, PathBuf)>,
    patch_file: Option<Bcx>,
    shelf: Shelf,
    game: &Game<'_>,
    log: &impl Fn(String),
) -> Result<Plan, String> {
    let mut found: BTreeMap<Abi, Vec<Candidate>> = BTreeMap::new();

    for (name, path) in candidates {
        if let Some(candidate) = classify(name, path, patch_file.as_ref(), log)? {
            found.entry(candidate.abi).or_default().push(candidate);
        }
    }

    if let Some(Bcx { name, members }) = patch_file {
        for member in members {
            let abi = Abi::of(member.machine);
            let entry = format!("{name} ({})", member.name);

            debug!(file = %entry, abi = abi.directory(), required = member.manifest.required, builds = member.manifest.builds.len(), "Found a patch library in a patch file");
            found.entry(abi).or_default().push(Candidate { name: entry, source: name.clone(), path: member.path, abi, manifest: Some(member.manifest) });
        }
    }

    let mut manifests = found.values().flatten().filter_map(|candidate| candidate.manifest.as_ref().map(|manifest| (candidate, manifest)));
    let lines = manifests.next().map(|(_, manifest)| manifest.lines.clone()).unwrap_or_default();

    if let Some((candidate, differs)) = manifests.find_map(|(candidate, manifest)| manifest.lines.differs(&lines).map(|differs| (candidate, differs))) {
        error!(file = %candidate.name, differs, "Patch libraries disagree on what to change");
        return Err(format!("'{}' has different {differs} from the patch's other libraries, and an APK has only one set", candidate.name));
    }

    let patching = found.values().flatten().any(|candidate| candidate.manifest.is_some());
    let required = found.values().flatten().filter_map(|candidate| candidate.manifest.as_ref()).any(|manifest| manifest.required);
    let mut chosen = choose(found, &shelf, log)?;

    if required && let Some(replacement) = chosen.values().find(|candidate| candidate.manifest.is_none()) {
        error!(file = %replacement.name, "A replacement library sits beside a required patch");
        return Err(format!(
            "'{}' replaces the {} library, but this mod's patch is required on every architecture",
            replacement.name,
            replacement.abi.directory(),
        ));
    }

    let mut choices = Vec::new();

    for (abi, folder) in shelf.folders {
        if !folder.library {
            continue;
        }

        let choice = match chosen.remove(&abi) {
            Some(candidate) => {
                let supported = candidate.manifest.as_ref().map(|manifest| fits(apk, abi, &folder, manifest, &candidate.name, game, log)).transpose()?;

                match supported {
                    Some(true) => Choice::Patch(candidate),
                    Some(false) => Choice::Vanilla,
                    None => Choice::Replace(candidate),
                }
            }
            None if required => Choice::Drop,
            None if patching => Choice::Unpatched,
            None => Choice::Vanilla,
        };

        choices.push((abi, folder, choice));
    }

    if required && !choices.iter().any(|(_, _, choice)| matches!(choice, Choice::Patch(_))) {
        let shipped: Vec<&str> = choices.iter().map(|(abi, _, _)| abi.directory()).collect();
        error!(shipped = ?shipped, "A required patch covers none of the game's architectures");
        return Err(format!("The patch has no library for any architecture this game ships ({})", shipped.join(", ")));
    }

    let mut plan = Plan::default();

    if let Some((abi, folder, _)) = choices.iter().find(|(_, _, choice)| matches!(choice, Choice::Patch(_))) {
        plan.lines = lines;
        plan.library = Some(abi.entry(if folder.original { ORIGINAL } else { LIBRARY }));
    }

    if plan.lines.trim {
        plan.culled = uneven(choices.iter().filter(|(_, _, choice)| !matches!(choice, Choice::Drop)).map(|(_, folder, _)| folder));
        plan.culled.iter().for_each(|entry| info!(entry = %entry, "Leaving out a library that not every architecture has"));
        plan.dropped.extend(plan.culled.iter().cloned());
    }

    for (abi, folder, choice) in choices {
        apply(choice, abi, folder, &mut plan, log);
    }

    Ok(plan)
}

fn named(entry: &str) -> Option<&str> {
    Abi::folder(entry).map(|(_, file)| file).filter(|file| ![LIBRARY, ORIGINAL].contains(file))
}

fn uneven<'a>(kept: impl Iterator<Item = &'a Folder> + Clone) -> Vec<String> {
    let names = |folder: &'a Folder| folder.entries.iter().filter_map(|entry| named(entry)).collect::<BTreeSet<&str>>();
    let Some(shared) = kept.clone().map(names).reduce(|shared, held| &shared & &held) else {
        return Vec::new();
    };

    kept.flat_map(|folder| &folder.entries).filter(|entry| named(entry).is_some_and(|name| !shared.contains(name))).cloned().collect()
}

fn classify(name: String, path: PathBuf, patch_file: Option<&Bcx>, log: &impl Fn(String)) -> Result<Option<Candidate>, String> {
    let parsed = fs::read(&path)
        .ok()
        .and_then(|bytes| Library::parse(bytes).ok())
        .filter(Library::is_shared)
        .and_then(|library| library.architecture().map(|machine| (library, Abi::of(machine))));

    let Some((library, abi)) = parsed else {
        warn!(file = %name, path = %path.display(), "Not an Android shared library, skipping");
        log(console::warn(format!("'{name}' is not an Android shared library, skipping it")));
        return Ok(None);
    };

    if !library.needs(ORIGINAL) {
        return Ok(Some(Candidate { source: name.clone(), name, path, abi, manifest: None }));
    }

    if let Some(file) = patch_file {
        warn!(file = %name, patch = %file.name, "A patch file takes priority over a loose patch library");
        log(console::warn(format!("Leaving out '{name}', '{}' patches this mod", file.name)));
        return Ok(None);
    }

    let manifest = Manifest::read(&library).map_err(|reason| {
        error!(file = %name, reason = %reason, "A patch library's note cannot be read");
        format!("'{name}' is a patch but {reason}")
    })?;

    debug!(file = %name, abi = abi.directory(), required = manifest.required, builds = manifest.builds.len(), "Found a patch library");
    Ok(Some(Candidate { source: name.clone(), name, path, abi, manifest: Some(manifest) }))
}

fn choose(found: BTreeMap<Abi, Vec<Candidate>>, shelf: &Shelf, log: &impl Fn(String)) -> Result<BTreeMap<Abi, Candidate>, String> {
    let mut chosen = BTreeMap::new();

    for (abi, list) in found {
        if !shelf.ships(abi) {
            for candidate in &list {
                warn!(file = %candidate.name, abi = abi.directory(), "APK ships no library for this architecture, skipping");
                log(console::warn(format!("The APK has no {} library, skipping '{}'", abi.directory(), candidate.name)));
            }
            continue;
        }

        let mut list = list.into_iter();
        let Some(first) = list.next() else { continue; };

        for other in list {
            if first.manifest.is_some() || other.manifest.is_some() {
                error!(kept = %first.name, file = %other.name, abi = abi.directory(), "Two libraries for one architecture beside a patch");
                return Err(format!(
                    "'{}' and '{}' are both {} libraries, a patch needs that folder to itself",
                    first.name,
                    other.name,
                    abi.directory(),
                ));
            }

            warn!(file = %other.name, kept = %first.name, abi = abi.directory(), "Duplicate native library for one architecture, keeping the first by name");
            log(console::warn(format!("'{}' and '{}' are both {} libraries, keeping '{}'", first.name, other.name, abi.directory(), first.name)));
        }

        chosen.insert(abi, first);
    }

    Ok(chosen)
}

fn fits(apk: &Path, abi: Abi, folder: &Folder, manifest: &Manifest, file: &str, game: &Game<'_>, log: &impl Fn(String)) -> Result<bool, String> {
    let label = manifest.label(file);
    let directory = abi.directory();
    let id = read_entry(apk, &abi.entry(if folder.original { ORIGINAL } else { LIBRARY }))
        .and_then(|bytes| Library::parse(bytes).map_err(|error| error.to_string()))
        .map_err(|reason| {
            error!(abi = directory, reason = %reason, "The game's library cannot be read");
            format!("Could not read the game's {directory} library: {reason}")
        })?
        .build_id();

    let region = game.region.metadata().display_name;
    let version = game.version.unwrap_or("an unknown version");

    let reason = match id.as_deref().map(|id| manifest.support(id, game.region, game.version)) {
        Some(Support::Exact(build)) => {
            let built = build.region.metadata().display_name;

            if build.region != game.region {
                warn!(abi = directory, library = built, apk = region, "The game's library and its package disagree on the region");
                log(console::warn(format!("The {directory} library is from {built}, but this APK reads as {region}")));
            }

            info!(abi = directory, version = %build.version, "Patch supports the game's library");
            return Ok(true);
        }
        Some(Support::Region(regions)) => {
            let names: Vec<&str> = regions.iter().map(|place| place.metadata().display_name).collect();
            format!("'{label}' is made for {}, this game is {region}", names.join(", "))
        }
        Some(Support::Version(versions)) => {
            format!("'{label}' supports {region} {}, this game is {region} {version}", versions.into_iter().collect::<Vec<_>>().join(", "))
        }
        Some(Support::Build) => format!("'{label}' does not support this build of {region} {version} ({directory})"),
        None => format!("The game's {directory} library has no build ID, so '{label}' cannot check it"),
    };

    if manifest.required {
        error!(abi = directory, reason = %reason, "A required patch does not support the game");
        return Err(reason);
    }

    warn!(abi = directory, reason = %reason, "An optional patch does not support the game");
    log(console::warn(format!("{reason}, leaving it out")));
    Ok(false)
}

pub(crate) fn read_entry(apk: &Path, name: &str) -> Result<Vec<u8>, String> {
    let file = File::open(apk).map_err(|error| error.to_string())?;
    let mut archive = ZipArchive::new(file).map_err(|error| error.to_string())?;
    let mut entry = archive.by_name(name).map_err(|error| error.to_string())?;
    let mut bytes = Vec::new();

    entry.read_to_end(&mut bytes).map_err(|error| error.to_string())?;
    Ok(bytes)
}

fn apply(choice: Choice, abi: Abi, folder: Folder, plan: &mut Plan, log: &impl Fn(String)) {
    let directory = abi.directory();

    match choice {
        Choice::Patch(candidate) => {
            if !folder.original {
                plan.renames.push((abi.entry(LIBRARY), abi.entry(ORIGINAL)));
            }

            debug!(file = %candidate.name, abi = directory, "Mod patch goes in front of the game's library");

            match plan.applied.iter_mut().find(|held| held.source == candidate.source) {
                Some(held) => held.abis.push(directory),
                None => {
                    let named = candidate.manifest.as_ref().map_or(candidate.source.as_str(), |manifest| manifest.label(&candidate.source));
                    let patches = named.split(JOINED).map(str::to_string).collect();

                    plan.applied.push(Applied { source: candidate.source.clone(), patches, abis: vec![directory] });
                }
            }

            plan.extra.push((abi.entry(LIBRARY), candidate.path));
        }
        Choice::Replace(candidate) => {
            if folder.original {
                plan.dropped.push(abi.entry(ORIGINAL));
            }

            debug!(file = %candidate.name, abi = directory, "Mod file replaces a native library");
            log(console::info(format!("Replaced {directory} library")));
            plan.extra.push((abi.entry(LIBRARY), candidate.path));
        }
        Choice::Vanilla => restore(abi, &folder, plan, log),
        Choice::Unpatched => {
            warn!(abi = directory, "The optional patch has no library for this architecture");
            log(console::warn(format!("The patch has no {directory} library, that one stays unpatched")));
            restore(abi, &folder, plan, log);
        }
        Choice::Drop => {
            debug!(abi = directory, files = folder.entries.len(), "Dropping an architecture the required patch does not cover");
            log(console::warn(format!("Leaving out {directory}, the patch has no library for it")));
            plan.dropped.extend(folder.entries);
        }
    }
}

fn restore(abi: Abi, folder: &Folder, plan: &mut Plan, log: &impl Fn(String)) {
    if !folder.original {
        return;
    }

    debug!(abi = abi.directory(), "Restoring the game's own library");
    log(console::info(format!("Restored {} library", abi.directory())));
    plan.dropped.push(abi.entry(LIBRARY));
    plan.renames.push((abi.entry(ORIGINAL), abi.entry(LIBRARY)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::systems::apk::bcx::tests::library;

    fn shelf(names: &[&str]) -> Shelf {
        let mut shelf = Shelf::default();
        names.iter().for_each(|name| shelf.note(name));
        shelf
    }

    fn folder(names: &[&str], abi: Abi) -> Folder {
        shelf(names).folders.remove(&abi).expect("the folder was noted")
    }

    fn candidate(path: &str) -> Candidate {
        Candidate { name: path.to_string(), source: path.to_string(), path: PathBuf::from(path), abi: Abi::X64, manifest: None }
    }

    fn planned(choice: Choice, names: &[&str]) -> Plan {
        let mut plan = Plan::default();
        apply(choice, Abi::X64, folder(names, Abi::X64), &mut plan, &|_| {});
        plan
    }

    // A patch file wins: a loose patch library steps aside, any other loose library stays.
    #[test]
    fn a_patch_file_leaves_loose_patches_out() {
        let root = std::env::temp_dir().join(format!("hagane-loose-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("folder");

        let patch = root.join("patch.so");
        let plain = root.join("plain.so");
        fs::write(&patch, library(183, ORIGINAL, "format 1\nrequired false\nbuild aa en 1.0.0\n")).expect("patch");
        fs::write(&plain, library(183, "libc.so", "")).expect("plain");

        let file = Bcx { name: "demo.bcx".to_string(), members: Vec::new() };
        let lines = std::sync::Mutex::new(Vec::new());
        let log = |line: String| lines.lock().expect("log").push(line);

        assert!(classify("patch.so".to_string(), patch.clone(), Some(&file), &log).is_ok_and(|kept| kept.is_none()));
        assert!(classify("plain.so".to_string(), plain, Some(&file), &log).is_ok_and(|kept| kept.is_some_and(|candidate| candidate.manifest.is_none())));
        assert!(classify("patch.so".to_string(), patch, None, &log).is_ok_and(|kept| kept.is_some_and(|candidate| candidate.manifest.is_some())));
        assert!(lines.lock().expect("log").iter().any(|line| line.contains("'patch.so'") && line.contains("'demo.bcx'")));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn entries_find_their_folder() {
        for abi in Abi::ALL {
            assert_eq!(Abi::folder(&abi.entry(LIBRARY)), Some((abi, LIBRARY)));
        }
        assert_eq!(Abi::folder("lib/arm64-v8a/libother.so"), Some((Abi::Arm64, "libother.so")));
        assert_eq!(Abi::folder("assets/libnative-lib.so"), None);

        let shelf = shelf(&["lib/x86_64/libnative-lib.so", "lib/x86/libtapjoy.so", "lib/arm64-v8a/libponos-lib.so"]);
        assert!(shelf.ships(Abi::X64));
        assert!(!shelf.ships(Abi::X86));
        assert!(!shelf.ships(Abi::Arm64));
    }

    #[test]
    fn only_a_folder_holding_the_renamed_original_counts_as_patched() {
        let names = ["lib/x86_64/libponos-lib.so", "lib/x86_64/libnative-lib.so", "lib/arm64-v8a/libnative-lib.so", "assets/libponos-lib.so"];

        assert_eq!(patched(names.into_iter()), [("x86_64", "lib/x86_64/libnative-lib.so".to_string())]);
    }

    #[test]
    fn each_choice_moves_the_right_entries() {
        let vanilla = ["lib/x86_64/libnative-lib.so", "lib/x86_64/libtapjoy.so"];
        let patched = ["lib/x86_64/libnative-lib.so", "lib/x86_64/libponos-lib.so", "lib/x86_64/libtapjoy.so"];
        let library = "lib/x86_64/libnative-lib.so".to_string();
        let original = "lib/x86_64/libponos-lib.so".to_string();

        // A first patch moves the game's code aside and takes its name.
        let plan = planned(Choice::Patch(candidate("proxy.so")), &vanilla);
        assert_eq!(plan.renames, [(library.clone(), original.clone())]);
        assert_eq!(plan.extra, [(library.clone(), PathBuf::from("proxy.so"))]);
        assert!(plan.dropped.is_empty());

        // Patching again keeps the original where it is and swaps only the proxy.
        let plan = planned(Choice::Patch(candidate("proxy.so")), &patched);
        assert!(plan.renames.is_empty());
        assert_eq!(plan.extra, [(library.clone(), PathBuf::from("proxy.so"))]);

        // A plain replacement on a patched APK takes the original out with it.
        let plan = planned(Choice::Replace(candidate("whole.so")), &patched);
        assert_eq!(plan.dropped, std::slice::from_ref(&original));
        assert_eq!(plan.extra, [(library.clone(), PathBuf::from("whole.so"))]);

        // No patch any more puts the game's own library back.
        let plan = planned(Choice::Vanilla, &patched);
        assert_eq!(plan.dropped, std::slice::from_ref(&library));
        assert_eq!(plan.renames, [(original, library)]);
        assert_eq!(planned(Choice::Vanilla, &vanilla), Plan::default());

        // An architecture a required patch cannot cover leaves with every file in it.
        assert_eq!(planned(Choice::Drop, &vanilla).dropped, vanilla);
    }

    // An x86 emulator installs the ARM libraries when the x86 folder looks incomplete beside them.
    #[test]
    fn a_library_some_folder_lacks_leaves_every_folder() {
        let held = shelf(&[
            "lib/arm64-v8a/libnative-lib.so",
            "lib/arm64-v8a/libponos-lib.so",
            "lib/arm64-v8a/libextra.so",
            "lib/arm64-v8a/libtapjoy.so",
            "lib/armeabi-v7a/libnative-lib.so",
            "lib/armeabi-v7a/libextra.so",
            "lib/armeabi-v7a/libtapjoy.so",
            "lib/x86_64/libnative-lib.so",
            "lib/x86_64/libtapjoy.so",
        ]);

        // The game's own two names never count, so an unpatched folder beside a patched one loses nothing.
        assert_eq!(uneven(held.folders.values()), ["lib/arm64-v8a/libextra.so", "lib/armeabi-v7a/libextra.so"]);
        assert!(uneven(held.folders.values().take(1)).is_empty());
        assert!(uneven(held.folders.values().take(0)).is_empty());
    }
}
