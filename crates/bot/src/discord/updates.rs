use std::mem;
use std::sync::Arc;

use tokio::task;
use tracing::{error, info};

use foundry::domains::cat::scanner::CatEntry;
use foundry::domains::stage::names::category_name;
use foundry::systems::combat::lens::Lens;

use crate::export::stage;
use crate::library::{Area, Library};
use crate::people::prefs::{FORMS, form_at_most};
use crate::people::whitelist;
use crate::prose::{self, Prose, Trouble};
use crate::request::grammar::{self, Crown, Gift, Page, Section, Strength, Talent, Tuning, Update, Versus};
use crate::request::talents;
use crate::store::cache::Cache;
use crate::store::update::{Journal, Record, SAGAS};

use super::{Context, Error, UPLOAD_LIMIT, open, rushed};
use super::statblocks::{Card, Sheet, WHOLE, card_png, peak, sheet_png, talented, top_level};
use super::voice::{Post, Voice};

const ATTACHMENTS: usize = 10;
const FIRST_CROWN: u8 = 1;

enum Item {
    Sheet(Sheet),
    Card(Card),
    Stage(String, u8),
}

impl Item {
    fn drawn(&self, library: &Library, cache: &Cache) -> Result<Vec<(Vec<u8>, String)>, Trouble> {
        match self {
            Item::Sheet(sheet) => sheet_png(library, cache, sheet).map(|file| vec![file]),
            Item::Card(card) => card_png(library, cache, card).map(|file| vec![file]),
            Item::Stage(code, crown) => stage::pages(library, cache, code, *crown),
        }
    }
}

struct Bundle {
    header: String,
    items: Vec<Item>,
}

fn leveled(cat: &CatEntry, tuning: &Tuning) -> Option<String> {
    tuning.level.as_ref().and_then(|level| if level == grammar::MAX { top_level(cat) } else { Some(level.clone()) })
}

fn gifted(library: &Library, cat: &CatEntry, form: usize, gift: Gift) -> Option<String> {
    let preset = match gift {
        Gift::All => Talent::All,
        Gift::Standard => Talent::Standard,
        Gift::Ultra => Talent::Ultra,
        Gift::None => return None,
    };
    let levels = talents::levels(library, cat, &[preset]).ok().filter(|_| talented(cat, form))?;

    talents::encoded(&levels, cat.talent_data.as_ref().map_or(0, |data| data.groups.len()))
}

fn sheet(owner: u64, cat: &CatEntry, form: usize, page: Page, level: Option<String>, talents: Option<String>) -> Option<Item> {
    (page != Page::Talents || talented(cat, form)).then(|| Item::Sheet(Sheet { owner, id: cat.id, form, level, talents, page, versus: Versus::default(), lens: Lens::default(), orbs: Vec::new() }))
}

fn initials(name: &str) -> String {
    name.split_whitespace().filter_map(|word| word.chars().next()).collect()
}

fn chapter(area: &Area<'_>) -> String {
    format!("{} ({} {})", area.name(), initials(category_name(area.category())), area.id.map + 1)
}

fn saga(area: &Area<'_>) -> (usize, u32) {
    (SAGAS.iter().position(|saga| *saga == area.id.category).unwrap_or(SAGAS.len()), area.id.map)
}

fn chapters<'a>(library: &'a Library, codes: impl Iterator<Item = &'a String>) -> Vec<Area<'a>> {
    let mut areas: Vec<Area<'a>> = codes.filter_map(|code| library.map(code)).collect();

    areas.sort_by_key(saga);
    areas
}

fn story(library: &Library, record: &Record, tuning: &Tuning) -> Vec<Bundle> {
    let wanted = match tuning.crown {
        None | Some(Crown::Set(FIRST_CROWN)) => None,
        Some(Crown::Set(crown)) => Some(crown),
        Some(Crown::Newest) => match record.crowned.values().map(|(_, after)| *after).max() {
            Some(crown) => Some(crown),
            None => return Vec::new(),
        },
    };
    let areas = match wanted {
        None => chapters(library, record.maps.iter()),
        Some(crown) => chapters(library, record.crowned.iter().filter(|(_, (before, after))| *before < crown && crown <= *after).map(|(code, _)| code)),
    };

    areas
        .iter()
        .map(|area| {
            let stages = library.map_stages(area);
            let items = stages.iter().filter_map(|found| stage::crown(found.stage, wanted.map(|crown| crown - 1)).ok().map(|crown| Item::Stage(found.code(), crown))).collect();

            Bundle { header: chapter(area), items }
        })
        .filter(|bundle| !bundle.items.is_empty())
        .collect()
}

fn gathered(library: &Library, record: &Record, section: Section, tuning: &Tuning, owner: u64) -> Vec<Bundle> {
    let highest = FORMS.len() - 1;
    let items: Vec<Item> = match section {
        Section::Cats => record
            .cats
            .iter()
            .filter_map(|id| library.cat(*id))
            .filter_map(|cat| sheet(owner, cat, form_at_most(tuning.form.unwrap_or(highest), &cat.forms), tuning.page.unwrap_or_default(), leveled(cat, tuning), None))
            .collect(),
        Section::Forms => record
            .forms
            .iter()
            .filter(|(id, _)| !record.cats.contains(id))
            .filter_map(|(id, form)| library.cat(*id).filter(|cat| cat.forms[*form]).map(|cat| (cat, *form)))
            .filter_map(|(cat, form)| sheet(owner, cat, form, tuning.page.unwrap_or_default(), leveled(cat, tuning), gifted(library, cat, form, tuning.talents.unwrap_or(Gift::All))))
            .collect(),
        Section::Talents => record
            .talents
            .iter()
            .filter_map(|id| library.cat(*id))
            .map(|cat| (cat, form_at_most(highest, &cat.forms)))
            .filter(|(cat, form)| talented(cat, *form))
            .filter_map(|(cat, form)| sheet(owner, cat, form, tuning.page.unwrap_or(Page::Talents), leveled(cat, tuning), gifted(library, cat, form, Gift::All)))
            .collect(),
        Section::Enemies => record
            .enemies
            .iter()
            .filter_map(|id| library.enemy(*id))
            .map(|enemy| {
                let (magnification, crown) = match tuning.magnification {
                    Some(Strength::Pair(hitpoints, attack)) => (Some((hitpoints, attack)), WHOLE),
                    Some(Strength::Peak) => peak(library, enemy),
                    None => (None, WHOLE),
                };

                Item::Card(Card { owner, id: enemy.id, page: tuning.page.unwrap_or_default(), magnification, crown, lens: Lens::default() })
            })
            .collect(),
        Section::Story => return story(library, record, tuning),
    };

    if items.is_empty() { Vec::new() } else { vec![Bundle { header: section.title().to_owned(), items }] }
}

async fn flushed(voice: Voice<'_>, header: &mut Option<String>, batch: &mut Vec<(Vec<u8>, String)>) -> Result<(), Error> {
    if batch.is_empty() {
        return Ok(());
    }

    voice.post(Post { text: header.take().unwrap_or_default(), ..Post::files(mem::take(batch)) }).await.map(|_| ())
}

async fn delivered(voice: Voice<'_>, library: &Arc<Library>, bundle: Bundle, prose: Prose) -> Result<(), Error> {
    let mut header = Some(format!("## {}", bundle.header));
    let mut batch: Vec<(Vec<u8>, String)> = Vec::new();
    let mut undrawn = 0;

    for item in bundle.items {
        let drawn = {
            let (library, cache) = (Arc::clone(library), Arc::clone(&voice.data().cache));

            rushed(voice.data(), move || item.drawn(&library, &cache)).await?
        };
        let files = match drawn {
            Ok(files) => files,
            Err(trouble) => {
                if let Some(reason) = trouble.unexpected() {
                    error!(section = bundle.header, "A picture of an update could not be drawn: {}", reason);
                }

                undrawn += 1;
                continue;
            }
        };

        for file in files {
            if file.0.len() > UPLOAD_LIMIT {
                undrawn += 1;
                continue;
            }

            if batch.len() == ATTACHMENTS || batch.iter().map(|(bytes, _)| bytes.len()).sum::<usize>() + file.0.len() > UPLOAD_LIMIT {
                flushed(voice, &mut header, &mut batch).await?;
            }

            batch.push(file);
        }
    }

    flushed(voice, &mut header, &mut batch).await?;

    if undrawn > 0 {
        let lead = header.take().map(|header| format!("{header}\n")).unwrap_or_default();

        voice.say(format!("{lead}{}", prose::UPDATE_UNDRAWN.filled(prose, &[("count", &undrawn.to_string())]))).await?;
    }

    Ok(())
}

pub(super) async fn serve_update(ctx: Context<'_>, text: &str) -> Result<(), Error> {
    let voice = Voice::Command(ctx);
    let owner = voice.user().get();
    let prefs = voice.data().book.get(owner);

    if !whitelist::trusts(owner) {
        return voice.say(prose::UPDATE_LOCKED.said(prefs.prose)).await;
    }

    let asked = match grammar::update(text) {
        Ok(asked) => asked,
        Err(hint) => return voice.say(hint).await,
    };
    let (plan, region): (Vec<(Section, Tuning)>, _) = match asked {
        Update::One(section, tuning) => {
            let region = tuning.region;

            (vec![(section, tuning)], region)
        }
        Update::Every(region) => (Section::ALL.into_iter().map(|section| (section, Tuning::default())).collect(), region),
    };

    voice.working().await?;

    let Some((_guard, library)) = open(voice.data(), &prefs.language).await? else {
        return voice.say(prose::WARMING.said(prefs.prose)).await;
    };
    let journal = task::spawn_blocking(Journal::open).await?;
    let Some(line) = region.or_else(|| journal.newest()) else {
        return voice.say(prose::UPDATE_EMPTY.said(prefs.prose)).await;
    };
    let record = journal.record(line);

    if record.is_empty() {
        return voice.say(prose::UPDATE_EMPTY_REGION.filled(prefs.prose, &[("region", line.label())])).await;
    }

    let _rush = voice.data().queue.rush();

    info!(user = owner, sections = plan.len(), region = line.label(), version = record.label, "An update is being drawn");

    for (section, tuning) in plan {
        let bundles = gathered(&library, record, section, &tuning, owner);

        if bundles.is_empty() {
            voice.say(prose::UPDATE_NOTHING.filled(prefs.prose, &[("section", section.title()), ("region", line.label())])).await?;
            continue;
        }

        for bundle in bundles {
            delivered(voice, &library, bundle, prefs.prose).await?;
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    // The saga's short name comes from the category's own name, so a renamed or new saga needs no list here.
    #[test]
    fn a_saga_is_shortened_to_its_initials() {
        assert_eq!(SAGAS.iter().map(|saga| initials(category_name(saga))).collect::<Vec<_>>(), ["SoL", "UL", "ZL"]);
    }
}
