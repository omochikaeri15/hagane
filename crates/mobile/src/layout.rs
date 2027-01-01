use std::sync::OnceLock;

use ab_glyph::{Font, FontRef, PxScale, ScaleFont};
use slint::ComponentHandle;

use foundry::common::layout::ruler::{Face, Leading, Ruler, Sizing};
use foundry::common::{assets, layout::{self, fit}};
use foundry::systems::combat::Mark;

use crate::{AppWindow, Theme};

pub(crate) const RULER: Ruler = Ruler::DESKTOP.led(Leading::Natural);

const TYPE: Ruler = RULER.sized(Sizing::Rise);
const NAME_WRAP: f32 = 120.0;

pub(crate) const fn px(value: f32) -> f32 {
    RULER.px(value)
}

pub(crate) fn dress(window: &AppWindow) {
    let theme = window.global::<Theme>();

    theme.set_text_size(px(layout::TEXT_SIZE));
    theme.set_radius_sm(px(layout::RADIUS_SM));
    theme.set_radius_md(px(layout::RADIUS_MD));
    theme.set_radius_lg(px(layout::RADIUS_LG));
    theme.set_sidebar_width(px(layout::SIDEBAR_WIDTH));
    theme.set_sidebar_padding(px(layout::SIDEBAR_PADDING));
    theme.set_sidebar_radius(px(layout::SIDEBAR_RADIUS));
    theme.set_tab_height(px(layout::TAB_HEIGHT));
    theme.set_tab_spacing(px(layout::TAB_SPACING));
    theme.set_tab_text(px(layout::TAB_TEXT_SIZE));
    theme.set_tab_rule_height(px(layout::TAB_RULE_HEIGHT));
    theme.set_tab_rule_gap(px(layout::TAB_RULE_GAP));
    theme.set_toast_overhang(px(layout::TOAST_OVERHANG));
    theme.set_icon_width(px(layout::ICON_WIDTH));
    theme.set_icon_height(px(layout::ICON_HEIGHT));
    theme.set_name_gap(px(layout::NAME_GAP));
    theme.set_id_size(px(layout::ID_SIZE));
    theme.set_id_drop(px(layout::ID_DROP));
    theme.set_id_rest(px(layout::ID_REST));
    theme.set_rule_gap(px(layout::RULE_GAP));
    theme.set_crown_width(px(layout::CROWN_WIDTH));
    theme.set_crown_height(px(layout::CROWN_HEIGHT));
    theme.set_crown_gap(px(layout::CROWN_GAP));
    theme.set_crown_text(px(layout::CROWN_TEXT_SIZE));
    theme.set_cell_width(px(layout::CELL_WIDTH));
    theme.set_cell_height(px(layout::CELL_HEIGHT));
    theme.set_cell_gap(px(layout::CELL_GAP));
    theme.set_cell_border(px(layout::CELL_BORDER));
    theme.set_cell_text(px(layout::CELL_TEXT_SIZE));
    theme.set_player_width(px(layout::PLAYER_WIDTH));
    theme.set_player_height(px(layout::PLAYER_HEIGHT));
    theme.set_player_button(px(layout::PLAYER_BUTTON_WIDTH));
    theme.set_player_volume(px(layout::PLAYER_VOLUME_WIDTH));
    theme.set_player_time_width(px(layout::PLAYER_TIME_WIDTH));
    theme.set_player_gap(px(layout::PLAYER_GAP));
    theme.set_player_padding(px(layout::PLAYER_PADDING));
    theme.set_player_glyph(px(layout::PLAYER_GLYPH_SIZE));
    theme.set_player_text(px(layout::PLAYER_TEXT_SIZE));
    theme.set_player_time(px(layout::PLAYER_TIME_SIZE));
    theme.set_player_time_line(px(layout::PLAYER_TIME_LINE));
    theme.set_player_time_pad_x(px(layout::PLAYER_TIME_PAD_X));
    theme.set_player_time_pad_y(px(layout::PLAYER_TIME_PAD_Y));
    theme.set_player_scrub_gap(px(layout::PLAYER_SCRUB_GAP));
    theme.set_player_loop(px(layout::PLAYER_LOOP_SIZE));
    theme.set_badge_height(px(layout::BADGE_HEIGHT));
    theme.set_badge_text(px(layout::BADGE_TEXT_SIZE));
    theme.set_badge_pad(px(layout::BADGE_PAD));
    theme.set_badge_edge(px(layout::BADGE_EDGE));
    theme.set_badge_inset(px(layout::BADGE_INSET));
    theme.set_badge_shade(layout::BADGE_SHADE);
    theme.set_badge_gap(px(layout::BADGE_GAP));
    theme.set_cell_input(px(layout::CELL_INPUT_SIZE));
    theme.set_header_cell(RULER.tall(layout::ORB_TITLE_SIZE, Face::PLEX, 1.0) + px(layout::ORB_GAP) + px(layout::ORB_TILE));
    theme.set_orb_room(px(layout::ORB_ROOM));
    theme.set_orb_tile(px(layout::ORB_TILE));
    theme.set_orb_step(px(layout::ORB_STEP));
    theme.set_orb_rim(px(layout::ORB_RIM));
    theme.set_orb_size(px(layout::ORB_SIZE));
    theme.set_orb_gap(px(layout::ORB_GAP));
    theme.set_orb_title(px(layout::ORB_TITLE_SIZE));
    theme.set_orb_plus(px(layout::ORB_PLUS_SIZE));

    if let Some((tone, _)) = Mark::Hit.tones() {
        theme.set_orb_lit(slint::Color::from_argb_u8(tone[3], tone[0], tone[1], tone[2]));
    }
    theme.set_orb_tag(px(layout::ORB_TAG_SIZE));
    theme.set_orb_tag_width(px(layout::ORB_TAG_WIDTH));
    theme.set_orb_tag_height(px(layout::ORB_TAG_HEIGHT));
    theme.set_raised_shrink(px(layout::RAISED_SHRINK));
    theme.set_raised_alpha(layout::RAISED_ALPHA);
    theme.set_ability_icon(px(layout::ABILITY_ICON));
    theme.set_ability_gap(px(layout::ABILITY_GAP));
    theme.set_table_lead(px(layout::TABLE_LEAD));
    theme.set_table_gap(px(layout::TABLE_GAP));
}

fn faces() -> &'static [FontRef<'static>] {
    static FACES: OnceLock<Vec<FontRef<'static>>> = OnceLock::new();

    FACES.get_or_init(|| {
        [assets::FONT_LATIN_STRONG, assets::FONT_JP_BOLD, assets::FONT_KR_BOLD, assets::FONT_TC_BOLD, assets::FONT_TH_BOLD]
            .into_iter()
            .filter_map(|bytes| FontRef::try_from_slice(bytes).ok())
            .collect()
    })
}

fn advance(glyph: char, size: f32) -> f32 {
    faces().iter().find(|font| font.glyph_id(glyph).0 != 0).map_or(size, |font| {
        let rise = font.height_unscaled();
        let face = Face::new(font.ascent_unscaled(), font.descent_unscaled(), font.line_gap_unscaled(), font.units_per_em().unwrap_or(rise));

        font.as_scaled(PxScale::from(TYPE.pt(size, face))).h_advance(font.glyph_id(glyph))
    })
}

pub(crate) fn name(content: &str) -> (String, f32) {
    let fitted = fit::name(content, NAME_WRAP, |text, size| fit::shape(text, NAME_WRAP, |glyph| advance(glyph, size)));
    let lines = fit::wrapped(&fitted.text, NAME_WRAP, |glyph| advance(glyph, fitted.size));

    (lines.join("\n"), fitted.size)
}

#[cfg(test)]
mod tests {
    use foundry::common::layout::NAME_LARGEST;

    use super::name;

    // Ten kana are two full lines of five at the largest size; one more has to
    // give up a little size, but nowhere near what a single line would cost.
    #[test]
    fn a_japanese_name_takes_two_lines_before_it_shrinks() {
        let ten = "\u{30cd}\u{30b3}".repeat(5);
        let eleven = format!("{ten}\u{30cd}");

        assert_eq!(name(&ten), ("\u{30cd}\u{30b3}\u{30cd}\u{30b3}\u{30cd}\n\u{30b3}\u{30cd}\u{30b3}\u{30cd}\u{30b3}".to_owned(), NAME_LARGEST));
        assert!(name(&eleven).1 < NAME_LARGEST);
        assert!(name(&eleven).1 > 16.0);
    }

    // The old measure read every width a sixth too narrow, so a name it called a fit
    // ran out of its box and ended in dots. A real width shrinks it onto its one line.
    #[test]
    fn a_lone_english_word_shrinks_to_one_line_and_keeps_every_letter() {
        let (text, size) = name("Ragnarokssssssssssssss");

        assert_eq!(text, "Ragnarokssssssssssssss");
        assert!(size < 16.0);
    }

    #[test]
    fn two_words_wrap_at_the_space() {
        assert_eq!(name("Tathagata Cat"), ("Tathagata\nCat".to_owned(), NAME_LARGEST));
    }
}
