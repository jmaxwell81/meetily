//! Source-based speaker attribution: microphone = "Me", system audio = "Others".
//!
//! With the setting on, the pipeline runs one VAD per source. This module holds the
//! pure logic that decides which segments survive when the microphone also hears the
//! speakers ("bleed"): an energy guard on audio segments (`SourceArbiter`, applied in
//! the pipeline before transcription) and a text guard on transcripts (`TextEchoGuard`,
//! applied in the transcription worker). Both prefer the system copy of the speech.
//!
//! Headphones remove the bleed entirely, in which case neither guard ever fires.

use super::recording_state::DeviceType;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};

/// Label for the microphone source.
pub const LABEL_ME: &str = "Me";
/// Label for the system (output monitor) source.
pub const LABEL_OTHERS: &str = "Others";
/// Label used when speakers are not separated (single mixed pass).
pub const LABEL_MIXED: &str = "Audio";

/// Speaker label to store for a `TranscriptUpdate.source`; empty for the mixed pass.
pub fn speaker_from_source(source: &str) -> String {
    match source {
        LABEL_ME | LABEL_OTHERS => source.to_string(),
        _ => String::new(),
    }
}

/// True while the running pipeline separates speakers by source. Set by the pipeline
/// at construction; the worker reads it to decide whether a chunk's `device_type`
/// means anything (in mixed mode every chunk is tagged Microphone).
static SPLIT_ACTIVE: AtomicBool = AtomicBool::new(false);

pub fn set_split_active(active: bool) {
    SPLIT_ACTIVE.store(active, Ordering::SeqCst);
}

pub fn split_active() -> bool {
    SPLIT_ACTIVE.load(Ordering::SeqCst)
}

/// Transcript `source` string for a chunk.
pub fn source_label(device_type: DeviceType, split: bool) -> &'static str {
    match (split, device_type) {
        (false, _) => LABEL_MIXED,
        (true, DeviceType::Microphone) => LABEL_ME,
        (true, DeviceType::System) => LABEL_OTHERS,
    }
}

/// A mic segment is bleed when both sources have speech overlapping at least this long
/// (seconds). Shorter touches are treated as normal turn-taking, not echo.
pub const MIN_OVERLAP_S: f64 = 0.3;
/// A mic segment overlapping system speech is dropped when its RMS is below this
/// fraction of the system segment's RMS. The speakers reach the mic attenuated by
/// the room, so bleed is usually well under the direct signal; a person talking over
/// the call is at or above it. Note the mic path is loudness-normalised, which pulls
/// bleed up, so this is a first filter and the text guard is the second.
pub const BLEED_ENERGY_RATIO: f32 = 0.35;
/// How long (s) past a mic segment's end the system VAD must have progressed before
/// the mic segment is released, so a system segment that starts just after it (VAD
/// start padding) is already known.
pub const MIC_HOLD_MARGIN_S: f64 = 0.5;
/// Upper bound (s) on how long a mic segment waits for the system VAD to close an
/// open segment. Bounds the "Me" latency under continuous system audio.
pub const MAX_MIC_HOLD_S: f64 = 8.0;
/// How long (s) system segments are remembered for overlap checks.
pub const RECENT_KEEP_S: f64 = 60.0;
/// Text guard: a mic transcript is an echo when at least this fraction of its tokens
/// (or of the system transcript's, whichever is shorter) appear in the overlapping
/// system transcript.
pub const TEXT_ECHO_CONTAINMENT: f32 = 0.75;
/// Text guard ignores transcripts shorter than this many tokens ("yeah", "ok" are
/// legitimately said by both sides).
pub const TEXT_MIN_TOKENS: usize = 3;

#[derive(Debug, Clone)]
pub struct Segment {
    pub samples: Vec<f32>,
    pub start_s: f64,
    pub end_s: f64,
}

fn rms(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt()
}

fn overlap_s(a: (f64, f64), b: (f64, f64)) -> f64 {
    (a.1.min(b.1) - a.0.max(b.0)).max(0.0)
}

struct SysInfo {
    start_s: f64,
    end_s: f64,
    rms: f32,
}

/// Holds mic segments until the system VAD can no longer produce an overlapping
/// segment, then drops those that look like bleed.
#[derive(Default)]
pub struct SourceArbiter {
    held_mic: VecDeque<Segment>,
    recent_sys: VecDeque<SysInfo>,
    pub dropped_bleed: u64,
}

impl SourceArbiter {
    /// Record a system segment; it is emitted immediately by the caller.
    pub fn note_system(&mut self, seg: &Segment) {
        self.recent_sys.push_back(SysInfo {
            start_s: seg.start_s,
            end_s: seg.end_s,
            rms: rms(&seg.samples),
        });
    }

    pub fn hold_mic(&mut self, seg: Segment) {
        self.held_mic.push_back(seg);
    }

    fn is_bleed(&self, mic: &Segment) -> bool {
        let mic_rms = rms(&mic.samples);
        self.recent_sys
            .iter()
            .filter(|s| {
                overlap_s((mic.start_s, mic.end_s), (s.start_s, s.end_s)) >= MIN_OVERLAP_S
            })
            .any(|s| mic_rms < BLEED_ENERGY_RATIO * s.rms)
    }

    /// Release held mic segments that are decided. `watermark_s` is how far both VADs
    /// have been fed; `sys_open_since_s` is the start of a system segment still open.
    /// `flush` releases everything (end of recording).
    pub fn release_mic(
        &mut self,
        watermark_s: f64,
        sys_open_since_s: Option<f64>,
        flush: bool,
    ) -> Vec<Segment> {
        let mut out = Vec::new();
        while let Some(front) = self.held_mic.front() {
            let past = watermark_s - front.end_s;
            let sys_may_overlap = sys_open_since_s.map_or(false, |s| s < front.end_s);
            let ready = flush
                || past >= MAX_MIC_HOLD_S
                || (past >= MIC_HOLD_MARGIN_S && !sys_may_overlap);
            if !ready {
                break;
            }
            let seg = self.held_mic.pop_front().unwrap();
            if self.is_bleed(&seg) {
                self.dropped_bleed += 1;
            } else {
                out.push(seg);
            }
        }
        let cutoff = watermark_s - RECENT_KEEP_S;
        while self.recent_sys.front().map_or(false, |s| s.end_s < cutoff) {
            self.recent_sys.pop_front();
        }
        out
    }
}

fn tokens(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .map(str::to_string)
        .collect()
}

/// Fraction of the shorter token list found in the longer one (multiset overlap).
fn containment(a: &[String], b: &[String]) -> f32 {
    let (short, long) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    if short.is_empty() {
        return 0.0;
    }
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for t in long {
        *counts.entry(t).or_default() += 1;
    }
    let hits = short
        .iter()
        .filter(|t| match counts.get_mut(t.as_str()) {
            Some(n) if *n > 0 => {
                *n -= 1;
                true
            }
            _ => false,
        })
        .count();
    hits as f32 / short.len() as f32
}

/// Near-duplicate check between a mic transcript and a system transcript.
pub fn is_text_echo(mic_text: &str, system_text: &str) -> bool {
    let (a, b) = (tokens(mic_text), tokens(system_text));
    a.len().min(b.len()) >= TEXT_MIN_TOKENS && containment(&a, &b) >= TEXT_ECHO_CONTAINMENT
}

/// Remembers recent system transcripts so an overlapping mic transcript that repeats
/// them can be dropped. Needs system chunks to be transcribed before the overlapping
/// mic chunk, which the arbiter's hold guarantees (one worker, FIFO queue).
#[derive(Default)]
pub struct TextEchoGuard {
    others: VecDeque<(f64, f64, String)>,
}

impl TextEchoGuard {
    pub fn record_others(&mut self, start_s: f64, end_s: f64, text: &str) {
        self.others.push_back((start_s, end_s, text.to_string()));
        while self.others.front().map_or(false, |o| o.1 < end_s - RECENT_KEEP_S) {
            self.others.pop_front();
        }
    }

    pub fn is_mic_echo(&self, start_s: f64, end_s: f64, text: &str) -> bool {
        self.others.iter().any(|(s, e, t)| {
            overlap_s((start_s, end_s), (*s, *e)) >= MIN_OVERLAP_S && is_text_echo(text, t)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seg(start: f64, end: f64, amp: f32) -> Segment {
        Segment { samples: vec![amp; 1600], start_s: start, end_s: end }
    }

    #[test]
    fn labels_follow_the_source_only_when_split() {
        assert_eq!(source_label(DeviceType::Microphone, true), "Me");
        assert_eq!(source_label(DeviceType::System, true), "Others");
        assert_eq!(source_label(DeviceType::Microphone, false), "Audio");
    }

    #[test]
    fn quiet_mic_overlapping_system_speech_is_dropped() {
        let mut a = SourceArbiter::default();
        a.note_system(&seg(1.0, 5.0, 0.5));
        a.hold_mic(seg(1.2, 4.8, 0.05));
        let out = a.release_mic(10.0, None, false);
        assert!(out.is_empty());
        assert_eq!(a.dropped_bleed, 1);
    }

    #[test]
    fn loud_mic_talking_over_system_is_kept() {
        let mut a = SourceArbiter::default();
        a.note_system(&seg(1.0, 5.0, 0.2));
        a.hold_mic(seg(2.0, 4.0, 0.3));
        assert_eq!(a.release_mic(10.0, None, false).len(), 1);
    }

    #[test]
    fn quiet_mic_without_system_overlap_is_kept() {
        let mut a = SourceArbiter::default();
        a.note_system(&seg(1.0, 2.0, 0.5));
        a.hold_mic(seg(3.0, 4.0, 0.01));
        assert_eq!(a.release_mic(10.0, None, false).len(), 1);
    }

    #[test]
    fn brief_touch_below_min_overlap_is_not_bleed() {
        let mut a = SourceArbiter::default();
        a.note_system(&seg(1.0, 2.1, 0.5));
        a.hold_mic(seg(2.0, 4.0, 0.01)); // 0.1 s overlap
        assert_eq!(a.release_mic(10.0, None, false).len(), 1);
    }

    #[test]
    fn mic_waits_for_open_system_segment_then_is_judged() {
        let mut a = SourceArbiter::default();
        a.hold_mic(seg(1.0, 3.0, 0.05));
        // system segment open since 2.0 s: cannot decide yet
        assert!(a.release_mic(4.0, Some(2.0), false).is_empty());
        // system closes and is recorded; mic is now judged as bleed
        a.note_system(&seg(2.0, 3.5, 0.5));
        assert!(a.release_mic(4.0, None, false).is_empty());
        assert_eq!(a.dropped_bleed, 1);
    }

    #[test]
    fn mic_hold_is_bounded_and_flush_releases() {
        let mut a = SourceArbiter::default();
        a.hold_mic(seg(1.0, 3.0, 0.05));
        assert!(a.release_mic(3.2, None, false).is_empty()); // inside margin
        assert!(a.release_mic(5.0, Some(2.0), false).is_empty()); // still waiting
        assert_eq!(a.release_mic(3.0 + MAX_MIC_HOLD_S, Some(2.0), false).len(), 1);
        a.hold_mic(seg(20.0, 21.0, 0.05));
        assert_eq!(a.release_mic(21.0, Some(20.5), true).len(), 1);
    }

    #[test]
    fn text_echo_detects_near_duplicates_only() {
        let sys = "So the deployment goes out on Thursday after the change window";
        assert!(is_text_echo("the deployment goes out on thursday", sys));
        assert!(is_text_echo("So the deployment goes out on Thursday, after the change window.", sys));
        assert!(!is_text_echo("I think we should wait until Friday instead", sys));
        assert!(!is_text_echo("yeah ok", "yeah ok"), "short phrases are not judged");
    }

    #[test]
    fn text_guard_requires_time_overlap() {
        let mut g = TextEchoGuard::default();
        g.record_others(10.0, 14.0, "please send me the updated runbook today");
        assert!(g.is_mic_echo(11.0, 13.0, "send me the updated runbook"));
        assert!(!g.is_mic_echo(30.0, 32.0, "send me the updated runbook"));
    }
}
