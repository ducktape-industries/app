//! The agent each network's new quickchats open with, kept in prefs.json (`quickchat_agent`),
//! and which agents of a network answer an account, as Settings offers them to choose.

use super::prefs::{edit_prefs, read_prefs};
use identity::{Account, Category, Control, Life, Ownership, Party};

/// One network's quickchat agent, by account number.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChosenAgent {
    pub chain: String,
    pub agent: u64,
}

/// Every network's quickchat agent, one entry per network chosen on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct QuickchatAgents {
    pub networks: Vec<ChosenAgent>,
}

impl QuickchatAgents {
    pub fn of(&self, chain: &str) -> Option<u64> {
        self.networks
            .iter()
            .find(|network| network.chain == chain)
            .map(|network| network.agent)
    }

    pub fn chosen(&self, chain: &str, agent: u64) -> Self {
        let mut networks: Vec<ChosenAgent> = (self.networks.iter())
            .filter(|network| network.chain != chain)
            .cloned()
            .collect();
        networks.push(ChosenAgent {
            chain: chain.to_owned(),
            agent,
        });
        Self { networks }
    }
}

/// An agent that answers the account, as the choice names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnsweringAgent {
    pub number: u64,
    pub name: String,
}

pub fn answering(
    accounts: &[Account],
    narrowed: &[(u64, Ownership)],
    reader: u64,
) -> Vec<AnsweringAgent> {
    accounts
        .iter()
        .filter(|account| answers(account, narrowed, reader))
        .map(|account| AnsweringAgent {
            number: account.number,
            name: account.card.name.clone(),
        })
        .collect()
}

fn answers(account: &Account, narrowed: &[(u64, Ownership)], reader: u64) -> bool {
    let Control::Program {
        manager,
        category: Category::Agent,
        life: Life::Active { .. },
        ..
    } = &account.control
    else {
        return false;
    };
    if *manager == reader {
        return true;
    }
    let ownership = (narrowed.iter())
        .find(|(number, _)| *number == account.number)
        .map(|(_, ownership)| ownership);
    match ownership {
        None | Some(Ownership::Anyone) => true,
        Some(Ownership::Owner) => false,
        Some(Ownership::Listed(listed)) => listed.contains(&Party::Account(reader)),
    }
}

pub fn load_quickchat_agents() -> QuickchatAgents {
    agents_of(&read_prefs().unwrap_or_default())
}

pub fn save_quickchat_agents(agents: &QuickchatAgents) -> bool {
    edit_prefs(|prefs| prefs["quickchat_agent"] = json_of(agents))
}

fn agents_of(prefs: &serde_json::Value) -> QuickchatAgents {
    let networks = prefs["quickchat_agent"]
        .as_array()
        .map(|list| list.iter().filter_map(chosen_of_json).collect())
        .unwrap_or_default();
    QuickchatAgents { networks }
}

fn chosen_of_json(value: &serde_json::Value) -> Option<ChosenAgent> {
    Some(ChosenAgent {
        chain: value.get("chain")?.as_str()?.to_owned(),
        agent: value.get("agent")?.as_u64()?,
    })
}

fn json_of(agents: &QuickchatAgents) -> serde_json::Value {
    let chosen =
        |network: &ChosenAgent| serde_json::json!({"chain": network.chain, "agent": network.agent});
    serde_json::Value::Array(agents.networks.iter().map(chosen).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use identity::Card;

    fn account(number: u64, control: Control) -> Account {
        Account {
            number,
            card: Card {
                avatar: None,
                bio: None,
                name: format!("agent{number}"),
                updated_at: 0,
            },
            control,
        }
    }

    fn agent(number: u64, manager: u64, life: Life) -> Account {
        account(
            number,
            Control::Program {
                manager,
                category: Category::Agent,
                life,
                script: None,
            },
        )
    }

    fn active() -> Life {
        Life::Active { keys: Vec::new() }
    }

    #[test]
    fn an_agent_answers_its_manager_and_whom_its_ownership_lets_in() {
        let accounts = [
            account(15, Control::User { keys: Vec::new() }),
            agent(21, 17, active()),
            agent(22, 15, active()),
            agent(23, 17, active()),
            agent(24, 17, active()),
            agent(25, 17, Life::Suspended { keys: Vec::new() }),
            agent(26, 17, active()),
        ];
        let narrowed = [
            (22, Ownership::Owner),
            (23, Ownership::Owner),
            (24, Ownership::Listed(vec![Party::Account(15)])),
            (26, Ownership::Listed(vec![Party::Account(18)])),
        ];
        let numbers: Vec<u64> = answering(&accounts, &narrowed, 15)
            .iter()
            .map(|agent| agent.number)
            .collect();
        assert_eq!(numbers, [21, 22, 24]);
        assert_eq!(answering(&accounts, &narrowed, 15)[0].name, "agent21");
    }

    #[test]
    fn choosing_on_one_network_keeps_the_others_and_replaces_its_own() {
        let agents = QuickchatAgents::default()
            .chosen("a", 21)
            .chosen("b", 40)
            .chosen("a", 17);
        assert_eq!(agents.of("a"), Some(17));
        assert_eq!(agents.of("b"), Some(40));
        assert_eq!(agents.of("c"), None);
        assert_eq!(agents.networks.len(), 2);
    }

    #[test]
    fn the_choice_reads_back_as_saved_and_an_unreadable_entry_is_dropped() {
        let agents = QuickchatAgents::default().chosen("quickchat-a", 21);
        assert!(save_quickchat_agents(&agents));
        assert_eq!(load_quickchat_agents(), agents);
        let prefs = serde_json::json!({"quickchat_agent": [
            {"chain": "x", "agent": 21},
            {"chain": "y"},
            7,
        ]});
        assert_eq!(agents_of(&prefs).networks.len(), 1);
        assert_eq!(agents_of(&prefs).of("x"), Some(21));
    }
}
