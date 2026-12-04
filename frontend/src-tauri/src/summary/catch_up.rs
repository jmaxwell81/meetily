//! "Catch me up": a throwaway summary of the last N seconds of a transcript.
//!
//! Read-only on purpose. It never writes to the database, the recording or the
//! end-of-meeting summary; it only reads settings and one LLM completion. The
//! pure parts (window selection, trimming, prompt) are unit-tested below.

use crate::database::repositories::setting::SettingsRepository;
use crate::state::AppState;
use crate::summary::llm_client::{generate_summary, LLMProvider};
use crate::summary::processor::{clean_llm_markdown_detailed, rough_token_count};
use crate::summary::strata;
use serde::Deserialize;
use tauri::Manager;
use std::sync::Mutex;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

pub const MIN_WINDOW_SECS: f64 = 5.0;
pub const MAX_WINDOW_SECS: f64 = 3600.0;
/// Generation timeout; a stuck local server must produce an error, not a spinner.
const GENERATE_TIMEOUT: Duration = Duration::from_secs(60);
/// Prompt budget for the transcript, in `rough_token_count` tokens.
const SMALL_CONTEXT_BUDGET: usize = 3000; // Ollama, built-in model
const LARGE_CONTEXT_BUDGET: usize = 12000; // OpenAI-compatible and cloud

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct CatchUpSegment {
    /// Seconds from recording start.
    pub start: f64,
    pub end: f64,
    pub text: String,
    /// "Me" / "Others"; absent for meetings recorded without speaker separation.
    #[serde(default)]
    pub speaker: Option<String>,
}

fn fmt_clock(secs: f64) -> String {
    let s = secs.max(0.0) as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60)
    } else {
        format!("{:02}:{:02}", s / 60, s % 60)
    }
}

/// Segments overlapping `[from, to]`, ordered by start time, blanks dropped.
pub fn select_range(segments: &[CatchUpSegment], from: f64, to: f64) -> Vec<CatchUpSegment> {
    let mut out: Vec<CatchUpSegment> = segments
        .iter()
        .filter(|s| !s.text.trim().is_empty() && s.end > from && s.start < to)
        .cloned()
        .collect();
    out.sort_by(|a, b| a.start.total_cmp(&b.start));
    out
}

/// The last `window_secs` of the transcript. "Now" is the end of the newest
/// segment, so a recording shorter than the window yields everything so far.
pub fn select_window(segments: &[CatchUpSegment], window_secs: f64) -> Vec<CatchUpSegment> {
    let now = segments.iter().map(|s| s.end.max(s.start)).fold(0.0_f64, f64::max);
    select_range(segments, now - window_secs, f64::INFINITY)
}

/// `[mm:ss] text` lines, newest kept: if the budget is exceeded the oldest
/// lines go first. Returns the transcript text and whether anything was cut.
pub fn trim_to_budget(segments: &[CatchUpSegment], max_tokens: usize) -> (String, bool) {
    let lines: Vec<String> = segments
        .iter()
        .map(|s| match s.speaker.as_deref().filter(|l| !l.is_empty()) {
            Some(label) => format!("[{}] {}: {}", fmt_clock(s.start), label, s.text.trim()),
            None => format!("[{}] {}", fmt_clock(s.start), s.text.trim()),
        })
        .collect();
    let mut kept: Vec<String> = Vec::new();
    let mut used = 0usize;
    let mut truncated = false;
    for line in lines.iter().rev() {
        let cost = rough_token_count(line) + 1;
        if used + cost > max_tokens {
            truncated = true;
            if kept.is_empty() {
                // One huge segment: keep its tail.
                let max_chars = (max_tokens as f64 / 0.35) as usize;
                let tail: Vec<char> = line.chars().rev().take(max_chars).collect();
                kept.push(tail.into_iter().rev().collect());
            }
            break;
        }
        used += cost;
        kept.push(line.clone());
    }
    kept.reverse();
    (kept.join("\n"), truncated)
}

pub fn build_prompts(transcript: &str, truncated: bool, span_label: &str) -> (String, String) {
    let mut system = "You help someone who briefly lost track of a live meeting catch up. \
Reply in the language of the transcript. Plain language, no preamble. \
Write at most 8 short bullet points covering: what was discussed, any decisions made, \
and anything addressed to the reader or needing action from them. \
Skip a category with nothing in it. Use only what the transcript says; do not invent."
        .to_string();
    if crate::summary::processor::has_speaker_labels(transcript) {
        system.push_str(" Lines are labelled \"Me:\" (the reader, speaking on their microphone) \
and \"Others:\" (everyone else on the call). Say who said what where it matters, and treat \
requests made by \"Others\" as addressed to the reader.");
    }
    let note = if truncated {
        "Note: the transcript was too long for the model, so the earliest part of this span was left out.\n"
    } else {
        ""
    };
    let user = format!("Transcript of {span_label}:\n{note}\n{transcript}");
    (system, user)
}

fn budget_for(provider: &LLMProvider) -> usize {
    match provider {
        LLMProvider::Ollama | LLMProvider::BuiltInAI => SMALL_CONTEXT_BUDGET,
        _ => LARGE_CONTEXT_BUDGET,
    }
}

/// One catch-up at a time; also the handle used to cancel it.
static ACTIVE: Mutex<Option<CancellationToken>> = Mutex::new(None);

struct ActiveGuard;
impl ActiveGuard {
    fn acquire() -> Result<(Self, CancellationToken), String> {
        let mut slot = ACTIVE.lock().unwrap();
        if slot.is_some() {
            return Err("A catch-up is already running".to_string());
        }
        let token = CancellationToken::new();
        *slot = Some(token.clone());
        Ok((ActiveGuard, token))
    }
}
impl Drop for ActiveGuard {
    fn drop(&mut self) {
        *ACTIVE.lock().unwrap() = None;
    }
}

/// Run the selected segments through the configured summary provider.
async fn run<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    state: &AppState,
    selected: Vec<CatchUpSegment>,
    span_label: String,
) -> Result<String, String> {
    if selected.is_empty() {
        return Err("No transcript in that time range yet".to_string());
    }
    let (_guard, token) = ActiveGuard::acquire()?;
    let pool = state.db_manager.pool();

    let cfg = SettingsRepository::get_model_config(pool)
        .await
        .map_err(|e| format!("Could not read summary settings: {e}"))?
        .ok_or("No summary model is configured. Pick one in Settings first.")?;
    let provider = LLMProvider::from_str(&cfg.provider)?;
    let mut model = cfg.model.clone();
    let mut api_key = String::new();
    let mut ollama_endpoint = None;
    let mut custom = (None, None, None, None);
    match provider {
        LLMProvider::Ollama => ollama_endpoint = cfg.ollama_endpoint.clone(),
        LLMProvider::BuiltInAI => {}
        LLMProvider::CustomOpenAI => {
            let c = SettingsRepository::get_custom_openai_config(pool)
                .await
                .map_err(|e| format!("Could not read custom endpoint settings: {e}"))?
                .ok_or("Custom OpenAI provider selected but no configuration found")?;
            // Strata is down more often than anything else; fail in 3 s, not 60.
            if strata::is_strata_endpoint(&c.endpoint) {
                strata::api_strata_discover(Some(c.endpoint.clone()), Some(c.model.clone())).await?;
            }
            if !c.model.trim().is_empty() {
                model = c.model.clone();
            }
            api_key = c.api_key.clone().unwrap_or_default();
            custom = (Some(c.endpoint), c.max_tokens.map(|t| t as u32), c.temperature, c.top_p);
        }
        _ => {
            api_key = SettingsRepository::get_api_key(pool, &cfg.provider)
                .await
                .map_err(|e| format!("Could not read API key: {e}"))?
                .filter(|k| !k.is_empty())
                .ok_or_else(|| format!("API key not found for {}", cfg.provider))?;
        }
    }

    let (transcript, truncated) = trim_to_budget(&selected, budget_for(&provider));
    let (system, user) = build_prompts(&transcript, truncated, &span_label);
    let app_data_dir = app.path().app_data_dir().ok();
    let client = reqwest::Client::builder()
        .timeout(GENERATE_TIMEOUT)
        .build()
        .map_err(|e| format!("Failed to create HTTP client: {e}"))?;

    let call = generate_summary(
        &client, &provider, &model, &api_key, &system, &user,
        ollama_endpoint.as_deref(), custom.0.as_deref(), custom.1.map(|t| t.min(600)).or(Some(600)),
        custom.2, custom.3, app_data_dir.as_ref(), Some(&token),
    );
    let completion = match tokio::time::timeout(GENERATE_TIMEOUT, call).await {
        Err(_) => return Err(format!("The summary model did not answer within {}s", GENERATE_TIMEOUT.as_secs())),
        Ok(Err(_)) if token.is_cancelled() => return Err("Cancelled".to_string()),
        Ok(r) => r?,
    };
    let text = clean_llm_markdown_detailed(&completion.content).markdown;
    if text.is_empty() {
        return Err("The model returned no text".to_string());
    }
    Ok(text)
}

fn clamp_window(secs: f64) -> Result<f64, String> {
    if !secs.is_finite() || !(MIN_WINDOW_SECS..=MAX_WINDOW_SECS).contains(&secs) {
        return Err(format!("Window must be {MIN_WINDOW_SECS}-{MAX_WINDOW_SECS} seconds"));
    }
    Ok(secs)
}

/// Live catch-up: segments come from the frontend's in-memory transcript.
#[tauri::command]
pub async fn api_catch_up<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    state: tauri::State<'_, AppState>,
    segments: Vec<CatchUpSegment>,
    window_secs: f64,
) -> Result<String, String> {
    let window = clamp_window(window_secs)?;
    let selected = select_window(&segments, window);
    run(&app, &state, selected, format!("the last {} of a live meeting", fmt_clock(window))).await
}

/// Saved meeting: summarize `[from_secs, to_secs]` read from the database.
#[tauri::command]
pub async fn api_catch_up_range<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    state: tauri::State<'_, AppState>,
    meeting_id: String,
    from_secs: f64,
    to_secs: f64,
) -> Result<String, String> {
    if !(from_secs.is_finite() && to_secs.is_finite()) || from_secs < 0.0 || to_secs <= from_secs {
        return Err("The end of the range must be after the start".to_string());
    }
    let rows: Vec<(String, Option<f64>, Option<f64>, Option<String>)> = sqlx::query_as(
        "SELECT transcript, audio_start_time, audio_end_time, speaker FROM transcripts \
         WHERE meeting_id = ? AND audio_start_time IS NOT NULL ORDER BY audio_start_time ASC",
    )
    .bind(&meeting_id)
    .fetch_all(state.db_manager.pool())
    .await
    .map_err(|e| format!("Could not read the transcript: {e}"))?;
    let all: Vec<CatchUpSegment> = rows
        .into_iter()
        .map(|(text, s, e, sp)| {
            let start = s.unwrap_or(0.0);
            CatchUpSegment { start, end: e.unwrap_or(start), text, speaker: sp.filter(|l| !l.is_empty()) }
        })
        .collect();
    let selected = select_range(&all, from_secs, to_secs);
    let label = format!("a meeting, from {} to {}", fmt_clock(from_secs), fmt_clock(to_secs));
    run(&app, &state, selected, label).await
}

/// Cancel a running catch-up (the user dismissed the panel).
#[tauri::command]
pub fn api_catch_up_cancel() {
    if let Some(t) = ACTIVE.lock().unwrap().as_ref() {
        t.cancel();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seg(start: f64, end: f64, text: &str) -> CatchUpSegment {
        CatchUpSegment { start, end, text: text.to_string(), speaker: None }
    }

    fn sample() -> Vec<CatchUpSegment> {
        vec![seg(0.0, 10.0, "alpha"), seg(10.0, 40.0, "bravo"), seg(100.0, 130.0, "charlie"), seg(130.0, 160.0, "  ")]
    }

    #[test]
    fn window_is_relative_to_newest_segment() {
        // now = 160; last 60 s = [100, 160]; blank dropped.
        let got = select_window(&sample(), 60.0);
        assert_eq!(got.iter().map(|s| s.text.as_str()).collect::<Vec<_>>(), vec!["charlie"]);
    }

    #[test]
    fn window_keeps_a_segment_that_straddles_the_cutoff() {
        let got = select_window(&sample(), 125.0); // cutoff 35, bravo ends at 40
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].text, "bravo");
    }

    #[test]
    fn short_recording_uses_everything() {
        assert_eq!(select_window(&sample(), 3600.0).len(), 3);
        assert!(select_window(&[], 30.0).is_empty());
    }

    #[test]
    fn range_is_sorted_and_bounded() {
        let mut v = sample();
        v.reverse();
        let got = select_range(&v, 5.0, 50.0);
        assert_eq!(got.iter().map(|s| s.text.as_str()).collect::<Vec<_>>(), vec!["alpha", "bravo"]);
        assert!(select_range(&v, 41.0, 99.0).is_empty());
    }

    #[test]
    fn clock_format() {
        assert_eq!(fmt_clock(65.9), "01:05");
        assert_eq!(fmt_clock(3725.0), "1:02:05");
    }

    #[test]
    fn small_input_is_untouched() {
        let (t, cut) = trim_to_budget(&sample()[..2], 1000);
        assert!(!cut);
        assert_eq!(t, "[00:00] alpha\n[00:10] bravo");
    }

    #[test]
    fn over_budget_drops_oldest_first() {
        let segs: Vec<_> = (0..100).map(|i| seg(i as f64, i as f64 + 1.0, &format!("sentence number {i}"))).collect();
        let (t, cut) = trim_to_budget(&segs, 60);
        assert!(cut);
        assert!(t.contains("sentence number 99"));
        assert!(!t.contains("sentence number 0\n") && !t.starts_with("[00:00]"));
        assert!(rough_token_count(&t) <= 60 + 5);
    }

    #[test]
    fn one_huge_segment_keeps_its_tail() {
        let big = "x".repeat(10_000) + "END";
        let (t, cut) = trim_to_budget(&[seg(0.0, 1.0, &big)], 100);
        assert!(cut);
        assert!(t.ends_with("END"));
        assert!(rough_token_count(&t) <= 101);
    }

    #[test]
    fn prompt_mentions_truncation_only_when_cut() {
        let (sys, user) = build_prompts("[00:00] hi", false, "the last 01:00");
        assert!(sys.contains("at most 8") && sys.contains("language of the transcript"));
        assert!(!user.contains("left out"));
        let (_, user) = build_prompts("[00:00] hi", true, "the last 01:00");
        assert!(user.contains("left out"));
    }

    #[test]
    fn labelled_segments_render_with_speaker_and_explain_it_in_the_prompt() {
        let mut a = seg(0.0, 1.0, "hello");
        a.speaker = Some("Me".into());
        let mut b = seg(65.0, 70.0, "hi");
        b.speaker = Some("Others".into());
        let c = seg(80.0, 81.0, "old style row");
        let (t, _) = trim_to_budget(&[a, b, c], 1000);
        assert_eq!(t, "[00:00] Me: hello\n[01:05] Others: hi\n[01:20] old style row");
        let (sys, _) = build_prompts(&t, false, "x");
        assert!(sys.contains("\"Others:\""));
        let (sys, _) = build_prompts("[00:00] plain", false, "x");
        assert!(!sys.contains("Others"));
    }

    #[test]
    fn window_bounds_are_enforced() {
        assert!(clamp_window(4.0).is_err());
        assert!(clamp_window(3601.0).is_err());
        assert!(clamp_window(f64::NAN).is_err());
        assert_eq!(clamp_window(30.0).unwrap(), 30.0);
    }
}
