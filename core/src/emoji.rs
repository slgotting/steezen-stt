use regex::Regex;
use serde::{Deserialize, Serialize};

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct EmojiRule {
    pub enabled: bool,
    pub words: String,
    pub emoji: String,
}

impl Default for EmojiRule {
    fn default() -> Self {
        Self { enabled: true, words: String::new(), emoji: String::new() }
    }
}

impl EmojiRule {
    pub fn names(&self) -> Vec<String> {
        self.words.split(',').map(|w| w.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|w| !w.is_empty()).collect()
    }
}

pub fn defaults() -> Vec<EmojiRule> {
    serde_json::from_str(include_str!("../../assets/default_emoji.json")).unwrap_or_default()
}

fn pattern(name: &str) -> String {
    let words = name.split(' ').map(regex::escape).collect::<Vec<_>>().join(r"[\s\-]+");
    format!(r"(?i),?\s*\b{words}[\s,\-]*\b(?:emojis?|emoji's)\b[.,!?;:]*")
}

pub fn replace(text: &str, rules: &[EmojiRule]) -> (String, Vec<String>) {
    let mut names: Vec<(String, &str)> = rules.iter().filter(|r| r.enabled && !r.emoji.trim().is_empty()).flat_map(|r| r.names().into_iter().map(move |n| (n, r.emoji.trim()))).collect();
    names.sort_by_key(|(n, _)| std::cmp::Reverse(n.len()));
    let mut out = text.to_string();
    let mut used = Vec::new();
    for (name, emoji) in names {
        let Ok(re) = Regex::new(&pattern(&name)) else { continue };
        if re.is_match(&out) {
            out = re.replace_all(&out, format!(" {emoji} ")).into_owned();
            used.push(format!("{name} → {emoji}"));
        }
    }
    if used.is_empty() {
        return (text.to_string(), used);
    }
    (out.split_whitespace().collect::<Vec<_>>().join(" "), used)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules() -> Vec<EmojiRule> {
        [("meditating, meditation", "🧘"), ("crying laughing, laughing crying", "😂"), ("laughing", "😆"), ("fire", "🔥")]
            .into_iter()
            .map(|(w, e)| EmojiRule { words: w.into(), emoji: e.into(), ..Default::default() })
            .collect()
    }

    #[test]
    fn replaces_spoken_emoji() {
        assert_eq!(replace("Meditating emoji, Zen, meditating emoji.", &rules()).0, "🧘 Zen 🧘");
        assert_eq!(replace("That was great. Crying-laughing emojis!", &rules()).0, "That was great. 😂");
        assert_eq!(replace("laughing emoji and fire emoji", &rules()).0, "😆 and 🔥");
    }

    #[test]
    fn leaves_plain_words() {
        let text = "I was laughing at the fire, no emoji here";
        assert_eq!(replace(text, &rules()), (text.to_string(), vec![]));
    }

    #[test]
    fn defaults_parse() {
        assert!(defaults().len() > 20);
    }
}
