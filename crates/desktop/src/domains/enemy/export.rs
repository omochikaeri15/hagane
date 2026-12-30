use codex::combat::Body;
use foundry::common::context::GlobalContext;
use foundry::systems::combat::lens::Lens;
use foundry::systems::combat::registry::Magnification;
use foundry::domains::enemy::scanner::EnemyEntry;
use foundry::domains::enemy::statblock::{self, Subject};
use foundry::domains::settings::Settings;
use foundry::systems::loadout::Export;
use foundry::Vault;

use crate::common::SpriteSheet;
use crate::widget::statblock_export::{Output, Request};

use super::DetailTab;

pub(super) struct Ctx<'a> {
    pub(super) tab: DetailTab,
    pub(super) enemy: &'a EnemyEntry,
    pub(super) magnification: Magnification,
    pub(super) sheets: &'a [SpriteSheet],
    pub(super) global: GlobalContext<'a>,
    pub(super) settings: &'a Settings,
    pub(super) vault: &'a Vault,
    pub(super) lens: Lens,
    pub(super) target: Body,
}

pub(super) fn output(ctx: Ctx<'_>, export: Export) -> Option<Output> {
    request(ctx, export).map(Output::Image)
}

fn request(ctx: Ctx<'_>, export: Export) -> Option<Request> {
    match ctx.tab {
        DetailTab::Abilities => {
            let subject = Subject {
                enemy: ctx.enemy,
                magnification: ctx.magnification,
                show_invalid: ctx.settings.show_invalid_enemies(),
                global: ctx.global,
                vault: ctx.vault,
                lens: ctx.lens,
            };

            Some(match export {
                Export::Graph => Request::graph(statblock::graph(subject, ctx.target), ctx.sheets, ctx.settings),
                Export::Image | Export::Yaml | Export::WikiText => Request::statblock(statblock::build(subject), ctx.sheets, ctx.settings),
            })
        }
        DetailTab::Details => Some(Request::details(statblock::details(ctx.enemy, ctx.global), ctx.settings)),
        DetailTab::Animation => None,
    }
}
