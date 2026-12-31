use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use iced::alignment::Horizontal;
use iced::widget::image::Handle;
use iced::widget::{column, container, image as iced_image, row, space, text, tooltip, Column};
use iced::{Alignment, Element, Length, Theme};
use codex::cat::unit::{Equipment, UnitBuy};
use codex::chapter::stage::RewardStructure;

use foundry::domains::cat::orbs::Faces;
use foundry::domains::stage::treasure::{self, DropArt, ResolvedDrop};
use foundry::domains::stage::Stage;
use foundry::systems::combat::NameBook;
use foundry::{Source, Vault};

use crate::app::theme;
use crate::common::item_icon;
use crate::editor;
use crate::widget::section;

pub(super) const TREASURE_TABLE_WIDTH: f32 = 345.0;
const MAX_ICON_SIZE: f32 = 32.0;
pub(super) const HEADER_TEXT_SIZE: f32 = 13.0;
pub(super) const CELL_PADDING: [u16; 2] = [4, 8];
pub(super) const COLUMN_SPACING: f32 = 8.0;
const TABLE_GAP: f32 = 15.0;

fn format_treasure_rule(drop_rule: i32) -> &'static str {
    match drop_rule {
        1 | 2 => "First Drop Once",
        -2..=0 => "Unlimited",
        -3 => "Guaranteed (Once)",
        -4 => "Guaranteed (Unlimited)",
        _ => "Unknown Rule",
    }
}

#[derive(Default)]
struct Orbs {
    list: Arc<Vec<Equipment>>,
    faces: Option<Faces>,
    drawn: HashMap<u32, Handle>,
}

#[derive(Clone, Copy)]
pub struct Tables<'a> {
    pub vault: &'a Vault,
    pub names: &'a NameBook,
    pub drop_charas: &'a HashMap<u32, u32>,
    pub unit_buys: &'a HashMap<u32, UnitBuy>,
}

impl Tables<'_> {
    fn resolve(&self, item_id: u32, amount: u32) -> ResolvedDrop {
        treasure::resolve_drop(self.vault, self.names, item_id, amount, self.drop_charas, self.unit_buys)
    }
}

#[derive(Default)]
pub struct State {
    icon_cache: RefCell<HashMap<u32, Handle>>,
    orbs: RefCell<Orbs>,
}

impl State {
    pub fn forget(&self, id: u32) {
        self.icon_cache.borrow_mut().remove(&id);
    }

    pub fn clear_icons(&self) {
        self.icon_cache.borrow_mut().clear();
        self.clear_orbs();
    }

    pub fn clear_orbs(&self) {
        *self.orbs.borrow_mut() = Orbs::default();
    }

    fn orb(&self, vault: &Vault, orb: u32) -> Option<Handle> {
        let list = vault.vds.cats.orbs(&vault.vfs);
        let mut held = self.orbs.borrow_mut();

        if !Arc::ptr_eq(&held.list, &list) {
            *held = Orbs { list, ..Orbs::default() };
        }

        if let Some(found) = held.drawn.get(&orb) {
            return Some(found.clone());
        }

        let Orbs { list, faces, drawn } = &mut *held;
        let face = faces.get_or_insert_with(|| Faces::load(&vault.vfs)).face(list.get(orb as usize)?)?;
        let handle = item_icon::scaled(face, MAX_ICON_SIZE as u32)?;

        drawn.insert(orb, handle.clone());

        Some(handle)
    }

    fn art(&self, vault: &Vault, item_id: u32, art: &DropArt) -> Option<Handle> {
        match art {
            DropArt::Missing => None,
            DropArt::File(path) => self.icon(item_id, path),
            DropArt::Orb(orb) => self.orb(vault, *orb),
        }
    }

    fn icon(&self, id: u32, path: &Path) -> Option<Handle> {
        if let Some(cached) = self.icon_cache.borrow().get(&id) {
            return Some(cached.clone());
        }

        let handle = item_icon::load_scaled(&Source::disk(path), MAX_ICON_SIZE as u32)?;
        self.icon_cache.borrow_mut().insert(id, handle.clone());
        Some(handle)
    }

    fn item_row<'a>(
        &'a self,
        index: usize,
        item_id: u32,
        left_label: String,
        amount_label: String,
        icon: Option<Handle>,
        drop_name: String,
    ) -> Element<'a, super::Message> {
        let icon_element: Element<'a, super::Message> = match icon {
            Some(handle) => tooltip(
                iced_image(handle).width(Length::Fixed(MAX_ICON_SIZE)).height(Length::Fixed(MAX_ICON_SIZE)),
                container(text(drop_name.clone())).padding(6).style(container::bordered_box),
                tooltip::Position::Top,
            ).into(),
            None => theme::centered_text(drop_name).into(),
        };

        let held = container(
            row![
                theme::table_cell_text(left_label, Length::FillPortion(1)),
                container(icon_element).width(Length::FillPortion(1)).align_x(Horizontal::Center),
                theme::table_cell_text(amount_label, Length::FillPortion(1)),
            ]
                .spacing(COLUMN_SPACING)
                .align_y(Alignment::Center)
        )
            .style(move |theme: &Theme| theme::zebra_table_row(theme, index))
            .padding(CELL_PADDING)
            .width(Length::Fill);

        editor::target(held, editor::Target::TreasureDrop(item_id))
    }

    pub fn view<'a>(&'a self, stage: &'a Stage, tables: Tables<'_>) -> Element<'a, super::Message> {
        match &stage.rewards {
            RewardStructure::Treasure { drop_rule, .. } => {
                self.drop_table(&stage.rewards, format_treasure_rule(*drop_rule), tables)
                    .unwrap_or_else(|| space().into())
            }
            RewardStructure::Timed { scores, .. } => {
                let drops = self.drop_table(&stage.rewards, format_treasure_rule(-2), tables);

                if scores.is_empty() {
                    return drops.unwrap_or_else(|| space().into());
                }

                let mut grid = column![header_row("Score")];

                for (index, score) in scores.iter().enumerate() {
                    let resolved = tables.resolve(score.item_id, score.amount);
                    let icon = self.art(tables.vault, score.item_id, &resolved.art);

                    grid = grid.push(self.item_row(index, score.item_id, score.score.to_string(), resolved.amount_display, icon, resolved.name));
                }

                column![]
                    .push(drops)
                    .push(table("Timed Score Rewards", grid))
                    .spacing(TABLE_GAP)
                    .into()
            }
            RewardStructure::None => space().into(),
        }
    }

    fn drop_table<'a>(&'a self, rewards: &RewardStructure, rule: &str, tables: Tables<'_>) -> Option<Element<'a, super::Message>> {
        let rolled: Vec<_> = rewards
            .drops()
            .iter()
            .zip(rewards.odds())
            .filter(|(_, odds)| odds.first > 0.0 || odds.repeat > 0.0)
            .collect();

        if rolled.is_empty() {
            return None;
        }

        let mut grid = column![header_row("Chance")];

        for (index, (drop, odds)) in rolled.into_iter().enumerate() {
            let resolved = tables.resolve(drop.item_id, drop.amount);
            let icon = self.art(tables.vault, drop.item_id, &resolved.art);

            grid = grid.push(self.item_row(index, drop.item_id, treasure::odds(odds), resolved.amount_display, icon, resolved.name));
        }

        Some(table(format!("Treasure | {rule}"), grid))
    }
}

fn header_row<'a>(first_column: &'a str) -> Element<'a, super::Message> {
    container(
        row![
            theme::table_cell_text(first_column, Length::FillPortion(1)).size(HEADER_TEXT_SIZE),
            theme::table_cell_text("Item", Length::FillPortion(1)).size(HEADER_TEXT_SIZE),
            theme::table_cell_text("Amount", Length::FillPortion(1)).size(HEADER_TEXT_SIZE),
        ]
            .spacing(COLUMN_SPACING)
    )
        .style(theme::zebra_table_header)
        .padding(CELL_PADDING)
        .width(Length::Fill)
        .into()
}

fn table<'a>(title: impl ToString, grid: Column<'a, super::Message>) -> Element<'a, super::Message> {
    let panel = container(section(title, Length::Fill, grid.width(Length::Fill)))
        .width(Length::Fixed(TREASURE_TABLE_WIDTH));

    editor::target(panel, editor::Target::StageDrops)
}
