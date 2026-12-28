use std::ffi::OsStr;
use std::path::Path;

use regex::{Regex, RegexSet};

use crate::common::files::io;
use crate::domains::settings::{ExceptionList, ExceptionRule, RuleHandling};

pub fn compile() -> (RegexSet, Vec<ExceptionRule>) {
    build(ExceptionList::load_or_default())
}

pub fn game_name(stored: &str) -> Option<String> {
    let (set, rules) = compile();

    original(stored, &set, &rules)
}

fn original(stored: &str, set: &RegexSet, rules: &[ExceptionRule]) -> Option<String> {
    let rule = set.matches(stored).into_iter().next().and_then(|index| rules.get(index))?;
    let single = rule.handling == RuleHandling::Only && rule.languages.values().filter(|active| **active).count() == 1;

    if single {
        return None;
    }

    let path = Path::new(stored);
    let (base, code) = path.file_stem().and_then(OsStr::to_str)?.rsplit_once('_')?;

    if !rule.languages.get(code).copied().unwrap_or(false) {
        return None;
    }

    Some(path.extension().and_then(OsStr::to_str).map_or_else(|| base.to_owned(), |extension| format!("{base}.{extension}")))
}

fn build(exceptions: ExceptionList) -> (RegexSet, Vec<ExceptionRule>) {

    let mut patterns_for_set = Vec::new();
    let mut active_rules = Vec::new();

    let lang_codes: Vec<&str> = io::APP_LANGUAGES.iter().map(|&(code, _)| code).collect();
    let lang_string = format!(r"(?:_(?:{}))?", lang_codes.join("|"));

    for rule in exceptions.rules {
        if rule.pattern.is_empty() && rule.extension.is_empty() {
            continue;
        }

        let extension_string = if rule.extension.is_empty() {
            String::new()
        } else {
            format!(r"\.(?:{})", rule.extension)
        };

        let pattern = format!(r"^(?:{}){}{}$", rule.pattern, lang_string, extension_string);

        if Regex::new(&pattern).is_ok() {
            patterns_for_set.push(pattern);
            active_rules.push(rule);
        }
    }

    let regex_set = RegexSet::new(&patterns_for_set).unwrap_or_else(|_| RegexSet::empty());
    (regex_set, active_rules)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Only a suffix the importer itself added comes off again.
    #[test]
    fn an_imported_language_copy_goes_back_to_the_games_name() {
        let (set, rules) = build(ExceptionList::default());
        let name = |stored: &str| original(stored, &set, &rules);

        assert_eq!(name("localizable_en.tsv").as_deref(), Some("localizable.tsv"));
        assert_eq!(name("img015_fr.png").as_deref(), Some("img015.png"));
        assert_eq!(name("localizable.tsv"), None);
        assert_eq!(name("Unit_Explanation1_en.csv"), None);
        assert_eq!(name("GatyaData_Option_SetE_es.tsv"), None);
    }
}
