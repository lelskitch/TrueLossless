// The "block grid" test.
//
// MP3, AAC and Vorbis chop audio into fixed blocks, transform each block, then round most
// of the small values to zero. Decoding back to WAV hides the file type but not the zeros:
// redo the same transform with the blocks lined up exactly as the encoder had them and the
// zeros reappear. We don't know the line-up, so try every possible one. Genuine audio
// looks the same at all of them; decoded lossy audio has one that sticks out sharply.

mod mdct;
mod mp3;
mod resample;
mod segment;

pub use segment::{Segment, SegmentCollector};

// something to catch test stretches with, None = a rate we can't test
pub fn collector(rate: u32, channels: usize) -> Option<SegmentCollector> {
    if rate <= 48_000 {
        return Some(SegmentCollector::new(channels));
    }
    let (len, step) = resample::stretch(rate)?;
    Some(SegmentCollector::sized(channels, len, step))
}

/// score that counts as proof (genuine audio tops out around 4)
pub const CERTAIN: f32 = 10.0;
/// score worth a raised eyebrow
pub const HINT: f32 = 6.5;
/// a first score this high earns a second try on another part of the song
const RETRY: f32 = 4.5;
/// stretches any file can get, and the most an odd looking one can
const USUAL_STRETCHES: usize = 2;
const MOST_STRETCHES: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Codec {
    Mp3,
    Aac,
    Vorbis,
}

impl Codec {
    pub fn name(self) -> &'static str {
        match self {
            Codec::Mp3 => "MP3",
            Codec::Aac => "AAC",
            Codec::Vorbis => "Ogg Vorbis",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct GridHit {
    pub codec: Codec,
    /// how far the best line-up sticks out from the rest (robust z-score)
    pub score: f32,
}

pub struct GridTester {
    mp3: mp3::Mp3Grid,
    mdct: mdct::MdctGrid,
}

impl Default for GridTester {
    fn default() -> Self {
        GridTester {
            mp3: mp3::Mp3Grid::new(),
            mdct: mdct::MdctGrid::new(),
        }
    }
}

impl GridTester {
    /// the whole test for stretches straight out of a file at `rate`.
    /// 'low_cut' = sharp edge down where lossy encoders cut, worth a longer look.
    /// hi-res gets converted back to the rates encoders work at first
    pub fn test_at(&self, rate: u32, segments: &[Segment], low_cut: bool) -> Option<GridHit> {
        if rate <= 48_000 {
            let mut hits = self.usual_look(segments);
            let usual = strongest(&hits)?;
            // odd looking and not settled yet? try a few more
            if usual.score < CERTAIN && (low_cut || usual.score >= HINT) {
                return self.extra_look(segments, &mut hits).or(Some(usual));
            }
            return Some(usual);
        }
        // hi-res only gets the usual look, the longer one was never tried on these
        let segments = &segments[..segments.len().min(USUAL_STRETCHES)];
        let mut best: Option<GridHit> = None;
        for target in resample::TARGETS {
            let converter = resample::Downsampler::new(rate, target);
            let converted: Vec<Segment> =
                segments.iter().filter_map(|s| converter.segment(s)).collect();
            if let Some(hit) = self.test(&converted)
                && best.is_none_or(|b| hit.score > b.score)
            {
                best = Some(hit);
            }
            if best.is_some_and(|b| b.score >= CERTAIN) {
                break;
            }
        }
        best
    }

    /// strongest hit across all codecs, usual look only. segments come loudest-treble first
    pub fn test(&self, segments: &[Segment]) -> Option<GridHit> {
        strongest(&self.usual_look(segments))
    }

    // one score per stretch tried
    fn usual_look(&self, segments: &[Segment]) -> Vec<GridHit> {
        let mut hits = Vec::new();
        for segment in segments.iter().take(USUAL_STRETCHES) {
            hits.push(self.test_one(segment));
            // only bother with a second opinion when the first one is on the fence
            if !strongest(&hits).is_some_and(|b| (RETRY..CERTAIN).contains(&b.score)) {
                break;
            }
        }
        hits
    }

    // carry on where the usual look stopped. None = still no proof that holds up
    fn extra_look(&self, segments: &[Segment], hits: &mut Vec<GridHit>) -> Option<GridHit> {
        for segment in segments.iter().take(MOST_STRETCHES).skip(hits.len()) {
            if backed_proof(hits).is_some() {
                break;
            }
            hits.push(self.test_one(segment));
        }
        backed_proof(hits)
    }

    fn test_one(&self, segment: &Segment) -> GridHit {
        let mut best = GridHit {
            codec: Codec::Mp3,
            score: self.mp3.score(segment),
        };
        // mp3 hit is unmistakable, skip the slower tests
        if best.score >= CERTAIN * 2.0 {
            return best;
        }
        for (codec, score) in self.mdct.scores(segment) {
            if score > best.score {
                best = GridHit { codec, score };
            }
        }
        best
    }
}

// first one wins a tie
fn strongest(hits: &[GridHit]) -> Option<GridHit> {
    hits.iter().copied().reduce(|best, hit| if hit.score > best.score { hit } else { best })
}

// proof from the longer look needs a second stretch backing it up.
// one hot spot on its own is more likely a lossy sample in the mix, or luck
fn backed_proof(hits: &[GridHit]) -> Option<GridHit> {
    let backers = hits.iter().filter(|hit| hit.score >= HINT).count();
    strongest(hits).filter(|best| best.score >= CERTAIN && backers >= 2)
}

// one number per line-up -> how many "spreads" below typical the lowest one sits
fn outlier_score(values: &mut [f32]) -> f32 {
    let mid = values.len() / 2;
    let lowest = values.iter().copied().fold(f32::MAX, f32::min);
    let median = *values.select_nth_unstable_by(mid, f32::total_cmp).1;
    for v in values.iter_mut() {
        *v = (*v - median).abs();
    }
    // median absolute deviation, scaled to match a standard deviation
    let spread = *values.select_nth_unstable_by(mid, f32::total_cmp).1 * 1.4826;
    (median - lowest) / (spread + 1e-6)
}

/// strange hacky solution: a float's raw bits are already roughly its log2.
/// plenty accurate for comparing line-ups and way faster than log10
#[inline]
fn fast_log2(x: f32) -> f32 {
    x.to_bits() as f32 * 1.192_092_9e-7 - 126.942_695
}

/// "how holey is this block": average of the logs minus the log of the average.
/// zeroed coefficients drag it way down. Loudness cancels out, so quiet or silent
/// stretches read as neutral instead of looking like a pile of zeros
#[inline]
fn holeyness(coefficients: &[f32]) -> f32 {
    let (mut logs, mut power) = (0.0, 0.0);
    for &c in coefficients {
        logs += fast_log2(c * c + 1e-11);
        power += c * c;
    }
    let count = coefficients.len() as f32;
    logs - count * fast_log2(power / count + 1e-11)
}

// encoders store either left/right or mid/side per block, take whichever fits better
fn stereo_cost(left: &[f32], right: &[f32], mid: &mut [f32], side: &mut [f32]) -> f32 {
    for i in 0..left.len() {
        mid[i] = (left[i] + right[i]) * std::f32::consts::FRAC_1_SQRT_2;
        side[i] = (left[i] - right[i]) * std::f32::consts::FRAC_1_SQRT_2;
    }
    (holeyness(left) + holeyness(right)).min(holeyness(mid) + holeyness(side))
}
