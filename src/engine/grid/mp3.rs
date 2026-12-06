// MP3 flavour of the grid test: 32 band filterbank, then an 18 line MDCT per band,
// exactly as ISO/IEC 11172-3 describes the encoder.

use std::f32::consts::PI;

use super::segment::Segment;
use super::{holeyness, outlier_score, stereo_cost};

// blocks ("granules") of 576 samples examined per line-up
const GRANULES: usize = 24;
// filter bands looked at, roughly 0.7 to 14 kHz (needs one extra each side for alias)
const FIRST_BAND: usize = 1;
const LAST_BAND: usize = 20;
const USED_BANDS: usize = 18;
const LINES: usize = USED_BANDS * 18;

// ISO 11172-3 filter window x65536: first half plus the middle value, rest mirrors it
#[rustfmt::skip]
const HALF_WINDOW: [i32; 257] = [
    0, -1, -1, -1, -1, -1, -1, -2, -2, -2, -2, -3, -3, -4, -4, -5,
    -5, -6, -7, -7, -8, -9, -10, -11, -13, -14, -16, -17, -19, -21, -24, -26,
    -29, -31, -35, -38, -41, -45, -49, -53, -58, -63, -68, -73, -79, -85, -91, -97,
    -104, -111, -117, -125, -132, -139, -147, -154, -161, -169, -176, -183, -190, -196, -202, -208,
    213, 218, 222, 225, 227, 228, 228, 227, 224, 221, 215, 208, 200, 189, 177, 163,
    146, 127, 106, 83, 57, 29, -2, -36, -72, -111, -153, -197, -244, -294, -347, -401,
    -459, -519, -581, -645, -711, -779, -848, -919, -991, -1064, -1137, -1210, -1283, -1356, -1428, -1498,
    -1567, -1634, -1698, -1759, -1817, -1870, -1919, -1962, -2001, -2032, -2057, -2075, -2085, -2087, -2080, -2063,
    2037, 2000, 1952, 1893, 1822, 1739, 1644, 1535, 1414, 1280, 1131, 970, 794, 605, 402, 185,
    -45, -288, -545, -814, -1095, -1388, -1692, -2006, -2330, -2663, -3004, -3351, -3705, -4063, -4425, -4788,
    -5153, -5517, -5879, -6237, -6589, -6935, -7271, -7597, -7910, -8209, -8491, -8755, -8998, -9219, -9416, -9585,
    -9727, -9838, -9916, -9959, -9966, -9935, -9863, -9750, -9592, -9389, -9139, -8840, -8492, -8092, -7640, -7134,
    6574, 5959, 5288, 4561, 3776, 2935, 2037, 1082, 70, -998, -2122, -3300, -4533, -5818, -7154, -8540,
    -9975, -11455, -12980, -14548, -16155, -17799, -19478, -21189, -22929, -24694, -26482, -28289, -30112, -31947, -33791, -35640,
    -37489, -39336, -41176, -43006, -44821, -46617, -48390, -50137, -51853, -53534, -55178, -56778, -58333, -59838, -61289, -62684,
    -64019, -65290, -66494, -67629, -68692, -69679, -70590, -71420, -72169, -72835, -73415, -73908, -74313, -74630, -74856, -74992,
    75038,
];

// alias reduction constants from the standard
const ALIAS: [f32; 8] = [-0.6, -0.535, -0.33, -0.185, -0.095, -0.041, -0.0142, -0.0037];

pub struct Mp3Grid {
    /// analysis window, 512 taps
    window: [f32; 512],
    /// 64 -> 32 band matrix
    matrix: Vec<[f32; 64]>,
    /// MDCT basis with window baked in, [even/odd band][time][line]
    basis: [[[f32; 18]; 36]; 2],
    butterfly: [(f32, f32); 8],
}

impl Mp3Grid {
    pub fn new() -> Self {
        let mut window = [0.0f32; 512];
        for (i, &v) in HALF_WINDOW.iter().enumerate() {
            // analysis window = synthesis window / 32
            let value = v as f32 / 65536.0 / 32.0;
            window[i] = value;
            if i > 0 {
                window[512 - i] = if i % 64 == 0 { value } else { -value };
            }
        }
        let matrix = (0..32)
            .map(|band| {
                std::array::from_fn(|k| {
                    ((2 * band + 1) as f32 * (k as f32 - 16.0) * PI / 64.0).cos()
                })
            })
            .collect();
        let basis = std::array::from_fn(|odd_band| {
            std::array::from_fn(|t| {
                // odd bands come out frequency-flipped, undo by negating every other sample
                let flip = if odd_band == 1 && t % 2 == 1 { -1.0 } else { 1.0 };
                let shape = (PI / 36.0 * (t as f32 + 0.5)).sin();
                std::array::from_fn(|line| {
                    flip * shape * (PI / 72.0 * ((2 * t + 19) * (2 * line + 1)) as f32).cos()
                })
            })
        });
        let butterfly = ALIAS.map(|c| {
            let scale = (1.0 + c * c).sqrt();
            (1.0 / scale, c / scale)
        });
        Mp3Grid {
            window,
            matrix,
            basis,
            butterfly,
        }
    }

    /// split into 32 bands, one row per 32 input samples
    fn filterbank(&self, x: &[f32]) -> Vec<[f32; 32]> {
        let slots = (x.len().saturating_sub(512)) / 32 + 1;
        (0..slots)
            .map(|slot| {
                let chunk = &x[slot * 32..slot * 32 + 512];
                let mut folded = [0.0f32; 64];
                for i in 0..512 {
                    // the standard feeds samples newest-first
                    folded[i % 64] += chunk[511 - i] * self.window[i];
                }
                std::array::from_fn(|band| {
                    self.matrix[band].iter().zip(&folded).map(|(m, f)| m * f).sum()
                })
            })
            .collect()
    }

    // MDCT lines of one granule starting at `slot`, as the encoder would see them
    fn granule(&self, bands: &[[f32; 32]], slot: usize, out: &mut [f32; LINES]) {
        let mut x = [[0.0f32; 18]; LAST_BAND + 1];
        for band in FIRST_BAND..=LAST_BAND {
            let basis = &self.basis[band & 1];
            for t in 0..36 {
                let s = bands[slot + t][band];
                for line in 0..18 {
                    x[band][line] += s * basis[t][line];
                }
            }
        }
        // alias reduction between neighbouring bands
        for band in FIRST_BAND + 1..=LAST_BAND {
            for (i, &(cs, ca)) in self.butterfly.iter().enumerate() {
                let (up, down) = (x[band - 1][17 - i], x[band][i]);
                x[band - 1][17 - i] = up * cs + down * ca;
                x[band][i] = down * cs - up * ca;
            }
        }
        for (i, line) in out.iter_mut().enumerate() {
            *line = x[FIRST_BAND + 1 + i / 18][i % 18];
        }
    }

    pub fn score(&self, segment: &Segment) -> f32 {
        // slots needed for GRANULES granules at any of the 18 shifts
        let need = (GRANULES + 3) * 18 * 32 + 512 + 32;
        if segment.left.len() < need {
            return 0.0;
        }
        // 576 possible line-ups = 32 sample offsets x 18 slot offsets
        let mut values = vec![0.0f32; 576];
        let (mut left, mut right) = ([0.0; LINES], [0.0; LINES]);
        let (mut mid, mut side) = ([0.0; LINES], [0.0; LINES]);
        for phase in 0..32 {
            let bands_l = self.filterbank(&segment.left[phase..need]);
            let bands_r = segment.right.as_ref().map(|r| self.filterbank(&r[phase..need]));
            for shift in 0..18 {
                let mut total = 0.0;
                for g in 0..GRANULES {
                    let slot = shift + 18 * g;
                    self.granule(&bands_l, slot, &mut left);
                    total += match &bands_r {
                        Some(bands_r) => {
                            self.granule(bands_r, slot, &mut right);
                            stereo_cost(&left, &right, &mut mid, &mut side)
                        }
                        None => 2.0 * holeyness(&left),
                    };
                }
                values[phase + 32 * shift] = total;
            }
        }
        outlier_score(&mut values)
    }
}
