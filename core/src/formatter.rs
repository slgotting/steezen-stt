use crate::corrector;
use crate::settings::{Alternative, DictRule, Settings};
use regex::Regex;
use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::LazyLock;
use std::time::Duration;

const EDGE_SENTENCES: usize = 2;
const MESSAGES_URL: &str = "https://api.anthropic.com/v1/messages";
const MODELS_URL: &str = "https://api.anthropic.com/v1/models?limit=1000";
const API_VERSION: &str = "2026-10-21";
const FALLBACK_BETA: &str = "server-side-fallback-2026-07-01";
const FALLBACK_MODELS: &[&str] = &["claude-opus-5-5", "claude-sonnet-5-5"];
pub const DEFAULT_MODEL: &str = "claude-haiku-5-5";
pub const NO_KEY: &str = "Needs an Anthropic API key (Settings → Formatting, or $ANTHROPIC_API_KEY)";
const QUESTION: &str = "`start` holds the first sentences and `end` the last sentences of a speech-to-text dictation. Is the speaker telling the dictation app itself to format, clean up or organise this very dictation (e.g. \"put this in markdown\", \"clean this up\"), as opposed to formatting being part of what they are dictating (e.g. asking a colleague to format a report or a date)?";

const DESCRIBE_PROMPT: &str = "You write entries for a speech-to-text correction dictionary. A classifier reads each entry to decide, from the surrounding sentence, whether a transcribed word should be replaced by the correct word. You get the correct word, the words speech recognition mishears it as (may be empty), the user's notes (may be empty; they say which sense of the word is meant) and project_docs (may be empty). When project_docs is given, the word is the name of the user's own project: write meaning and context from those docs (what it is and what it does, in the user's voice, e.g. \"my ...\"), never from general knowledge of similar-sounding things. Reply with a JSON object: \"meaning\": one line saying what the correct word refers to and how a speaker would use it, e.g. \"Anthropic's AI assistant, which the speaker asks, tells or uses to write, fix or analyze things\"; \"triggers\": 2-5 more words, spellings or short phrases speech recognition is likely to write instead of the correct word, not repeating the given ones (think about how the word sounds aloud, including how people actually pronounce abbreviations, and about real words that sound alike), each different from the correct word ignoring case; only sound-alikes, never synonyms, expansions or the full form of an abbreviation; \"alternatives\": for each given or new misheard word that is a real word or name with its own legitimate meaning, {\"word\", \"meaning\"} describing those meanings in one line; \"context\": one or two sentences contrasting the correct word with the alternatives so they can be told apart.";

#[derive(Default, Serialize, Deserialize)]
pub struct ModelList {
    pub fetched: i64,
    pub models: Vec<String>,
    #[serde(skip)]
    pub error: Option<String>,
}

impl ModelList {
    fn path() -> std::path::PathBuf {
        crate::settings::cache_dir().join("format-models.json")
    }

    pub fn load() -> Self {
        std::fs::read_to_string(Self::path()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }

    pub fn save(&self) {
        if let Ok(bytes) = serde_json::to_vec(self) {
            let _ = crate::settings::write_private(&Self::path(), &bytes);
        }
    }
}

pub fn list_models(key: &str, http: &Client) -> Result<Vec<String>, String> {
    if key.is_empty() {
        return Err("add an Anthropic API key to list models".into());
    }
    let body: Value = http.get(MODELS_URL).timeout(Duration::from_secs(15)).header("x-api-key", key).header("anthropic-version", API_VERSION).send().and_then(|r| r.error_for_status()).and_then(|r| r.json()).map_err(|e| e.to_string())?;
    let mut models: Vec<String> = body["data"].as_array().into_iter().flatten().filter_map(|m| m["id"].as_str()).filter(|id| id.starts_with("claude-")).map(String::from).collect();
    models.sort();
    if models.is_empty() { Err("Anthropic returned no models".into()) } else { Ok(models) }
}

#[derive(Debug, Deserialize)]
pub struct Description {
    #[serde(default)]
    triggers: Vec<String>,
    meaning: String,
    #[serde(default)]
    alternatives: Vec<Alternative>,
    #[serde(default)]
    context: String,
    #[serde(skip)]
    pub source: Option<String>,
}

impl Description {
    pub fn apply(self, rule: &mut DictRule) {
        let same = |a: &str, b: &str| a.trim().eq_ignore_ascii_case(b.trim());
        let mut triggers = rule.trigger_list();
        for t in self.triggers.iter().map(|t| t.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase()).filter(|t| !t.is_empty() && !same(t, &rule.word)) {
            if !triggers.iter().any(|e| same(e, &t)) {
                triggers.push(t);
            }
        }
        rule.triggers = triggers.join(", ");
        rule.meaning = self.meaning;
        rule.alternatives = self.alternatives.into_iter().filter(|a| triggers.iter().any(|t| same(t, &a.word))).collect();
        rule.context = self.context;
    }
}

pub const DEFAULT_PROMPT: &str = "You clean up dictated speech-to-text transcripts. Rewrite the transcript as well-organised Markdown: a short heading wherever the topic changes, bullet or numbered lists for lists and steps, paragraphs for prose. Keep the speaker's meaning, wording and every detail. Remove filler words, false starts and repetition; fix punctuation and obvious transcription errors. If the speaker gives instructions about how to format or clean up this text, follow them and leave the instructions themselves out. Output only the result, with no preamble and no code fences around it.";

static ASKED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(format|markdown|mark down|clean|tidy|bullet|organi[sz]e|structure|rewrite|polish|pretty|neat|heading|document)").unwrap()
});

fn edges(text: &str) -> (String, String) {
    let spans = corrector::sentence_spans(text);
    if spans.len() <= 2 * EDGE_SENTENCES {
        return (text.trim().to_string(), String::new());
    }
    let join = |part: &[(usize, usize)]| part.iter().map(|&(s, e)| text[s..e].trim()).collect::<Vec<_>>().join(" ");
    (join(&spans[..EDGE_SENTENCES]), join(&spans[spans.len() - EDGE_SENTENCES..]))
}

fn request(model: &str, system: &str, user: &str, schema: Option<Value>) -> Value {
    let mut body = json!({"model": model, "max_tokens": 16000, "system": system, "messages": [{"role": "user", "content": user}]});
    if let Some(schema) = schema {
        body["output_config"] = json!({"format": {"type": "json_schema", "schema": schema}});
    }
    if FALLBACK_MODELS.contains(&model) {
        body["fallbacks"] = json!("default");
    }
    body
}

fn reply_text(body: &Value) -> Result<String, String> {
    let stop = body["stop_reason"].as_str().unwrap_or_default();
    if stop != "end_turn" {
        return Err(format!("Claude stopped with {stop}{}", body["stop_details"]["category"].as_str().map(|c| format!(" ({c})")).unwrap_or_default()));
    }
    let text: String = body["content"].as_array().into_iter().flatten().filter(|b| b["type"] == "text").filter_map(|b| b["text"].as_str()).collect();
    Some(text.trim().to_string()).filter(|t| !t.is_empty()).ok_or_else(|| "Claude returned no text".into())
}

fn chat(http: &Client, key: &str, model: &str, system: &str, user: &str, schema: Option<Value>) -> Result<String, String> {
    let mut req = http.post(MESSAGES_URL).header("x-api-key", key).header("anthropic-version", API_VERSION).json(&request(model, system, user, schema)).timeout(Duration::from_secs(90));
    if FALLBACK_MODELS.contains(&model) {
        req = req.header("anthropic-beta", FALLBACK_BETA);
    }
    let resp = req.send().map_err(|e| format!("Claude request failed: {e}"))?;
    let status = resp.status();
    let body: Value = resp.json().map_err(|e| format!("Claude returned an unreadable response: {e}"))?;
    if !status.is_success() {
        return Err(format!("Claude error {}: {}", status.as_u16(), body["error"]["message"].as_str().unwrap_or_default()));
    }
    reply_text(&body)
}

pub fn wanted(text: &str, force: bool, s: &Settings, http: &Client) -> Result<(bool, String), String> {
    if force {
        return Ok((true, "You used the format hotkey".into()));
    }
    if s.format_always {
        return Ok((true, "\"Format every transcript\" is on".into()));
    }
    if !s.format_voice {
        return Ok((false, String::new()));
    }
    let (start, end) = edges(text);
    if !ASKED.is_match(&start) && !ASKED.is_match(&end) {
        return Ok((false, String::new()));
    }
    let claude = s.anthropic_key();
    if claude.is_empty() {
        return Ok((false, "You may have asked for formatting, but there is no Anthropic API key to format with".into()));
    }
    let jev = s.typesafe_key();
    if jev.is_empty() {
        let answer = chat(http, &claude, &s.format_model, "Answer with exactly one word: yes or no.", &format!("{QUESTION}\n\nstart: {start}\nend: {end}"), None)?;
        let yes = answer.to_lowercase().starts_with("yes");
        return Ok((yes, format!("{} answered {}", s.format_model, if yes { "yes" } else { "no" })));
    }
    let question = json!({"q": {"type": "choice", "instructions": QUESTION, "criteria": {
        "yes": "An instruction to the dictation app to format or clean up this dictation",
        "no": "No such instruction; any mention of formatting is part of the dictated content",
    }}});
    let resp = corrector::post(http, &jev, &json!({"model": s.corrector_model, "state": {"start": start, "end": end}, "questions": question}))?;
    let p = resp["answers"]["q"]["probabilities"]["yes"].as_f64().unwrap_or(0.0);
    let yes = resp["answers"]["q"]["choice"].as_str() == Some("yes");
    Ok((yes, format!("Jev: {:.0}% that you asked for formatting", p * 100.0)))
}

pub fn format(text: &str, s: &Settings, http: &Client) -> Result<String, String> {
    let key = s.anthropic_key();
    if key.is_empty() {
        return Err(format!("Formatting: {NO_KEY}"));
    }
    let prompt = if s.format_prompt.trim().is_empty() { DEFAULT_PROMPT } else { s.format_prompt.as_str() };
    chat(http, &key, &s.format_model, prompt, text, None)
}

pub const NOTES_PROMPT: &str = "You clean up a list of notes the user dictated one at a time with a speech-to-text app. Each line starting with \"- \" is one recording. The user sometimes forgets the recorder is on, so some recordings are not notes at all: reactions to a game or video they are playing or watching, talk with someone else in the room, muttering, swearing or other chatter not meant for the list. Leave those out entirely. For the real notes: fix transcription errors and punctuation, remove filler words, false starts and repetition, join a note that was split across recordings, and keep every real idea with all its details and the user's own wording. Keep the original order. Output only the cleaned Markdown list, one \"- \" bullet per note (indented sub-bullets when a note has parts), with no heading, preamble or code fences.";

pub fn clean_notes(list: &str, s: &Settings, http: &Client) -> Result<String, String> {
    match s.anthropic_key() {
        key if key.is_empty() => claude_cli(&s.format_model, NOTES_PROMPT, list),
        key => chat(http, &key, &s.format_model, NOTES_PROMPT, list, None),
    }
}

fn claude_cli(model: &str, system: &str, input: &str) -> Result<String, String> {
    use std::io::Write;
    let local = std::env::var_os("HOME").map(|h| std::path::Path::new(&h).join(".local/bin/claude")).filter(|p| p.exists());
    let bin = local.unwrap_or_else(|| "claude".into());
    let mut child = std::process::Command::new(&bin)
        .args(["-p", "--model", model, "--tools", "", "--no-session-persistence", "--strict-mcp-config", "--setting-sources", "", "--system-prompt", system])
        .current_dir(std::env::temp_dir())
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("No Anthropic API key, and the claude command couldn't start: {e}"))?;
    child.stdin.take().unwrap().write_all(input.as_bytes()).map_err(|e| e.to_string())?;
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if !out.status.success() || text.is_empty() {
        return Err(format!("claude -p failed: {}", Some(String::from_utf8_lossy(&out.stderr).trim().to_string()).filter(|e| !e.is_empty()).unwrap_or(text)));
    }
    Ok(text)
}

pub fn describe(rule: &DictRule, project_docs: Option<&str>, key: &str, model: &str, http: &Client) -> Result<Description, String> {
    if key.is_empty() {
        return Err(format!("Generating: {NO_KEY}"));
    }
    let user = json!({"word": rule.word.trim(), "misheard_as": rule.trigger_list(), "notes": rule.meaning.trim(), "project_docs": project_docs.unwrap_or_default()}).to_string();
    let object = |props: Value| json!({"type": "object", "additionalProperties": false, "required": props.as_object().unwrap().keys().collect::<Vec<_>>(), "properties": props});
    let text = json!({"type": "string"});
    let alternative = object(json!({"word": text, "meaning": text}));
    let schema = object(json!({"meaning": text, "triggers": {"type": "array", "items": text}, "alternatives": {"type": "array", "items": alternative}, "context": text}));
    let answer = chat(http, key, model, DESCRIBE_PROMPT, &user, Some(schema))?;
    serde_json::from_str(&answer).map_err(|e| format!("Claude returned an unexpected answer: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edges_take_first_and_last_sentences() {
        let text = "One. Two. Three. Four. Five. Please format this as markdown.";
        assert_eq!(edges(text), ("One. Two.".to_string(), "Five. Please format this as markdown.".to_string()));
        assert_eq!(edges("Short. Text."), ("Short. Text.".to_string(), String::new()));
    }

    #[test]
    fn claude_request_and_reply() {
        let body = request("claude-opus-5-5", "sys", "hi", Some(json!({"type": "object"})));
        assert_eq!(body["system"], "sys");
        assert_eq!(body["messages"][0], json!({"role": "user", "content": "hi"}));
        assert_eq!(body["output_config"]["format"]["type"], "json_schema");
        assert_eq!(body["fallbacks"], "default");
        assert!(request(DEFAULT_MODEL, "s", "u", None).get("fallbacks").is_none());
        let ok = json!({"stop_reason": "end_turn", "content": [{"type": "thinking", "thinking": ""}, {"type": "text", "text": " done "}]});
        assert_eq!(reply_text(&ok).unwrap(), "done");
        let refused = json!({"stop_reason": "refusal", "stop_details": {"category": "cyber"}, "content": []});
        assert_eq!(reply_text(&refused).unwrap_err(), "Claude stopped with refusal (cyber)");
    }

    #[test]
    fn request_in_the_middle_is_not_noticed() {
        let (start, end) = edges("One. Two. Format this nicely. Four. Five.");
        assert!(!ASKED.is_match(&format!("{start} {end}")));
    }

    #[test]
    #[ignore = "calls Claude (and Jev when $TYPESAFE_API_KEY is set) with the saved settings"]
    fn live_classify_and_format() {
        let s = Settings::load();
        let http = Client::new();
        let ramble = "So I went to the store and bought eggs. Then the car broke down on the way home. I called a tow truck. It took an hour. Anyway the eggs survived. Can you clean this up and put it in markdown for me?";
        let plain = "So I went to the store and bought eggs. Then the car broke down. I called a tow truck. It took an hour. Please format the date in the report differently. Anyway the eggs survived.";
        let (yes, why) = wanted(ramble, false, &s, &http).unwrap();
        println!("ramble: {yes} {why}");
        assert!(yes);
        let (no, why) = wanted(plain, false, &s, &http).unwrap();
        println!("plain: {no} {why}");
        assert!(!no);
        let out = format(ramble, &s, &http).unwrap();
        println!("{out}");
        assert!(!out.to_lowercase().contains("markdown for me"));
    }

    #[test]
    #[ignore = "calls Claude with the saved settings"]
    fn live_describe() {
        let s = Settings::load();
        let mut rule = DictRule { word: "env".into(), triggers: "envy".into(), ..DictRule::default() };
        describe(&rule, None, &s.anthropic_key(), &s.format_model, &Client::new()).unwrap().apply(&mut rule);
        println!("{rule:#?}");
        assert!(rule.triggers.starts_with("envy, ") && !rule.meaning.is_empty() && !rule.context.is_empty());
    }
}
