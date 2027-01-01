use std::sync::Arc;

use codex::combat::Switches;
use foundry::domains::cat::{animation as cat_animation, level, orbs as foundry_orbs};
use foundry::domains::enemy::animation as enemy_animation;
use foundry::systems::combat::lens::{self as combat_lens, Lens};

use crate::export::render::Options;
use crate::library::Library;
use crate::people::prefs::{Block, Buttons, FORMS, Prefs};
use crate::prose::{self, Trouble};
use crate::request::{lookup, orbs, talents};
use crate::request::grammar::{self, Kind, Matchup, Motion, Page, Request, Stance, Switched, Toggle, Unit, Versus, Want};
use crate::store::demand::Subject;

use super::{Error, open};
use super::encodes::animate;
use super::lists::offer;
use super::panels::{Dialed, dialed_spirit, dialed_stats};
use super::search::{Scope, alias_choices};
use super::statblocks::{Card, Sheet, WHOLE, peak, send_card, send_sheet, talented, top_level};
use super::versus::{ask_versus, foes};
use super::voice::Voice;

pub(super) const TRUE_FORM: usize = 2;

fn options_of(motion: &Motion, prefs: &Prefs) -> Options {
    Options {
        clip: motion.clip,
        format: motion.format.unwrap_or(prefs.format),
        range: motion.range,
        cull: motion.cull,
        overlays: motion.overlays,
        looping: motion.looping,
        background: motion.background,
        quality: motion.quality,
        compression: motion.compression,
    }
}

pub(super) fn buttons(asked: Option<Toggle>, prefs: &Prefs) -> Buttons {
    match asked {
        Some(Toggle::On) => Buttons::Interactive,
        Some(Toggle::Off) => Buttons::Off,
        Some(Toggle::Flip) if prefs.buttons == Buttons::Interactive => Buttons::Off,
        Some(Toggle::Flip) => Buttons::Interactive,
        None => prefs.buttons,
    }
}

fn matched(matchup: &Matchup) -> Lens {
    Lens { mode: matchup.gauge.unwrap_or_default(), hits: matchup.hits.unwrap_or_default(), switches: Switches::default(), spirit: Switches::default(), versus: true }
}

fn switched(library: &Library, dialed: Dialed, asked: &Switched) -> Dialed {
    if asked.own.is_empty() && asked.spirit.is_empty() && asked.orbs.is_empty() {
        return dialed;
    }

    let Some(stats) = dialed_stats(library, &dialed) else { return dialed };
    let held = dialed.lens();
    let foe = dialed.versus().against(&stats);
    let offered = combat_lens::held_switches(&stats, foe);
    let toggles = foundry_orbs::toggles(&stats.orbs);
    let named = toggles.iter().filter(|(_, worn)| asked.orbs.contains(&worn.content)).map(|(switch, _)| switch);
    let switches = asked.own.iter().chain(named).fold(held.switches, |switches, switch| {
        let worn = toggles.iter().find(|(toggle, _)| toggle == switch).map(|(_, worn)| worn.toggled(Switches::default(), held.mode));
        let lit = worn.or_else(|| offered.iter().any(|(offer, _)| offer == switch).then(|| switch.by_default(held.mode)));

        if lit == Some(false) { switches.set(*switch, true) } else { switches }
    });
    let lent = dialed_spirit(library, &dialed).map_or_else(Vec::new, |spirit| combat_lens::held_switches(&spirit, foe));
    let spirit = asked.spirit.iter().filter(|switch| lent.iter().any(|(offer, _)| offer == *switch)).fold(held.spirit, |spirit, switch| {
        if switch.by_default(held.mode) { spirit } else { spirit.set(*switch, true) }
    });

    dialed.with(Lens { switches, spirit, ..held })
}

pub(super) async fn serve_cat(voice: Voice<'_>, request: Request) -> Result<(), Error> {
    let owner = voice.user().get();
    let prefs = voice.data().book.get(owner);

    voice.working().await?;

    let Some((_guard, library)) = open(voice.data(), &prefs.language).await? else {
        voice.say(prose::WARMING.said(prefs.prose)).await?;
        return Ok(());
    };
    let request = lookup::settled(request, |name| library.names_cat(name));

    if let (Some(closeness), Unit::Name(name)) = (request.search, &request.unit) {
        let found = lookup::hits(&library, Kind::Cat, &request.unit, closeness, &prefs);
        let leading = alias_choices(&library, &prefs, Scope::Only(Kind::Cat), name, closeness, &request.tail);

        if found.is_empty() && leading.is_empty() {
            return voice.say(prose::NO_CAT.said(prefs.prose)).await;
        }

        return offer(voice, prose::SEARCH_PICK.filled(prefs.prose, &[("name", name)]), false, &[(Kind::Cat, request.tail)], leading, found).await;
    }
    let Some((cat, form)) = lookup::cat_of(&library, &prefs, &request) else {
        voice.say(prose::NO_CAT.said(prefs.prose)).await?;
        return Ok(());
    };

    if !cat.forms.get(form).copied().unwrap_or(false) {
        voice.say(prose::NO_FORM.filled(prefs.prose, &[("unit", &cat.display_name(0)), ("form", FORMS.get(form).copied().unwrap_or("such"))])).await?;
        return Ok(());
    }

    match request.want {
        Want::Stats(stats) => {
            let buttoned = buttons(stats.buttons, &prefs);
            let stance = grammar::stance(stats.versus, prefs.block == Block::Versus);
            let (versus, switches, lens, asking) = match stance {
                Stance::Info => (Versus::default(), Switched::default(), Lens::default(), false),
                Stance::Versus(matchup) => {
                    let words: Vec<&str> = matchup.words.iter().map(String::as_str).collect();
                    let (versus, switches) = match grammar::versus_of(&words, &foes(&library, &prefs.aliases)) {
                        Ok(read) => read,
                        Err(word) => return voice.say(prose::NOT_A_TRAIT.filled(prefs.prose, &[("name", &word)])).await,
                    };

                    (versus, switches, matched(&matchup), matchup.ask)
                }
            };
            let level = stats.level.and_then(|level| if level == grammar::MAX { top_level(cat) } else { Some(level) });
            let (picks, spare) = orbs::sorted(&library, cat, &stats.orbs);
            let spare: Vec<&str> = spare.iter().map(String::as_str).collect();
            let typed = match (stats.talents, spare.is_empty()) {
                (held, true) => held,
                (held, false) => Some(held.unwrap_or_default().into_iter().chain(grammar::talents_of(&spare)).collect()),
            };
            let talents = match typed {
                Some(words) => match talents::levels(&library, cat, &words) {
                    Ok(levels) => talents::encoded(&levels, cat.talent_data.as_ref().map_or(0, |data| data.groups.len())),
                    Err(trouble) => {
                        voice.say(trouble.told(prefs.prose)).await?;
                        return Ok(());
                    }
                },
                None => None,
            };
            let lifted = talents.is_some() || !picks.is_empty() || stats.page == Page::Talents;
            let form = if lifted && form < TRUE_FORM && cat.forms[TRUE_FORM] { TRUE_FORM } else { form };
            let orbs = if !picks.is_empty() {
                let caps = cat.unitbuy.level_caps();
                let levels = talents.as_deref().and_then(talents::decoded);
                let shown = level.as_deref().map_or_else(|| library.level_for(cat, form, levels.as_ref()), |level| level::capped(level, caps));

                match orbs::assign(&library, cat, form, level::total(&shown, caps), &picks) {
                    Ok(slots) => slots,
                    Err(trouble) => {
                        voice.say(trouble.told(prefs.prose)).await?;
                        return Ok(());
                    }
                }
            } else {
                Vec::new()
            };

            if stats.page == Page::Talents && !talented(cat, form) {
                voice.say(Trouble::NoTalents(cat.display_name(form)).told(prefs.prose)).await?;
                return Ok(());
            }

            let sheet = Sheet { owner, id: cat.id, form, level, talents, page: stats.page, versus, lens, orbs };
            let dialed = switched(&library, Dialed::Sheet(sheet), &switches);

            match (dialed, asking) {
                (dialed, true) => ask_versus(voice, &library, dialed, buttoned).await,
                (Dialed::Sheet(sheet), false) => send_sheet(voice, Arc::clone(&library), sheet, buttoned).await,
                (Dialed::Card(_), false) => Ok(()),
            }
        }
        Want::Motion(motion) => {
            let set = cat_animation::motions(cat, form, &library.vault.vfs);
            let title = cat.display_name(form);

            animate(voice, Arc::clone(&library), Subject::Cat(cat.id, form), set, options_of(&motion, &prefs), title).await
        }
    }
}

pub(super) async fn serve_enemy(voice: Voice<'_>, request: Request) -> Result<(), Error> {
    let prefs = voice.data().book.get(voice.user().get());

    voice.working().await?;

    let Some((_guard, library)) = open(voice.data(), &prefs.language).await? else {
        voice.say(prose::WARMING.said(prefs.prose)).await?;
        return Ok(());
    };
    let request = lookup::settled(request, |name| library.names_enemy(name));

    if let (Some(closeness), Unit::Name(name)) = (request.search, &request.unit) {
        let found = lookup::hits(&library, Kind::Enemy, &request.unit, closeness, &prefs);
        let leading = alias_choices(&library, &prefs, Scope::Only(Kind::Enemy), name, closeness, &request.tail);

        if found.is_empty() && leading.is_empty() {
            return voice.say(prose::NO_ENEMY.said(prefs.prose)).await;
        }

        return offer(voice, prose::SEARCH_PICK.filled(prefs.prose, &[("name", name)]), false, &[(Kind::Enemy, request.tail)], leading, found).await;
    }
    let Some(enemy) = lookup::enemy_of(&library, &request) else {
        voice.say(prose::NO_ENEMY.said(prefs.prose)).await?;
        return Ok(());
    };

    match request.want {
        Want::Stats(stats) => {
            let buttoned = buttons(stats.buttons, &prefs);
            let (switches, lens, asking) = match grammar::stance(stats.versus, prefs.block == Block::Versus) {
                Stance::Info => (Switched::default(), Lens::default(), false),
                Stance::Versus(matchup) => (Switched { own: grammar::switches_of(&matchup.words).unwrap_or_default(), ..Switched::default() }, matched(&matchup), matchup.ask),
            };
            let (magnification, crown) = if stats.peak { peak(&library, enemy) } else { (stats.magnification, WHOLE) };
            let card = Card { owner: voice.user().get(), id: enemy.id, page: stats.page, magnification, crown, lens };
            let dialed = switched(&library, Dialed::Card(card), &switches);

            match (dialed, asking) {
                (dialed, true) => ask_versus(voice, &library, dialed, buttoned).await,
                (Dialed::Card(card), false) => send_card(voice, Arc::clone(&library), card, buttoned).await,
                (Dialed::Sheet(_), false) => Ok(()),
            }
        }
        Want::Motion(motion) => {
            let set = enemy_animation::motions(enemy, &library.vault.vfs);
            let title = enemy.display_name();

            animate(voice, Arc::clone(&library), Subject::Enemy(enemy.id), set, options_of(&motion, &prefs), title).await
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // With no flag the setting decides, and a new user's setting is the one folded button.
    // The long flags say outright; -i goes to every button, or to none from there.
    #[test]
    fn a_flag_picks_every_button_or_none_and_the_setting_picks_otherwise() {
        let held = |buttons: Buttons| Prefs { buttons, ..Prefs::default() };

        assert_eq!(buttons(None, &Prefs::default()), Buttons::Dormant);
        assert_eq!([Buttons::Dormant, Buttons::Interactive, Buttons::Off].map(|setting| buttons(None, &held(setting))), [Buttons::Dormant, Buttons::Interactive, Buttons::Off]);
        assert_eq!([Buttons::Dormant, Buttons::Interactive, Buttons::Off].map(|setting| buttons(Some(Toggle::Flip), &held(setting))), [Buttons::Interactive, Buttons::Off, Buttons::Interactive]);
        assert_eq!(buttons(Some(Toggle::On), &held(Buttons::Off)), Buttons::Interactive);
        assert_eq!(buttons(Some(Toggle::Off), &held(Buttons::Interactive)), Buttons::Off);
    }
}
