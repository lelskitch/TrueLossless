// App state and the window layout.

mod detail;
mod help;
mod picture;
mod table;
mod text;
pub mod theme;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use eframe::egui::{self, RichText};
use truelossless::actions::{self, MoveResult, Moved};
use truelossless::engine::{self, Report, Verdict};
use truelossless::scan::{Event, Scanner};

#[derive(Clone)]
struct Item {
    report: Report,
    // folder that was scanned to find it, keeps the layout when moving
    root: Option<PathBuf>,
    ticked: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SortKey {
    Verdict,
    Name,
    Claimed,
    Source,
    Confidence,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Filter {
    All,
    Fake,
    Suspect,
    Inflated,
    Genuine,
    Other,
}

impl Filter {
    fn matches(self, v: Verdict) -> bool {
        match self {
            Filter::All => true,
            Filter::Fake => v == Verdict::Fake,
            Filter::Suspect => v == Verdict::Suspect,
            Filter::Inflated => v == Verdict::Inflated,
            Filter::Genuine => v == Verdict::Genuine,
            Filter::Other => matches!(v, Verdict::Unknown | Verdict::Error),
        }
    }
}

enum Dialog {
    ConfirmMove {
        files: Vec<(PathBuf, Option<PathBuf>)>,
        destination: PathBuf,
    },
    Message {
        title: String,
        body: String,
    },
}

// a move (or undo) running in the background
struct Moving {
    undo: bool,
    count: usize,
    result: Receiver<MoveResult>,
}

pub struct App {
    scanner: Scanner,
    rows: Vec<Item>,
    by_path: HashMap<PathBuf, usize>,
    // folder searches that haven't reported back yet
    looking: usize,
    // files found / finished in the current run
    queued: usize,
    done: usize,
    moving: Option<Moving>,
    filter: Filter,
    search: String,
    sort: (SortKey, bool),
    // row indexes that pass the filter, in display order
    visible: Vec<usize>,
    dirty: bool,
    selected: Option<usize>,
    scroll_to: Option<usize>,
    pictures: picture::Pictures,
    enlarged: Option<PathBuf>,
    // "what do these mean?" window is up
    help: bool,
    dialog: Option<Dialog>,
    last_move: Vec<Moved>,
    // rows of the last move, so undo can put them straight back as they were
    parked: Vec<Item>,
    note: String,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, startup: Vec<PathBuf>) -> Self {
        theme::apply(&cc.egui_ctx);
        let ctx = cc.egui_ctx.clone();
        let mut app = App {
            scanner: Scanner::new(move || ctx.request_repaint()),
            rows: Vec::new(),
            by_path: HashMap::new(),
            looking: 0,
            queued: 0,
            done: 0,
            moving: None,
            filter: Filter::All,
            search: String::new(),
            // worst offenders first
            sort: (SortKey::Verdict, true),
            visible: Vec::new(),
            dirty: false,
            selected: None,
            scroll_to: None,
            pictures: picture::Pictures::default(),
            enlarged: None,
            help: false,
            dialog: None,
            last_move: Vec::new(),
            parked: Vec::new(),
            note: String::new(),
        };
        app.add(startup);
        app
    }

    fn scanning(&self) -> bool {
        self.looking > 0 || self.done < self.queued
    }

    fn add(&mut self, paths: Vec<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        // fresh progress bar unless a scan is already running
        if !self.scanning() {
            self.queued = 0;
            self.done = 0;
        }
        self.note.clear();
        self.looking += 1;
        self.scanner.add(paths);
    }

    fn cancel(&mut self) {
        self.scanner.cancel();
        self.looking = 0;
        self.queued = self.done;
        self.note = "Scan cancelled".into();
    }

    fn receive(&mut self) {
        // cap per frame so a flood of results can't freeze the window
        for _ in 0..500 {
            let Some(event) = self.scanner.next_event() else { break };
            match event {
                Event::Searched { queued, passed } => {
                    self.looking = self.looking.saturating_sub(1);
                    self.queued += queued;
                    self.note = text::search_note(queued, passed);
                }
                Event::Done { report, root } => {
                    self.done = (self.done + 1).min(self.queued);
                    self.insert(*report, root);
                }
            }
        }
    }

    fn insert(&mut self, report: Report, root: Option<PathBuf>) {
        self.dirty = true;
        match self.by_path.get(&report.path) {
            Some(&i) => {
                self.rows[i].report = report;
                self.rows[i].root = root.or(self.rows[i].root.take());
            }
            None => {
                self.by_path.insert(report.path.clone(), self.rows.len());
                self.rows.push(Item {
                    report,
                    root,
                    ticked: false,
                });
                // a lone file gets opened straight away
                if self.rows.len() == 1 && self.queued == 1 {
                    self.selected = Some(0);
                }
            }
        }
    }

    fn rescan(&mut self, index: usize) {
        let path = self.rows[index].report.path.clone();
        self.pictures.forget_all();
        self.add(vec![path]);
    }

    fn remove_rows(&mut self, indexes: &[usize]) {
        let selected_path = self.selected.map(|i| self.rows[i].report.path.clone());
        let mut keep = 0..;
        self.rows.retain(|_| !indexes.contains(&keep.next().unwrap_or_default()));
        self.by_path = self
            .rows
            .iter()
            .enumerate()
            .map(|(i, item)| (item.report.path.clone(), i))
            .collect();
        self.selected = selected_path.and_then(|p| self.by_path.get(&p).copied());
        self.visible.clear();
        self.dirty = true;
        self.refresh();
    }

    fn clear(&mut self) {
        self.cancel();
        self.rows.clear();
        self.by_path.clear();
        self.visible.clear();
        self.selected = None;
        self.enlarged = None;
        self.pictures.forget_all();
        self.queued = 0;
        self.done = 0;
        self.note.clear();
    }

    fn sort_by(&mut self, key: SortKey) {
        self.sort = match self.sort {
            (k, ascending) if k == key => (key, !ascending),
            _ => (key, true),
        };
        self.dirty = true;
    }

    // rebuild the visible list after anything changed
    fn refresh(&mut self) {
        if !self.dirty {
            return;
        }
        self.dirty = false;
        let needle = self.search.to_lowercase();
        let mut visible: Vec<usize> = (0..self.rows.len())
            .filter(|&i| {
                let r = &self.rows[i].report;
                self.filter.matches(r.verdict)
                    && (needle.is_empty()
                        || r.path.to_string_lossy().to_lowercase().contains(&needle))
            })
            .collect();

        let (key, ascending) = self.sort;
        let order = |v: Verdict| match v {
            Verdict::Fake => 0,
            Verdict::Suspect => 1,
            Verdict::Inflated => 2,
            Verdict::Error => 3,
            Verdict::Unknown => 4,
            Verdict::Genuine => 5,
        };
        visible.sort_by(|&a, &b| {
            let (a, b) = (&self.rows[a].report, &self.rows[b].report);
            let main = match key {
                SortKey::Verdict => order(a.verdict).cmp(&order(b.verdict)),
                SortKey::Name => a.path.file_name().cmp(&b.path.file_name()),
                SortKey::Claimed => (a.claimed.sample_rate, a.claimed.bits)
                    .cmp(&(b.claimed.sample_rate, b.claimed.bits)),
                SortKey::Source => a.measured.source.cmp(&b.measured.source),
                SortKey::Confidence => a.confidence.cmp(&b.confidence),
            };
            let main = if ascending { main } else { main.reverse() };
            main.then_with(|| a.path.cmp(&b.path))
        });
        self.visible = visible;
    }

    fn pick_files(&mut self, frame: &eframe::Frame) {
        let picked = rfd::FileDialog::new()
            .set_parent(frame)
            .set_title("Add files (Ctrl or Shift click for several)")
            .add_filter("Lossless audio", engine::EXTENSIONS)
            .add_filter("All files", &["*"])
            .pick_files();
        if let Some(paths) = picked {
            self.add(paths);
        }
    }

    fn pick_folder(&mut self, frame: &eframe::Frame) {
        // folderS, so a batch of albums / artists can go in one go
        let picked = rfd::FileDialog::new()
            .set_parent(frame)
            .set_title("Add folders (Ctrl or Shift click for several)")
            .pick_folders();
        if let Some(folders) = picked {
            self.add(folders);
        }
    }

    fn export(&mut self, frame: &eframe::Frame) {
        let Some(target) = rfd::FileDialog::new()
            .set_parent(frame)
            .add_filter("CSV", &["csv"])
            .set_file_name("truelossless-report.csv")
            .save_file()
        else {
            return;
        };
        let reports: Vec<&Report> = self.visible.iter().map(|&i| &self.rows[i].report).collect();
        self.note = match actions::write_csv(&target, &reports) {
            Ok(()) => format!("Saved {} rows to {}", reports.len(), target.display()),
            Err(e) => format!("Couldn't save the report: {e}"),
        };
    }

    fn ask_move(&mut self, frame: &eframe::Frame) {
        let files: Vec<_> = self
            .rows
            .iter()
            .filter(|item| item.ticked)
            .map(|item| (item.report.path.clone(), item.root.clone()))
            .collect();
        let Some(destination) = rfd::FileDialog::new()
            .set_parent(frame)
            .set_title("Move ticked files into...")
            .pick_folder()
        else {
            return;
        };
        self.dialog = Some(Dialog::ConfirmMove { files, destination });
    }

    fn do_move(&mut self, ctx: &egui::Context, files: Vec<(PathBuf, Option<PathBuf>)>, to: PathBuf) {
        let count = files.len();
        self.start_moving(ctx, false, count, move || actions::move_files(&files, &to));
    }

    fn undo_move(&mut self, ctx: &egui::Context) {
        let last = std::mem::take(&mut self.last_move);
        let count = last.len();
        self.start_moving(ctx, true, count, move || actions::undo(&last));
    }

    // moving can take ages (other drive), so it happens off the window thread
    fn start_moving(
        &mut self,
        ctx: &egui::Context,
        undo: bool,
        count: usize,
        work: impl FnOnce() -> MoveResult + Send + 'static,
    ) {
        let (sender, result) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = sender.send(work());
            ctx.request_repaint();
        });
        self.moving = Some(Moving { undo, count, result });
    }

    fn finish_moving(&mut self) {
        let Some(moving) = &self.moving else { return };
        let result = match moving.result.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            // thread died without a word, the log in the destination has what got done
            Err(TryRecvError::Disconnected) => MoveResult::default(),
        };
        let undo = moving.undo;
        self.moving = None;

        if undo {
            if !result.failed.is_empty() {
                self.dialog = Some(failure_report("Some files couldn't go back", &result.failed));
            }
            // the old rows still know which folder was scanned, no need to rescan
            for item in std::mem::take(&mut self.parked) {
                if result.moved.iter().any(|m| m.to == item.report.path) {
                    self.insert(item.report, item.root);
                }
            }
            self.note = format!("Put {} file(s) back", result.moved.len());
        } else {
            let gone: Vec<usize> = result
                .moved
                .iter()
                .filter_map(|m| self.by_path.get(&m.from).copied())
                .collect();
            self.parked = gone
                .iter()
                .map(|&i| Item {
                    ticked: false,
                    ..self.rows[i].clone()
                })
                .collect();
            self.remove_rows(&gone);
            self.note = format!("Moved {} file(s)", result.moved.len());
            if !result.failed.is_empty() {
                self.dialog = Some(failure_report("Some files stayed put", &result.failed));
            }
            self.last_move = result.moved;
        }
    }

    fn handle_input(&mut self, ctx: &egui::Context) {
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .collect()
        });
        self.add(dropped);

        // arrow keys walk the list, space ticks
        if ctx.egui_wants_keyboard_input() || self.dialog.is_some() || self.help || self.visible.is_empty() {
            return;
        }
        let (up, down, space) = ctx.input(|i| {
            (
                i.key_pressed(egui::Key::ArrowUp),
                i.key_pressed(egui::Key::ArrowDown),
                i.key_pressed(egui::Key::Space),
            )
        });
        let here = self
            .selected
            .and_then(|s| self.visible.iter().position(|&i| i == s));
        if up || down {
            let next = match here {
                Some(p) if up => p.saturating_sub(1),
                Some(p) => (p + 1).min(self.visible.len() - 1),
                None => 0,
            };
            self.selected = Some(self.visible[next]);
            self.scroll_to = Some(next);
        }
        if space && let Some(i) = self.selected {
            self.rows[i].ticked = !self.rows[i].ticked;
        }
    }

    fn top_bar(&mut self, ui: &mut egui::Ui, frame: &eframe::Frame) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("TrueLossless").size(20.0).strong());
            ui.label(RichText::new(truelossless::VERSION).size(11.0).color(theme::MUTED));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Help").on_hover_text("What the verdicts and scores mean").clicked() {
                    self.help = true;
                }
                ui.add_space(12.0);
                let have_rows = !self.rows.is_empty();
                if ui.add_enabled(have_rows, egui::Button::new("Clear list")).clicked() {
                    self.clear();
                }
                if ui
                    .add_enabled(!self.visible.is_empty(), egui::Button::new("Export CSV"))
                    .on_hover_text("Saves the rows currently shown")
                    .clicked()
                {
                    self.export(frame);
                }
                ui.add_space(12.0);
                if ui.button("Add folder").clicked() {
                    self.pick_folder(frame);
                }
                if ui.button("Add files").clicked() {
                    self.pick_files(frame);
                }
            });
        });
    }

    fn filter_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let count = |f: Filter| self.rows.iter().filter(|r| f.matches(r.report.verdict)).count();
            let chips = [
                (Filter::All, "All", None),
                (Filter::Fake, "Fake", Some(Verdict::Fake)),
                (Filter::Suspect, "Suspect", Some(Verdict::Suspect)),
                (Filter::Inflated, "Inflated", Some(Verdict::Inflated)),
                (Filter::Genuine, "Genuine", Some(Verdict::Genuine)),
                (Filter::Other, "Other", Some(Verdict::Unknown)),
            ];
            for (filter, name, verdict) in chips {
                let mut label = RichText::new(format!("{name}  {}", count(filter)));
                if let Some(v) = verdict {
                    label = label.color(theme::verdict_colour(v));
                }
                if ui.selectable_label(self.filter == filter, label).clicked() {
                    self.filter = filter;
                    self.dirty = true;
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let search = egui::TextEdit::singleline(&mut self.search)
                    .hint_text("Search name or folder")
                    .desired_width(220.0);
                if ui.add(search).changed() {
                    self.dirty = true;
                }
            });
        });
    }

    fn bottom_bar(&mut self, ui: &mut egui::Ui, frame: &eframe::Frame) {
        ui.horizontal(|ui| {
            if let Some(moving) = &self.moving {
                ui.spinner();
                let verb = if moving.undo { "Putting back" } else { "Moving" };
                ui.label(format!("{verb} {} file(s)...", moving.count));
            } else if self.looking > 0 && self.done >= self.queued {
                ui.spinner();
                ui.label("Looking for files...");
                if ui.button("Cancel").clicked() {
                    self.cancel();
                }
            } else if self.scanning() {
                ui.spinner();
                let fraction = self.done as f32 / self.queued.max(1) as f32;
                ui.add(
                    egui::ProgressBar::new(fraction)
                        .desired_width(260.0)
                        .text(format!("{} of {}", self.done, self.queued)),
                );
                if ui.button("Cancel").clicked() {
                    self.cancel();
                }
            } else if self.note.is_empty() {
                let hint = if self.rows.is_empty() {
                    "Nothing leaves this computer"
                } else {
                    "Tick files to move them. Double-click a row to find it in Explorer."
                };
                ui.label(RichText::new(hint).color(theme::MUTED));
            } else {
                ui.add(egui::Label::new(RichText::new(&self.note).color(theme::MUTED)).truncate());
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let ticked = self.rows.iter().filter(|r| r.ticked).count();
                let label = format!("Move ticked ({ticked})...");
                let ready = ticked > 0 && !self.scanning() && self.moving.is_none();
                if ui.add_enabled(ready, egui::Button::new(label)).clicked() {
                    self.ask_move(frame);
                }
                if !self.last_move.is_empty()
                    && ui.button(format!("Undo move ({})", self.last_move.len())).clicked()
                {
                    self.undo_move(ui.ctx());
                }
                ui.add_space(12.0);
                if ticked > 0 && ui.button("Untick all").clicked() {
                    self.rows.iter_mut().for_each(|r| r.ticked = false);
                }
                let any_fake = self
                    .visible
                    .iter()
                    .any(|&i| self.rows[i].report.verdict == Verdict::Fake);
                if any_fake && ui.button("Tick shown fakes").clicked() {
                    for &i in &self.visible {
                        if self.rows[i].report.verdict == Verdict::Fake {
                            self.rows[i].ticked = true;
                        }
                    }
                }
            });
        });
    }

    fn drop_zone(&mut self, ui: &mut egui::Ui, frame: &eframe::Frame) {
        let area = ui.available_rect_before_wrap().shrink(28.0);
        let outline = [
            area.left_top(),
            area.right_top(),
            area.right_bottom(),
            area.left_bottom(),
            area.left_top(),
        ];
        ui.painter().extend(egui::Shape::dashed_line(
            &outline,
            egui::Stroke::new(1.5, theme::OUTLINE),
            10.0,
            8.0,
        ));
        ui.vertical_centered(|ui| {
            ui.add_space((ui.available_height() * 0.32).max(40.0));
            ui.label(RichText::new("Drop music files or folders here").size(24.0).strong());
            ui.add_space(6.0);
            ui.label(
                RichText::new("WAV · FLAC · AIFF · ALAC, including every sub-folder")
                    .color(theme::MUTED),
            );
            ui.add_space(18.0);
            // two buttons side by side, centred by hand
            ui.horizontal(|ui| {
                ui.add_space(ui.available_width() / 2.0 - 105.0);
                if ui.button("Add files").clicked() {
                    self.pick_files(frame);
                }
                if ui.button("Add folder").clicked() {
                    self.pick_folder(frame);
                }
            });
        });
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
        let Some(dialog) = self.dialog.take() else { return };
        let mut keep = true;
        let mut confirmed = false;
        egui::Modal::new(egui::Id::unique("dialog")).show(ctx, |ui| {
            ui.set_max_width(520.0);
            match &dialog {
                Dialog::ConfirmMove { files, destination } => {
                    ui.heading(format!("Move {} file(s)?", files.len()));
                    ui.add(egui::Label::new(format!("Into: {}", destination.display())).wrap());
                    ui.label(
                        "Folders are kept (starting with the one you added), nothing gets overwritten, \
                         and a log is written there.",
                    );
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.button("Move").clicked() {
                            confirmed = true;
                            keep = false;
                        }
                        if ui.button("Cancel").clicked() {
                            keep = false;
                        }
                    });
                }
                Dialog::Message { title, body } => {
                    ui.heading(title);
                    egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                        ui.add(egui::Label::new(body).wrap());
                    });
                    if ui.button("OK").clicked() {
                        keep = false;
                    }
                }
            }
            if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                keep = false;
            }
        });
        match dialog {
            Dialog::ConfirmMove { files, destination } if confirmed => {
                self.do_move(ctx, files, destination);
            }
            other if keep => self.dialog = Some(other),
            _ => {}
        }
    }

    fn big_picture(&mut self, ctx: &egui::Context) {
        let Some(path) = self.enlarged.clone() else { return };
        let screen = ctx.content_rect().size();
        let response = egui::Modal::new(egui::Id::unique("spectrogram")).show(ctx, |ui| {
            ui.set_width(screen.x * 0.85);
            ui.horizontal(|ui| {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                ui.add(egui::Label::new(RichText::new(name).strong()).truncate());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.button("Close").clicked()
                })
                .inner
            })
            .inner
            .then(|| self.enlarged = None);
            self.pictures.show(ui, &path, screen.y * 0.72);
        });
        if response.should_close() {
            self.enlarged = None;
        }
    }

    // shade the window while something is being dragged over it
    fn drag_overlay(&self, ctx: &egui::Context) {
        if ctx.input(|i| i.raw.hovered_files.is_empty()) {
            return;
        }
        let painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::unique("drop-overlay"),
        ));
        let area = ctx.content_rect();
        painter.rect_filled(area, 0, egui::Color32::from_black_alpha(190));
        painter.rect_stroke(
            area.shrink(18.0),
            12,
            egui::Stroke::new(2.5, theme::ACCENT),
            egui::StrokeKind::Inside,
        );
        painter.text(
            area.center(),
            egui::Align2::CENTER_CENTER,
            "Drop to scan",
            egui::FontId::proportional(30.0),
            theme::TEXT,
        );
    }
}

fn failure_report(title: &str, failed: &[(PathBuf, String)]) -> Dialog {
    let body = failed
        .iter()
        .map(|(path, why)| format!("{}: {why}", path.display()))
        .collect::<Vec<_>>()
        .join("\n");
    Dialog::Message {
        title: title.into(),
        body,
    }
}

// open explorer with the file highlighted
fn reveal(path: &Path) {
    use std::os::windows::process::CommandExt;
    // full path to explorer, so nothing nearby can pretend to be it
    let windows = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    let _ = std::process::Command::new(Path::new(&windows).join("explorer.exe"))
        // explorer is weird about quoting, hand it the exact string
        .raw_arg(format!("/select,\"{}\"", path.display()))
        .spawn();
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.receive();
        self.finish_moving();
        // shutting the window half way through a move would be nasty
        if self.moving.is_some() && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
        self.pictures.poll(ctx);
        self.handle_input(ctx);
        self.refresh();
        // more results waiting in the queue
        if self.scanning() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let bar = egui::Frame::new().fill(theme::PANEL).inner_margin(10);
        egui::Panel::top("top").frame(bar).show(ui, |ui| {
            self.top_bar(ui, frame);
            if !self.rows.is_empty() {
                ui.add_space(4.0);
                self.filter_bar(ui);
            }
        });
        egui::Panel::bottom("bottom").frame(bar).show(ui, |ui| self.bottom_bar(ui, frame));

        if !self.rows.is_empty() {
            egui::Panel::right("detail")
                .frame(bar)
                .resizable(true)
                .default_size(430.0)
                .min_size(320.0)
                .max_size(760.0)
                .show(ui, |ui| detail::show(self, ui));
        }
        let middle = egui::Frame::new().fill(theme::BACKGROUND).inner_margin(8);
        egui::CentralPanel::default().frame(middle).show(ui, |ui| {
            if self.rows.is_empty() {
                self.drop_zone(ui, frame);
            } else {
                // filter chips may have just changed what's visible
                self.refresh();
                table::show(self, ui);
            }
        });

        let ctx = ui.ctx().clone();
        self.dialogs(&ctx);
        self.big_picture(&ctx);
        if self.help && help::show(&ctx) {
            self.help = false;
        }
        self.drag_overlay(&ctx);
    }
}
