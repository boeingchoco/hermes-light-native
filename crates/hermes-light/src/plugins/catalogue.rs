//! The catalogue as the page searches it: thousands of entries, sorted once and off the UI thread.

use hermes_client::plugins::{Entry, Tier};
use std::time::Instant;

/// The shelves of the catalogue, in the order of the desktop app.
pub const CATEGORIES: [(&str, &str); 9] = [
    ("desktop", "plug.cat_desktop"),
    ("memory", "plug.cat_memory"),
    ("platform", "plug.cat_platform"),
    ("web", "plug.cat_web"),
    ("tools", "plug.cat_tools"),
    ("voice", "plug.cat_voice"),
    ("automation", "plug.cat_automation"),
    ("models", "plug.cat_models"),
    ("general", "plug.cat_general"),
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Filter {
    pub category: Option<&'static str>,
    pub tier: Option<Tier>,
}

/// Texts to search in, all in the form of [`plain`].
struct Words {
    name: String,
    title: String,
    about: String,
    description: String,
}

pub struct Catalogue {
    entries: Vec<Entry>,
    words: Vec<Words>,
    pub loaded: Instant,
}

impl Catalogue {
    pub fn new(mut entries: Vec<Entry>) -> Self {
        entries.sort_by_cached_key(|entry| (entry.tier.unwrap_or(Tier::Community), entry.label().to_lowercase()));
        let words = entries.iter().map(Words::of).collect();
        Self { entries, words, loaded: Instant::now() }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn at(&self, ix: usize) -> &Entry {
        &self.entries[ix]
    }

    pub fn find(&self, name: &str) -> Option<&Entry> {
        self.entries.iter().find(|entry| entry.name == name)
    }

    /// The entries with all words of `query`, the best first.
    pub fn search(&self, query: &str, filter: Filter) -> Vec<usize> {
        let query = plain(query);
        let mut hits: Vec<_> = (self.entries.iter().zip(&self.words).enumerate())
            .filter(|(_, (entry, _))| filter.category.is_none_or(|category| entry.category == category))
            .filter(|(_, (entry, _))| filter.tier.is_none_or(|tier| entry.tier == Some(tier)))
            .filter_map(|(ix, (_, words))| Some((words.rank(&query)?, ix)))
            .collect();
        hits.sort_unstable();
        hits.into_iter().map(|(_, ix)| ix).collect()
    }
}

impl Words {
    fn of(entry: &Entry) -> Words {
        let lists = [&entry.tools, &entry.hooks, &entry.requires_env, &entry.platforms];
        let mut about = format!("{} {}", entry.maintainer, entry.category);
        for word in lists.into_iter().flatten() {
            about.push(' ');
            about.push_str(word);
        }
        Words {
            name: plain(&entry.name),
            title: plain(&entry.title),
            about: plain(&about),
            description: plain(&entry.description),
        }
    }

    /// How well it fits, with 0 as the best.
    fn rank(&self, query: &str) -> Option<u8> {
        let names = [&self.name, &self.title];
        if query.is_empty() || names.iter().any(|name| *name == query) {
            return Some(0);
        }
        if names.iter().any(|name| name.starts_with(query)) {
            return Some(1);
        }
        if names.iter().any(|name| name.contains(query)) {
            return Some(2);
        }
        let all_in = |texts: &[&String]| query.split(' ').all(|word| texts.iter().any(|text| text.contains(word)));
        if all_in(&[&self.name, &self.title, &self.about]) {
            return Some(3);
        }
        all_in(&[&self.name, &self.title, &self.about, &self.description]).then_some(4)
    }
}

/// Lower case, with single blanks in place of `-` and `_`.
fn plain(text: &str) -> String {
    let text = text.to_lowercase().replace(['-', '_'], " ");
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    fn entry(name: &str, tier: Tier, description: &str) -> Entry {
        Entry {
            name: name.into(),
            tier: Some(tier),
            category: "tools".into(),
            description: description.into(),
            ..Entry::default()
        }
    }

    fn found(catalogue: &Catalogue, query: &str, filter: Filter) -> Vec<String> {
        catalogue.search(query, filter).into_iter().map(|ix| catalogue.at(ix).name.clone()).collect()
    }

    #[test]
    fn the_best_hit_is_first() {
        let catalogue = Catalogue::new(vec![
            entry("a-weather-map", Tier::Community, ""),
            entry("notes", Tier::Community, "Writes about the Weather."),
            entry("weather", Tier::Community, ""),
            entry("weather-notes", Tier::Community, ""),
            Entry { tools: vec!["weather_now".into()], ..entry("sky", Tier::Official, "") },
        ]);
        let all = Filter::default();
        assert_eq!(found(&catalogue, "Weather", all), ["weather", "weather-notes", "a-weather-map", "sky", "notes"]);
        assert_eq!(found(&catalogue, "weather_notes", all), ["weather-notes", "notes"]);
        assert_eq!(found(&catalogue, "weather  about", all), ["notes"]);
        assert_eq!(found(&catalogue, "rain", all), [""; 0]);
    }

    #[test]
    fn without_words_trusted_entries_come_first() {
        let desktop = Entry { category: "desktop".into(), ..entry("c", Tier::Community, "") };
        let catalogue = Catalogue::new(vec![entry("b", Tier::Community, ""), entry("z", Tier::Official, ""), desktop]);
        assert_eq!(found(&catalogue, " ", Filter::default()), ["z", "b", "c"]);
        assert_eq!(found(&catalogue, "", Filter { tier: Some(Tier::Official), ..Filter::default() }), ["z"]);
        assert_eq!(found(&catalogue, "", Filter { category: Some("desktop"), ..Filter::default() }), ["c"]);
    }
}
