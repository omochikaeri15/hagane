use std::fmt;

const MAGIC: [u8; 4] = [0x7f, b'E', b'L', b'F'];
const CLASS_32: u8 = 1;
const CLASS_64: u8 = 2;
const LITTLE_ENDIAN: u8 = 1;
const SHARED_OBJECT: u16 = 3;
const EM_386: u16 = 3;
const EM_ARM: u16 = 40;
const EM_X86_64: u16 = 62;
const EM_AARCH64: u16 = 183;
const PT_LOAD: u32 = 1;
const PT_DYNAMIC: u32 = 2;
const PT_NOTE: u32 = 4;
const SHT_NOTE: u32 = 7;
const DT_NULL: u64 = 0;
const DT_NEEDED: u64 = 1;
const DT_STRTAB: u64 = 5;
const DT_STRSZ: u64 = 10;
const DT_SONAME: u64 = 14;
const GNU: &str = "GNU";
const NT_GNU_BUILD_ID: u32 = 3;
const ANDROID: &str = "Android";
const NT_ANDROID_IDENT: u32 = 1;
const NOTE_HEADER: usize = 12;
const NOTE_ALIGN: usize = 4;
const WIDE_NOTE_ALIGN: u64 = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LibraryError {
    NotElf,
    UnknownClass(u8),
    BigEndian,
    Truncated(&'static str),
}

impl fmt::Display for LibraryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotElf => write!(f, "The file is not an ELF library."),
            Self::UnknownClass(class) => write!(f, "The ELF class {class} is neither 32-bit nor 64-bit."),
            Self::BigEndian => write!(f, "The library is big-endian, which Android never ships."),
            Self::Truncated(part) => write!(f, "The library's {part} runs past the end of the file."),
        }
    }
}

impl std::error::Error for LibraryError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Machine {
    Aarch64,
    Arm,
    X86_64,
    X86,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    pub owner: String,
    pub kind: u32,
    pub descriptor: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Library {
    pub class: u8,
    pub kind: u16,
    pub machine: u16,
    pub needed: Vec<String>,
    pub soname: Option<String>,
    pub notes: Vec<Note>,
}

impl Library {
    pub fn parse<B: AsRef<[u8]>>(bytes: B) -> Result<Self, LibraryError> {
        parse_inner(bytes.as_ref())
    }

    pub fn is_shared(&self) -> bool {
        self.kind == SHARED_OBJECT
    }

    pub fn architecture(&self) -> Option<Machine> {
        match (self.machine, self.class) {
            (EM_AARCH64, CLASS_64) => Some(Machine::Aarch64),
            (EM_ARM, CLASS_32) => Some(Machine::Arm),
            (EM_X86_64, CLASS_64) => Some(Machine::X86_64),
            (EM_386, CLASS_32) => Some(Machine::X86),
            _ => None,
        }
    }

    pub fn needs(&self, name: &str) -> bool {
        self.needed.iter().any(|needed| needed == name)
    }

    pub fn note(&self, owner: &str, kind: u32) -> Option<&Note> {
        self.notes.iter().find(|note| note.owner == owner && note.kind == kind)
    }

    pub fn build_id(&self) -> Option<String> {
        let note = self.note(GNU, NT_GNU_BUILD_ID)?;

        (!note.descriptor.is_empty()).then(|| note.descriptor.iter().map(|byte| format!("{byte:02x}")).collect())
    }

    pub fn api_level(&self) -> Option<u32> {
        self.note(ANDROID, NT_ANDROID_IDENT)?.descriptor.first_chunk().copied().map(u32::from_le_bytes)
    }
}

#[derive(Clone, Copy)]
struct Segment {
    kind: u32,
    offset: u64,
    address: u64,
    size: u64,
    align: u64,
}

#[derive(Clone, Copy)]
struct Section {
    kind: u32,
    offset: u64,
    size: u64,
    align: u64,
}

fn parse_inner(bytes: &[u8]) -> Result<Library, LibraryError> {
    if bytes.get(..MAGIC.len()) != Some(&MAGIC[..]) {
        return Err(LibraryError::NotElf);
    }

    let class = bytes.get(4).copied().ok_or(LibraryError::NotElf)?;
    let wide = match class {
        CLASS_32 => false,
        CLASS_64 => true,
        other => return Err(LibraryError::UnknownClass(other)),
    };

    if bytes.get(5).copied() != Some(LITTLE_ENDIAN) {
        return Err(LibraryError::BigEndian);
    }

    let header = LibraryError::Truncated("header");
    let kind = half(bytes, 16).ok_or(header)?;
    let machine = half(bytes, 18).ok_or(header)?;

    let (segment_table, section_table) = if wide {
        (
            Table { offset: wide_word(bytes, 32).ok_or(header)?, entry: half(bytes, 54).ok_or(header)?, count: half(bytes, 56).ok_or(header)? },
            Table { offset: wide_word(bytes, 40).ok_or(header)?, entry: half(bytes, 58).ok_or(header)?, count: half(bytes, 60).ok_or(header)? },
        )
    } else {
        (
            Table { offset: word(bytes, 28).map(u64::from).ok_or(header)?, entry: half(bytes, 42).ok_or(header)?, count: half(bytes, 44).ok_or(header)? },
            Table { offset: word(bytes, 32).map(u64::from).ok_or(header)?, entry: half(bytes, 46).ok_or(header)?, count: half(bytes, 48).ok_or(header)? },
        )
    };

    let segments = segment_table
        .rows(bytes, if wide { 56 } else { 32 }, |row| segment(row, wide))
        .ok_or(LibraryError::Truncated("program headers"))?;
    let sections = section_table.rows(bytes, if wide { 64 } else { 40 }, |row| section(row, wide)).unwrap_or_default();

    let (needed, soname) = dynamic(bytes, &segments, wide);

    Ok(Library { class, kind, machine, needed, soname, notes: notes(bytes, &segments, &sections) })
}

struct Table {
    offset: u64,
    entry: u16,
    count: u16,
}

impl Table {
    fn rows<T>(&self, bytes: &[u8], least: usize, read: impl Fn(&[u8]) -> Option<T>) -> Option<Vec<T>> {
        if self.count == 0 {
            return Some(Vec::new());
        }

        let entry = usize::from(self.entry);

        if entry < least {
            return None;
        }

        let start = usize::try_from(self.offset).ok()?;

        (0..usize::from(self.count))
            .map(|index| {
                let at = start.checked_add(index.checked_mul(entry)?)?;
                read(bytes.get(at..at.checked_add(entry)?)?)
            })
            .collect()
    }
}

fn segment(row: &[u8], wide: bool) -> Option<Segment> {
    if wide {
        Some(Segment {
            kind: word(row, 0)?,
            offset: wide_word(row, 8)?,
            address: wide_word(row, 16)?,
            size: wide_word(row, 32)?,
            align: wide_word(row, 48)?,
        })
    } else {
        Some(Segment {
            kind: word(row, 0)?,
            offset: word(row, 4)?.into(),
            address: word(row, 8)?.into(),
            size: word(row, 16)?.into(),
            align: word(row, 28)?.into(),
        })
    }
}

fn section(row: &[u8], wide: bool) -> Option<Section> {
    if wide {
        Some(Section { kind: word(row, 4)?, offset: wide_word(row, 24)?, size: wide_word(row, 32)?, align: wide_word(row, 48)? })
    } else {
        Some(Section { kind: word(row, 4)?, offset: word(row, 16)?.into(), size: word(row, 20)?.into(), align: word(row, 32)?.into() })
    }
}

fn dynamic(bytes: &[u8], segments: &[Segment], wide: bool) -> (Vec<String>, Option<String>) {
    let Some(table) = segments.iter().find(|segment| segment.kind == PT_DYNAMIC).and_then(|segment| span(bytes, segment.offset, segment.size)) else {
        return (Vec::new(), None);
    };

    let width = if wide { 16 } else { 8 };
    let mut needed = Vec::new();
    let mut soname = None;
    let mut strings = None;
    let mut strings_size = None;

    for row in table.chunks_exact(width) {
        let (tag, value) = if wide {
            (wide_word(row, 0), wide_word(row, 8))
        } else {
            (word(row, 0).map(u64::from), word(row, 4).map(u64::from))
        };
        let (Some(tag), Some(value)) = (tag, value) else { break; };

        match tag {
            DT_NULL => break,
            DT_NEEDED => needed.push(value),
            DT_SONAME => soname = Some(value),
            DT_STRTAB => strings = Some(value),
            DT_STRSZ => strings_size = Some(value),
            _ => {}
        }
    }

    let Some(pool) = strings.and_then(|address| file_offset(segments, address)).and_then(|offset| {
        let rest = bytes.get(usize::try_from(offset).ok()?..)?;
        let size = strings_size.and_then(|size| usize::try_from(size).ok()).map_or(rest.len(), |size| size.min(rest.len()));
        rest.get(..size)
    }) else {
        return (Vec::new(), None);
    };

    let names = needed.into_iter().filter_map(|index| string(pool, index)).collect();

    (names, soname.and_then(|index| string(pool, index)))
}

fn file_offset(segments: &[Segment], address: u64) -> Option<u64> {
    let load = segments.iter().find(|segment| {
        segment.kind == PT_LOAD && address >= segment.address && address - segment.address < segment.size
    })?;

    load.offset.checked_add(address - load.address)
}

fn string(pool: &[u8], index: u64) -> Option<String> {
    let rest = pool.get(usize::try_from(index).ok()?..)?;
    let end = rest.iter().position(|byte| *byte == 0)?;

    Some(String::from_utf8_lossy(&rest[..end]).into_owned())
}

fn notes(bytes: &[u8], segments: &[Segment], sections: &[Section]) -> Vec<Note> {
    let mut found = Vec::new();
    let covered: Vec<(u64, u64)> = segments
        .iter()
        .filter(|segment| segment.kind == PT_NOTE)
        .map(|segment| (segment.offset, segment.offset.saturating_add(segment.size)))
        .collect();

    for segment in segments.iter().filter(|segment| segment.kind == PT_NOTE) {
        if let Some(data) = span(bytes, segment.offset, segment.size) {
            walk(data, segment.align, &mut found);
        }
    }

    for section in sections.iter().filter(|section| section.kind == SHT_NOTE) {
        let end = section.offset.saturating_add(section.size);

        if covered.iter().any(|(start, stop)| section.offset >= *start && end <= *stop) {
            continue;
        }

        if let Some(data) = span(bytes, section.offset, section.size) {
            walk(data, section.align, &mut found);
        }
    }

    found
}

fn walk(data: &[u8], align: u64, found: &mut Vec<Note>) {
    let align = if align == WIDE_NOTE_ALIGN { WIDE_NOTE_ALIGN as usize } else { NOTE_ALIGN };
    let mut at = 0usize;

    while let Some(note) = data.get(at..).filter(|rest| rest.len() >= NOTE_HEADER) {
        let (Some(name_size), Some(descriptor_size), Some(kind)) = (word(note, 0), word(note, 4), word(note, 8)) else { return; };
        let Some(name_end) = (at + NOTE_HEADER).checked_add(name_size as usize) else { return; };
        let Some(descriptor_start) = name_end.checked_next_multiple_of(align) else { return; };
        let Some(descriptor_end) = descriptor_start.checked_add(descriptor_size as usize) else { return; };
        let (Some(name), Some(descriptor)) = (data.get(at + NOTE_HEADER..name_end), data.get(descriptor_start..descriptor_end)) else { return; };

        let owner = name.iter().position(|byte| *byte == 0).map_or(name, |end| &name[..end]);
        found.push(Note { owner: String::from_utf8_lossy(owner).into_owned(), kind, descriptor: descriptor.to_vec() });

        let Some(next) = descriptor_end.checked_next_multiple_of(align) else { return; };
        at = next;
    }
}

fn span(bytes: &[u8], offset: u64, size: u64) -> Option<&[u8]> {
    let start = usize::try_from(offset).ok()?;
    let end = start.checked_add(usize::try_from(size).ok()?)?;

    bytes.get(start..end)
}

fn half(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.get(at..at.checked_add(2)?)?.try_into().ok()?))
}

fn word(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at.checked_add(4)?)?.try_into().ok()?))
}

fn wide_word(bytes: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(bytes.get(at..at.checked_add(8)?)?.try_into().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: u64 = 0x1000;
    // the API level, then the start of the NDK's own version text
    const IDENT: [u8; 8] = [24, 0, 0, 0, b'r', b'2', b'8', b'c'];

    fn header(class: u8, kind: u16, machine: u16) -> Vec<u8> {
        let mut bytes = vec![0u8; 64];
        bytes[..4].copy_from_slice(&MAGIC);
        bytes[4] = class;
        bytes[5] = LITTLE_ENDIAN;
        bytes[16..18].copy_from_slice(&kind.to_le_bytes());
        bytes[18..20].copy_from_slice(&machine.to_le_bytes());
        bytes
    }

    fn note(owner: &str, kind: u32, descriptor: &[u8]) -> Vec<u8> {
        let mut name = owner.as_bytes().to_vec();
        name.push(0);
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&(name.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&(descriptor.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&kind.to_le_bytes());
        bytes.extend_from_slice(&name);
        bytes.resize(bytes.len().next_multiple_of(4), 0);
        bytes.extend_from_slice(descriptor);
        bytes.resize(bytes.len().next_multiple_of(4), 0);
        bytes
    }

    fn phdr(kind: u32, offset: u64, size: u64, align: u64) -> Vec<u8> {
        let mut row = vec![0u8; 56];
        row[0..4].copy_from_slice(&kind.to_le_bytes());
        row[8..16].copy_from_slice(&offset.to_le_bytes());
        row[16..24].copy_from_slice(&(offset + BASE).to_le_bytes());
        row[32..40].copy_from_slice(&size.to_le_bytes());
        row[48..56].copy_from_slice(&align.to_le_bytes());
        row
    }

    // A tiny but complete 64-bit shared object: one load segment mapped at BASE, a dynamic
    // table with two dependencies and a soname, and a note segment with two notes.
    fn proxy() -> Vec<u8> {
        let strings = b"\0libc.so\0libponos-lib.so\0libhb_offline.so\0".to_vec();
        let notes = [note(GNU, NT_GNU_BUILD_ID, &[0xb1, 0x18, 0xf0, 0x42]), note("Habaki", 1, b"format 1\nrequired true\n"), note(ANDROID, NT_ANDROID_IDENT, &IDENT)].concat();

        let phdrs_at = 64u64;
        let strings_at = phdrs_at + 3 * 56;
        let dynamic_at = (strings_at + strings.len() as u64).next_multiple_of(8);
        let entries: [(u64, u64); 6] = [(DT_NEEDED, 1), (DT_NEEDED, 9), (DT_SONAME, 25), (DT_STRTAB, strings_at + BASE), (DT_STRSZ, strings.len() as u64), (DT_NULL, 0)];
        let notes_at = dynamic_at + entries.len() as u64 * 16;
        let total = notes_at + notes.len() as u64;

        let mut bytes = header(CLASS_64, SHARED_OBJECT, EM_AARCH64);
        bytes[32..40].copy_from_slice(&phdrs_at.to_le_bytes());
        bytes[54..56].copy_from_slice(&56u16.to_le_bytes());
        bytes[56..58].copy_from_slice(&3u16.to_le_bytes());
        bytes.extend(phdr(PT_LOAD, 0, total, 0x4000));
        bytes.extend(phdr(PT_DYNAMIC, dynamic_at, entries.len() as u64 * 16, 8));
        bytes.extend(phdr(PT_NOTE, notes_at, notes.len() as u64, 4));
        bytes.extend(&strings);
        bytes.resize(dynamic_at as usize, 0);
        for (tag, value) in entries {
            bytes.extend(tag.to_le_bytes());
            bytes.extend(value.to_le_bytes());
        }
        bytes.extend(notes);
        bytes
    }

    #[test]
    fn every_android_abi_is_recognized() {
        let machine = |class, machine| Library::parse(header(class, SHARED_OBJECT, machine)).ok().and_then(|library| library.architecture());

        assert_eq!(machine(CLASS_64, EM_AARCH64), Some(Machine::Aarch64));
        assert_eq!(machine(CLASS_32, EM_ARM), Some(Machine::Arm));
        assert_eq!(machine(CLASS_64, EM_X86_64), Some(Machine::X86_64));
        assert_eq!(machine(CLASS_32, EM_386), Some(Machine::X86));
        assert_eq!(machine(CLASS_32, EM_AARCH64), None);
    }

    #[test]
    fn executables_and_foreign_files_are_told_apart() {
        assert!(!Library::parse(header(CLASS_64, 2, EM_AARCH64)).is_ok_and(|library| library.is_shared()));

        let mut bogus = header(CLASS_64, SHARED_OBJECT, EM_AARCH64);
        bogus[0] = b'M';
        assert_eq!(Library::parse(bogus), Err(LibraryError::NotElf));
    }

    #[test]
    fn dependencies_soname_and_notes_are_read() {
        let library = Library::parse(proxy()).expect("the synthetic library parses");

        assert_eq!(library.needed, ["libc.so", "libponos-lib.so"]);
        assert!(library.needs("libponos-lib.so"));
        assert_eq!(library.soname.as_deref(), Some("libhb_offline.so"));
        assert_eq!(library.build_id().as_deref(), Some("b118f042"));
        assert_eq!(library.api_level(), Some(24));
        assert_eq!(library.note("Habaki", 1).map(|note| note.descriptor.as_slice()), Some(&b"format 1\nrequired true\n"[..]));
    }

    #[test]
    fn a_cut_short_library_never_panics() {
        let bytes = proxy();

        for cut in 0..bytes.len() {
            let _ = Library::parse(&bytes[..cut]);
        }
    }
}
