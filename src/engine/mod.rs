// One file in, one Report out.
// sniff -> decode -> bit depth + spectrum -> bandwidth + block grid -> verdict

pub mod bandwidth;
mod bitdepth;
mod decode;
pub mod grid;
mod report;
mod sniff;
pub mod spectrum;
mod verdict;

use std::path::Path;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, Ordering};

pub use report::{Claimed, Measured, Report, Verdict, WARNING};
pub use verdict::HIRES_EDGE_HZ;

use bitdepth::BitScan;
use decode::{Chunk, Decoder, OpenError};
use grid::GridTester;
use sniff::Kind;
use spectrum::{Spectrogram, SpectrumBuilder};

// extensions picked up when scanning folders
pub const EXTENSIONS: &[&str] = &["wav", "wave", "flac", "aif", "aiff", "aifc", "m4a", "caf"];

// lookup tables for the block grid test, built once and shared by every thread
static GRID: LazyLock<GridTester> = LazyLock::new(GridTester::default);

pub struct Analysis {
    pub report: Report,
    // kept for the picture + graph in the UI, None if we never decoded
    pub spectrogram: Option<Spectrogram>,
    pub bandwidth: Option<bandwidth::Bandwidth>,
}

pub fn analyse(path: &Path, cancel: &AtomicBool) -> Analysis {
    let mut report = Report::new(path.to_path_buf());
    report.claimed.file_bytes = std::fs::metadata(path).map_or(0, |m| m.len());
    report.claimed.container = extension_of(path).to_uppercase();

    let early = |report| Analysis { report, spectrogram: None, bandwidth: None };

    // 1. what is it really?
    let kind = match sniff::sniff(path) {
        Ok(kind) => kind,
        Err(e) => return early(report.finish(Verdict::Error, 0, format!("Can't open file: {e}"))),
    };
    if let Some((verdict, confidence, reason)) = container_problem(kind, &extension_of(path)) {
        if verdict == Verdict::Fake {
            report.measured.source = "Lossy file in disguise".into();
        }
        return early(report.finish(verdict, confidence, reason));
    }

    // 2. open it
    let mut decoder = match Decoder::open(path) {
        Ok(d) => d,
        Err(OpenError::NotLossless) => {
            let reason = "Ordinary lossy audio inside, not checked";
            return early(report.finish(Verdict::Unknown, 0, reason));
        }
        Err(OpenError::Failed(e)) => {
            return early(report.finish(Verdict::Error, 0, format!("Can't read audio: {e}")));
        }
    };

    let info = &decoder.info;
    report.claimed.codec = info.codec.clone();
    report.claimed.sample_rate = info.sample_rate;
    report.claimed.bits = info.bits;
    report.claimed.channels = info.channels as u32;
    let channels = info.channels;
    let expected_frames = info.total_frames;

    // 3. chew through every sample once
    let mut bits = BitScan::default();
    let mut spectrum = SpectrumBuilder::new(info.sample_rate, channels);
    // short stretches kept back for the fingerprint test
    let mut segments = grid::collector(info.sample_rate, channels);
    let mut scaled: Vec<f32> = Vec::new();
    let mut samples = 0u64;
    let mut stopped_early = None;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return early(report.finish(Verdict::Unknown, 0, "Scan cancelled"));
        }
        scaled.clear();
        match decoder.next_chunk() {
            Ok(Some(Chunk::Int(data))) => {
                bits.ints(data);
                scaled.extend(data.iter().map(|&s| s as f32 / 2_147_483_648.0));
            }
            Ok(Some(Chunk::Float(data))) => {
                report.claimed.float = true;
                report.claimed.bits.get_or_insert(32);
                bits.floats(data);
                scaled.extend(data.iter().map(|&s| s as f32));
            }
            Ok(None) => break,
            Err(e) => {
                stopped_early = Some(e);
                break;
            }
        }
        samples += scaled.len() as u64;
        spectrum.push(&scaled);
        if let Some(segments) = &mut segments {
            segments.push(&scaled);
        }
    }

    if samples == 0 {
        let why = stopped_early.unwrap_or_else(|| "no audio inside".into());
        return early(report.finish(Verdict::Error, 0, format!("Can't decode: {why}")));
    }

    let frames = samples / channels as u64;
    report.claimed.seconds = frames as f64 / f64::from(report.claimed.sample_rate);
    report.claimed.bitrate_kbps = claimed_kbps(&report.claimed);

    // 4. measure + judge
    let spectrogram = spectrum.finish();
    let bw = bandwidth::analyse(&spectrogram);
    let rate = report.claimed.sample_rate;
    let low_cut = verdict::low_cut_off(&bw);
    report.measured.grid = segments.and_then(|s| GRID.test_at(rate, &s.finish(), low_cut));
    verdict::judge(&mut report, bits.used_bits(), &bw);

    // damage notes go last, they dont change the verdict
    if let Some(e) = stopped_early {
        report.reasons.push(format!("Warning: decoding stopped early ({e})"));
    }
    let cut_short = expected_frames.is_some_and(|want| frames + 4096 < want);
    if cut_short {
        report.reasons.push("Warning: file is shorter than its header says (truncated?)".into());
    }
    if decoder.bad_packets > 0 {
        report.reasons.push(format!("Warning: {} damaged blocks skipped", decoder.bad_packets));
    }
    if decoder.checksum_ok() == Some(false) && !cut_short {
        report.reasons.push("Warning: FLAC checksum doesn't match, file is damaged".into());
    }

    Analysis {
        report,
        spectrogram: Some(spectrogram),
        bandwidth: Some(bw),
    }
}

pub fn extension_of(path: &Path) -> String {
    path.extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

// the cheap catches: wrong thing wearing the wrong file name
fn container_problem(kind: Kind, extension: &str) -> Option<(Verdict, u8, String)> {
    let fake = |what: &str| Some((Verdict::Fake, 100, what.to_string()));
    // an .mp3 that IS an mp3 isn't lying to anyone
    let honest = matches!(
        (kind, extension),
        (Kind::Mp3, "mp3" | "mp2" | "mpga")
            | (Kind::AdtsAac, "aac")
            | (Kind::Ogg, "ogg" | "oga" | "opus")
    );
    if honest {
        let note = "Ordinary lossy file, not checked";
        return Some((Verdict::Unknown, 0, note.into()));
    }
    match kind {
        Kind::Mp3 => fake("This is really an MP3 file that has been renamed"),
        Kind::AdtsAac => fake("This is really a raw AAC file that has been renamed"),
        Kind::Ogg => fake("This is really an Ogg (usually lossy) file that has been renamed"),
        Kind::Wave(0x50 | 0x55) => fake("WAV wrapper with MP3 audio inside"),
        Kind::Wave(0xFF | 0x1600 | 0x1602 | 0xA106) => fake("WAV wrapper with AAC audio inside"),
        Kind::Wave(0x02 | 0x11) => fake("WAV holding ADPCM, a lossy 4-bit compression"),
        Kind::Wave(0x06 | 0x07) => fake("WAV holding A-law / mu-law telephone compression"),
        // 1 = PCM, 3 = float, 0 = couldnt find the chunk, let the decoder moan about it
        Kind::Wave(0x00 | 0x01 | 0x03) => None,
        Kind::Wave(tag) => Some((
            Verdict::Unknown,
            0,
            format!("WAV with an unusual codec (tag 0x{tag:04X}), not supported"),
        )),
        Kind::Unsupported(name) => {
            Some((Verdict::Unknown, 0, format!("{name} isn't supported yet")))
        }
        Kind::Unknown => Some((Verdict::Error, 0, "Not a recognised audio file".into())),
        Kind::Flac | Kind::Aiff | Kind::Caf | Kind::Mp4 => None,
    }
}

// the number a music player would show
fn claimed_kbps(c: &Claimed) -> u32 {
    let uncompressed = matches!(c.container.as_str(), "WAV" | "WAVE" | "AIF" | "AIFF" | "AIFC");
    let bits_per_second = match c.bits {
        Some(bits) if uncompressed => {
            f64::from(c.sample_rate) * f64::from(c.channels) * f64::from(bits)
        }
        _ if c.seconds > 0.0 => c.file_bytes as f64 * 8.0 / c.seconds,
        _ => 0.0,
    };
    (bits_per_second / 1000.0).round() as u32
}
