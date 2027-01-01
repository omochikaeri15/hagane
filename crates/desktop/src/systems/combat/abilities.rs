use std::cell::RefCell;
use std::collections::HashMap;

use iced::widget::image::Handle;
use iced::widget::{button, column, container, image as iced_image, responsive, row, scrollable, tooltip, Stack};
use iced::{Alignment, Element, Length, Size};

use codex::combat::{Faction, Identity};
use foundry::common::layout;
use foundry::common::text::table::Stops;
use foundry::systems::combat::registry::{get_display_def, AbilityIcon};
use foundry::systems::combat::{AbilityGroups, AbilityItem, CustomIcon, Mark, ABILITY_X, ABILITY_Y, TRAITS_PER_ROW, TRAIT_Y};
use foundry::systems::statblock::mark_ring;

use crate::common::ability_icon;
use crate::editor;
use crate::common::{CustomAssets, SpriteSheet};
use crate::widget::{ability_spacer, fallback_icon, icons_per_row, smooth_scroll, tabled_superscript, text_with_superscript, Measure, Shades, ICON_SIZE};

pub(crate) const DESCRIPTION_TEXT_SIZE: f32 = 13.0;

const RING_SIDE: u32 = (ICON_SIZE * 2.0) as u32;

#[derive(Clone, Copy)]
pub(crate) struct ListLayout {
    pub(crate) per_row: usize,
    pub(crate) fill: bool,
}

impl ListLayout {
    pub(crate) fn width(&self) -> Length {
        if self.fill { Length::Fill } else { Length::Shrink }
    }
}

#[derive(Default)]
pub(crate) struct State {
    icons: ability_icon::Cache,
    rings: RefCell<HashMap<Mark, Handle>>,
    shades: Shades,
    measure: RefCell<Option<Measure>>,
}

impl State {
    pub(crate) fn clear_icons(&self) {
        self.icons.clear();
        self.shades.clear();
    }

    pub(crate) fn view<'a, Message: Clone + 'a>(
        &'a self,
        groups: AbilityGroups,
        faction: Faction,
        pick: Option<fn(Identity) -> Message>,
        sheets: &'a [SpriteSheet],
        assets: &'a CustomAssets,
        body: impl Fn(&[AbilityItem], ListLayout) -> Element<'a, Message> + 'a,
    ) -> Element<'a, Message> {
        let (grp_trait, grp_hl1, grp_hl2, grp_b1, grp_b2, grp_footer) = groups;

        responsive(move |size: Size| {
            let per_row = icons_per_row(size.width, ABILITY_X);

            let mut col = column![].spacing(0).width(Length::Fill);
            let mut previous_content = false;
            let mut last_was_trait = false;

            if !grp_trait.is_empty() {
                col = col.push(self.icon_row(&grp_trait, sheets, assets, per_row.min(TRAITS_PER_ROW), faction, pick));
                previous_content = true;
                last_was_trait = true;
            }

            for headline in [&grp_hl1, &grp_hl2] {
                if headline.is_empty() { continue; }

                if previous_content {
                    col = col.push(ability_spacer(if last_was_trait { TRAIT_Y } else { ABILITY_Y }));
                    last_was_trait = false;
                }

                col = col.push(self.icon_row(headline, sheets, assets, per_row, faction, None));
                previous_content = true;
            }

            if !grp_b1.is_empty() || !grp_b2.is_empty() {
                if previous_content {
                    col = col.push(ability_spacer(if last_was_trait { TRAIT_Y } else { ABILITY_Y }));
                    last_was_trait = false;
                }

                let layout = ListLayout { per_row, fill: true };
                col = col.push(body(&grp_b1, layout));

                if !grp_b1.is_empty() && !grp_b2.is_empty() {
                    col = col.push(ability_spacer(ABILITY_Y));
                }

                col = col.push(body(&grp_b2, layout));
                previous_content = true;
            }

            if !grp_footer.is_empty() {
                if previous_content {
                    col = col.push(ability_spacer(if last_was_trait { TRAIT_Y } else { ABILITY_Y }));
                }
                col = col.push(self.icon_row(&grp_footer, sheets, assets, per_row, faction, None));
            }

            smooth_scroll(scrollable(col).height(Length::Fill).width(Length::Fill)).into()
        }).into()
    }

    pub(crate) fn icon_row<'a, Message: Clone + 'a>(
        &self,
        items: &[AbilityItem],
        sheets: &[SpriteSheet],
        assets: &CustomAssets,
        per_row: usize,
        faction: Faction,
        pick: Option<fn(Identity) -> Message>,
    ) -> Element<'a, Message> {
        let mut col = column![].spacing(ABILITY_Y);

        for chunk in items.chunks(per_row) {
            let mut wrapped_row = row![].spacing(ABILITY_X).align_y(Alignment::Center);

            for item in chunk {
                let icon = self.icon_element(item, sheets, assets);
                let icon = match pick {
                    Some(pick) => button(icon).padding(0).style(button::text).on_press(pick(item.identity)).into(),
                    None => icon,
                };
                let shown = tooltip(
                    icon,
                    container(text_with_superscript(&item.text, DESCRIPTION_TEXT_SIZE)).padding(6).style(container::bordered_box),
                    tooltip::Position::Top,
                );

                wrapped_row = wrapped_row.push(editor::target(shown, editor::Target::Ability(item.identity, faction)));
            }

            col = col.push(wrapped_row);
        }

        col.into()
    }

    pub(crate) fn stops(&self, items: &[AbilityItem]) -> Stops {
        if items.iter().all(|item| item.columns.is_none()) {
            return Stops::default();
        }

        let mut held = self.measure.borrow_mut();
        let measure = held.get_or_insert_with(|| Measure::new(DESCRIPTION_TEXT_SIZE));

        Stops::over(items.iter().map(AbilityItem::laid), layout::TABLE_LEAD, layout::TABLE_GAP, |cell| measure.width(cell))
    }

    pub(crate) fn ability_row<'a, Message: 'a>(
        &self,
        item: &AbilityItem,
        sheets: &[SpriteSheet],
        assets: &CustomAssets,
        layout: ListLayout,
        faction: Faction,
        stops: &Stops,
    ) -> Element<'a, Message> {
        let icon = self.icon_element(item, sheets, assets);
        let description = container(tabled_superscript(item.laid(), DESCRIPTION_TEXT_SIZE, stops)).width(layout.width());

        editor::target(
            row![icon, description].spacing(8).align_y(Alignment::Center).width(layout.width()),
            editor::Target::Ability(item.identity, faction),
        )
    }

    pub(crate) fn ability_list<'a, Message: 'a>(
        &self,
        items: &[AbilityItem],
        sheets: &[SpriteSheet],
        assets: &CustomAssets,
        layout: ListLayout,
        faction: Faction,
    ) -> Element<'a, Message> {
        let mut col = column![].spacing(0).width(layout.width());
        let stops = self.stops(items);

        for (index, item) in items.iter().enumerate() {
            col = col.push(self.ability_row(item, sheets, assets, layout, faction, &stops));

            if index + 1 < items.len() {
                col = col.push(ability_spacer(ABILITY_Y));
            }
        }

        col.into()
    }

    fn ring(&self, mark: Mark) -> Option<Handle> {
        if let Some(held) = self.rings.borrow().get(&mark) {
            return Some(held.clone());
        }

        let drawn = mark_ring(mark, RING_SIDE, RING_SIDE)?;
        let handle = Handle::from_rgba(drawn.width(), drawn.height(), drawn.into_raw());

        self.rings.borrow_mut().insert(mark, handle.clone());
        Some(handle)
    }

    pub(crate) fn icon_element<'a, Message: 'a>(
        &self,
        item: &AbilityItem,
        sheets: &[SpriteSheet],
        assets: &CustomAssets,
    ) -> Element<'a, Message> {
        let custom = (item.custom_icon != CustomIcon::None).then(|| assets.get_icon_texture(item.custom_icon)).flatten();
        let standard = || item.icon_id.and_then(|icon_id| self.icons.handle(icon_id, sheets)).map(|handle| [Some(handle), item.border_id.and_then(|border_id| self.icons.handle(border_id, sheets))]);
        let layers: Option<Vec<Handle>> = custom.map(|handle| vec![handle]).or_else(|| standard().map(|held| held.into_iter().flatten().collect()));

        if let Some(layers) = layers {
            let mut layers: Vec<Handle> = if item.dimmed { layers.into_iter().map(|handle| self.shades.get(&handle).unwrap_or(handle)).collect() } else { layers };

            layers.extend(self.ring(item.mark));

            return match layers.as_slice() {
                [only] => sized_image(only.clone()),
                _ => Stack::with_children(layers.into_iter().map(sized_image)).width(Length::Fixed(ICON_SIZE)).height(Length::Fixed(ICON_SIZE)).into(),
            };
        }

        fallback_icon(get_display_def(item.identity).fallback)
    }

    pub(crate) fn raw_icon<'a, Message: 'a>(&self, icon: AbilityIcon, fallback: &'static str, sheets: &[SpriteSheet]) -> Element<'a, Message> {
        let handle = match icon {
            AbilityIcon::Standard(icon_id) => self.icons.handle(icon_id, sheets),
            AbilityIcon::Custom(_) | AbilityIcon::None => None,
        };

        handle.map_or_else(|| fallback_icon(fallback), sized_image)
    }
}

fn sized_image<'a, Message: 'a>(handle: Handle) -> Element<'a, Message> {
    iced_image(handle).width(Length::Fixed(ICON_SIZE)).height(Length::Fixed(ICON_SIZE)).into()
}
