//! The model providers a node takes accounts of, and the ways an account of each is added: a plan
//! signed in to in the browser, or an API key.

use view_wire::methods::ModelPlan;

use crate::sign_in::Wire;

/// A provider whose accounts the node takes, and the ways one is added.
#[derive(Debug, PartialEq, Eq)]
pub struct Provider {
    pub id: &'static str,
    pub name: &'static str,
    pub company: &'static str,
    pub ways: &'static [Way],
}

/// A way an account is added.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// A plan, signed in to in the browser.
    Plan(ModelPlan),
    /// An API key, called at its wire's base.
    Key(Wire),
}

pub static PROVIDERS: [Provider; 3] = [
    Provider {
        id: "anthropic",
        name: "Claude",
        company: "Anthropic",
        ways: &[Way::Plan(ModelPlan::Claude), Way::Key(Wire::Anthropic)],
    },
    Provider {
        id: "openai",
        name: "ChatGPT",
        company: "OpenAI",
        ways: &[Way::Plan(ModelPlan::ChatGpt), Way::Key(Wire::OpenAi)],
    },
    Provider {
        id: "google",
        name: "Gemini",
        company: "Google",
        ways: &[Way::Key(Wire::Google), Way::Plan(ModelPlan::GoogleAiUltra)],
    },
];

pub fn provider_named(id: &str) -> Option<&'static Provider> {
    PROVIDERS.iter().find(|provider| provider.id == id)
}

impl Provider {
    pub fn plan(&self) -> Option<ModelPlan> {
        self.ways.iter().find_map(|way| match way {
            Way::Plan(plan) => Some(*plan),
            Way::Key(_) => None,
        })
    }

    pub fn wire(&self) -> Option<Wire> {
        self.ways.iter().find_map(|way| match way {
            Way::Key(wire) => Some(*wire),
            Way::Plan(_) => None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_provider_is_found_by_its_id_with_its_plan_and_its_wire() {
        let claude = provider_named("anthropic").unwrap();
        assert_eq!(claude.plan(), Some(ModelPlan::Claude));
        assert_eq!(claude.wire(), Some(Wire::Anthropic));
        let chatgpt = provider_named("openai").unwrap();
        assert_eq!(chatgpt.plan(), Some(ModelPlan::ChatGpt));
        assert_eq!(chatgpt.wire(), Some(Wire::OpenAi));
        let gemini = provider_named("google").unwrap();
        assert_eq!(gemini.plan(), Some(ModelPlan::GoogleAiUltra));
        assert_eq!(gemini.wire(), Some(Wire::Google));
        assert_eq!(provider_named("Claude"), None);
    }
}
