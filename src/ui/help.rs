// "What do these mean?" window. Every number the app shows gets explained here.

use eframe::egui::{self, RichText};
use truelossless::engine::{Verdict, grid};

use super::{table, theme};

/// true = the user wants it shut
pub fn show(ctx: &egui::Context) -> bool {
    let screen = ctx.content_rect().size();
    let mut close = false;
    let modal = egui::Modal::new(egui::Id::unique("help")).show(ctx, |ui| {
        ui.set_width((screen.x * 0.6).min(640.0));
        ui.horizontal(|ui| {
            ui.heading("What do these mean?");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                close = ui.button("Close").clicked();
            });
        });
        // pop ups default to a squat 400 high, both of these needed to make it use the room
        let tall = screen.y * 0.75;
        egui::ScrollArea::vertical().max_height(tall).min_scrolled_height(tall).show(ui, body);
    });
    close || modal.should_close()
}

fn body(ui: &mut egui::Ui) {
    title(ui, "Verdict");
    for (verdict, meaning) in [
        (Verdict::Genuine, "Nothing wrong found. Not a certificate of origin."),
        (
            Verdict::Inflated,
            "No proof of lossy audio, but the file claims more than it holds: padded bits, \
             upsampling, or a hi-res file with an edge below 24 kHz.",
        ),
        (Verdict::Suspect, "May be lossy, but it could also be how it was mastered."),
        (Verdict::Fake, "Clear evidence it was made from lossy audio."),
        (Verdict::Unknown, "Nothing to judge: silent, very short, or openly lossy."),
        (Verdict::Error, "The file couldn't be read."),
    ] {
        ui.horizontal_top(|ui| {
            table::badge(ui, verdict);
            ui.add(egui::Label::new(meaning).wrap());
        });
    }
    text(
        ui,
        "The percentage next to it is how sure the app is of the VERDICT. It is not a quality \
         score for the music.",
    );

    title(ui, "Lossy fingerprint (the score)");
    text(
        ui,
        "MP3, AAC and Vorbis chop audio into short blocks and throw detail away inside each one. \
         The app redoes that maths at every possible block position. Audio that has been through \
         an encoder has one position where the thrown away detail suddenly shows up. The score is \
         how far that position stands out from all the others. Hi-res files are converted down \
         to 44.1 and 48 kHz first, as the blocks only show at the encoder's own rate.",
    );
    text(
        ui,
        &format!(
            "One short stretch of the song is tested, or two if the first is borderline. A file \
             that looks odd (a faint score, or a sharp cut-off under 20.4 kHz) and isn't proven \
             yet gets up to four. Proof found that way only counts if a second stretch also \
             scores {hint} or more. Hi-res files don't get the extra ones.",
            hint = grid::HINT
        ),
    );
    text(ui, "HIGHER means stronger evidence of lossy compression. LOW is what you want.");
    text(
        ui,
        &format!(
            "Under {hint}: nothing found (lossless audio usually scores under 5).\n\
             {hint} to {certain}: faint, marked Suspect.\n\
             {certain} and over: counts as proof, marked Fake. Real MP3s often score 30 to 100.",
            hint = grid::HINT,
            certain = grid::CERTAIN
        ),
    );
    text(
        ui,
        "A low score does not prove a file is lossless: Opus, and lossy audio that was resampled \
         or processed afterwards, leave no fingerprint. The cut-off below is then all there is to \
         go on, and at high bitrates it often misses.",
    );

    title(ui, "Cut-off, \"content up to\"");
    text(
        ui,
        "Lossy encoders delete the highest frequencies, leaving a sharp edge. \"dB drop\" is how \
         far the level falls at that edge (bigger = sharper edge). \"Seen in 97% of loud \
         moments\" means the edge is there nearly all the time. Real recordings usually fade out \
         gently, though some old or filtered masters do have edges of their own.\n\
         With no fingerprint, an edge only counts as proof (Fake) between 15 and 18 kHz. Outside \
         that it is Suspect at most, and above 20.4 kHz it counts as normal mastering. In hi-res \
         files (88.2 kHz and up) an edge below 24 kHz makes the file Inflated, unless there is \
         proof it is Fake. A soft step with sound still carrying on above it doesn't count.\n\
         \"No sharp cut-off\" means there was no edge to point at. It doesn't promise music all \
         the way up: hiss and stray tones count as sound too.",
    );

    title(ui, "\"Quality similar to 128 kbps\"");
    text(
        ui,
        "A guess from where the highs stop. The original setting can't be read back out of a WAV \
         or FLAC.",
    );

    title(ui, "Bits in use, and \"is enough\"");
    text(
        ui,
        "Bits in use: how many of the claimed bits ever change. 16 inside a 24-bit file is \
         padding (Inflated). \"44.1 kHz is enough\": the lowest sample rate that would hold everything \
         actually in the file.",
    );

    title(ui, "Damaged");
    text(ui, "Cut off or corrupted. Separate from the verdict.");
}

fn title(ui: &mut egui::Ui, s: &str) {
    ui.add_space(10.0);
    ui.label(RichText::new(s).strong().size(15.0).color(theme::ACCENT));
}

fn text(ui: &mut egui::Ui, s: &str) {
    ui.add(egui::Label::new(s).wrap());
}
