// The results list.

use eframe::egui::{self, Align, Layout, RichText};
use egui_extras::{Column, TableBuilder};
use truelossless::engine::Verdict;

use super::{App, SortKey, text, theme};

const ROW_HEIGHT: f32 = 38.0;

// coloured pill with the verdict in it
pub fn badge(ui: &mut egui::Ui, verdict: Verdict) {
    let colour = theme::verdict_colour(verdict);
    egui::Frame::new()
        .fill(colour.gamma_multiply(0.18))
        .corner_radius(9)
        .inner_margin(egui::Margin::symmetric(8, 2))
        .show(ui, |ui| {
            ui.label(RichText::new(verdict.label()).color(colour).strong().size(12.0));
        });
}

// things a click in the table asked for, applied after drawing
enum Action {
    Select(usize),
    Tick(usize, bool),
    Reveal(usize),
    Copy(usize),
    Rescan(usize),
    Remove(usize),
}

pub fn show(app: &mut App, ui: &mut egui::Ui) {
    let mut actions = Vec::new();
    let mut new_sort = None;
    let scroll_to = app.scroll_to.take();

    let mut table = TableBuilder::new(ui)
        .striped(true)
        .sense(egui::Sense::click())
        .cell_layout(Layout::left_to_right(Align::Center))
        .column(Column::exact(24.0))
        .column(Column::exact(86.0))
        .column(Column::remainder().at_least(150.0).clip(true))
        .column(Column::initial(165.0).at_least(80.0).clip(true).resizable(true))
        .column(Column::initial(255.0).at_least(100.0).clip(true).resizable(true))
        .column(Column::exact(44.0));
    if let Some(row) = scroll_to {
        table = table.scroll_to_row(row, None);
    }

    table
        .header(24.0, |mut header| {
            header.col(|_| {});
            for (title, key) in [
                ("Verdict", SortKey::Verdict),
                ("File", SortKey::Name),
                ("File says", SortKey::Claimed),
                ("Audio shows", SortKey::Source),
                ("Sure", SortKey::Confidence),
            ] {
                let (_, cell) = header.col(|ui| {
                    let label = RichText::new(title).color(theme::MUTED).strong();
                    // not selectable, or the text swallows the click
                    ui.add(egui::Label::new(label).selectable(false));
                    if app.sort.0 == key {
                        sort_arrow(ui, app.sort.1);
                    }
                });
                // the whole cell is the button: title, arrow and the space around them
                if cell.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    new_sort = Some(key);
                }
            }
        })
        .body(|body| {
            body.rows(ROW_HEIGHT, app.visible.len(), |mut row| {
                let position = row.index();
                let index = app.visible[position];
                let item = &app.rows[index];
                let report = &item.report;
                row.set_selected(app.selected == Some(index));

                row.col(|ui| {
                    // the stock unticked box all but vanishes on a dark stripe
                    ui.visuals_mut().widgets.inactive.bg_stroke =
                        egui::Stroke::new(1.0, theme::MUTED);
                    let mut ticked = item.ticked;
                    if ui.checkbox(&mut ticked, "").changed() {
                        actions.push(Action::Tick(index, ticked));
                    }
                });
                row.col(|ui| badge(ui, report.verdict));
                row.col(|ui| {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.add_space(3.0);
                        line(ui, RichText::new(text::file_name(report)));
                        let folder = text::folder(report, item.root.as_deref());
                        line(ui, RichText::new(folder).size(11.0).color(theme::MUTED));
                    });
                });
                row.col(|ui| line(ui, RichText::new(text::claimed(report)).color(theme::MUTED)));
                row.col(|ui| {
                    // errors and skips have no source, show the reason instead
                    let shown = if report.measured.source.is_empty() {
                        report.reasons.first().map_or("", String::as_str)
                    } else {
                        &report.measured.source
                    };
                    if report.damaged() {
                        let amber = theme::verdict_colour(Verdict::Suspect);
                        ui.label(RichText::new("Damaged").color(amber).strong().size(12.0));
                    }
                    line(ui, RichText::new(shown));
                });
                row.col(|ui| {
                    if report.confidence > 0 {
                        ui.label(RichText::new(format!("{}%", report.confidence)).color(theme::MUTED));
                    }
                });

                let response = row.response();
                if response.clicked() || response.secondary_clicked() {
                    actions.push(Action::Select(index));
                }
                if response.double_clicked() {
                    actions.push(Action::Reveal(index));
                }
                response.context_menu(|ui| {
                    if ui.button("Show in Explorer").clicked() {
                        actions.push(Action::Reveal(index));
                        ui.close();
                    }
                    if ui.button("Copy full path").clicked() {
                        actions.push(Action::Copy(index));
                        ui.close();
                    }
                    if ui.button("Scan again").clicked() {
                        actions.push(Action::Rescan(index));
                        ui.close();
                    }
                    if ui.button("Remove from list (file stays)").clicked() {
                        actions.push(Action::Remove(index));
                        ui.close();
                    }
                });
            });
        });

    if let Some(key) = new_sort {
        app.sort_by(key);
    }
    for action in actions {
        match action {
            Action::Select(i) => app.selected = Some(i),
            Action::Tick(i, on) => app.rows[i].ticked = on,
            Action::Reveal(i) => super::reveal(&app.rows[i].report.path),
            Action::Copy(i) => ui
                .ctx()
                .copy_text(app.rows[i].report.path.display().to_string()),
            Action::Rescan(i) => app.rescan(i),
            Action::Remove(i) => {
                app.remove_rows(&[i]);
                // indexes just shifted, ignore the rest of this frame's clicks
                break;
            }
        }
    }
}

// little triangle, drawn rather than typed: the built in fonts lack the arrows
fn sort_arrow(ui: &mut egui::Ui, ascending: bool) {
    let (r, _) = ui.allocate_exact_size(egui::vec2(8.0, 6.0), egui::Sense::hover());
    // clockwise, or the edges render funny
    let points = if ascending {
        vec![r.center_top(), r.right_bottom(), r.left_bottom()]
    } else {
        vec![r.left_top(), r.right_top(), r.center_bottom()]
    };
    let shape = egui::Shape::convex_polygon(points, theme::MUTED, egui::Stroke::NONE);
    ui.painter().add(shape);
}

// single line of text, cut off with ... when the column is too narrow
fn line(ui: &mut egui::Ui, text: RichText) {
    ui.add(egui::Label::new(text).truncate().selectable(false));
}
