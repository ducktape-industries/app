//! Check a login before a network exists. Only a choice from the returned list can be sealed.

use std::collections::BTreeMap;

use abi::founding::{Details, LEVEL};
use model::usage::{Source, full_until, windows_of};
use model_wire::{Offered, anthropic, codex, google, interactions};
use noded_client::oauth::Provider;
use view_wire::methods::ModelPlan;

use super::{Account, Auth, Keyed, Pending, Wire, grant, keyed_account, now_ms, sealed};
use crate::{founding_account, said};

pub struct Checked {
    account: Box<Account>,
    kind: model::Kind,
    models: Vec<Offered>,
    windows: Vec<model::UsageWindow>,
}

pub enum Outcome {
    Ready(Checked),
    Limited { until: Option<u64> },
}

impl Outcome {
    pub fn ready(self) -> Result<Checked, String> {
        match self {
            Self::Ready(account) => Ok(account),
            Self::Limited { until } => {
                let reset = until
                    .and_then(|millis| i64::try_from(millis).ok())
                    .and_then(chrono::DateTime::from_timestamp_millis);
                let when = match reset {
                    Some(time) => format!("until {time}"),
                    None => "with no known reset time".into(),
                };
                Err(format!(
                    "This account is at its usage limit {when}. Sign in with another account."
                ))
            }
        }
    }
}

impl Checked {
    pub fn models(&self) -> &[Offered] {
        &self.models
    }

    pub fn windows(&self) -> &[model::UsageWindow] {
        &self.windows
    }

    pub fn name(&self) -> &str {
        &self.account.name
    }

    pub fn provider(&self) -> &str {
        &self.account.service
    }

    pub fn seal(&self, node: &[u8]) -> Result<abi::founding::ModelAccount, String> {
        let provider = self.account.service.clone();
        let name = self.account.name.clone();
        let made = sealed(node.to_vec(), model::PROGRAM, &self.account, self.kind).map_err(said)?;
        Ok(founding_account(provider, name, made))
    }

    pub fn select(self, model: &str) -> Result<Selected, String> {
        let id = self.choice(model)?;
        Ok(Selected { checked: self, id })
    }

    fn choice(&self, model: &str) -> Result<String, String> {
        self.models
            .iter()
            .find(|offered| offered.id == model)
            .map(|choice| choice.id.clone())
            .ok_or_else(|| "Choose one of the models this account offers.".into())
    }
}

pub struct Selected {
    checked: Checked,
    id: String,
}

impl Selected {
    pub fn details(self, network: String, name: String, node: &[u8]) -> Result<Details, String> {
        self.checked.details(network, name, self.id, node)
    }
}

impl Checked {
    fn details(
        &self,
        network: String,
        name: String,
        model: String,
        node: &[u8],
    ) -> Result<Details, String> {
        let account = self.seal(node)?;
        Ok(Details {
            level: LEVEL,
            network,
            name,
            model,
            account,
            others: Vec::new(),
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct LoginId {
    pub provider: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TeamModel {
    pub login: LoginId,
    pub id: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoginRow {
    pub login: LoginId,
    pub status: String,
    pub models: Vec<Offered>,
}

impl LoginRow {
    pub fn offers(&self, selected: &TeamModel) -> bool {
        self.login == selected.login && self.models.iter().any(|model| model.id == selected.id)
    }
}

#[derive(Default)]
pub struct Logins(BTreeMap<LoginId, Result<Checked, String>>);

impl Logins {
    fn shown(&self) -> Vec<LoginRow> {
        self.0
            .iter()
            .map(|(login, result)| {
                let (status, models) = match result {
                    Ok(checked) => {
                        let status = match checked.windows().is_empty() {
                            true => "Model list available",
                            false => "Can answer now",
                        };
                        (status.to_owned(), checked.models.clone())
                    }
                    Err(why) => (why.clone(), Vec::new()),
                };
                LoginRow {
                    login: login.clone(),
                    status,
                    models,
                }
            })
            .collect()
    }
}

#[derive(Default)]
pub enum Preparation {
    #[default]
    Empty,
    Choosing(Logins),
    Confirmed {
        network: String,
        name: String,
        logins: Logins,
        selected: TeamModel,
    },
}

impl Preparation {
    pub fn checked(
        &mut self,
        login: LoginId,
        result: Result<Outcome, String>,
    ) -> Result<Vec<LoginRow>, String> {
        if matches!(self, Self::Empty) {
            *self = Self::Choosing(Logins::default());
        }
        let Self::Choosing(logins) = self else {
            return Err("You already confirmed the team model.".into());
        };
        let checked = result.and_then(Outcome::ready);
        let differs = |account: &Checked| {
            account.name() != login.name || account.provider() != login.provider
        };
        if checked.as_ref().is_ok_and(differs) {
            return Err("The model account changed while signing in.".into());
        }
        logins.0.insert(login, checked);
        Ok(logins.shown())
    }

    pub fn remove(&mut self, login: &LoginId) -> Option<Vec<LoginRow>> {
        let Self::Choosing(logins) = self else {
            return None;
        };
        drop(logins.0.remove(login)?);
        Some(logins.shown())
    }

    pub fn confirm(&mut self, network: &str, name: &str, model: TeamModel) -> Result<(), String> {
        let (network, name) = (network.trim(), name.trim());
        if network.is_empty() {
            return Err("Name the network first.".into());
        }
        if name.is_empty() {
            return Err("Enter your name first.".into());
        }
        let Self::Choosing(logins) = self else {
            return Err("Sign in with a model account that can answer now.".into());
        };
        let Some(Ok(account)) = logins.0.get(&model.login) else {
            return Err("Choose an account that can answer now.".into());
        };
        account.choice(&model.id)?;
        *self = Self::Confirmed {
            network: network.to_owned(),
            name: name.to_owned(),
            logins: std::mem::take(logins),
            selected: model,
        };
        Ok(())
    }

    pub fn edit(&mut self) {
        *self = match std::mem::take(self) {
            Self::Confirmed { logins, .. } => Self::Choosing(logins),
            other => other,
        };
    }

    pub fn begin(&self, node: &[u8]) -> Result<Option<crate::Said>, String> {
        let Self::Confirmed {
            network,
            name,
            selected,
            logins,
        } = self
        else {
            return Ok(None);
        };
        let Some(Ok(checked)) = logins.0.get(&selected.login) else {
            return Err("The selected login is no longer available.".into());
        };
        let mut details =
            checked.details(network.clone(), name.clone(), selected.id.clone(), node)?;
        details.others = logins
            .0
            .iter()
            .filter(|(login, _)| *login != &selected.login)
            .filter_map(|(_, result)| result.as_ref().ok())
            .map(|account| account.seal(node))
            .collect::<Result<_, _>>()?;
        Ok(Some(crate::Said::Begin(details)))
    }

    pub fn press(&self) -> crate::Press<'_> {
        match self {
            Self::Confirmed { network, .. } => crate::Press::Found(network),
            _ => crate::Press::None,
        }
    }
}

pub async fn finish(id: &str, pasted: &str, name: String) -> Result<Outcome, String> {
    login(super::take(id).map_err(said)?, pasted, name).await
}

pub async fn login(pending: Pending, pasted: &str, name: String) -> Result<Outcome, String> {
    let plan = pending.plan;
    let (wire, source) = match plan {
        ModelPlan::Claude => (Wire::Anthropic, Source::ClaudeLogin),
        ModelPlan::ChatGpt => (Wire::OpenAi, Source::ChatGptLogin),
        ModelPlan::GoogleAiUltra => (Wire::Google, Source::GoogleLogin),
    };
    let client = Provider::default();
    let account = grant(&client, pending, pasted, wire.service().into(), name)
        .await
        .map_err(said)?;
    let headers = credentials(&account);
    let (status, body) = client.read(source.address(), &headers).await?;
    let windows = windows_of(source, status, &body)?;
    let now = now_ms().map_err(said)?;
    if let Some(reset) = full_until(&windows, now) {
        let until = (reset != u64::MAX).then_some(reset);
        return Ok(Outcome::Limited { until });
    }
    match plan {
        ModelPlan::GoogleAiUltra => Ok(Outcome::Ready(Checked {
            account: Box::new(account),
            kind: model::Kind::Grant,
            models: interactions::offered(),
            windows,
        })),
        ModelPlan::Claude | ModelPlan::ChatGpt => {
            offered(&client, wire, account, model::Kind::Grant, windows).await
        }
    }
}

pub async fn key(keyed: Keyed, name: String) -> Result<Outcome, String> {
    let wire = keyed.wire;
    let (account, kind) = keyed_account(keyed, wire.service().into(), name);
    offered(&Provider::default(), wire, account, kind, Vec::new()).await
}

fn credentials(account: &Account) -> Vec<(String, String)> {
    let mut headers = account.headers.clone();
    match &account.auth {
        Auth::None => {}
        Auth::Key { header, value } => headers.push((header.clone(), value.clone())),
        Auth::Grant(grant) => headers.push((
            grant.header.clone(),
            format!("{}{}", grant.prefix, grant.access),
        )),
    }
    headers
}

async fn offered(
    client: &Provider,
    wire: Wire,
    account: Account,
    kind: model::Kind,
    windows: Vec<model::UsageWindow>,
) -> Result<Outcome, String> {
    let (path, mut headers) = match wire {
        Wire::Anthropic => (anthropic::LISTED.to_owned(), anthropic::model_headers()),
        Wire::OpenAi => (codex::listed(), codex::client_version_headers()),
        Wire::Google => (google::LISTED.to_owned(), Vec::new()),
    };
    headers.extend(credentials(&account));
    let target = format!("{}{path}", account.base);
    let (status, body) = client.read(&target, &headers).await?;
    let models = read_models(wire, status, &body)?;
    Ok(Outcome::Ready(Checked {
        account: Box::new(account),
        kind,
        models,
        windows,
    }))
}

fn read_models(wire: Wire, status: u16, body: &[u8]) -> Result<Vec<Offered>, String> {
    if status != 200 {
        return Err(format!(
            "The provider refused the model list (HTTP {status})."
        ));
    }
    let offered = match wire {
        Wire::Anthropic => anthropic::offered(body),
        Wire::OpenAi => codex::offered(body),
        Wire::Google => google::offered(body),
    };
    let models = offered.ok_or("The provider returned an unreadable model list.")?;
    if models.is_empty() {
        return Err("This account offers no models.".into());
    }
    Ok(models)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn checked() -> Checked {
        let wire = Wire::Anthropic;
        let keyed = Keyed {
            wire,
            base: wire.base().into(),
            key: "test".into(),
        };
        let (account, kind) = keyed_account(keyed, wire.service().into(), "home".into());
        let models = read_models(
            wire,
            200,
            br#"{"data":[{"id":"one","display_name":"One"}]}"#,
        )
        .unwrap();
        Checked {
            account: Box::new(account),
            kind,
            models,
            windows: Vec::new(),
        }
    }

    #[test]
    fn a_list_belongs_to_the_account_until_the_device_knows_the_recipient() {
        use commonware_codec::DecodeExt as _;
        use commonware_cryptography::{Signer as _, ed25519};

        assert_eq!(checked().models()[0].name, "One");
        assert!(checked().select("absent").is_err());
        let selected = checked().select("one").unwrap();
        let seed = [7; delivery::KEY];
        let key = ed25519::PrivateKey::decode(seed.as_slice())
            .unwrap()
            .public_key();
        let details = selected
            .details("pond".into(), "Ada".into(), key.as_ref())
            .unwrap();
        assert_eq!(details.model, "one");
        assert_eq!(details.account.provider, "anthropic");
        let plaintext = delivery::open_as_node(&seed, &details.account.sealed).unwrap();
        assert_eq!(
            plaintext,
            super::super::plain(model::PROGRAM, &checked().account).unwrap()
        );
        assert!(delivery::open_as_node(&[8; delivery::KEY], &details.account.sealed).is_err());
    }

    #[test]
    fn a_draft_cannot_consent_or_send_and_editing_keeps_the_checked_login() {
        let mut draft = Preparation::default();
        let model = choice("home", "one");
        draft
            .checked(model.login.clone(), Ok(Outcome::Ready(checked())))
            .unwrap();
        assert!(draft.confirm("pond", "", model.clone()).is_err());
        assert!(
            draft
                .confirm("pond", "Ada", choice("home", "absent"))
                .is_err()
        );
        assert_eq!(draft.begin(&[]).unwrap(), None);
        draft.confirm("pond", "Ada", model.clone()).unwrap();
        assert_eq!(draft.press(), crate::Press::Found("pond"));
        draft.edit();
        assert_eq!(draft.press(), crate::Press::None);
        assert!(draft.begin(&[]).unwrap().is_none());
        draft.confirm("lake", "Ada", model).unwrap();
        use commonware_codec::DecodeExt as _;
        use commonware_cryptography::{Signer as _, ed25519};
        let seed = [3; delivery::KEY];
        let node = ed25519::PrivateKey::decode(seed.as_slice())
            .unwrap()
            .public_key();
        let Some(crate::Said::Begin(details)) = draft.begin(node.as_ref()).unwrap() else {
            panic!("expected details")
        };
        assert_eq!(details.network, "lake");
        assert_eq!(draft.press(), crate::Press::Found("lake"));
        assert!(draft.begin(&[]).is_err());
        assert!(draft.begin(node.as_ref()).unwrap().is_some());
    }

    fn choice(name: &str, id: &str) -> TeamModel {
        let login = LoginId {
            provider: "anthropic".into(),
            name: name.into(),
        };
        TeamModel {
            login,
            id: id.into(),
        }
    }

    #[test]
    fn every_usable_login_is_sealed_with_the_chosen_one_first() {
        use commonware_codec::DecodeExt as _;
        use commonware_cryptography::{Signer as _, ed25519};
        let mut draft = Preparation::default();
        for name in ["home", "work"] {
            let mut account = checked();
            account.account.name = name.into();
            draft
                .checked(choice(name, "one").login, Ok(Outcome::Ready(account)))
                .unwrap();
        }
        let used = choice("used", "one");
        draft
            .checked(used.login.clone(), Ok(Outcome::Limited { until: None }))
            .unwrap();
        let rows = draft
            .checked(choice("old", "one").login, Err("Sign-in refused".into()))
            .unwrap();
        assert_eq!(rows.len(), 4);
        assert_eq!(rows.iter().filter(|row| !row.models.is_empty()).count(), 2);
        assert!(draft.confirm("pond", "Ada", used).is_err());
        draft.confirm("pond", "Ada", choice("home", "one")).unwrap();
        draft.edit();
        draft.confirm("pond", "Ada", choice("work", "one")).unwrap();
        let node = ed25519::PrivateKey::decode([3; delivery::KEY].as_slice())
            .unwrap()
            .public_key();
        let Some(crate::Said::Begin(details)) = draft.begin(node.as_ref()).unwrap() else {
            panic!("expected the selected login")
        };
        assert_eq!(details.account.name, "work");
        assert_eq!(details.others.len(), 1);
        assert_eq!(details.others[0].name, "home");
        assert!(delivery::open_as_node(&[3; delivery::KEY], &details.others[0].sealed).is_ok());
        let Some(crate::Said::Begin(retry)) = draft.begin(node.as_ref()).unwrap() else {
            panic!("a failed send must not discard either login");
        };
        assert_eq!(retry.account.name, "work");
        assert_eq!(retry.others[0].name, "home");
        assert!(delivery::open_as_node(&[3; delivery::KEY], &retry.account.sealed).is_ok());
    }

    #[test]
    fn removing_a_comparison_login_also_removes_its_choices() {
        let mut draft = Preparation::default();
        let model = choice("home", "one");
        draft
            .checked(model.login.clone(), Ok(Outcome::Ready(checked())))
            .unwrap();
        assert_eq!(draft.remove(&model.login), Some(Vec::new()));
        assert!(draft.confirm("pond", "Ada", model).is_err());
    }

    #[test]
    fn checking_the_same_name_again_invalidates_a_previous_selection() {
        let mut draft = Preparation::default();
        let model = choice("home", "one");
        draft
            .checked(model.login.clone(), Ok(Outcome::Ready(checked())))
            .unwrap();
        let rows = draft
            .checked(model.login.clone(), Err("Sign-in refused".into()))
            .unwrap();
        assert_eq!(rows.len(), 1);
        assert!(!rows[0].offers(&model));
        assert!(draft.confirm("pond", "Ada", model).is_err());
    }

    #[test]
    fn limited_logins_give_a_time_if_the_provider_supplied_one() {
        let limited = |until| Outcome::Limited { until }.ready().err().unwrap();
        assert!(limited(Some(60_000)).contains("1970-01-01 00:01:00 UTC"));
        assert!(limited(None).contains("no known reset time"));
        assert!(limited(Some(u64::MAX)).contains("no known reset time"));
    }

    #[test]
    fn both_openai_catalogs_offer_the_returned_model_ids() {
        let plan = br#"{"models":[{"slug":"one","display_name":"One"}]}"#;
        let api = br#"{"data":[{"id":"one"}]}"#;
        for body in [plan.as_slice(), api.as_slice()] {
            let models = read_models(Wire::OpenAi, 200, body).unwrap();
            assert_eq!(models[0].id, "one");
        }
    }

    #[test]
    fn an_empty_or_refused_catalog_offers_no_choice() {
        assert!(read_models(Wire::OpenAi, 200, br#"{"models":[]}"#).is_err());
        assert!(read_models(Wire::Anthropic, 401, b"not signed in").is_err());
        assert!(read_models(Wire::OpenAi, 200, b"not a list").is_err());
    }
}
