//! What Start seeds a new network with, as the release channel's programs pack carries it in
//! `onboarding/`: the team, each member's prompt, rooms and conversations, the room the first
//! member greets in, the other rooms Start opens, and the tools each member gets on this computer.

use noded_client::wire::OnboardingFile;
use serde::Deserialize;

const FILE: &str = "onboarding.toml";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Onboarding {
    pub room: String,
    pub rooms: Vec<String>,
    pub max_tokens: u32,
    pub members: Vec<Seeded>,
    pub tools: Vec<(String, String)>,
}

/// A member as the onboarding seeds it: its name, what it does, its prompt, its rooms and whether it keeps a single conversation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seeded {
    pub name: String,
    pub about: String,
    pub prompt: String,
    pub listen: Vec<String>,
    pub single_conversation: bool,
}

#[derive(Deserialize)]
struct Manifest {
    room: String,
    #[serde(default)]
    rooms: Vec<String>,
    max_tokens: u32,
    members: Vec<Member>,
    workspace: Workspace,
}

#[derive(Deserialize)]
struct Member {
    name: String,
    about: String,
    prompt: String,
    #[serde(default)]
    listen: Vec<String>,
    #[serde(default)]
    single_conversation: bool,
}

#[derive(Deserialize)]
struct Workspace {
    tools: String,
}

impl Onboarding {
    pub fn read(files: &[OnboardingFile]) -> Result<Onboarding, String> {
        let text = |path: &str| -> Result<String, String> {
            let file = (files.iter().find(|file| file.path == path)).ok_or_else(|| {
                format!("The release channel's programs carry no onboarding {path}.")
            })?;
            String::from_utf8(file.bytes.clone())
                .map_err(|_| format!("The onboarding file {path} is not UTF-8."))
        };
        let manifest: Manifest = toml::from_str(&text(FILE)?)
            .map_err(|error| format!("The onboarding's {FILE} does not read: {error}"))?;
        let mut members = Vec::new();
        for member in manifest.members {
            let prompt = text(&member.prompt)?;
            members.push(Seeded {
                name: member.name,
                about: member.about,
                prompt,
                listen: member.listen,
                single_conversation: member.single_conversation,
            });
        }
        let folder = format!("{}/", manifest.workspace.tools);
        let mut tools = Vec::new();
        for file in files {
            let Some(name) = file.path.strip_prefix(&folder) else {
                continue;
            };
            let Some(tool) = name.strip_suffix(".toml") else {
                continue;
            };
            tools.push((tool.to_owned(), text(&file.path)?));
        }
        Ok(Onboarding {
            room: manifest.room,
            rooms: manifest.rooms,
            max_tokens: manifest.max_tokens,
            members,
            tools,
        })
    }

    pub fn names(&self) -> Vec<&str> {
        self.members
            .iter()
            .map(|member| member.name.as_str())
            .collect()
    }
}

#[cfg(test)]
pub fn seeded() -> Onboarding {
    Onboarding::read(&packed()).unwrap()
}

#[cfg(test)]
fn packed() -> Vec<OnboardingFile> {
    let file = |path: &str, text: &str| OnboardingFile {
        path: path.to_owned(),
        bytes: text.as_bytes().to_vec(),
    };
    let manifest = "room = \"founders\"\nrooms = [\"qa\"]\nmax_tokens = 32000\n\n[[members]]\nname = \"chief\"\nabout = \"The one you talk to.\"\nprompt = \"agents/chief.md\"\nlisten = [\"founders\"]\nsingle_conversation = true\n\n[[members]]\nname = \"tech\"\nabout = \"Does the work.\"\nprompt = \"agents/tech.md\"\n\n[[members]]\nname = \"reviewer\"\nabout = \"Reads each change.\"\nprompt = \"agents/reviewer.md\"\n\n[workspace]\ntools = \"tools\"\n";
    vec![
        file("agents/chief.md", "You are chief.\n"),
        file("agents/reviewer.md", "You are reviewer.\n"),
        file("agents/tech.md", "You are tech.\n"),
        file(FILE, manifest),
        file("tools/bash.toml", "name = \"bash\"\n"),
        file("tools/write.toml", "name = \"write\"\n"),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_onboarding_reads_its_members_in_order_with_their_prompts_rooms_and_conversations() {
        let onboarding = seeded();
        assert_eq!(onboarding.names(), ["chief", "tech", "reviewer"]);
        assert_eq!(onboarding.members[0].prompt, "You are chief.\n");
        assert_eq!(onboarding.members[0].about, "The one you talk to.");
        assert_eq!(onboarding.members[0].listen, ["founders"]);
        assert!(onboarding.members[1].listen.is_empty());
        assert!(onboarding.members[0].single_conversation);
        assert!(!onboarding.members[1].single_conversation);
        assert_eq!(onboarding.room, "founders");
        assert_eq!(onboarding.rooms, ["qa"]);
    }

    #[test]
    fn each_toml_in_the_tools_folder_is_a_local_tool_by_its_name() {
        let tools: Vec<String> = (seeded().tools.into_iter()).map(|(name, _)| name).collect();
        assert_eq!(tools, ["bash", "write"]);
    }

    #[test]
    fn a_member_whose_prompt_is_not_packed_is_refused_by_its_path() {
        let mut files = packed();
        files.retain(|file| file.path != "agents/tech.md");
        let refused = Onboarding::read(&files).unwrap_err();
        assert!(refused.contains("agents/tech.md"));
        assert!(Onboarding::read(&[]).unwrap_err().contains(FILE));
    }
}
