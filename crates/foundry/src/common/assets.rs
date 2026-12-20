use crate::systems::combat::CustomIcon;

pub const MULTIHIT: &[u8] = include_bytes!("../../assets/multihit.png");
pub const KAMIKAZE: &[u8] = include_bytes!("../../assets/kamikaze.png");
pub const BOSS_WAVE: &[u8] = include_bytes!("../../assets/boss_wave_immune.png");
pub const DOJO: &[u8] = include_bytes!("../../assets/dojo.png");
pub const STARRED_ALIEN: &[u8] = include_bytes!("../../assets/starred_alien.png");
pub const BURROW: &[u8] = include_bytes!("../../assets/burrow.png");
pub const REVIVE: &[u8] = include_bytes!("../../assets/revive.png");
pub const BEHEMOTH_DODGE: &[u8] = include_bytes!("../../assets/behemoth_dodge.png");
pub const UDI_F: &[u8] = include_bytes!("../../assets/udi_f.png");
pub const UNI_NORMAL: &[u8] = include_bytes!("../../assets/uni_normal.png");
pub const UNI_EVOLVED: &[u8] = include_bytes!("../../assets/uni_evolved.png");
pub const UNI_TRUE: &[u8] = include_bytes!("../../assets/uni_true.png");
pub const UNI_ULTRA: &[u8] = include_bytes!("../../assets/uni_ultra.png");
pub const UNI_FRAME: &[u8] = include_bytes!("../../assets/uni_frame.png");
pub const UDI_NORMAL: &[u8] = include_bytes!("../../assets/udi_normal.png");
pub const UDI_EVOLVED: &[u8] = include_bytes!("../../assets/udi_evolved.png");
pub const UDI_TRUE: &[u8] = include_bytes!("../../assets/udi_true.png");
pub const UDI_ULTRA: &[u8] = include_bytes!("../../assets/udi_ultra.png");
pub const STOP: &[u8] = include_bytes!("../../assets/stop_attack.png");
pub const DEATH_TIMER: &[u8] = include_bytes!("../../assets/death_timer.png");
pub const GOD: &[u8] = include_bytes!("../../assets/god.png");
pub const UNKNOWN: &[u8] = include_bytes!("../../assets/unknown.png");

pub const ICON: &[u8] = include_bytes!("../../assets/icon.ico");
pub const FONT_JP: &[u8] = include_bytes!("../../fonts/NotoSansJP-Regular.ttf");
pub const FONT_KR: &[u8] = include_bytes!("../../fonts/NotoSansKR-Regular.ttf");
pub const FONT_TC: &[u8] = include_bytes!("../../fonts/NotoSansTC-Regular.ttf");
pub const FONT_TH: &[u8] = include_bytes!("../../fonts/NotoSansThai-Regular.ttf");
pub const FONT_SYMBOLS: &[u8] = include_bytes!("../../fonts/Miscellaneous-Symbols.ttf");
pub const FONT_LATIN_BOLD: &[u8] = include_bytes!("../../fonts/Roboto-Bold.ttf");
pub const FONT_JP_BOLD: &[u8] = include_bytes!("../../fonts/NotoSansJP-Bold.otf");
pub const FONT_KR_BOLD: &[u8] = include_bytes!("../../fonts/NotoSansKR-Bold.otf");
pub const FONT_TC_BOLD: &[u8] = include_bytes!("../../fonts/NotoSansTC-Bold.otf");
pub const FONT_TH_BOLD: &[u8] = include_bytes!("../../fonts/NotoSansThai-Bold.ttf");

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