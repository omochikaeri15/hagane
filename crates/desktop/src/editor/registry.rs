use std::borrow::Cow;
use std::path::Path;

use foundry::common::system::architecture;
use foundry::domains::settings::EditorMode;
use foundry::systems::editor::maker::VANILLA_NOTICE;
use foundry::systems::editor::plans::{cat_plan, combo_roll_in, enemy_plan, level_plan, mount, plans, Mount};
use foundry::systems::editor::tables::ANIMATION_TITLE;
use foundry::Vfs;

pub(crate) use foundry::systems::editor::registry::*;

use crate::app::Page;
use crate::common::feedback::{LOCKED_NOTICE, NO_FFMPEG_NOTICE};

use foundry::systems::animation::authoring;

use crate::domains::studio;

use super::{classify, figures, ground, nameplate, portrait, prose, Action, AnimTarget, CatTarget, Context, EnemyTarget, FileTarget, Format, GroundTarget, Item, LevelTarget, MakeTarget, Offer, ProseTarget, Scope};

const BINARY_NOTICE: &str = "Cannot open binary format";
const NO_CHANNEL_NOTICE: &str = "This part has no channels in this animation";
const REMOVE_MEMBER_LABEL: &str = "Remove from Lineup";
const UNALIGNED_NOTICE: &str = "This model declares no unit divisors, and the revision that reads offsets reads those too";
const NO_OFFSET_NOTICE: &str = "This model declares no offset rows to remove";
const NOT_DRAWN_NOTICE: &str = "This part is not drawn on the current frame";
const EVERY_CHANNEL_NOTICE: &str = "This part already has every channel";
const NO_MOTION_NOTICE: &str = "Select an animation to add channels";
const NO_MOD_NOTICE: &str =
    "Creating a stage writes new files, so it needs an active Mod to write them into";
const BANNERS_TITLE: &str = "Banners";
const SOUND_EXTENSIONS: [&str; 2] = ["ogg", "caf"];
const MP3_EXTENSION: &str = "mp3";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Verb {
    Edit,
    Replace,
    Create,
    Write,
    Open,
    Find,
    Add,
    Sync,
    Delete,
}

impl Verb {
    fn nested(self) -> &'static str {
        match self {
            Verb::Edit => "Edit in app",
            Verb::Replace => "Replace from disk",
            Verb::Create => "Create with sprite",
            Verb::Write => "Create with text",
            Verb::Open => "Open in program",
            Verb::Find => "Find in folder",
            Verb::Add => "Add to mod",
            Verb::Sync => "Sync from game",
            Verb::Delete => "Delete from disk",
        }
    }

    fn flat(self, name: &str, mount: &str) -> String {
        match self {
            Verb::Edit => format!("Edit \"{name}\" in \"{mount}\""),
            Verb::Replace => format!("Replace \"{name}\" in \"{mount}\""),
            Verb::Create => format!("Create \"{name}\" with sprite in \"{mount}\""),
            Verb::Write => format!("Create \"{name}\" with text in \"{mount}\""),
            Verb::Open => format!("Open \"{name}\" in \"{mount}\""),
            Verb::Find => format!("Find \"{name}\" in \"{mount}\""),
            Verb::Add => format!("Add \"{name}\" to \"{mount}\""),
            Verb::Sync => format!("Sync \"{name}\" with game in \"{mount}\""),
            Verb::Delete => format!("Delete \"{name}\" from \"{mount}\""),
        }
    }

    fn label(self, name: &str, mount: &Mount<'_>, labeling: Labeling) -> String {
        match labeling {
            Labeling::Verbose => self.flat(name, mount.name),
            Labeling::Terse => self.nested().to_owned(),
            Labeling::Named => name.to_owned(),
        }
    }
}

fn absent(mount: &Mount<'_>) -> String {
    format!("File does not exist in \"{}\"", mount.name)
}

fn manage(subject: &str, mount: &Mount<'_>) -> String {
    format!("Manage \"{subject}\" in \"{}\"", mount.name)
}

#[derive(Clone, Copy)]
enum Confirm {
    Never,
    Overwrite,
}

#[derive(Clone, Copy)]
enum Style {
    Flat,
    Nested,
}

impl Style {
    fn for_payloads(payloads: &[Payload<'_>]) -> Self {
        let live = payloads.iter().filter(|payload| !payload.scopes.is_empty()).count();

        if live > 1 { Style::Nested } else { Style::Flat }
    }
}

#[derive(Clone, Copy)]
enum Labeling {
    Verbose,
    Terse,
    Named,
}

trait Offered {
    fn item(&self, label: String, action: Action, confirm: Confirm) -> Item;
}

impl Offered for Mount<'_> {
    fn item(&self, label: String, action: Action, confirm: Confirm) -> Item {
        if self.locked {
            return Item::disabled(label, LOCKED_NOTICE);
        }

        let item = Item::new(label, action);

        match confirm {
            Confirm::Overwrite => item.confirming(),
            Confirm::Never if self.target.is_none() => item.confirming(),
            Confirm::Never => item,
        }
    }
}

enum Primary<'a> {
    Replace,
    Animation(&'a AnimTarget),
    Cat(&'a CatTarget),
    Enemy(&'a EnemyTarget),
    Prose(&'a ProseTarget),
    Level(&'a LevelTarget),
    Ground(&'a GroundTarget),
    Listed,
    Unsupported(Verb),
}

enum Listed {
    Figures(figures::Plan),
    Prose(prose::Plan),
}

struct Payload<'a> {
    key: &'a str,
    title: Option<&'a str>,
    mount: Mount<'a>,
    scopes: Vec<Scope<'a>>,
    primary: Primary<'a>,
    values: EditorMode,
    sitters: Vec<portrait::Sitter>,
    scribe: Option<&'a nameplate::Brief>,
    picks: Vec<Vec<(String, Listed)>>,
}

pub(super) fn items(context: &Context, vfs: &Vfs) -> Vec<Item> {
    let mut items = Vec::new();

    if context.page == Page::Files
        && let Some(file) = context.file.as_ref()
    {
        files(&mut items, file);

        return items;
    }

    if let Some(target) = context.offsets.as_ref() {
        return offsets(target);
    }

    if let Some(target) = context.channels.as_ref() {
        return channels(&target.channels);
    }

    if let Some(target) = context.making.as_ref() {
        items.extend(making(target));
    }

    if let Some(cell) = context.lineup {
        items.push(Item::new(REMOVE_MEMBER_LABEL.to_owned(), Action::DropMember { cell }));
    }

    let payloads = payloads(context, vfs);
    let style = Style::for_payloads(&payloads);

    for payload in &payloads {
        items.extend(payload.render(style, vfs));
    }

    items
}

fn making(target: &MakeTarget) -> Vec<Item> {
    let mut items = Vec::new();

    for (offer, what) in [(&target.add_stage, "stage"), (&target.add_map, "map")] {
        match offer {
            Offer::Ready(held) => {
                let seat = mount(held.target_mod.as_deref(), held.unlocked);

                items.push(match seat.target {
                    Some(_) => Item::new(format!("New \"{}\"", held.subject()), Action::Make(held.clone())),
                    None => Item::disabled(format!("New {what}"), NO_MOD_NOTICE),
                });
            }
            Offer::Barred(bar) => items.push(Item::disabled(format!("New {what}"), bar.notice())),
            Offer::Hidden => {}
        }
    }

    for (offer, what) in [(&target.drop_stage, "stage"), (&target.drop_map, "map")] {
        match offer {
            Offer::Ready(held) => {
                let seat = mount(held.target_mod.as_deref(), held.unlocked);
                let label = format!("Remove \"{}\" from \"{}\"", held.subject(), seat.name);

                if seat.target.is_some() && held.vanilla {
                    items.push(Item::disabled(label, VANILLA_NOTICE));

                    continue;
                }

                items.push(seat.item(label, Action::Unmake(held.clone()), Confirm::Overwrite));
            }
            Offer::Barred(bar) => items.push(Item::disabled(format!("Remove {what}"), bar.notice())),
            Offer::Hidden => {}
        }
    }

    items
}

fn offsets(target: &studio::Offsets) -> Vec<Item> {
    let label = format!("New offset at \"Row {}\"", target.rows);

    let adding = match target.addable {
        true => Item::new(label, Action::AddOffset),
        false => Item::disabled(label, UNALIGNED_NOTICE),
    };

    let dropping = match target.rows {
        0 => Item::disabled("No offsets".to_owned(), NO_OFFSET_NOTICE),
        1 => Item::new("Remove \"Row 0\"".to_owned(), Action::DropOffset { row: 0 }).confirming(),
        rows => Item::list(
            "Remove offset".to_owned(),
            (0..rows)
                .map(|row| {
                    Item::new(format!("Row {row}"), Action::DropOffset { row }).confirming_terse()
                })
                .collect(),
        ),
    };

    vec![adding, dropping]
}

fn channels(target: &studio::Channels) -> Vec<Item> {
    let part = target.part;
    let subject = &target.label;
    let held = &target.present;

    let absent: Vec<(i32, String)> = authoring::kinds()
        .into_iter()
        .filter(|kind| !held.iter().any(|(known, _)| known == kind))
        .map(|kind| (kind, authoring::kind_label(kind).to_owned()))
        .collect();

    let adding = match (target.channeled, absent.as_slice()) {
        (false, _) => Item::disabled(format!("Add channel to \"{subject}\""), NO_MOTION_NOTICE),
        (_, []) => Item::disabled(format!("Add channel to \"{subject}\""), EVERY_CHANNEL_NOTICE),
        (_, [(kind, label)]) => Item::new(
            format!("Add \"{label}\" to \"{subject}\""),
            Action::AddChannel { part, kind: *kind },
        ),
        _ => Item::list(
            format!("Add channel to \"{subject}\""),
            absent
                .into_iter()
                .map(|(kind, label)| Item::new(label, Action::AddChannel { part, kind }))
                .collect(),
        ),
    };

    let dropping = match held.as_slice() {
        [] => Item::disabled(format!("Remove channel from \"{subject}\""), NO_CHANNEL_NOTICE),
        [(kind, track)] => Item::new(
            format!("Remove \"{}\" from \"{subject}\"", authoring::kind_label(*kind)),
            Action::DropChannel { track: *track },
        )
        .confirming(),
        _ => Item::list(
            format!("Remove channel from \"{subject}\""),
            held.iter()
                .map(|(kind, track)| {
                    Item::new(authoring::kind_label(*kind).to_owned(), Action::DropChannel { track: *track })
                        .confirming_terse()
                })
                .collect(),
        ),
    };

    let finding = match target.locatable {
        true => Item::new(format!("Find \"{subject}\""), Action::Locate { part }),
        false => Item::disabled(format!("Find \"{subject}\""), NOT_DRAWN_NOTICE),
    };

    vec![
        finding,
        Item::new(format!("New part in \"{subject}\""), Action::AddPart { parent: Some(part) }),
        adding,
        dropping,
        Item::new(format!("Delete \"{subject}\""), Action::DropPart { part }).confirming(),
    ]
}

fn payloads<'a>(context: &'a Context, vfs: &Vfs) -> Vec<Payload<'a>> {
    let mut payloads = Vec::new();

    if let Some(target) = context.animation.as_ref() {
        let mount = mount(target.active_mod.as_deref(), target.unlocked);

        payloads.push(Payload {
            key: target.asset.key(),
            title: Some(ANIMATION_TITLE),
            scopes: target.scopes(mount.target.is_some()),
            mount,
            primary: Primary::Animation(target),
            picks: Vec::new(),
            values: context.values,
            sitters: Vec::new(),
            scribe: None,
        });
    }

    if context.page == Page::Cats {
        for cat in &context.cats {
            let mount = mount(cat.active_mod.as_deref(), cat.unlocked);
            let present = present(&mount, cat.mod_copy.as_deref(), Some(&cat.source));

            payloads.push(Payload {
                key: &cat.file,
                title: Some(figures::Subject::Cat.title()),
                scopes: vec![Scope { name: &cat.file, source: Some(&cat.source), present, title: None }],
                mount,
                primary: Primary::Cat(cat),
                picks: Vec::new(),
                values: context.values,
            sitters: Vec::new(),
            scribe: None,
            });
        }
    }

    if context.page == Page::Enemies {
        for enemy in &context.enemies {
            let mount = mount(enemy.active_mod.as_deref(), enemy.unlocked);
            let present = present(&mount, enemy.mod_copy.as_deref(), Some(&enemy.source));

            payloads.push(Payload {
                key: &enemy.file,
                title: Some(figures::Subject::Enemy.title()),
                scopes: vec![Scope { name: &enemy.file, source: Some(&enemy.source), present, title: None }],
                mount,
                primary: Primary::Enemy(enemy),
                picks: Vec::new(),
                values: context.values,
            sitters: Vec::new(),
            scribe: None,
            });
        }
    }

    if let Some(icon) = context.icon.as_ref() {
        let mount = mount(icon.active_mod.as_deref(), icon.unlocked);
        let scopes = icon.asset.scopes(mount.target.is_some());

        payloads.push(Payload {
            key: &icon.asset.internal,
            title: Some(icon.title),
            sitters: scopes.iter().map(|_| icon.sitter.clone()).collect(),
            scribe: None,
            scopes,
            mount,
            primary: Primary::Replace,
            picks: Vec::new(),
            values: context.values,
        });
    }

    for target in &context.images {
        let mount = mount(target.active_mod.as_deref(), target.unlocked);

        payloads.push(Payload {
            key: target.asset.key(),
            title: Some(target.title),
            scopes: target.asset.scopes(mount.target.is_some()),
            mount,
            primary: Primary::Replace,
            picks: Vec::new(),
            values: context.values,
            sitters: Vec::new(),
            scribe: Some(&target.brief),
        });
    }

    if let Some(banner) = context.banner.as_ref() {
        let mount = mount(banner.active_mod.as_deref(), banner.unlocked);

        payloads.push(Payload {
            key: &banner.key,
            title: Some(BANNERS_TITLE),
            scopes: banner.scopes(mount.target.is_some()),
            sitters: banner.sitters(mount.target.is_some()),
            scribe: None,
            mount,
            primary: Primary::Replace,
            picks: Vec::new(),
            values: context.values,
        });
    }

    for target in &context.levels {
        let mount = mount(target.active_mod.as_deref(), target.unlocked);

        payloads.push(Payload {
            key: target.asset.key(),
            title: Some(target.subject.title()),
            scopes: target.asset.scopes(mount.target.is_some()),
            mount,
            primary: Primary::Level(target),
            picks: Vec::new(),
            values: context.values,
            sitters: Vec::new(),
            scribe: None,
        });
    }

    if let Some((_, first)) = context.combos.as_ref().and_then(|list| list.setups.first()) {
        let mount = mount(first.active_mod.as_deref(), first.unlocked);
        let scopes = first.asset.scopes(mount.target.is_some());
        let setups = context.combos.as_ref().map_or(&[][..], |list| list.setups.as_slice());
        let picks = scopes
            .iter()
            .map(|scope| {
                setups
                    .iter()
                    .filter_map(|(label, level)| {
                        let plan = level_plan(level, scope, mount.target.map(str::to_owned), context.values)?;

                        Some((label.clone(), Listed::Figures(plan)))
                    })
                    .collect()
            })
            .collect();

        payloads.push(Payload {
            key: first.asset.key(),
            title: Some(first.subject.title()),
            scopes,
            mount,
            primary: Primary::Listed,
            picks,
            values: context.values,
            sitters: Vec::new(),
            scribe: None,
        });
    }

    for target in &context.assets {
        let mount = mount(target.active_mod.as_deref(), target.unlocked);

        payloads.push(Payload {
            key: target.asset.key(),
            title: None,
            scopes: target.asset.scopes(mount.target.is_some()),
            mount,
            primary: Primary::Unsupported(Verb::Edit),
            picks: Vec::new(),
            values: context.values,
            sitters: Vec::new(),
            scribe: None,
        });
    }

    if let Some(target) = context.ground.as_ref() {
        let mount = mount(target.active_mod.as_deref(), target.unlocked);
        let present = present(&mount, target.mod_copy.as_deref(), target.game.as_deref());
        let scopes = vec![Scope { name: target.file.as_str(), source: target.game.as_deref(), present, title: None }];

        payloads.push(Payload {
            key: target.file.as_str(),
            title: Some(ground::TITLE),
            scopes,
            mount,
            primary: Primary::Ground(target),
            picks: Vec::new(),
            values: context.values,
            sitters: Vec::new(),
            scribe: None,
        });
    }

    for target in &context.prose {
        let mount = mount(target.active_mod.as_deref(), target.unlocked);

        payloads.push(Payload {
            key: target.asset.key(),
            title: Some(target.subject.title()),
            scopes: target.asset.scopes(mount.target.is_some()),
            mount,
            primary: Primary::Prose(target),
            picks: Vec::new(),
            values: context.values,
            sitters: Vec::new(),
            scribe: None,
        });
    }

    if let Some((_, _, first)) = context.combos.as_ref().and_then(|list| list.names.first()) {
        let mount = mount(first.active_mod.as_deref(), first.unlocked);
        let scopes = first.asset.scopes(mount.target.is_some());
        let names = context.combos.as_ref().map_or(&[][..], |list| list.names.as_slice());
        let roll: Vec<(usize, String)> = names.iter().map(|(line, title, _)| (*line, title.clone())).collect();
        let picks = scopes
            .iter()
            .map(|scope| {
                let labels = scope
                    .present
                    .or(scope.source)
                    .map_or_else(|| roll.iter().map(|(_, title)| title.clone()).collect(), |path| combo_roll_in(vfs, &roll, path));

                names
                    .iter()
                    .zip(labels)
                    .filter_map(|((_, _, target), label)| {
                        let plan = plans(vfs, target, std::slice::from_ref(scope), mount.target, context.values).pop().flatten()?;

                        Some((label, Listed::Prose(plan)))
                    })
                    .collect()
            })
            .collect();

        payloads.push(Payload {
            key: first.asset.key(),
            title: Some(first.subject.title()),
            scopes,
            mount,
            primary: Primary::Listed,
            picks,
            values: context.values,
            sitters: Vec::new(),
            scribe: None,
        });
    }

    payloads
}

impl<'a> Payload<'a> {
    fn render(&self, style: Style, vfs: &Vfs) -> Vec<Item> {
        if self.scopes.is_empty() {
            return Vec::new();
        }

        let mut plans = match self.primary {
            Primary::Prose(target) => plans(vfs, target, &self.scopes, self.mount.target, self.values),
            _ => Vec::new(),
        };

        match (style, self.picks.is_empty()) {
            (Style::Flat, true) => self.flat(&mut plans),
            _ => vec![self.nested(&mut plans)],
        }
    }

    fn flat(&self, plans: &mut [Option<prose::Plan>]) -> Vec<Item> {
        if let [only] = self.scopes.as_slice() {
            return self.bare(0, only, plans, Labeling::Verbose);
        }

        let mut columns: Vec<(Verb, Vec<(&Scope<'a>, Item)>)> = Vec::new();

        for (at, scope) in self.scopes.iter().enumerate() {
            for (verb, item) in self.verbs(at, scope, plans, Labeling::Named) {
                match columns.iter_mut().find(|(known, _)| *known == verb) {
                    Some((_, listed)) => listed.push((scope, item)),
                    None => columns.push((verb, vec![(scope, item)])),
                }
            }
        }

        let subject = self.subject();

        columns
            .into_iter()
            .filter_map(|(verb, mut listed)| {
                if listed.len() > 1 {
                    let items = listed.into_iter().map(|(_, item)| item).collect();

                    return Some(Item::list(verb.flat(&subject, self.mount.name), items));
                }

                listed.pop().map(|(scope, only)| {
                    let named = verb.flat(&self.full(scope), self.mount.name);

                    only.relabel(named)
                })
            })
            .collect()
    }

    fn nested(&self, plans: &mut [Option<prose::Plan>]) -> Item {
        let children = match self.scopes.as_slice() {
            [only] => self.bare(0, only, plans, Labeling::Terse),
            scopes => {
                let mut per_file = Vec::with_capacity(scopes.len());

                for (at, scope) in scopes.iter().enumerate() {
                    per_file.push(Item::list(
                        self.short(scope).into_owned(),
                        self.bare(at, scope, plans, Labeling::Terse),
                    ));
                }

                per_file
            }
        };

        Item::list(manage(&self.subject(), &self.mount), children)
    }

    fn bare(
        &self,
        at: usize,
        scope: &Scope<'_>,
        plans: &mut [Option<prose::Plan>],
        labeling: Labeling,
    ) -> Vec<Item> {
        self.verbs(at, scope, plans, labeling).into_iter().map(|(_, item)| item).collect()
    }

    fn subject(&self) -> String {
        if let [only] = self.scopes.as_slice() {
            return self.full(only).into_owned();
        }

        self.title.filter(|_| self.values == EditorMode::Resolved).map_or_else(
            || {
                Path::new(self.key)
                    .file_stem()
                    .map_or_else(|| self.key.to_owned(), |stem| stem.to_string_lossy().into_owned())
            },
            str::to_owned,
        )
    }

    fn resolved(&self, scope: &Scope<'a>) -> Option<&'a str> {
        (self.values == EditorMode::Resolved).then(|| scope.title.or(self.title)).flatten()
    }

    fn shared(&self, title: &str) -> bool {
        self.scopes.iter().filter(|scope| self.resolved(scope) == Some(title)).count() > 1
    }

    fn short(&self, scope: &Scope<'a>) -> Cow<'a, str> {
        let Some(title) = self.resolved(scope) else {
            return Cow::Borrowed(scope.name);
        };

        if !self.shared(title) {
            return Cow::Borrowed(title);
        }

        Cow::Borrowed(language(scope.name).unwrap_or(scope.name))
    }

    fn full(&self, scope: &Scope<'a>) -> Cow<'a, str> {
        let Some(title) = self.resolved(scope) else {
            return Cow::Borrowed(scope.name);
        };

        if !self.shared(title) {
            return Cow::Borrowed(title);
        }

        language(scope.name).map_or(Cow::Borrowed(scope.name), |language| Cow::Owned(format!("{title} ({language})")))
    }

    fn verbs(
        &self,
        at: usize,
        scope: &Scope<'_>,
        plans: &mut [Option<prose::Plan>],
        labeling: Labeling,
    ) -> Vec<(Verb, Item)> {
        let mut items = Vec::new();
        let target_mod = self.mount.target.map(str::to_owned);

        let name = match labeling {
            Labeling::Named => self.short(scope),
            Labeling::Verbose | Labeling::Terse => self.full(scope),
        };

        match self.primary {
            Primary::Unsupported(verb) => {
                items.push((verb, Item::unsupported(verb.label(&name, &self.mount, labeling))));
            }
            Primary::Listed => {
                for (label, listed) in self.picks.get(at).into_iter().flatten() {
                    let action = match listed {
                        Listed::Figures(plan) => Action::EditFigures(plan.clone()),
                        Listed::Prose(plan) => Action::EditProse(plan.clone()),
                    };

                    items.push((Verb::Edit, self.mount.item(label.clone(), action, Confirm::Never)));
                }
            }
            Primary::Ground(target) => {
                let plan = ground::plan(
                    target.label.clone(),
                    target.file.clone(),
                    target.game.clone(),
                    target_mod.clone(),
                    self.values,
                    target.castle,
                );

                items.push((
                    Verb::Edit,
                    self.mount.item(
                        Verb::Edit.label(&name, &self.mount, labeling),
                        Action::EditGround(plan),
                        Confirm::Never,
                    ),
                ));
            }
            Primary::Level(level) => {
                if let Some(plan) = level_plan(level, scope, target_mod, self.values) {
                    items.push((
                        Verb::Edit,
                        self.mount.item(
                            Verb::Edit.label(&name, &self.mount, labeling),
                            Action::EditFigures(plan),
                            Confirm::Never,
                        ),
                    ));
                }
            }
            Primary::Animation(target) => {
                let plan = super::anim_plan(target, self.mount.target.map(str::to_owned));
                let item =
                    Item::new(Verb::Edit.label(&name, &self.mount, labeling), Action::EditAnimation(plan));

                let item = match (self.mount.target, self.mount.locked) {
                    (None, false) => item.confirming(),
                    _ => item,
                };

                items.push((Verb::Edit, item));
            }
            Primary::Replace => items.push((Verb::Replace, replace(scope, &name, &self.mount, labeling))),
            Primary::Cat(cat) => items.push((
                Verb::Edit,
                self.mount.item(
                    Verb::Edit.label(&name, &self.mount, labeling),
                    Action::EditFigures(cat_plan(cat, target_mod, self.values)),
                    Confirm::Never,
                ),
            )),
            Primary::Enemy(enemy) => items.push((
                Verb::Edit,
                self.mount.item(
                    Verb::Edit.label(&name, &self.mount, labeling),
                    Action::EditFigures(enemy_plan(enemy, target_mod, self.values)),
                    Confirm::Never,
                ),
            )),
            Primary::Prose(_) => {
                if let Some(plan) = plans.get_mut(at).and_then(Option::take) {
                    items.push((
                        Verb::Edit,
                        self.mount.item(
                            Verb::Edit.label(&name, &self.mount, labeling),
                            Action::EditProse(plan),
                            Confirm::Never,
                        ),
                    ));
                }
            }
        }

        if let Some(sitter) = self.sitters.get(at) {
            items.push((Verb::Create, create(sitter, scope, &name, &self.full(scope), &self.mount, labeling)));
        }

        if let Some(brief) = self.scribe {
            items.push((Verb::Write, write(brief, scope, &name, &self.full(scope), &self.mount, labeling)));
        }

        items.push((Verb::Open, open(scope, &name, &self.mount, labeling)));
        items.push((Verb::Find, find(scope, &name, &self.mount, labeling)));
        items.extend(sync(scope, &name, &self.mount, labeling).map(|item| (Verb::Sync, item)));
        items.push((Verb::Delete, delete(scope, &name, &self.mount, labeling)));

        items
    }
}

fn open(scope: &Scope<'_>, name: &str, mount: &Mount<'_>, labeling: Labeling) -> Item {
    let label = Verb::Open.label(name, mount, labeling);

    let Some(path) = scope.present else {
        return Item::disabled(label, absent(mount));
    };

    match classify(path) {
        Format::Binary => Item::disabled(label, BINARY_NOTICE),
        Format::Text | Format::Image => Item::new(label, Action::Open { source: path.to_path_buf() }),
    }
}

fn find(scope: &Scope<'_>, name: &str, mount: &Mount<'_>, labeling: Labeling) -> Item {
    let label = Verb::Find.label(name, mount, labeling);

    let Some(path) = scope.present else {
        return Item::disabled(label, absent(mount));
    };

    Item::new(label, Action::Find { source: path.to_path_buf() })
}

fn replace(scope: &Scope<'_>, name: &str, mount: &Mount<'_>, labeling: Labeling) -> Item {
    let label = Verb::Replace.label(name, mount, labeling);

    if mount.locked {
        return Item::disabled(label, LOCKED_NOTICE);
    }

    let Some(target_mod) = mount.target else {
        let Some(path) = scope.present else {
            return Item::disabled(label, absent(mount));
        };

        let action = Action::Replace { file: scope.name.to_owned(), target_mod: None, game: Some(path.to_path_buf()) };

        return Item::new(label, action).confirming();
    };

    let action =
        Action::Replace { file: scope.name.to_owned(), target_mod: Some(target_mod.to_owned()), game: None };

    let item = Item::new(label, action);

    if scope.present.is_some() { item.confirming() } else { item }
}

fn create(sitter: &portrait::Sitter, scope: &Scope<'_>, name: &str, heading: &str, mount: &Mount<'_>, labeling: Labeling) -> Item {
    let label = Verb::Create.label(name, mount, labeling);

    if mount.locked {
        return Item::disabled(label, LOCKED_NOTICE);
    }

    match portrait::plan(sitter.clone(), scope, mount, heading) {
        Some(plan) => mount.item(label, Action::CreatePortrait(plan), Confirm::Never),
        None => Item::disabled(label, absent(mount)),
    }
}

fn write(brief: &nameplate::Brief, scope: &Scope<'_>, name: &str, heading: &str, mount: &Mount<'_>, labeling: Labeling) -> Item {
    let label = Verb::Write.label(name, mount, labeling);

    if mount.locked {
        return Item::disabled(label, LOCKED_NOTICE);
    }

    match nameplate::plan(brief, scope, mount, heading) {
        Some(plan) => mount.item(label, Action::CreateNameplate(plan), Confirm::Never),
        None => Item::disabled(label, absent(mount)),
    }
}

fn sync(scope: &Scope<'_>, name: &str, mount: &Mount<'_>, labeling: Labeling) -> Option<Item> {
    let active = mount.target?;
    let game = scope.source?;

    let label = Verb::Sync.label(name, mount, labeling);

    let item = Item::new(
        label,
        Action::Sync {
            file: scope.name.to_owned(),
            target_mod: active.to_owned(),
            game: game.to_path_buf(),
        },
    );

    Some(if scope.present.is_some() { item.confirming() } else { item })
}

fn delete(scope: &Scope<'_>, name: &str, mount: &Mount<'_>, labeling: Labeling) -> Item {
    let label = Verb::Delete.label(name, mount, labeling);

    if mount.locked {
        return Item::disabled(label, LOCKED_NOTICE);
    }

    let Some(path) = scope.present else {
        return Item::disabled(label, absent(mount));
    };

    Item::new(label, Action::Delete { source: path.to_path_buf() }).confirming()
}

fn present<'a>(mount: &Mount<'_>, mod_copy: Option<&'a Path>, game: Option<&'a Path>) -> Option<&'a Path> {
    if mount.target.is_some() { mod_copy } else { game }
}

fn files(items: &mut Vec<Item>, file: &FileTarget) {
    if file.folder {
        return;
    }

    let mount = mount(file.active_mod.as_deref(), file.unlocked);
    let browsing = Mount { name: &file.mount, target: None, locked: false };
    let scope = Scope { name: &file.name, source: file.game.as_deref(), present: Some(&file.source), title: None };

    if file.mount == architecture::GAME
        && let Some(active) = mount.target
    {
        let confirm = if file.mod_copy.is_some() { Confirm::Overwrite } else { Confirm::Never };

        items.push(mount.item(
            Verb::Add.flat(&file.name, active),
            Action::Add { source: file.source.clone(), name: file.placed.clone(), target_mod: active.to_owned() },
            confirm,
        ));
    }

    items.push(open(&scope, &file.name, &browsing, Labeling::Verbose));
    items.push(find(&scope, &file.name, &browsing, Labeling::Verbose));
    items.extend(export(file));

    if file.mount != architecture::GAME {
        items.extend(sync(&scope, &file.name, &mount, Labeling::Verbose));
        items.push(discard(file));

        return;
    }

    if mount.target.is_some() {
        return;
    }

    if mount.locked {
        items.push(Item::disabled(Verb::Delete.flat(&file.name, &file.mount), LOCKED_NOTICE));

        return;
    }

    items.push(discard(file));
}

fn mp3_name(name: &str) -> Option<String> {
    let path = Path::new(name);
    let extension = path.extension()?.to_str()?;

    if !SOUND_EXTENSIONS.iter().any(|known| extension.eq_ignore_ascii_case(known)) {
        return None;
    }

    Some(format!("{}.{MP3_EXTENSION}", path.file_stem()?.to_str()?))
}

fn export(file: &FileTarget) -> Option<Item> {
    let name = mp3_name(&file.name)?;
    let label = format!("Export \"{}\" as \"{name}\"", file.name);

    Some(match file.ffmpeg {
        true => Item::new(label, Action::Export { source: file.source.clone(), name }),
        false => Item::disabled(label, NO_FFMPEG_NOTICE),
    })
}

fn discard(file: &FileTarget) -> Item {
    Item::new(Verb::Delete.flat(&file.name, &file.mount), Action::Delete { source: file.source.clone() })
        .confirming()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn payload<'a>(scopes: Vec<Scope<'a>>, values: EditorMode) -> Payload<'a> {
        Payload {
            key: "Nyancombo.csv",
            title: Some("Combo Names"),
            mount: Mount { name: architecture::GAME, target: None, locked: false },
            scopes,
            primary: Primary::Replace,
            values,
            sitters: Vec::new(),
            scribe: None,
            picks: Vec::new(),
        }
    }

    fn scope(name: &str) -> Scope<'_> {
        Scope { name, source: None, present: None, title: None }
    }

    // a combo list is always one Manage entry: every combo first, then what can be done to the file
    #[test]
    fn a_combo_list_is_one_manage_entry_with_every_combo_in_it() {
        let source = Path::new("NyancomboData.csv");
        let plan = |label: &str| figures::plan(figures::Subject::Combo, figures::Address::Appended, label.to_owned(), source, None, EditorMode::Resolved);
        let held = Payload {
            key: "NyancomboData.csv",
            title: Some("Cat Combos"),
            primary: Primary::Listed,
            picks: vec![vec![("Create new combo".to_owned(), Listed::Figures(plan("new"))), ("Cat Army".to_owned(), Listed::Figures(plan("army")))]],
            ..payload(vec![scope("NyancomboData.csv")], EditorMode::Resolved)
        };
        let items = held.render(Style::Flat, &Vfs::with_priority(&[]));

        assert_eq!(items.len(), 1, "never spread flat across the menu");
        assert_eq!(items[0].label, "Manage \"Cat Combos\" in \"game\"");

        let labels: Vec<&str> = items[0].children.iter().map(|item| item.label.as_str()).collect();

        assert_eq!(labels[..2], ["Create new combo", "Cat Army"]);
        assert!(labels[2..].contains(&"Open in program") && labels[2..].contains(&"Delete from disk"));
    }

    fn sound(name: &str, ffmpeg: bool) -> FileTarget {
        FileTarget {
            source: Path::new("game").join(name),
            game: None,
            name: name.to_owned(),
            placed: name.to_owned(),
            mount: architecture::GAME.to_owned(),
            folder: false,
            unlocked: false,
            active_mod: None,
            mod_copy: None,
            ffmpeg,
        }
    }

    // Only the two sound formats the game ships get the entry, and without the add-on
    // it stays in the menu, grayed, so the hover can say what is missing.
    #[test]
    fn a_sound_file_offers_an_mp3_export_that_needs_ffmpeg() {
        let offered = |name: &str, ffmpeg: bool| {
            let mut items = Vec::new();

            files(&mut items, &sound(name, ffmpeg));
            items.into_iter().find(|item| item.label.starts_with("Export"))
        };

        let ready = offered("033.ogg", true).expect("an ogg is offered");

        assert_eq!(ready.label, "Export \"033.ogg\" as \"033.mp3\"");
        assert!(matches!(ready.action, Some(Action::Export { ref name, .. }) if name == "033.mp3"));
        assert!(offered("022.CAF", true).is_some_and(|item| item.label == "Export \"022.CAF\" as \"022.mp3\""));

        let missing = offered("033.ogg", false).expect("still listed without the add-on");

        assert!(missing.action.is_none());
        assert_eq!(missing.hint.as_deref(), Some(NO_FFMPEG_NOTICE));
        assert!(offered("unit001.csv", true).is_none() && offered("ogg", true).is_none());
    }

    #[test]
    fn language_copies_of_one_mechanic_are_told_apart_by_language() {
        let resolved = payload(vec![scope("Nyancombo_en.csv"), scope("Nyancombo_ja.csv")], EditorMode::Resolved);

        assert_eq!(resolved.subject(), "Combo Names");
        assert_eq!(resolved.short(&resolved.scopes[0]), "English");
        assert_eq!(resolved.full(&resolved.scopes[1]), "Combo Names (Japanese)");

        // a lone copy needs no language at all
        let alone = payload(vec![scope("Nyancombo_en.csv")], EditorMode::Resolved);
        assert_eq!(alone.full(&alone.scopes[0]), "Combo Names");
    }

    #[test]
    fn raw_mode_and_untitled_files_keep_the_file_name() {
        let raw = payload(vec![scope("Nyancombo_en.csv"), scope("Nyancombo_ja.csv")], EditorMode::Raw);

        assert_eq!(raw.subject(), "Nyancombo");
        assert_eq!(raw.full(&raw.scopes[0]), "Nyancombo_en.csv");

        // two copies with no language suffix can only be named by their files
        let bare = payload(vec![scope("Nyancombo.csv"), scope("Nyancombo_xx.csv")], EditorMode::Resolved);
        assert_eq!(bare.short(&bare.scopes[0]), "Nyancombo.csv");
        assert_eq!(bare.full(&bare.scopes[1]), "Nyancombo_xx.csv");
    }
}
