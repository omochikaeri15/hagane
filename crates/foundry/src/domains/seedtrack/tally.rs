use serde::{Deserialize, Serialize};

use super::plan::{Bill, Budget, Priority, Pull, Venue, ELEVEN, FIFTEEN, HALF_ELEVEN, HALF_SINGLE, SINGLE};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Resource {
    CatFood,
    RareTicket,
    Platinum,
    Legend,
    Guaranteed,
}

impl Resource {
    pub const CHOICES: [Self; 4] = [Self::CatFood, Self::RareTicket, Self::Platinum, Self::Legend];
}

#[derive(Clone, Copy, Debug)]
pub struct Charge<'a> {
    pub venue: Venue,
    pub guaranteed: bool,
    pub pull: Pull,
    pub rolls: &'a [(usize, u32)],
    pub paid: Option<Resource>,
    pub switch: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tally {
    pub paid: Vec<Resource>,
    pub bill: Bill,
    pub got: Vec<u32>,
    pub complete: bool,
}

pub fn accepts(venue: Venue, pull: Pull, resource: Resource) -> bool {
    match (pull, venue, resource) {
        (Pull::Single, Venue::Rare { .. }, Resource::CatFood) | (Pull::Platinum, _, Resource::Platinum) | (Pull::Legend, _, Resource::Legend) => true,
        (Pull::Single, Venue::Rare { tickets }, Resource::RareTicket) => tickets,
        _ => false,
    }
}

fn fixed(charge: &Charge<'_>) -> Option<Resource> {
    match (charge.pull, charge.venue) {
        (Pull::Platinum, _) => Some(Resource::Platinum),
        (Pull::Legend, _) => Some(Resource::Legend),
        (Pull::Eleven | Pull::Fifteen, _) => Some(if charge.guaranteed { Resource::Guaranteed } else { Resource::CatFood }),
        (Pull::Single, Venue::Rare { tickets: true }) => charge.paid.filter(|paid| accepts(charge.venue, charge.pull, *paid)),
        (Pull::Single, _) => Some(Resource::CatFood),
    }
}

fn count(charges: &[Charge<'_>], paid: &[Option<Resource>], kept: impl Fn(Pull, Option<Resource>) -> bool) -> u32 {
    let held = charges.iter().zip(paid).filter(|(charge, paid)| kept(charge.pull, **paid)).count();

    u32::try_from(held).unwrap_or(u32::MAX)
}

fn food(charges: &[Charge<'_>], paid: &[Option<Resource>], budget: &Budget) -> (u32, u32, u32) {
    let elevens = count(charges, paid, |pull, _| pull == Pull::Eleven);
    let fifteens = count(charges, paid, |pull, _| pull == Pull::Fifteen);
    let singles = count(charges, paid, |pull, paid| pull == Pull::Single && paid == Some(Resource::CatFood));
    let half_elevens = elevens.min(budget.half_elevens);
    let half_singles = singles.min(budget.half_singles);

    let spent = elevens
        .saturating_mul(ELEVEN)
        .saturating_sub(half_elevens.saturating_mul(ELEVEN - HALF_ELEVEN))
        .saturating_add(fifteens.saturating_mul(FIFTEEN))
        .saturating_add(half_singles.saturating_mul(HALF_SINGLE))
        .saturating_add((singles - half_singles).saturating_mul(SINGLE));

    (spent, half_elevens, half_singles)
}

pub fn tally(charges: &[Charge<'_>], targets: &[(u32, u32)], budget: &Budget, priority: Priority) -> Tally {
    let mut paid: Vec<Option<Resource>> = charges.iter().map(fixed).collect();
    let open = count(charges, &paid, |_, paid| paid.is_none());
    let tickets_left = budget.tickets.saturating_sub(count(charges, &paid, |_, paid| paid == Some(Resource::RareTicket)));

    let affordable = budget.cat_food.saturating_sub(food(charges, &paid, budget).0) / SINGLE;

    let (first, firsts, then, room) = match priority {
        Priority::Tickets => (Resource::RareTicket, tickets_left.min(open), Resource::CatFood, affordable),
        Priority::CatFood => (Resource::CatFood, affordable.min(open), Resource::RareTicket, tickets_left),
    };

    let seconds = room.min(open - firsts);

    for (handed, held) in (0u32..).zip(paid.iter_mut().filter(|held| held.is_none())) {
        *held = Some(match handed {
            index if index < firsts => first,
            index if index < firsts + seconds => then,
            _ => first,
        });
    }

    let (cat_food, half_elevens, half_singles) = food(charges, &paid, budget);
    let paid: Vec<Resource> = paid.into_iter().map(|held| held.unwrap_or(Resource::CatFood)).collect();
    let mut got = vec![0u32; targets.len()];
    let mut bill = Bill { cat_food, half_elevens, half_singles, ..Bill::default() };

    for (charge, resource) in charges.iter().zip(&paid) {
        let mut fresh = false;

        for (_, unit) in charge.rolls {
            if let Some(slot) = targets.iter().position(|(wanted, _)| wanted == unit)
                && got[slot] < targets[slot].1
            {
                got[slot] += 1;
                fresh = true;
            }
        }

        bill.rolls = bill.rolls.saturating_add(u32::try_from(charge.rolls.len()).unwrap_or(u32::MAX));

        match resource {
            Resource::RareTicket => bill.tickets += 1,
            Resource::Platinum => {
                bill.platinum += 1;
                bill.platinum_dodges += u32::from(!fresh && charge.switch);
            }
            Resource::Legend => {
                bill.legend += 1;
                bill.legend_dodges += u32::from(!fresh && charge.switch);
            }
            Resource::CatFood | Resource::Guaranteed => (),
        }
    }

    let complete = got.iter().zip(targets).all(|(got, (_, wanted))| got >= wanted);

    Tally { paid, bill, got, complete }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicBool;

    use codex::gacha::{seed_at, Banner, Spot, LEGEND};

    use super::super::plan::{run, switches, Aim, Goal, Market, Reserve};
    use super::*;

    fn charges<'a>(planned: &'a super::super::plan::Planned, markets: &[Market<'_>], goal: &Goal) -> Vec<Charge<'a>> {
        let mut last = goal.last;

        planned
            .steps
            .iter()
            .map(|step| {
                let switch = step.rolls.first().is_some_and(|(spot, _)| switches(markets, seed_at(goal.seed, Spot(*spot)), last, step.at));

                last = step.rolls.last().map(|(_, unit)| *unit).or(last);

                Charge { venue: markets[step.market].venue, guaranteed: markets[step.market].banner.guaranteed.is_some(), pull: step.pull, rolls: &step.rolls, paid: None, switch }
            })
            .collect()
    }

    // Left to its own guesses, the tally bills a searched plan exactly as the search did.
    #[test]
    fn the_default_tally_matches_the_search() {
        let tier = |unit: u32| Some(match unit {
            70.. => LEGEND,
            50.. => 3,
            _ => 1,
        });
        let rare = Banner::new([0, 9_000, 0, 1_000, 0], Some(3), [1, 2, 3, 50, 51], tier);
        let plain = Banner::new([0, 9_500, 0, 500, 0], None, [4, 5, 6, 52], tier);
        let platinum = Banner::new([0, 0, 0, 10_000, 0], None, [50, 51, 52, 53], tier);
        let legend = Banner::new([0, 0, 0, 5_000, 5_000], None, [53, 70], tier);
        let markets = [
            Market { banner: &rare, starts: 0, ends: i64::MAX, venue: Venue::Rare { tickets: true } },
            Market { banner: &plain, starts: 0, ends: i64::MAX, venue: Venue::Rare { tickets: false } },
            Market { banner: &platinum, starts: 0, ends: i64::MAX, venue: Venue::Platinum },
            Market { banner: &legend, starts: 0, ends: i64::MAX, venue: Venue::Legend },
        ];
        let budget = Budget { cat_food: 6_000, tickets: 12, half_elevens: 1, half_singles: 2, platinum: 2, legend: 1, platinum_dodges: 1, legend_dodges: 0 };

        for priority in [Priority::Tickets, Priority::CatFood] {
            for seed in [12_345, 777, 90_210] {
                let goal = Goal { seed, last: None, rows: 300, from: 0, until: i64::MAX, targets: vec![(51, 2), (6, 1), (70, 1), (53, 1)], priority, reserve: Reserve::Legend, aim: Aim::Targets, limit: 0, budget, worth: Vec::new(), owned: Vec::new(), rarity: Vec::new() };
                let planned = run(&goal, &markets, &AtomicBool::new(false));
                let tallied = tally(&charges(&planned, &markets, &goal), &goal.targets, &budget, priority);

                assert_eq!(tallied.bill, Bill { np: 0, novelty: 0, ..planned.bill });
                assert_eq!(tallied.complete, planned.complete);
            }
        }
    }

    // Rolls past the whole budget go on the item the priority names, not always on cat food.
    #[test]
    fn rolls_past_the_budget_follow_the_priority() {
        let rolls = [(0, 1)];
        let single = Charge { venue: Venue::Rare { tickets: true }, guaranteed: false, pull: Pull::Single, rolls: &rolls, paid: None, switch: false };
        let budget = Budget { cat_food: SINGLE, tickets: 1, ..Budget::default() };

        let tickets = tally(&[single; 4], &[], &budget, Priority::Tickets);
        let food = tally(&[single; 4], &[], &budget, Priority::CatFood);

        assert_eq!(tickets.paid, [Resource::RareTicket, Resource::CatFood, Resource::RareTicket, Resource::RareTicket]);
        assert_eq!((tickets.bill.tickets, tickets.bill.cat_food), (3, SINGLE));
        assert_eq!(food.paid, [Resource::CatFood, Resource::RareTicket, Resource::CatFood, Resource::CatFood]);
        assert_eq!((food.bill.tickets, food.bill.cat_food), (1, 3 * SINGLE));
    }

    // A ticket the user switches to cat food frees a ticket for the next roll that wanted one.
    #[test]
    fn a_switched_roll_hands_its_ticket_on() {
        let rolls = [(0, 1)];
        let single = |paid| Charge { venue: Venue::Rare { tickets: true }, guaranteed: false, pull: Pull::Single, rolls: &rolls, paid, switch: false };
        let budget = Budget { cat_food: 1_000, tickets: 1, ..Budget::default() };

        let guessed = tally(&[single(None), single(None)], &[], &budget, Priority::Tickets);
        let switched = tally(&[single(Some(Resource::CatFood)), single(None)], &[], &budget, Priority::Tickets);

        assert_eq!(guessed.paid, [Resource::RareTicket, Resource::CatFood]);
        assert_eq!(switched.paid, [Resource::CatFood, Resource::RareTicket]);
        assert_eq!(switched.bill.tickets, 1);
    }

    // A banner that takes no Rare Tickets keeps cat food whatever the user picked.
    #[test]
    fn a_choice_the_banner_refuses_is_ignored() {
        let rolls = [(0, 1)];
        let charge = Charge { venue: Venue::Rare { tickets: false }, guaranteed: false, pull: Pull::Single, rolls: &rolls, paid: Some(Resource::RareTicket), switch: false };
        let tallied = tally(&[charge], &[], &Budget { tickets: 5, ..Budget::default() }, Priority::Tickets);

        assert_eq!(tallied.paid, [Resource::CatFood]);
        assert_eq!(tallied.bill.cat_food, SINGLE);
    }

    // A ticket is only a dodge when it takes a track switch away, and never when it lands a target.
    #[test]
    fn a_ticket_that_avoids_no_switch_is_not_a_dodge() {
        let rolls = [(0, 50)];
        let ticket = |switch| Charge { venue: Venue::Platinum, guaranteed: false, pull: Pull::Platinum, rolls: &rolls, paid: None, switch };
        let budget = Budget { platinum: 2, platinum_dodges: 1, ..Budget::default() };

        let plain = tally(&[ticket(false)], &[], &budget, Priority::Tickets);
        let dodging = tally(&[ticket(true)], &[], &budget, Priority::Tickets);
        let wanted = tally(&[ticket(true)], &[(50, 1)], &budget, Priority::Tickets);

        assert_eq!((plain.bill.platinum, plain.bill.platinum_dodges), (1, 0));
        assert_eq!((dodging.bill.platinum, dodging.bill.platinum_dodges), (1, 1));
        assert_eq!((wanted.bill.platinum, wanted.bill.platinum_dodges), (1, 0));
    }
}
