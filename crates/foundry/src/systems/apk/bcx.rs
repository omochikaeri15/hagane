use std::collections::BTreeSet;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use codex::library::{Library, Machine};
use tracing::{debug, error, warn};

use crate::common::{system::console, files::solid};

use super::native::ORIGINAL;
use super::patch::Manifest;

const EXTENSION: &str = "bcx";
const INSTRUCTIONS: &str = "instructions";

pub(crate) struct Bcx {
    pub(super) name: String,
    pub(super) members: Vec<Member>,
}

pub(super) struct Member {
    pub(super) name: String,
    pub(super) path: PathBuf,
    pub(super) machine: Machine,
    pub(super) manifest: Manifest,
}

struct Unpacked {
    instructions: Vec<Vec<u8>>,
    libraries: Vec<(String, PathBuf, Library, Machine)>,
    ignored: Vec<String>,
}

pub(crate) fn is_bcx(name: &str) -> bool {
    Path::new(name)
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case(EXTENSION))
}

pub(crate) fn open(found: Vec<(String, PathBuf)>, into: &Path, log: &impl Fn(String)) -> Result<Option<Bcx>, String> {
    let mut found = found.into_iter();
    let Some((name, path)) = found.next() else { return Ok(None); };

    if let Some((other, _)) = found.next() {
        error!(first = %name, second = %other, "Two patch files in one mod");
        return Err(format!("'{name}' and '{other}' are both patch files, a mod can hold one"));
    }

    read(name, &path, into, log).map(Some)
}

fn read(name: String, path: &Path, into: &Path, log: &impl Fn(String)) -> Result<Bcx, String> {
    let refuse = |reason: String| {
        error!(file = %name, reason = %reason, "A patch file cannot be used");
        format!("'{name}' is a patch file but {reason}")
    };

    let unpacked = unpack(path, into).map_err(|error| refuse(format!("cannot be opened: {error}")))?;

    for entry in &unpacked.ignored {
        warn!(file = %name, entry = %entry, "A patch file entry is not a patch library, ignoring it");
        log(console::warn(format!("'{name}' holds '{entry}', which is not a patch library, ignoring it")));
    }

    let text = match unpacked.instructions.as_slice() {
        [text] => text,
        [] => return Err(refuse("has no instructions".to_string())),
        _ => return Err(refuse("holds its instructions twice".to_string())),
    };

    let instructions = Manifest::parse(text).map_err(refuse)?;

    if unpacked.libraries.is_empty() {
        return Err(refuse("holds no patch libraries".to_string()));
    }

    let owns = unpacked
        .libraries
        .iter()
        .map(|(entry, _, library, _)| Manifest::read(library).map_err(|reason| refuse(format!("its '{entry}' {reason}"))))
        .collect::<Result<Vec<Manifest>, String>>()?;

    let mut members = Vec::new();

    for (index, (entry, path, _, machine)) in unpacked.libraries.into_iter().enumerate() {
        let others: BTreeSet<&str> = owns
            .iter()
            .enumerate()
            .filter(|(other, _)| *other != index)
            .flat_map(|(_, own)| own.builds.iter().map(|build| build.id.as_str()))
            .collect();

        let manifest = Manifest {
            name: instructions.name.clone(),
            required: instructions.required,
            builds: instructions.builds.iter().filter(|build| !others.contains(build.id.as_str())).cloned().collect(),
            lines: instructions.lines.clone(),
        };

        if !owns[index].matches(&manifest) {
            return Err(refuse(format!("its '{entry}' carries a note that does not match the file's instructions")));
        }

        members.push(Member { name: entry, path, machine, manifest });
    }

    debug!(file = %name, libraries = members.len(), required = instructions.required, "Found a patch file");
    Ok(Bcx { name, members })
}

fn unpack(path: &Path, into: &Path) -> io::Result<Unpacked> {
    let mut archive = solid::open(path)?;
    let mut unpacked = Unpacked { instructions: Vec::new(), libraries: Vec::new(), ignored: Vec::new() };

    fs::create_dir_all(into)?;

    for entry in archive.entries()? {
        let mut entry = entry?;

        if !entry.header().entry_type().is_file() {
            continue;
        }

        let name = entry.path()?.to_string_lossy().into_owned();
        let mut bytes = Vec::new();

        entry.read_to_end(&mut bytes)?;

        if name == INSTRUCTIONS {
            unpacked.instructions.push(bytes);
            continue;
        }

        let patch = Library::parse(&bytes)
            .ok()
            .filter(|library| library.is_shared() && library.needs(ORIGINAL))
            .and_then(|library| library.architecture().map(|machine| (library, machine)));

        let Some((library, machine)) = patch else {
            unpacked.ignored.push(name);
            continue;
        };

        let out = into.join(format!("{}.so", unpacked.libraries.len()));

        fs::write(&out, &bytes)?;
        unpacked.libraries.push((name, out, library, machine));
    }

    Ok(unpacked)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    const BASE: u64 = 0x1000;
    const HEAD: &str = "format 1\nname Demo\nrequired true\npermission remove a.B\n";

    // Just enough of a 64-bit shared object for the reader: one load segment, a dynamic table
    // with a single dependency, and a Habaki note.
    pub(in crate::systems::apk) fn library(machine: u16, needed: &str, note: &str) -> Vec<u8> {
        let strings = [b"\0", needed.as_bytes(), b"\0"].concat();
        let mut descriptor = note.as_bytes().to_vec();
        let mut notes = Vec::new();
        notes.extend(7u32.to_le_bytes());
        notes.extend((descriptor.len() as u32).to_le_bytes());
        notes.extend(1u32.to_le_bytes());
        notes.extend(b"Habaki\0\0");
        descriptor.resize(descriptor.len().next_multiple_of(4), 0);
        notes.extend(descriptor);

        let phdrs_at = 64u64;
        let strings_at = phdrs_at + 3 * 56;
        let dynamic_at = (strings_at + strings.len() as u64).next_multiple_of(8);
        let entries: [(u64, u64); 4] = [(1, 1), (5, strings_at + BASE), (10, strings.len() as u64), (0, 0)];
        let notes_at = dynamic_at + entries.len() as u64 * 16;
        let total = notes_at + notes.len() as u64;

        let mut bytes = vec![0u8; 64];
        bytes[..4].copy_from_slice(b"\x7fELF");
        bytes[4] = 2;
        bytes[5] = 1;
        bytes[16..18].copy_from_slice(&3u16.to_le_bytes());
        bytes[18..20].copy_from_slice(&machine.to_le_bytes());
        bytes[32..40].copy_from_slice(&phdrs_at.to_le_bytes());
        bytes[54..56].copy_from_slice(&56u16.to_le_bytes());
        bytes[56..58].copy_from_slice(&3u16.to_le_bytes());

        for (kind, offset, size, align) in [(1u32, 0u64, total, 0x4000u64), (2, dynamic_at, entries.len() as u64 * 16, 8), (4, notes_at, notes.len() as u64, 4)] {
            let mut row = vec![0u8; 56];
            row[0..4].copy_from_slice(&kind.to_le_bytes());
            row[8..16].copy_from_slice(&offset.to_le_bytes());
            row[16..24].copy_from_slice(&(offset + BASE).to_le_bytes());
            row[32..40].copy_from_slice(&size.to_le_bytes());
            row[48..56].copy_from_slice(&align.to_le_bytes());
            bytes.extend(row);
        }

        bytes.extend(&strings);
        bytes.resize(dynamic_at as usize, 0);
        for (tag, value) in entries {
            bytes.extend(tag.to_le_bytes());
            bytes.extend(value.to_le_bytes());
        }
        bytes.extend(notes);
        bytes
    }

    fn write(path: &Path, entries: &[(&str, &[u8])]) {
        let mut writer = solid::Writer::create(path, 3).unwrap();
        for (name, bytes) in entries {
            writer.add_stream(name, bytes.len() as u64, *bytes).unwrap();
        }
        writer.finish().unwrap();
    }

    #[test]
    fn the_instructions_decide_and_every_note_must_agree() {
        let root = std::env::temp_dir().join(format!("hagane-bcx-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();

        let instructions = format!("{HEAD}build aa en 1.0.0\nbuild bb en 1.0.0\n");
        let arm = library(183, ORIGINAL, &format!("{HEAD}build aa en 1.0.0\n"));
        let x64 = library(62, ORIGINAL, &format!("{HEAD}build bb en 1.0.0\n"));
        let good = root.join("good.bcx");
        write(&good, &[("instructions", instructions.as_bytes()), ("arm64-v8a.so", &arm), ("later", b"reserved"), ("x86_64.so", &x64)]);

        let logged = std::sync::Mutex::new(Vec::new());
        let log = |line: String| logged.lock().unwrap().push(line);
        let file = open(vec![("good.bcx".into(), good.clone())], &root.join("out"), &log).unwrap().unwrap();

        // Each library gets the file's instructions with only its own build.
        let seen: Vec<(&str, Machine, Vec<&str>)> = file.members.iter().map(|member| (member.name.as_str(), member.machine, member.manifest.builds.iter().map(|build| build.id.as_str()).collect())).collect();
        assert_eq!(seen, [("arm64-v8a.so", Machine::Aarch64, vec!["aa"]), ("x86_64.so", Machine::X86_64, vec!["bb"])]);
        assert!(file.members.iter().all(|member| member.manifest.lines.permissions.len() == 1 && fs::read(&member.path).is_ok()));
        assert!(logged.lock().unwrap().iter().any(|line| line.contains("'later'")));

        // A hand-made file whose library says something its instructions do not is refused.
        let odd = library(62, ORIGINAL, &format!("{HEAD}permission add c.D\nbuild bb en 1.0.0\n"));
        let bad = root.join("bad.bcx");
        write(&bad, &[("instructions", instructions.as_bytes()), ("arm64-v8a.so", &arm), ("x86_64.so", &odd)]);
        assert!(open(vec![("bad.bcx".into(), bad)], &root.join("out"), &log).is_err_and(|error| error.contains("x86_64.so")));

        let bare = root.join("bare.bcx");
        write(&bare, &[("arm64-v8a.so", &arm)]);
        assert!(open(vec![("bare.bcx".into(), bare)], &root.join("out"), &log).is_err_and(|error| error.contains("no instructions")));

        let twice = vec![("a.bcx".into(), good.clone()), ("b.bcx".into(), good)];
        assert!(open(twice, &root.join("out"), &log).is_err_and(|error| error.contains("'a.bcx' and 'b.bcx'")));

        let _ = fs::remove_dir_all(&root);
    }
}
