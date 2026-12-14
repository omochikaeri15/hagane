use std::collections::HashSet;
use std::rc::Rc;

use dioxus::prelude::*;

use codex::combat::{AttrUnit, Faction, Identity, REGISTRY, get_ability};
use foundry::domains::cat::combo::{self, ComboEffects};
use foundry::domains::cat::filter::{ATTACK_TYPES, CatFilterState, Rule, TalentFilterMode};
use foundry::systems::combat::registry::{AbilityIcon, DisplayGroup, get_display_def};
use foundry::systems::combat::{NameBook, TalentIdentities, present_identities, talent_identities};

use crate::systems::context::Shared;
use crate::systems::images;
use crate::systems::library::Library;
use crate::widget::{Popup, RuleLegend, RuleRow, Tip, rule_style};

use super::icons::{self, ICON_SIZE};
use super::list::Entries;
use super::state;

const STAT_KEYS: [&str; 9] = ["Attack", "Dps", "Range", "Atk Cycle (f)", "Hitpoints", "Knockbacks", "Speed", "Cooldown (f)", "Cost"];
const RARITY_LABELS: [&str; 6] = ["Normal", "Special", "Rare", "Super Rare", "Uber Rare", "Legend Rare"];
const FORM_FILTER_LABELS: [&str; 4] = ["Normal Form", "Evolved Form", "True Form", "Ultra Form"];
const TALENT_MODES: [TalentFilterMode; 3] = [TalentFilterMode::Ignore, TalentFilterMode::Consider, TalentFilterMode::Only];

struct Available {
    inherent: HashSet<Identity>,
    gainable: TalentIdentities,
    combos: ComboEffects,
}

#[derive(Clone)]
struct Found(Rc<Available>);

impl PartialEq for Found {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

fn talent_mode(label: &str) -> TalentFilterMode {
    TALENT_MODES.into_iter().find(|mode| mode.label() == label).unwrap_or_default()
}

fn ability_schema(identity: Identity) -> &'static [(&'static str, AttrUnit)] {
    get_ability(identity).map_or(&[], |def| def.schema)
}

fn cycle_icon(mut state: super::CatState, identity: Identity) {
    state.filter.write().cycle(identity);
}

fn rule_class(rule: Rule) -> &'static str {
    if rule.is_set() { "btn btn-toggle ruled" } else { "btn btn-toggle" }
}

fn gainable(filter: &CatFilterState, available: &Available, identity: Identity) -> bool {
    let normal = filter.talent_mode != TalentFilterMode::Ignore && available.gainable.normal.contains(&identity);
    let ultra = filter.ultra_talent_mode != TalentFilterMode::Ignore && available.gainable.ultra.contains(&identity);

    normal || ultra
}

fn group_icons(available: &Available, target: DisplayGroup, rendered: &mut HashSet<AbilityIcon>, names: &NameBook) -> Vec<Identity> {
    let mut found = Vec::new();
    let mut listed = Vec::new();

    for def in REGISTRY.iter() {
        if !available.inherent.contains(&def.identity) {
            continue;
        }

        let display = get_display_def(def.identity);
        let icon = names.icon(def.identity);

        if display.group != target || display.group == DisplayGroup::Trait || ATTACK_TYPES.contains(&def.identity) || listed.contains(&icon) {
            continue;
        }

        listed.push(icon);
        found.push(def.identity);
        rendered.insert(icon);
    }

    if target == DisplayGroup::Headline2 {
        let kamikaze = names.icon(Identity::Kamikaze);

        if !listed.contains(&kamikaze) {
            found.push(Identity::Kamikaze);
            rendered.insert(kamikaze);
        }
    }

    found
}

#[component]
pub(crate) fn FilterPopup(cats: Entries, globals: Shared) -> Element {
    let library = use_context::<Library>();
    let state = state();
    let generation = library.generation();
    let shared = globals.clone();
    let available = use_memo(use_reactive!(|(cats, shared, generation)| {
        let _ = generation;

        Found(Rc::new(Available {
            inherent: present_identities(cats.0.iter().flat_map(|cat| cat.stats.iter().flatten())),
            gainable: talent_identities(cats.0.iter().filter_map(|cat| cat.talent_data.as_ref())),
            combos: combo::effects(shared.0.vault()),
        }))
    }));

    rsx! {
        Popup { title: "Advanced Cat Filter", open: state.filter_open, width: 630.0,
            Content { available: available(), globals }
        }
    }
}

#[component]
fn Content(available: Found, globals: Shared) -> Element {
    let mut state = state();
    let pictures = images::pictures();
    let filter = state.filter.read().clone();
    let available = available.0;
    let names = &globals.0.names;
    let traits: Vec<Identity> = REGISTRY
        .iter()
        .filter(|def| available.inherent.contains(&def.identity))
        .filter(|def| get_display_def(def.identity).group == DisplayGroup::Trait)
        .map(|def| def.identity)
        .collect();
    let mut rendered: HashSet<AbilityIcon> = HashSet::new();
    let headline_1 = group_icons(&available, DisplayGroup::Headline1, &mut rendered, names);
    let headline_2 = group_icons(&available, DisplayGroup::Headline2, &mut rendered, names);
    let body_1 = group_icons(&available, DisplayGroup::Body1, &mut rendered, names);
    let body_2 = group_icons(&available, DisplayGroup::Body2, &mut rendered, names);
    let footer = group_icons(&available, DisplayGroup::Footer, &mut rendered, names);
    let check_talents = filter.talent_mode != TalentFilterMode::Ignore || filter.ultra_talent_mode != TalentFilterMode::Ignore;
    let mut talents: Vec<Identity> = Vec::new();
    let mut gained: Vec<AbilityIcon> = Vec::new();

    if check_talents {
        for def in REGISTRY.iter() {
            if !gainable(&filter, &available, def.identity) {
                continue;
            }

            let display = get_display_def(def.identity);
            let icon = names.icon(def.identity);

            if display.group == DisplayGroup::Trait || rendered.contains(&icon) || ATTACK_TYPES.contains(&def.identity) || gained.contains(&icon) {
                continue;
            }

            gained.push(icon);
            talents.push(def.identity);
        }
    }

    let icon_wrap = |items: &[Identity]| {
        rsx! {
            div { class: "icon-row filter-icons",
                for identity in items.iter().copied() {
                    {
                        let rule = filter.rule(identity);
                        let name = names.ability(identity, Faction::Cat).to_owned();

                        rsx! {
                            Tip { text: name,
                                button {
                                    class: if rule.is_set() { "icon-toggle active" } else { "icon-toggle" },
                                    style: rule_style(rule),
                                    onclick: move |_| cycle_icon(state, identity),
                                    {icons::ability_icon(&pictures, names.icon(identity), ICON_SIZE, "?")}
                                }
                            }
                        }
                    }
                }
            }
        }
    };
    let labeled = |items: &[Identity]| {
        rsx! {
            div { class: "filter-labeled",
                for identity in items.iter().copied() {
                    {
                        let rule = filter.rule(identity);
                        let active = rule.is_set();
                        let name = names.ability(identity, Faction::Cat).to_owned();
                        let schema = ability_schema(identity);
                        let expanded = active && !schema.is_empty();

                        rsx! {
                            div { class: if expanded { "card filter-ability expanded" } else { "filter-ability" },
                                div { class: "filter-ability-header",
                                    button { class: if active { "icon-toggle active" } else { "icon-toggle" }, style: rule_style(rule), onclick: move |_| cycle_icon(state, identity),
                                        {icons::ability_icon(&pictures, names.icon(identity), ICON_SIZE, "?")}
                                    }
                                    button { class: "btn btn-text", onclick: move |_| cycle_icon(state, identity), "{name}" }
                                }
                                if expanded {
                                    div { class: "filter-ranges",
                                        for (attr, _) in schema.iter().copied() {
                                            {
                                                let range = filter.adv_ranges.get(&identity).and_then(|ranges| ranges.get(attr));
                                                let min = range.map_or(String::new(), |range| range.min.clone());
                                                let max = range.map_or(String::new(), |range| range.max.clone());

                                                rsx! {
                                                    RuleRow {
                                                        label: attr,
                                                        rule: range.map_or(Rule::Off, |range| range.rule),
                                                        min,
                                                        max,
                                                        on_cycle: move |_| state.filter.write().adv_ranges.entry(identity).or_default().entry(attr).or_default().cycle(),
                                                        on_min: move |value| state.filter.write().adv_ranges.entry(identity).or_default().entry(attr).or_default().set_min(value),
                                                        on_max: move |value| state.filter.write().adv_ranges.entry(identity).or_default().entry(attr).or_default().set_max(value),
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    };
    let combos = (!available.combos.groups.is_empty()).then(|| {
        rsx! {
            div { class: "filter-section",
                div { class: "filter-heading", "Combo" }
                for group in available.combos.groups.iter() {
                    div { class: "toggle-row",
                        for effect in group.iter().copied() {
                            if let Some(label) = available.combos.labels.get(&effect) {
                                {
                                    let rule = filter.combo_rule(effect);
                                    let units = Rc::clone(&available);

                                    rsx! {
                                        button {
                                            class: rule_class(rule),
                                            style: rule_style(rule),
                                            onclick: move |_| state.filter.write().cycle_combo(effect, &units.combos),
                                            "{label}"
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    });

    rsx! {
        div { class: "filter-content",
            div { class: "filter-section",
                RuleLegend {}
                div { class: "filter-heading", "Attributes" }
                div { class: "toggle-row",
                    for (index, label) in RARITY_LABELS.iter().enumerate() {
                        button {
                            class: rule_class(filter.rarities[index]),
                            style: rule_style(filter.rarities[index]),
                            onclick: move |_| { let mut held = state.filter.write(); held.rarities[index] = held.rarities[index].next(); },
                            "{label}"
                        }
                    }
                }
                div { class: "toggle-row",
                    for (index, label) in FORM_FILTER_LABELS.iter().enumerate() {
                        button {
                            class: rule_class(filter.forms[index]),
                            style: rule_style(filter.forms[index]),
                            onclick: move |_| { let mut held = state.filter.write(); held.forms[index] = held.forms[index].next(); },
                            "{label}"
                        }
                    }
                }
                div { class: "mode-row",
                    label { "Talents:"
                        select { class: "combo", value: "{filter.talent_mode.label()}",
                            onchange: move |event| state.filter.write().talent_mode = talent_mode(&event.value()),
                            for mode in TALENT_MODES {
                                option { value: "{mode.label()}", selected: filter.talent_mode == mode, "{mode.label()}" }
                            }
                        }
                    }
                    label { "Ultra Talents:"
                        select { class: "combo", value: "{filter.ultra_talent_mode.label()}",
                            onchange: move |event| state.filter.write().ultra_talent_mode = talent_mode(&event.value()),
                            for mode in TALENT_MODES {
                                option { value: "{mode.label()}", selected: filter.ultra_talent_mode == mode, "{mode.label()}" }
                            }
                        }
                    }
                }
            }
            div { class: "filter-section",
                div { class: "filter-heading", "Stats" }
                label { class: "level-filter", "Target Level:"
                    input { class: "input", r#type: "text", inputmode: "numeric", placeholder: "Any", value: "{filter.level_input}",
                        oninput: move |event| state.filter.write().level_input = event.value() }
                }
                div { class: "stat-ranges",
                    for stat in STAT_KEYS {
                        {
                            let range = filter.stat_ranges.get(stat);
                            let min = range.map_or(String::new(), |range| range.min.clone());
                            let max = range.map_or(String::new(), |range| range.max.clone());

                            rsx! {
                                RuleRow {
                                    label: stat,
                                    rule: range.map_or(Rule::Off, |range| range.rule),
                                    min,
                                    max,
                                    on_cycle: move |_| state.filter.write().stat_ranges.entry(stat).or_default().cycle(),
                                    on_min: move |value| state.filter.write().stat_ranges.entry(stat).or_default().set_min(value),
                                    on_max: move |value| state.filter.write().stat_ranges.entry(stat).or_default().set_max(value),
                                }
                            }
                        }
                    }
                }
            }
            div { class: "filter-section",
                div { class: "filter-heading", "Target Traits" }
                {icon_wrap(&traits)}
            }
            div { class: "filter-section",
                div { class: "filter-heading", "Attack Type" }
                {icon_wrap(&ATTACK_TYPES)}
            }
            div { class: "filter-section",
                div { class: "filter-heading", "Abilities" }
                if !headline_1.is_empty() { {icon_wrap(&headline_1)} }
                if !headline_2.is_empty() { {icon_wrap(&headline_2)} }
                if !body_1.is_empty() { {labeled(&body_1)} }
                if !body_2.is_empty() { {labeled(&body_2)} }
                if !footer.is_empty() { {icon_wrap(&footer)} }
                if !talents.is_empty() {
                    div { class: "filter-heading", "Talents" }
                    {icon_wrap(&talents)}
                }
            }
            {combos}
            div { class: "filter-clear",
                button { class: "btn btn-danger", onclick: move |_| state.filter.write().clear(), "Clear Filter" }
            }
        }
    }
}
