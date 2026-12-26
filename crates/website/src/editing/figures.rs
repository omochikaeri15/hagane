use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;

use codex::cat::unit::ComboStrength;
use codex::combat::{Faction, Identity, get_ability};

use foundry::Vfs;
use foundry::domains::cat::scanner as roster;
use foundry::domains::cat::{combo, files};
use foundry::domains::settings::EditorMode;
use foundry::systems::editor::figures::cards::{DISABLED_LABEL, OPAQUE_HINT, WIDE_SPAN};
use foundry::systems::editor::figures::resolved::Face;
use foundry::systems::editor::figures::schema::{self, BRACKET, COMBO_SLOTS, COST_HEAD, COST_LEVELS, TALENT_HEAD, TALENT_SLOTS, TALENT_STRIDE, combo_form, combo_unit};
use foundry::systems::editor::figures::talents::values;
use foundry::systems::editor::figures::{self, Address, NEW_COMBO, Subject, combos, costs, mapdata, talents, titled, unitlevel, wrapped_lines};
use foundry::systems::editor::panel::{Action, Entry, Guard, Node, Paint, Shell, Tone, View};
use foundry::systems::editor::{Sources, plans};

const CARD_WIDTH: f32 = 86.0;
const CARD_PADDING: f32 = 6.0;
const LABEL_SIZE: f32 = 12.0;
const INPUT_SIZE: f32 = 13.0;
const GLYPH_RATIO: f32 = 0.55;
const CARET_RESERVE: f32 = 18.0;
const TILES_PER_ROW: usize = 8;
const MOST_LINES: usize = 6;

const KIND: u32 = 28;
const LOW: u32 = (1 << KIND) - 1;
const KEY: u32 = 1;
const PICKER: u32 = 2;
const TILE: u32 = 3;
const SLOT: u32 = 4;
const BIT: u32 = 5;
const ULTRA: u32 = 6;
const WORD: u32 = 7;
const QUERY: u32 = u32::MAX - 1;
const HUNT: u32 = u32::MAX - 2;
const COMMENT: u32 = u32::MAX - 3;
const BACK: u32 = u32::MAX - 4;
const REMOVE: u32 = u32::MAX - 5;
const IDLE: u32 = u32::MAX - 6;
const AIM: u32 = u32::MAX - 7;
const CLEAR: u32 = (SLOT << KIND) | LOW;

const ATTRIBUTE_HINT: &str = "Search Attribute...";
const FIELD_HINT: &str = "Search Field...";
const COMMENT_HINT: &str = "Comment...";
const BACK_LABEL: &str = "Back";
const YES: &str = "Yes";
const NO: &str = "No";
const COST_HEADINGS: [&str; 3] = ["Level", "NP Cost", "Total NP"];
const TALENT_HEADINGS: [&str; 6 + talents::VALUES * 2] =
    ["Ability", "Image", "Text ID", "Cost", "Ultra", "Total Levels", "Min Val 1", "Max Val 1", "Min Val 2", "Max Val 2", "Min Val 3", "Max Val 3", "Min Val 4", "Max Val 4"];

pub(super) struct Figured {
    pub(super) draft: figures::Draft,
    cat: Option<u32>,
    query: String,
    picker: Option<usize>,
    hunt: String,
    offers: RefCell<HashMap<u32, Vec<i32>>>,
    tiles: RefCell<Vec<(i32, i32)>>,
}

fn stripe(index: usize) -> &'static str {
    if index.is_multiple_of(2) { "zeven" } else { "zodd" }
}

fn notice(words: impl Into<String>) -> Node {
    Node::remark(words).tag("mid")
}

fn header(content: Vec<Node>) -> Node {
    Node::column(content).tag("fhead")
}

fn footer(rows: Vec<Node>) -> Node {
    Node::column(rows).tag("ffoot")
}

fn sync() -> Node {
    Node::sync().tag("narrow")
}

fn shell(top: Option<Node>, body: Node, bottom: Node) -> Node {
    Node::column(top.into_iter().chain([body, bottom]).collect()).tag("fshell")
}

fn back() -> Node {
    Node::row(vec![Node::button(BACK, BACK_LABEL, Paint::Neutral).tag("back")]).tag("backing")
}

fn lines(held: &schema::Schema) -> usize {
    let inner = CARD_WIDTH - CARD_PADDING * 2.0;
    let per_line = ((inner / (LABEL_SIZE * GLYPH_RATIO)).floor() as usize).max(1);

    (0..held.known()).map(|index| wrapped_lines(&held.label(index), per_line)).max().unwrap_or(1).clamp(1, MOST_LINES)
}

fn wide(face: &Face) -> bool {
    let Face::Choice(options, _) = face else {
        return false;
    };

    let inner = CARD_WIDTH - CARD_PADDING * 2.0 - CARET_RESERVE;
    let widest = options.iter().map(|choice| choice.label().chars().count()).max().unwrap_or(0);

    WIDE_SPAN > 1 && widest as f32 * INPUT_SIZE * GLYPH_RATIO > inner
}

impl Figured {
    pub(super) fn new(draft: figures::Draft, cat: Option<u32>) -> Self {
        Self { draft, cat, query: String::new(), picker: None, hunt: String::new(), offers: RefCell::new(HashMap::new()), tiles: RefCell::new(Vec::new()) }
    }

    fn offered(&self, id: u32, raws: Vec<i32>) {
        self.offers.borrow_mut().insert(id, raws);
    }

    fn number(&self, index: usize) -> Node {
        let draft = &self.draft;
        let (held, values) = (draft.schema(), draft.values());
        let hint = draft.rule(index).to_display(held.to_display(index, held.fallback(index), values), values).to_string();

        Node::input(index as u32, draft.input(index)).hinted(hint).tag("field")
    }

    fn options(&self, id: u32, offered: Vec<(i32, String)>, current: i32, blank: String) -> Node {
        let at = offered.iter().position(|(raw, _)| *raw == current);
        let (raws, labels): (Vec<i32>, Vec<String>) = offered.into_iter().unzip();

        self.offered(id, raws);

        Node::pick(id, labels, at).blanked(blank).tag("fill field")
    }

    fn card(&self, index: usize, dimmed: bool, tall: &str) -> Node {
        let draft = &self.draft;
        let face = draft.face(index);
        let opaque = face == Face::Danger;
        let broad = wide(&face);
        let field = match face {
            Face::Toggle(current) => Node::button(index as u32, current.to_string(), if current.raw() != 0 { Paint::Success } else { Paint::Neutral }).tag("fill field"),
            Face::Choice(options, current) => Node::pick(index as u32, options.iter().map(|choice| choice.label().to_owned()).collect(), options.iter().position(|choice| *choice == current)).tag("fill field"),
            Face::Disabled(reason) => Node::button(IDLE, DISABLED_LABEL, Paint::Inert).noted(reason).tag("fill field"),
            Face::Number | Face::Danger => self.number(index),
        };
        let hint = if opaque { Some(OPAQUE_HINT) } else { draft.note(index) };
        let caption = Node::toned(draft.label(index), if dimmed { Tone::Faint } else { Tone::Label }).tag("caption").tag(tall);
        let caption = match hint {
            Some(words) => caption.noted(words),
            None => caption,
        };
        let coat = match (opaque, dimmed) {
            (true, _) => Shell::Danger,
            (false, true) => Shell::Muted,
            (false, false) => Shell::Plain,
        };

        Node::shell(coat, vec![caption, field]).tag(if broad { "fcard broad" } else { "fcard" })
    }

    fn lay(&self, shown: &[usize], dim_from: Option<usize>) -> Node {
        let tall = format!("lines{}", lines(self.draft.schema()));

        Node::wrap(shown.iter().map(|index| self.card(*index, dim_from.is_some_and(|first| *index >= first), &tall)).collect()).tag("fgrid")
    }

    fn grid(&self, shown: &[usize], dim_from: Option<usize>) -> Node {
        Node::scroll(vec![self.lay(shown, dim_from)]).tag("farea")
    }

    fn search(&self, hint: &str) -> Node {
        Node::input(QUERY, self.query.clone()).hinted(hint).tag("fsearch")
    }

    fn hunting(&self, hint: &str) -> Node {
        Node::input(HUNT, self.hunt.clone()).hinted(hint).tag("fsearch")
    }

    fn bounded(&self, words: Option<&str>, upto: usize, hunted: bool) -> Node {
        let draft = &self.draft;
        let needle = if hunted { self.query.trim().to_lowercase() } else { String::new() };
        let shown: Vec<usize> = (0..upto.min(draft.len())).filter(|index| needle.is_empty() || draft.label(*index).to_lowercase().contains(&needle)).collect();
        let search = match hunted {
            true => self.search(FIELD_HINT),
            false => Node::input(IDLE, "").hinted(FIELD_HINT).tag("fsearch"),
        };
        let top = match words {
            Some(words) => header(vec![notice(words), search]),
            None => header(vec![search]),
        };

        shell(Some(top), self.grid(&shown, None), footer(vec![sync()]))
    }

    fn combat(&self) -> Node {
        let draft = &self.draft;
        let held = draft.schema();
        let needle = self.query.trim().to_lowercase();
        let shown: Vec<usize> = (0..draft.len()).filter(|index| needle.is_empty() || held.label(*index).to_lowercase().contains(&needle)).collect();
        let mut foot = Vec::with_capacity(2);

        if held.comments() {
            foot.push(Node::input(COMMENT, draft.comment()).hinted(COMMENT_HINT).tag("comment"));
        }

        foot.push(sync());

        shell(Some(header(vec![self.search(ATTRIBUTE_HINT)])), self.grid(&shown, None), footer(foot))
    }

    fn curve(&self, sources: &Sources<'_>) -> Node {
        let draft = &self.draft;
        let shown: Vec<usize> = (0..draft.len()).collect();
        let cap = self.cat.and_then(|id| sources.cats.iter().find(|cat| cat.id == id)).map(|cat| cat.unitbuy.level_cap_catseye + cat.unitbuy.level_cap_plus);
        let reachable = cap.filter(|level| *level > 0).map(|level| (level as usize - 1) / BRACKET + 1);
        let words = match (reachable.filter(|first| *first < draft.len()), cap) {
            (Some(_), Some(level)) => format!("{}\nDimmed brackets sit above this unit's level cap of {level}, set in \"unitbuy.csv\"", unitlevel::NOTICE),
            _ => unitlevel::NOTICE.to_owned(),
        };

        shell(Some(header(vec![notice(words)])), self.grid(&shown, reachable), footer(vec![sync()]))
    }

    fn staged(&self) -> Node {
        let draft = &self.draft;
        let lead = draft.lead();
        let chrome: Vec<usize> = (0..lead).collect();
        let shown: Vec<usize> = (lead..draft.len()).collect();

        shell(Some(header(vec![self.lay(&chrome, None), notice(mapdata::NOTICE)]).tag("loose")), self.grid(&shown, None), footer(vec![sync()]))
    }

    fn priced(&self, sources: &Sources<'_>) -> Node {
        let draft = &self.draft;
        let used = plans::talent_costs(sources, self.cat);
        let current = draft.keyed();
        let keys = draft
            .keys()
            .iter()
            .map(|id| {
                let look = match (current == Some(*id), costs::references(used, *id)) {
                    (_, false) => "key stray",
                    (true, true) => "key current",
                    (false, true) => "key",
                };

                Node::button((KEY << KIND) | *id, id.to_string(), Paint::Neutral).tag(look)
            })
            .collect();
        let head = header(vec![notice(costs::NOTICE), Node::wrap(keys).tag("keys")]);
        let body = match draft.values() == EditorMode::Resolved {
            false => self.grid(&(0..draft.len()).collect::<Vec<usize>>(), costs::unstored(draft)),
            true => {
                let stored = draft.stored();
                let mut total: i32 = 0;
                let mut rows = vec![Node::row(COST_HEADINGS.iter().enumerate().map(|(at, label)| Node::label(*label).tag(["clevel", "cfield", "ctotal"][at])).collect()).tag("zhead crow")];

                rows.extend((0..COST_LEVELS).map(|level| {
                    let index = COST_HEAD + level;
                    let tone = if index >= stored { Tone::Faint } else { Tone::Label };

                    total = total.saturating_add(draft.reads_at(index).unwrap_or_default());

                    Node::row(vec![Node::toned(format!("Level {}", level + 1), tone).tag("clevel"), self.number(index).tag("cfield"), Node::toned(total.to_string(), tone).tag("ctotal")]).tag("crow").tag(stripe(level))
                }));

                Node::scroll(vec![Node::column(rows).tag("ctable")]).tag("carea")
            }
        };

        shell(Some(head), body, footer(vec![sync()]))
    }

    fn skilled(&self, sources: &Sources<'_>) -> Node {
        let draft = &self.draft;

        if draft.values() != EditorMode::Resolved {
            let needle = self.query.trim().to_lowercase();
            let shown: Vec<usize> = (0..draft.len()).filter(|index| needle.is_empty() || draft.schema().label(*index).to_lowercase().contains(&needle)).collect();

            return shell(Some(header(vec![self.search(talents::SEARCH_PLACEHOLDER)])), self.grid(&shown, talents::dim_from(talents::spare(draft), &shown)), footer(vec![sync()]));
        }

        let vault = sources.vault;
        let glossary = sources.names;

        if let Some(index) = self.picker {
            let wanted = self.hunt.trim();
            let (listing, hint) = match talents::offset(index) {
                talents::TEXT_ID => (self.wording(sources, wanted), talents::WORDING_HUNT),
                _ => (self.chooser(&vault.vfs, wanted), talents::IMAGE_HUNT),
            };

            return shell(Some(Node::column(vec![back(), header(vec![self.hunting(hint)])]).tag("flush")), listing, footer(vec![sync()]));
        }

        let catalog = talents::catalog(glossary);
        let mut rows = vec![Node::row(TALENT_HEADINGS.iter().map(|label| Node::label(*label).tag("mid")).collect()).tag("zhead trow")];

        rows.extend((0..TALENT_SLOTS.min(talents::filled(draft) + 1)).map(|slot| self.talent(sources, &catalog, slot)));

        let body = Node::scroll(vec![Node::column(rows).tag("ttable")]).tag("tarea");

        shell(None, body, footer(vec![self.traits(sources), sync()]))
    }

    fn talent(&self, sources: &Sources<'_>, catalog: &[talents::Skill], slot: usize) -> Node {
        let draft = &self.draft;
        let glossary = sources.names;
        let base = TALENT_HEAD + slot * TALENT_STRIDE;
        let ability = draft.reads_at(base + talents::ABILITY).unwrap_or_default();
        let named = draft.reads_at(base + talents::NAME_ID).unwrap_or(-1);
        let skills = self.options((base + talents::ABILITY) as u32, catalog.iter().map(|skill| (skill.id, skill.to_string())).collect(), ability, talents::Skill::of(ability, glossary).to_string());
        let skills = match disclaimer(ability, sources) {
            Some(words) => skills.noted(words),
            None => skills,
        };
        let drawn = talents::image_id(named, ability);
        let file = Some(format!("Skill_name_{drawn:03}.png")).filter(|name| drawn > 0 && sources.vault.vfs.find(name).is_some());
        let ultra = draft.reads_at(base + talents::LIMIT).unwrap_or_default() == talents::ULTRA;
        let mut cells = vec![
            skills,
            Node::tile((PICKER << KIND) | (base + talents::NAME_ID) as u32, file, talents::Named(named).to_string()).tag("fill trait"),
            Node::button((PICKER << KIND) | (base + talents::TEXT_ID) as u32, draft.reads_at(base + talents::TEXT_ID).unwrap_or_default().to_string(), Paint::Neutral).tag("fill trait"),
            self.number(base + talents::COST_ID),
            Node::button((ULTRA << KIND) | (base + talents::LIMIT) as u32, if ultra { YES } else { NO }, if ultra { Paint::Success } else { Paint::Neutral }).tag("fill trait"),
            self.number(base + talents::MAX_LEVEL),
        ];

        for pair in 0..talents::VALUES {
            let low = base + talents::MIN_1 + pair * 2;
            let meaning = values::value(ability, pair);
            let told = |field: Node| match meaning {
                Some(value) => field.noted(value.label()),
                None => field,
            };

            cells.push(told(self.number(low)));
            cells.push(told(self.number(low + 1)));
        }

        Node::row(cells).tag("trow").tag(stripe(slot))
    }

    fn traits(&self, sources: &Sources<'_>) -> Node {
        let draft = &self.draft;
        let mask = draft.reads_at(talents::TYPE_ID).unwrap_or_default();
        let live = talents::arming(draft);
        let buttons: Vec<Node> = talents::TRAITS
            .into_iter()
            .enumerate()
            .map(|(bit, identity)| {
                let paint = match (live, mask & (1 << bit) != 0) {
                    (false, _) => Paint::Inert,
                    (true, true) => Paint::Success,
                    (true, false) => Paint::Neutral,
                };

                Node::button(if live { (BIT << KIND) | bit as u32 } else { IDLE }, sources.names.trait_label(identity), paint).tag("trait kin")
            })
            .collect();
        let title = match live {
            true => Node::toned(talents::TYPE_ID_TITLE, Tone::Hint),
            false => Node::remark(talents::IDLE_TYPE_ID),
        };
        let mut stack = vec![title];

        stack.extend(buttons.chunks(talents::TRAITS.len() / 2).map(|half| Node::row(half.to_vec()).tag("tight")));

        Node::column(stack).tag("tight center-x")
    }

    fn wording(&self, sources: &Sources<'_>, hunt: &str) -> Node {
        let texts = sources.vault.vds.cats.descriptions(&sources.vault.vfs);
        let wanted = hunt.to_lowercase();
        let numeric = !wanted.is_empty() && wanted.chars().all(|glyph| glyph.is_ascii_digit());
        let rows = texts
            .iter()
            .enumerate()
            .filter(|(id, body)| {
                !body.trim().is_empty()
                    && match (wanted.is_empty(), numeric) {
                        (true, _) => true,
                        (false, true) => id.to_string().contains(&wanted),
                        (false, false) => body.to_lowercase().contains(&wanted),
                    }
            })
            .map(|(id, body)| Node::button((WORD << KIND) | id as u32, format!("{id}  {}", body.replace('\n', " ")), Paint::Neutral).tag("fill word"))
            .collect();

        Node::scroll(vec![Node::column(rows).tag("tight")]).tag("farea")
    }

    fn chooser(&self, vfs: &Vfs, hunt: &str) -> Node {
        let listed: Vec<talents::Named> = std::iter::once(talents::Named(-1)).chain(talents::available(vfs).into_iter().map(talents::Named)).filter(|choice| choice.matches(hunt)).collect();
        let tiles: Vec<Node> = listed
            .iter()
            .enumerate()
            .map(|(at, choice)| {
                let file = Some(format!("Skill_name_{:03}.png", choice.0)).filter(|name| choice.0 > 0 && vfs.find(name).is_some());

                Node::tile((TILE << KIND) | at as u32, file, choice.to_string()).tag("trait choice")
            })
            .collect();

        *self.tiles.borrow_mut() = listed.iter().map(|choice| (choice.0, 0)).collect();

        Node::scroll(vec![Node::column(tiles.chunks(talents::CHOOSER_COLUMNS).map(|line| Node::row(line.to_vec()).tag("tight center-x")).collect()).tag("tight")]).tag("farea")
    }

    fn joined(&self, sources: &Sources<'_>) -> Node {
        let draft = &self.draft;
        let vault = sources.vault;

        if let Some(index) = self.picker {
            return shell(Some(Node::column(vec![back().tag("half"), header(vec![self.hunting(combos::HUNT_PLACEHOLDER)])]).tag("flush")), self.roster(sources, index), footer(vec![sync()]));
        }

        let removal = match draft.absent() {
            true => Node::button(IDLE, combos::REMOVE_LABEL, Paint::Inert).noted(combos::NOTHING_TO_REMOVE).tag("narrow"),
            false => Node::button(REMOVE, combos::REMOVE_LABEL, Paint::Danger).guarded(Guard::Long).tag("narrow"),
        };
        let footing = footer(vec![Node::row(vec![removal, sync()]).tag("snugger")]);
        let heading = header(vec![self.listed(sources)]);

        if draft.values() != EditorMode::Resolved {
            return shell(Some(heading), self.grid(&(0..draft.len()).collect::<Vec<usize>>(), None), footing);
        }

        let effects = Node::row(vec![self.effect(sources, combos::EFFECT).tag("span2"), self.effect(sources, combos::POWER).tag("span1")]).tag("snugger");
        let anchor = draft.anchor();
        let width = roster::roster_width(sources.cats);
        let slots = (0..COMBO_SLOTS)
            .filter_map(|slot| {
                let index = draft.at(&combo_unit(slot))?;
                let unit = draft.reads_at(index).unwrap_or(combos::ABSENT);
                let form = draft.at(&combo_form(slot)).and_then(|at| draft.reads_at(at)).unwrap_or(combos::ABSENT);
                let held = anchor == Some((unit, form));
                let file = combos::icon_of(sources.cats, unit, form).and_then(named);
                let tile = Node::tile(if held { IDLE } else { (PICKER << KIND) | index as u32 }, file, combos::vacant_label(unit, form, width)).tag("member");

                Some(match held {
                    true => tile.painted(Paint::Inert).noted(combos::ANCHOR_HINT),
                    false => tile,
                })
            })
            .collect();
        let body = Node::column(vec![effects, Node::row(slots).tag("members")]).tag("cbody");
        let _ = vault;

        shell(Some(heading), body, footing)
    }

    fn listed(&self, sources: &Sources<'_>) -> Node {
        let draft = &self.draft;
        let vault = sources.vault;
        let mut held = vec![(combos::ABSENT, NEW_COMBO.to_owned())];

        if let Some((Ok(id), Ok(reached))) = draft.anchor().map(|(unit, form)| (u32::try_from(unit), usize::try_from(form))) {
            let rows = vault.vds.cats.combos(&vault.vfs);
            let names = vault.vds.cats.combo_names(&vault.vfs);
            let current = combos::aimed(draft);

            held.extend(combo::combo_lines(vault, id, reached).into_iter().filter_map(|line| Some((i32::try_from(line).ok()?, titled(&rows, &names, line)))));

            if current >= 0 && !held.iter().any(|(raw, _)| *raw == current) {
                held.push((current, combos::named(draft, &names)));
            }
        }

        let current = Some(combos::aimed(draft)).filter(|aimed| held.iter().any(|(raw, _)| raw == aimed)).unwrap_or(combos::ABSENT);

        self.options(AIM, held, current, String::new()).tag("aiming")
    }

    fn effect(&self, sources: &Sources<'_>, field: &'static str) -> Node {
        let draft = &self.draft;
        let vault = sources.vault;
        let Some(index) = draft.at(field) else {
            return Node::space();
        };
        let table = match field {
            combos::POWER => vault.vds.cats.combo_bands(&vault.vfs),
            _ => vault.vds.cats.combo_effects(&vault.vfs),
        };
        let mut offered = vec![(combos::ABSENT, combos::NO_EFFECT.to_owned())];

        offered.extend(table.iter().enumerate().filter_map(|(line, entry)| {
            let text = entry.as_deref()?.trim();

            (!text.is_empty()).then(|| (line as i32, text.to_owned()))
        }));

        if field == combos::POWER {
            let effect = draft.at(combos::EFFECT).and_then(|at| draft.reads_at(at)).unwrap_or(combos::ABSENT);
            let params = vault.vds.cats.combo_params(&vault.vfs);

            offered = match usize::try_from(effect).ok().and_then(|at| params.get(at)) {
                Some(row) => offered.into_iter().filter(|(raw, _)| *raw < 0 || row.magnitude(ComboStrength::from(*raw)).is_some()).collect(),
                None => vec![(combos::ABSENT, combos::NO_EFFECT.to_owned())],
            };
        }

        let current = draft.reads_at(index).unwrap_or(combos::ABSENT);

        match offered.iter().any(|(raw, _)| *raw == current) {
            true => self.options(index as u32, offered, current, String::new()),
            false => self.number(index),
        }
    }

    fn roster(&self, sources: &Sources<'_>, index: usize) -> Node {
        let width = roster::roster_width(sources.cats);
        let wanted = self.hunt.trim().to_lowercase();
        let mut held = Vec::new();
        let mut faces = Vec::new();

        for cat in sources.cats {
            for form in 0..files::FORM_COUNT {
                let Some(path) = cat.deploy_icon_paths.get(form).and_then(Option::as_ref) else {
                    continue;
                };
                let label = format!("{:0width$}", cat.id);
                let spoken = cat.names.get(form).cloned().flatten().unwrap_or_default();

                if !wanted.is_empty() && !format!("{label} {spoken}").to_lowercase().contains(&wanted) {
                    continue;
                }

                faces.push(Node::tile((SLOT << KIND) | held.len() as u32, named(path), label).noted(spoken).tag("face"));
                held.push((cat.id as i32, form as i32));
            }
        }

        *self.tiles.borrow_mut() = held;

        let _ = index;
        let clearing = Entry::of("", Node::row(vec![Node::button(CLEAR, combos::CLEAR_SLOT, Paint::Neutral).tag("clearing")]).tag("faces"));
        let rows = faces.chunks(TILES_PER_ROW).map(|line| Entry::of("", Node::row(line.to_vec()).tag("faces")));

        Node::list(std::iter::once(clearing).chain(rows).collect(), "").tag("froster")
    }

    fn body(&self, sources: &Sources<'_>) -> Node {
        let draft = &self.draft;

        match draft.plan.subject() {
            Subject::Cat | Subject::Enemy => self.combat(),
            Subject::Buy => self.bounded(None, draft.len(), true),
            Subject::Curve => self.curve(sources),
            Subject::Talents => self.skilled(sources),
            Subject::Costs => self.priced(sources),
            Subject::Combo => self.joined(sources),
            Subject::MapStage => self.staged(),
            Subject::DropChara => self.bounded(Some(figures::mapdrops::CHARA_NOTICE), draft.len(), false),
            subject => {
                let (words, upto) = brief(subject, draft);

                self.bounded(words, upto, true)
            }
        }
    }

    pub(super) fn view(&self, sources: &Sources<'_>) -> View {
        self.offers.borrow_mut().clear();

        View { title: self.draft.plan.label.clone(), family: "figures".to_owned(), failed: self.draft.failed, body: Some(self.body(sources)), ..View::default() }
    }

    fn settle(&mut self) {
        self.draft.resolve_buffer();
    }

    fn aim(&mut self, vfs: &Vfs, address: Address) {
        if self.draft.aimed() == address {
            return;
        }

        self.draft.persist_now(vfs);

        if self.draft.aim(address) {
            self.picker = None;
        }
    }

    fn pick(&mut self, index: usize, raw: i32) {
        self.picker = None;
        self.hunt.clear();
        self.draft.pick(index, raw);
    }

    pub(super) fn act(&mut self, vfs: &Vfs, action: Action) {
        let typing = matches!(&action, Action::Typed(id, _) if *id >> KIND == 0 && self.draft.buffering(*id as usize));

        if !typing {
            self.settle();
        }

        match action {
            Action::Typed(QUERY, typed) => self.query = typed,
            Action::Typed(HUNT, typed) => self.hunt = typed,
            Action::Typed(COMMENT, typed) => self.draft.set_comment(typed),
            Action::Typed(id, typed) if id >> KIND == 0 => self.draft.edit(id as usize, &typed),
            Action::Picked(AIM, at) => {
                let raw = self.offers.borrow().get(&AIM).and_then(|raws| raws.get(at).copied());

                if let Some(raw) = raw {
                    self.aim(vfs, combos::addressed(raw));
                }
            }
            Action::Picked(id, at) if id >> KIND == 0 => {
                let index = id as usize;
                let offered = self.offers.borrow().get(&id).and_then(|raws| raws.get(at).copied());
                let raw = offered.or_else(|| match self.draft.face(index) {
                    Face::Choice(options, _) => options.get(at).map(|choice| choice.raw),
                    _ => None,
                });

                if let Some(raw) = raw {
                    self.pick(index, raw);
                }
            }
            Action::Pressed(BACK) => {
                self.picker = None;
                self.hunt.clear();
            }
            Action::Pressed(REMOVE) => {
                if self.draft.remove() {
                    self.draft.persist_now(vfs);
                    self.draft.aim(Address::Appended);
                    self.picker = None;
                }
            }
            Action::Pressed(CLEAR) => {
                if let Some(index) = self.picker.take() {
                    self.hunt.clear();
                    self.draft.slotted(index, combos::ABSENT, combos::ABSENT);
                }
            }
            Action::Pressed(id) if id < IDLE => {
                let low = (id & LOW) as usize;

                match id >> KIND {
                    KEY => self.aim(vfs, Address::Keyed(low as u32)),
                    PICKER => {
                        self.picker = Some(low);
                        self.hunt.clear();
                    }
                    TILE => {
                        let chosen = self.tiles.borrow().get(low).map(|held| held.0);

                        if let (Some(index), Some(raw)) = (self.picker, chosen) {
                            self.pick(index, raw);
                        }
                    }
                    WORD => {
                        if let Some(index) = self.picker {
                            self.pick(index, low as i32);
                        }
                    }
                    SLOT => {
                        let chosen = self.tiles.borrow().get(low).copied();

                        if let (Some(index), Some((unit, form))) = (self.picker.take(), chosen) {
                            self.hunt.clear();
                            self.draft.slotted(index, unit, form);
                        }
                    }
                    BIT => {
                        let mask = self.draft.reads_at(talents::TYPE_ID).unwrap_or_default();

                        self.pick(talents::TYPE_ID, mask ^ (1 << low));
                    }
                    ULTRA => {
                        let set = self.draft.reads_at(low).unwrap_or_default() == talents::ULTRA;

                        self.pick(low, i32::from(!set));
                    }
                    _ => {
                        if let Face::Toggle(current) = self.draft.face(low) {
                            self.pick(low, current.flip().raw());
                        }
                    }
                }
            }
            _ => {}
        }

        self.draft.persist_now(vfs);
    }

    pub(super) fn restore(&mut self, vfs: &Vfs) {
        self.settle();
        self.draft.sync(vfs);
    }

    pub(super) fn finish(&mut self, vfs: &Vfs) {
        self.settle();
        self.draft.persist_now(vfs);
    }
}

fn named(path: &Path) -> Option<String> {
    path.file_name().and_then(|name| name.to_str()).map(str::to_owned)
}

fn disclaimer(ability: i32, sources: &Sources<'_>) -> Option<String> {
    let glossary = sources.names;
    let blocker = get_ability(Identity::WaveBlock).and_then(|definition| definition.talent_id)?;
    let immune = get_ability(Identity::ImmuneWave).and_then(|definition| definition.talent_id)?;

    if ability != i32::from(blocker) {
        return None;
    }

    let blocker_ability = glossary.ability(Identity::WaveBlock, Faction::Cat);
    let immune_ability = glossary.ability(Identity::ImmuneWave, Faction::Cat);
    let mislabel = glossary.talent(blocker).unwrap_or(blocker_ability);
    let genuine = glossary.talent(immune).unwrap_or(immune_ability);

    Some(format!(
        "Disclaimer: PONOS assigns the name \"{mislabel}\" to what the community knows as the {blocker_ability} ability\nIf you want the genuine {immune_ability} ability, please select \"{genuine}\" instead"
    ))
}

fn brief(subject: Subject, draft: &figures::Draft) -> (Option<&'static str>, usize) {
    match subject {
        Subject::MapDrops => (Some(figures::mapdrops::NOTICE), draft.len()),
                Subject::ItemBuy => (Some(figures::itembuy::NOTICE), draft.schema().known()),
        Subject::MapOption => (Some(figures::mapoption::NOTICE), draft.schema().known()),
        Subject::Background => (Some(figures::backgrounds::NOTICE), draft.schema().known()),
        Subject::Upgrade => (Some(figures::upgrades::NOTICE), draft.schema().known()),
        Subject::ComboParam => (Some(figures::comboparams::NOTICE), draft.stored.clamp(1, figures::comboparams::BANDS.len())),
        Subject::OrbSlots => (Some(figures::orbslots::NOTICE), figures::orbslots::LABELS.len()),
        Subject::Difficulty => (Some(figures::difficulty::NOTICE), (draft.stored + 1).min(figures::difficulty::WIDTH)),
        Subject::ExInvasion => (Some(figures::exoption::NOTICE), figures::exoption::LABELS.len()),
        Subject::CannonStatus => (Some(figures::cannonstatus::NOTICE), figures::cannonstatus::LABELS.len()),
        Subject::ExpCurve => (Some(figures::expcurve::NOTICE), figures::expcurve::BRACKETS),
        Subject::OrbGrades => (Some(figures::orbgrades::NOTICE), figures::orbgrades::LABELS.len()),
        Subject::ExLottery => (Some(figures::exlottery::NOTICE), figures::exlottery::LABELS.len()),
        Subject::Shakes => (Some(figures::shakes::NOTICE), figures::shakes::LABELS.len()),
        Subject::Recipes => (Some(figures::recipes::NOTICE), figures::recipes::LABELS.len()),
        Subject::Shop => (Some(figures::shop::NOTICE), figures::shop::LABELS.len()),
        Subject::ZombieHeader => (Some(figures::zombies::HEADER_NOTICE), figures::zombies::HEADER_LABELS.len()),
        Subject::ZombieTier => (Some(figures::zombies::TIER_NOTICE), figures::zombies::TIER_LABELS.len()),
        Subject::Cpu => (Some(figures::cpu::NOTICE), figures::cpu::LABELS.len()),
        Subject::OrbTraits => (Some(figures::orbtraits::NOTICE), figures::orbtraits::LABELS.len()),
        Subject::Altar => (Some(figures::altar::NOTICE), figures::altar::LABELS.len()),
        Subject::GamatotoLimit => (Some(figures::gamatoto::LIMIT_NOTICE), figures::gamatoto::LIMIT_LABELS.len()),
        Subject::GamatotoUnlock => (Some(figures::gamatoto::UNLOCK_NOTICE), figures::gamatoto::UNLOCK_LABELS.len()),
        Subject::GamatotoDrop => (Some(figures::gamatoto::DROP_NOTICE), figures::gamatoto::DROP_LABELS.len()),
        Subject::Stamps => (Some(figures::progress::STAMP_NOTICE), figures::progress::STAMP_LABELS.len()),
        Subject::SlotUnlocks => (Some(figures::progress::SLOT_NOTICE), figures::progress::SLOT_LABELS.len()),
        Subject::Club => (Some(figures::club::NOTICE), figures::club::LABELS.len()),
        Subject::Missions => (Some(figures::missions::NOTICE), figures::missions::LABELS.len()),
        Subject::Conditions => (Some(figures::conditions::NOTICE), (draft.stored + 1).clamp(figures::conditions::HEAD.len(), figures::conditions::WIDTH)),
        Subject::MissionUnlocks => (Some(figures::missions::UNLOCK_NOTICE), figures::missions::UNLOCK_LABELS.len()),
        Subject::MissionGroups => (Some(figures::conditions::GROUP_NOTICE), (draft.stored + 1).clamp(1, figures::conditions::GROUP_WIDTH)),
        Subject::GachaOptions => (Some(figures::gacha::NOTICE), figures::gacha::LABELS.len()),
        Subject::ChanceAnimations => (Some(figures::chance::NOTICE), figures::chance::LABELS.len()),
        Subject::Castles => (Some(figures::castles::NOTICE), figures::castles::LABELS.len()),
        Subject::TipRules => (Some(figures::tiprules::NOTICE), figures::tiprules::LABELS.len()),
        Subject::QuestStages => (Some(figures::quest::STAGE_NOTICE), figures::quest::STAGE_LABELS.len()),
        Subject::SlotLottery => (Some(figures::quest::LOTTERY_NOTICE), figures::quest::LOTTERY_LABELS.len()),
        Subject::RealmAltar => (Some(figures::realms::ALTAR_NOTICE), figures::realms::ALTAR_LABELS.len()),
        Subject::RealmDraws => (Some(figures::realms::DRAW_NOTICE), figures::realms::DRAW_LABELS.len()),
        Subject::LabyrinthFloors => (Some(figures::labyrinth::NOTICE), figures::labyrinth::LABELS.len()),
        Subject::LabyrinthLottery => (Some(figures::labyrinth::LOTTERY_NOTICE), figures::labyrinth::LOTTERY_LABELS.len()),
        Subject::MissionShortcuts => (Some(figures::missionsettings::SHORTCUT_NOTICE), figures::missionsettings::SHORTCUT_LABELS.len()),
        Subject::MissionDesignations => (Some(figures::missionsettings::DESIGNATION_NOTICE), figures::missionsettings::DESIGNATION_LABELS.len()),
        Subject::MonthlyMissions => (Some(figures::missionsettings::MONTHLY_NOTICE), figures::missionsettings::MONTHLY_LABELS.len()),
        Subject::SoundSettings => (Some(figures::sounds::SOUND_NOTICE), figures::sounds::SOUND_LABELS.len()),
        Subject::DojoChests => (Some(figures::sounds::CHEST_NOTICE), figures::sounds::CHEST_LABELS.len()),
        Subject::PopupTriggers => (Some(figures::popups::NOTICE), figures::popups::LABELS.len()),
        Subject::ComboCategories => (Some(figures::combocategories::NOTICE), figures::combocategories::LABELS.len()),
        Subject::CastleGrowth => (Some(figures::castlegrowth::NOTICE), figures::castlegrowth::LABELS.len()),
        Subject::DemonCastles => (Some(figures::realms::CASTLE_NOTICE), figures::realms::CASTLE_LABELS.len()),
        Subject::LevelUpOffers => (Some(figures::guide::LEVEL_UP_NOTICE), figures::guide::LEVEL_UP_LABELS.len()),
        Subject::ReelSymbols => (Some(figures::prizes::REEL_NOTICE), figures::prizes::REEL_LABELS.len()),
        Subject::OrbFilterChoices => (Some(figures::guide::ORB_CHOICE_NOTICE), figures::guide::ORB_CHOICE_LABELS.len()),
        Subject::MapSheets => (Some(figures::mapsheets::NOTICE), figures::mapsheets::LABELS.len()),
        Subject::MenuTextSettings => (Some(figures::guide::MENU_TEXT_NOTICE), figures::guide::MENU_TEXT_LABELS.len()),
        Subject::TraitIcons => (Some(figures::guide::TRAIT_ICON_NOTICE), figures::guide::TRAIT_ICON_LABELS.len()),
        Subject::AbilityIcons => (Some(figures::guide::ABILITY_ICON_NOTICE), figures::guide::ABILITY_ICON_LABELS.len()),
        Subject::LineupRankGroups => (Some(figures::guide::RANK_GROUP_NOTICE), figures::guide::RANK_GROUP_LABELS.len()),
        Subject::LineupBands => (Some(figures::guide::BAND_NOTICE), figures::guide::BAND_LABELS.len()),
        Subject::LineupRatings => (Some(figures::guide::RATING_NOTICE), figures::guide::RATING_LABELS.len()),
        Subject::EngineerCap => (Some(figures::development::ENGINEER_NOTICE), figures::development::ENGINEER_LABELS.len()),
        Subject::EnigmaRarities => (Some(figures::enigma::RARITY_NOTICE), figures::enigma::RARITY_LABELS.len()),
        Subject::TipSettings => (Some(figures::guide::TIP_SETTING_NOTICE), figures::guide::TIP_SETTING_LABELS.len()),
        Subject::GuideSpotlights => (Some(figures::guide::SPOTLIGHT_NOTICE), figures::guide::SPOTLIGHT_LABELS.len()),
        Subject::FanfareTiers => (Some(figures::guide::FANFARE_NOTICE), figures::guide::FANFARE_LABELS.len()),
        Subject::StageShortcuts => (Some(figures::guide::SHORTCUT_NOTICE), figures::guide::SHORTCUT_LABELS.len()),
        Subject::EnergyRefunds => (Some(figures::guide::REFUND_NOTICE), figures::guide::REFUND_LABELS.len()),
        Subject::OrbOptions => (Some(figures::guide::ORB_OPTION_NOTICE), figures::guide::ORB_OPTION_LABELS.len()),
        Subject::LineupCounters => (Some(figures::guide::COUNTER_NOTICE), figures::guide::COUNTER_LABELS.len()),
        Subject::RecommendedUpgrades => (Some(figures::guide::RECOMMEND_NOTICE), figures::guide::RECOMMEND_LABELS.len()),
        Subject::EnigmaTimes => (Some(figures::enigma::TIME_NOTICE), figures::enigma::TIME_LABELS.len()),
        Subject::MapMarkers => (Some(figures::guide::MARKER_NOTICE), figures::guide::MARKER_LABELS.len()),
        Subject::DiscoveryMedals => (Some(figures::enigma::MEDAL_NOTICE), figures::enigma::MEDAL_LABELS.len()),
        Subject::EnigmaGroups => (Some(figures::enigma::GROUP_NOTICE), figures::enigma::GROUP_LABELS.len()),
        Subject::EnigmaDrops => (Some(figures::enigma::DROP_NOTICE), figures::enigma::DROP_LABELS.len()),
        Subject::EnigmaRates => (Some(figures::enigma::RATE_NOTICE), figures::enigma::RATE_LABELS.len()),
        Subject::EnigmaLotteries => (Some(figures::enigma::LOTTERY_NOTICE), figures::enigma::LOTTERY_LABELS.len()),
        Subject::LineupExclusions => (Some(figures::guide::EXCLUSION_NOTICE), figures::guide::EXCLUSION_LABELS.len()),
        Subject::FilterMaps => (Some(figures::guide::FILTER_NOTICE), figures::guide::FILTER_LABELS.len()),
        Subject::ZonedInSteps => (Some(figures::gamatoto::ZONE_STEP_NOTICE), figures::gamatoto::ZONE_STEP_LABELS.len()),
        Subject::ZonedIn => (Some(figures::gamatoto::ZONE_NOTICE), figures::gamatoto::ZONE_LABELS.len()),
        Subject::FortuneOdds => (Some(figures::shrine::FORTUNE_NOTICE), figures::shrine::FORTUNE_LABELS.len()),
        Subject::ShrineExtras => (Some(figures::shrine::EXTRA_NOTICE), figures::shrine::EXTRA_LABELS.len()),
        Subject::ShrineOfferings => (Some(figures::shrine::OFFERING_NOTICE), figures::shrine::OFFERING_LABELS.len()),
        Subject::PrizePatterns => (Some(figures::prizes::PATTERN_NOTICE), figures::prizes::PATTERN_LABELS.len()),
        Subject::GamatotoLevels => (Some(figures::gamatoto::LEVEL_NOTICE), figures::gamatoto::LEVEL_LABELS.len()),
        Subject::ExpeditionAreas => (Some(figures::gamatoto::AREA_NOTICE), figures::gamatoto::AREA_LABELS.len()),
        Subject::EnemyGuide => (Some(figures::guide::ENEMY_NOTICE), figures::guide::ENEMY_LABELS.len()),
        Subject::UnitLimits => (Some(figures::guide::LIMIT_NOTICE), figures::guide::LIMIT_LABELS.len()),
        Subject::GuideEntries => (Some(figures::guide::GUIDE_NOTICE), figures::guide::GUIDE_LABELS.len()),
        Subject::MaterialMixes => (Some(figures::development::MIX_NOTICE), figures::development::MIX_LABELS.len()),
        Subject::DevelopmentTiers => (Some(figures::development::TIER_NOTICE), figures::development::TIER_LABELS.len()),
        Subject::DevelopmentCosts => (Some(figures::development::COST_NOTICE), figures::development::COST_LABELS.len()),
        _ => (None, draft.len()),
    }
}
