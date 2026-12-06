// While the file streams past, keep a few short stretches to run the grid test on.

/// enough for the longest test (mp3, 28 granules + filter tail)
pub const SEGMENT_LEN: usize = 20_480;
/// candidates held at once, spread evenly over the file
const MAX_KEPT: usize = 32;

#[derive(Clone)]
pub struct Segment {
    pub left: Vec<f32>,
    /// None for mono files
    pub right: Option<Vec<f32>>,
}

impl Segment {
    // (treble energy, steadiness 0..1) measured over 16 slices.
    // energy of sample-to-sample change is a rough measure of treble content.
    // 'step' neighbours get averaged first so hi-res isnt picked for its ultrasonic hiss
    fn measure(&self, step: usize) -> (f32, f32) {
        let smoothed: Vec<f32> = self
            .left
            .chunks_exact(step)
            .map(|c| c.iter().sum::<f32>() / step as f32)
            .collect();
        let slices: Vec<f32> = smoothed
            .chunks(smoothed.len() / 16)
            .map(|c| c.windows(2).map(|w| (w[1] - w[0]).powi(2)).sum())
            .collect();
        let total: f32 = slices.iter().sum();
        let peak = slices.iter().copied().fold(0.0, f32::max);
        (total, total / (peak * slices.len() as f32 + 1e-12))
    }
}

pub struct SegmentCollector {
    channels: usize,
    // samples per stretch, and neighbours averaged when judging its treble
    len: usize,
    step: usize,
    current: Segment,
    // (treble, steadiness, audio)
    kept: Vec<(f32, f32, Segment)>,
    // only every Nth stretch is considered once the list has filled up
    stride: usize,
    seen: usize,
}

impl SegmentCollector {
    pub fn new(channels: usize) -> Self {
        Self::sized(channels, SEGMENT_LEN, 1)
    }

    /// longer stretches for hi-res, which get converted down before testing.
    /// each starts a whole number of 'len' into the file, the converter relies on that
    pub fn sized(channels: usize, len: usize, step: usize) -> Self {
        SegmentCollector {
            channels,
            len,
            step,
            current: Segment {
                left: Vec::with_capacity(len),
                right: (channels > 1).then(|| Vec::with_capacity(len)),
            },
            kept: Vec::new(),
            stride: 1,
            seen: 0,
        }
    }

    pub fn push(&mut self, interleaved: &[f32]) {
        // surround files: front pair is plenty
        for frame in interleaved.chunks_exact(self.channels) {
            self.current.left.push(frame[0]);
            if let Some(right) = &mut self.current.right {
                right.push(frame[1]);
            }
            if self.current.left.len() == self.len {
                self.keep_or_drop();
            }
        }
    }

    fn keep_or_drop(&mut self) {
        let (treble, steady) = self.current.measure(self.step);
        // silence is useless here, and stretches full of exact zeros mislead the test
        let zeros = self.current.left.iter().filter(|&&s| s == 0.0).count();
        if self.seen.is_multiple_of(self.stride) && treble > 1e-6 && zeros * 4 < self.len {
            self.kept.push((treble, steady, self.current.clone()));
            if self.kept.len() == MAX_KEPT {
                let mut index = 0;
                self.kept.retain(|_| {
                    index += 1;
                    index % 2 == 1
                });
                self.stride *= 2;
            }
        }
        self.seen += 1;
        self.current.left.clear();
        if let Some(right) = &mut self.current.right {
            right.clear();
        }
    }

    /// the best few stretches to test: plenty of treble AND steady
    /// (drum hits make encoders switch to different block sizes, which hides the grid)
    pub fn finish(mut self) -> Vec<Segment> {
        // louder-in-treble half first, then the steadiest of those
        self.kept.sort_by(|a, b| b.0.total_cmp(&a.0));
        self.kept.truncate(self.kept.len().div_ceil(2));
        self.kept.sort_by(|a, b| b.1.total_cmp(&a.1));
        self.kept.into_iter().take(super::MOST_STRETCHES).map(|(_, _, s)| s).collect()
    }
}
