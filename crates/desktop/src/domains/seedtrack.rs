mod find;
mod picker;

use std::collections::HashMap;
use std::path::PathBuf;

use iced::alignment::Horizontal;
use iced::widget::image::Handle;
use iced::widget::{button, column, container, image as iced_image, mouse_area, operation, pick_list, responsive, row, rule, scrollable, stack, text, text_input, Column, Id, Row, Space};
use iced::{mouse, Alignment, Border, Color, ContentFit, Element, Length, Size, Subscription, Task, Theme};

use codex::gacha::{lines, Banner, Cell, Guaranteed, Line};
use emulator::runtime::VERSION;
use foundry::common::region::Region;
use foundry::domains::cat::scanner::CatEntry;
use foundry::domains::seedtrack::{self, versions, Account, Catalog, Failure, Listing, Section, Special};
use foundry::Vfs;

use crate::app::state::SeedtrackState;
use crate::app::theme;
use crate::common::header_icon;
use crate::domains::settings::account::digits;
use crate::widget::{dropdown, hover_hint, picker as sizing, smooth_scroll};

const ROWS: usize = 100;
const TAB_WIDTH: f32 = 140.0;
const TAB_HEIGHT: f32 = 34.0;
const TAB_SIZE: f32 = 15.0;
const TAB_PADDING: f32 = 8.0;
const BANNER_WIDTH: f32 = 645.0;
const BANNER_HEIGHT: f32 = 180.0;
const SEED_WIDTH: f32 = 200.0;
const VERSION_WIDTH: f32 = 90.0;
const TABLE_WIDTH: f32 = 900.0;
const CELL_SIZE: f32 = 13.0;
const NOTE_SIZE: f32 = 11.0;
const RANGE_SIZE: f32 = 12.0;
const DATE_SIZE: f32 = 11.0;
const LINE_HEIGHT: f32 = 1.3;
const LIST_SPACING: f32 = 2.0;
const LIST_PADDING: f32 = 4.0;
const HEADING_PADDING: [f32; 2] = [6.0, 8.0];
const MENU_ID: &str = "seedtrack-banners";
const HEADING_SIZE: f32 = 12.0;
const SPACING: f32 = 10.0;
const MENU_INSET: f32 = 36.0;
const MENU_HEIGHT: f32 = 340.0;
const CLOSED_PADDING: [f32; 2] = [10.0, 12.0];
const ROW_PADDING: [f32; 2] = [6.0, 12.0];
const ARROW: &str = "\u{25BE}";
const IDLE_LABEL: &str = "Select Banner";
const IDLE_RANGE: &str = "YYYY-MM-DD to YYYY-MM-DD";
const NO_ACCOUNT: &str = "No account to track with!";
const PLAIN_TITLES: [&str; 2] = ["Track A", "B Track"];
const GUARANTEED_TITLES: [&str; 4] = ["Track A", "100% A", "B 100%", "B Track"];
const SUPER: Color = Color::from_rgb(0.90, 0.71, 0.24);
const UBER: Color = Color::from_rgb(0.92, 0.38, 0.30);
const LEGEND: Color = Color::from_rgb(0.72, 0.45, 0.92);
const PLATINUM_TICKET: Color = Color::from_rgb(0.53, 0.81, 0.98);
const LEGEND_TICKET: Color = Color::from_rgb(1.0, 0.80, 0.24);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tab {
    #[default]
    Tracking,
    Find,
}

#[derive(Debug, Clone)]
pub enum Message {
    Tab(Tab),
    Toggle,
    Fold,
    Pick(usize),
    Art(PathBuf, Option<Handle>),
    SeedChanged(String),
    Refresh,
    Refreshed(Result<(), bool>),
    VersionTyped(String),
    VersionRetry,
    Find(find::Message),
}

pub struct Sources<'a> {
    pub cats: &'a [CatEntry],
    pub vfs: &'a Vfs,
    pub priority: &'a [String],
}

pub(super) struct Unit {
    label: String,
    id_text: String,
    names: Vec<String>,
    path: Option<PathBuf>,
    icon: Option<Handle>,
}

enum Entry {
    Heading(Section),
    Banner(usize),
}

struct Piece {
    text: String,
    tier: usize,
    note: bool,
}

#[derive(Default)]
pub struct State {
    tab: Tab,
    region: Option<Region>,
    catalog: Catalog,
    entries: Vec<Entry>,
    menu_width: f32,
    open: bool,
    selected: Option<usize>,
    image: Option<Handle>,
    arts: HashMap<PathBuf, Handle>,
    wanted: Option<PathBuf>,
    seed: String,
    units: HashMap<u32, Unit>,
    decoded: header_icon::Cache,
    table: Vec<Vec<Vec<Piece>>>,
    account: bool,
    refreshing: bool,
    asked: Option<String>,
    find: find::State,
}

fn tinted(tier: usize) -> Option<Color> {
    match tier {
        2 => Some(SUPER),
        3 => Some(UBER),
        4 => Some(LEGEND),
        _ => None,
    }
}

fn marked(special: Option<Special>) -> Option<Color> {
    special.map(|special| match special {
        Special::Platinum => PLATINUM_TICKET,
        Special::Legend => LEGEND_TICKET,
    })
}

const fn heading(section: Section) -> &'static str {
    match section {
        Section::Future => "[FUTURE]",
        Section::Present => "[PRESENT]",
        Section::Past => "[PAST]",
    }
}

fn closed_style(theme: &Theme, status: button::Status) -> button::Style {
    let shown = theme::combo_box(theme, if status == button::Status::Hovered { pick_list::Status::Hovered } else { pick_list::Status::Active });

    button::Style { background: Some(shown.background), text_color: shown.text_color, border: shown.border, ..button::Style::default() }
}

fn menu_style(theme: &Theme) -> container::Style {
    let menu = theme::combo_box_menu(theme);

    container::Style { background: Some(menu.background), text_color: Some(menu.text_color), border: menu.border, ..container::Style::default() }
}

fn row_style(chosen: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |theme: &Theme, status| {
        let menu = theme::combo_box_menu(theme);
        let lit = chosen || matches!(status, button::Status::Hovered | button::Status::Pressed);

        button::Style {
            background: lit.then_some(menu.selected_background),
            text_color: if lit { menu.selected_text_color } else { menu.text_color },
            border: Border::default().rounded(4.0),
            ..button::Style::default()
        }
    }
}

fn refused(failure: &Failure) -> bool {
    matches!(failure, Failure::Refused(_))
}

impl State {
    pub(crate) fn restore_state(&mut self, saved: &SeedtrackState) {
        self.seed.clone_from(&saved.seed);
    }

    pub(crate) fn sync_state(&self, saved: &mut SeedtrackState) {
        if saved.seed != self.seed {
            saved.seed.clone_from(&self.seed);
        }
    }

    pub fn subscription(&self) -> Subscription<Message> {
        self.find.subscription().map(Message::Find)
    }

    fn listing(&self) -> Option<&Listing> {
        self.catalog.listings.get(self.selected?)
    }

    fn banner(&self) -> Option<&Banner> {
        self.listing().map(|listing| &listing.banner)
    }

    fn name(&self, id: u32) -> String {
        self.units.get(&id).map_or_else(|| format!("{id:03}"), |unit| unit.label.clone())
    }

    pub fn enter(&mut self, sources: Sources<'_>) -> Task<Message> {
        let region = seedtrack::region_of(sources.priority);
        let tiers: HashMap<u32, usize> = sources.cats.iter().filter_map(|cat| Some((cat.id, usize::try_from(cat.unitbuy.fanfare_tier).ok()?))).collect();

        self.units = sources
            .cats
            .iter()
            .map(|cat| {
                let unit = Unit {
                    label: cat.display_name(0),
                    id_text: cat.base_id_str(),
                    names: cat.names.iter().flatten().map(|name| name.to_lowercase()).collect(),
                    path: cat.deploy_icon_paths[0].clone(),
                    icon: None,
                };

                (cat.id, unit)
            })
            .collect();

        let held = self.listing().map(|listing| (listing.set, listing.starts));
        let (code, password) = Account::load().shape();

        self.account = code && password;
        self.region = Some(region);
        self.catalog = Catalog::build(sources.vfs, region, |id| tiers.get(&id).copied(), seedtrack::now());

        self.entries.clear();

        for section in Section::ALL {
            let mut members = self.catalog.listings.iter().enumerate().filter(|(_, listing)| listing.section == section).map(|(index, _)| Entry::Banner(index)).peekable();

            if members.peek().is_some() {
                self.entries.push(Entry::Heading(section));
                self.entries.extend(members);
            }
        }

        let names = self.catalog.listings.iter().flat_map(|listing| [listing.name(), listing.range()]).chain(Section::ALL.map(|section| heading(section).to_owned()));
        self.menu_width = sizing::combo_width(names) + MENU_INSET;

        self.selected = held
            .and_then(|(set, starts)| self.catalog.listings.iter().position(|listing| listing.set == set && listing.starts == starts))
            .or_else(|| self.catalog.listings.iter().position(|listing| listing.section == Section::Present))
            .or_else(|| (!self.catalog.listings.is_empty()).then_some(0));

        self.redraw(sources.vfs);
        self.art()
    }

    fn art(&mut self) -> Task<Message> {
        let Some(path) = self.listing().and_then(|listing| listing.image.clone()) else {
            self.image = None;
            self.wanted = None;
            return Task::none();
        };

        if let Some(handle) = self.arts.get(&path) {
            self.image = Some(handle.clone());
            self.wanted = None;
            return Task::none();
        }

        self.wanted = Some(path.clone());

        Task::perform(
            smol::unblock(move || {
                let decoded = image::open(&path).ok().map(|opened| {
                    let rgba = opened.to_rgba8();

                    Handle::from_rgba(rgba.width(), rgba.height(), rgba.into_raw())
                });

                (path, decoded)
            }),
            |(path, decoded)| Message::Art(path, decoded),
        )
    }

    fn present(&self) -> f32 {
        let heading = HEADING_SIZE * LINE_HEIGHT + HEADING_PADDING[0] * 2.0 + LIST_SPACING;
        let banner = (sizing::TEXT_SIZE + DATE_SIZE) * LINE_HEIGHT + ROW_PADDING[0] * 2.0 + LIST_SPACING;
        let mut offset = 0.0;

        for entry in &self.entries {
            offset += match entry {
                Entry::Heading(Section::Present) => return offset,
                Entry::Heading(_) => heading,
                Entry::Banner(_) => banner,
            };
        }

        0.0
    }

    fn stock(&mut self, vfs: &Vfs) {
        let wanted: Vec<u32> = self.banner().into_iter().flat_map(|banner| banner.pools.iter().flatten().copied()).chain(self.find.rolls().iter().copied()).collect();

        for id in wanted {
            let Some(unit) = self.units.get_mut(&id).filter(|unit| unit.icon.is_none()) else {
                continue;
            };

            unit.icon = unit.path.as_ref().and_then(|path| header_icon::load(&self.decoded, &vfs.source(path))).map(|icon| icon.handle);
        }
    }

    fn redraw(&mut self, vfs: &Vfs) {
        self.stock(vfs);

        let seed = self.seed.parse::<u32>().ok().filter(|seed| *seed != 0);

        self.table = match (self.listing(), seed) {
            (Some(listing), Some(seed)) => {
                let guaranteed = listing.banner.guaranteed.is_some();

                lines(seed, &listing.banner, ROWS).iter().map(|line| self.columns(line, guaranteed)).collect()
            }
            _ => Vec::new(),
        };
    }

    fn cell(&self, cell: Option<&Cell>) -> Vec<Piece> {
        let Some(cell) = cell else {
            return vec![Piece { text: "-".to_owned(), tier: 0, note: false }];
        };

        let mut pieces = vec![Piece { text: format!("{} {}", cell.spot, self.name(cell.unit)), tier: cell.tier, note: false }];

        if let Some(reroll) = cell.reroll {
            pieces.push(Piece { text: format!("rerolls to {} -> {}", self.name(reroll.unit), reroll.next), tier: cell.tier, note: true });
        }

        for detour in &cell.detours {
            let from = detour.from.map_or_else(String::new, |from| format!("from {from}: "));

            pieces.push(Piece { text: format!("{from}{} -> {}", self.name(detour.unit), detour.next), tier: cell.tier, note: true });
        }

        pieces
    }

    fn promised(&self, promised: Option<&Guaranteed>) -> Vec<Piece> {
        promised.map_or_else(
            || vec![Piece { text: "-".to_owned(), tier: 0, note: false }],
            |promised| vec![Piece { text: format!("{} -> {}", self.name(promised.unit), promised.next), tier: promised.tier, note: false }],
        )
    }

    fn columns(&self, line: &Line, guaranteed: bool) -> Vec<Vec<Piece>> {
        if guaranteed {
            vec![
                self.cell(line.cells[0].as_ref()),
                self.promised(line.guaranteed[0].as_ref()),
                self.promised(line.guaranteed[1].as_ref()),
                self.cell(line.cells[1].as_ref()),
            ]
        } else {
            vec![self.cell(line.cells[0].as_ref()), self.cell(line.cells[1].as_ref())]
        }
    }

    fn refresh(&mut self) -> Task<Message> {
        let account = Account::load();
        let (code, password) = account.shape();

        self.account = code && password;

        let (true, Some(region)) = (self.account, self.region) else {
            return Task::none();
        };

        self.refreshing = true;

        Task::perform(
            smol::unblock(move || seedtrack::refresh(&account, region, VERSION).map(|_| ()).map_err(|failure| refused(&failure))),
            Message::Refreshed,
        )
    }

    pub fn update(&mut self, message: Message, sources: Sources<'_>) -> Task<Message> {
        match message {
            Message::Tab(tab) => {
                self.tab = tab;
                self.open = false;
            }
            Message::Toggle => {
                self.open = !self.open;

                if self.open {
                    return operation::scroll_to(Id::new(MENU_ID), scrollable::AbsoluteOffset { x: 0.0, y: self.present() });
                }
            }
            Message::Fold => self.open = false,
            Message::Pick(index) => {
                self.selected = Some(index);
                self.open = false;
                self.redraw(sources.vfs);

                return self.art();
            }
            Message::Art(path, decoded) => {
                if let Some(handle) = &decoded {
                    self.arts.insert(path.clone(), handle.clone());
                }

                if self.wanted.as_ref() == Some(&path) {
                    self.image = decoded;
                    self.wanted = None;
                }
            }
            Message::SeedChanged(typed) => {
                let typed: String = typed.chars().filter(char::is_ascii_digit).collect();

                if typed.is_empty() || typed.parse::<u32>().is_ok() {
                    self.seed = typed;
                    self.redraw(sources.vfs);
                }
            }
            Message::Refresh => {
                if !self.refreshing {
                    return self.refresh();
                }
            }
            Message::Refreshed(result) => {
                self.refreshing = false;

                match result {
                    Ok(()) => {
                        self.asked = None;

                        return self.enter(sources);
                    }
                    Err(true) => {
                        self.asked.get_or_insert_with(String::new);
                    }
                    Err(false) => (),
                }
            }
            Message::VersionTyped(typed) => self.asked = Some(digits(&typed)),
            Message::VersionRetry => {
                let typed = self.asked.clone().unwrap_or_default();

                if let Some(region) = self.region
                    && versions::set(region, &typed)
                {
                    return self.refresh();
                }
            }
            Message::Find(msg) => {
                let picked = matches!(msg, find::Message::Picker(_));
                let banner = self.selected.and_then(|index| self.catalog.listings.get(index)).map(|listing| &listing.banner);
                let task = self.find.update(msg, banner, &self.units).map(Message::Find);

                if picked {
                    self.stock(sources.vfs);
                }

                return task;
            }
        }

        Task::none()
    }

    pub fn unit_open(&self) -> bool {
        self.find.picker_open()
    }

    pub fn unit_popup_view(&self, window: Size) -> Option<Element<'_, Message>> {
        self.find.picker_open().then(|| self.find.picker_view(window, self.banner(), &self.units).map(Message::Find))
    }

    fn dropdown(&self) -> Element<'_, Message> {
        let listing = self.listing();
        let width = Length::Fixed(self.menu_width);

        let label = listing.map_or_else(|| IDLE_LABEL.to_owned(), Listing::name);
        let mut shown = text(label).size(sizing::TEXT_SIZE).width(Length::Fill);

        if let Some(color) = marked(listing.and_then(|listing| listing.special)) {
            shown = shown.color(color);
        }

        let closed = button(row![shown, text(ARROW).size(sizing::TEXT_SIZE)].spacing(8).align_y(Alignment::Center))
            .width(width)
            .padding(CLOSED_PADDING)
            .style(closed_style)
            .on_press(Message::Toggle);

        let range = listing.map_or_else(|| IDLE_RANGE.to_owned(), Listing::range);
        let range = text(range).size(RANGE_SIZE).style(|theme: &Theme| text::Style { color: Some(theme::weak_text_color(theme)) });

        let mut menu = None;

        if self.open {
            let mut list = Column::new().spacing(LIST_SPACING).padding(LIST_PADDING).width(Length::Fill);

            for entry in &self.entries {
                let shown: Element<'_, Message> = match entry {
                    Entry::Heading(section) => Element::from(
                        row![
                            text(heading(*section)).size(HEADING_SIZE).style(|theme: &Theme| text::Style { color: Some(theme::weak_text_color(theme)) }),
                            rule::horizontal(1),
                        ]
                        .spacing(8)
                        .padding(HEADING_PADDING)
                        .align_y(Alignment::Center),
                    ),
                    Entry::Banner(index) => {
                        let Some(listing) = self.catalog.listings.get(*index) else {
                            continue;
                        };

                        let mut named = text(listing.name()).size(sizing::TEXT_SIZE).width(Length::Fill);

                        if let Some(color) = marked(listing.special) {
                            named = named.color(color);
                        }

                        let date = text(listing.range()).size(DATE_SIZE).style(|theme: &Theme| text::Style { color: Some(theme::weak_text_color(theme)) });

                        button(column![named, date]).width(Length::Fill).padding(ROW_PADDING).style(row_style(self.selected == Some(*index))).on_press(Message::Pick(*index)).into()
                    }
                };

                list = list.push(shown);
            }

            menu = Some(container(smooth_scroll(scrollable(list).id(Id::new(MENU_ID)))).width(Length::Fill).max_height(MENU_HEIGHT).style(menu_style).into());
        }

        container(column![dropdown(closed, menu), range].spacing(4).align_x(Horizontal::Center)).width(Length::Fill).align_x(Horizontal::Center).into()
    }

    fn header(&self) -> Element<'_, Message> {
        let mut bar = row![].spacing(6);

        for (tab, label) in [(Tab::Tracking, "Tracking"), (Tab::Find, "Find")] {
            let chosen = self.tab == tab;

            bar = bar.push(
                button(theme::centered_text(label).size(TAB_SIZE))
                    .width(Length::Fixed(TAB_WIDTH))
                    .height(Length::Fixed(TAB_HEIGHT))
                    .on_press(Message::Tab(tab))
                    .style(move |theme: &Theme, status| theme::header_toggle_button(theme, status, chosen, true)),
            );
        }

        container(bar).width(Length::Fill).align_x(Horizontal::Center).padding([TAB_PADDING, 0.0]).into()
    }

    fn banner_art(&self) -> Element<'_, Message> {
        let art: Element<'_, Message> = match &self.image {
            Some(handle) => iced_image(handle.clone()).width(Length::Fill).content_fit(ContentFit::Contain).into(),
            None => container(Space::new()).width(Length::Fill).height(Length::Fixed(BANNER_HEIGHT)).style(theme::outlined_card_container).into(),
        };

        container(container(art).max_width(BANNER_WIDTH)).width(Length::Fill).align_x(Horizontal::Center).into()
    }

    fn version_prompt(&self) -> Option<Element<'_, Message>> {
        let typed = self.asked.as_ref()?;

        let prompt = row![
            text("Game Version").size(13),
            text_input("X.Y.Z", typed).on_input(Message::VersionTyped).on_submit(Message::VersionRetry).size(12).width(Length::Fixed(VERSION_WIDTH)).style(theme::rounded_input),
            theme::sized_button("Retry", theme::POPUP_ACTION_BUTTON_WIDTH, theme::primary_button).on_press_maybe((!self.refreshing).then_some(Message::VersionRetry)),
        ]
        .spacing(10)
        .align_y(Alignment::Center);

        Some(container(prompt).width(Length::Fill).align_x(Horizontal::Center).into())
    }

    fn tracking(&self) -> Element<'_, Message> {
        responsive(move |size| self.tracks(size.height)).into()
    }

    fn tracks(&self, height: f32) -> Element<'_, Message> {
        let refresh = theme::sized_button(if self.refreshing { "Refreshing..." } else { "Refresh Banners" }, theme::MANAGE_BUTTON_WIDTH, theme::primary_button)
            .on_press_maybe((self.account && !self.refreshing).then_some(Message::Refresh));
        let refresh: Element<'_, Message> = if self.account { refresh.into() } else { hover_hint(refresh, NO_ACCOUNT) };

        let seed_row = row![text_input("Seed...", &self.seed).on_input(Message::SeedChanged).style(theme::rounded_input).width(Length::Fixed(SEED_WIDTH)), refresh]
            .spacing(SPACING)
            .align_y(Alignment::Center);

        let titles: &[&str] = if self.banner().is_some_and(|banner| banner.guaranteed.is_some()) { &GUARANTEED_TITLES } else { &PLAIN_TITLES };

        let header = container(Row::with_children(titles.iter().map(|title| theme::table_cell_text(*title, Length::Fill).size(CELL_SIZE).into())).spacing(SPACING))
            .style(theme::zebra_table_header)
            .padding([6, 10])
            .width(Length::Fill);

        let mut body = Column::new().width(Length::Fill);

        for (index, columns) in self.table.iter().enumerate() {
            let cells = columns.iter().map(|pieces| {
                let stacked = Column::with_children(pieces.iter().map(|piece| {
                    let shown = text(&piece.text).size(if piece.note { NOTE_SIZE } else { CELL_SIZE });

                    match tinted(piece.tier) {
                        Some(color) => shown.color(color).into(),
                        None if piece.note => shown.style(|theme: &Theme| text::Style { color: Some(theme::weak_text_color(theme)) }).into(),
                        None => shown.into(),
                    }
                }));

                container(stacked).width(Length::Fill).into()
            });

            body = body.push(
                container(Row::with_children(cells).spacing(SPACING))
                    .style(move |theme: &Theme| theme::zebra_table_row(theme, index))
                    .padding([4, 10])
                    .width(Length::Fill),
            );
        }

        let mut page = column![self.banner_art(), self.dropdown(), container(seed_row).width(Length::Fill).align_x(Horizontal::Center)].spacing(SPACING).padding(SPACING);

        if let Some(prompt) = self.version_prompt() {
            page = page.push(prompt);
        }

        let table = column![header, smooth_scroll(scrollable(body).height(Length::Fill).width(Length::Fill))].width(Length::Fill).height(Length::Fill);
        let table = container(table).max_width(TABLE_WIDTH).width(Length::Fill).height(Length::Fixed(height));

        smooth_scroll(
            scrollable(column![page, container(table).width(Length::Fill).align_x(Horizontal::Center)].width(Length::Fill))
                .height(Length::Fill)
                .width(Length::Fill),
        )
        .into()
    }

    pub fn view(&self) -> Element<'_, Message> {
        let body = match self.tab {
            Tab::Tracking => self.tracking(),
            Tab::Find => smooth_scroll(
                scrollable(column![self.banner_art(), self.dropdown(), self.find.view(self.banner(), &self.units).map(Message::Find)].spacing(12).padding(SPACING))
                    .height(Length::Fill)
                    .width(Length::Fill),
            )
            .into(),
        };

        let page = column![self.header(), rule::horizontal(1), body].width(Length::Fill).height(Length::Fill);
        let mut area = mouse_area(page);

        if self.open {
            area = area.on_press(Message::Fold);
        }

        if self.tab != Tab::Find {
            return area.into();
        }

        let area = area.on_move(|at| Message::Find(find::Message::Moved(at))).on_release(Message::Find(find::Message::Released));
        let area = if self.find.dragging() { area.interaction(mouse::Interaction::Grabbing) } else { area };

        stack![area, self.find.ghost(&self.units).map(Message::Find)].width(Length::Fill).height(Length::Fill).into()
    }
}
