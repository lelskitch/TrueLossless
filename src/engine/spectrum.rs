// Short-time FFT over the whole file. Frames are stored as one byte per bin so even
// long hi-res tracks stay small in memory.

use std::sync::Arc;

use realfft::num_complex::Complex32;
use realfft::{RealFftPlanner, RealToComplex};

/// past this many frames we throw away every other one and double the spacing
const MAX_FRAMES: usize = 6000;
const FLOOR_DB: f32 = -180.0;

/// stored byte -> dB relative to a full scale sine
pub fn q_to_db(q: u8) -> f32 {
    f32::from(q) * (-FLOOR_DB / 255.0) + FLOOR_DB
}

fn db_to_q(db: f32) -> u8 {
    ((db - FLOOR_DB) * (255.0 / -FLOOR_DB)).round().clamp(0.0, 255.0) as u8
}

#[derive(Clone)]
pub struct Spectrogram {
    pub sample_rate: u32,
    pub fft_size: usize,
    /// bins per frame (fft_size/2 + 1)
    pub bins: usize,
    /// frames * bins, row = one moment in time
    pub data: Vec<u8>,
    /// loudness of each frame in dBFS
    pub levels: Vec<f32>,
}

impl Spectrogram {
    pub fn frames(&self) -> usize {
        self.levels.len()
    }
    pub fn frame(&self, i: usize) -> &[u8] {
        &self.data[i * self.bins..(i + 1) * self.bins]
    }
    pub fn bin_hz(&self) -> f32 {
        self.sample_rate as f32 / self.fft_size as f32
    }
}

pub struct SpectrumBuilder {
    out: Spectrogram,
    channels: usize,
    hop: usize,
    window: Vec<f32>,
    fft: Arc<dyn RealToComplex<f32>>,
    pending: Vec<Vec<f32>>,
    /// only every Nth frame is kept once the file gets long
    stride: usize,
    seen: usize,
    // scratch space, reused every frame
    input: Vec<f32>,
    freq: Vec<Complex32>,
    scratch: Vec<Complex32>,
    power: Vec<f32>,
}

impl SpectrumBuilder {
    pub fn new(sample_rate: u32, channels: usize) -> Self {
        // bigger FFT for hi-res so each bin stays ~11 Hz wide
        let fft_size = match sample_rate {
            0..=50_000 => 4096,
            50_001..=100_000 => 8192,
            _ => 16384,
        };
        let bins = fft_size / 2 + 1;
        // 4-term Blackman-Harris: very low leakage, so loud bass doesnt fill in the top end
        let window = (0..fft_size)
            .map(|i| {
                let x = std::f32::consts::TAU * i as f32 / fft_size as f32;
                0.35875 - 0.48829 * x.cos() + 0.14128 * (2.0 * x).cos() - 0.01168 * (3.0 * x).cos()
            })
            .collect();
        let fft = RealFftPlanner::<f32>::new().plan_fft_forward(fft_size);
        SpectrumBuilder {
            out: Spectrogram {
                sample_rate,
                fft_size,
                bins,
                data: Vec::new(),
                levels: Vec::new(),
            },
            channels,
            hop: fft_size / 2,
            window,
            pending: vec![Vec::with_capacity(fft_size * 2); channels],
            stride: 1,
            seen: 0,
            input: fft.make_input_vec(),
            freq: fft.make_output_vec(),
            scratch: fft.make_scratch_vec(),
            power: vec![0.0; bins],
            fft,
        }
    }

    /// interleaved samples, -1.0 to 1.0
    pub fn push(&mut self, interleaved: &[f32]) {
        for frame in interleaved.chunks_exact(self.channels) {
            for (ch, &s) in self.pending.iter_mut().zip(frame) {
                // NaN from a broken float file would poison everything
                ch.push(if s.is_finite() { s } else { 0.0 });
            }
            if self.pending[0].len() == self.out.fft_size {
                if self.seen.is_multiple_of(self.stride) {
                    self.add_frame();
                }
                self.seen += 1;
                for ch in &mut self.pending {
                    ch.drain(..self.hop);
                }
            }
        }
    }

    fn add_frame(&mut self) {
        let n = self.out.fft_size;
        self.power.fill(0.0);
        let mut energy = 0.0f32;
        // average the POWER of each channel, mixing the audio first could cancel things out
        for ch in &self.pending {
            for ((input, &s), &w) in self.input.iter_mut().zip(&ch[..n]).zip(&self.window) {
                energy += s * s;
                *input = s * w;
            }
            self.fft
                .process_with_scratch(&mut self.input, &mut self.freq, &mut self.scratch)
                .expect("fft buffers are sized by the planner");
            for (p, c) in self.power.iter_mut().zip(&self.freq) {
                *p += c.norm_sqr();
            }
        }
        let full_scale = (self.window.iter().sum::<f32>() / 2.0).powi(2);
        let scale = 1.0 / (full_scale * self.channels as f32);
        self.out
            .data
            .extend(self.power.iter().map(|&p| db_to_q(10.0 * (p * scale + 1e-30).log10())));
        let mean = energy / (n * self.channels) as f32;
        self.out.levels.push(10.0 * (mean + 1e-20).log10());

        if self.out.frames() >= MAX_FRAMES {
            self.thin_out();
        }
    }

    /// keep frames 0,2,4.. and sample half as often from here on
    fn thin_out(&mut self) {
        let bins = self.out.bins;
        let kept = self.out.frames() / 2;
        for i in 1..kept {
            self.out.data.copy_within(i * 2 * bins..(i * 2 + 1) * bins, i * bins);
            self.out.levels[i] = self.out.levels[i * 2];
        }
        self.out.data.truncate(kept * bins);
        self.out.levels.truncate(kept);
        self.stride *= 2;
    }

    pub fn finish(self) -> Spectrogram {
        self.out
    }
}
