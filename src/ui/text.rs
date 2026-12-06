// Turning numbers from a Report into short readable strings.

use truelossless::engine::Report;
use truelossless::scan::Passed;

// what the folder search walked past, empty if nothing worth saying
pub fn search_note(queued: usize, passed: Passed) -> String {
    let mut parts = Vec::new();
    if queued == 0 {
        parts.push("No lossless audio found there".to_string());
    }
    if passed.lossy > 0 {
        parts.push(format!("Left out {} openly lossy file(s) (.mp3 and the like)", passed.lossy));
    }
    if passed.unsupported > 0 {
        parts.push(format!("{} file(s) in formats not supported yet", passed.unsupported));
    }
    if passed.unreadable > 0 {
        parts.push(format!("{} folder(s) couldn't be opened", passed.unreadable));
    }
    parts.join("  ·  ")
}

pub fn khz(rate: u32) -> String {
    let k = rate as f32 / 1000.0;
    if rate.is_multiple_of(1000) {
        format!("{k:.0} kHz")
    } else {
        format!("{k} kHz")
    }
}

pub fn bits(report: &Report) -> String {
    match report.claimed.bits {
        Some(b) if report.claimed.float => format!("{b}-bit float"),
        Some(b) => format!("{b}-bit"),
        None => "?-bit".into(),
    }
}

// what the file says, one line
pub fn claimed(report: &Report) -> String {
    let c = &report.claimed;
    if c.sample_rate == 0 {
        return c.container.clone();
    }
    format!("{} {} {}", c.container, bits(report), khz(c.sample_rate))
}

pub fn size(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / 1_048_576.0)
}

pub fn file_name(report: &Report) -> String {
    report
        .path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

// folder shown under the file name, relative to what was scanned
pub fn folder(report: &Report, root: Option<&std::path::Path>) -> String {
    let parent = report.path.parent().unwrap_or(std::path::Path::new(""));
    let shown = root
        .and_then(|root| {
            let below = parent.strip_prefix(root).ok()?;
            let top = root.file_name().map(std::path::PathBuf::from)?;
            Some(if below.as_os_str().is_empty() {
                top
            } else {
                top.join(below)
            })
        })
        .unwrap_or_else(|| parent.to_path_buf());
    shown.to_string_lossy().into_owned()
}
