//! One catalogue for the team picker and the models on a node. Only the picker adds a login to each choice.

use ducktape_host::session::{LoginRow, Offered, TeamModel};
use gpui_kit::SharedString;
use gpui_kit::component::select::{SearchableVec, SelectGroup, SelectItem};
use std::collections::BTreeMap;

const CLAUDE: &[&str] = &["Opus", "Fable", "Haiku"];
const GPT: &[&str] = &["Astra", "Sol", "Terra", "Luna"];

fn release(provider: &str, text: &str) -> Option<(&'static str, Vec<u64>)> {
    let lower = text.trim().to_ascii_lowercase();
    let parts: Vec<_> = lower.split([' ', '-', '.']).collect();
    let (families, family, numbers) = match (provider, parts.as_slice()) {
        ("anthropic", ["claude", family, numbers @ ..] | [family, numbers @ ..]) => {
            let snapshot = |part: &str| {
                part.len() == "YYYYMMDD".len() && part.bytes().all(|byte| byte.is_ascii_digit())
            };
            let numbers = match numbers {
                [version @ .., date] if snapshot(date) => version,
                _ => numbers,
            };
            (CLAUDE, family, numbers)
        }
        ("openai", ["gpt", numbers @ .., family] | [family, numbers @ ..]) => {
            (GPT, family, numbers)
        }
        _ => return None,
    };
    let family = families
        .iter()
        .copied()
        .find(|name| name.eq_ignore_ascii_case(family))?;
    let version: Vec<u64> = numbers
        .iter()
        .map(|part| part.parse().ok())
        .collect::<Option<_>>()?;
    (!version.is_empty()).then_some((family, version))
}

struct Catalogue<T> {
    latest: BTreeMap<&'static str, (Vec<u64>, T)>,
    others: Vec<T>,
}

impl<T> Catalogue<T> {
    fn new() -> Self {
        Self {
            latest: BTreeMap::new(),
            others: Vec::new(),
        }
    }

    fn add(&mut self, provider: &str, id: &str, name: &str, item: impl FnOnce(String) -> T) {
        let known = release(provider, id).or_else(|| release(provider, name));
        let Some((family, version)) = known else {
            let label = if name.trim().is_empty() { id } else { name };
            self.others.push(item(label.to_owned()));
            return;
        };
        let number = version
            .iter()
            .map(u64::to_string)
            .collect::<Vec<_>>()
            .join(".");
        let row = item(format!("{family} {number}"));
        if self
            .latest
            .get(&family)
            .is_some_and(|(best, _)| *best >= version)
        {
            self.others.push(row);
        } else if let Some((_, older)) = self.latest.insert(family, (version, row)) {
            self.others.push(older);
        }
    }

    fn split(mut self) -> (Vec<T>, Vec<T>) {
        let latest = CLAUDE
            .iter()
            .chain(GPT)
            .filter_map(|family| self.latest.remove(family).map(|(_, item)| item))
            .collect();
        (latest, self.others)
    }
}

pub(super) struct NodeModel<'a> {
    pub id: &'a str,
    pub label: String,
}

pub(super) fn on_node<'a>(
    models: &'a [Offered],
    provider: &str,
) -> (Vec<NodeModel<'a>>, Vec<NodeModel<'a>>) {
    let mut catalogue = Catalogue::new();
    for model in models.iter().filter(|model| model.provider == provider) {
        catalogue.add(provider, &model.id, &model.name, |label| NodeModel {
            id: &model.id,
            label,
        });
    }
    catalogue.split()
}

#[derive(Clone)]
pub(super) struct ModelChoice {
    id: TeamModel,
    label: SharedString,
}

impl SelectItem for ModelChoice {
    type Value = TeamModel;

    fn value(&self) -> &TeamModel {
        &self.id
    }

    fn title(&self) -> SharedString {
        self.label.clone()
    }
}

pub(super) type Menu = SearchableVec<SelectGroup<ModelChoice>>;

pub(super) fn choices(
    logins: &[LoginRow],
    expanded: bool,
    selected: Option<&TeamModel>,
    t: ducktape_host::locale::Tongue,
) -> (Menu, Option<bool>) {
    let mut catalogue = Catalogue::new();
    for row in logins {
        let login = &row.login;
        for model in &row.models {
            catalogue.add(&login.provider, &model.id, &model.name, |label| {
                ModelChoice {
                    id: TeamModel {
                        login: login.clone(),
                        id: model.id.clone(),
                    },
                    label: t
                        .says(
                            format!("{label} · via {} ({})", login.name, login.provider),
                            format!("{label} · {} 경유 ({})", login.name, login.provider),
                        )
                        .into(),
                }
            });
        }
    }
    let (latest, mut others) = catalogue.split();
    let mut menu = Menu::new(vec![]);
    let toggle = (!latest.is_empty() && !others.is_empty()).then_some(expanded);
    if !latest.is_empty() {
        menu.push(SelectGroup::new(t.says("Latest", "최신")).items(latest));
    }
    if toggle == Some(false) {
        others.retain(|item| Some(&item.id) == selected);
    }
    if !others.is_empty() {
        menu.push(SelectGroup::new(t.says("Others", "그 밖의 모델")).items(others));
    }
    (menu, toggle)
}

#[cfg(test)]
mod tests;
