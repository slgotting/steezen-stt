use crate::audio::{WHISPER_RATE, read_wav, resample};
use crate::settings::{Provider, Settings};
use crate::latency::Latency;
use crate::transcribe::{LocalEngine, Notice, Notify, local_models, plan, race, real_runner};
use std::sync::Arc;

const USAGE: &str = "usage: steezen-stt transcribe <file.wav> [--prompt <words>] [--local] [--emoji]\n       steezen-stt emoji [text]\nTranscribes a 16-bit PCM WAV and prints the text: the main service chosen in Settings first. The fallback chosen in Settings (another online service, or a local whisper.cpp model from your fallback list or the best downloaded one) starts at once if the main service fails, or alongside it when it is unusually slow for the clip length; the first good result wins. The service used is printed to stderr as \"transcribed by: …\".\n--local skips the online services and uses only the downloaded whisper.cpp models.\n--emoji turns spoken emoji names from Settings → Emoji into emoji (\"fire emoji\" → 🔥).";

pub fn transcribe(args: &[String]) -> i32 {
    let (mut file, mut prompt, mut local, mut emoji) = (None, None, false, false);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--prompt" => prompt = it.next().cloned(),
            "--local" => local = true,
            "--emoji" => emoji = true,
            "-h" | "--help" => {
                println!("{USAGE}");
                return 0;
            }
            _ if file.is_none() => file = Some(a.clone()),
            _ => {
                eprintln!("{USAGE}");
                return 2;
            }
        }
    }
    let Some(file) = file else {
        eprintln!("{USAGE}");
        return 2;
    };
    let mut settings = Settings::load();
    if local {
        settings.provider = Provider::Local;
        if local_models(&settings).is_empty() {
            eprintln!("No local model is downloaded. Download one in Settings → Transcription.");
            return 1;
        }
    }
    if let Some(p) = prompt.filter(|p| !p.trim().is_empty()) {
        settings.prompt = [settings.prompt.trim(), p.trim()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ");
    }
    let result = std::fs::read(&file)
        .map_err(|e| format!("cannot read {file}: {e}"))
        .and_then(|bytes| read_wav(&bytes))
        .and_then(|(samples, rate)| {
            let samples: Arc<[f32]> = resample(&samples, rate, WHISPER_RATE).into();
            let secs = samples.len() as f64 / WHISPER_RATE as f64;
            let (remote, local) = plan(&settings);
            let notify: Notify = Arc::new(|n: Notice| eprintln!("{}", n.text().1));
            let r = race(remote, local, secs, real_runner(samples, Arc::new(LocalEngine::default())), Arc::new(Latency::load()), notify);
            for a in r.attempts.iter().filter(|a| a.result.is_err()) {
                eprintln!("{} ({}) failed: {}", a.provider.info().label, a.model, a.result.as_ref().err().map_or("", |e| e));
            }
            let winner = r.winner.map(|i| &r.attempts[i]).ok_or_else(|| if r.attempts.is_empty() { "nothing to try".to_string() } else { "every transcription attempt failed".to_string() })?;
            let timing = winner.timing.map_or(String::new(), |t| format!(", sent in {} ms, reply after {} ms", t.send_ms, t.wait_ms));
            eprintln!("transcribed by: {} ({}){timing}", winner.provider.info().label, winner.model);
            winner.result.clone()
        });
    match result {
        Ok(text) => {
            let text = if emoji { steezen_core::emoji::replace(&text, &settings.emoji).0 } else { text };
            println!("{text}");
            0
        }
        Err(e) => {
            eprintln!("{e}");
            1
        }
    }
}

pub fn emoji(args: &[String]) -> i32 {
    let settings = Settings::load();
    let rules: Vec<_> = settings.emoji.iter().filter(|r| settings.emoji_enabled && r.enabled).cloned().collect();
    match args.join(" ").trim() {
        "-h" | "--help" => println!("usage: steezen-stt emoji [text]\nWith text: prints it with spoken emoji names replaced (\"fire emoji\" → 🔥). Without: prints the enabled emoji from Settings → Emoji as JSON."),
        "" => println!("{}", serde_json::to_string(&rules).unwrap_or_default()),
        text => println!("{}", steezen_core::emoji::replace(text, &rules).0),
    }
    0
}

pub fn correct(args: &[String]) -> i32 {
    let s = Settings::load();
    let cache = steezen_core::corrector::Cache::load(std::env::temp_dir().join("steezen-stt-correct-cache.json"));
    print_result(steezen_core::corrector::correct(&args.join(" "), &s.dictionary, &s.typesafe_key(), &s.corrector_model, &cache, &reqwest::blocking::Client::new()).map(|(t, _)| t))
}

pub fn clean_notes(args: &[String]) -> i32 {
    let list = match args.first().map(std::fs::read_to_string) {
        Some(Ok(t)) => t,
        _ => {
            eprintln!("usage: steezen-stt clean-notes <notes.md>");
            return 2;
        }
    };
    print_result(steezen_core::formatter::clean_notes(&list, &Settings::load(), &reqwest::blocking::Client::new()))
}

fn print_result(result: Result<String, String>) -> i32 {
    match result {
        Ok(text) => {
            println!("{text}");
            0
        }
        Err(e) => {
            eprintln!("{e}");
            1
        }
    }
}
