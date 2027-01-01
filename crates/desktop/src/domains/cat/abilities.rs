use std::collections::HashMap;

use iced::widget::{button, column};
use iced::Element;
use codex::cat::unit::LevelCurve;

use foundry::common::context::GlobalContext;
use codex::combat::{Entity, Faction, Foe, Identity, Switch, Switches, Worn};
use foundry::domains::cat::versus;
use foundry::systems::combat::lens::{self, Lens, Pace};
use foundry::domains::settings::Settings;
use foundry::systems::combat::{AbilityItem, RenderContext, ABILITY_Y};

use crate::common::{CustomAssets, SpriteSheet};
use crate::systems::combat::abilities::{self as shared, ListLayout};
use crate::systems::combat::dials;
use crate::widget::ability_spacer;

const HEADER_GAP: f32 = 6.0;

#[derive(Debug, Clone)]
pub enum Message {
    ToggleConjureExpand(u32),
    ToggleVersus,
    Pick(Identity),
    PickSpirit(Identity),
    Flip(Switch),
    FlipOrb(Worn),
    Dials(dials::Message),
}

#[derive(Clone, Copy)]
pub(super) struct SpiritContext<'a> {
    pub(super) cat_id: u32,
    pub(super) pick: fn(Identity) -> Message,
    pub(super) global: GlobalContext<'a>,
    pub(super) level_curve: Option<&'a LevelCurve>,
    pub(super) current_level: i32,
    pub(super) conjure_unit_id: i32,
    pub(super) foe: Option<Foe>,
}

#[derive(Default)]
pub struct State {
    pub(super) shared: shared::State,
    conjure_overrides: HashMap<u32, bool>,
    versus: bool,
    foe: Foe,
    dials: dials::State,
    switches: Switches,
    spirit: Switches,
}


impl State {
    pub(super) fn clear_icons(&self) {
        self.shared.clear_icons();
    }

    pub fn update(&mut self, message: Message) {
        match message {
            Message::ToggleConjureExpand(cat_id) => {
                let current = self.conjure_overrides.get(&cat_id).copied();
                self.conjure_overrides.insert(cat_id, !current.unwrap_or(false));
            }
            Message::ToggleVersus => self.versus = !self.versus,
            Message::Flip(switch) => self.switches = self.switches.flipped(switch, self.dials.mode()),
            Message::FlipOrb(worn) => self.switches = worn.flipped(self.switches, self.dials.mode()),
            Message::Pick(picked) => match lens::switch_of(picked) {
                Some(switch) => self.switches = self.switches.flipped(switch, self.dials.mode()),
                None => self.foe = if self.foe.has(picked) { self.foe.without(picked) } else { self.foe.with(picked) },
            },
            Message::PickSpirit(picked) => self.spirit = lens::switch_of(picked).map_or(self.spirit, |switch| self.spirit.flipped(switch, self.dials.mode())),
            Message::Dials(message) => {
                if matches!(message, dials::Message::Mode(_)) {
                    self.switches = Switches::default();
                    self.spirit = Switches::default();
                }

                self.dials.update(message);
            }
        }
    }

    pub(super) fn lens(&self, stats: &Entity) -> Lens {
        lens::fitted(stats, Lens { switches: self.switches, spirit: self.spirit, versus: self.versus, ..self.dials.lens(stats) })
    }

    pub(super) fn header(&self, stats: &Entity) -> Element<'_, Message> {
        column![
            self.dials.hits_card(stats, !self.versus).map(Message::Dials),
            self.dials.mode_card(!self.versus).map(Message::Dials),
            self.versus_card(),
        ]
        .spacing(HEADER_GAP)
        .into()
    }

    pub(super) fn versus(&self) -> Option<Foe> {
        self.versus.then_some(self.foe)
    }

    pub(super) fn is_versus(&self) -> bool {
        self.versus
    }

    pub(super) fn set_versus(&mut self, versus: bool) {
        self.versus = versus;
    }

    pub(super) fn versus_card(&self) -> Element<'_, Message> {
        dials::block_card(self.versus, Message::ToggleVersus)
    }

    pub(super) fn view<'a>(
        &'a self,
        ctx: &RenderContext<'_>,
        pace: Pace,
        spirit: SpiritContext<'a>,
        sheets: &'a [SpriteSheet],
        assets: &'a CustomAssets,
        settings: &'a Settings,
    ) -> Element<'a, Message> {
        let lens = self.lens(ctx.final_stats);
        let groups = match spirit.foe {
            Some(foe) => versus::palette(ctx, foe, versus::spirit_controls(ctx), pace, lens),
            None => lens::plain(ctx, pace, lens),
        };
        let pick: Option<fn(Identity) -> Message> = spirit.foe.map(|_| Message::Pick as fn(Identity) -> Message);

        self.shared.view(groups, Faction::Cat, pick, sheets, assets, move |items, layout| {
            self.ability_list(items, spirit, sheets, assets, settings, layout)
        })
    }

    pub(super) fn ability_list<'a>(
        &'a self,
        items: &[AbilityItem],
        spirit: SpiritContext<'a>,
        sheets: &'a [SpriteSheet],
        assets: &'a CustomAssets,
        settings: &'a Settings,
        layout: ListLayout,
    ) -> Element<'a, Message> {
        let mut col = column![].spacing(0).width(layout.width());
        let stops = self.shared.stops(items);

        for (index, item) in items.iter().enumerate() {
            let is_conjure = item.identity == Identity::Conjure;

            let item_row = if is_conjure {
                self.conjure_row(item, spirit, sheets, assets, settings)
            } else {
                let row = self.shared.ability_row(item, sheets, assets, layout, Faction::Cat, &stops);

                if item.switchable { button(row).padding(0).style(button::text).on_press((spirit.pick)(item.identity)).into() } else { row }
            };

            col = col.push(item_row);

            if is_conjure && self.conjure_expanded(spirit.cat_id, settings) {
                col = col.push(ability_spacer(ABILITY_Y));
                col = col.push(self.conjure_details(spirit, sheets, assets, settings, layout.per_row));
            }

            if index + 1 < items.len() {
                col = col.push(ability_spacer(ABILITY_Y));
            }
        }

        col.into()
    }

    pub(super) fn conjure_expanded(&self, cat_id: u32, settings: &Settings) -> bool {
        self.conjure_overrides.get(&cat_id).copied().unwrap_or(settings.cat_data.expand_spirit_details)
    }

    pub(crate) fn is_conjure_expanded(&self, cat_id: u32, settings: &Settings) -> bool {
        self.conjure_expanded(cat_id, settings)
    }

}
