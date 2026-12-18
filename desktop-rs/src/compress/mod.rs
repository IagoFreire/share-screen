//! "Compactar vídeo": a video squeezed until it fits Discord's 20 MB. The work runs on
//! its own thread; the page reads a copy of where it is.

pub mod format;
mod media;
pub mod plan;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use format::Format;
use plan::{LIMIT_BYTES, Plan, Source, Verdict};

/// Tries before giving up on fitting; the last one uses Windows' software encoder, which
/// keeps to the bitrate better than some graphics cards'.
const MAX_ATTEMPTS: u8 = 3;
/// Progress changes worth a new frame (the page shows whole percents).
const PROGRESS_STEP: f32 = 0.005;

#[derive(Debug, Clone, PartialEq)]
pub enum State {
    /// Nothing chosen yet.
    Empty,
    Reading {
        path: PathBuf,
    },
    Unreadable {
        path: PathBuf,
        message: String,
    },
    Chosen {
        path: PathBuf,
        source: Source,
        verdict: Verdict,
    },
    Working {
        path: PathBuf,
        source: Source,
        plan: Plan,
        progress: f32,
        attempt: u8,
    },
    Done {
        path: PathBuf,
        source: Source,
        output: PathBuf,
        bytes: u64,
    },
    Failed {
        path: PathBuf,
        source: Source,
        verdict: Verdict,
        message: String,
    },
}

impl State {
    pub fn is_busy(&self) -> bool {
        matches!(self, Self::Reading { .. } | Self::Working { .. })
    }
}

pub type Repaint = Arc<dyn Fn() + Send + Sync>;

pub struct Compressor {
    state: Arc<Mutex<State>>,
    cancel: Arc<AtomicBool>,
    /// The Windows file dialog is open.
    picking: Arc<AtomicBool>,
    /// What the next copy comes out as.
    format: Mutex<Format>,
    repaint: Repaint,
}

impl Compressor {
    pub fn new(repaint: Repaint) -> Self {
        Self {
            state: Arc::new(Mutex::new(State::Empty)),
            cancel: Arc::new(AtomicBool::new(false)),
            picking: Arc::new(AtomicBool::new(false)),
            format: Mutex::new(Format::default()),
            repaint,
        }
    }

    pub fn format(&self) -> Format {
        *self.format.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The picker; a copy already being made keeps its own.
    pub fn set_format(&self, format: Format) {
        *self.format.lock().unwrap_or_else(PoisonError::into_inner) = format;
    }

    pub fn state(&self) -> State {
        lock(&self.state).clone()
    }

    /// "Escolher vídeo": Windows' file dialog, then the video read.
    pub fn choose(&self) {
        if self.state().is_busy() || self.picking.swap(true, Ordering::SeqCst) {
            return;
        }
        let state = Arc::clone(&self.state);
        let picking = Arc::clone(&self.picking);
        let repaint = Arc::clone(&self.repaint);
        std::thread::spawn(move || {
            let picked = picker::pick_video();
            picking.store(false, Ordering::SeqCst);
            if let Some(path) = picked {
                read(&state, &repaint, path);
            }
        });
    }

    /// A video dropped on the page.
    pub fn open(&self, path: PathBuf) {
        if self.state().is_busy() {
            return;
        }
        let state = Arc::clone(&self.state);
        let repaint = Arc::clone(&self.repaint);
        std::thread::spawn(move || read(&state, &repaint, path));
    }

    /// "Compactar": squeezes the chosen video, next to the original.
    pub fn start(&self) {
        let (path, source, plan) = match self.state() {
            State::Chosen {
                path,
                source,
                verdict: Verdict::Squeeze(plan),
            }
            | State::Failed {
                path,
                source,
                verdict: Verdict::Squeeze(plan),
                ..
            } => (path, source, plan),
            _ => return,
        };
        let format = self.format();
        self.cancel.store(false, Ordering::SeqCst);
        set(
            &self.state,
            &self.repaint,
            State::Working {
                path: path.clone(),
                source,
                plan,
                progress: 0.0,
                attempt: 1,
            },
        );
        let state = Arc::clone(&self.state);
        let cancel = Arc::clone(&self.cancel);
        let repaint = Arc::clone(&self.repaint);
        std::thread::spawn(move || {
            let job = Job {
                state: &state,
                repaint: &repaint,
                cancel: &cancel,
                path: &path,
                source,
                format,
            };
            job.run(plan);
        });
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }

    /// "Compactar outro".
    pub fn clear(&self) {
        if !self.state().is_busy() {
            set(&self.state, &self.repaint, State::Empty);
        }
    }
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

fn set(state: &Mutex<State>, repaint: &Repaint, next: State) {
    *lock(state) = next;
    repaint();
}

fn read(state: &Mutex<State>, repaint: &Repaint, path: PathBuf) {
    set(state, repaint, State::Reading { path: path.clone() });
    let next = match media::probe(&path) {
        Ok(source) => State::Chosen {
            path,
            verdict: plan::verdict(&source),
            source,
        },
        // The outermost context, which is the Portuguese one.
        Err(error) => State::Unreadable {
            path,
            message: error.to_string(),
        },
    };
    set(state, repaint, next);
}

struct Job<'a> {
    state: &'a Mutex<State>,
    repaint: &'a Repaint,
    cancel: &'a AtomicBool,
    path: &'a Path,
    source: Source,
    format: Format,
}

enum Outcome {
    Done(PathBuf, u64),
    Cancelled,
}

impl Job<'_> {
    fn run(&self, plan: Plan) {
        let next = match self.attempts(plan) {
            Ok(Outcome::Done(output, bytes)) => State::Done {
                path: self.path.to_owned(),
                source: self.source,
                output,
                bytes,
            },
            Ok(Outcome::Cancelled) => State::Chosen {
                path: self.path.to_owned(),
                source: self.source,
                verdict: Verdict::Squeeze(plan),
            },
            Err(error) => State::Failed {
                path: self.path.to_owned(),
                source: self.source,
                verdict: Verdict::Squeeze(plan),
                message: error.to_string(),
            },
        };
        set(self.state, self.repaint, next);
    }

    fn attempts(&self, first: Plan) -> anyhow::Result<Outcome> {
        let output = output_path(self.path, self.format);
        let mut plan = first;
        for attempt in 1..=MAX_ATTEMPTS {
            let hardware = attempt < MAX_ATTEMPTS;
            let finished = match self.encode(&output, &plan, attempt, hardware) {
                Ok(finished) => finished,
                Err(error) => {
                    let _ = std::fs::remove_file(&output);
                    // A graphics card that refuses still leaves the software encoder.
                    if hardware {
                        continue;
                    }
                    return Err(error);
                }
            };
            if !finished {
                let _ = std::fs::remove_file(&output);
                return Ok(Outcome::Cancelled);
            }
            let bytes = std::fs::metadata(&output)?.len();
            // At the strongest squeeze the file is as small as it gets, even over 20 MB.
            if bytes <= LIMIT_BYTES || plan::is_strongest(&plan) {
                return Ok(Outcome::Done(output, bytes));
            }
            let _ = std::fs::remove_file(&output);
            plan = plan::shrink(&plan, bytes, self.source.seconds);
        }
        anyhow::bail!("Não deu para fazer o vídeo caber em 20 MB")
    }

    /// One try; `false` when cancelled.
    fn encode(
        &self,
        output: &Path,
        plan: &Plan,
        attempt: u8,
        hardware: bool,
    ) -> anyhow::Result<bool> {
        let mut shown = -1.0f32;
        let ended = media::transcode(
            self.path,
            output,
            &self.source,
            plan,
            self.format,
            hardware,
            |done| {
                if done - shown >= PROGRESS_STEP || done >= 1.0 {
                    shown = done;
                    let working = State::Working {
                        path: self.path.to_owned(),
                        source: self.source,
                        plan: *plan,
                        progress: done,
                        attempt,
                    };
                    set(self.state, self.repaint, working);
                }
                !self.cancel.load(Ordering::SeqCst)
            },
        )?;
        Ok(matches!(ended, media::Ended::Finished))
    }
}

/// `<name> (Discord).mp4` (or `.wmv`) next to the original, numbered when that is taken.
pub fn output_path(input: &Path, format: Format) -> PathBuf {
    let extension = format.extension();
    let folder = input.parent().unwrap_or_else(|| Path::new("."));
    let stem = input
        .file_stem()
        .map_or_else(|| "video".into(), |stem| stem.to_string_lossy());
    (1..1000)
        .map(|n| match n {
            1 => folder.join(format!("{stem} (Discord).{extension}")),
            n => folder.join(format!("{stem} (Discord {n}).{extension}")),
        })
        .find(|candidate| !candidate.exists())
        .unwrap_or_else(|| folder.join(format!("{stem} (Discord).{extension}")))
}

/// "Abrir pasta": Explorer with the file selected.
pub fn reveal(path: &Path) {
    use std::os::windows::process::CommandExt;
    let _ = std::process::Command::new("explorer")
        .raw_arg(format!("/select,\"{}\"", path.display()))
        .spawn();
}

/// "Abrir vídeo": the default player.
pub fn play(path: &Path) {
    let _ = open::that_detached(path);
}

mod picker {
    //! Windows' own "Abrir" dialog, for videos.

    use std::path::PathBuf;

    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
        CoTaskMemFree,
    };
    use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
    use windows::Win32::UI::Shell::{
        FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH,
    };
    use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
    use windows::core::w;

    /// Blocks until the person picks a video or closes the dialog.
    pub fn pick_video() -> Option<PathBuf> {
        // SAFETY: COM on this thread, a dialog owned here, and the path string freed after
        // it is copied.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            // The Janja window, just clicked: the dialog stays in front of it.
            let owner = GetForegroundWindow();
            let dialog: IFileOpenDialog =
                CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
            let filters = [
                COMDLG_FILTERSPEC {
                    pszName: w!("Vídeos"),
                    pszSpec: w!("*.mp4;*.mov;*.mkv;*.avi;*.wmv;*.webm;*.m4v;*.flv;*.3gp;*.ts"),
                },
                COMDLG_FILTERSPEC {
                    pszName: w!("Todos os arquivos"),
                    pszSpec: w!("*.*"),
                },
            ];
            dialog.SetFileTypes(&filters).ok()?;
            dialog.SetTitle(w!("Escolha o vídeo para compactar")).ok()?;
            let options = dialog.GetOptions().ok()?;
            dialog
                .SetOptions(options | FOS_FILEMUSTEXIST | FOS_FORCEFILESYSTEM)
                .ok()?;
            dialog.Show((!owner.is_invalid()).then_some(owner)).ok()?;
            let item = dialog.GetResult().ok()?;
            let raw = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
            let path = raw.to_string().ok().map(PathBuf::from);
            CoTaskMemFree(Some(raw.0 as *const _));
            path
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_copy_goes_next_to_the_original() {
        let folder = std::env::temp_dir().join("janja-compress-test");
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).expect("temp folder");
        let input = folder.join("clipe.mkv");
        assert_eq!(
            output_path(&input, Format::H264),
            folder.join("clipe (Discord).mp4")
        );
        std::fs::write(folder.join("clipe (Discord).mp4"), b"x").expect("write");
        assert_eq!(
            output_path(&input, Format::H264),
            folder.join("clipe (Discord 2).mp4")
        );
        assert_eq!(
            output_path(&input, Format::Wmv),
            folder.join("clipe (Discord).wmv")
        );
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// The whole job on a real video: `JANJA_COMPRESS_SAMPLE=<path> cargo test -- --ignored`.
    #[test]
    #[ignore = "needs a real video"]
    fn a_real_video_comes_out_under_20_mb() {
        let path = PathBuf::from(std::env::var("JANJA_COMPRESS_SAMPLE").expect("sample path"));
        for format in Format::ALL {
            let compressor = Compressor::new(Arc::new(|| {}));
            compressor.set_format(format);
            compressor.open(path.clone());
            let state = wait(&compressor);
            eprintln!("read: {state:?}");
            compressor.start();
            let started = std::time::Instant::now();
            match wait(&compressor) {
                State::Done { output, bytes, .. } => {
                    eprintln!(
                        "{format:?}: {} bytes in {:?}: {}",
                        bytes,
                        started.elapsed(),
                        output.display()
                    );
                    assert!(bytes <= LIMIT_BYTES);
                    assert_eq!(std::fs::metadata(&output).expect("output").len(), bytes);
                    assert!(
                        output
                            .extension()
                            .is_some_and(|ext| ext == format.extension())
                    );
                }
                other => panic!("{format:?} not done: {other:?}"),
            }
        }
    }

    fn wait(compressor: &Compressor) -> State {
        std::thread::sleep(std::time::Duration::from_millis(200));
        loop {
            let state = compressor.state();
            if !state.is_busy() {
                return state;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    }
}
