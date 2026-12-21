use std::cell::RefCell;
use std::collections::HashMap;

use iced::alignment::Horizontal;
use iced::widget::image::Handle;
use iced::widget::text::Wrapping;
use iced::widget::{button, column, container, image as iced_image, row, text, tooltip};
use iced::{Alignment, Element, Font, Length, Theme};
use codex::chapter::map::{BonusType, RuleType, ScoreBonusMapEntry, SpecialRulesMapEntry};
use codex::chapter::stage::{BossType, EnemyAmount};
use codex::common::{strip_html_tags, BreakHandling};
use tracing::warn;

use foundry::common::context::GlobalContext;
use foundry::domains::enemy::scanner::EnemyEntry;
use foundry::domains::stage::sheet::stacked;
use foundry::domains::stage::{restrictions, Map, Stage};
use foundry::systems::combat::registry::Magnification;
use foundry::systems::treasure::{self, Bonus};
use foundry::Source;

use crate::app::theme;
use crate::editor;
use crate::common::glyphs::{self, Ruler};
use crate::common::item_icon;
use crate::widget::{section, subsection};

const MAX_ICON_SIZE: f32 = 32.0;
const HEADER_TEXT_SIZE: f32 = 12.0;
const CELL_TEXT_SIZE: f32 = 12.0;
const CELL_PADDING: [u16; 2] = [4, 6];
const COLUMN_SPACING: f32 = 6.0;
const BODY_SPACING: f32 = 10.0;
const LINE_SPACING: f32 = 2.0;
const LABEL_TEXT_SIZE: f32 = 11.0;
const LABEL_LINES: usize = 2;
const LABEL_SLACK: f32 = 1.0;

const ENEMY_COLUMN: u16 = 4;
const COUNT_COLUMN: u16 = 5;
const MAG_COLUMN: u16 = 9;
const MAG_SPLIT_COLUMN: u16 = 9;
const BASE_COLUMN: u16 = 6;
const SPAWN_COLUMN: u16 = 6;
const RESPAWN_COLUMN: u16 = 9;
const LAYER_COLUMN: u16 = 6;
const BOSS_COLUMN: u16 = 8;
const SCORE_COLUMN: u16 = 5;
const KILLS_COLUMN: u16 = 5;
const FIXED_PORTIONS: u16 = ENEMY_COLUMN + COUNT_COLUMN + MAG_COLUMN + BASE_COLUMN + SPAWN_COLUMN + RESPAWN_COLUMN + LAYER_COLUMN + BOSS_COLUMN + KILLS_COLUMN;
const FIXED_COLUMNS: f32 = 9.0;

fn enemy_room(scored: bool) -> f32 {
    let (portions, columns) = if scored { (FIXED_PORTIONS + SCORE_COLUMN, FIXED_COLUMNS + 1.0) } else { (FIXED_PORTIONS, FIXED_COLUMNS) };
    let inner = super::CONTENT_WIDTH - f32::from(CELL_PADDING[1]) * 2.0 - COLUMN_SPACING * (columns - 1.0);

    inner * f32::from(ENEMY_COLUMN) / f32::from(portions) - LABEL_SLACK
}

fn fits(label: &str, room: f32) -> bool {
    let mut ruler = Ruler::new(Font::DEFAULT, LABEL_TEXT_SIZE);
    let space = ruler.width(" ");
    let mut lines = 0;

    for paragraph in label.split('\n') {
        let mut used = 0.0;

        lines += 1;

        for word in paragraph.split_whitespace() {
            let pieces: Vec<f32> = if word.chars().any(glyphs::wide) {
                word.chars().map(|glyph| ruler.width(glyph.encode_utf8(&mut [0; 4]))).collect()
            } else {
                vec![ruler.width(word)]
            };

            for (part, wide) in pieces.into_iter().enumerate() {
                let lead = if part == 0 && used > 0.0 { space } else { 0.0 };

                if wide > room {
                    return false;
                }

                if used + lead + wide > room {
                    lines += 1;
                    used = wide;
                } else {
                    used += lead + wide;
                }
            }
        }
    }

    lines <= LABEL_LINES
}

fn format_enemy_amount(spawn_amount: &EnemyAmount) -> String {
    match spawn_amount {
        EnemyAmount::Infinite => "∞".to_string(),
        EnemyAmount::Limit(limit_amount) => limit_amount.to_string(),
    }
}

fn format_spawn_timer(time_flag: u32, start_frame: u32, base_hp_perc: u32) -> String {
    if base_hp_perc != 100 && time_flag == 0 {
        return "-".to_string();
    }
    format!("{}f", start_frame)
}

fn format_enemy_respawn(spawn_amount: &EnemyAmount, respawn_min_frames: u32, respawn_max_frames: u32) -> String {
    if spawn_amount == &EnemyAmount::Limit(1) {
        return "-".to_string();
    }

    if respawn_min_frames == respawn_max_frames {
        return format!("{}f", respawn_min_frames);
    }

    format!("{}f ~ {}f", respawn_min_frames, respawn_max_frames)
}

fn format_layer(layer_min: i32, layer_max: i32) -> String {
    if layer_min == layer_max {
        return layer_min.to_string();
    }
    format!("{} ~ {}", layer_min, layer_max)
}

fn format_boss_type(boss_type: &BossType) -> String {
    match boss_type {
        BossType::None => "-".to_string(),
        BossType::Boss => "Boss".to_string(),
        BossType::ScreenShake => "Shake".to_string(),
        BossType::Unknown(_) => "Unknown".to_string(),
    }
}

fn format_kill_count(kill_count: u32) -> String {
    if kill_count == 0 { "-".to_string() } else { kill_count.to_string() }
}

fn format_score(score: u32) -> String {
    if score == 0 { "-".to_string() } else { score.to_string() }
}

fn format_base_hp_percentage(base_hp_perc: u32, is_dojo_mechanic: bool) -> String {
    if is_dojo_mechanic {
        return base_hp_perc.to_string();
    }
    if base_hp_perc == 100 {
        return "-".to_string();
    }
    format!("{}%", base_hp_perc)
}

fn format_special_rule(rule: &SpecialRulesMapEntry, global_ctx: &GlobalContext) -> String {
    let explanation_key = if !rule.explanation_label.is_empty() {
        rule.explanation_label.clone()
    } else if let Some(prefix) = rule.name_label.trim().strip_suffix("Name") {
        format!("{prefix}Explanation")
    } else {
        String::new()
    };

    let raw_description = if !explanation_key.is_empty() {
        global_ctx.localizable.lookup(&explanation_key).unwrap_or_default()
    } else {
        &String::new()
    };

    let mut description = strip_html_tags(raw_description, BreakHandling::Space);

    if description.is_empty() {
        if !explanation_key.is_empty() {
            warn!(key = %explanation_key, name_label = %rule.name_label, "missing localization for special rule explanation, falling back to raw enum parsing");
        }

        let mut fallback = String::new();
        for target_rule in &rule.rules {
            let formatted_rule = match target_rule {
                RuleType::TrustFund(params) => format!("Trust Fund {:?}", params),
                RuleType::CooldownEquality(params) => format!("Cooldown Equality {:?}", params),
                RuleType::LineupLimit(params) => format!("Lineup Limit {:?}", params),
                RuleType::RarityLimit(params) => format!("Rarity Limit {:?}", params),
                RuleType::CheapLabor(params) => format!("Cheap Labor {:?}", params),
                RuleType::CatCost(params) => format!("Cat Cost {:?}", params),
                RuleType::CatProduction(params) => format!("Cat Production {:?}", params),
                RuleType::TotalDeployLimit(params) => format!("Total Deploy Limit {:?}", params),
                RuleType::MoreThanOne(params) => format!("More Than One {:?}", params),
                RuleType::MegaCatCannon(params) => format!("Mega Cat Cannon {:?}", params),
                RuleType::UniformMotion(params) => format!("Uniform Motion {:?}", params),
                RuleType::CompoundingCost(params) => format!("Compounding Cost {:?}", params),
                RuleType::Unknown(id, params) => format!("Unknown Rule {} {:?}", id, params),
            };
            fallback.push_str(&formatted_rule);
            fallback.push('\n');
        }
        description = fallback.trim().to_string();
    } else {
        for target_rule in &rule.rules {
            let parameters = match target_rule {
                RuleType::TrustFund(params) => params,
                RuleType::CooldownEquality(params) => params,
                RuleType::LineupLimit(params) => params,
                RuleType::RarityLimit(params) => params,
                RuleType::CheapLabor(params) => params,
                RuleType::CatCost(params) => params,
                RuleType::CatProduction(params) => params,
                RuleType::TotalDeployLimit(params) => params,
                RuleType::MoreThanOne(params) => params,
                RuleType::MegaCatCannon(params) => params,
                RuleType::UniformMotion(params) => params,
                RuleType::CompoundingCost(params) => params,
                RuleType::Unknown(_, params) => params,
            };

            for param in parameters {
                description = description.replacen("%d", &param.to_string(), 1);
            }
        }
    }

    description
}

fn format_score_bonus(score_bonus: &ScoreBonusMapEntry, global_ctx: &GlobalContext) -> String {
    let lookup_key = if !score_bonus.explanation_label.is_empty() {
        &score_bonus.explanation_label
    } else {
        &score_bonus.name_label
    };

    let raw_description = global_ctx.localizable.lookup(lookup_key).unwrap_or_default();
    let mut description = strip_html_tags(raw_description, BreakHandling::Space);

    if description.is_empty() {
        description = format!("【{}】 Localization data missing.", lookup_key);
    } else {
        for bonus in &score_bonus.bonuses {
            let parameters = match bonus {
                BonusType::Weaken(params) => params,
                BonusType::Freeze(params) => params,
                BonusType::Slow(params) => params,
                BonusType::Knockback(params) => params,
                BonusType::StrongAttack(params) => params,
                BonusType::MassiveDamage(params) => params,
                BonusType::StrongDefense(params) => params,
                BonusType::Resist(params) => params,
                BonusType::Unknown(_, params) => params,
            };

            for param in parameters {
                description = description.replacen("%d", &param.to_string(), 1);
            }
        }
    }

    description
}

fn header_cell<'a>(label: &'a str, portion: u16) -> Element<'a, super::Message> {
    theme::table_cell_text(label, Length::FillPortion(portion)).size(HEADER_TEXT_SIZE).into()
}

fn value_cell<'a>(label: impl ToString, portion: u16) -> Element<'a, super::Message> {
    container(theme::centered_text(label.to_string()).size(CELL_TEXT_SIZE))
        .width(Length::FillPortion(portion))
        .align_x(Horizontal::Center)
        .into()
}

#[derive(Default)]
struct Summary {
    restrictions: Vec<String>,
    rule: Option<String>,
    score_bonus: Option<String>,
}

struct Label {
    name: String,
    scored: bool,
    width: usize,
    shown: String,
}

#[derive(Default)]
pub struct State {
    icon_cache: RefCell<HashMap<u32, Handle>>,
    labels: RefCell<HashMap<u32, Label>>,
    summary: Summary,
}

impl State {
    pub fn refresh(&mut self, selected: Option<(&Stage, &Map)>, selected_crown: u8, global_ctx: &GlobalContext) {
        self.summary = selected.map_or_else(Summary::default, |(stage, map)| Summary {
            restrictions: restrictions::parse_restrictions(stage, selected_crown as i8, *global_ctx),
            rule: map.special_rules.as_ref().map(|rule| format_special_rule(rule, global_ctx)),
            score_bonus: map.score_bonuses.as_ref().map(|score_bonus| format_score_bonus(score_bonus, global_ctx)),
        });
    }

    pub fn forget(&self, id: u32) {
        self.icon_cache.borrow_mut().remove(&id);
        self.labels.borrow_mut().remove(&id);
    }

    pub fn clear_icons(&self) {
        self.icon_cache.borrow_mut().clear();
        self.labels.borrow_mut().clear();
    }

    fn label(&self, id: u32, name: &str, scored: bool, width: usize) -> String {
        if let Some(held) = self.labels.borrow().get(&id)
            && held.scored == scored
            && held.width == width
            && held.name == name
        {
            return held.shown.clone();
        }

        let shown = Some(stacked(name)).filter(|label| !label.is_empty() && fits(label, enemy_room(scored))).unwrap_or_else(|| format!("{id:0width$}"));

        self.labels.borrow_mut().insert(id, Label { name: name.to_owned(), scored, width, shown: shown.clone() });
        shown
    }

    fn icon(&self, id: u32, path: &std::path::Path) -> Option<Handle> {
        if let Some(cached) = self.icon_cache.borrow().get(&id) {
            return Some(cached.clone());
        }

        let handle = item_icon::load_scaled(&Source::disk(path), MAX_ICON_SIZE as u32)?;
        self.icon_cache.borrow_mut().insert(id, handle.clone());
        Some(handle)
    }

    pub fn view<'a>(
        &'a self,
        stage: &'a Stage,
        map: &'a Map,
        selected_crown: u8,
        enemy_registry: &'a HashMap<u32, EnemyEntry>,
        enemy_name_registry: &'a [String],
        bonus: &Bonus,
    ) -> Element<'a, super::Message> {
        let id_width = enemy_registry.values().next().map_or(0, |entry| entry.id_width);
        let mut content = column![].spacing(BODY_SPACING);

        if !self.summary.restrictions.is_empty() {
            let mut restriction_col = column![].spacing(LINE_SPACING);
            for line in &self.summary.restrictions {
                restriction_col = restriction_col.push(text(line.as_str()));
            }
            content = content.push(subsection("Restrictions", restriction_col));
        }

        if let Some(rule) = &self.summary.rule {
            let mut rules_col = column![text(rule.as_str())].spacing(LINE_SPACING);
            if !map.invalid_combos.is_empty() {
                rules_col = rules_col.push(text(format!("Disabled Combos: {} total", map.invalid_combos.len())));
            }
            content = content.push(subsection("Rules", rules_col));
        }

        if let Some(score_bonus) = &self.summary.score_bonus {
            content = content.push(subsection("Score Bonus", text(score_bonus.as_str())));
        }

        if stage.enemies.is_empty() {
            return editor::target(
                section("Battleground", Length::Fixed(super::CONTENT_WIDTH), content.push(text("No enemies defined for this stage."))),
                editor::Target::StageGround,
            );
        }

        let crowns = selected_crown.saturating_add(1);
        let chapter = treasure::chapter(&stage.category, stage.map_id);

        let show_score_column = stage.enemies.iter().any(|enemy| enemy.score > 0);
        let is_dojo_mechanic = stage.enemies.iter().any(|enemy| enemy.base_hp_perc > 100);
        let has_split_magnification = stage.enemies.iter().any(|enemy| Magnification::spawned(stage, enemy, crowns).split());

        let mag_column = if has_split_magnification { MAG_SPLIT_COLUMN } else { MAG_COLUMN };
        let mag_header = if has_split_magnification { "Magnification %\n(HP% / ATK%)" } else { "Magnification %" };
        let base_header = if is_dojo_mechanic { "Dmg #" } else { "Base %" };

        let mut header_row = row![
            header_cell("Enemy", ENEMY_COLUMN),
            header_cell("Count", COUNT_COLUMN),
            header_cell(mag_header, mag_column),
            header_cell(base_header, BASE_COLUMN),
            header_cell("Spawn", SPAWN_COLUMN),
            header_cell("Respawn", RESPAWN_COLUMN),
            header_cell("Layer", LAYER_COLUMN),
            header_cell("Boss", BOSS_COLUMN),
        ].spacing(COLUMN_SPACING).align_y(Alignment::Center);

        if show_score_column {
            header_row = header_row.push(header_cell("Score", SCORE_COLUMN));
        }
        header_row = header_row.push(header_cell("Kills", KILLS_COLUMN));

        let mut grid = column![
            container(header_row).style(theme::zebra_table_header).padding(CELL_PADDING).width(Length::Fill)
        ].width(Length::Fixed(super::CONTENT_WIDTH));

        for (index, spawn) in stage.enemies.iter().enumerate() {
            let given_name = enemy_name_registry.get(spawn.enemy_id as usize).map_or("", String::as_str);
            let resolved_name = if given_name.is_empty() { format!("{:0width$}-E", spawn.enemy_id, width = id_width) } else { given_name.to_owned() };
            let magnification = Magnification::spawned(stage, spawn, crowns);

            let icon_content: Element<'a, super::Message> = enemy_registry.get(&spawn.enemy_id)
                .and_then(|entry| entry.icon_path.as_ref())
                .and_then(|path| self.icon(spawn.enemy_id, path))
                .map_or_else(
                    || {
                        let label = text(self.label(spawn.enemy_id, given_name, show_score_column, id_width))
                            .size(LABEL_TEXT_SIZE)
                            .width(Length::Fill)
                            .align_x(Horizontal::Center)
                            .wrapping(Wrapping::WordOrGlyph);

                        container(label)
                            .width(Length::Fixed(enemy_room(show_score_column)))
                            .height(Length::Fixed(MAX_ICON_SIZE))
                            .align_y(Alignment::Center)
                            .clip(true)
                            .into()
                    },
                    |handle| iced_image(handle).width(Length::Fixed(MAX_ICON_SIZE)).height(Length::Fixed(MAX_ICON_SIZE)).into(),
                );

            let clickable_icon = button(icon_content)
                .padding(0)
                .on_press(super::Message::JumpToEnemy(spawn.enemy_id, enemy_registry.get(&spawn.enemy_id).map_or(magnification, |entry| magnification.folded(&entry.stats)).text()))
                .style(|theme: &Theme, _status| button::Style { text_color: theme.palette().text, ..button::Style::default() });

            let icon_element: Element<'a, super::Message> = tooltip(
                clickable_icon,
                container(text(resolved_name.clone())).padding(6).style(container::bordered_box),
                tooltip::Position::Top,
            ).into();

            let gap = enemy_registry.get(&spawn.enemy_id).map_or(0, |entry| bonus.weakening(&entry.stats, chapter));
            let (health, attack) = magnification.shown(gap);
            let formatted_mag = if magnification.split() { format!("{health}% / {attack}%") } else { format!("{health}%") };

            let mut value_row = row![
                container(icon_element).width(Length::FillPortion(ENEMY_COLUMN)).align_x(Horizontal::Center).align_y(Alignment::Center),
                value_cell(format_enemy_amount(&spawn.amount), COUNT_COLUMN),
                value_cell(formatted_mag, mag_column),
                value_cell(format_base_hp_percentage(spawn.base_hp_perc, is_dojo_mechanic), BASE_COLUMN),
                value_cell(format_spawn_timer(spawn.time_flag, spawn.start_frame, spawn.base_hp_perc), SPAWN_COLUMN),
                value_cell(format_enemy_respawn(&spawn.amount, spawn.respawn_min, spawn.respawn_max), RESPAWN_COLUMN),
                value_cell(format_layer(spawn.layer_min, spawn.layer_max), LAYER_COLUMN),
                value_cell(format_boss_type(&spawn.boss_type), BOSS_COLUMN),
            ].spacing(COLUMN_SPACING).align_y(Alignment::Center);

            if show_score_column {
                value_row = value_row.push(value_cell(format_score(spawn.score), SCORE_COLUMN));
            }
            value_row = value_row.push(value_cell(format_kill_count(spawn.kill_count), KILLS_COLUMN));

            grid = grid.push(
                container(value_row)
                    .style(move |theme: &Theme| theme::zebra_table_row(theme, index))
                    .padding(CELL_PADDING)
                    .width(Length::Fill),
            );
        }

        editor::target(
            section("Battleground", Length::Fixed(super::CONTENT_WIDTH), content.push(grid)),
            editor::Target::StageGround,
        )
    }
}
