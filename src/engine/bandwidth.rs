// Find where the real content stops.
// Lossy encoders chop the top off with a near vertical "brick wall". Real recordings
// often fade out gradually, so we hunt for the biggest, steepest step in the spectrum.

use super::spectrum::{Spectrogram, q_to_db};

// fewer loud frames than this = not enough to judge
pub const MIN_ACTIVE_FRAMES: usize = 40;

#[derive(Clone, Copy, Debug)]
pub struct Wall {
    /// where it happens
    pub hz: f32,
    /// how far the level falls
    pub drop_db: f32,
    /// how many Hz the fall takes (small = brick wall)
    pub width_hz: f32,
    /// share of loud moments that show the same step, 0..1
    pub consistency: f32,
    /// how much sound carries on past the edge, in dB. near 0 = only noise floor up there
    pub tail_db: f32,
}

#[derive(Clone, Debug)]
pub struct Bandwidth {
    pub active_frames: usize,
    pub wall: Option<Wall>,
    /// highest edge content EVER reaches, even in short bursts
    pub ceiling_hz: Option<f32>,
    /// shelf at 16 kHz with bursts above it = mp3's "sfb21" habit
    pub mp3_shelf: bool,
    /// share of moments where the top band cuts out while the mids carry on (mp3 habit)
    pub flicker: f32,
    /// typical level per bin (median over loud frames)
    pub p50: Vec<f32>,
    /// loud-moments level per bin (90th percentile)
    pub p90: Vec<f32>,
}

pub fn analyse(spec: &Spectrogram) -> Bandwidth {
    let active = active_frames(spec);
    let [p50, p90, p98] = percentiles(spec, &active, [0.5, 0.9, 0.98]);
    let mut result = Bandwidth {
        active_frames: active.len(),
        wall: None,
        ceiling_hz: None,
        mp3_shelf: false,
        flicker: 0.0,
        p50,
        p90,
    };
    if active.len() < MIN_ACTIVE_FRAMES {
        return result;
    }
    // use a high-ish curve: content that only shows up in loud moments still counts
    let curve: Vec<f32> = result.p50.iter().zip(&result.p90).map(|(a, b)| (a + b) * 0.5).collect();
    result.wall = find_wall(&curve, spec.bin_hz());
    if let Some(wall) = &mut result.wall {
        wall.consistency = consistency(spec, &active, wall.hz);
        result.ceiling_hz = find_wall(&p98, spec.bin_hz())
            .filter(|c| c.drop_db >= 15.0)
            .map(|c| c.hz.max(wall.hz));
        // mp3's last scale factor band starts at 16 kHz (44.1k audio)
        result.mp3_shelf = (15_500.0..16_700.0).contains(&wall.hz)
            && result.ceiling_hz.is_some_and(|c| (17_200.0..20_900.0).contains(&c));
    }
    let top = result.wall.map_or(19_000.0, |w| w.hz).min(19_500.0);
    result.flicker = flicker(spec, &active, top);
    result
}

// loud-enough frames only, silence and fades tell us nothing about the top end
fn active_frames(spec: &Spectrogram) -> Vec<usize> {
    if spec.frames() == 0 {
        return Vec::new();
    }
    let mut sorted = spec.levels.clone();
    sorted.sort_by(f32::total_cmp);
    let loud = sorted[(sorted.len() - 1) * 95 / 100];
    let threshold = (loud - 25.0).max(-80.0);
    (0..spec.frames()).filter(|&i| spec.levels[i] > threshold).collect()
}

// per-bin percentiles over time, via a 256 slot histogram for each bin
fn percentiles<const N: usize>(
    spec: &Spectrogram,
    active: &[usize],
    wanted: [f32; N],
) -> [Vec<f32>; N] {
    let bins = spec.bins;
    if active.is_empty() {
        return wanted.map(|_| vec![q_to_db(0); bins]);
    }
    let mut histogram = vec![0u32; bins * 256];
    for &f in active {
        for (bin, &q) in spec.frame(f).iter().enumerate() {
            histogram[bin * 256 + q as usize] += 1;
        }
    }
    let pick = |fraction: f32| -> Vec<f32> {
        let target = ((active.len() as f32 * fraction) as u32).min(active.len() as u32 - 1);
        let (per_bin, _) = histogram.as_chunks::<256>();
        per_bin
            .iter()
            .map(|h| {
                let mut seen = 0;
                for (q, &count) in h.iter().enumerate() {
                    seen += count;
                    if seen > target {
                        return q_to_db(q as u8);
                    }
                }
                q_to_db(0)
            })
            .collect()
    };
    wanted.map(pick)
}

fn median(values: &mut [f32]) -> f32 {
    let mid = values.len() / 2;
    *values.select_nth_unstable_by(mid, f32::total_cmp).1
}

// try every frequency as "the edge", keep the one with the biggest fall
fn find_wall(curve: &[f32], bin_hz: f32) -> Option<Wall> {
    let bins = curve.len();
    let to_bins = |hz: f32| (hz / bin_hz).round() as usize;

    // light smoothing (~110 Hz) so single spikes dont matter
    let half = to_bins(55.0).max(1);
    let smooth: Vec<f32> = (0..bins)
        .map(|i| {
            let lo = i.saturating_sub(half);
            let hi = (i + half + 1).min(bins);
            curve[lo..hi].iter().sum::<f32>() / (hi - lo) as f32
        })
        .collect();

    // loudest thing from each bin upward, to reject mere dips
    let mut ceiling = vec![f32::MIN; bins + 1];
    for i in (0..bins).rev() {
        ceiling[i] = ceiling[i + 1].max(smooth[i]);
    }

    let (span, gap) = (to_bins(1000.0), to_bins(200.0));
    let first = to_bins(4000.0).max(span);
    let last = bins.saturating_sub(to_bins(400.0));
    let mut best: Option<(usize, f32, f32, f32)> = None;
    let mut scratch = Vec::with_capacity(span);

    for edge in first..last {
        scratch.clear();
        scratch.extend_from_slice(&smooth[edge - span..edge - gap]);
        let below = median(&mut scratch);
        scratch.clear();
        scratch.extend_from_slice(&smooth[edge + gap..(edge + span + gap).min(bins)]);
        let above = median(&mut scratch);
        let drop = below - above;
        // must stay down all the way to the top
        let stays_down = ceiling[(edge + to_bins(400.0)).min(bins - 1)] < below - drop * 0.4;
        // "below" has to be real signal, not digital black
        if stays_down && below > -150.0 && best.is_none_or(|b| drop > b.1) {
            best = Some((edge, drop, below, above));
        }
    }

    let (edge, drop_db, below, above) = best?;
    if drop_db < 15.0 {
        return None;
    }
    // walk the slope to get its real position and steepness (20% and 80% points)
    let upper = below - (below - above) * 0.2;
    let lower = below - (below - above) * 0.8;
    let start = edge.saturating_sub(to_bins(1200.0));
    let end = (edge + to_bins(1200.0)).min(bins - 1);
    let top_edge = (start..end).rev().find(|&i| smooth[i] >= upper).unwrap_or(edge);
    let bottom_edge = (top_edge..bins).find(|&i| smooth[i] <= lower).unwrap_or(end);
    Some(Wall {
        hz: (top_edge + bottom_edge) as f32 * 0.5 * bin_hz,
        drop_db,
        width_hz: (bottom_edge - top_edge) as f32 * bin_hz,
        consistency: 0.0,
        tail_db: tail(&smooth, bottom_edge + to_bins(500.0), to_bins(2000.0), to_bins(38_000.0)),
    })
}

// level of the stretch right after `from`, over the quietest stretch further up.
// noise floor stays flat or climbs (~0), real sound keeps fading away (big number)
fn tail(curve: &[f32], from: usize, width: usize, top: usize) -> f32 {
    // stay clear of the very top, converters roll off there and fake a lower floor
    let top = top.min(curve.len() * 86 / 100);
    let Some(above) = curve.get(from..top) else {
        return 0.0;
    };
    let mut levels = above.chunks_exact(width).map(|c| median(&mut c.to_vec()));
    levels.next().map_or(0.0, |first| first - levels.fold(first, f32::min))
}

// mean dB of a frequency slice in one frame
fn band_db(frame: &[u8], bin_hz: f32, lo: f32, hi: f32) -> f32 {
    let lo = ((lo / bin_hz) as usize).min(frame.len() - 1);
    let hi = ((hi / bin_hz) as usize).clamp(lo + 1, frame.len());
    let sum: u32 = frame[lo..hi].iter().map(|&q| u32::from(q)).sum();
    q_to_db((sum / (hi - lo) as u32) as u8)
}

fn consistency(spec: &Spectrogram, active: &[usize], edge_hz: f32) -> f32 {
    let (mut agree, mut counted) = (0u32, 0u32);
    for &f in active {
        let frame = spec.frame(f);
        let below = band_db(frame, spec.bin_hz(), edge_hz - 1500.0, edge_hz - 200.0);
        let above = band_db(frame, spec.bin_hz(), edge_hz + 300.0, edge_hz + 2000.0);
        // quiet below the edge = this moment says nothing either way
        if below > -125.0 {
            counted += 1;
            agree += u32::from(below - above > 12.0);
        }
    }
    if counted == 0 { 0.0 } else { agree as f32 / counted as f32 }
}

fn flicker(spec: &Spectrogram, active: &[usize], top_hz: f32) -> f32 {
    if top_hz < 17_000.0 {
        return 0.0;
    }
    let mut gaps: Vec<f32> = active
        .iter()
        .map(|&f| {
            let frame = spec.frame(f);
            band_db(frame, spec.bin_hz(), 16_200.0, top_hz - 100.0)
                - band_db(frame, spec.bin_hz(), 11_000.0, 15_000.0)
        })
        .collect();
    let mut sorted = gaps.clone();
    let typical = median(&mut sorted);
    gaps.retain(|&g| g < typical - 18.0);
    gaps.len() as f32 / active.len() as f32
}
