use crate::systems::combat::CustomIcon;

pub const MULTIHIT: &[u8] = include_bytes!("../../assets/img015/multihit.png");
pub const KAMIKAZE: &[u8] = include_bytes!("../../assets/img015/kamikaze.png");
pub const BOSS_WAVE: &[u8] = include_bytes!("../../assets/img015/boss_wave_immune.png");
pub const DOJO: &[u8] = include_bytes!("../../assets/img015/dojo.png");
pub const STARRED_ALIEN: &[u8] = include_bytes!("../../assets/img015/starred_alien.png");
pub const BURROW: &[u8] = include_bytes!("../../assets/img015/burrow.png");
pub const REVIVE: &[u8] = include_bytes!("../../assets/img015/revive.png");
pub const BEHEMOTH_DODGE: &[u8] = include_bytes!("../../assets/img015/behemoth_dodge.png");
pub const LIST_CELL: &[u8] = include_bytes!("../../assets/list_cell.png");
pub const UNI_NORMAL: &[u8] = include_bytes!("../../assets/uni/normal.png");
pub const UNI_EVOLVED: &[u8] = include_bytes!("../../assets/uni/evolved.png");
pub const UNI_TRUE: &[u8] = include_bytes!("../../assets/uni/true.png");
pub const UNI_ULTRA: &[u8] = include_bytes!("../../assets/uni/ultra.png");
pub const UNI_FRAME: &[u8] = include_bytes!("../../assets/uni/frame.png");
pub const UDI_NORMAL: &[u8] = include_bytes!("../../assets/udi/normal.png");
pub const UDI_EVOLVED: &[u8] = include_bytes!("../../assets/udi/evolved.png");
pub const UDI_TRUE: &[u8] = include_bytes!("../../assets/udi/true.png");
pub const UDI_ULTRA: &[u8] = include_bytes!("../../assets/udi/ultra.png");
pub const NAMEPLATE_STAGE: &[u8] = include_bytes!("../../assets/nameplate/stage.png");
pub const NAMEPLATE_STAGE_CUTS: &[u8] = include_bytes!("../../assets/nameplate/stage.imgcut");
pub const NAMEPLATE_MAP: &[u8] = include_bytes!("../../assets/nameplate/map.png");
pub const NAMEPLATE_MAP_CUTS: &[u8] = include_bytes!("../../assets/nameplate/map.imgcut");
pub const STOP: &[u8] = include_bytes!("../../assets/img015/stop_attack.png");
pub const DEATH_TIMER: &[u8] = include_bytes!("../../assets/img015/death_timer.png");
pub const GOD: &[u8] = include_bytes!("../../assets/img015/god.png");
pub const UNKNOWN: &[u8] = include_bytes!("../../assets/img015/unknown.png");

pub const ICON: &[u8] = include_bytes!("../../assets/icon.ico");
pub const FONT_LATIN: &[u8] = include_bytes!("../../assets/fonts/IBMPlexSans-Regular.ttf");
pub const FONT_LATIN_STRONG: &[u8] = include_bytes!("../../assets/fonts/IBMPlexSans-Bold.ttf");
pub const FONT_JP: &[u8] = include_bytes!("../../assets/fonts/NotoSansJP-Regular.ttf");
pub const FONT_KR: &[u8] = include_bytes!("../../assets/fonts/NotoSansKR-Regular.ttf");
pub const FONT_TC: &[u8] = include_bytes!("../../assets/fonts/NotoSansTC-Regular.ttf");
pub const FONT_TH: &[u8] = include_bytes!("../../assets/fonts/NotoSansThai-Regular.ttf");
pub const FONT_SYMBOLS: &[u8] = include_bytes!("../../assets/fonts/Miscellaneous-Symbols.ttf");
pub const FONT_LATIN_BOLD: &[u8] = include_bytes!("../../assets/fonts/Roboto-Bold.ttf");
pub const FONT_JP_BOLD: &[u8] = include_bytes!("../../assets/fonts/NotoSansJP-Bold.otf");
pub const FONT_KR_BOLD: &[u8] = include_bytes!("../../assets/fonts/NotoSansKR-Bold.otf");
pub const FONT_TC_BOLD: &[u8] = include_bytes!("../../assets/fonts/NotoSansTC-Bold.otf");
pub const FONT_TH_BOLD: &[u8] = include_bytes!("../../assets/fonts/NotoSansThai-Bold.ttf");

pub const CUSTOM_ICON_DATA: &[(CustomIcon, &[u8])] = &[
    (CustomIcon::Multihit, MULTIHIT),
    (CustomIcon::Kamikaze, KAMIKAZE),
    (CustomIcon::BossWave, BOSS_WAVE),
    (CustomIcon::Dojo, DOJO),
    (CustomIcon::StarredAlien, STARRED_ALIEN),
    (CustomIcon::Burrow, BURROW),
    (CustomIcon::Revive, REVIVE),
    (CustomIcon::BehemothDodge, BEHEMOTH_DODGE),
    (CustomIcon::Stop, STOP),
    (CustomIcon::DeathTimer, DEATH_TIMER),
    (CustomIcon::God, GOD),
    (CustomIcon::Unknown, UNKNOWN),
];