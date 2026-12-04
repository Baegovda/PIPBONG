//! Saved price favorites and the order of the currency menus.
//! The settings file, icons, and picker window stay in the Windows program.

use std::collections::{BTreeMap, HashSet};

const CATEGORIES: [&str; 14] = [
    "currency",
    "fragments",
    "abyssal-bones",
    "uncut-gems",
    "lineage-support-gems",
    "essences",
    "soul-cores",
    "idols",
    "runes",
    "omens",
    "expedition",
    "liquid-emotions",
    "breach-catalyst",
    "verisium",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListedRate {
    pub id: String,
    pub name: String,
    pub category_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PickerRow {
    Header(String),
    Item(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FavoriteList {
    ids: Vec<String>,
}

impl Default for FavoriteList {
    fn default() -> Self {
        Self::new()
    }
}

impl FavoriteList {
    pub fn new() -> Self {
        Self { ids: Vec::new() }
    }

    pub fn from_saved<I, S>(ids: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let mut kept = Vec::new();
        for id in ids {
            let id = id.into();
            if !kept.iter().any(|existing: &String| existing == &id) {
                kept.push(id);
            }
        }
        Self { ids: kept }
    }

    pub fn ids(&self) -> &[String] {
        &self.ids
    }

    pub fn contains(&self, id: &str) -> bool {
        self.ids.iter().any(|existing| existing == id)
    }

    pub fn add(&mut self, id: &str) -> bool {
        if id.is_empty() || self.contains(id) {
            return false;
        }
        self.ids.insert(0, id.to_string());
        true
    }

    pub fn remove(&mut self, id: &str) -> bool {
        let before = self.ids.len();
        self.ids.retain(|existing| existing != id);
        self.ids.len() != before
    }

    pub fn toggle(&mut self, id: &str) -> bool {
        if id.is_empty() {
            return false;
        }
        if self.contains(id) {
            self.remove(id);
            false
        } else {
            self.add(id)
        }
    }
}

pub fn category_label(category_id: &str) -> String {
    match category_id {
        "currency" => "화폐",
        "fragments" => "파편",
        "abyssal-bones" => "심연의 뼈",
        "uncut-gems" => "미가공 젬",
        "lineage-support-gems" => "혈통 보조 젬",
        "essences" => "에센스",
        "soul-cores" => "영혼 핵",
        "idols" => "우상",
        "runes" => "룬",
        "omens" => "징조",
        "expedition" => "탐험",
        "liquid-emotions" => "액체 감정",
        "breach-catalyst" => "균열 촉매",
        "verisium" => "베리시움",
        other => other,
    }
    .to_string()
}

pub fn sort_listed(rates: &mut [ListedRate]) {
    rates.sort_by(|left, right| {
        rank(&left.category_id)
            .cmp(&rank(&right.category_id))
            .then_with(|| folded(&left.name).cmp(&folded(&right.name)))
            .then_with(|| left.id.cmp(&right.id))
    });
}

pub fn base_currency_ids(rates: &[ListedRate], favorites: &[String]) -> Vec<String> {
    let mut pool: Vec<ListedRate> = rates
        .iter()
        .filter(|rate| rate.category_id == "currency")
        .cloned()
        .collect();
    sort_listed(&mut pool);
    let mut by_id = BTreeMap::new();
    for rate in pool {
        by_id.insert(rate.id.clone(), rate);
    }
    let mut added = HashSet::new();
    let mut ordered = Vec::new();
    for id in favorites {
        if !id.starts_with("currency:") || added.contains(id) || !by_id.contains_key(id) {
            continue;
        }
        ordered.push(id.clone());
        added.insert(id.clone());
    }
    let mut rest: Vec<ListedRate> = by_id
        .into_values()
        .filter(|rate| !added.contains(&rate.id))
        .collect();
    rest.sort_by(|left, right| {
        folded(&left.name)
            .cmp(&folded(&right.name))
            .then_with(|| left.id.cmp(&right.id))
    });
    ordered.extend(rest.into_iter().map(|rate| rate.id));
    ordered
}

pub fn base_selection(ids: &[String], selected: &str) -> Option<usize> {
    if let Some(index) = ids.iter().position(|id| id == selected) {
        return Some(index);
    }
    if let Some(index) = ids.iter().position(|id| id == "currency:exalted") {
        return Some(index);
    }
    if ids.is_empty() {
        None
    } else {
        Some(0)
    }
}

pub fn favorite_ids(favorites: &[String], rates: &[ListedRate], needle: &str) -> Vec<String> {
    let needle = needle.trim();
    favorites
        .iter()
        .filter_map(|id| {
            let rate = rates.iter().find(|rate| &rate.id == id)?;
            if matches_filter(rate, needle) {
                Some(id.clone())
            } else {
                None
            }
        })
        .collect()
}

pub fn picker_rows(rates: &[ListedRate], category: Option<&str>, needle: &str) -> Vec<PickerRow> {
    let needle = needle.trim();
    let only = category.filter(|category| !category.is_empty());
    let mut rows = Vec::new();
    let mut current = String::new();
    for rate in rates {
        if only.is_some_and(|category| rate.category_id != category) {
            continue;
        }
        if !matches_filter(rate, needle) {
            continue;
        }
        if only.is_none() && rate.category_id != current {
            current = rate.category_id.clone();
            rows.push(PickerRow::Header(category_label(&current)));
        }
        rows.push(PickerRow::Item(rate.id.clone()));
    }
    rows
}

fn rank(category_id: &str) -> usize {
    CATEGORIES
        .iter()
        .position(|category| *category == category_id)
        .unwrap_or(CATEGORIES.len())
}

fn folded(text: &str) -> String {
    text.to_lowercase()
}

fn matches_filter(rate: &ListedRate, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    let needle = folded(needle);
    folded(&rate.name).contains(&needle)
        || folded(&rate.id).contains(&needle)
        || folded(&category_label(&rate.category_id)).contains(&needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rate(id: &str, name: &str, category_id: &str) -> ListedRate {
        ListedRate {
            id: id.to_string(),
            name: name.to_string(),
            category_id: category_id.to_string(),
        }
    }

    #[test]
    fn favorites_lead_and_prices_follow_category_then_name() {
        let mut favorites = FavoriteList::new();
        assert!(!favorites.add(""));
        assert!(!favorites.toggle(""));
        assert!(favorites.add("currency:chaos"));
        assert!(favorites.add("runes:storm"));
        assert!(!favorites.add("currency:chaos"));
        assert_eq!(favorites.ids(), ["runes:storm", "currency:chaos"]);
        assert!(!favorites.toggle("runes:storm"));
        assert!(favorites.toggle("fragments:splinter"));
        assert_eq!(favorites.ids(), ["fragments:splinter", "currency:chaos"]);
        assert!(!favorites.remove("missing"));
        assert!(favorites.remove("fragments:splinter"));

        let loaded = FavoriteList::from_saved(["a", "b", "a", "b"]);
        assert_eq!(loaded.ids(), ["a", "b"]);

        let mut rates = vec![
            rate("runes:b", "Beta", "runes"),
            rate("currency:z", "Zed", "currency"),
            rate("currency:a", "alpha", "currency"),
            rate("unknown:x", "Yarn", "nope"),
            rate("currency:m", "Mid", "currency"),
        ];
        sort_listed(&mut rates);
        assert_eq!(
            rates
                .iter()
                .map(|rate| rate.id.as_str())
                .collect::<Vec<_>>(),
            [
                "currency:a",
                "currency:m",
                "currency:z",
                "runes:b",
                "unknown:x"
            ]
        );

        favorites.add("currency:z");
        favorites.add("currency:a");
        favorites.add("fragments:splinter");
        let bases = base_currency_ids(&rates, favorites.ids());
        assert_eq!(bases, ["currency:a", "currency:z", "currency:m"]);
        assert_eq!(base_selection(&bases, "currency:m"), Some(2));
        assert_eq!(base_selection(&bases, "missing"), Some(0));
        let exalted = vec!["currency:z".to_string(), "currency:exalted".to_string()];
        assert_eq!(base_selection(&exalted, "missing"), Some(1));
        assert_eq!(base_selection(&[], "missing"), None);

        assert!(matches_filter(&rates[0], "ALPHA"));
        assert_eq!(
            picker_rows(&rates, None, "  ALPHA "),
            [
                PickerRow::Header("화폐".to_string()),
                PickerRow::Item("currency:a".to_string()),
            ]
        );
        let currency_rows = picker_rows(&rates, None, "화폐");
        assert_eq!(
            currency_rows,
            [
                PickerRow::Header("화폐".to_string()),
                PickerRow::Item("currency:a".to_string()),
                PickerRow::Item("currency:m".to_string()),
                PickerRow::Item("currency:z".to_string()),
            ]
        );
        assert_eq!(
            picker_rows(&rates, Some("runes"), ""),
            [PickerRow::Item("runes:b".to_string())]
        );
        assert_eq!(
            favorite_ids(
                &[
                    "missing".to_string(),
                    "currency:z".to_string(),
                    "runes:b".to_string()
                ],
                &rates,
                " "
            ),
            ["currency:z", "runes:b"]
        );
        assert_eq!(category_label("nope"), "nope");
    }
}
