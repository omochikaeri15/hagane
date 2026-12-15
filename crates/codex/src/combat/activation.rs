use super::abilities::{covers, get_ability, Identity, INTENSIFIED};
use super::entity::{Entity, Faction};
use super::versus::TARGETED;

const HITS: usize = 3;
const STATES: usize = 2;
const MINI_WAVE: i32 = 1;
const ALWAYS_BELOW: i32 = 100;

impl Entity {
    pub fn activated(&self, identity: Identity, length: Option<i32>) -> bool {
        side(identity).is_none_or(|held| held == self.faction) && self.engaged(identity, length)
    }

    fn engaged(&self, identity: Identity, length: Option<i32>) -> bool {
        match identity {
            Identity::SingleAttack => self.area_attack == 0,
            Identity::AreaAttack => self.area_attack != 0,
            Identity::TraitRed => self.trait_red != 0,
            Identity::TraitFloating => self.trait_floating != 0,
            Identity::TraitDark => self.trait_dark != 0,
            Identity::TraitMetal => self.trait_metal != 0,
            Identity::TraitTraitless => self.trait_traitless != 0,
            Identity::TraitAngel => self.trait_angel != 0,
            Identity::TraitAlien => self.trait_alien != 0,
            Identity::TraitZombie => self.trait_zombie != 0,
            Identity::TraitWitch => self.trait_witch != 0,
            Identity::TraitEva => self.trait_eva != 0,
            Identity::TraitRelic => self.trait_relic != 0,
            Identity::TraitAku => self.trait_aku != 0,
            Identity::TraitDojo => self.trait_dojo != 0,
            Identity::TraitBehemoth => self.trait_behemoth != 0,
            Identity::TraitColossus => self.trait_colossus != 0,
            Identity::TraitSage => self.trait_sage != 0,
            Identity::TraitKaijin => self.trait_kaijin != 0,
            Identity::AttackOnly => self.attack_only != 0,
            Identity::StrongAgainst => self.strong_against != 0 && aims(self),
            Identity::MassiveDamage => self.massive_damage != 0 && aims(self) && harms(self, length),
            Identity::InsaneDamage => self.insane_damage != 0 && aims(self) && harms(self, length),
            Identity::Resist => self.resist != 0 && aims(self),
            Identity::InsanelyTough => self.insanely_tough != 0 && aims(self),
            Identity::IsMetal => self.is_metal != 0,
            Identity::DoubleBounty => self.double_bounty != 0 && harms(self, length),
            Identity::ZombieKiller => self.zombie_killer != 0 && harms(self, length),
            Identity::Soulstrike => self.soulstrike != 0 && harms(self, length),
            Identity::ColossusSlayer => self.colossus_slayer != 0,
            Identity::SageSlayer => self.sage_slayer != 0,
            Identity::BehemothSlayer => self.behemoth_slayer != 0,
            Identity::BehemothDodge => self.behemoth_slayer == 0 && self.behemoth_dodge_chance > 0,
            Identity::WitchKiller => self.witch_killer != 0,
            Identity::EvaKiller => self.eva_killer != 0,
            Identity::MetalKiller => self.metal_killer_percent > 0 && swings(self, length),
            Identity::BarrierBreaker => self.barrier_breaker_chance > 0 && procs(self, length),
            Identity::ShieldPiercer => self.shield_pierce_chance > 0 && procs(self, length),
            Identity::BaseDestroyer => self.base_destroyer != 0 && swings(self, length),
            Identity::WaveBlock => self.wave_block != 0,
            Identity::CounterSurge => self.counter_surge != 0,
            Identity::WaveAttack => self.mini_wave_flag != MINI_WAVE && waves(self, length),
            Identity::MiniWave => self.mini_wave_flag == MINI_WAVE && waves(self, length),
            Identity::SurgeAttack => self.mini_surge_flag == 0 && surges(self, length),
            Identity::MiniSurge => self.mini_surge_flag != 0 && surges(self, length),
            Identity::Explosion => blasts(self, length),
            Identity::SavageBlow => self.savage_blow_chance > 0 && procs(self, length),
            Identity::CriticalHit => self.critical_chance > 0 && procs(self, length),
            Identity::Strengthen => self.strengthen_threshold > 0 && harms(self, length),
            Identity::Intensity => self.intensity_threshold > 0 && INTENSIFIED.iter().any(|(effect, _, _)| covers(self, *effect) && self.engaged(*effect, length)),
            Identity::Survive => self.survive > 0,
            Identity::Dodge => self.dodge_chance > 0 && aims(self),
            Identity::RechargeCut => self.recharge_cut > 0,
            Identity::Weaken => inflicts(self, identity, self.weaken_chance, Some(self.weaken_duration), length),
            Identity::Freeze => inflicts(self, identity, self.freeze_chance, Some(self.freeze_duration), length),
            Identity::Slow => inflicts(self, identity, self.slow_chance, Some(self.slow_duration), length),
            Identity::Knockback => inflicts(self, identity, self.knockback_chance, None, length),
            Identity::Curse => inflicts(self, identity, self.curse_chance, Some(self.curse_duration), length),
            Identity::Warp => inflicts(self, identity, self.warp_chance, Some(self.warp_duration), length),
            Identity::Drain => self.drain_percent > 0 && inflicts(self, identity, self.drain_chance, None, length),
            Identity::Toxic => self.toxic_chance > 0 && procs(self, length),
            Identity::Barrier => self.barrier_hitpoints > 0,
            Identity::AkuShield => self.shield_hitpoints > 0,
            Identity::Burrow => self.trait_zombie != 0 && self.burrow_amount != 0,
            Identity::Revive => self.trait_zombie != 0 && self.revive_count != 0,
            Identity::DeathSurge => erupts(self),
            Identity::ImmuneWave => self.wave_immune != 0,
            Identity::ImmuneSurge => self.surge_immune != 0,
            Identity::ImmuneExplosion => self.explosion_immune != 0,
            Identity::ImmuneWeaken => self.weaken_immune != 0,
            Identity::ImmuneFreeze => self.freeze_immune != 0,
            Identity::ImmuneSlow => self.slow_immune != 0,
            Identity::ImmuneKnockback => self.knockback_immune != 0,
            Identity::ImmuneCurse => self.curse_immune != 0,
            Identity::ImmuneToxic => self.toxic_immune != 0,
            Identity::ImmuneDrain => self.drain_immune != 0,
            Identity::ImmuneWarp => self.warp_immune != 0,
            Identity::ImmuneBossWave => self.boss_wave_immune != 0,
            Identity::TimeBeforeDeath => self.time_before_death > 0,
            Identity::MultiHit
            | Identity::LongDistance
            | Identity::OmniStrike
            | Identity::TraitStarredAlien
            | Identity::TraitCatGod
            | Identity::Conjure
            | Identity::Kamikaze
            | Identity::Stop
            | Identity::CatCombo
            | Identity::ExtraSpawn
            | Identity::KillAttackUp
            | Identity::StrongUp
            | Identity::MassiveUp
            | Identity::ResistUp
            | Identity::KnockbackUp
            | Identity::SlowUp
            | Identity::FreezeUp
            | Identity::WeakenUp
            | Identity::Unknown
            | Identity::ResistWeaken
            | Identity::ResistFreeze
            | Identity::ResistSlow
            | Identity::ResistKnockback
            | Identity::ResistWave
            | Identity::ResistWarp
            | Identity::ResistCurse
            | Identity::ResistToxic
            | Identity::ResistSurge
            | Identity::CostDown
            | Identity::RecoverSpeedUp
            | Identity::MoveSpeedUp
            | Identity::AttackBuff
            | Identity::HealthBuff
            | Identity::AttackBuffPlus
            | Identity::HealthBuffPlus
            | Identity::TbaDown
            | Identity::ImproveKnockbacks => get_ability(identity).is_some_and(|ability| !(ability.attributes)(self).is_empty()),
        }
    }
}

fn side(identity: Identity) -> Option<Faction> {
    match identity {
        Identity::AttackOnly
        | Identity::StrongAgainst
        | Identity::MassiveDamage
        | Identity::InsaneDamage
        | Identity::Resist
        | Identity::InsanelyTough
        | Identity::IsMetal
        | Identity::DoubleBounty
        | Identity::ZombieKiller
        | Identity::Soulstrike
        | Identity::ColossusSlayer
        | Identity::SageSlayer
        | Identity::BehemothSlayer
        | Identity::BehemothDodge
        | Identity::WitchKiller
        | Identity::EvaKiller
        | Identity::MetalKiller
        | Identity::BarrierBreaker
        | Identity::ShieldPiercer
        | Identity::Conjure
        | Identity::RechargeCut
        | Identity::ImmuneToxic
        | Identity::ImmuneDrain
        | Identity::ImmuneBossWave => Some(Faction::Cat),
        Identity::TraitDojo
        | Identity::TraitStarredAlien
        | Identity::TraitCatGod
        | Identity::TraitBehemoth
        | Identity::TraitColossus
        | Identity::TraitSage
        | Identity::TraitKaijin
        | Identity::Toxic
        | Identity::Drain
        | Identity::DeathSurge
        | Identity::Barrier
        | Identity::AkuShield
        | Identity::Burrow
        | Identity::Revive => Some(Faction::Enemy),
        _ => None,
    }
}

fn landing(unit: &Entity, length: Option<i32>) -> [bool; HITS] {
    let fires = unit.fires(length);

    std::array::from_fn(|hit| unit.attack_count_total != 0 && fires[hit])
}

fn swings(unit: &Entity, length: Option<i32>) -> bool {
    landing(unit, length).contains(&true)
}

fn rolls(unit: &Entity, length: Option<i32>) -> bool {
    let able = [unit.attack_1_abilities, unit.attack_2_abilities, unit.attack_3_abilities];

    landing(unit, length).into_iter().zip(able).any(|(lands, able)| lands && able != 0)
}

fn erupts(unit: &Entity) -> bool {
    unit.faction == Faction::Enemy && unit.death_surge_chance > 0 && unit.death_surge_level > 0
}

fn echoes(unit: &Entity) -> bool {
    erupts(unit) || unit.counter_surge != 0
}

fn harms(unit: &Entity, length: Option<i32>) -> bool {
    swings(unit, length) || echoes(unit)
}

fn procs(unit: &Entity, length: Option<i32>) -> bool {
    rolls(unit, length) || (unit.attack_1_abilities != 0 && echoes(unit))
}

fn waves(unit: &Entity, length: Option<i32>) -> bool {
    unit.wave_chance > 0 && rolls(unit, length)
}

fn surges(unit: &Entity, length: Option<i32>) -> bool {
    unit.surge_chance > 0 && unit.surge_level > 0 && rolls(unit, length)
}

fn blasts(unit: &Entity, length: Option<i32>) -> bool {
    unit.explosion_chance > 0 && rolls(unit, length)
}

fn aims(unit: &Entity) -> bool {
    unit.faction == Faction::Enemy || TARGETED.iter().any(|label| unit.aims_at(*label))
}

fn states(unit: &Entity, effect: Identity, value: i32, added: i32) -> [Option<i32>; STATES] {
    let raised = value != 0 && unit.intensity_threshold > 0 && covers(unit, effect);
    let plain = !(raised && unit.intensity_threshold >= ALWAYS_BELOW);

    [plain.then_some(value), raised.then(|| value.wrapping_add(added))]
}

fn inflicts(unit: &Entity, effect: Identity, chance: i32, duration: Option<i32>, length: Option<i32>) -> bool {
    let odds = states(unit, effect, chance, unit.intensity_chance);
    let spans = duration.map(|frames| states(unit, effect, frames, unit.intensity_duration));
    let lasts = |state: usize| spans.is_none_or(|spans| spans[state].is_some_and(|frames| frames > 0));
    let holds = |rolled: usize, landed: usize| odds[rolled].is_some_and(|chance| chance > 0) && lasts(landed);
    let direct = rolls(unit, length);
    let late = (direct && (unit.wave_chance > 0 || surges(unit, length) || unit.explosion_chance > 0)) || (unit.attack_1_abilities != 0 && echoes(unit));

    aims(unit) && (0..STATES).any(|rolled| (0..STATES).any(|landed| holds(rolled, landed) && (late || (direct && rolled == landed))))
}

#[cfg(test)]
mod tests {
    use super::super::REGISTRY;
    use super::*;

    fn freezer() -> Entity {
        Entity { freeze_chance: 30, freeze_duration: 60, trait_red: 1, time_until_attack_1: 10, attack_1_abilities: 1, attack_count_total: -1, ..Entity::default() }
    }

    fn freezes(unit: &Entity) -> bool {
        unit.activated(Identity::Freeze, Some(30))
    }

    // The game only freezes while the timer is above zero, so a chance alone is not a freeze.
    #[test]
    fn a_status_needs_a_chance_and_a_duration() {
        assert!(freezes(&freezer()));
        assert!(!freezes(&Entity { freeze_duration: 0, ..freezer() }));
        assert!(!freezes(&Entity { freeze_chance: 0, ..freezer() }));
        assert!(!freezes(&Entity { freeze_chance: -5, ..freezer() }), "the roll is never under a negative chance");
    }

    // The twelve chances are rolled only for a hit that carries abilities, and a cat's status only lands on a trait it targets.
    #[test]
    fn a_status_needs_a_hit_that_carries_it_and_something_to_land_on() {
        assert!(!freezes(&Entity { attack_1_abilities: 0, ..freezer() }));
        assert!(!freezes(&Entity { trait_red: 0, ..freezer() }), "a cat with no target trait freezes nothing");
        assert!(freezes(&Entity { trait_red: 0, faction: Faction::Enemy, ..freezer() }), "every enemy targets every cat");
        assert!(!freezes(&Entity { attack_count_total: 0, ..freezer() }), "it never attacks");
        assert!(!freezes(&Entity { time_until_attack_1: 30, ..freezer() }), "the hit sits past the end of the attack");
        assert!(freezes(&Entity { attack_1_abilities: 0, time_until_attack_2: 20, attack_2_abilities: 1, ..freezer() }), "the second hit carries it");
    }

    // Intensity adds to a chance or a duration only when it is not zero, so it cannot turn 0f into a freeze.
    #[test]
    fn intensity_never_wakes_a_zero() {
        let raised = Entity { intensity_threshold: 50, intensity_effect: -1, intensity_chance: 25, intensity_duration: 30, ..freezer() };

        assert!(!freezes(&Entity { freeze_duration: 0, ..raised.clone() }));
        assert!(!freezes(&Entity { freeze_chance: 0, ..raised.clone() }));
        assert!(freezes(&Entity { freeze_chance: -5, ..raised.clone() }), "a negative chance is not zero, and 20% rolls");
        assert!(!freezes(&Entity { freeze_chance: -5, intensity_effect: 3, ..raised.clone() }), "this one only reaches Slow");
        assert!(!freezes(&Entity { intensity_threshold: 100, intensity_chance: -30, ..raised.clone() }), "always below the threshold, always at 0%");
        assert!(freezes(&Entity { intensity_threshold: 99, intensity_chance: -30, ..raised.clone() }), "full health still rolls 30%");
        assert!(raised.activated(Identity::Intensity, Some(30)));
        assert!(!Entity { freeze_duration: 0, ..raised.clone() }.activated(Identity::Intensity, Some(30)), "nothing it reaches can land");
    }

    // A chance rolled at full health can ride a wave and land once the unit is below its threshold.
    #[test]
    fn a_carried_roll_can_land_in_the_other_state() {
        let split = Entity { freeze_chance: 30, freeze_duration: -10, intensity_threshold: 50, intensity_effect: 2, intensity_chance: -30, intensity_duration: 40, ..freezer() };

        assert!(!freezes(&split), "30% for no frames at full health, 0% for 30f below it");
        assert!(freezes(&Entity { wave_chance: 100, ..split.clone() }));
        assert!(freezes(&Entity { surge_chance: 100, surge_level: 1, ..split.clone() }));
        assert!(!freezes(&Entity { surge_chance: 100, surge_level: 0, ..split }), "a level 0 surge never ticks");
    }

    // A wave sends its first sprite before its level is read, and a surge lives for its level times 20 frames.
    #[test]
    fn a_wave_runs_at_any_level_and_a_surge_does_not() {
        let waver = Entity { wave_chance: 100, wave_level: 0, ..freezer() };
        let surger = Entity { surge_chance: 100, surge_level: 0, ..freezer() };

        assert!(waver.activated(Identity::WaveAttack, None));
        assert!(Entity { mini_wave_flag: 2, ..waver.clone() }.activated(Identity::WaveAttack, None), "only a flag of 1 makes it a mini-wave");
        assert!(Entity { mini_wave_flag: 1, ..waver.clone() }.activated(Identity::MiniWave, None));
        assert!(!Entity { attack_1_abilities: 0, ..waver }.activated(Identity::WaveAttack, None));
        assert!(!surger.activated(Identity::SurgeAttack, None));
        assert!(Entity { surge_level: 1, ..surger.clone() }.activated(Identity::SurgeAttack, None));
        assert!(Entity { surge_level: 1, mini_surge_flag: -1, ..surger }.activated(Identity::MiniSurge, None));
    }

    // A death surge rolls the chances of the first hit when the enemy dies, whether or not it ever attacked.
    #[test]
    fn a_death_surge_carries_the_first_hits_abilities() {
        let dying = Entity { faction: Faction::Enemy, death_surge_chance: 100, death_surge_level: 1, attack_count_total: 0, ..freezer() };

        assert!(freezes(&dying));
        assert!(dying.activated(Identity::DeathSurge, None));
        assert!(!freezes(&Entity { attack_1_abilities: 0, ..dying.clone() }));
        assert!(!Entity { death_surge_level: 0, ..dying.clone() }.activated(Identity::DeathSurge, None));
        assert!(!Entity { faction: Faction::Cat, ..dying }.activated(Identity::DeathSurge, None), "the column is the enemy's");
    }

    #[test]
    fn the_rest_follow_the_checks_the_game_makes() {
        let cat = freezer();
        let enemy = Entity { faction: Faction::Enemy, ..freezer() };
        let on = |unit: &Entity, identity: Identity| unit.activated(identity, Some(30));

        assert!(on(&Entity { strong_against: -1, ..cat.clone() }, Identity::StrongAgainst), "any value but 0 is a yes");
        assert!(!on(&Entity { strong_against: 1, trait_red: 0, ..cat.clone() }, Identity::StrongAgainst));
        assert!(!on(&Entity { massive_damage: 1, attack_count_total: 0, ..cat.clone() }, Identity::MassiveDamage));
        assert!(on(&Entity { dodge_chance: 10, ..cat.clone() }, Identity::Dodge), "the hit that sets the timer is dodged, whatever the duration");
        assert!(!on(&Entity { dodge_chance: 10, trait_red: 0, ..cat.clone() }, Identity::Dodge));
        assert!(on(&Entity { behemoth_dodge_chance: 5, ..cat.clone() }, Identity::BehemothDodge), "the dodge is rolled without the slayer flag");
        assert!(!on(&Entity { behemoth_dodge_chance: 5, ..cat.clone() }, Identity::BehemothSlayer), "and a dodge alone is no slayer");
        assert!(!on(&Entity { behemoth_dodge_chance: 5, behemoth_slayer: 1, ..cat.clone() }, Identity::BehemothDodge), "a slayer shows its dodge on its own row, as the game does");
        assert!(on(&Entity { metal_killer_percent: 12, attack_1_abilities: 0, ..cat.clone() }, Identity::MetalKiller), "it is read for every hit");
        assert!(!on(&Entity { critical_chance: 50, attack_1_abilities: 0, ..cat.clone() }, Identity::CriticalHit));
        assert!(!on(&Entity { time_before_death: 0, ..cat.clone() }, Identity::TimeBeforeDeath), "the countdown only runs from above zero");
        assert!(on(&Entity { soulstrike: 1, ..cat.clone() }, Identity::Soulstrike));
        assert!(!on(&Entity { toxic_chance: 100, ..cat }, Identity::Toxic), "cats have no such column");
        assert!(on(&Entity { toxic_chance: 100, ..enemy.clone() }, Identity::Toxic));
        assert!(!on(&Entity { drain_chance: 100, ..enemy.clone() }, Identity::Drain), "a drain of 0% takes nothing");
        assert!(on(&Entity { drain_chance: 100, drain_percent: 20, ..enemy.clone() }, Identity::Drain));
        assert!(!on(&Entity { burrow_amount: 2, ..enemy.clone() }, Identity::Burrow), "only a zombie burrows");
        assert!(on(&Entity { burrow_amount: -1, trait_zombie: 1, ..enemy.clone() }, Identity::Burrow));
        assert!(!on(&Entity { revive_count: 1, ..enemy.clone() }, Identity::Revive));
        assert!(!on(&Entity { barrier_hitpoints: -1, ..enemy }, Identity::Barrier));
    }

    // Whatever the game would act on must have something to show, or a front end lists nothing for it.
    #[test]
    fn an_activated_ability_always_has_attributes() {
        let loud = Entity {
            strong_against: -1,
            resist: -1,
            freeze_chance: -5,
            freeze_duration: 60,
            knockback_chance: -5,
            intensity_threshold: 50,
            intensity_effect: -1,
            intensity_chance: 25,
            intensity_duration: 30,
            wave_chance: 100,
            mini_wave_flag: 2,
            surge_chance: 100,
            surge_level: 1,
            mini_surge_flag: -1,
            behemoth_dodge_chance: 5,
            soulstrike: 1,
            area_attack: 2,
            time_before_death: 5,
            ..freezer()
        };

        for ability in REGISTRY {
            if loud.activated(ability.identity, Some(30)) {
                assert!(!(ability.attributes)(&loud).is_empty(), "{:?} is activated with nothing to show", ability.identity);
            }
        }
    }
}
