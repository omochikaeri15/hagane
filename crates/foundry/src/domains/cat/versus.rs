use codex::cat::unit::LevelCurve;
use codex::combat::{Bearing, Entity, Foe, Hits, Identity, Switch, Switches, Terms};

use crate::common::context::GlobalContext;
use crate::systems::combat::abilities::collect_ability_data_against;
use crate::systems::combat::lens::{self, Lens, Pace};
use crate::systems::combat::registry::{held_frames, AbilityIcon, Against, StatContext};
use crate::systems::combat::{AbilityGroups, AbilityItem, CustomIcon, Mark, RenderContext};

use super::game::stats::get_final_stats;
use super::waiter::unitid;

const UNCHANGED: f64 = 1e-9;
const BOUNDLESS: &str = "\u{221e}";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Felt {
    pub attack: Option<(String, Mark)>,
    pub dps: Option<(String, Mark)>,
    pub hitpoints: Option<(String, Mark)>,
}

pub(super) fn terms(ctx: &RenderContext<'_>, foe: Foe) -> Terms {
    let param = ctx.global.param;

    Terms {
        fruit: ctx.global.treasure.fruit_against(ctx.final_stats, foe).0,
        behemoth_dealt: param.behemoth_slayer_attack_multiplier(),
        behemoth_taken: param.behemoth_slayer_defense_multiplier(),
        sage_dealt: param.sage_slayer_attack_multiplier(),
        sage_taken: param.sage_slayer_defense_multiplier(),
    }
}

fn weakened(ctx: &RenderContext<'_>, foe: Foe, lens: Lens) -> bool {
    let unit = ctx.final_stats;
    let lasts = |against: Against| held_frames(unit, ctx.global.param, against, Identity::Weaken, unit.weaken_duration) > 0;

    let held = if foe.is_empty() { unit.weaken_duration > 0 } else { against(ctx, foe).is_some_and(lasts) };

    lens.versus && lens.switches.lit(Switch::Weaken, lens.mode) && held
}

fn endured(hitpoints: i32, share: f64) -> String {
    if share > 0.0 { ((f64::from(hitpoints) / share).round() as i64).to_string() } else { BOUNDLESS.to_owned() }
}

pub fn felt(ctx: &RenderContext<'_>, stats: &StatContext<'_>, foe: Foe, lens: Lens, spirited: bool) -> Felt {
    let unit = ctx.final_stats;
    let rules = lens::rules(&ctx.global);
    let terms = terms(ctx, foe);
    let measured = lens::measure(stats, &rules, foe, terms, lens);
    let mark = match (foe.is_empty(), foe.has(Identity::TraitMetal)) {
        (true, _) => Mark::None,
        (false, true) if unit.crits() => Mark::Hit,
        (false, true) => Mark::Miss,
        (false, false) => {
            let plain = lens::measure(stats, &rules, Foe::default(), terms, lens);

            if (measured.attack - plain.attack).abs() > UNCHANGED { Mark::Hit } else { Mark::None }
        }
    };
    let summoned = (spirited && lens.versus).then(|| spirit(ctx)).flatten();
    let conjured = summoned.as_ref().map(|(base, held)| spirit_context(ctx, base, held));
    let lent = conjured.as_ref().filter(|held| weakened(held, foe, spirit_lens(held.final_stats, lens))).map(|held| held.final_stats);
    let weakeners: Vec<&Entity> = weakened(ctx, foe, lens).then_some(unit).into_iter().chain(lent).collect();
    let share = unit.taken(foe, terms, &weakeners);
    let tougher = (share - 1.0).abs() > UNCHANGED;

    Felt {
        attack: Some((lens::rate(measured.attack), mark)),
        dps: Some((lens::rate(measured.dps), mark)),
        hitpoints: tougher.then(|| (endured(unit.hitpoints, share), Mark::Hit)),
    }
}

fn bearing_mark(bearing: Bearing) -> Mark {
    match bearing {
        Bearing::Full => Mark::Hit,
        Bearing::Partial => Mark::Mixed,
        Bearing::Lost => Mark::Miss,
    }
}

fn against(ctx: &RenderContext<'_>, foe: Foe) -> Option<Against> {
    let stats = ctx.final_stats;
    let treasure = ctx.global.treasure;
    let sage = foe.has(Identity::TraitSage) && stats.sage_slayer == 0;

    (stats.targets(foe) || sage).then(|| Against { fruit: treasure.fruit_against(stats, foe), push: treasure.push_fruit(foe), sage, foe })
}

fn metal_mark(stats: &Entity) -> Mark {
    let kept = || stats.touched(Foe::default().with(Identity::TraitMetal)).iter().any(|(_, bearing)| *bearing != Bearing::Lost);

    match (stats.crits(), stats.aims_at(Identity::TraitMetal)) {
        (true, true) => Mark::Hit,
        (true, false) => Mark::Glancing,
        (false, _) if kept() => Mark::Mixed,
        (false, _) => Mark::Miss,
    }
}

fn sage_mark(stats: &Entity, spirit: bool) -> Mark {
    match (stats.sage_slayer != 0, stats.controls() || spirit) {
        (true, true) => Mark::Hit,
        (true, false) => Mark::Glancing,
        (false, true) => Mark::Miss,
        (false, false) => Mark::Inert,
    }
}

fn label_mark(stats: &Entity, label: Identity, spirit: bool) -> Mark {
    match label {
        Identity::TraitMetal => metal_mark(stats),
        Identity::TraitSage => sage_mark(stats, spirit),
        _ if stats.answers(label) => Mark::Hit,
        _ if stats.orb_answers(label) => Mark::Glancing,
        _ => Mark::Inert,
    }
}

fn labeled(ctx: &RenderContext<'_>, label: Identity, mark: Mark) -> AbilityItem {
    let (icon_id, custom_icon) = match ctx.global.names.icon(label) {
        AbilityIcon::Standard(id) => (Some(id), CustomIcon::None),
        AbilityIcon::Custom(custom) => (None, custom),
        AbilityIcon::None => (None, CustomIcon::None),
    };

    AbilityItem { identity: label, icon_id, text: ctx.global.names.trait_label(label).to_owned(), columns: None, custom_icon, border_id: None, mark, dimmed: false, switchable: false }
}

fn owns(stats: &Entity, label: Identity) -> bool {
    match label {
        Identity::TraitMetal => stats.aims_at(label),
        _ => stats.answers(label),
    }
}

fn marked(ctx: &RenderContext<'_>, foe: Foe, spirit: bool, groups: &mut [&mut Vec<AbilityItem>; 6]) -> Vec<Identity> {
    let stats = ctx.final_stats;
    let touched = stats.touched(foe);
    let mut shown = Vec::new();

    for item in groups.iter_mut().flat_map(|group| group.iter_mut()) {
        if foe.has(item.identity) {
            item.mark = label_mark(stats, item.identity, spirit);
            shown.push(item.identity);
        } else if let Some((_, bearing)) = touched.iter().find(|(ability, _)| *ability == item.identity) {
            item.mark = bearing_mark(*bearing);
        }
    }

    shown
}

fn gathered(ctx: &RenderContext<'_>, foe: Foe, spirit: bool, pace: Pace, lens: Lens) -> (AbilityGroups, Vec<Identity>) {
    let (mut traits, mut h1, mut h2, mut b1, mut b2, mut footer) = collect_ability_data_against(ctx, against(ctx, foe), lens::rhythm(ctx, pace), pace.length, lens);
    let shown = if foe.is_empty() { Vec::new() } else { marked(ctx, foe, spirit, &mut [&mut traits, &mut h1, &mut h2, &mut b1, &mut b2, &mut footer]) };

    ((traits, h1, h2, b1, b2, footer), shown)
}

pub fn abilities(ctx: &RenderContext<'_>, foe: Foe, spirit: bool, pace: Pace, lens: Lens) -> AbilityGroups {
    let ((mut traits, h1, h2, b1, b2, footer), shown) = gathered(ctx, foe, spirit, pace, lens);
    let stats = ctx.final_stats;

    traits.extend(foe.labels().filter(|label| !shown.contains(label)).map(|label| labeled(ctx, label, label_mark(stats, label, spirit))));

    (traits, h1, h2, b1, b2, footer)
}

pub fn palette(ctx: &RenderContext<'_>, foe: Foe, spirit: bool, pace: Pace, lens: Lens) -> AbilityGroups {
    let ((held, h1, h2, b1, b2, footer), _) = gathered(ctx, foe, spirit, pace, lens);
    let stats = ctx.final_stats;
    let picks = Foe::LABELS
        .into_iter()
        .map(|label| {
            let picked = foe.has(label);
            let mark = if picked { label_mark(stats, label, spirit) } else { Mark::None };
            let border_id = held.iter().find(|item| item.identity == label).and_then(|item| item.border_id);

            AbilityItem { dimmed: !picked && !owns(stats, label), border_id, ..labeled(ctx, label, mark) }
        })
        .collect();

    (picks, h1, h2, b1, b2, footer)
}

pub fn spirit(ctx: &RenderContext<'_>) -> Option<(Entity, Entity)> {
    spirit_of(&ctx.global, ctx.base_stats.conjure_unit_id, ctx.level_curve, ctx.current_level)
}

pub fn spirit_of(global: &GlobalContext<'_>, conjure_id: i32, curve: Option<&LevelCurve>, level: i32) -> Option<(Entity, Entity)> {
    if conjure_id <= 0 {
        return None;
    }

    let base = unitid(&global.vault.vfs, conjure_id)?.into_iter().next()?;
    let stats = get_final_stats(&base, curve, level, None, None, global.treasure);

    Some((base, stats))
}

pub fn spirit_context<'a>(ctx: &RenderContext<'a>, base: &'a Entity, stats: &'a Entity) -> RenderContext<'a> {
    RenderContext { base_stats: base, final_stats: stats, talent_data: None, talent_levels: None, is_conjure_unit: true, ..*ctx }
}

pub fn spirit_lens(stats: &Entity, lens: Lens) -> Lens {
    lens::fitted(stats, Lens { hits: Hits::All, switches: lens.spirit, spirit: Switches::default(), ..lens })
}

pub fn spirit_damage(ctx: &RenderContext<'_>, foe: Option<Foe>, lens: Lens) -> String {
    let stats = ctx.final_stats;
    let damage = foe.map_or_else(
        || stats.attack_1_damage.to_string(),
        |foe| {
            let shown = spirit_lens(stats, Lens { versus: true, ..lens });
            let measured = lens::measure(&StatContext::cat(stats, None, None, ctx.global.treasure), &lens::rules(&ctx.global), foe, terms(ctx, foe), shown);

            lens::rate(measured.attack)
        },
    );

    format!("Damage {damage}\nRange {}", stats.standing_range)
}

pub fn spirit_controls(ctx: &RenderContext<'_>) -> bool {
    spirit(ctx).is_some_and(|(_, stats)| stats.controls())
}

pub fn spirit_abilities(ctx: &RenderContext<'_>, foe: Option<Foe>, lens: Lens) -> AbilityGroups {
    let lens = foe.map_or_else(Lens::info, |_| spirit_lens(ctx.final_stats, Lens { versus: true, ..lens }));

    gathered(ctx, foe.unwrap_or_default(), false, Pace::default(), lens).0
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use codex::combat::orb::{ATTACK_UP, DEFENSE_UP, Worn};
    use codex::combat::Mode;
    use codex::files::{Localizable, Param};

    use crate::domains::cat::files;
    use crate::systems::combat::registry::Magnification;
    use crate::systems::combat::{Bodies, NameBook};
    use crate::systems::treasure::Bonus;
    use crate::{Memory, Vault};

    use super::*;

    fn unit_row(cells: &[(usize, i32)]) -> String {
        let mut row = vec![0; 123];

        for (at, value) in cells {
            row[*at] = *value;
        }

        row.iter().map(i32::to_string).collect::<Vec<_>>().join(",")
    }

    // A spirit's Weaken eases what its conjurer takes, but only while its card is open and its Weaken counts.
    // Strengthen stays with the spirit and shows up in the spirit's own damage line.
    #[test]
    fn an_open_spirit_weakens_for_its_conjurer() {
        let held = |body: String| -> Arc<[u8]> { body.as_bytes().into() };
        let striker = [(3, 100), (5, 100), (10, 1), (13, 10), (55, -1), (63, 1)];
        let conjurer = unit_row(&[striker.as_slice(), &[(0, 1000), (110, 1)]].concat());
        let spirit = unit_row(&[striker.as_slice(), &[(0, 1), (37, 100), (38, 60), (39, 50), (40, 50), (41, 100), (110, -1)]].concat());
        let vault = Vault::with_priority(&[]);

        vault.vfs.create(Memory { key: "game", files: vec![(files::stats_file(0).into(), held(conjurer)), (files::stats_file(1).into(), held(spirit))] }).unwrap();

        let (param, localizable, treasure, names) = (Param::default(), Localizable::default(), Bonus::default(), NameBook::default());
        let global = GlobalContext { param: &param, localizable: &localizable, vault: &vault, treasure: &treasure, names: &names, bodies: Bodies::default() };
        let base = unitid(&vault.vfs, 0).unwrap().remove(0);
        let stats = get_final_stats(&base, None, 1, None, None, &treasure);
        let ctx = RenderContext { global, base_stats: &base, final_stats: &stats, magnification: Magnification::default(), current_level: 1, level_curve: None, talent_data: None, talent_levels: None, is_conjure_unit: false };
        let stat_ctx = StatContext::cat(&stats, None, None, &treasure);
        let red = Foe::default().with(Identity::TraitRed);
        let versus = Lens { versus: true, ..Lens::default() };
        let weakening = Lens { spirit: Switches::default().set(Switch::Weaken, true), ..versus };
        let endured = Some(((stats.hitpoints * 2).to_string(), Mark::Hit));

        assert_eq!(felt(&ctx, &stat_ctx, red, weakening, true).hitpoints, endured);
        assert_eq!(felt(&ctx, &stat_ctx, red, weakening, false).hitpoints, None, "a closed card counts nothing");
        assert_eq!(felt(&ctx, &stat_ctx, red, versus, true).hitpoints, None, "Avg Stats leaves Weaken off");
        assert_eq!(felt(&ctx, &stat_ctx, red, Lens { mode: Mode::Maximum, ..versus }, true).hitpoints, endured);
        assert_eq!(felt(&ctx, &stat_ctx, red, Lens { switches: Switches::default().set(Switch::Weaken, true), ..versus }, true).hitpoints, None, "the conjurer's own switch is not the spirit's");

        let (spirit_base, spirit_stats) = super::spirit(&ctx).unwrap();
        let spirit_ctx = spirit_context(&ctx, &spirit_base, &spirit_stats);
        let weaken = |lens: Lens| {
            let (_, _, _, body_1, body_2, _) = spirit_abilities(&spirit_ctx, Some(red), lens);

            body_1.into_iter().chain(body_2).find(|item| item.identity == Identity::Weaken).map(|item| (item.switchable, item.dimmed))
        };
        let strengthened = Lens { spirit: Switches::default().set(Switch::Strengthen, true), ..versus };
        let hit = spirit_stats.attack_1_damage;

        assert_eq!((weaken(versus), weaken(weakening)), (Some((true, true)), Some((true, false))));
        assert_eq!(spirit_damage(&spirit_ctx, Some(red), versus), format!("Damage {hit}\nRange 100"));
        assert_eq!(spirit_damage(&spirit_ctx, Some(red), strengthened), format!("Damage {}\nRange 100", hit * 2));
        assert_eq!(spirit_damage(&spirit_ctx, None, strengthened), format!("Damage {hit}\nRange 100"), "an Info Block shows the plain hit");
    }

    // The color of a picked trait says what it means for this cat: a crit gets through Metal, though only a cat that
    // targets it is fully green, and without one Metal holds the cat back, only half so when something still works on it.
    #[test]
    fn picked_traits_are_colored_by_what_they_do() {
        let critter = Entity { attack_1_damage: 100, time_until_attack_1: 10, attack_1_abilities: 1, attack_count_total: -1, critical_chance: 10, ..Entity::default() };
        let aimed = Entity { trait_metal: 1, trait_red: 1, ..critter.clone() };
        let blunt = Entity { critical_chance: 0, massive_damage: 1, ..aimed.clone() };
        let guarded = Entity { strong_against: 1, ..blunt.clone() };
        let slayer = Entity { colossus_slayer: 1, ..Entity::default() };

        assert_eq!(label_mark(&aimed, Identity::TraitMetal, false), Mark::Hit);
        assert_eq!(label_mark(&blunt, Identity::TraitMetal, false), Mark::Miss, "Massive alone does nothing without a crit");
        assert_eq!(label_mark(&guarded, Identity::TraitMetal, false), Mark::Mixed, "Strong still cuts the damage it takes");
        assert_eq!(label_mark(&critter, Identity::TraitMetal, false), Mark::Glancing, "its crits get through, but it doesn't target Metal");
        assert_eq!(label_mark(&Entity { critical_chance: 0, metal_killer_percent: 10, ..critter.clone() }, Identity::TraitMetal, false), Mark::Mixed);
        assert_eq!(label_mark(&Entity::default(), Identity::TraitMetal, false), Mark::Miss);
        assert_eq!(label_mark(&aimed, Identity::TraitRed, false), Mark::Hit);
        assert_eq!(label_mark(&aimed, Identity::TraitAngel, false), Mark::Inert);
        assert_eq!(label_mark(&slayer, Identity::TraitColossus, false), Mark::Hit);
        assert_eq!(label_mark(&slayer, Identity::TraitSage, false), Mark::Inert);
    }

    // In Versus Mode every label is offered, and only the ones the cat has nothing for are dimmed;
    // a crit lands on Metal, but it is not a target.
    #[test]
    fn untargeted_labels_are_dimmed() {
        let critter = Entity { attack_1_damage: 100, attack_1_abilities: 1, critical_chance: 10, trait_red: 1, colossus_slayer: 1, ..Entity::default() };

        assert!(owns(&critter, Identity::TraitRed) && owns(&critter, Identity::TraitColossus));
        assert!(!owns(&critter, Identity::TraitMetal) && !owns(&critter, Identity::TraitAngel));
        assert!(owns(&Entity { trait_metal: 1, ..critter.clone() }, Identity::TraitMetal));
        assert_eq!(Mark::Mixed.tones().map(|(upper, lower)| upper != lower), Some(true));
        assert_eq!(Mark::None.tones(), None);
    }

    // An Attack or Defense Up orb against a trait is not the cat targeting it, so the trait stays dim until it is
    // picked, and then it is only half green.
    #[test]
    fn a_trait_orb_is_not_a_target() {
        let worn = |content: i32| Worn { content, mask: 0b1, grade: 4, values: vec![20], ..Worn::default() };
        let orbed = Entity { orbs: vec![worn(ATTACK_UP), worn(DEFENSE_UP)], ..Entity::default() };

        assert!(!owns(&orbed, Identity::TraitRed));
        assert_eq!(label_mark(&orbed, Identity::TraitRed, false), Mark::Glancing);
        assert_eq!(label_mark(&orbed, Identity::TraitAngel, false), Mark::Inert);
        assert_eq!(label_mark(&Entity { trait_red: 1, ..orbed }, Identity::TraitRed, false), Mark::Hit);
    }

    // A Sage only matters to a cat through its crowd control, which it shrugs off unless the cat is a Sage Slayer.
    #[test]
    fn sage_is_colored_by_crowd_control() {
        let freezer = Entity { freeze_chance: 30, freeze_duration: 60, trait_red: 1, time_until_attack_1: 10, attack_1_abilities: 1, attack_count_total: -1, ..Entity::default() };
        let slayer = Entity { sage_slayer: 1, ..Entity::default() };

        assert_eq!(label_mark(&freezer, Identity::TraitSage, false), Mark::Miss);
        assert_eq!(label_mark(&Entity { sage_slayer: 1, ..freezer.clone() }, Identity::TraitSage, false), Mark::Hit);
        assert_eq!(label_mark(&slayer, Identity::TraitSage, false), Mark::Glancing);
        assert_eq!(label_mark(&Entity::default(), Identity::TraitSage, false), Mark::Inert);
        assert_eq!(label_mark(&Entity::default(), Identity::TraitSage, true), Mark::Miss, "a spirit's crowd control counts as the cat's");
    }

    // The game floors every hit at 0, so a foe weakened to nothing (or less) never hurts the cat at all.
    #[test]
    fn a_cat_that_takes_nothing_cannot_fall() {
        assert_eq!(endured(1000, 0.5), "2000");
        assert_eq!(endured(1000, 0.0), BOUNDLESS);
        assert_eq!(endured(1000, -0.2), BOUNDLESS);
    }
}
