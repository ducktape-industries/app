//! What each network this device knows says for the app's own sentences and for what its views' manifests show, as the view
//! in its profile role last handed it over: `words.json` in the config directory, by genesis. It stands apart from
//! prefs.json, which every setting reads whole. The app speaks one language of them ([`NetworksWords::wanted_most`]).

use std::collections::BTreeMap;
use std::sync::Arc;

use ducktape_locale::{BRINGS, speaks};
use noded_client::hex::hex_encode;
use view_wire::methods::NetworkWords;

use super::NetworkRecord;
use crate::disk;

#[derive(Debug, Default)]
pub struct NetworksWords(BTreeMap<String, Arc<NetworkWords>>);

fn path() -> std::path::PathBuf {
    super::dirs().config.join("words.json")
}

fn edit(change: impl Fn(&mut BTreeMap<String, NetworkWords>) + Send + Sync + 'static) {
    drop(disk::change(&path(), move |bytes| {
        let mut kept = match bytes {
            Some(bytes) => serde_json::from_slice(bytes).map_err(disk::unreadable)?,
            None => BTreeMap::new(),
        };
        change(&mut kept);
        match kept.is_empty() {
            true => Ok(None),
            false => Ok(Some(serde_json::to_vec(&kept)?)),
        }
    }));
}

impl NetworksWords {
    pub fn load() -> Self {
        let read = super::read_or_set_aside(&path(), |bytes| {
            serde_json::from_slice::<BTreeMap<String, NetworkWords>>(bytes)
        });
        let kept = read.inspect_err(|error| {
            tracing::warn!(target: "ducktape::app", path = %path().display(), %error, "words unreadable");
        });
        let kept = kept.ok().flatten().unwrap_or_default();
        Self(
            kept.into_iter()
                .map(|(of, says)| (of, Arc::new(says)))
                .collect(),
        )
    }

    /// The network of `genesis` has `words` now, or none.
    pub fn note(&mut self, genesis: &[u8; 32], words: NetworkWords) {
        let genesis = hex_encode(genesis);
        let words = Some(words).filter(|words| *words != NetworkWords::default());
        if self.0.get(&genesis).map(Arc::as_ref) == words.as_ref() {
            return;
        }
        match words.clone() {
            Some(words) => _ = self.0.insert(genesis.clone(), Arc::new(words)),
            None => _ = self.0.remove(&genesis),
        }
        edit(move |kept| match words.clone() {
            Some(words) => _ = kept.insert(genesis.clone(), words),
            None => _ = kept.remove(&genesis),
        });
    }

    /// Only the networks of `records` are known any more.
    pub fn keep(&mut self, records: &[NetworkRecord]) {
        let known = |genesis: &String| of(records).any(|known| known == *genesis);
        let left: Vec<String> = (self.0.keys()).filter(|of| !known(of)).cloned().collect();
        if left.is_empty() {
            return;
        }
        self.0.retain(|genesis, _| !left.contains(genesis));
        edit(move |kept| kept.retain(|genesis, _| !left.contains(genesis)));
    }

    /// What the app speaks with: the words in the language `wanted` most that any of `records` has, of each that has them.
    pub fn wanted_most(
        &self,
        records: &[NetworkRecord],
        wanted: &[String],
    ) -> Vec<(String, Arc<NetworkWords>)> {
        let in_language = |tag: &String| -> Vec<_> {
            let kept = records.iter().filter_map(|record| {
                let words = self.0.get(&hex_encode(&record.genesis?))?;
                Some((record.chain()?, words.clone()))
            });
            let speaks = |(_, words): &(String, Arc<NetworkWords>)| {
                (words.said.as_ref()).is_some_and(|said| speaks(&said.language, tag))
            };
            kept.filter(speaks).collect()
        };
        let mut of_each = wanted.iter().map(in_language);
        of_each.find(|words| !words.is_empty()).unwrap_or_default()
    }

    /// The languages the networks of `records` have for the app beside those it brings, each once, by its own name.
    pub fn languages(&self, records: &[NetworkRecord]) -> Vec<(String, String)> {
        let kept = of(records).filter_map(|genesis| self.0.get(&genesis));
        let mut languages = BTreeMap::new();
        for (tag, name) in kept.flat_map(|words| &words.languages) {
            if !BRINGS.iter().any(|brought| speaks(brought, tag)) {
                let named = languages.entry(tag.clone()).or_insert_with(|| tag.clone());
                if let Some(name) = name.as_ref().filter(|_| named == tag) {
                    named.clone_from(name);
                }
            }
        }
        languages.into_iter().collect()
    }
}

fn of(records: &[NetworkRecord]) -> impl Iterator<Item = String> + '_ {
    (records.iter()).filter_map(|record| Some(hex_encode(&record.genesis?)))
}

#[cfg(test)]
mod tests {
    use view_wire::methods::{NetworkSaid, NumbersWritten};

    use super::*;

    fn network(genesis: u8) -> NetworkRecord {
        NetworkRecord {
            genesis: Some([genesis; 32]),
            ..NetworkRecord::default()
        }
    }

    fn words(language: &str) -> NetworkWords {
        NetworkWords {
            languages: Vec::new(),
            said: Some(NetworkSaid {
                language: language.into(),
                numbers: NumbersWritten {
                    plurals: String::new(),
                    between: ".".into(),
                    zero: "0".into(),
                    last: 3,
                    others: 3,
                    least: 1,
                },
                lines: Vec::new(),
            }),
        }
    }

    #[test]
    fn the_app_speaks_the_language_wanted_most_with_each_network_that_has_it_in_the_rails_order() {
        let mut kept = NetworksWords::default();
        let records = [network(1), network(2), network(3)];
        kept.note(&[1; 32], words("fr"));
        kept.note(&[2; 32], words("de"));
        kept.note(&[3; 32], words("de-AT"));
        let speaks = |records: &[NetworkRecord], wanted: &[&str]| {
            let wanted: Vec<String> = wanted.iter().map(|tag| (*tag).to_owned()).collect();
            let said = kept.wanted_most(records, &wanted).into_iter();
            said.map(|(_, words)| words.said.as_ref().unwrap().language.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(speaks(&records, &["de-DE", "fr"]), ["de", "de-AT"]);
        let moved = [network(3), network(1), network(2)];
        assert_eq!(speaks(&moved, &["de-DE", "fr"]), ["de-AT", "de"]);
        assert_eq!(speaks(&records, &["ja", "fr"]), ["fr"]);
        assert!(speaks(&records, &["ja"]).is_empty());
        assert!(speaks(&records, &[]).is_empty());
    }

    #[test]
    fn a_reader_is_offered_each_language_the_networks_have_and_the_app_does_not_bring() {
        let mut kept = NetworksWords::default();
        let has = |languages: &[(&str, Option<&str>)]| NetworkWords {
            languages: (languages.iter())
                .map(|(tag, name)| ((*tag).to_owned(), name.map(str::to_owned)))
                .collect(),
            said: None,
        };
        kept.note(&[1; 32], has(&[("de", None), ("ko", Some("조선말"))]));
        kept.note(&[2; 32], has(&[("de", Some("Deutsch")), ("ja", None)]));
        let offered = kept.languages(&[network(1), network(2)]);
        let named = [("de", "Deutsch"), ("ja", "ja")];
        assert_eq!(
            offered,
            named.map(|(tag, name)| (tag.to_owned(), name.to_owned()))
        );
        assert_eq!(kept.languages(&[network(3)]), []);
    }

    #[test]
    fn the_device_keeps_a_networks_words_until_the_network_takes_them_back_or_is_left() {
        let kept = || NetworksWords::load().0.into_keys().collect::<Vec<_>>();
        let mut words_of = NetworksWords::load();
        for genesis in [1, 2, 3] {
            words_of.note(&[genesis; 32], words("de"));
        }
        assert_eq!(kept(), [1, 2, 3].map(|genesis| hex_encode(&[genesis; 32])));
        words_of.note(&[1; 32], NetworkWords::default());
        assert_eq!(kept(), [2, 3].map(|genesis| hex_encode(&[genesis; 32])));
        words_of.keep(&[network(3)]);
        assert_eq!(kept(), [hex_encode(&[3; 32])]);
        words_of.keep(&[]);
        let left = futures::executor::block_on(disk::latest(&path()));
        assert_eq!(left.unwrap(), None);
    }
}
