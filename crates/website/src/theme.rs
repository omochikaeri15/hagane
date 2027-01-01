use std::fmt::Write;

use dioxus::prelude::*;

use foundry::common::layout;
use foundry::common::layout::ruler::Ruler;

pub(crate) const RULER: Ruler = Ruler::DESKTOP;

pub(crate) const fn px(value: f32) -> f32 {
    RULER.px(value)
}

pub const RADIUS_SM: f32 = px(layout::RADIUS_SM);
pub const RADIUS_MD: f32 = px(layout::RADIUS_MD);
pub const RADIUS_LG: f32 = px(layout::RADIUS_LG);
const CONTROLS_PANEL_SHADE: f32 = 0.15;
const CONTROLS_PANEL_ALPHA: f32 = 160.0 / 255.0;
const VIEWER_SHADE: f32 = 0.6;
const POPUP_CHROME_SHADE: f32 = 0.7;
const MENU_SHADE: f32 = 0.35;
pub const WEAK_TEXT_ALPHA: f32 = 0.4;
pub const TEXT_SIZE: f32 = px(layout::TEXT_SIZE);

pub const SIDEBAR_WIDTH: f32 = px(layout::SIDEBAR_WIDTH);
pub const SIDEBAR_PADDING: f32 = px(layout::SIDEBAR_PADDING);
pub const SIDEBAR_BAR_WIDTH: f32 = px(layout::SIDEBAR_BAR_WIDTH);
pub const SIDEBAR_BAR_MARGIN: f32 = px(layout::SIDEBAR_BAR_MARGIN);
pub const TAB_TEXT_SIZE: f32 = px(layout::TAB_TEXT_SIZE);
pub const TAB_HEIGHT: f32 = px(layout::TAB_HEIGHT);
pub const TAB_SPACING: f32 = px(layout::TAB_SPACING);
pub const NAV_TOGGLE_SIZE: f32 = px(layout::NAV_TOGGLE_SIZE);
pub const NAV_TOGGLE_TOP: f32 = px(layout::NAV_TOGGLE_TOP);
pub const NAV_TOGGLE_RIGHT: f32 = px(layout::NAV_TOGGLE_RIGHT);
pub const SLIDE_MS: u32 = 260;
pub const TOAST_OVERHANG: f32 = px(layout::TOAST_OVERHANG);

const GLASS: f32 = 0.95;
const SIDEBAR_RADIUS: f32 = px(layout::SIDEBAR_RADIUS);
const SIDEBAR_SHADE: f32 = 0.35;
const SIDEBAR_BORDER_SHADE: f32 = 0.6;
const DISABLED_BUTTON_SHADE: f32 = 0.6;
const OUTLINED_SHADE: f32 = 0.78;
const OUTLINED_ALPHA: f32 = 0.35;
const DARK_PANEL_SHADE: f32 = 0.62;
const WORKSPACE_SHADE: f32 = 0.78;
const WORKSPACE_OUTLINE: f32 = 0.28;
const WORKSPACE_HEADER_SHADE: f32 = 0.5;
const CARD_SHADE: f32 = 0.15;
const CARD_ALPHA: f32 = 0.92;
const CARD_MUTED_ALPHA: f32 = 0.4;
const CARD_TINT_SHADE: f32 = 0.55;
const CARD_TINT_ALPHA: f32 = 0.5;
const CARD_PRIMARY_EDGE: f32 = 0.35;
const CARD_OUTLINE_LIGHTEN: f32 = 0.4;
const INPUT_SHADE: f32 = 0.5;
const HOVER_ALPHA: f32 = 0.8;
const LIST_HOVER_ALPHA: f32 = 0.15;
const PROGRESS_TRACK_SHADE: f32 = 0.55;
const TABLE_HEADER_SHADE: f32 = 0.55;
const TABLE_ROW_SHADE: f32 = 0.8;
const CONSOLE_BORDER_SHADE: f32 = 0.25;
const CONSOLE_BACKGROUND_SHADE: f32 = 0.4;
const HINT_BANNER_ALPHA: f32 = 160.0 / 255.0;
const HINT_BANNER_SHADE: f32 = 0.15;
const INFO_BORDER_LIGHTEN: f32 = 0.25;
const NOTICE_ALPHA: f32 = 220.0 / 255.0;
const TOGGLE_KNOB_HOVER_ALPHA: f32 = 0.5;

static SYMBOLS: Asset = asset!("/assets/fonts/Miscellaneous-Symbols.ttf");
pub static LATIN: Asset = asset!("/assets/fonts/IBMPlexSans-Regular.ttf");
pub static LATIN_BOLD: Asset = asset!("/assets/fonts/IBMPlexSans-Bold.ttf");
pub static NOTO_JP: Asset = asset!("/assets/fonts/NotoSansJP-Regular.ttf");
pub static NOTO_KR: Asset = asset!("/assets/fonts/NotoSansKR-Regular.ttf");
pub static NOTO_TC: Asset = asset!("/assets/fonts/NotoSansTC-Regular.ttf");
pub static NOTO_TH: Asset = asset!("/assets/fonts/NotoSansThai-Regular.ttf");
pub const BOLD_FONT: usize = 1;
pub const SYMBOL_FONT: usize = 5;
pub(crate) const TRIANGLE_LEAD: f32 = 0.107;
pub(crate) const TRIANGLE_MIDDLE: f32 = 0.301;
pub(crate) const TRIANGLE_REACH: f32 = 0.194;
pub(crate) const TRIANGLE_ROW: f32 = 6.0 / 7.0;
pub(crate) const TRIANGLE_GAP: f32 = 0.125;
pub static GAME_FONTS: [Asset; 6] = [
    asset!("/assets/fonts/Roboto-Bold.ttf"),
    asset!("/assets/fonts/NotoSansJP-Bold.otf"),
    asset!("/assets/fonts/NotoSansKR-Bold.otf"),
    asset!("/assets/fonts/NotoSansTC-Bold.otf"),
    asset!("/assets/fonts/NotoSansThai-Bold.ttf"),
    asset!("/assets/fonts/Miscellaneous-Symbols.ttf"),
];
const STRONG_FACES: [(usize, &str); 4] = [(1, "opentype"), (2, "opentype"), (3, "opentype"), (4, "truetype")];
const STRONG_SUFFIX: &str = "Bold";
pub const FONT_FACES: [(&str, &Asset, &str); 4] = [
    ("Noto Sans JP", &NOTO_JP, "U+3000-30FF, U+3190-319F, U+31F0-31FF, U+3200-33FF, U+3400-4DBF, U+4E00-9FFF, U+F900-FAFF, U+FE30-FE4F, U+FF00-FFEF, U+20000-2FA1F"),
    ("Noto Sans KR", &NOTO_KR, "U+1100-11FF, U+3000-303F, U+3130-318F, U+3200-32FF, U+3400-4DBF, U+4E00-9FFF, U+A960-A97F, U+AC00-D7AF, U+D7B0-D7FF, U+F900-FAFF, U+FF00-FFEF"),
    ("Noto Sans TC", &NOTO_TC, "U+2E80-2FDF, U+3000-303F, U+3100-312F, U+31A0-31BF, U+3200-33FF, U+3400-4DBF, U+4E00-9FFF, U+F900-FAFF, U+FE30-FE4F, U+FF00-FFEF, U+20000-2FA1F"),
    ("Noto Sans Thai", &NOTO_TH, "U+0E00-0E7F"),
];
pub static THEME: Asset = asset!("/assets/theme.css", AssetOptions::css().with_static_head(true));

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum AppTheme {
    Light,
    #[default]
    Dark,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Rgb {
    r: u8,
    g: u8,
    b: u8,
}

pub struct Palette {
    pub background: Rgb,
    pub text: Rgb,
    pub primary: Rgb,
    pub success: Rgb,
    pub warning: Rgb,
    pub danger: Rgb,
    pub weakest: Rgb,
    pub weaker: Rgb,
    pub weak: Rgb,
    pub strong: Rgb,
    pub stronger: Rgb,
    pub strongest: Rgb,
    pub primary_weak: Rgb,
    pub primary_strong: Rgb,
    pub primary_text: Rgb,
    pub secondary: Rgb,
    pub stat_header: Rgb,
    pub stat_value: Rgb,
    pub stat_border: Rgb,
}

impl Rgb {
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    pub fn css(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
    }

    pub fn alpha(self, alpha: f32) -> String {
        format!("rgba({}, {}, {}, {:.3})", self.r, self.g, self.b, alpha)
    }

    pub fn channels(self) -> [f32; 3] {
        [f32::from(self.r) / 255.0, f32::from(self.g) / 255.0, f32::from(self.b) / 255.0]
    }

    pub fn shade(self, factor: f32) -> Self {
        self.map(|c| c * factor)
    }

    pub fn darken(self, factor: f32) -> Self {
        self.map(|c| c * (1.0 - factor))
    }

    pub fn lighten(self, factor: f32) -> Self {
        self.map(|c| c + (1.0 - c) * factor)
    }

    fn map(self, f: impl Fn(f32) -> f32) -> Self {
        let channel = |c: u8| (f(f32::from(c) / 255.0).clamp(0.0, 1.0) * 255.0).round() as u8;

        Self { r: channel(self.r), g: channel(self.g), b: channel(self.b) }
    }
}

impl AppTheme {
    pub const ALL: [Self; 2] = [Self::Light, Self::Dark];

    pub fn key(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|theme| theme.key() == key)
    }

    pub const fn palette(self) -> Palette {
        match self {
            Self::Light => Palette {
                background: Rgb::new(245, 245, 245),
                text: Rgb::new(25, 25, 25),
                primary: Rgb::new(31, 106, 165),
                success: Rgb::new(30, 130, 80),
                warning: Rgb::new(180, 130, 20),
                danger: Rgb::new(190, 40, 40),
                weakest: Rgb::new(0xeb, 0xeb, 0xeb),
                weaker: Rgb::new(0xde, 0xde, 0xde),
                weak: Rgb::new(0xd4, 0xd4, 0xd4),
                strong: Rgb::new(0xc4, 0xc4, 0xc4),
                stronger: Rgb::new(0xbc, 0xbc, 0xbc),
                strongest: Rgb::new(0xb4, 0xb4, 0xb4),
                primary_weak: Rgb::new(0xa4, 0xb3, 0xca),
                primary_strong: Rgb::new(0x00, 0x88, 0xdf),
                primary_text: Rgb::new(0xf9, 0xfa, 0xfb),
                secondary: Rgb::new(0x90, 0x90, 0x90),
                stat_header: Rgb::new(0xdb, 0xdb, 0xdb),
                stat_value: Rgb::new(0xff, 0xff, 0xff),
                stat_border: Rgb::new(0xee, 0xee, 0xee),
            },
            Self::Dark => Palette {
                background: Rgb::new(33, 33, 33),
                text: Rgb::new(230, 230, 230),
                primary: Rgb::new(31, 106, 165),
                success: Rgb::new(46, 160, 90),
                warning: Rgb::new(210, 180, 60),
                danger: Rgb::new(210, 60, 60),
                weakest: Rgb::new(0x28, 0x28, 0x28),
                weaker: Rgb::new(0x32, 0x32, 0x32),
                weak: Rgb::new(0x3a, 0x3a, 0x3a),
                strong: Rgb::new(0x47, 0x47, 0x47),
                stronger: Rgb::new(0x4e, 0x4e, 0x4e),
                strongest: Rgb::new(0x55, 0x55, 0x55),
                primary_weak: Rgb::new(0x20, 0x56, 0x84),
                primary_strong: Rgb::new(0x00, 0x88, 0xdf),
                primary_text: Rgb::new(0xf9, 0xfa, 0xfb),
                secondary: Rgb::new(0x84, 0x84, 0x84),
                stat_header: Rgb::new(0x0f, 0x0f, 0x0f),
                stat_value: Rgb::new(0x3a, 0x3a, 0x3a),
                stat_border: Rgb::new(0x2a, 0x2a, 0x2a),
            },
        }
    }

    pub fn class(self) -> String {
        format!("{CLASS_PREFIX}{}", self.key())
    }
}

pub const CLASS_PREFIX: &str = "theme-";

fn variables(theme: AppTheme) -> String {
    let p = theme.palette();
    let workspace = p.background.shade(WORKSPACE_SHADE);
    let card = p.background.shade(CARD_SHADE);
    let pairs = [
        ("bg", p.background.css()),
        ("text", p.text.css()),
        ("primary", p.primary.css()),
        ("success", p.success.css()),
        ("warning", p.warning.css()),
        ("danger", p.danger.css()),
        ("bg-weakest", p.weakest.css()),
        ("bg-weaker", p.weaker.css()),
        ("bg-weak", p.weak.css()),
        ("bg-strong", p.strong.css()),
        ("bg-stronger", p.stronger.css()),
        ("bg-strongest", p.strongest.css()),
        ("primary-weak", p.primary_weak.css()),
        ("primary-strong", p.primary_strong.css()),
        ("primary-text", p.primary_text.css()),
        ("secondary", p.secondary.css()),
        ("weak-text", p.text.alpha(WEAK_TEXT_ALPHA)),
        ("primary-hover", p.primary.alpha(HOVER_ALPHA)),
        ("success-hover", p.success.alpha(HOVER_ALPHA)),
        ("warning-hover", p.warning.alpha(HOVER_ALPHA)),
        ("danger-hover", p.danger.alpha(HOVER_ALPHA)),
        ("sidebar-bg", p.background.shade(SIDEBAR_SHADE).alpha(GLASS)),
        ("sidebar-border", p.background.shade(SIDEBAR_BORDER_SHADE).css()),
        ("outlined-bg", p.background.shade(OUTLINED_SHADE).css()),
        ("outlined-border", p.text.alpha(OUTLINED_ALPHA)),
        ("dark-panel", p.background.shade(DARK_PANEL_SHADE).css()),
        ("workspace-bg", workspace.css()),
        ("workspace-border", workspace.lighten(WORKSPACE_OUTLINE).css()),
        ("workspace-header", p.background.shade(WORKSPACE_HEADER_SHADE).css()),
        ("card-bg", card.alpha(CARD_ALPHA)),
        ("card-muted", card.alpha(CARD_ALPHA * CARD_MUTED_ALPHA)),
        ("card-danger", p.danger.darken(CARD_TINT_SHADE).alpha(CARD_TINT_ALPHA)),
        ("card-primary-border", p.primary.darken(CARD_PRIMARY_EDGE).css()),
        ("outline", p.background.lighten(CARD_OUTLINE_LIGHTEN).css()),
        ("disabled-bg", p.weak.shade(DISABLED_BUTTON_SHADE).css()),
        ("input-bg", p.background.shade(INPUT_SHADE).css()),
        ("list-hover", p.text.alpha(LIST_HOVER_ALPHA)),
        ("progress-track", p.background.shade(PROGRESS_TRACK_SHADE).css()),
        ("table-header", p.background.shade(TABLE_HEADER_SHADE).css()),
        ("table-row", p.background.shade(TABLE_ROW_SHADE).css()),
        ("console-border", p.background.shade(CONSOLE_BORDER_SHADE).css()),
        ("console-bg", p.background.shade(CONSOLE_BACKGROUND_SHADE).css()),
        ("hint-bg", p.background.shade(HINT_BANNER_SHADE).alpha(HINT_BANNER_ALPHA)),
        ("info-border", p.strong.lighten(INFO_BORDER_LIGHTEN).css()),
        ("notice-bg", Rgb::new(0, 0, 0).alpha(NOTICE_ALPHA)),
        ("toggle-knob-hover", p.primary_text.alpha(TOGGLE_KNOB_HOVER_ALPHA)),
        ("stat-header", p.stat_header.css()),
        ("stat-value", p.stat_value.css()),
        ("stat-border", p.stat_border.css()),
        ("controls-bg", p.background.shade(CONTROLS_PANEL_SHADE).alpha(CONTROLS_PANEL_ALPHA)),
        ("viewer-missing", p.background.shade(VIEWER_SHADE).css()),
        ("popup-chrome", p.background.shade(POPUP_CHROME_SHADE).css()),
        ("menu-bg", p.background.darken(MENU_SHADE).css()),
    ];
    let mut block = format!(".{} {{\n", theme.class());

    for (name, value) in pairs {
        let _ = writeln!(block, "  --{name}: {value};");
    }

    block.push_str("}\n");
    block
}

const RESTING: &str = "html, body { overflow: hidden; }
.viewport-probe { position: fixed; inset: 0; visibility: hidden; pointer-events: none; }
.layout-probe { position: absolute; top: 0; left: 0; width: 1px; height: 1px; visibility: hidden; pointer-events: none; }
.touch-probe { position: fixed; top: 0; left: 0; width: 1px; height: 1px; visibility: hidden; pointer-events: none; }
@media (pointer: coarse) { .touch-probe { width: 2px; } }
.toast-slot { position: absolute; top: 0; left: 0; right: 0; display: flex; justify-content: center; overflow: hidden; pointer-events: none; z-index: 30; }
.toast { pointer-events: auto; text-align: center; font-size: 13px; padding: calc(var(--toast-overhang) + 7px) 7px 7px; margin-top: calc(-1 * var(--toast-overhang)); transition: transform var(--slide-ms) ease-out; }
.toast.hidden { transform: translateY(-100%); }
";

pub fn stylesheet() -> String {
    let mut css = String::new();
    let resting = AppTheme::default().palette().background.css();

    let _ = writeln!(css, "html, body {{ background: {resting}; }}");

    for theme in AppTheme::ALL {
        css.push_str(&variables(theme));

        let _ = writeln!(css, "html:has(.{class}), html:has(.{class}) body {{ background: {}; }}", theme.palette().background.css(), class = theme.class());
    }

    let _ = writeln!(css, "@font-face {{ font-family: \"Miscellaneous-Symbols\"; src: url(\"{SYMBOLS}\") format(\"truetype\"); font-display: block; }}");
    let _ = writeln!(css, "@font-face {{ font-family: \"IBM Plex Sans\"; src: url(\"{LATIN}\") format(\"truetype\"); font-weight: 400; font-display: block; }}");
    let _ = writeln!(css, "@font-face {{ font-family: \"IBM Plex Sans\"; src: url(\"{LATIN_BOLD}\") format(\"truetype\"); font-weight: 700; font-display: block; }}");

    for ((family, face, range), (strong, format)) in FONT_FACES.into_iter().zip(STRONG_FACES) {
        let _ = writeln!(css, "@font-face {{ font-family: \"{family}\"; src: url(\"{face}\") format(\"truetype\"); font-weight: 400; font-display: swap; unicode-range: {range}; }}");
        let _ = writeln!(css, "@font-face {{ font-family: \"{family} {STRONG_SUFFIX}\"; src: url(\"{}\") format(\"{format}\"); font-weight: 700; font-display: swap; unicode-range: {range}; }}", GAME_FONTS[strong]);
    }
    let _ = writeln!(css, ":root {{");

    let tokens: [(&str, String); 88] = [
        ("text-size", format!("{TEXT_SIZE}px")),
        ("radius-sm", format!("{RADIUS_SM}px")),
        ("radius-md", format!("{RADIUS_MD}px")),
        ("radius-lg", format!("{RADIUS_LG}px")),
        ("sidebar-width", format!("{SIDEBAR_WIDTH}px")),
        ("sidebar-padding", format!("{SIDEBAR_PADDING}px")),
        ("sidebar-radius", format!("{SIDEBAR_RADIUS}px")),
        ("sidebar-bar", format!("{SIDEBAR_BAR_WIDTH}px")),
        ("sidebar-bar-margin", format!("{SIDEBAR_BAR_MARGIN}px")),
        ("tab-text", format!("{TAB_TEXT_SIZE}px")),
        ("tab-height", format!("{TAB_HEIGHT}px")),
        ("tab-spacing", format!("{TAB_SPACING}px")),
        ("tab-rule-height", format!("{}px", px(layout::TAB_RULE_HEIGHT))),
        ("tab-rule-gap", format!("{}px", px(layout::TAB_RULE_GAP))),
        ("badge-height", format!("{}px", px(layout::BADGE_HEIGHT))),
        ("badge-text", format!("{}px", px(layout::BADGE_TEXT_SIZE))),
        ("badge-pad", format!("{}px", px(layout::BADGE_PAD))),
        ("badge-edge", format!("{}px", px(layout::BADGE_EDGE))),
        ("badge-shade", format!("{}%", layout::BADGE_SHADE * 100.0)),
        ("badge-gap", format!("{}px", px(layout::BADGE_GAP))),
        ("badge-inset", format!("{}px", px(layout::BADGE_INSET))),
        ("cell-input", format!("{}px", px(layout::CELL_INPUT_SIZE))),
        ("id-size", format!("{}px", px(layout::ID_SIZE))),
        ("id-drop", format!("{}px", px(layout::ID_DROP))),
        ("id-rest", format!("{}px", px(layout::ID_REST))),
        ("identity-lead", format!("{}px", px(layout::IDENTITY_LEAD))),
        ("orb-room", format!("{}px", px(layout::ORB_ROOM))),
        ("orb-tile", format!("{}px", px(layout::ORB_TILE))),
        ("orb-rim", format!("{}px", px(layout::ORB_RIM))),
        ("orb-gap", format!("{}px", px(layout::ORB_GAP))),
        ("orb-title", format!("{}px", px(layout::ORB_TITLE_SIZE))),
        ("orb-plus", format!("{}px", px(layout::ORB_PLUS_SIZE))),
        ("orb-tag", format!("{}px", px(layout::ORB_TAG_SIZE))),
        ("orb-tag-width", format!("{}px", px(layout::ORB_TAG_WIDTH))),
        ("orb-tag-height", format!("{}px", px(layout::ORB_TAG_HEIGHT))),
        ("nav-toggle", format!("{NAV_TOGGLE_SIZE}px")),
        ("nav-toggle-top", format!("{NAV_TOGGLE_TOP}px")),
        ("nav-toggle-right", format!("{NAV_TOGGLE_RIGHT}px")),
        ("slide-ms", format!("{SLIDE_MS}ms")),
        ("toast-overhang", format!("{TOAST_OVERHANG}px")),
        ("icon-width", format!("{}px", px(layout::ICON_WIDTH))),
        ("icon-height", format!("{}px", px(layout::ICON_HEIGHT))),
        ("header-gap", format!("{}px", px(layout::HEADER_GAP))),
        ("name-gap", format!("{}px", px(layout::NAME_GAP))),
        ("rule-gap", format!("{}px", px(layout::RULE_GAP))),
        ("crown-width", format!("{}px", px(layout::CROWN_WIDTH))),
        ("crown-height", format!("{}px", px(layout::CROWN_HEIGHT))),
        ("crown-gap", format!("{}px", px(layout::CROWN_GAP))),
        ("crown-text", format!("{}px", px(layout::CROWN_TEXT_SIZE))),
        ("cell-width", format!("{}px", px(layout::CELL_WIDTH))),
        ("cell-height", format!("{}px", px(layout::CELL_HEIGHT))),
        ("cell-gap", format!("{}px", px(layout::CELL_GAP))),
        ("cell-border", format!("{}px", px(layout::CELL_BORDER))),
        ("cell-text", format!("{}px", px(layout::CELL_TEXT_SIZE))),
        ("raised-gap", format!("{}px", px(layout::RAISED_GAP))),
        ("raised-alpha", format!("{}", layout::RAISED_ALPHA)),
        ("ability-gap", format!("{}px", px(layout::ABILITY_GAP))),
        ("table-lead", format!("{}px", px(layout::TABLE_LEAD))),
        ("table-gap", format!("{}px", px(layout::TABLE_GAP))),
        ("gallery-gap", format!("{}px", px(layout::GALLERY_GAP))),
        ("gallery-pad", format!("{}px", px(layout::GALLERY_PADDING))),
        ("gallery-radius", format!("{}px", px(layout::GALLERY_RADIUS))),
        ("gallery-ring", format!("{}px", px(layout::GALLERY_RING))),
        ("gallery-tag-inset", format!("{}px", px(layout::GALLERY_TAG_INSET))),
        ("gallery-tag-text", format!("{}px", px(layout::GALLERY_TAG_SIZE))),
        ("backdrop-width", format!("{}px", px(layout::GALLERY_BACKGROUND_WIDTH))),
        ("backdrop-height", format!("{}px", px(layout::GALLERY_BACKGROUND_HEIGHT))),
        ("castle-width", format!("{}px", px(layout::GALLERY_CASTLE_WIDTH))),
        ("castle-height", format!("{}px", px(layout::GALLERY_CASTLE_HEIGHT))),
        ("castle-inset", format!("{}px", px(layout::GALLERY_CASTLE_INSET))),
        ("jukebox-pad", format!("{}px", px(layout::JUKEBOX_PADDING))),
        ("jukebox-row-pad", format!("{}px", px(layout::JUKEBOX_ROW_PADDING))),
        ("jukebox-row-gap", format!("{}px", px(layout::JUKEBOX_ROW_GAP))),
        ("jukebox-id-width", format!("{}px", px(layout::JUKEBOX_ID_WIDTH))),
        ("jukebox-id-text", format!("{}px", px(layout::JUKEBOX_ID_SIZE))),
        ("player-height", format!("{}px", px(layout::PLAYER_HEIGHT))),
        ("player-button", format!("{}px", px(layout::PLAYER_BUTTON_WIDTH))),
        ("player-volume", format!("{}px", px(layout::PLAYER_VOLUME_WIDTH))),
        ("player-time-width", format!("{}px", px(layout::PLAYER_TIME_WIDTH))),
        ("player-gap", format!("{}px", px(layout::PLAYER_GAP))),
        ("player-glyph", format!("{}px", px(layout::PLAYER_GLYPH_SIZE))),
        ("player-text", format!("{}px", px(layout::PLAYER_TEXT_SIZE))),
        ("player-time-text", format!("{}px", px(layout::PLAYER_TIME_SIZE))),
        ("player-time-line", format!("{}px", px(layout::PLAYER_TIME_LINE))),
        ("player-time-pad-x", format!("{}px", px(layout::PLAYER_TIME_PAD_X))),
        ("player-time-pad-y", format!("{}px", px(layout::PLAYER_TIME_PAD_Y))),
        ("player-scrub-gap", format!("{}px", px(layout::PLAYER_SCRUB_GAP))),
        ("player-loop", format!("{}px", px(layout::PLAYER_LOOP_SIZE))),
    ];

    for (name, value) in tokens {
        let _ = writeln!(css, "  --{name}: {value};");
    }

    css.push_str("}\n");
    css.push_str(RESTING);
    css
}

#[cfg(test)]
mod tests {
    use foundry::common::layout;

    use super::AppTheme;

    // theme.css reads these by name, and a name the sheet never defines
    // collapses whatever uses it without any error
    #[test]
    fn every_shared_size_the_sheet_reads_is_defined() {
        let sheet = super::stylesheet();
        let styles = include_str!("../assets/theme.css");

        for (name, value) in [
            ("tab-rule-height", layout::TAB_RULE_HEIGHT),
            ("tab-rule-gap", layout::TAB_RULE_GAP),
            ("orb-room", layout::ORB_ROOM),
            ("orb-tile", layout::ORB_TILE),
            ("orb-rim", layout::ORB_RIM),
            ("orb-gap", layout::ORB_GAP),
            ("orb-title", layout::ORB_TITLE_SIZE),
            ("orb-plus", layout::ORB_PLUS_SIZE),
            ("orb-tag", layout::ORB_TAG_SIZE),
            ("orb-tag-width", layout::ORB_TAG_WIDTH),
            ("orb-tag-height", layout::ORB_TAG_HEIGHT),
            ("icon-width", layout::ICON_WIDTH),
            ("icon-height", layout::ICON_HEIGHT),
            ("header-gap", layout::HEADER_GAP),
            ("name-gap", layout::NAME_GAP),
            ("rule-gap", layout::RULE_GAP),
            ("crown-width", layout::CROWN_WIDTH),
            ("crown-height", layout::CROWN_HEIGHT),
            ("crown-gap", layout::CROWN_GAP),
            ("crown-text", layout::CROWN_TEXT_SIZE),
            ("badge-height", layout::BADGE_HEIGHT),
            ("badge-text", layout::BADGE_TEXT_SIZE),
            ("badge-pad", layout::BADGE_PAD),
            ("badge-edge", layout::BADGE_EDGE),
            ("badge-gap", layout::BADGE_GAP),
            ("badge-inset", layout::BADGE_INSET),
            ("cell-input", layout::CELL_INPUT_SIZE),
            ("id-size", layout::ID_SIZE),
            ("id-drop", layout::ID_DROP),
            ("id-rest", layout::ID_REST),
            ("identity-lead", layout::IDENTITY_LEAD),
            ("cell-width", layout::CELL_WIDTH),
            ("cell-height", layout::CELL_HEIGHT),
            ("cell-gap", layout::CELL_GAP),
            ("cell-border", layout::CELL_BORDER),
            ("cell-text", layout::CELL_TEXT_SIZE),
            ("raised-gap", layout::RAISED_GAP),
            ("ability-gap", layout::ABILITY_GAP),
            ("table-lead", layout::TABLE_LEAD),
            ("table-gap", layout::TABLE_GAP),
            ("gallery-gap", layout::GALLERY_GAP),
            ("gallery-pad", layout::GALLERY_PADDING),
            ("gallery-radius", layout::GALLERY_RADIUS),
            ("gallery-ring", layout::GALLERY_RING),
            ("gallery-tag-inset", layout::GALLERY_TAG_INSET),
            ("gallery-tag-text", layout::GALLERY_TAG_SIZE),
            ("backdrop-width", layout::GALLERY_BACKGROUND_WIDTH),
            ("backdrop-height", layout::GALLERY_BACKGROUND_HEIGHT),
            ("castle-width", layout::GALLERY_CASTLE_WIDTH),
            ("castle-height", layout::GALLERY_CASTLE_HEIGHT),
            ("castle-inset", layout::GALLERY_CASTLE_INSET),
            ("jukebox-pad", layout::JUKEBOX_PADDING),
            ("jukebox-row-pad", layout::JUKEBOX_ROW_PADDING),
            ("jukebox-row-gap", layout::JUKEBOX_ROW_GAP),
            ("jukebox-id-width", layout::JUKEBOX_ID_WIDTH),
            ("jukebox-id-text", layout::JUKEBOX_ID_SIZE),
            ("player-height", layout::PLAYER_HEIGHT),
            ("player-button", layout::PLAYER_BUTTON_WIDTH),
            ("player-volume", layout::PLAYER_VOLUME_WIDTH),
            ("player-time-width", layout::PLAYER_TIME_WIDTH),
            ("player-gap", layout::PLAYER_GAP),
            ("player-glyph", layout::PLAYER_GLYPH_SIZE),
            ("player-text", layout::PLAYER_TEXT_SIZE),
            ("player-time-text", layout::PLAYER_TIME_SIZE),
            ("player-time-line", layout::PLAYER_TIME_LINE),
            ("player-time-pad-x", layout::PLAYER_TIME_PAD_X),
            ("player-time-pad-y", layout::PLAYER_TIME_PAD_Y),
            ("player-scrub-gap", layout::PLAYER_SCRUB_GAP),
            ("player-loop", layout::PLAYER_LOOP_SIZE),
        ] {
            assert!(sheet.contains(&format!("--{name}: {value}px;")), "--{name} is missing from the inlined sheet");
            assert!(styles.contains(&format!("var(--{name})")), "theme.css no longer reads --{name}");
        }

        assert!(sheet.contains(&format!("--raised-alpha: {};", layout::RAISED_ALPHA)));
    }

    // a link preview and a search result show the page's description, which is the About tab's own pitch
    #[test]
    fn the_page_template_describes_the_site_as_the_about_tab_does() {
        let page = include_str!("../index.html");
        let pitch = foundry::common::text::ABOUT.split_once(". ").map(|(_, pitch)| pitch).unwrap();

        assert_eq!(page.matches(&format!("content=\"{pitch}\"")).count(), 2, "both description tags carry the pitch");
    }

    // the page paints before any of the app's own styles arrive, so it has to agree with the palette
    #[test]
    fn the_page_template_starts_on_the_theme_backgrounds() {
        let page = include_str!("../index.html");

        assert!(page.contains(&format!("background:{}", AppTheme::Dark.palette().background.css())));
        assert!(page.contains(&format!("background:{}", AppTheme::Light.palette().background.css())));
        assert!(page.contains(&format!("getItem(\"{}\")===\"{}\"", crate::app::THEME_KEY, AppTheme::Light.key())));
        assert!(page.contains(&format!("rel=\"preconnect\" href=\"{}\" crossorigin", crate::worker::HOST)));
    }

    // the template boots the data worker before any Rust runs, so both sides have to use the same names
    #[test]
    fn the_page_template_starts_the_worker_the_code_expects() {
        use crate::platform::{LOGGING_KEY, LOGGING_ON};
        use crate::worker::{EARLY, HOST, INDEX_FILE, LOGGED_NAME, NAME};
        use foundry::common::files::payload::MANIFEST;

        let page = include_str!("../index.html");

        assert!(page.contains(&format!("const manifest = \"{HOST}/{MANIFEST}\";")));
        assert!(page.contains(&format!("getFileHandle(\"{INDEX_FILE}\")")));
        assert!(page.contains(&format!("self.{EARLY} = {{")));
        assert!(page.contains(&format!("window.{}=early", crate::bridge::EARLY_ENGINE)));
        assert!(page.contains(&format!("var named=\"{NAME}\";")));
        assert!(page.contains(&format!("getItem(\"{LOGGING_KEY}\")===\"{LOGGING_ON}\"){{named=\"{LOGGED_NAME}\"}}")));

        for field in ["head", "root", "index", "manifest"] {
            assert!(page.contains(&format!("\n  {field}")), "{field} is not among the early requests");
        }

        assert!(page.contains("\"const origin=\"+JSON.stringify(location.origin)"), "the worker has to be told the site's origin");

        for field in ["worker:worker", "events:[]", "failed:false"] {
            assert!(page.contains(field), "{field} is not on the early worker");
        }
    }

    // the crash popup lives in the template so it still works once the app's code is dead
    #[test]
    fn the_page_template_keeps_the_crash_popup_the_code_arms() {
        use crate::crash::{ARM, FIELDS, KEEPER, LOG, NOTE, RAISE};

        let page = include_str!("../index.html");

        assert!(page.contains(&format!("window.{KEEPER} = {{")));

        for method in [ARM, NOTE, LOG, RAISE] {
            assert!(page.contains(&format!("\n    {method}: function (")), "{method} is not on the crash keeper");
        }

        for field in FIELDS {
            assert!(page.contains(&format!("armed.{field}")), "the crash popup never reads {field}");
        }

        assert!(page.contains("\"scrim modal crash \" + themed()"), "the popup has to carry the app's theme class");
    }
}
