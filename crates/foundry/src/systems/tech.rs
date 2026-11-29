use tracing::warn;

use codex::cat::{base_upgrade, AbilityData};

use crate::Vfs;

pub(crate) const TABLE: &str = "AbilityData.csv";
pub(crate) const RESEARCH: usize = 6;
pub(crate) const ACCOUNTING: usize = 7;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tech {
    pub name: &'static str,
    pub slot: usize,
    level: u32,
    plus: u32,
}

pub const TECHS: [Tech; 10] = [
    Tech { name: "Cat Cannon Attack", slot: 1, level: 20, plus: 10 },
    Tech { name: "Cat Cannon Range", slot: 2, level: 10, plus: 0 },
    Tech { name: "Cat Cannon Charge", slot: 3, level: 20, plus: 10 },
    Tech { name: "Worker Cat Efficiency", slot: 4, level: 20, plus: 10 },
    Tech { name: "Worker Cat Wallet", slot: 5, level: 20, plus: 10 },
    Tech { name: "Cat Base Health", slot: 6, level: 20, plus: 10 },
    Tech { name: "Research", slot: 7, level: 20, plus: 10 },
    Tech { name: "Accounting", slot: 8, level: 20, plus: 10 },
    Tech { name: "Study", slot: 9, level: 20, plus: 10 },
    Tech { name: "Cat Energy", slot: 10, level: 20, plus: 10 },
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TechCaps([(u32, u32); TECHS.len()]);

impl Default for TechCaps {
    fn default() -> Self {
        Self(TECHS.map(|tech| (tech.level, tech.plus)))
    }
}

impl TechCaps {
    pub(crate) fn load(vfs: &Vfs) -> Self {
        let table = vfs.find(TABLE).and_then(|path| vfs.read(&path).ok()).and_then(|bytes| {
            AbilityData::parse(bytes, None).inspect_err(|err| warn!("The tech level caps could not be read, so the vanilla ones apply: {}", err)).ok()
        });

        Self::read(table.as_ref())
    }

    fn read(table: Option<&AbilityData>) -> Self {
        Self(TECHS.map(|tech| {
            tech.slot
                .checked_sub(1)
                .and_then(|row| table?.caps(row))
                .map_or((tech.level, tech.plus), |(level, plus)| (u32::try_from(level).unwrap_or(0).max(1), u32::try_from(plus).unwrap_or(0)))
        }))
    }

    pub(crate) fn get(&self, index: usize) -> (u32, u32) {
        self.0.get(index).copied().unwrap_or((1, 0))
    }

    pub fn hint(&self, index: usize) -> String {
        let (level, plus) = self.get(index);

        if plus > 0 { format!("{level}+{plus}") } else { level.to_string() }
    }

    pub(crate) fn peak(&self, index: usize) -> i32 {
        let (level, plus) = self.get(index);

        base_upgrade(level, plus)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_caps_follow_the_upgrade_table() {
        let table = AbilityData::parse("5000,0,40,5,10,\n5000,0,15,2,10,\n5000,0,-3,-1,10,\n", None).unwrap();
        let caps = TechCaps::read(Some(&table));

        assert_eq!(caps.get(0), (40, 5));
        assert_eq!(caps.get(1), (15, 2));
        assert_eq!(caps.hint(0), "40+5");
        assert_eq!(caps.get(2), (1, 0), "a nonsense cap still leaves the starting level");
        assert_eq!(caps.get(3), (20, 10), "a tech the table has no row for keeps the vanilla cap");
        assert_eq!(TechCaps::read(None), TechCaps::default(), "no table at all means the vanilla caps");
    }

    // The engine stores the base one lower, so a maxed 20+10 reads as 29.
    #[test]
    fn a_maxed_tech_reads_as_the_engine_counts_it() {
        let vanilla = TechCaps::default();
        let table = AbilityData::parse("5000,0,20,10,10,\n".repeat(6) + "5000,0,25,5,10,\n5000,0,30,15,10,\n", None).unwrap();
        let modded = TechCaps::read(Some(&table));

        assert_eq!(vanilla.peak(RESEARCH), 29);
        assert_eq!(vanilla.peak(ACCOUNTING), 29);
        assert_eq!(modded.peak(RESEARCH), 29);
        assert_eq!(modded.peak(ACCOUNTING), 44);
    }
}
