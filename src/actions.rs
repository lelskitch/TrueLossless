// The only code that writes to disk and moves files

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use crate::engine::{Report, grid};

// log left in the destination folder so a move can always be traced
pub const MOVE_LOG: &str = "truelossless-moves.csv";

pub fn write_csv(target: &Path, reports: &[&Report]) -> io::Result<()> {
    let mut out = io::BufWriter::new(fs::File::create(target)?);
    // BOM so spreadsheet apps read non-english file names properly
    out.write_all(b"\xEF\xBB\xBF")?;
    writeln!(
        out,
        "Verdict,Confidence,File,Folder,Container,Codec,Claimed sample rate,Claimed bits,\
         Claimed kbps,Channels,Seconds,Bits used,Content up to Hz,Sample rate needed,\
         Source estimate,Block pattern,Reasons"
    )?;
    let number = |n: Option<u32>| n.map_or(String::new(), |n| n.to_string());
    for r in reports {
        let c = &r.claimed;
        let m = &r.measured;
        let name = r.path.file_name().unwrap_or_default().to_string_lossy();
        let folder = r.path.parent().unwrap_or(Path::new("")).to_string_lossy();
        // a low score names no codec, saying "MP3 2.9" for a clean file reads like an accusation
        let pattern = match m.grid {
            Some(g) if g.score >= grid::HINT => format!("{} {:.1}", g.codec.name(), g.score),
            Some(_) => "none found".into(),
            None => "not tested".into(),
        };
        let fields = [
            r.verdict.label().to_string(),
            r.confidence.to_string(),
            name.into_owned(),
            folder.into_owned(),
            c.container.clone(),
            c.codec.clone(),
            c.sample_rate.to_string(),
            number(c.bits),
            c.bitrate_kbps.to_string(),
            c.channels.to_string(),
            format!("{:.1}", c.seconds),
            number(m.bits),
            number(m.bandwidth_hz.map(|hz| hz.round() as u32)),
            number(m.sample_rate),
            m.source.clone(),
            pattern,
            r.reasons.join("; "),
        ];
        let line: Vec<String> = fields.iter().map(|f| quote(f)).collect();
        writeln!(out, "{}", line.join(","))?;
    }
    out.flush()
}

fn quote(field: &str) -> String {
    // a file called "=cmd..." must not run as a spreadsheet formula
    let guard = if field.starts_with(['=', '+', '-', '@']) { "'" } else { "" };
    format!("\"{guard}{}\"", field.replace('"', "\"\""))
}

#[derive(Clone, Debug)]
pub struct Moved {
    pub from: PathBuf,
    pub to: PathBuf,
}

#[derive(Default)]
pub struct MoveResult {
    pub moved: Vec<Moved>,
    pub failed: Vec<(PathBuf, String)>,
}

// Move files into `destination`, keeping the folder layout, starting with the folder that
// was picked. Its name comes along, or a batch of albums would all get poured together.
// won't overwrite anything.
pub fn move_files(files: &[(PathBuf, Option<PathBuf>)], destination: &Path) -> MoveResult {
    let mut result = MoveResult::default();
    for (from, root) in files {
        let relative = root
            .as_deref()
            // measured from ABOVE the picked folder. A whole drive has no "above"
            .and_then(|root| from.strip_prefix(root.parent().unwrap_or(root)).ok())
            .map(Path::to_path_buf)
            .or_else(|| from.file_name().map(PathBuf::from));
        let Some(relative) = relative else { continue };
        let wanted = destination.join(relative);
        if wanted == *from {
            result.failed.push((from.clone(), "already in that folder".into()));
            continue;
        }
        let to = free_name(&wanted);
        match move_one(from, &to) {
            Ok(()) => {
                let moved = Moved {
                    from: from.clone(),
                    to,
                };
                // logged one at a time, so it's still right if we die half way.
                // log is a nicety, a failure here mustn't undo the move
                let _ = append_log(destination, &moved);
                result.moved.push(moved);
            }
            Err(e) => result.failed.push((from.clone(), e.to_string())),
        }
    }
    result
}

// put the last batch back where it came from
pub fn undo(moved: &[Moved]) -> MoveResult {
    let mut result = MoveResult::default();
    for m in moved {
        if m.from.exists() {
            result
                .failed
                .push((m.to.clone(), "something new is at the old location".into()));
            continue;
        }
        match move_one(&m.to, &m.from) {
            Ok(()) => result.moved.push(Moved {
                from: m.to.clone(),
                to: m.from.clone(),
            }),
            Err(e) => result.failed.push((m.to.clone(), e.to_string())),
        }
    }
    result
}

// "song.flac" taken -> "song (2).flac"
fn free_name(wanted: &Path) -> PathBuf {
    if !wanted.exists() {
        return wanted.to_path_buf();
    }
    let stem = wanted.file_stem().unwrap_or_default().to_string_lossy();
    let ext = wanted
        .extension()
        .map_or(String::new(), |e| format!(".{}", e.to_string_lossy()));
    (2..)
        .map(|n| wanted.with_file_name(format!("{stem} ({n}){ext}")))
        .find(|p| !p.exists())
        .expect("ran out of numbers")
}

fn move_one(from: &Path, to: &Path) -> io::Result<()> {
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent)?;
    }
    if to.exists() {
        return Err(io::Error::new(io::ErrorKind::AlreadyExists, "target exists"));
    }
    // rename is instant but only works on the same drive
    if fs::rename(from, to).is_ok() {
        return Ok(());
    }
    let size = fs::metadata(from)?.len();
    let copied = fs::copy(from, to).inspect_err(|_| bin_copy(to))?;
    // original only goes once the copy is proven complete
    if copied != size {
        bin_copy(to);
        return Err(io::Error::other("copy came out the wrong size"));
    }
    // original won't budge (open in a player?), don't leave a duplicate behind
    fs::remove_file(from).inspect_err(|_| bin_copy(to))
}

// throw away a copy WE just made
// the warning is about unix file modes, this is a windows only app
#[allow(clippy::permissions_set_readonly_false)]
fn bin_copy(path: &Path) {
    // copies inherit "read only", which would block the delete
    if let Ok(meta) = fs::metadata(path) {
        let mut permissions = meta.permissions();
        permissions.set_readonly(false);
        let _ = fs::set_permissions(path, permissions);
    }
    let _ = fs::remove_file(path);
}

fn append_log(destination: &Path, m: &Moved) -> io::Result<()> {
    let path = destination.join(MOVE_LOG);
    let is_new = !path.exists();
    let mut log = fs::OpenOptions::new().create(true).append(true).open(path)?;
    if is_new {
        log.write_all(b"\xEF\xBB\xBFMoved from,Moved to\n")?;
    }
    writeln!(
        log,
        "{},{}",
        quote(&m.from.to_string_lossy()),
        quote(&m.to.to_string_lossy())
    )
}
