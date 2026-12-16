use super::cryptology::Pack;

const ANIMATIONS: &str = "animations";
const SOULS: &str = "souls";
const BACKGROUNDS: &str = "backgrounds";
const CASTLES: &str = "castles";
const MUSICS: &str = "musics";
const REPLAYS: &str = "replays";
const MANIFEST: &str = "pack.json";

const SHEET: &str = "sprite.png";
const CUTS: &str = "imgcut.txt";
const MODEL: &str = "mamodel.txt";
const DEPLOY_ICON: &str = "icon_deploy.png";
const DISPLAY_ICON: &str = "icon_display.png";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Base {
    Animation,
    Soul,
}

impl Base {
    fn folder(folder: &str) -> Option<Self> {
        match folder {
            ANIMATIONS => Some(Self::Animation),
            SOULS => Some(Self::Soul),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Track {
    Walk,
    Idle,
    Attack,
    Knockback,
    BurrowDown,
    BurrowMove,
    BurrowUp,
    Soul,
}

impl Track {
    pub const ALL: [Self; 8] = [
        Self::Walk,
        Self::Idle,
        Self::Attack,
        Self::Knockback,
        Self::BurrowDown,
        Self::BurrowMove,
        Self::BurrowUp,
        Self::Soul,
    ];

    pub fn file(self) -> &'static str {
        match self {
            Self::Walk => "maanim_walk.txt",
            Self::Idle => "maanim_idle.txt",
            Self::Attack => "maanim_attack.txt",
            Self::Knockback => "maanim_kb.txt",
            Self::BurrowDown => "maanim_burrow_down.txt",
            Self::BurrowMove => "maanim_burrow_move.txt",
            Self::BurrowUp => "maanim_burrow_up.txt",
            Self::Soul => "maanim_soul.txt",
        }
    }

    fn named(file: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|track| track.file() == file)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rig {
    pub name: String,
    pub base: Base,
    pub sheet: Option<Vec<u8>>,
    pub cuts: Option<Vec<u8>>,
    pub model: Option<Vec<u8>>,
    pub tracks: Vec<(Track, Vec<u8>)>,
    pub deploy_icon: Option<Vec<u8>>,
    pub display_icon: Option<Vec<u8>>,
}

impl Rig {
    fn blank(name: &str, base: Base) -> Self {
        Self {
            name: name.to_owned(),
            base,
            sheet: None,
            cuts: None,
            model: None,
            tracks: Vec::new(),
            deploy_icon: None,
            display_icon: None,
        }
    }

    pub fn track(&self, wanted: Track) -> Option<&[u8]> {
        self.tracks.iter().find(|(track, _)| *track == wanted).map(|(_, bytes)| bytes.as_slice())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Numbered {
    pub name: String,
    pub id: Option<i32>,
    pub data: Vec<u8>,
}

impl Numbered {
    fn read(name: &str, data: Vec<u8>) -> Self {
        let stem = name.split_once('.').map_or(name, |(stem, _)| stem);
        let id = stem.parse::<i32>().ok().filter(|_| stem.bytes().all(|byte| byte.is_ascii_digit()));

        Self { name: name.to_owned(), id, data }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Layout {
    pub manifest: Option<Vec<u8>>,
    pub rigs: Vec<Rig>,
    pub backgrounds: Vec<Numbered>,
    pub castles: Vec<Numbered>,
    pub musics: Vec<Numbered>,
    pub replays: usize,
    pub others: usize,
}

impl Layout {
    pub fn sort(pack: Pack) -> Self {
        let mut layout = Self::default();

        for file in pack.files {
            let trimmed = file.path.strip_prefix("./").unwrap_or(&file.path);
            let pieces: Vec<&str> = trimmed.split('/').collect();

            match pieces.as_slice() {
                [folder, name, leaf] => match Base::folder(folder) {
                    Some(base) => layout.seat(name, base, leaf, file.data),
                    None => layout.others += 1,
                },
                [MANIFEST] => layout.manifest = Some(file.data),
                [BACKGROUNDS, name] => layout.backgrounds.push(Numbered::read(name, file.data)),
                [CASTLES, name] => layout.castles.push(Numbered::read(name, file.data)),
                [MUSICS, name] => layout.musics.push(Numbered::read(name, file.data)),
                [REPLAYS, _] => layout.replays += 1,
                _ => layout.others += 1,
            }
        }

        layout.rigs.sort_by(|left, right| (left.base as u8, &left.name).cmp(&(right.base as u8, &right.name)));

        for rig in &mut layout.rigs {
            rig.tracks.sort_by_key(|(track, _)| *track);
        }

        for held in [&mut layout.backgrounds, &mut layout.castles, &mut layout.musics] {
            held.sort_by(|left, right| left.name.cmp(&right.name));
        }

        layout
    }

    fn seat(&mut self, name: &str, base: Base, leaf: &str, data: Vec<u8>) {
        let at = self.rigs.iter().position(|rig| rig.base == base && rig.name == name).unwrap_or_else(|| {
            self.rigs.push(Rig::blank(name, base));
            self.rigs.len() - 1
        });

        let rig = &mut self.rigs[at];

        match leaf {
            SHEET => rig.sheet = Some(data),
            CUTS => rig.cuts = Some(data),
            MODEL => rig.model = Some(data),
            DEPLOY_ICON => rig.deploy_icon = Some(data),
            DISPLAY_ICON => rig.display_icon = Some(data),
            other => match Track::named(other) {
                Some(track) => rig.tracks.push((track, data)),
                None => self.others += 1,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::bcu::cryptology::{ExtractedFile, PackDescriptor};

    use super::*;

    fn pack(paths: &[&str]) -> Pack {
        Pack {
            metadata: PackDescriptor { files: Vec::new() },
            files: paths
                .iter()
                .map(|path| ExtractedFile { path: (*path).to_owned(), data: path.as_bytes().to_vec() })
                .collect(),
        }
    }

    // A pack names every file by where it sits, so a rig is whatever shares one folder
    // under animations or souls, and everything else is only counted.
    #[test]
    fn files_are_gathered_into_rigs_by_their_folder() {
        let layout = Layout::sort(pack(&[
            "./pack.json",
            "./animations/dog/sprite.png",
            "./animations/dog/imgcut.txt",
            "./animations/dog/mamodel.txt",
            "./animations/dog/maanim_kb.txt",
            "./animations/dog/maanim_walk.txt",
            "./animations/dog/icon_deploy.png",
            "./animations/cat/mamodel.txt",
            "./souls/ghost/maanim_soul.txt",
            "./backgrounds/000.png",
            "./castles/000.png",
            "./musics/001.ogg",
            "./musics/000.ogg",
            "./musics/theme.ogg",
            "./animations/dog/notes.txt",
        ]));

        let names: Vec<(&str, Base)> = layout.rigs.iter().map(|rig| (rig.name.as_str(), rig.base)).collect();

        assert_eq!(names, [("cat", Base::Animation), ("dog", Base::Animation), ("ghost", Base::Soul)]);

        let dog = &layout.rigs[1];
        let tracks: Vec<Track> = dog.tracks.iter().map(|(track, _)| *track).collect();

        assert_eq!(tracks, [Track::Walk, Track::Knockback]);
        assert_eq!(dog.track(Track::Walk), Some("./animations/dog/maanim_walk.txt".as_bytes()));
        assert!(dog.sheet.is_some() && dog.cuts.is_some() && dog.model.is_some() && dog.deploy_icon.is_some());
        assert_eq!(dog.display_icon, None);

        let musics: Vec<(&str, Option<i32>)> = layout.musics.iter().map(|held| (held.name.as_str(), held.id)).collect();

        assert_eq!(musics, [("000.ogg", Some(0)), ("001.ogg", Some(1)), ("theme.ogg", None)]);
        assert_eq!((layout.backgrounds.len(), layout.castles.len(), layout.replays), (1, 1, 0));
        assert_eq!(layout.manifest.as_deref(), Some("./pack.json".as_bytes()));
        assert_eq!(layout.others, 1);
    }
}
