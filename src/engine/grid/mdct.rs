// AAC and Vorbis flavour of the grid test: one long 2048 sample MDCT every 1024 samples.
// The two codecs differ only in the window shape.

use std::f32::consts::PI;
use std::sync::Arc;

use realfft::num_complex::Complex32;
use realfft::num_traits::Zero;
use rustfft::{Fft, FftPlanner};

use super::segment::Segment;
use super::{Codec, holeyness, outlier_score, stereo_cost};

const HALF: usize = 1024;
const SIZE: usize = 2 * HALF;
/// blocks examined per line-up
const BLOCKS: usize = 8;
/// lines looked at, roughly 1.4 to 13.8 kHz
const LOW: usize = 64;
const HIGH: usize = 640;

/// 2048 samples in, 1024 coefficients out, using a 512 point complex FFT
struct Mdct {
    fft: Arc<dyn Fft<f32>>,
    pre: Vec<Complex32>,
    post: Vec<Complex32>,
}

impl Mdct {
    fn new() -> Self {
        let turn = |a: f32| Complex32::new(a.cos(), a.sin());
        Mdct {
            fft: FftPlanner::new().plan_fft_forward(HALF / 2),
            pre: (0..HALF / 2)
                .map(|n| turn(-PI * (n as f32 + 0.25) / HALF as f32))
                .collect(),
            post: (0..HALF / 2).map(|k| turn(-PI * k as f32 / HALF as f32)).collect(),
        }
    }

    fn run(&self, input: &[f32], window: &[f32], work: &mut Workspace, out: &mut [f32]) {
        let x = |i: usize| input[i] * window[i];
        let q = HALF / 2;
        // fold 2048 samples down to 1024 (standard MDCT -> DCT-IV trick)
        for n in 0..q {
            work.folded[n] = -x(3 * q - 1 - n) - x(3 * q + n);
            work.folded[q + n] = x(n) - x(HALF - 1 - n);
        }
        for n in 0..q {
            let pair = Complex32::new(work.folded[2 * n], work.folded[HALF - 1 - 2 * n]);
            work.buffer[n] = pair * self.pre[n];
        }
        self.fft.process_with_scratch(&mut work.buffer, &mut work.scratch);
        for k in 0..q {
            let z = work.buffer[k] * self.post[k];
            out[2 * k] = z.re;
            out[HALF - 1 - 2 * k] = -z.im;
        }
    }
}

struct Workspace {
    folded: Vec<f32>,
    buffer: Vec<Complex32>,
    scratch: Vec<Complex32>,
}

pub struct MdctGrid {
    mdct: Mdct,
    // (codec, window shape) to try
    windows: [(Codec, Vec<f32>); 3],
}

impl MdctGrid {
    pub fn new() -> Self {
        let phase = |n: usize| PI * (n as f32 + 0.5) / SIZE as f32;
        let sine: Vec<f32> = (0..SIZE).map(|n| phase(n).sin()).collect();
        let vorbis: Vec<f32> = (0..SIZE)
            .map(|n| (PI / 2.0 * phase(n).sin().powi(2)).sin())
            .collect();
        MdctGrid {
            mdct: Mdct::new(),
            // AAC may use either of its two windows
            windows: [(Codec::Aac, kbd_window()), (Codec::Aac, sine), (Codec::Vorbis, vorbis)],
        }
    }

    pub fn scores(&self, segment: &Segment) -> Vec<(Codec, f32)> {
        // the last block of the last line-up ends here
        let need = (HALF - 1) + (BLOCKS - 1) * HALF + SIZE;
        if segment.left.len() < need {
            return Vec::new();
        }
        let mut work = Workspace {
            folded: vec![0.0; HALF],
            buffer: vec![Complex32::zero(); HALF / 2],
            scratch: vec![Complex32::zero(); self.mdct.fft.get_inplace_scratch_len()],
        };
        let (mut left, mut right) = (vec![0.0; HALF], vec![0.0; HALF]);
        let (mut mid, mut side) = (vec![0.0; HIGH - LOW], vec![0.0; HIGH - LOW]);
        // same scaling as the prototype the thresholds came from
        let scale = |v: &mut [f32]| v.iter_mut().for_each(|c| *c /= 32.0);

        self.windows
            .iter()
            .map(|(codec, window)| {
                let mut values = vec![0.0f32; HALF];
                for (offset, value) in values.iter_mut().enumerate() {
                    for block in 0..BLOCKS {
                        let at = offset + block * HALF;
                        let input = &segment.left[at..at + SIZE];
                        self.mdct.run(input, window, &mut work, &mut left);
                        scale(&mut left);
                        *value += match &segment.right {
                            Some(r) => {
                                self.mdct.run(&r[at..at + SIZE], window, &mut work, &mut right);
                                scale(&mut right);
                                stereo_cost(&left[LOW..HIGH], &right[LOW..HIGH], &mut mid, &mut side)
                            }
                            None => 2.0 * holeyness(&left[LOW..HIGH]),
                        };
                    }
                }
                (*codec, outlier_score(&mut values))
            })
            .collect()
    }
}

/// Kaiser-Bessel derived window, alpha 4 (AAC's other window)
fn kbd_window() -> Vec<f32> {
    // zeroth order Bessel function, series expansion
    let bessel = |x: f64| {
        let (mut term, mut sum) = (1.0f64, 1.0f64);
        for k in 1..60 {
            term *= (x / (2.0 * k as f64)).powi(2);
            sum += term;
        }
        sum
    };
    let beta = std::f64::consts::PI * 4.0;
    let mut running = 0.0;
    let sums: Vec<f64> = (0..=HALF)
        .map(|n| {
            let r = 2.0 * n as f64 / HALF as f64 - 1.0;
            running += bessel(beta * (1.0 - r * r).sqrt());
            running
        })
        .collect();
    let half: Vec<f32> = (0..HALF).map(|n| (sums[n] / sums[HALF]).sqrt() as f32).collect();
    half.iter().chain(half.iter().rev()).copied().collect()
}
