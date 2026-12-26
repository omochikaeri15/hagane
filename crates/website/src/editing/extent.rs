use foundry::systems::editor::figures::Subject;
use foundry::systems::editor::{Pane, prose};

const FALLBACK: (f32, f32) = (460.0, 520.0);
const PROSE_WIDTH: f32 = 420.0;
const PROSE_NARROW: f32 = PROSE_WIDTH * 0.6;
const PROSE_INPUT: f32 = 13.0;
const PROSE_PADDING: f32 = 4.0;
const PROSE_GAP: f32 = 8.0;
const PROSE_BODY: f32 = 12.0;
const PROSE_NOTICE: f32 = 11.0 * 1.3 * 2.0;
const HEADER: f32 = 28.0;

fn worded(subject: prose::Subject) -> (f32, f32) {
    let width = match subject {
        prose::Subject::EnemyName | prose::Subject::ComboName | prose::Subject::MapName | prose::Subject::StageName => PROSE_NARROW,
        _ => PROSE_WIDTH,
    };
    let fields = subject.labels().len() as f32 + f32::from(u8::from(subject == prose::Subject::TalentText));
    let field = PROSE_INPUT * 1.3 + PROSE_PADDING * 2.0;
    let sync = PROSE_INPUT * 1.3 + (PROSE_PADDING + 1.0) * 2.0;
    let height = field * fields + PROSE_GAP * (fields - 1.0) + sync + PROSE_GAP + PROSE_BODY * 3.0 + subject.notice().map_or(0.0, |_| PROSE_NOTICE + PROSE_GAP) + HEADER;

    (width, height)
}

fn figures(subject: Subject) -> (f32, f32) {
    match subject {
        Subject::Cat | Subject::Enemy | Subject::Buy | Subject::Curve => (364.0, 376.0),
        Subject::Talents => (760.0, 540.0),
        Subject::Costs | Subject::MapStage | Subject::MapDrops | Subject::ExpCurve | Subject::TipRules | Subject::PopupTriggers | Subject::MapSheets | Subject::MenuTextSettings | Subject::TraitIcons | Subject::AbilityIcons | Subject::LineupRankGroups | Subject::LineupBands | Subject::LineupRatings | Subject::TipSettings | Subject::DiscoveryMedals | Subject::EnigmaGroups | Subject::EnigmaDrops | Subject::EnigmaRates | Subject::EnigmaLotteries | Subject::ZonedInSteps | Subject::ShrineOfferings | Subject::ExpeditionAreas | Subject::UnitLimits | Subject::GuideEntries | Subject::DevelopmentCosts => (364.0, 520.0),
        Subject::Combo => (420.0, 255.0),
        Subject::ItemBuy | Subject::MapOption | Subject::Background | Subject::Difficulty | Subject::OrbTraits | Subject::Club | Subject::Conditions | Subject::MissionUnlocks | Subject::MissionGroups | Subject::GachaOptions | Subject::ChanceAnimations => (364.0, 460.0),
        Subject::Upgrade | Subject::GamatotoLimit | Subject::GamatotoUnlock | Subject::GamatotoDrop => (364.0, 360.0),
        Subject::ComboParam | Subject::Shakes | Subject::Recipes | Subject::Shop | Subject::Missions | Subject::QuestStages | Subject::SlotLottery | Subject::LabyrinthLottery | Subject::MonthlyMissions | Subject::DojoChests | Subject::ComboCategories | Subject::FanfareTiers | Subject::FortuneOdds | Subject::PrizePatterns | Subject::MaterialMixes | Subject::DevelopmentTiers => (364.0, 380.0),
        Subject::OrbSlots | Subject::ZombieHeader | Subject::ZombieTier => (364.0, 320.0),
        Subject::ExInvasion | Subject::Stamps | Subject::SlotUnlocks => (364.0, 280.0),
        Subject::CannonStatus => (364.0, 400.0),
        Subject::ExLottery => (364.0, 260.0),
        _ => (364.0, 300.0),
    }
}

pub(super) fn extent(pane: Pane) -> (f32, f32) {
    match pane {
        Pane::Figures(subject) => figures(subject),
        Pane::Prose(subject) => worded(subject),
        Pane::Artwork(_) => (440.0, 480.0),
        Pane::Audio => (440.0, 260.0),
        Pane::Captions(_) => (460.0, 520.0),
        Pane::Catfruit => (440.0, 520.0),
        Pane::Cuts => (520.0, 540.0),
        Pane::Dungeon => (460.0, 560.0),
        Pane::Evolve => (440.0, 420.0),
        Pane::Filter => (400.0, 460.0),
        Pane::Gift => (420.0, 460.0),
        Pane::Ground => (762.0, 460.0),
        Pane::Group => (420.0, 480.0),
        Pane::Ledger(_) => (460.0, 540.0),
        Pane::Logins => (520.0, 560.0),
        Pane::MapLayout => (440.0, 540.0),
        Pane::Preset => (460.0, 560.0),
        Pane::Records(_) => (420.0, 460.0),
        Pane::Roster(_) => (420.0, 480.0),
        Pane::Sheet(_) => (420.0, 520.0),
        Pane::Treasure => (420.0, 500.0),
        Pane::Unused => (420.0, 180.0),
        _ => FALLBACK,
    }
}
