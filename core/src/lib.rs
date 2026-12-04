pub mod bundle;
pub mod corrector;
pub mod emoji;
pub mod formatter;
pub mod http;
pub mod latency;
pub mod projects;
pub mod settings;
pub mod transcribe;
pub mod wav;

#[cfg(feature = "local")]
pub fn install_logging_hooks() {
    whisper_rs::install_logging_hooks();
}
