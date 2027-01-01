pub mod fit;
pub mod ruler;

pub const TEXT_SIZE: f32 = 16.0;

pub const RADIUS_SM: f32 = 4.0;
pub const RADIUS_MD: f32 = 6.0;
pub const RADIUS_LG: f32 = 8.0;

pub const SIDEBAR_WIDTH: f32 = 180.0;
pub const SIDEBAR_PADDING: f32 = 15.0;
pub const SIDEBAR_RADIUS: f32 = 10.0;
pub const SIDEBAR_BAR_WIDTH: f32 = 6.0;
pub const SIDEBAR_BAR_MARGIN: f32 = 4.0;

pub const TAB_TEXT_SIZE: f32 = 16.0;
pub const TAB_HEIGHT: f32 = 42.0;
pub const TAB_SPACING: f32 = 6.0;
pub const TAB_RULE_HEIGHT: f32 = 1.0;
pub const TAB_RULE_GAP: f32 = 4.0;

pub const NAV_TOGGLE_SIZE: f32 = 37.0;
pub const NAV_TOGGLE_TOP: f32 = 2.5;
pub const NAV_TOGGLE_RIGHT: f32 = 10.0;

pub const TOAST_OVERHANG: f32 = 4.0;

pub const ICON_WIDTH: f32 = 110.0;
pub const ICON_HEIGHT: f32 = 96.0;
pub const HEADER_GAP: f32 = 12.0;
pub const NAME_GAP: f32 = 8.0;
pub const RULE_GAP: f32 = 10.0;
pub const INFO_TEXT_SIZE: f32 = 11.0;
pub const HEADER_TAB_WIDTH: f32 = 65.0;
pub const HEADER_TAB_GAP: f32 = 4.0;
pub const HEADER_FORM_RUN: f32 = 4.0;
pub const IDENTITY_LEAD: f32 = HEADER_TAB_WIDTH * HEADER_FORM_RUN + HEADER_TAB_GAP * (HEADER_FORM_RUN - 1.0) - (ICON_WIDTH + NAME_GAP + NAME_WIDTH) - HEADER_GAP;
pub const ID_SIZE: f32 = 16.0;
pub const ID_DROP: f32 = 6.0;
pub const ID_REST: f32 = 2.2;

pub const NAME_WIDTH: f32 = 123.0;
pub const NAME_HEIGHT: f32 = 56.0;
pub const NAME_WRAP: f32 = 145.0;
pub const NAME_LARGEST: f32 = 22.0;
pub const NAME_SMALLEST: f32 = 8.0;
pub const NAME_STEP: f32 = 0.5;
pub const NAME_LINES: f32 = 2.0;
pub const NAME_UNBROKEN_LINES: f32 = 1.0;

pub const CROWN_WIDTH: f32 = 50.0;
pub const CROWN_HEIGHT: f32 = 30.0;
pub const CROWN_GAP: f32 = 5.0;
pub const CROWN_TEXT_SIZE: f32 = 14.0;

pub const CELL_WIDTH: f32 = 84.0;
pub const CELL_HEIGHT: f32 = 28.0;
pub const CELL_GAP: f32 = 4.0;
pub const CELL_BORDER: f32 = 2.0;
pub const CELL_TEXT_SIZE: f32 = 13.0;

pub const STAT_COLUMNS: usize = 5;
pub const ABILITY_RUN: usize = 10;
pub const ABILITY_ICON: f32 = 40.0;
pub const ABILITY_GAP: f32 = 4.0;

pub const PLAYER_WIDTH: f32 = 560.0;
pub const PLAYER_HEIGHT: f32 = 32.0;
pub const PLAYER_BUTTON_WIDTH: f32 = 36.0;
pub const PLAYER_VOLUME_WIDTH: f32 = 48.0;
pub const PLAYER_TIME_WIDTH: f32 = 36.0;
pub const PLAYER_GAP: f32 = 6.0;
pub const PLAYER_PADDING: f32 = 8.0;
pub const PLAYER_GLYPH_SIZE: f32 = 16.0;
pub const PLAYER_TEXT_SIZE: f32 = 13.0;
pub const PLAYER_TIME_SIZE: f32 = 12.0;
pub const PLAYER_TIME_LINE: f32 = 16.0;
pub const PLAYER_TIME_PAD_X: f32 = 5.0;
pub const PLAYER_TIME_PAD_Y: f32 = 2.0;
pub const PLAYER_SCRUB_GAP: f32 = 10.0;
pub const PLAYER_LOOP_SIZE: f32 = 23.0;

pub const GALLERY_GAP: f32 = 8.0;
pub const GALLERY_PADDING: f32 = 12.0;
pub const GALLERY_RADIUS: f32 = 6.0;
pub const GALLERY_RING: f32 = 2.0;
pub const GALLERY_BAR: f32 = 12.0;
pub const GALLERY_FRAME: f32 = 3.0;
pub const GALLERY_TAG_INSET: f32 = 4.0;
pub const GALLERY_TAG_SIZE: f32 = 12.0;
pub const GALLERY_HEIGHT: f32 = 440.0;
pub const GALLERY_BACKGROUND_WIDTH: f32 = 150.0;
pub const GALLERY_BACKGROUND_HEIGHT: f32 = 100.0;
pub const GALLERY_BACKGROUND_ACROSS: f32 = 3.0;
pub const GALLERY_CASTLE_WIDTH: f32 = 84.0;
pub const GALLERY_CASTLE_HEIGHT: f32 = 164.0;
pub const GALLERY_CASTLE_INSET: f32 = 2.0;
pub const GALLERY_CASTLE_ACROSS: f32 = 5.0;

pub const JUKEBOX_WIDTH: f32 = 480.0;
pub const JUKEBOX_HEIGHT: f32 = 440.0;
pub const JUKEBOX_PADDING: f32 = 12.0;
pub const JUKEBOX_ROW_PADDING: f32 = 6.0;
pub const JUKEBOX_ROW_GAP: f32 = 6.0;
pub const JUKEBOX_ID_WIDTH: f32 = 56.0;
pub const JUKEBOX_ID_SIZE: f32 = 15.0;

pub const BADGE_HEIGHT: f32 = 24.0;
pub const BADGE_TEXT_SIZE: f32 = 11.0;
pub const BADGE_PAD: f32 = 6.0;
pub const BADGE_EDGE: f32 = 1.0;
pub const BADGE_SHADE: f32 = 0.5;
pub const BADGE_GAP: f32 = 6.0;
pub const BADGE_FLOOR: f32 = 8.0;
pub const BADGE_INSET: f32 = 4.0;
pub const CELL_INPUT_SIZE: f32 = 12.0;

pub const ORB_ROOM: f32 = 100.0;
pub const ORB_TILE: f32 = 58.0;
pub const ORB_STEP: f32 = 36.0;
pub const ORB_RIM: f32 = 2.0;
pub const ORB_SHADE: f32 = 0.3;
pub const ORB_SIZE: f32 = 50.0;
pub const ORB_GAP: f32 = 4.0;
pub const ORB_TITLE_SIZE: f32 = 20.0;
pub const ORB_PLUS_SIZE: f32 = 24.0;
pub const ORB_TAG_SIZE: f32 = 12.0;
pub const ORB_TAG_WIDTH: f32 = 34.0;
pub const ORB_TAG_HEIGHT: f32 = 16.0;

pub const RAISED_SHRINK: f32 = 3.0;
pub const RAISED_GAP: f32 = 1.25;
pub const RAISED_ALPHA: f32 = 0.7;

pub const TABLE_LEAD: f32 = 11.0;
pub const TABLE_GAP: f32 = 13.0;

#[cfg(test)]
mod tests {
    use super::*;

    // Ten ability icons are exactly as wide as the five stat columns above them, so a full row never
    // widens an exported image and never wraps under the grid.
    #[test]
    fn a_full_icon_row_is_as_wide_as_the_stat_grid() {
        let icons = ABILITY_RUN as f32 * ABILITY_ICON + (ABILITY_RUN - 1) as f32 * ABILITY_GAP;
        let grid = STAT_COLUMNS as f32 * CELL_WIDTH + (STAT_COLUMNS - 1) as f32 * CELL_GAP;

        assert_eq!(icons, grid);
        assert_eq!((ABILITY_ICON.fract(), ABILITY_GAP.fract()), (0.0, 0.0), "both land on whole pixels");
    }
}
