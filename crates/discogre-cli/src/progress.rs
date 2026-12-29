//! Affichage de la progression avec indicatif.

use discogre_core::{ProgressEvent, ProgressSink, Stage};
use indicatif::{ProgressBar, ProgressStyle};
use std::sync::Mutex;
use std::time::Duration;

pub struct CliSink {
    bar: ProgressBar,
    stage: Mutex<Option<Stage>>,
    verbose: bool,
    /// Hors terminal (journal, pipe), indicatif n'affiche rien : on écrit des lignes.
    tty: bool,
    /// Dernier palier de 10 % affiché en mode lignes.
    last_decile: Mutex<u64>,
}

impl CliSink {
    pub fn new(verbose: bool) -> Self {
        let bar = ProgressBar::new_spinner();
        bar.enable_steady_tick(Duration::from_millis(120));
        Self {
            bar,
            stage: Mutex::new(None),
            verbose,
            tty: std::io::IsTerminal::is_terminal(&std::io::stderr()),
            last_decile: Mutex::new(u64::MAX),
        }
    }

    fn bar_style() -> ProgressStyle {
        ProgressStyle::with_template(
            "{prefix:>13.bold.cyan} [{bar:30.green/white}] {percent:>3}% {msg} (reste {eta})",
        )
        .unwrap_or_else(|_| ProgressStyle::default_bar())
        .progress_chars("=> ")
    }

    fn spinner_style() -> ProgressStyle {
        ProgressStyle::with_template("{prefix:>13.bold.cyan} {spinner} {msg}")
            .unwrap_or_else(|_| ProgressStyle::default_spinner())
    }

    fn line(&self, msg: String) {
        if self.tty {
            self.bar.println(msg);
        } else {
            eprintln!("{msg}");
        }
    }

    pub fn finish(&self) {
        self.bar.finish_and_clear();
    }
}

impl ProgressSink for CliSink {
    fn update(&self, event: ProgressEvent) {
        match event {
            ProgressEvent::StageChanged(s) => {
                let mut cur = self.stage.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(prev) = *cur
                    && prev != s
                {
                    self.line(format!("{:>13} ✓", prev.to_string()));
                }
                *cur = Some(s);
                *self.last_decile.lock().unwrap_or_else(|e| e.into_inner()) = u64::MAX;
                if !self.tty && s != Stage::Done {
                    eprintln!("{:>13} …", s.to_string());
                }
                if s == Stage::Done {
                    self.bar.finish_and_clear();
                    return;
                }
                self.bar.set_prefix(s.to_string());
                self.bar.set_style(Self::spinner_style());
                self.bar.set_length(0);
                self.bar.set_position(0);
                self.bar.reset_eta();
                self.bar.set_message("");
            }
            ProgressEvent::Progress {
                current,
                total,
                message,
            } => {
                if !self.tty && total > 0 {
                    let decile = current.min(total) * 10 / total;
                    let mut last = self.last_decile.lock().unwrap_or_else(|e| e.into_inner());
                    if *last != decile {
                        *last = decile;
                        eprintln!("{:>13}   {:>3} % {message}", "", decile * 10);
                    }
                }
                if total > 0 {
                    if self.bar.length() != Some(total) {
                        self.bar.set_style(Self::bar_style());
                        self.bar.set_length(total);
                    }
                    self.bar.set_position(current.min(total));
                }
                self.bar.set_message(message);
            }
            ProgressEvent::Warning(w) => self.line(format!("  ⚠ {w}")),
            ProgressEvent::Log(l) => {
                if self.verbose {
                    self.line(format!("    {l}"));
                }
            }
            ProgressEvent::Finished { output_path } => {
                self.line(format!("  → {}", output_path.display()));
            }
            ProgressEvent::Error(e) => self.line(format!("  ✗ {e}")),
            ProgressEvent::DiscMap(_)
            | ProgressEvent::DiscRead(_)
            | ProgressEvent::DriveReleased => {}
        }
    }
}
