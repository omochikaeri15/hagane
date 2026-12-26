use super::panel::{Action, Node, Panel, View};
use crate::Vfs;

pub(super) const TITLE: &str = "Unused File";

pub(super) const FOLDER: &str = "Unused";

pub const FILES: [(&str, Fate); 4] = [
    ("AbilityLimit.csv", Fate::Unread),
    ("point_condition.csv", Fate::Unread),
    ("rewardStage.csv", Fate::Unheeded),
    ("equipment_filter.tsv", Fate::Unheeded),
];

pub(super) const FAMILIES: [(&str, &str, &str); 1] = [("gatyachara_", "_z.png", "Black Gacha Images")];

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Fate {
    Unread,
    Unheeded,
}

#[derive(Clone, PartialEq)]
pub struct Plan {
    pub label: String,
    pub fate: Fate,
}

pub fn plan(label: String, file: &str) -> Plan {
    let fate = FILES.into_iter().find(|(name, _)| *name == file).map_or(Fate::Unread, |(_, fate)| fate);

    Plan { label, fate }
}

pub fn notice(fate: Fate, version: &str) -> String {
    match fate {
        Fate::Unread => format!("Cat game version {version} never reads this file."),
        Fate::Unheeded => format!("Cat game version {version} loads this file but never uses what it holds."),
    }
}

struct Bench {
    plan: Plan,
    notice: String,
}

pub fn panel(plan: Plan, version: &str) -> Box<dyn Panel> {
    let notice = notice(plan.fate, version);

    Box::new(Bench { plan, notice })
}

impl Panel for Bench {
    fn view(&self) -> View {
        View { title: self.plan.label.clone(), family: "unused".to_owned(), body: Some(Node::text(self.notice.clone()).tag("center notice body")), ..View::default() }
    }

    fn act(&mut self, _vfs: &Vfs, _action: Action) {}

    fn restore(&mut self, _vfs: &Vfs) -> bool {
        false
    }
}
