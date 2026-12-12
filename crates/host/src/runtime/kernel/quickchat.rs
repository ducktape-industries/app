//! `host.quickchat_agents` and `host.choose_quickchat_agent`: the agent each network's new
//! quickchats open with and the agents offered for it, as that network's `Seats` publishes them
//! from `Prefs` and `Account`; a choice goes back to its `Seats` as `Intent::ChooseQuickchatAgent`.
use super::*;

type Watch = tokio::sync::watch::Sender<methods::QuickchatAgents>;

fn published() -> std::sync::MutexGuard<'static, HashMap<String, Watch>> {
    static PUBLISHED: OnceLock<Mutex<HashMap<String, Watch>>> = OnceLock::new();
    PUBLISHED
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub fn agents_of(
    chosen: Option<u64>,
    answering: &[crate::backend::AnsweringAgent],
) -> methods::QuickchatAgents {
    let answering = (answering.iter())
        .map(|agent| methods::QuickchatAgent {
            number: agent.number,
            name: agent.name.clone(),
        })
        .collect();
    methods::QuickchatAgents { chosen, answering }
}

pub fn publish(chain: &str, agents: methods::QuickchatAgents) {
    crate::runtime::kernel::slot::watch(&mut published(), chain).send_if_modified(|now| {
        let moved = *now != agents;
        *now = agents;
        moved
    });
}

pub(super) fn follow(view: &mut View, id: u64) {
    let mut heard =
        crate::runtime::kernel::slot::watch(&mut published(), &view.connection.chain).subscribe();
    spawn_host_subscription(view, id, move |mut items| async move {
        loop {
            let now = heard.borrow_and_update().clone();
            if !items.send(Ok(methods::encode(&now))).await {
                return;
            }
            if heard.changed().await.is_err() {
                return;
            }
        }
    });
}

pub(super) fn choose(view: &mut View, id: u64, payload: &[u8]) {
    let agent = match methods::HostChooseQuickchatAgent::decode_request(payload) {
        Ok(agent) => agent,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    let offered = crate::runtime::kernel::slot::watch(&mut published(), &view.connection.chain)
        .borrow()
        .answering
        .iter()
        .any(|offered| offered.number == agent);
    if !offered {
        let error = format!("account {agent} is not an agent this session's account may ask");
        return view.refuse(id, refusal::MALFORMED_REQUEST, error);
    }
    let chain = view.connection.chain.clone();
    view.intents
        .push(Intent::ChooseQuickchatAgent(chain, agent));
    view.reply(id, Ok(methods::HostChooseQuickchatAgent::encode_reply(&())));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refused(view: &mut View) -> Option<String> {
        match view.pending.pop() {
            Some(wire::Event::Response {
                result: Err(refusal),
                ..
            }) => Some(refusal.code),
            _ => None,
        }
    }

    fn ada() -> crate::backend::AnsweringAgent {
        crate::backend::AnsweringAgent {
            number: 67,
            name: "ada".into(),
        }
    }

    #[test]
    fn a_choice_is_taken_only_of_an_offered_agent_and_names_the_views_network() {
        let mut view = crate::runtime::kernel::tests::view();
        view.connection.chain = "quickchat-choose-net".into();
        publish("quickchat-choose-net", agents_of(Some(21), &[ada()]));
        let choose = |id: u64, payload: Vec<u8>| wire::Request {
            id,
            kind: "host.choose_quickchat_agent".into(),
            payload,
        };
        let agent = |number: u64| methods::HostChooseQuickchatAgent::encode_request(&number);
        view.answer(choose(1, agent(99)), &None);
        assert_eq!(
            refused(&mut view).as_deref(),
            Some(refusal::MALFORMED_REQUEST)
        );
        view.answer(choose(2, vec![1]), &None);
        assert_eq!(
            refused(&mut view).as_deref(),
            Some(refusal::MALFORMED_REQUEST)
        );
        assert!(view.intents.is_empty(), "nothing chosen yet");
        view.answer(choose(3, agent(67)), &None);
        assert!(matches!(
            view.pending.pop(),
            Some(wire::Event::Response {
                result: Ok(_),
                done: true,
                ..
            })
        ));
        assert_eq!(
            view.intents,
            [Intent::ChooseQuickchatAgent(
                "quickchat-choose-net".into(),
                67
            )]
        );
    }

    #[test]
    fn a_network_is_told_its_agents_once_per_change_and_another_network_nothing() {
        let chain = "quickchat-publish-net";
        let mut heard = crate::runtime::kernel::slot::watch(&mut published(), chain).subscribe();
        assert_eq!(
            *heard.borrow_and_update(),
            methods::QuickchatAgents::default()
        );
        publish(chain, agents_of(Some(67), &[ada()]));
        assert!(heard.has_changed().unwrap());
        let told = heard.borrow_and_update().clone();
        assert_eq!(told.chosen, Some(67));
        assert_eq!(
            told.answering,
            [methods::QuickchatAgent {
                number: 67,
                name: "ada".into()
            }]
        );
        publish(chain, agents_of(Some(67), &[ada()]));
        assert!(
            !heard.has_changed().unwrap(),
            "the same agents again moved nothing"
        );
        let other = crate::runtime::kernel::slot::watch(&mut published(), "quickchat-other-net")
            .borrow()
            .clone();
        assert_eq!(other, methods::QuickchatAgents::default());
    }
}
