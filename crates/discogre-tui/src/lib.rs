//! Interface TUI : boucle d'événements, threads d'analyse et de rip.

pub mod app;
mod disc;
mod mascot;
mod ui;

pub use app::App;

use app::{Action, JobId, Msg};
use crossterm::event::{self, Event, KeyEventKind};
use discogre_config::Config;
use discogre_core::{CancelToken, ProgressEvent, ProgressSink, run_job};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{self, Sender};
use std::time::{Duration, Instant};

struct ChanSink(JobId, Sender<Msg>);

impl ProgressSink for ChanSink {
    fn update(&self, event: ProgressEvent) {
        let _ = self.1.send(Msg::Event(self.0, event));
    }
}

/// Lance `rip` dans un thread ; le résultat arrive en `Msg::JobDone`.
fn spawn_job<F>(id: JobId, tx: &Sender<Msg>, temp_dir: PathBuf, token: CancelToken, rip: F)
where
    F: FnOnce(&discogre_core::Ctx, &mut discogre_core::WorkDir) -> discogre_core::Result<PathBuf>
        + Send
        + 'static,
{
    let tx = tx.clone();
    std::thread::spawn(move || {
        let sink = ChanSink(id, tx.clone());
        let r = run_job(&temp_dir, &sink, &token, rip);
        let _ = tx.send(Msg::JobDone(id, r.map_err(|e| e.to_string())));
    });
}

/// Redirige stderr (bibliothèques C, journaux) vers un fichier pendant la
/// session : toute écriture directe sur le terminal corromprait l'affichage.
#[cfg(unix)]
mod redirect {
    pub struct StderrRedirect {
        saved: Option<std::os::fd::OwnedFd>,
    }

    impl StderrRedirect {
        pub fn to(path: &std::path::Path) -> Self {
            use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
            let saved = (|| {
                if let Some(dir) = path.parent() {
                    std::fs::create_dir_all(dir).ok()?;
                }
                let log = std::fs::File::create(path).ok()?;
                let saved = nix::unistd::dup(2).ok()?;
                nix::unistd::dup2(log.as_raw_fd(), 2).ok()?;
                // SAFETY: `saved` vient de dup() et n'est possédé par personne d'autre.
                Some(unsafe { OwnedFd::from_raw_fd(saved) })
            })();
            Self { saved }
        }
    }

    impl Drop for StderrRedirect {
        fn drop(&mut self) {
            use std::os::fd::AsRawFd;
            if let Some(fd) = &self.saved {
                let _ = nix::unistd::dup2(fd.as_raw_fd(), 2);
            }
        }
    }
}

#[cfg(windows)]
mod redirect {
    use std::os::windows::io::IntoRawHandle;

    /// Redirige le fd CRT 2 (libdvdread, libdvdcss, ffmpeg via CRT) vers un fichier.
    /// Sous une console, `_dup2` de l'UCRT met aussi à jour le handle standard Win32 :
    /// pas de `SetStdHandle` manuel.
    pub struct StderrRedirect {
        saved: Option<i32>,
    }

    impl StderrRedirect {
        pub fn to(path: &std::path::Path) -> Self {
            let none = Self { saved: None };
            // Pas de let-chain : MSRV 1.85.
            if let Some(dir) = path.parent() {
                if std::fs::create_dir_all(dir).is_err() {
                    return none;
                }
            }
            let Ok(log) = std::fs::File::create(path) else {
                return none;
            };
            // SAFETY : `open_osfhandle` prend possession du handle ; tous les fd
            // ouverts ici sont fermés sur chaque chemin.
            unsafe {
                let fd = libc::open_osfhandle(log.into_raw_handle() as libc::intptr_t, 0);
                if fd < 0 {
                    return none;
                }
                let saved = libc::dup(2);
                if saved < 0 {
                    libc::close(fd);
                    return none;
                }
                if libc::dup2(fd, 2) != 0 {
                    libc::close(saved);
                    libc::close(fd);
                    return none;
                }
                libc::close(fd);
                Self { saved: Some(saved) }
            }
        }
    }

    impl Drop for StderrRedirect {
        fn drop(&mut self) {
            if let Some(fd) = self.saved.take() {
                // SAFETY : `fd` vient de `dup(2)` dans `to`.
                unsafe {
                    libc::dup2(fd, 2);
                    libc::close(fd);
                }
            }
        }
    }
}

use redirect::StderrRedirect;

/// Lance la TUI jusqu'à ce que l'utilisateur quitte. Les messages d'erreur
/// des outils sont écrits dans `<temp_dir>/tui.log`.
pub fn run(config: Config, device: PathBuf) -> anyhow::Result<()> {
    let log_path = config.general.temp_dir.join("tui.log");
    discogre_core::set_parallel_encodes(config.general.parallel_encodes);
    // `init` installe un hook de panique qui restaure le terminal.
    let mut terminal = ratatui::init();
    let redirect = StderrRedirect::to(&log_path);
    let result = event_loop(&mut terminal, config, device);
    drop(redirect);
    ratatui::restore();
    result
}

fn event_loop(
    terminal: &mut ratatui::DefaultTerminal,
    config: Config,
    device: PathBuf,
) -> anyhow::Result<()> {
    let (tx, rx) = mpsc::channel::<Msg>();
    let mut app = App::new(config, device);
    app.set_drives(discogre_detect::OpticalDrive::scan());
    let mut tokens: HashMap<JobId, CancelToken> = HashMap::new();

    while app.running {
        app.tick_mascot(Instant::now());
        terminal.draw(|f| ui::draw(f, &app))?;
        // La mascotte anime jusqu'à 12 images/s.
        let tick = if app.config.general.mascot { 60 } else { 150 };
        if event::poll(Duration::from_millis(tick))? {
            match event::read()? {
                Event::Key(k) if k.kind == KeyEventKind::Press => {
                    if let Some(action) = app.on_key(k) {
                        match action {
                            Action::Quit => tokens.values().for_each(CancelToken::cancel),
                            Action::RefreshDrives => {
                                app.set_drives(discogre_detect::OpticalDrive::scan())
                            }
                            Action::Cancel(id) => {
                                if let Some(c) = tokens.get(&id) {
                                    c.cancel();
                                }
                            }
                            Action::Analyze(path) => {
                                let tx = tx.clone();
                                let config = app.config.clone();
                                std::thread::spawn(move || {
                                    let r = discogre_core::analyze(&path, &config)
                                        .map_err(|e| e.to_string());
                                    let _ = tx.send(Msg::Analysis(r));
                                });
                            }
                            Action::StartDvd(id, job) => {
                                let token = CancelToken::new();
                                tokens.insert(id, token.clone());
                                let temp = job.config.general.temp_dir.clone();
                                spawn_job(id, &tx, temp, token, move |ctx, work| {
                                    discogre_core::dvd::rip_dvd(&job, ctx, work)
                                });
                            }
                            Action::StartCd(id, job) => {
                                let token = CancelToken::new();
                                tokens.insert(id, token.clone());
                                let temp = job.config.general.temp_dir.clone();
                                spawn_job(id, &tx, temp, token, move |ctx, work| {
                                    discogre_core::cd::rip_cd(&job, ctx, work)
                                });
                            }
                        }
                    }
                }
                // Redimensionnement : le prochain tour redessine.
                _ => {}
            }
        }
        let mut refresh = false;
        while let Ok(msg) = rx.try_recv() {
            match &msg {
                Msg::JobDone(id, _) => {
                    tokens.remove(id);
                    refresh = true;
                }
                Msg::Event(_, ProgressEvent::DriveReleased) => refresh = true,
                _ => {}
            }
            app.on_msg(msg);
        }
        if refresh {
            app.set_drives(discogre_detect::OpticalDrive::scan());
        }
    }
    // Quitter pendant des rips : laisser le temps aux processus enfants de s'arrêter.
    let deadline = Instant::now() + Duration::from_secs(10);
    while !tokens.is_empty() {
        let left = deadline.saturating_duration_since(Instant::now());
        match rx.recv_timeout(left) {
            Ok(Msg::JobDone(id, _)) => {
                tokens.remove(&id);
            }
            Ok(_) => {}
            Err(_) => break,
        }
    }
    Ok(())
}
