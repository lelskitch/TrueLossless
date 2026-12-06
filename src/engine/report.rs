// Plain data the engine hands back, one Report per file.

use std::path::PathBuf;

use super::grid::GridHit;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Verdict {
    Genuine,
    /// nothing lossy found, but the file claims more than the audio holds
    Inflated,
    /// might be made from lossy audio, not proven
    Suspect,
    /// made from lossy audio
    Fake,
    /// can't judge: silent, too short, unsupported, or never claimed to be lossless
    Unknown,
    /// couldnt read the thing at all
    Error,
}

impl Verdict {
    pub fn label(self) -> &'static str {
        match self {
            Verdict::Genuine => "Genuine",
            Verdict::Inflated => "Inflated",
            Verdict::Suspect => "Suspect",
            Verdict::Fake => "Fake",
            Verdict::Unknown => "Can't tell",
            Verdict::Error => "Error",
        }
    }
}

// what the file SAYS it is (header values)
#[derive(Clone, Debug, Default)]
pub struct Claimed {
    pub container: String,
    pub codec: String,
    pub sample_rate: u32,
    pub bits: Option<u32>,
    pub float: bool,
    pub channels: u32,
    pub bitrate_kbps: u32,
    pub seconds: f64,
    pub file_bytes: u64,
}

/// what the audio data actually shows
#[derive(Clone, Debug, Default)]
pub struct Measured {
    /// bits really in use, None = silent or not meaningful
    pub bits: Option<u32>,
    /// frequency where the real content stops. None = no edge found, or never measured
    /// (then sample_rate is None too)
    pub bandwidth_hz: Option<f32>,
    /// lowest standard sample rate that would hold that content
    pub sample_rate: Option<u32>,
    /// best guess at where the audio came from
    pub source: String,
    /// result of the encoder block pattern test, None = not run (too short, odd rate)
    pub grid: Option<GridHit>,
}

#[derive(Clone, Debug)]
pub struct Report {
    pub path: PathBuf,
    pub verdict: Verdict,
    /// 0-100, how sure we are about the verdict
    pub confidence: u8,
    /// plain words, most important first
    pub reasons: Vec<String>,
    pub claimed: Claimed,
    pub measured: Measured,
}

impl Report {
    pub fn new(path: PathBuf) -> Self {
        Report {
            path,
            verdict: Verdict::Unknown,
            confidence: 0,
            reasons: Vec::new(),
            claimed: Claimed::default(),
            measured: Measured::default(),
        }
    }

    // shortcut for the early exits
    pub fn finish(mut self, verdict: Verdict, confidence: u8, reason: impl Into<String>) -> Self {
        self.verdict = verdict;
        self.confidence = confidence;
        self.reasons.insert(0, reason.into());
        self
    }

    // truncated, bad checksum and so on. Nothing to do with the verdict
    pub fn damaged(&self) -> bool {
        self.reasons.iter().any(|r| r.starts_with(WARNING))
    }
}

// every damage note starts with this
pub const WARNING: &str = "Warning:";
