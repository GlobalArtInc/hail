use super::Locale;

const MAX_RANGES: usize = 32;
const MAX_WEIGHT: u16 = 1000;

struct Range<'a> {
    primary: &'a str,
    weight: u16,
}

fn weight(text: &str) -> Option<u16> {
    let (whole, fraction) = match text.split_once('.') {
        Some((whole, fraction)) => (whole, fraction),
        None => (text, ""),
    };
    if fraction.len() > 3 || !fraction.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let mut thousandths = 0_u16;
    for index in 0..3 {
        let digit = fraction
            .as_bytes()
            .get(index)
            .map_or(0, |digit| u16::from(digit - b'0'));
        thousandths = thousandths * 10 + digit;
    }
    match whole {
        "0" => Some(thousandths),
        "1" if thousandths == 0 => Some(MAX_WEIGHT),
        _ => None,
    }
}

fn is_range(text: &str) -> bool {
    if text == "*" {
        return true;
    }
    !text.is_empty()
        && text.split('-').enumerate().all(|(index, part)| {
            (1..=8).contains(&part.len())
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphabetic() || (index > 0 && b.is_ascii_digit()))
        })
}

fn parse_range(entry: &str) -> Option<Range<'_>> {
    let mut parts = entry.split(';');
    let language = parts.next()?.trim();
    if !is_range(language) {
        return None;
    }
    let weight = match parts.next() {
        None => MAX_WEIGHT,
        Some(parameter) => {
            if parts.next().is_some() {
                return None;
            }
            let parameter = parameter.trim();
            let value = parameter
                .strip_prefix("q=")
                .or_else(|| parameter.strip_prefix("Q="))?;
            weight(value)?
        }
    };
    Some(Range {
        primary: language.split('-').next().unwrap_or(language),
        weight,
    })
}

#[derive(Clone, Copy)]
struct Preference {
    weight: u16,
    named: bool,
    position: usize,
}

impl Preference {
    fn beats(self, other: Preference) -> bool {
        (self.weight, self.named, other.position) > (other.weight, other.named, self.position)
    }
}

fn keep_better(slot: &mut Option<Preference>, candidate: Preference) {
    if slot.is_none_or(|current| candidate.beats(current)) {
        *slot = Some(candidate);
    }
}

pub fn negotiate(header: &str) -> Locale {
    let mut explicit: [Option<Preference>; Locale::ALL.len()] = [None; Locale::ALL.len()];
    let mut wildcard: Option<Preference> = None;
    let ranges = header
        .split(',')
        .filter_map(|entry| parse_range(entry.trim()))
        .take(MAX_RANGES);
    for (position, range) in ranges.enumerate() {
        let named = range.primary != "*";
        let preference = Preference {
            weight: range.weight,
            named,
            position,
        };
        if !named {
            keep_better(&mut wildcard, preference);
            continue;
        }
        for (slot, locale) in explicit.iter_mut().zip(Locale::ALL) {
            if range.primary.eq_ignore_ascii_case(locale.tag()) {
                keep_better(slot, preference);
            }
        }
    }
    let mut chosen: Option<(Locale, Preference)> = None;
    for (locale, own) in Locale::ALL.into_iter().zip(explicit) {
        let Some(preference) = own.or(wildcard).filter(|found| found.weight > 0) else {
            continue;
        };
        if chosen.is_none_or(|(_, current)| preference.beats(current)) {
            chosen = Some((locale, preference));
        }
    }
    chosen.map_or_else(Locale::default, |(locale, _)| locale)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_highest_weight_wins_not_the_first_listed() {
        assert_eq!(negotiate("en;q=0.2, ru;q=0.9"), Locale::Ru);
        assert_eq!(negotiate("ru;q=0.2, en;q=0.9"), Locale::En);
        assert_eq!(negotiate("ru, en;q=0.9"), Locale::Ru);
        assert_eq!(negotiate("en;q=0.800, ru;q=0.801"), Locale::Ru);
    }

    #[test]
    fn regions_scripts_and_case_select_the_base_language() {
        assert_eq!(negotiate("ru-RU"), Locale::Ru);
        assert_eq!(negotiate("RU-ru, en;q=0.5"), Locale::Ru);
        assert_eq!(negotiate("en-GB,ru;q=0.4"), Locale::En);
        assert_eq!(negotiate("fr-CA, ru-Latn-RU;q=0.3"), Locale::Ru);
    }

    #[test]
    fn unsupported_empty_or_refused_lists_fall_back_to_english() {
        assert_eq!(negotiate("fr, de;q=0.5"), Locale::En);
        assert_eq!(negotiate(""), Locale::En);
        assert_eq!(negotiate("*"), Locale::En);
        assert_eq!(negotiate("ru;q=0"), Locale::En);
        assert_eq!(negotiate("ru;q=0, en;q=0"), Locale::En);
    }

    #[test]
    fn an_explicit_refusal_beats_the_wildcard() {
        assert_eq!(negotiate("en;q=0, *;q=0.5"), Locale::Ru);
        assert_eq!(negotiate("*;q=0.5, ru;q=0"), Locale::En);
        assert_eq!(negotiate("fr, *;q=0.1, ru;q=0.2"), Locale::Ru);
    }

    #[test]
    fn malformed_entries_are_skipped_not_guessed() {
        assert_eq!(negotiate("ru;q=1.5, en;q=0.1"), Locale::En);
        assert_eq!(negotiate("ru;q=abc, en;q=0.1"), Locale::En);
        assert_eq!(negotiate("ru;q=0.1234"), Locale::En);
        assert_eq!(negotiate("ru;level=1"), Locale::En);
        assert_eq!(negotiate("ru;q=0.5;x=1, en;q=0.1"), Locale::En);
        assert_eq!(negotiate("r_u, ru;q=0.1, e n"), Locale::Ru);
        assert_eq!(negotiate("ruuuuuuuuu"), Locale::En);
        assert_eq!(negotiate("ru;q=.5, en;q=0.1"), Locale::En);
    }

    #[test]
    fn the_first_of_equal_weights_wins_and_english_breaks_ties() {
        assert_eq!(negotiate("ru, en"), Locale::Ru);
        assert_eq!(negotiate("en, ru"), Locale::En);
        assert_eq!(negotiate("*, ru"), Locale::Ru);
        assert_eq!(negotiate("ru;q=0.5, *;q=0.5"), Locale::Ru);
    }

    #[test]
    fn the_range_count_is_bounded() {
        let filler = "fr, ".repeat(MAX_RANGES);
        assert_eq!(negotiate(&format!("{filler}ru")), Locale::En);
    }

    #[test]
    fn weights_parse_by_the_grammar() {
        assert_eq!(weight("0"), Some(0));
        assert_eq!(weight("0."), Some(0));
        assert_eq!(weight("0.5"), Some(500));
        assert_eq!(weight("0.05"), Some(50));
        assert_eq!(weight("0.999"), Some(999));
        assert_eq!(weight("1"), Some(1000));
        assert_eq!(weight("1.000"), Some(1000));
        assert_eq!(weight("1.001"), None);
        assert_eq!(weight("2"), None);
        assert_eq!(weight("-0.5"), None);
        assert_eq!(weight(""), None);
    }
}
