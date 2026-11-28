const SUPER_ON_FEST: u32 = 6470;
const SUPER: u32 = 6970;
const UBER_ON_FEST: u32 = 9070;
const UBER: u32 = 9470;
const LEGEND_DOUBLED: u32 = 9940;
const LEGEND: u32 = 9970;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Promise {
    Rare,
    FestSuper,
    Super,
    FestUber,
    Uber,
    DoubleLegend,
    Legend,
}

impl Promise {
    pub fn of(value: u32) -> Self {
        match value {
            LEGEND.. => Self::Legend,
            LEGEND_DOUBLED.. => Self::DoubleLegend,
            UBER.. => Self::Uber,
            UBER_ON_FEST.. => Self::FestUber,
            SUPER.. => Self::Super,
            SUPER_ON_FEST.. => Self::FestSuper,
            _ => Self::Rare,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // A roll's best rarity is the highest it would reach on a standard, fest or doubled-legend banner.
    #[test]
    fn a_roll_promises_the_best_rarity_any_banner_gives_it() {
        assert_eq!(Promise::of(6469), Promise::Rare);
        assert_eq!(Promise::of(6470), Promise::FestSuper);
        assert_eq!(Promise::of(6970), Promise::Super);
        assert_eq!(Promise::of(9069), Promise::Super);
        assert_eq!(Promise::of(9070), Promise::FestUber);
        assert_eq!(Promise::of(9470), Promise::Uber);
        assert_eq!(Promise::of(9940), Promise::DoubleLegend);
        assert_eq!(Promise::of(9970), Promise::Legend);
        assert_eq!(Promise::of(9999), Promise::Legend);
    }
}
