// Finds the audio files and runs them through the engine on background threads.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};

use rayon::prelude::*;

use crate::engine::{self, Report, Verdict};

pub struct Found {
    pub path: PathBuf,
    // the folder the user pointed at, None for a single file
    pub root: Option<PathBuf>,
}

// what the folder search walked past, so nothing goes missing silently
#[derive(Clone, Copy, Debug, Default)]
pub struct Passed {
    // openly lossy files (mp3 etc), nothing to prove there
    pub lossy: usize,
    // formats we can't read yet
    pub unsupported: usize,
    // folders that couldn't be opened
    pub unreadable: usize,
}

const LOSSY: &[&str] = &["mp3", "mp2", "aac", "ogg", "oga", "opus", "wma", "mpc"];
const NOT_YET: &[&str] = &["wv", "ape", "tta", "tak", "ofr", "shn", "dsf", "dff", "w64", "rf64"];

pub enum Event {
    // folder search finished, this is what turned up
    Searched { queued: usize, passed: Passed },
    Done {
        report: Box<Report>,
        root: Option<PathBuf>,
    },
}

struct Job {
    paths: Vec<PathBuf>,
    cancel: Arc<AtomicBool>,
}

pub struct Scanner {
    jobs: Sender<Job>,
    // each event drags its job's cancel flag along
    events: Receiver<(Arc<AtomicBool>, Event)>,
    cancel: Arc<AtomicBool>,
}

impl Scanner {
    // `wake` is called whenever there is news, so the window can redraw
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> Self {
        let (jobs, job_queue) = channel::<Job>();
        let (event_sender, events) = channel();
        // leave a core free so the window stays smooth
        let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(cores.saturating_sub(1).max(1))
            .build()
            .expect("couldn't start worker threads");

        std::thread::spawn(move || {
            for job in job_queue {
                let cancelled = || job.cancel.load(Ordering::Relaxed);
                if cancelled() {
                    continue;
                }
                let send = |event| {
                    let _ = event_sender.send((job.cancel.clone(), event));
                    wake();
                };
                let (files, passed) = collect(&job.paths, &job.cancel);
                send(Event::Searched {
                    queued: files.len(),
                    passed,
                });
                pool.install(|| {
                    // one file per task so results trickle in steadily
                    files.into_par_iter().with_max_len(1).for_each(|found| {
                        if cancelled() {
                            return;
                        }
                        let report = analyse_safely(&found.path, &job.cancel);
                        send(Event::Done {
                            report: Box::new(report),
                            root: found.root,
                        });
                    });
                });
                wake();
            }
        });

        Scanner {
            jobs,
            events,
            cancel: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn add(&self, paths: Vec<PathBuf>) {
        let job = Job {
            paths,
            cancel: self.cancel.clone(),
        };
        let _ = self.jobs.send(job);
    }

    // next bit of news. Anything from a cancelled job gets binned here, even if it
    // was already queued up when cancel was pressed
    pub fn next_event(&self) -> Option<Event> {
        std::iter::from_fn(|| self.events.try_recv().ok())
            .find(|(cancelled, _)| !cancelled.load(Ordering::Relaxed))
            .map(|(_, event)| event)
    }

    // stop the running job and forget any waiting ones
    pub fn cancel(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        self.cancel = Arc::new(AtomicBool::new(false));
    }
}

// a broken file must never take the whole app down
fn analyse_safely(path: &Path, cancel: &AtomicBool) -> Report {
    std::panic::catch_unwind(|| engine::analyse(path, cancel).report).unwrap_or_else(|_| {
        Report::new(path.to_path_buf()).finish(
            Verdict::Error,
            0,
            "This file crashed the decoder, it is probably damaged",
        )
    })
}

// expand folders (all the way down). Files named directly are taken whatever they are
pub fn collect(paths: &[PathBuf], cancel: &AtomicBool) -> (Vec<Found>, Passed) {
    let mut files = Vec::new();
    let mut passed = Passed::default();
    let mut seen = HashSet::new();

    for given in paths {
        if given.is_file() {
            if seen.insert(given.clone()) {
                files.push(Found {
                    path: given.clone(),
                    root: None,
                });
            }
            continue;
        }
        let mut folders = vec![given.clone()];
        while let Some(folder) = folders.pop() {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            let Ok(entries) = std::fs::read_dir(&folder) else {
                passed.unreadable += 1;
                continue;
            };
            for entry in entries.flatten() {
                let Ok(kind) = entry.file_type() else { continue };
                let path = entry.path();
                // links / junctions are skipped, they can loop forever
                if kind.is_symlink() {
                    continue;
                }
                if kind.is_dir() {
                    folders.push(path);
                    continue;
                }
                let extension = engine::extension_of(&path);
                let extension = extension.as_str();
                if LOSSY.contains(&extension) {
                    passed.lossy += 1;
                } else if NOT_YET.contains(&extension) {
                    passed.unsupported += 1;
                } else if engine::EXTENSIONS.contains(&extension) && seen.insert(path.clone()) {
                    files.push(Found {
                        path,
                        root: Some(given.clone()),
                    });
                }
            }
        }
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    (files, passed)
}
