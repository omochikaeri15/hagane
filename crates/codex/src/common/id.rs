use std::fmt::Display;

const WIDTH: usize = 3;

pub fn padded_id(number: impl Display) -> String {
    format!("{number:0width$}", width = WIDTH)
}

pub fn parse_id(digits: &str) -> Option<u32> {
    let number = digits.parse::<u32>().ok().filter(|_| digits.bytes().all(|byte| byte.is_ascii_digit()))?;

    (padded_id(number) == digits).then_some(number)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_read_back_only_as_the_game_spells_them() {
        assert_eq!(padded_id(7), "007");
        assert_eq!(padded_id(1000), "1000");
        assert_eq!(parse_id("007"), Some(7));
        assert_eq!(parse_id("1000"), Some(1000));

        // the game never writes these, so no file it loads is named this way
        for stray in ["7", "07", "0007", "01000", "", "+07", "0x7"] {
            assert_eq!(parse_id(stray), None, "{stray}");
        }
    }
}
