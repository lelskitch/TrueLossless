// Turn the measurements into a verdict, with reasons actually readable.
// Fake = made from lossy audio. Inflated = bigger label than contents. Suspect = not sure.

use super::bandwidth::{Bandwidth, MIN_ACTIVE_FRAMES, Wall};
use super::grid::{self, GridHit};
use super::report::{Report, Verdict};

/// above this a wall is just the normal filter every CD master has
const CD_EDGE_HZ: f32 = 20_900.0;
/// same idea once the fingerprint test has come up empty: lossy encoders cut lower than this
// real discs often stop around 20.4-20.6. dont go under 20.3, opus stops there
const MASTER_EDGE_HZ: f32 = 20_400.0;
/// 128 kbps and up cuts above this. old recordings and filtered masters live down here too,
/// so a cut-off on its own only gets "suspect"
const LOW_EDGE_HZ: f32 = 15_000.0;
/// same at the top end: real CD masters get filtered up here too, and look just like a lossy edge
const UNPROVEN_EDGE_HZ: f32 = 18_000.0;
/// a hi-res file with an edge under this holds nothing a normal rate couldn't
pub const HIRES_EDGE_HZ: f32 = 24_000.0;

/// sharp edge low enough to be an encoder's doing? the fingerprint test then looks harder
pub fn low_cut_off(bw: &Bandwidth) -> bool {
    bw.wall.is_some_and(|wall| wall.hz < MASTER_EDGE_HZ)
}

struct Problem {
    /// which finding gets to name the source when several agree
    priority: u8,
    verdict: Verdict,
    confidence: u8,
    reason: String,
    source: String,
}

pub fn judge(report: &mut Report, used_bits: Option<u32>, bw: &Bandwidth) {
    report.measured.bits = used_bits;

    if used_bits.is_none() {
        set(report, Verdict::Unknown, 0, "File is pure silence, nothing to measure");
        return;
    }

    let mut problems = Vec::new();
    problems.extend(check_padding(report, used_bits));
    let grid = report.measured.grid;
    problems.extend(grid.and_then(|hit| check_grid(hit, bw)));
    let grid_clean = grid.is_some_and(|hit| hit.score < grid::HINT);
    // nothing to back a cut-off up?
    let unbacked = grid.is_none_or(|hit| hit.score < grid::HINT);

    let enough = bw.active_frames >= MIN_ACTIVE_FRAMES;
    let rate = report.claimed.sample_rate;
    // where the content stops, if it does
    let stop = bw.wall.filter(|&w| !just_a_step(rate, w));
    if enough {
        let content = stop.map_or(rate as f32 / 2.0, |w| w.hz);
        // only a real edge gets a figure, "found none" isnt "goes all the way up"
        report.measured.bandwidth_hz = stop.map(|w| w.hz);
        report.measured.sample_rate = Some(lowest_rate_for(content, rate));
        if let Some(wall) = stop {
            let oversold = check_upsampled(rate, wall).or_else(|| check_hires_edge(rate, wall));
            // for a hi-res file with a low edge, "maybe lossy" says nothing that "inflated"
            // doesnt, so only PROOF of lossy gets to speak over it
            let lossy = check_lossy(wall, bw, grid_clean, unbacked)
                .filter(|p| oversold.is_none() || p.verdict == Verdict::Fake);
            problems.extend(oversold);
            problems.extend(lossy);
        }
    }

    // worst problem decides the verdict, every problem gets listed
    problems.sort_by_key(|p| std::cmp::Reverse((rank(p.verdict), p.priority, p.confidence)));
    if let Some(worst) = problems.first() {
        report.verdict = worst.verdict;
        report.confidence = worst.confidence;
        report.measured.source = worst.source.clone();
        let note = (worst.priority == 2 && grid_clean)
            .then(|| cutoff_note(worst.verdict, bw.wall.map_or(0.0, |w| w.hz)));
        for p in problems {
            report.reasons.push(p.reason);
        }
        report.reasons.extend(note.map(String::from));
        return;
    }

    if !enough {
        set(report, Verdict::Unknown, 0, "Too short or too quiet to judge the frequency content");
        return;
    }

    report.verdict = Verdict::Genuine;
    report.measured.source = "Lossless (no sign of lossy compression)".into();
    let khz = report.measured.bandwidth_hz.unwrap_or(0.0) / 1000.0;
    // passing the block test as well is worth a bit more trust
    let bonus = if grid_clean { 7 } else { 0 };
    match stop {
        None => {
            report.confidence = 85;
            report.reasons.push(match bw.wall {
                Some(step) => format!(
                    "A soft step at {:.1} kHz, but sound carries on above it",
                    step.hz / 1000.0
                ),
                None => "No sharp cut-off found".into(),
            });
        }
        Some(_) if report.claimed.sample_rate == 48_000 && khz < 22.3 => {
            report.confidence = 65;
            report.reasons.push(format!(
                "No lossy signs, but content stops at {khz:.1} kHz so it may be resampled from 44.1 kHz"
            ));
        }
        Some(_) => {
            report.confidence = 75;
            report.reasons.push(format!(
                "Content reaches {khz:.1} kHz, which is normal for a lossless master"
            ));
        }
    }
    report.confidence += bonus;
    if grid_clean {
        report.reasons.push("No MP3 / AAC / Vorbis fingerprint found".into());
    }
}

// when the cut-off is all there is: say how much that's worth
fn cutoff_note(verdict: Verdict, hz: f32) -> &'static str {
    match verdict {
        Verdict::Fake => {
            "No encoder fingerprint, so this rests on the cut-off alone (resampling lossy audio \
             erases the fingerprint)"
        }
        _ if hz < LOW_EDGE_HZ => {
            "No encoder fingerprint, and encoders don't usually cut this low: could be an old or \
             filtered recording, or very low quality audio"
        }
        _ if hz >= 19_700.0 => {
            "No MP3 / AAC / Vorbis fingerprint though: could be Opus, or just how it was mastered"
        }
        _ => {
            "No MP3 / AAC / Vorbis fingerprint though: could be resampled lossy audio, or just how \
             it was mastered"
        }
    }
}

fn set(report: &mut Report, verdict: Verdict, confidence: u8, reason: &str) {
    report.verdict = verdict;
    report.confidence = confidence;
    report.reasons.push(reason.into());
}

// hi-res only: a soft step with sound still fading away past it isnt where anything stops
fn just_a_step(sample_rate: u32, wall: Wall) -> bool {
    sample_rate >= 88_200 && wall.drop_db < 25.0 && wall.tail_db > 12.0
}

fn rank(v: Verdict) -> u8 {
    match v {
        Verdict::Fake => 3,
        // a possible lossy source matters more than a sure case of padding
        Verdict::Suspect => 2,
        Verdict::Inflated => 1,
        _ => 0,
    }
}

fn check_padding(report: &Report, used: Option<u32>) -> Option<Problem> {
    let claimed = report.claimed.bits?;
    let used = used?;
    // 32 bit boxes holding 24 bit audio are normal studio exports, leave those alone
    if claimed < 24 || used > 16 {
        return None;
    }
    let kind = if report.claimed.float { " float" } else { "" };
    Some(Problem {
        priority: 0,
        verdict: Verdict::Inflated,
        confidence: 99,
        reason: format!("Claims {claimed}-bit{kind} but only {used} bits are ever used (padded)"),
        source: format!("{used}-bit audio padded out to {claimed}-bit"),
    })
}

fn check_upsampled(sample_rate: u32, wall: Wall) -> Option<Problem> {
    if sample_rate < 88_200 || wall.hz < CD_EDGE_HZ {
        return None;
    }
    // sloppy resamplers smear a few kHz past the old limit, hence the wide window
    let from = if wall.hz < 23_000.0 {
        "44.1 kHz"
    } else if wall.hz < 27_000.0 {
        "44.1 or 48 kHz"
    } else if sample_rate >= 176_400 && (40_000.0..45_500.0).contains(&wall.hz) {
        "88.2 kHz"
    } else if sample_rate >= 176_400 && (45_500.0..49_500.0).contains(&wall.hz) {
        "96 kHz"
    } else {
        return None;
    };
    if wall.drop_db < 20.0 {
        return None;
    }
    let claimed = sample_rate as f32 / 1000.0;
    Some(Problem {
        priority: 1,
        verdict: Verdict::Inflated,
        confidence: confidence_from(wall, 75),
        reason: format!(
            "Claims {claimed} kHz but nothing above {:.1} kHz, upsampled from {from}",
            wall.hz / 1000.0
        ),
        source: format!("Upsampled from {from}"),
    })
}

/// hi-res with an edge too low, or too soft, for the upsampling check above
fn check_hires_edge(sample_rate: u32, wall: Wall) -> Option<Problem> {
    if sample_rate < 88_200 || wall.hz >= HIRES_EDGE_HZ {
        return None;
    }
    let (claimed, khz) = (sample_rate as f32 / 1000.0, wall.hz / 1000.0);
    Some(Problem {
        priority: 1,
        verdict: Verdict::Inflated,
        confidence: confidence_from(wall, 70),
        reason: format!(
            "Claims {claimed} kHz, but there is an edge at {khz:.1} kHz with next to nothing above it"
        ),
        source: format!("Hi-res file, content stops at {khz:.1} kHz"),
    })
}

fn check_lossy(wall: Wall, bw: &Bandwidth, grid_clean: bool, unbacked: bool) -> Option<Problem> {
    let flicker = bw.flicker;
    let edge = if grid_clean && flicker <= 0.15 {
        MASTER_EDGE_HZ
    } else {
        CD_EDGE_HZ
    };
    if wall.hz >= edge || wall.drop_db < 18.0 {
        return None;
    }
    let khz = wall.hz / 1000.0;
    // the encoder's real low-pass is the highest point content ever reaches
    let top = bw.ceiling_hz.filter(|&c| c < CD_EDGE_HZ).unwrap_or(wall.hz);
    if bw.mp3_shelf && wall.drop_db >= 20.0 {
        return Some(Problem {
            priority: 2,
            verdict: Verdict::Fake,
            confidence: confidence_from(wall, 85),
            reason: format!(
                "Shelves off at {khz:.1} kHz and only reaches {:.1} kHz in bursts, a classic MP3 fingerprint",
                top / 1000.0
            ),
            source: lossy_source(top),
        });
    }
    // a huge fall can be a bit wider and still be a wall
    let steep = wall.width_hz < 700.0 || (wall.drop_db >= 45.0 && wall.width_hz < 1100.0);
    let strong = wall.drop_db >= 25.0 && steep && wall.consistency > 0.6;

    let (verdict, base) = if wall.hz < LOW_EDGE_HZ {
        (Verdict::Suspect, 55)
    } else if wall.hz < 19_000.0 {
        if strong { (Verdict::Fake, 80) } else { (Verdict::Suspect, 55) }
    } else if wall.hz < 19_700.0 {
        if strong { (Verdict::Fake, 65) } else { (Verdict::Suspect, 50) }
    } else if strong && flicker > 0.15 {
        (Verdict::Fake, 60)
    } else if steep {
        (Verdict::Suspect, 55)
    } else {
        return None;
    };
    // an edge up here with nothing else to go on isnt proof
    let (verdict, base) = if unbacked && wall.hz > UNPROVEN_EDGE_HZ && verdict == Verdict::Fake {
        (Verdict::Suspect, 55)
    } else {
        (verdict, base)
    };

    let shape = if steep { "Hard cut-off" } else { "Soft roll-off" };
    let mut reason = format!(
        "{shape} at {khz:.1} kHz ({:.0} dB drop, seen in {:.0}% of loud moments)",
        wall.drop_db,
        wall.consistency * 100.0
    );
    if flicker > 0.15 {
        reason.push_str(", top band flickers like an MP3");
    }
    Some(Problem {
        priority: 2,
        verdict,
        confidence: confidence_from(wall, base),
        reason,
        // don't claim more than the verdict does
        source: match verdict {
            _ if wall.hz < LOW_EDGE_HZ => "Highs cut off, cause unclear".into(),
            Verdict::Fake => lossy_source(top),
            _ => format!("Possibly lossy, quality similar to {}", bitrate_guess(top)),
        },
    })
}

fn check_grid(hit: GridHit, bw: &Bandwidth) -> Option<Problem> {
    if hit.score < grid::HINT {
        return None;
    }
    let name = hit.codec.name();
    // if there's also a cut-off it hints at the quality level
    let top = bw
        .wall
        .filter(|w| w.hz < CD_EDGE_HZ && w.drop_db >= 18.0)
        .map(|w| bw.ceiling_hz.filter(|&c| c < CD_EDGE_HZ).unwrap_or(w.hz));
    let source = match top {
        Some(hz) => format!("{name} source, quality similar to {}", bitrate_guess(hz)),
        None => format!("{name} source, high bitrate (no cut-off to estimate from)"),
    };
    let (verdict, confidence, reason) = if hit.score >= grid::CERTAIN {
        let sure = (88.0 + hit.score / 10.0).min(99.0) as u8;
        let reason = format!(
            "{name} fingerprint found, strength {:.0}. Higher is stronger: lossless audio is \
             usually under 5, {} or more counts as proof",
            hit.score,
            grid::CERTAIN
        );
        (Verdict::Fake, sure, reason)
    } else {
        let reason = format!(
            "Faint {name} fingerprint, strength {:.1}: above normal (under {}) but short of proof ({})",
            hit.score,
            grid::HINT,
            grid::CERTAIN
        );
        (Verdict::Suspect, 55, reason)
    };
    Some(Problem {
        priority: 3,
        verdict,
        confidence,
        reason,
        source,
    })
}

fn lossy_source(top_hz: f32) -> String {
    // worded carefully: encoders differ, so this is "sounds like", not the real setting
    format!("Lossy source, quality similar to {}", bitrate_guess(top_hz))
}

/// deeper + more consistent = more sure
fn confidence_from(wall: Wall, base: u8) -> u8 {
    let depth = ((wall.drop_db - 25.0) / 3.0).clamp(-10.0, 10.0);
    let steady = (wall.consistency - 0.7) * 20.0;
    (f32::from(base) + depth + steady).clamp(30.0, 97.0) as u8
}

/// typical encoder low-pass points, MP3 / AAC. Only ever a rough guess
fn bitrate_guess(hz: f32) -> &'static str {
    match hz as u32 {
        0..=11_999 => "64 kbps or less",
        12_000..=14_499 => "80 kbps",
        14_500..=15_699 => "96 kbps",
        15_700..=16_599 => "128 kbps",
        16_600..=17_999 => "128-160 kbps",
        18_000..=18_999 => "192 kbps",
        19_000..=19_699 => "224-256 kbps",
        _ => "256-320 kbps",
    }
}

fn lowest_rate_for(content_hz: f32, claimed: u32) -> u32 {
    [22_050, 32_000, 44_100, 48_000, 88_200, 96_000, 176_400, 192_000]
        .into_iter()
        .find(|&rate| rate as f32 / 2.0 >= content_hz * 0.97)
        .unwrap_or(claimed)
        .min(claimed)
}
