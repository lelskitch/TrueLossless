// Right hand panel: everything known about the selected file.

use eframe::egui::{self, RichText};
use truelossless::engine::grid::{self, GridHit};
use truelossless::engine::{Report, Verdict, WARNING};

use super::{App, picture, table, text, theme};

pub fn show(app: &mut App, ui: &mut egui::Ui) {
    let Some(item) = app.selected.and_then(|i| app.rows.get(i)) else {
        ui.add_space(40.0);
        ui.vertical_centered(|ui| {
            ui.label(RichText::new("Pick a file to see the details").color(theme::MUTED));
        });
        return;
    };
    let report = item.report.clone();
    let path = report.path.clone();

    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        ui.add_space(4.0);
        ui.add(egui::Label::new(RichText::new(text::file_name(&report)).size(17.0).strong()).wrap());
        let folder = path.parent().map(|p| p.display().to_string()).unwrap_or_default();
        ui.add(egui::Label::new(RichText::new(folder).size(11.0).color(theme::MUTED)).wrap());
        ui.add_space(6.0);

        ui.horizontal(|ui| {
            table::badge(ui, report.verdict);
            if report.confidence > 0 {
                ui.label(RichText::new(format!("{}% sure", report.confidence)).color(theme::MUTED));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("Show in Explorer").clicked() {
                    super::reveal(&path);
                }
            });
        });
        if !report.measured.source.is_empty() {
            ui.add(egui::Label::new(RichText::new(&report.measured.source).size(14.0)).wrap());
        }
        ui.add_space(6.0);

        card(ui, |ui| {
            comparison(ui, &report);
            if let Some(hit) = report.measured.grid {
                ui.add_space(8.0);
                fingerprint_meter(ui, hit);
            }
        });
        ui.add_space(6.0);

        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Why").strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("What do these mean?").clicked() {
                        app.help = true;
                    }
                });
            });
            for reason in &report.reasons {
                ui.horizontal_top(|ui| {
                    ui.label(RichText::new("•").color(theme::MUTED));
                    let mut text = RichText::new(reason);
                    if reason.starts_with(WARNING) {
                        text = text.color(theme::verdict_colour(Verdict::Suspect));
                    }
                    ui.add(egui::Label::new(text).wrap());
                });
            }
        });
        ui.add_space(6.0);

        if report.claimed.sample_rate > 0 {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Spectrogram").strong()).on_hover_text(
                    "Bright = loud, higher up = higher pitch.\n\
                     A flat black ceiling well below the top is the usual sign of a lossy source.",
                );
                if ui.small_button("Enlarge").clicked() {
                    app.enlarged = Some(path.clone());
                }
            });
            // take whatever is left of the panel so the whole picture is on screen
            let height = (ui.available_height() - 4.0).clamp(170.0, 340.0);
            app.pictures.show(ui, &path, height);
        }
    });
}

fn card(ui: &mut egui::Ui, contents: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(theme::CARD)
        .corner_radius(8)
        .inner_margin(10)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            contents(ui);
        });
}

// where the score sits between "normal" and "definitely been through an encoder".
// log scale, or the interesting low end gets squashed flat by scores near 100
fn fingerprint_meter(ui: &mut egui::Ui, hit: GridHit) {
    const TOP: f32 = 100.0;
    let place = |score: f32| (1.0 + score.clamp(0.0, TOP)).ln() / (1.0 + TOP).ln();

    let (area, response) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 46.0), egui::Sense::hover());
    let painter = ui.painter_at(area);
    let bar = egui::Rect::from_min_size(
        area.min + egui::vec2(0.0, 17.0),
        egui::vec2(area.width(), 8.0),
    );
    let x = |score: f32| bar.left() + bar.width() * place(score);

    let zones = [
        (0.0, grid::HINT, Verdict::Genuine),
        (grid::HINT, grid::CERTAIN, Verdict::Suspect),
        (grid::CERTAIN, TOP, Verdict::Fake),
    ];
    for (from, to, colour) in zones {
        let zone = egui::Rect::from_x_y_ranges(x(from)..=x(to), bar.y_range());
        painter.rect_filled(zone, 0, theme::verdict_colour(colour).gamma_multiply(0.55));
    }

    // this file's score: a tick through the bar with the number above it
    let at = x(hit.score);
    painter.vline(at, bar.top() - 3.0..=bar.bottom() + 3.0, egui::Stroke::new(3.0, theme::TEXT));
    let small = egui::FontId::proportional(11.0);
    let label = format!("score {:.0}", hit.score);
    // keep the words on screen at either end
    let anchor = match place(hit.score) {
        p if p < 0.15 => egui::Align2::LEFT_BOTTOM,
        p if p > 0.85 => egui::Align2::RIGHT_BOTTOM,
        _ => egui::Align2::CENTER_BOTTOM,
    };
    painter.text(egui::pos2(at, bar.top() - 4.0), anchor, label, small.clone(), theme::TEXT);

    let under = bar.bottom() + 5.0;
    let ends = [
        (bar.left(), egui::Align2::LEFT_TOP, "low = lossless-like"),
        (bar.right(), egui::Align2::RIGHT_TOP, "high = lossy"),
    ];
    for (px, anchor, words) in ends {
        painter.text(egui::pos2(px, under), anchor, words, small.clone(), theme::MUTED);
    }

    response.on_hover_text(format!(
        "How strongly one block position stands out. Under {} is normal, {} or more means a \
         lossy encoder was here. Higher = stronger evidence.",
        grid::HINT,
        grid::CERTAIN
    ));
}

// header values on the left, what the audio itself shows on the right
fn comparison(ui: &mut egui::Ui, report: &Report) {
    let c = &report.claimed;
    let m = &report.measured;
    let dash = || "–".to_string();

    egui::Grid::new("compare")
        .num_columns(3)
        .spacing([14.0, 5.0])
        .show(ui, |ui| {
            let head = |ui: &mut egui::Ui, s: &str| {
                ui.label(RichText::new(s).color(theme::MUTED).size(11.0));
            };
            head(ui, "");
            head(ui, "FILE SAYS");
            head(ui, "AUDIO SHOWS");
            ui.end_row();

            let mut row = |name: &str, says: String, shows: String| {
                ui.label(RichText::new(name).color(theme::MUTED));
                ui.label(says);
                ui.label(RichText::new(shows).strong());
                ui.end_row();
            };
            row(
                "Sample rate",
                if c.sample_rate > 0 { text::khz(c.sample_rate) } else { dash() },
                m.sample_rate.map_or_else(dash, |r| format!("{} is enough", text::khz(r))),
            );
            row(
                "Bit depth",
                c.bits.map_or_else(dash, |_| text::bits(report)),
                m.bits.map_or_else(dash, |b| format!("{b} bits in use")),
            );
            row(
                "Bitrate",
                if c.bitrate_kbps > 0 { format!("{} kbps", c.bitrate_kbps) } else { dash() },
                // the guess lives in the source text, repeat just the number here
                m.source
                    .split_once("similar to ")
                    .map_or_else(dash, |(_, rate)| format!("like {rate}")),
            );
            row(
                "Content up to",
                // not something the file states, just the most its sample rate can hold
                if c.sample_rate > 0 {
                    format!("{} max", text::khz(c.sample_rate / 2))
                } else {
                    dash()
                },
                match m.bandwidth_hz {
                    Some(hz) => format!("{:.1} kHz", hz / 1000.0),
                    // measured it, nothing to point at
                    None if m.sample_rate.is_some() => "no sharp cut-off".into(),
                    None => dash(),
                },
            );
            row(
                "Lossy fingerprint",
                dash(),
                match m.grid {
                    Some(g) if g.score >= grid::HINT => format!("{} found", g.codec.name()),
                    Some(_) => "none found".into(),
                    None => "not tested".into(),
                },
            );
        });

    if c.seconds > 0.0 {
        let channels = match c.channels {
            1 => "mono".to_string(),
            2 => "stereo".to_string(),
            n => format!("{n} channels"),
        };
        ui.label(
            RichText::new(format!(
                "{} · {} · {} · {}",
                picture::clock(c.seconds),
                channels,
                text::size(c.file_bytes),
                c.codec
            ))
            .size(11.0)
            .color(theme::MUTED),
        );
    }
}
