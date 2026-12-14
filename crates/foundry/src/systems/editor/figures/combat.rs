pub mod enemies;
pub mod cats;

use super::resolved::{Choice, Rule};

const INTENSIFIED: Rule = Rule::Choice(
    &const {
        [
            Choice::new(-1, "Every Effect"),
            Choice::new(0, "Weaken"),
            Choice::new(2, "Freeze"),
            Choice::new(3, "Slow"),
            Choice::new(12, "Knockback"),
            Choice::new(31, "Warp"),
            Choice::new(60, "Curse"),
            Choice::new(83, "Drain"),
        ]
    },
);

fn shared_rule(field: &str) -> Option<Rule> {
    match field {
        "intensity_threshold" => Some(Rule::Percent),
        "intensity_effect" => Some(INTENSIFIED),
        "intensity_chance" | "intensity_duration" => Some(Rule::Plain),
        _ => None,
    }
}

fn shared_note(field: &str) -> Option<&'static str> {
    match field {
        "intensity_threshold" => Some("At or below this percentage of its HP the unit's effects get stronger\n0 turns it off"),
        "intensity_effect" => Some("The effect that gets stronger"),
        "intensity_chance" => Some(
            "Added to the effect's chance while HP is at or below the threshold\nAn effect the unit does not have stays off",
        ),
        "intensity_duration" => Some(
            "Frames added to the effect's duration while HP is at or below the threshold\nKnockback and Drain have no duration to add to",
        ),
        "attack_cooldown" => Some(
            "The wait before the next attack, counted from the last hit\nIf the last hit never lands, the unit attacks again as soon as its attack animation ends",
        ),
        "time_until_attack_1" => Some(
            "The attack frame the first hit lands on\n0 means the unit never lands a hit\nFrame 0 and frames at or past the attack animation's length never land",
        ),
        "time_until_attack_2" => Some(
            "The attack frame the second hit lands on, 0 for one hit\nWhile this is 0 the third hit is ignored too\nA hit on the same frame as an earlier one never lands",
        ),
        "time_until_attack_3" => Some(
            "The attack frame the third hit lands on, 0 for two hits\nA hit on the same frame as an earlier one never lands",
        ),
        "spawn_animation_flag" => Some("Plays this unit's own entry animation when it spawns\nWithout it the entry file is never used"),
        "spawn_animation_type" => Some(
            "The shared entry effect it spawns with, -1 for none\nThe spawn lasts as long as this or its own entry, whichever is longer",
        ),
        "use_gudetama_soul" => Some("Plays this unit's own soul animation on its model when it dies\nWithout it the soul file is never used"),
        "soul_animation_type" => Some(
            "The shared soul effect it dies with, -1 for none, 0 for the usual one\nThe death lasts as long as this or its own soul, whichever is longer",
        ),
        _ => None,
    }
}
