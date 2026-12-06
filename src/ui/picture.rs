// Spectrogram: crunched on a background thread, drawn with axes in the side panel.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{Receiver, Sender, channel};

use eframe::egui::{self, Align2, Color32, ColorImage, FontId, Rect, Stroke, pos2, vec2};
use truelossless::engine::spectrum::{Spectrogram, q_to_db};
use truelossless::engine::{self, HIRES_EDGE_HZ, Verdict};

use super::theme;

const WIDTH: usize = 900;
const HEIGHT: usize = 440;
// pictures kept around so flicking back and forth is instant
const KEEP: usize = 8;

struct Drawn {
    image: ColorImage,
    nyquist: f32,
    seconds: f64,
    wall_hz: Option<f32>,
}

struct Ready {
    path: PathBuf,
    texture: egui::TextureHandle,
    nyquist: f32,
    seconds: f64,
    wall_hz: Option<f32>,
}

pub struct Pictures {
    sender: Sender<(PathBuf, Option<Drawn>)>,
    receiver: Receiver<(PathBuf, Option<Drawn>)>,
    ready: Vec<Ready>,
    working: Option<PathBuf>,
    failed: Vec<PathBuf>,
}

impl Default for Pictures {
    fn default() -> Self {
        let (sender, receiver) = channel();
        Pictures {
            sender,
            receiver,
            ready: Vec::new(),
            working: None,
            failed: Vec::new(),
        }
    }
}

impl Pictures {
    pub fn forget_all(&mut self) {
        self.ready.clear();
        self.failed.clear();
    }

    // collect finished pictures
    pub fn poll(&mut self, ctx: &egui::Context) {
        while let Ok((path, drawn)) = self.receiver.try_recv() {
            if self.working.as_ref() == Some(&path) {
                self.working = None;
            }
            match drawn {
                Some(d) => {
                    let texture =
                        ctx.load_texture("spectrogram", d.image, egui::TextureOptions::LINEAR);
                    self.ready.insert(
                        0,
                        Ready {
                            path,
                            texture,
                            nyquist: d.nyquist,
                            seconds: d.seconds,
                            wall_hz: d.wall_hz,
                        },
                    );
                    self.ready.truncate(KEEP);
                }
                None => self.failed.push(path),
            }
        }
    }

    fn request(&mut self, path: &Path, ctx: &egui::Context) {
        // one at a time, clicking down a list shouldn't spawn a pile of threads
        if self.working.is_some() {
            return;
        }
        self.working = Some(path.to_path_buf());
        let (path, sender, ctx) = (path.to_path_buf(), self.sender.clone(), ctx.clone());
        std::thread::spawn(move || {
            let drawn = std::panic::catch_unwind(|| draw_file(&path)).unwrap_or(None);
            let _ = sender.send((path, drawn));
            ctx.request_repaint();
        });
    }

    // paint the picture for `path`, filling the width, `height` points tall
    pub fn show(&mut self, ui: &mut egui::Ui, path: &Path, height: f32) {
        let width = ui.available_width();
        let (area, _) = ui.allocate_exact_size(vec2(width, height), egui::Sense::hover());
        let painter = ui.painter_at(area);
        let font = FontId::proportional(11.0);

        let Some(ready) = self.ready.iter().find(|r| r.path == path) else {
            painter.rect_filled(area, 4, theme::BACKGROUND);
            let message = if self.failed.iter().any(|p| p == path) {
                "No picture for this file"
            } else {
                self.request(path, ui.ctx());
                "Drawing spectrogram..."
            };
            painter.text(area.center(), Align2::CENTER_CENTER, message, font, theme::MUTED);
            return;
        };

        // leave room for the axis labels
        let plot = Rect::from_min_max(area.min + vec2(34.0, 4.0), area.max - vec2(4.0, 18.0));
        let full = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        painter.image(ready.texture.id(), plot, full, Color32::WHITE);

        let y_of = |hz: f32| plot.bottom() - hz / ready.nyquist * plot.height();
        let step = if ready.nyquist > 50_000.0 {
            20_000.0
        } else if ready.nyquist > 25_000.0 {
            10_000.0
        } else {
            5_000.0
        };
        let mut hz = 0.0;
        while hz < ready.nyquist {
            let y = y_of(hz);
            let label = format!("{:.0}k", hz / 1000.0);
            let at = pos2(plot.left() - 5.0, y);
            painter.text(at, Align2::RIGHT_CENTER, label, font.clone(), theme::MUTED);
            painter.hline(plot.left() - 3.0..=plot.left(), y, Stroke::new(1.0, theme::MUTED));
            hz += step;
        }
        for i in 0..=4 {
            let x = plot.left() + plot.width() * i as f32 / 4.0;
            let time = clock(ready.seconds * f64::from(i) / 4.0);
            let anchor = match i {
                0 => Align2::LEFT_TOP,
                4 => Align2::RIGHT_TOP,
                _ => Align2::CENTER_TOP,
            };
            painter.text(pos2(x, plot.bottom() + 3.0), anchor, time, font.clone(), theme::MUTED);
        }

        // dashed line where the content stops
        if let Some(wall) = ready.wall_hz {
            let y = y_of(wall);
            let dashes = egui::Shape::dashed_line(
                &[pos2(plot.left(), y), pos2(plot.right(), y)],
                Stroke::new(1.5, Color32::from_rgb(120, 230, 255)),
                7.0,
                5.0,
            );
            painter.extend(dashes);
            let label = format!("stops at {:.1} kHz", wall / 1000.0);
            let at = pos2(plot.right() - 4.0, y - 2.0);
            let text_rect = painter.text(
                at,
                Align2::RIGHT_BOTTOM,
                &label,
                font.clone(),
                Color32::TRANSPARENT,
            );
            painter.rect_filled(text_rect.expand(2.0), 2, Color32::from_black_alpha(190));
            let colour = Color32::from_rgb(120, 230, 255);
            painter.text(at, Align2::RIGHT_BOTTOM, label, font, colour);
        }
    }
}

pub fn clock(seconds: f64) -> String {
    let s = seconds.round() as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

fn draw_file(path: &Path) -> Option<Drawn> {
    let analysis = engine::analyse(path, &AtomicBool::new(false));
    let spec = analysis.spectrogram?;
    if spec.frames() == 0 {
        return None;
    }
    // only mark a wall that actually mattered to the verdict. softer ones count in hi-res
    let report = &analysis.report;
    let softer_counts =
        report.verdict == Verdict::Inflated && report.claimed.sample_rate >= 88_200;
    let content_hz = report.measured.bandwidth_hz;
    let wall_hz = analysis
        .bandwidth
        .and_then(|b| b.wall)
        .filter(|w| content_hz == Some(w.hz))
        .filter(|w| w.drop_db >= 18.0 || (softer_counts && w.hz < HIRES_EDGE_HZ))
        .map(|w| w.hz);
    Some(Drawn {
        image: paint(&spec),
        nyquist: spec.sample_rate as f32 / 2.0,
        seconds: analysis.report.claimed.seconds,
        wall_hz,
    })
}

// squash frames x bins down to WIDTH x HEIGHT, low frequencies at the bottom
fn paint(spec: &Spectrogram) -> ColorImage {
    let width = spec.frames().min(WIDTH);
    let colours = palette();
    let mut pixels = vec![Color32::BLACK; width * HEIGHT];
    let mut column = vec![0u32; spec.bins];
    for x in 0..width {
        let first = x * spec.frames() / width;
        let last = ((x + 1) * spec.frames() / width).max(first + 1);
        column.fill(0);
        for f in first..last {
            for (total, &q) in column.iter_mut().zip(spec.frame(f)) {
                *total += u32::from(q);
            }
        }
        for y in 0..HEIGHT {
            let low = (HEIGHT - 1 - y) * spec.bins / HEIGHT;
            let high = ((HEIGHT - y) * spec.bins / HEIGHT).max(low + 1);
            // loudest bin in the slot, so thin lines don't vanish
            let peak = column[low..high].iter().copied().max().unwrap_or(0);
            let q = (peak / (last - first) as u32) as u8;
            pixels[y * width + x] = colours[q as usize];
        }
    }
    ColorImage::new([width, HEIGHT], pixels)
}

// stored loudness byte -> heat colour (black, purple, red, orange, yellow, white)
fn palette() -> [Color32; 256] {
    const STOPS: [[f32; 3]; 7] = [
        [0.0, 0.0, 0.0],
        [18.0, 8.0, 60.0],
        [90.0, 10.0, 120.0],
        [200.0, 20.0, 60.0],
        [250.0, 100.0, 0.0],
        [255.0, 205.0, 30.0],
        [255.0, 255.0, 220.0],
    ];
    std::array::from_fn(|q| {
        // -140 dB and below is black, -20 dB and above is white
        let t = ((q_to_db(q as u8) + 140.0) / 120.0).clamp(0.0, 1.0) * (STOPS.len() - 1) as f32;
        let i = (t as usize).min(STOPS.len() - 2);
        let f = t - i as f32;
        let mix = |c: usize| (STOPS[i][c] + (STOPS[i + 1][c] - STOPS[i][c]) * f) as u8;
        Color32::from_rgb(mix(0), mix(1), mix(2))
    })
}
