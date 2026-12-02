// SPDX-License-Identifier: GPL-3.0-only
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Country {
    pub name: &'static str,
    pub name_ru: &'static str,
    pub iso: &'static str,
    pub code: &'static str,
}

pub fn all() -> &'static [Country] {
    static COUNTRIES: OnceLock<Vec<Country>> = OnceLock::new();
    COUNTRIES.get_or_init(|| {
        include_str!("../assets/countries.tsv")
            .lines()
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .map(parse)
            .collect()
    })
}

pub fn for_code(code: &str, preferred_iso: &str) -> Option<&'static Country> {
    let code = code.strip_prefix('+')?;
    all()
        .iter()
        .find(|country| country.code == code && country.iso == preferred_iso)
        .or_else(|| all().iter().find(|country| country.code == code))
}

fn parse(line: &'static str) -> Country {
    let mut fields = line.split('\t');
    let (Some(name), Some(iso), Some(code), Some(name_ru), None) = (
        fields.next(),
        fields.next(),
        fields.next(),
        fields.next(),
        fields.next(),
    ) else {
        panic!("Invalid embedded country record");
    };
    Country {
        name,
        name_ru,
        iso,
        code,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn country_selection_tracks_manual_code_and_preserves_shared_codes() {
        assert_eq!(for_code("+7", "KZ").unwrap().iso, "KZ");
        assert_eq!(for_code("+1", "RU").unwrap().code, "1");
        assert!(for_code("+99999", "RU").is_none());
        assert!(for_code("++7", "RU").is_none());
    }

    #[test]
    fn contains_complete_tdesktop_fallback_country_data() {
        let countries = all();
        assert_eq!(countries.len(), 231);
        let mut iso_codes = HashSet::new();
        for country in countries {
            assert!(!country.name.is_empty());
            assert!(!country.name_ru.is_empty());
            assert_eq!(country.iso.len(), 2);
            assert!(country.iso.bytes().all(|byte| byte.is_ascii_uppercase()));
            assert!(
                !country.code.is_empty() && country.code.bytes().all(|byte| byte.is_ascii_digit())
            );
            assert!(iso_codes.insert(country.iso));
        }
        assert!(
            countries
                .iter()
                .any(|country| country.iso == "RU" && country.code == "7")
        );
        assert!(
            countries
                .iter()
                .any(|country| country.iso == "RU" && country.name_ru == "Россия")
        );
        assert!(
            countries
                .iter()
                .any(|country| country.iso == "KZ" && country.code == "7")
        );
        assert!(
            countries
                .iter()
                .any(|country| country.iso == "US" && country.code == "1")
        );
        assert!(
            countries
                .iter()
                .any(|country| country.iso == "CA" && country.code == "1")
        );
    }
}
