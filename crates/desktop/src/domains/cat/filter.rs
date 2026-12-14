use std::collections::HashSet;

use iced::alignment::{Horizontal, Vertical};
use iced::widget::{button, column, container, image as iced_image, operation, pick_list, row, scrollable, stack, text, text_input, tooltip, Id, Space};
use iced::{Element, Length, Size, Task, Theme};
use codex::combat::{get_ability, Faction, Identity, REGISTRY};

use foundry::domains::cat::combo::{self, ComboEffects};
use foundry::systems::combat::NameBook;
use foundry::domains::cat::filter::{CatFilterState, Rule, TalentFilterMode, ATTACK_TYPES};
use foundry::domains::cat::scanner::CatEntry;
use foundry::Vault;
use foundry::systems::combat::registry::{get_display_def, AbilityIcon, DisplayGroup};
use foundry::systems::combat::{present_identities, talent_identities, TalentIdentities};

use crate::app::theme;
use crate::common::ability_icon;
use crate::common::{CustomAssets, SpriteSheet};
use crate::widget::popup;
use crate::widget::{fallback_icon, icons_per_row, ringed, rule_legend, rule_range_row, smooth_scroll, ICON_SIZE};

const STAT_KEYS: [&str; 9] = [
    "Attack", "Dps", "Range", "Atk Cycle (f)", "Hitpoints", "Knockbacks", "Speed", "Cooldown (f)", "Cost",
];

const POPUP: Size = Size::new(630.0, 560.0);
const ICON_SPACING: f32 = 4.0;
const CONTENT_PADDING: f32 = 24.0;
const CLEAR_BTN_CLEARANCE: f32 = 56.0;
const SCROLLABLE_ID: &str = "cat-filter-scroll";

#[derive(Debug, Clone)]
pub enum Message {
    Popup(popup::Message),
    Toggle,
    Clear,
    TalentModeChanged(TalentFilterMode),
    UltraTalentModeChanged(TalentFilterMode),
    RarityCycled(usize),
    FormCycled(usize),
    IdentityCycled(Identity),
    AdvCycled(Identity, &'static str),
    AdvMinChanged(Identity, &'static str, String),
    AdvMaxChanged(Identity, &'static str, String),
    LevelInputChanged(String),
    StatCycled(&'static str),
    StatMinChanged(&'static str, String),
    StatMaxChanged(&'static str, String),
    ComboCycled(i32),
    Scrolled(f32),
}

pub struct State {
    pub filter_state: CatFilterState,
    popup: popup::State,
    spec: popup::Spec,
    icons: ability_icon::Cache,
    inherent: HashSet<Identity>,
    gainable: TalentIdentities,
    combos: ComboEffects,
    scroll_offset: f32,
}

impl Default for State {
    fn default() -> Self {
        Self {
            filter_state: CatFilterState::default(),
            popup: popup::State::default(),
            spec: popup::Spec::new(popup::Kind::CatFilter, POPUP),
            icons: ability_icon::Cache::default(),
            inherent: HashSet::new(),
            gainable: TalentIdentities::default(),
            combos: ComboEffects::default(),
            scroll_offset: 0.0,
        }
    }
}

#[derive(Clone, Default)]
pub struct Available {
    inherent: HashSet<Identity>,
    gainable: TalentIdentities,
    combos: ComboEffects,
}

impl Available {
    pub(super) fn of(cats: &[CatEntry], vault: &Vault) -> Self {
        Self {
            inherent: present_identities(cats.iter().flat_map(|cat| cat.stats.iter().flatten())),
            gainable: talent_identities(cats.iter().filter_map(|cat| cat.talent_data.as_ref())),
            combos: combo::effects(vault),
        }
    }
}

impl State {
    pub(super) fn framed(&mut self, kind: popup::Kind) {
        self.spec = popup::Spec::new(kind, POPUP);
    }

    pub(super) fn clear_icons(&self) {
        self.icons.clear();
    }

    fn is_gainable(&self, identity: Identity) -> bool {
        let normal = self.filter_state.talent_mode != TalentFilterMode::Ignore && self.gainable.normal.contains(&identity);
        let ultra = self.filter_state.ultra_talent_mode != TalentFilterMode::Ignore && self.gainable.ultra.contains(&identity);

        normal || ultra
    }

    fn scrollable_id() -> Id {
        Id::new(SCROLLABLE_ID)
    }

    pub(crate) fn restore_scroll<M: 'static>(&self) -> Task<M> {
        operation::scroll_to(Self::scrollable_id(), scrollable::AbsoluteOffset { x: 0.0, y: self.scroll_offset })
    }

    pub(super) fn refresh_combos(&mut self, vault: &Vault) {
        self.combos = combo::effects(vault);
        self.filter_state.settle_combos(&self.combos);
    }

    fn combo_section(&self) -> Option<Element<'_, Message>> {
        if self.combos.groups.is_empty() {
            return None;
        }

        let mut section = column![].spacing(10);

        for group in &self.combos.groups {
            let mut group_row = row![].spacing(4);

            for effect in group {
                let Some(label) = self.combos.labels.get(effect) else { continue };

                group_row = group_row.push(rule_button(label, self.filter_state.combo_rule(*effect), Message::ComboCycled(*effect)));
            }

            section = section.push(group_row.wrap());
        }

        Some(section.into())
    }

    pub(super) fn refresh_available(&mut self, available: Available) -> Task<Message> {
        self.inherent = available.inherent;
        self.gainable = available.gainable;
        self.combos = available.combos;
        self.filter_state.settle_combos(&self.combos);

        self.restore_scroll()
    }

    pub fn update(&mut self, message: Message) {
        match message {
            Message::Popup(msg) => {
                if self.popup.update(msg, self.spec) {
                    self.filter_state.is_open = false;
                }
            }
            Message::Toggle => self.filter_state.is_open = popup::toggled(self.spec.kind(), self.filter_state.is_open),
            Message::Clear => self.filter_state.clear(),
            Message::TalentModeChanged(mode) => self.filter_state.talent_mode = mode,
            Message::UltraTalentModeChanged(mode) => self.filter_state.ultra_talent_mode = mode,
            Message::RarityCycled(index) => {
                if let Some(rule) = self.filter_state.rarities.get_mut(index) {
                    *rule = rule.next();
                }
            }
            Message::FormCycled(index) => {
                if let Some(rule) = self.filter_state.forms.get_mut(index) {
                    *rule = rule.next();
                }
            }
            Message::IdentityCycled(identity) => self.filter_state.cycle(identity),
            Message::AdvCycled(identity, attr) => self.filter_state.adv_ranges.entry(identity).or_default().entry(attr).or_default().cycle(),
            Message::AdvMinChanged(identity, attr, value) => {
                self.filter_state.adv_ranges.entry(identity).or_default().entry(attr).or_default().set_min(value);
            }
            Message::AdvMaxChanged(identity, attr, value) => {
                self.filter_state.adv_ranges.entry(identity).or_default().entry(attr).or_default().set_max(value);
            }
            Message::LevelInputChanged(input) => self.filter_state.level_input = input,
            Message::StatCycled(stat) => self.filter_state.stat_ranges.entry(stat).or_default().cycle(),
            Message::StatMinChanged(stat, value) => {
                self.filter_state.stat_ranges.entry(stat).or_default().set_min(value);
            }
            Message::StatMaxChanged(stat, value) => {
                self.filter_state.stat_ranges.entry(stat).or_default().set_max(value);
            }
            Message::ComboCycled(effect) => self.filter_state.cycle_combo(effect, &self.combos),
            Message::Scrolled(offset) => self.scroll_offset = offset,
        }
    }

    pub fn view<'a>(&'a self, sheets: &'a [SpriteSheet], assets: &'a CustomAssets, window: Size, names: &'a NameBook) -> Element<'a, Message> {
        let per_row = icons_per_row(self.popup.body_width(self.spec, window) - CONTENT_PADDING * 2.0, ICON_SPACING);

        self.popup.view("Advanced Cat Filter", self.spec, window, Message::Popup, move || {
            self.content_view(sheets, assets, per_row, names)
        }, None)
    }

    fn content_view<'a>(&'a self, sheets: &'a [SpriteSheet], assets: &'a CustomAssets, per_row: usize, names: &'a NameBook) -> Element<'a, Message> {
        let rarity_labels = ["Normal", "Special", "Rare", "Super Rare", "Uber Rare", "Legend Rare"];
        let mut rarity_row = row![].spacing(4);
        for (i, &label) in rarity_labels.iter().enumerate() {
            rarity_row = rarity_row.push(rule_button(label, self.filter_state.rarities[i], Message::RarityCycled(i)));
        }

        let form_labels = ["Normal Form", "Evolved Form", "True Form", "Ultra Form"];
        let mut forms_row = row![].spacing(4);
        for (i, &label) in form_labels.iter().enumerate() {
            forms_row = forms_row.push(rule_button(label, self.filter_state.forms[i], Message::FormCycled(i)));
        }

        let mode_row = row![
            text("Talents:").align_y(Vertical::Center),
            pick_list(vec!["Ignore", "Consider", "Only"], Some(self.filter_state.talent_mode.label()), |s| {
                Message::TalentModeChanged(talent_mode_from_label(s))
            }).style(theme::combo_box).menu_style(theme::combo_box_menu),
            text("Ultra Talents:").align_y(Vertical::Center),
            pick_list(vec!["Ignore", "Consider", "Only"], Some(self.filter_state.ultra_talent_mode.label()), |s| {
                Message::UltraTalentModeChanged(talent_mode_from_label(s))
            }).style(theme::combo_box).menu_style(theme::combo_box_menu),
        ].spacing(8).align_y(Vertical::Center);

        let level_row = row![
            text("Target Level:").align_y(Vertical::Center),
            text_input("Any", &self.filter_state.level_input)
                .on_input(Message::LevelInputChanged)
                .width(Length::Fixed(60.0))
                .style(theme::rounded_input),
        ].spacing(8).align_y(Vertical::Center);

        let mut stats_col = column![].spacing(6);
        for pair in STAT_KEYS.chunks(2) {
            let mut stat_row = row![].spacing(16);
            for &stat in pair {
                stat_row = stat_row.push(stat_range_field(stat, &self.filter_state));
            }
            stats_col = stats_col.push(stat_row);
        }

        let trait_icons: Vec<Identity> = REGISTRY.iter()
            .filter(|def| self.inherent.contains(&def.identity))
            .filter(|def| get_display_def(def.identity).group == DisplayGroup::Trait)
            .map(|def| def.identity)
            .collect();
        let traits_row = self.icon_wrap(trait_icons.into_iter(), sheets, assets, per_row, names);

        let attack_row = self.icon_wrap(ATTACK_TYPES.into_iter(), sheets, assets, per_row, names);

        let mut rendered_icons: HashSet<AbilityIcon> = HashSet::new();
        let mut abilities_col = column![].spacing(0);

        for group in [DisplayGroup::Headline1, DisplayGroup::Headline2] {
            let group_icons = self.collect_group_icons(group, &mut rendered_icons, names);
            if !group_icons.is_empty() {
                abilities_col = abilities_col.push(self.icon_wrap(group_icons.into_iter(), sheets, assets, per_row, names));
                abilities_col = abilities_col.push(Space::new().height(Length::Fixed(8.0)));
            }
        }

        for group in [DisplayGroup::Body1, DisplayGroup::Body2] {
            let group_icons = self.collect_group_icons(group, &mut rendered_icons, names);
            if !group_icons.is_empty() {
                let mut col = column![].spacing(4);
                for icon in group_icons {
                    col = col.push(self.icon_row_with_label(icon, sheets, assets, names));
                }
                abilities_col = abilities_col.push(col);
                abilities_col = abilities_col.push(Space::new().height(Length::Fixed(8.0)));
            }
        }

        let footer_icons = self.collect_group_icons(DisplayGroup::Footer, &mut rendered_icons, names);
        if !footer_icons.is_empty() {
            abilities_col = abilities_col.push(self.icon_wrap(footer_icons.into_iter(), sheets, assets, per_row, names));
            abilities_col = abilities_col.push(Space::new().height(Length::Fixed(8.0)));
        }

        let check_talents = self.filter_state.talent_mode != TalentFilterMode::Ignore
            || self.filter_state.ultra_talent_mode != TalentFilterMode::Ignore;

        if check_talents {
            let mut talent_icons: Vec<Identity> = Vec::new();
            let mut listed: Vec<AbilityIcon> = Vec::new();
            for def in REGISTRY.iter() {
                if !self.is_gainable(def.identity) { continue; }

                let icon = names.icon(def.identity);
                if get_display_def(def.identity).group == DisplayGroup::Trait { continue; }
                if rendered_icons.contains(&icon) { continue; }
                if ATTACK_TYPES.contains(&def.identity) { continue; }
                if listed.contains(&icon) { continue; }
                listed.push(icon);
                talent_icons.push(def.identity);
            }

            if !talent_icons.is_empty() {
                abilities_col = abilities_col.push(text("Talents").size(18));
                abilities_col = abilities_col.push(Space::new().height(Length::Fixed(5.0)));
                abilities_col = abilities_col.push(self.icon_wrap(talent_icons.into_iter(), sheets, assets, per_row, names));
            }
        }

        let content = column![
            rule_legend(),
            text("Attributes").size(18),
            rarity_row,
            forms_row,
            Space::new().height(Length::Fixed(8.0)),
            mode_row,
            Space::new().height(Length::Fixed(16.0)),
            text("Stats").size(18),
            level_row,
            stats_col,
            Space::new().height(Length::Fixed(16.0)),
            text("Target Traits").size(18),
            traits_row,
            Space::new().height(Length::Fixed(16.0)),
            text("Attack Type").size(18),
            attack_row,
            Space::new().height(Length::Fixed(16.0)),
            text("Abilities").size(18),
            abilities_col,
        ].spacing(8).padding(CONTENT_PADDING);

        let content = match self.combo_section() {
            Some(combos) => content.push(Space::new().height(Length::Fixed(16.0)))
                .push(text("Combo").size(18))
                .push(combos),
            None => content,
        }
            .push(Space::new().height(Length::Fixed(CLEAR_BTN_CLEARANCE)));

        let scroll_layer = smooth_scroll(
            scrollable(content)
                .id(Self::scrollable_id())
                .on_scroll(|viewport| Message::Scrolled(viewport.absolute_offset().y))
                .width(Length::Fill)
                .height(Length::Fill),
        );

        let clear_btn = button(text("Clear Filter"))
            .on_press(Message::Clear)
            .padding([8, 16])
            .style(button::danger);

        let clear_btn_layer = container(clear_btn)
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Horizontal::Center)
            .align_y(Vertical::Bottom)
            .padding(16);

        stack![scroll_layer, clear_btn_layer]
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    fn icon_wrap<'a>(
        &'a self,
        icons: impl Iterator<Item = Identity>,
        sheets: &'a [SpriteSheet],
        assets: &'a CustomAssets,
        per_row: usize,
        names: &'a NameBook,
    ) -> Element<'a, Message> {
        let items: Vec<Identity> = icons.collect();
        let mut col = column![].spacing(ICON_SPACING);
        for chunk in items.chunks(per_row) {
            let mut wrapped_row = row![].spacing(ICON_SPACING).align_y(Vertical::Center);
            for &icon in chunk {
                wrapped_row = wrapped_row.push(self.icon_with_tooltip(icon, sheets, assets, names));
            }
            col = col.push(wrapped_row);
        }
        col.into()
    }

    fn icon_with_tooltip<'a>(&'a self, identity: Identity, sheets: &'a [SpriteSheet], assets: &'a CustomAssets, names: &NameBook) -> Element<'a, Message> {
        let name = names.ability(identity, Faction::Cat).to_owned();

        tooltip(
            self.icon_button(identity, sheets, assets, names),
            container(text(name)).padding(6).style(container::bordered_box),
            tooltip::Position::Top,
        ).into()
    }

    fn icon_row_with_label<'a>(&'a self, identity: Identity, sheets: &'a [SpriteSheet], assets: &'a CustomAssets, names: &NameBook) -> Element<'a, Message> {
        let name = names.ability(identity, Faction::Cat).to_owned();
        let schema = get_ability(identity).map_or(&[][..], |def| def.schema);
        let expanded = self.filter_state.rule(identity).is_set() && !schema.is_empty();

        let label_btn = button(text(name))
            .padding(0)
            .style(button::text)
            .on_press(Message::IdentityCycled(identity));

        let header = row![
            self.icon_button(identity, sheets, assets, names),
            label_btn,
        ].spacing(10).align_y(Vertical::Center);

        if !expanded {
            return header.into();
        }

        let mut grid_col = column![].spacing(6);
        for &(attr, _) in schema {
            grid_col = grid_col.push(self.adv_range_row(identity, attr));
        }

        container(column![header, grid_col].spacing(6))
            .padding(8)
            .style(theme::card_container)
            .into()
    }

    fn adv_range_row<'a>(&'a self, identity: Identity, attr: &'static str) -> Element<'a, Message> {
        let range = self.filter_state.adv_ranges.get(&identity).and_then(|ranges| ranges.get(attr));
        let min = range.map_or("", |r| r.min.as_str());
        let max = range.map_or("", |r| r.max.as_str());

        rule_range_row(
            attr,
            range.and_then(|r| r.rule.tone()),
            min,
            max,
            Message::AdvCycled(identity, attr),
            move |v| Message::AdvMinChanged(identity, attr, v),
            move |v| Message::AdvMaxChanged(identity, attr, v),
        )
    }

    fn icon_button<'a>(&'a self, identity: Identity, sheets: &'a [SpriteSheet], assets: &'a CustomAssets, names: &NameBook) -> Element<'a, Message> {
        let rule = self.filter_state.rule(identity);
        let icon_el = self.icon_image(names.icon(identity), sheets, assets, rule.is_set());

        button(ringed(icon_el, rule.tone()))
            .padding(0)
            .style(button::text)
            .on_press(Message::IdentityCycled(identity))
            .into()
    }

    fn icon_image<'a>(&'a self, icon: AbilityIcon, sheets: &'a [SpriteSheet], assets: &'a CustomAssets, is_active: bool) -> Element<'a, Message> {
        let opacity: f32 = if is_active { 1.0 } else { 0.4 };

        match icon {
            AbilityIcon::Custom(custom_icon) => {
                if let Some(handle) = assets.get_icon_texture(custom_icon) {
                    return iced_image(handle).width(Length::Fixed(ICON_SIZE)).height(Length::Fixed(ICON_SIZE)).opacity(opacity).into();
                }
            }
            AbilityIcon::Standard(icon_id) => {
                if let Some(handle) = self.icons.handle(icon_id, sheets) {
                    return iced_image(handle).width(Length::Fixed(ICON_SIZE)).height(Length::Fixed(ICON_SIZE)).opacity(opacity).into();
                }
            }
            AbilityIcon::None => {}
        }

        fallback_icon("?")
    }

}

impl State {
    fn collect_group_icons(&self, target_group: DisplayGroup, rendered_icons: &mut HashSet<AbilityIcon>, names: &NameBook) -> Vec<Identity> {
        let mut in_group = Vec::new();
        let mut listed = Vec::new();

        for def in REGISTRY.iter() {
            if !self.inherent.contains(&def.identity) { continue; }

            let display_def = get_display_def(def.identity);
            if display_def.group != target_group { continue; }
            if display_def.group == DisplayGroup::Trait { continue; }
            if ATTACK_TYPES.contains(&def.identity) { continue; }

            let icon = names.icon(def.identity);
            if listed.contains(&icon) { continue; }

            listed.push(icon);
            in_group.push(def.identity);
            rendered_icons.insert(icon);
        }

        if target_group == DisplayGroup::Headline2 {
            let kamikaze = names.icon(Identity::Kamikaze);
            if !listed.contains(&kamikaze) {
                in_group.push(Identity::Kamikaze);
                rendered_icons.insert(kamikaze);
            }
        }

        in_group
    }
}

fn rule_button<'a>(label: &'a str, rule: Rule, on_press: Message) -> Element<'a, Message> {
    button(text(label))
        .on_press(on_press)
        .style(move |t: &Theme, status| theme::rule_button(t, status, rule.tone()))
        .into()
}

fn stat_range_field<'a>(stat: &'static str, filter_state: &'a CatFilterState) -> Element<'a, Message> {
    let range = filter_state.stat_ranges.get(stat);
    let min = range.map_or("", |r| r.min.as_str());
    let max = range.map_or("", |r| r.max.as_str());

    rule_range_row(
        stat,
        range.and_then(|r| r.rule.tone()),
        min,
        max,
        Message::StatCycled(stat),
        move |v| Message::StatMinChanged(stat, v),
        move |v| Message::StatMaxChanged(stat, v),
    )
}

fn talent_mode_from_label(label: &str) -> TalentFilterMode {
    match label {
        "Consider" => TalentFilterMode::Consider,
        "Only" => TalentFilterMode::Only,
        _ => TalentFilterMode::Ignore,
    }
}
