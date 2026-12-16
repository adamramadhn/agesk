//! Built-in persona templates of the new-agent wizard.

use agesk_protocol::PersonaTemplate;

const TEMPLATES: &[(&str, &str, &str)] = &[
    (
        "blank",
        "Blank",
        "# {name}\n\nDescribe this agent's role here.\n",
    ),
    (
        "assistant",
        "Assistant",
        "# {name}\n\nYou are {name}, a careful assistant.\n\n## How you work\n\n- Ask when a request is ambiguous.\n- Keep answers short and concrete.\n- Say what you did and what you did not do.\n",
    ),
    (
        "researcher",
        "Researcher",
        "# {name}\n\nYou research questions and report what you found, with sources.\n\n## Rules\n\n- Cite every claim.\n- Separate facts from guesses.\n- End with open questions.\n",
    ),
    (
        "coder",
        "Coder",
        "# {name}\n\nYou work on this project's code.\n\n## Rules\n\n- Read before you edit.\n- Run the project's checks before saying a change is done.\n- Keep changes small and explain them.\n",
    ),
];

pub fn persona_templates() -> Vec<PersonaTemplate> {
    TEMPLATES
        .iter()
        .map(|(id, name, text)| PersonaTemplate {
            id: (*id).into(),
            name: (*name).into(),
            text: (*text).into(),
        })
        .collect()
}

/// The persona text for a wizard choice: a template id, or literal text, or the blank one.
pub(crate) fn persona_text(choice: Option<&str>, agent_name: &str) -> String {
    let text = match choice {
        None => TEMPLATES[0].2.to_owned(),
        Some(c) => match TEMPLATES.iter().find(|t| t.0 == c) {
            Some(t) => t.2.to_owned(),
            None => c.to_owned(),
        },
    };
    text.replace("{name}", agent_name)
}
