// how many bits are actually doing something?
// 16 bit audio padded into 24 bit leaves the bottom 8 bits dead, which is easy to prove.

#[derive(Default)]
pub struct BitScan {
    // every sample OR'd together - trailing zeros = bits never used
    any_bits: u32,
    // biggest step size that every sample sits on (catches padding + DC offset)
    first: Option<i32>,
    step: u32,
    // float files: do all values land exactly on a 16 / 24 bit grid?
    is_float: bool,
    float_heard: bool,
    off_grid16: bool,
    off_grid24: bool,
}

impl BitScan {
    pub fn ints(&mut self, samples: &[i32]) {
        for &s in samples {
            self.any_bits |= s as u32;
            let first = *self.first.get_or_insert(s);
            let diff = s.abs_diff(first);
            if self.step == 0 || diff % self.step != 0 {
                self.step = gcd(self.step, diff);
            }
        }
    }

    pub fn floats(&mut self, samples: &[f64]) {
        self.is_float = true;
        for &s in samples {
            self.float_heard |= s != 0.0;
            self.off_grid16 |= (s * 32768.0).fract() != 0.0;
            self.off_grid24 |= (s * 8_388_608.0).fract() != 0.0;
        }
    }

    // bits in real use. None = pure silence, nothing to measure
    pub fn used_bits(&self) -> Option<u32> {
        if self.is_float {
            return match (self.float_heard, self.off_grid16, self.off_grid24) {
                (false, ..) => None,
                (_, false, _) => Some(16),
                (_, true, false) => Some(24),
                _ => Some(32),
            };
        }
        if self.any_bits == 0 || self.step == 0 {
            return None;
        }
        let from_padding = 32 - self.any_bits.trailing_zeros();
        let from_step = 32 - self.step.ilog2();
        Some(from_padding.min(from_step))
    }
}

fn gcd(mut a: u32, mut b: u32) -> u32 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}
