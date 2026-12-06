// Brings hi-res stretches down to 44.1 / 48 kHz so the grid test can see an encoder's blocks
// again. Windowed sinc filter, nothing fancy, written here to avoid yet another library.
//
// Timing is the bit that matters: output sample 0 has to sit exactly on a spot where the
// 44.1 / 48 kHz original had a sample. Land in between and the zeros smear away.

use std::f64::consts::PI;

use super::segment::{SEGMENT_LEN, Segment};

/// rates the encoders actually work at
pub const TARGETS: [u32; 2] = [44_100, 48_000];
/// the hi-res rates we know how to bring down
const HIRES: [u32; 6] = [88_200, 96_000, 176_400, 192_000, 352_800, 384_000];
/// filter reach either side, counted in output samples
const REACH: usize = 56;
/// kaiser window shape, roughly 80 dB of junk rejection
const BETA: f64 = 7.86;

/// the sizes involved in one conversion, cheap to work out without building the filter
struct Shape {
    /// input position moves by down/up samples for every output sample
    up: usize,
    down: usize,
    /// reach in input samples
    half: usize,
    /// where output sample 0 sits, a whole multiple of `down`
    lead: usize,
}

impl Shape {
    fn new(from: u32, to: u32) -> Self {
        let common = gcd(from as usize, to as usize);
        let (up, down) = (to as usize / common, from as usize / common);
        let half = (REACH * down).div_ceil(up);
        Shape { up, down, half, lead: half.div_ceil(down) * down }
    }

    /// input samples needed to make one full test stretch
    fn needs(&self) -> usize {
        self.lead + (SEGMENT_LEN * self.down).div_ceil(self.up) + self.half + 2
    }
}

// (input samples per stretch, how much faster than CD rate) for a hi-res rate.
// the length is a multiple of every `down`, and stretches are cut back to back from the start
// of the file, so each one begins on a spot that lines up
pub fn stretch(rate: u32) -> Option<(usize, usize)> {
    if !HIRES.contains(&rate) {
        return None;
    }
    let shapes = TARGETS.map(|to| Shape::new(rate, to));
    let longest = shapes.iter().map(Shape::needs).max()?;
    let multiple = shapes.iter().fold(1, |m, s| m / gcd(m, s.down) * s.down);
    Some((longest.next_multiple_of(multiple), rate as usize / 44_100))
}

pub struct Downsampler {
    shape: Shape,
    // one set of filter taps for each in-between position
    taps: Vec<Vec<f32>>,
}

impl Downsampler {
    pub fn new(from: u32, to: u32) -> Self {
        let shape = Shape::new(from, to);
        // a hair under the new top frequency, in cycles per input sample
        let cut = 0.485 * f64::from(to) / f64::from(from);
        let taps = (0..shape.up)
            .map(|phase| phase_taps(phase as f64 / shape.up as f64, shape.half, cut))
            .collect();
        Downsampler { shape, taps }
    }

    /// None if the stretch is too short to fill a test
    pub fn segment(&self, input: &Segment) -> Option<Segment> {
        if input.left.len() < self.shape.needs() {
            return None;
        }
        Some(Segment {
            left: self.channel(&input.left),
            right: input.right.as_ref().map(|r| self.channel(r)),
        })
    }

    fn channel(&self, input: &[f32]) -> Vec<f32> {
        let Shape { up, down, half, lead } = self.shape;
        (0..SEGMENT_LEN)
            .map(|k| {
                let position = k * down;
                let first = lead + position / up - half;
                let taps = &self.taps[position % up];
                input[first..first + taps.len()].iter().zip(taps).map(|(x, t)| x * t).sum()
            })
            .collect()
    }
}

// filter taps for an output sample sitting 'frac' of the way past an input sample
fn phase_taps(frac: f64, half: usize, cut: f64) -> Vec<f32> {
    let reach = half as f64;
    let taps: Vec<f64> = (0..2 * half + 2)
        .map(|i| {
            let away = i as f64 - reach - frac;
            let x = away / reach;
            if x.abs() > 1.0 {
                return 0.0;
            }
            let angle = 2.0 * PI * cut * away;
            let sinc = if angle.abs() < 1e-9 { 1.0 } else { angle.sin() / angle };
            sinc * bessel(BETA * (1.0 - x * x).sqrt())
        })
        .collect();
    // each set adds up to exactly 1 so levels dont wobble
    let sum: f64 = taps.iter().sum();
    taps.iter().map(|t| (t / sum) as f32).collect()
}

// modified bessel I0 (power series), only here for the kaiser window
fn bessel(x: f64) -> f64 {
    let (mut term, mut sum) = (1.0, 1.0);
    for k in 1..32 {
        term *= (x / (2.0 * f64::from(k))).powi(2);
        sum += term;
    }
    sum
}

fn gcd(a: usize, b: usize) -> usize {
    if b == 0 { a } else { gcd(b, a % b) }
}
