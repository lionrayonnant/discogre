//! Lancement de processus externes (ffmpeg, cd-paranoia, flac…) avec lecture
//! ligne à ligne de leurs sorties et annulation coopérative.

use std::collections::VecDeque;
use std::ffi::OsStr;
use std::io::{BufRead, BufReader, Read};
use std::path::PathBuf;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;
#[cfg(unix)]
use std::time::Instant;

/// Jeton d'annulation partagé entre l'interface et le pipeline.
#[derive(Debug, Clone, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }

    /// Retourne `Err(ProcessError::Cancelled)` si l'annulation a été demandée.
    pub fn check(&self) -> Result<(), ProcessError> {
        if self.is_cancelled() {
            Err(ProcessError::Cancelled)
        } else {
            Ok(())
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ProcessError {
    #[error("programme introuvable : {0}")]
    NotFound(String),
    #[error("{program} a échoué ({status})\n{stderr_tail}")]
    Failed {
        program: String,
        status: String,
        stderr_tail: String,
    },
    #[error("opération annulée")]
    Cancelled,
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

/// Flux d'où provient une ligne.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stream {
    Stdout,
    Stderr,
}

/// Résultat d'une exécution réussie.
#[derive(Debug)]
pub struct Output {
    pub status: ExitStatus,
    /// Dernières lignes de stderr (au plus [`STDERR_TAIL`]).
    pub stderr_tail: Vec<String>,
}

/// Nombre de lignes de stderr conservées pour les messages d'erreur.
pub const STDERR_TAIL: usize = 20;
#[cfg(unix)]
const KILL_GRACE: Duration = Duration::from_secs(5);
const POLL: Duration = Duration::from_millis(100);

/// Cherche un exécutable dans le `PATH`.
pub fn which(program: &str) -> Option<PathBuf> {
    if program.contains('/') || (cfg!(windows) && program.contains('\\')) {
        let p = PathBuf::from(program);
        return candidates(&p).into_iter().find(|c| is_executable(c));
    }
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .flat_map(|dir| candidates(&dir.join(program)))
        .find(|p| is_executable(p))
}

/// Noms à essayer pour `p` : tel quel sous Unix ; sous Windows, avec chaque
/// extension de `PATHEXT` (`ffmpeg` → `ffmpeg.exe`).
#[cfg(unix)]
fn candidates(p: &std::path::Path) -> Vec<PathBuf> {
    vec![p.to_path_buf()]
}

#[cfg(windows)]
fn candidates(p: &std::path::Path) -> Vec<PathBuf> {
    if p.extension().is_some() {
        return vec![p.to_path_buf()];
    }
    let exts = std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into());
    exts.split(';')
        .filter(|e| !e.is_empty())
        .map(|e| {
            let mut s = p.as_os_str().to_owned();
            s.push(e.to_ascii_lowercase());
            PathBuf::from(s)
        })
        .collect()
}

#[cfg(unix)]
fn is_executable(p: &std::path::Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(p)
        .map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

#[cfg(windows)]
fn is_executable(p: &std::path::Path) -> bool {
    std::fs::metadata(p).map(|m| m.is_file()).unwrap_or(false)
}

/// Exécute `cmd`, appelle `on_line` pour chaque ligne de stdout/stderr
/// (séparateurs `\n` et `\r`), et tue le processus si `cancel` est déclenché.
///
/// Un code de sortie non nul produit [`ProcessError::Failed`].
pub fn run(
    cmd: &mut Command,
    cancel: &CancelToken,
    mut on_line: impl FnMut(Stream, &str),
) -> Result<Output, ProcessError> {
    let program = cmd.get_program().to_string_lossy().into_owned();
    cancel.check()?;
    tracing::debug!(
        "exec: {} {}",
        program,
        cmd.get_args()
            .map(OsStr::to_string_lossy)
            .collect::<Vec<_>>()
            .join(" ")
    );

    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => ProcessError::NotFound(program.clone()),
            _ => ProcessError::Io(e),
        })?;

    let (tx, rx) = mpsc::channel::<(Stream, String)>();
    let readers = [
        spawn_reader(child.stdout.take(), Stream::Stdout, tx.clone()),
        spawn_reader(child.stderr.take(), Stream::Stderr, tx),
    ];

    let mut tail: VecDeque<String> = VecDeque::with_capacity(STDERR_TAIL);
    let mut cancelled = false;
    loop {
        match rx.recv_timeout(POLL) {
            Ok((stream, line)) => {
                if stream == Stream::Stderr {
                    if tail.len() == STDERR_TAIL {
                        tail.pop_front();
                    }
                    tail.push_back(line.clone());
                }
                on_line(stream, &line);
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            // Les deux lecteurs ont terminé : le processus a fermé ses sorties.
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
        if !cancelled && cancel.is_cancelled() {
            cancelled = true;
            terminate(&mut child);
        }
    }
    for r in readers.into_iter().flatten() {
        let _ = r.join();
    }
    let status = child.wait()?;
    if cancelled || cancel.is_cancelled() {
        return Err(ProcessError::Cancelled);
    }
    let stderr_tail: Vec<String> = tail.into_iter().collect();
    if !status.success() {
        return Err(ProcessError::Failed {
            program,
            status: status.to_string(),
            stderr_tail: stderr_tail.join("\n"),
        });
    }
    Ok(Output {
        status,
        stderr_tail,
    })
}

/// SIGTERM, puis SIGKILL si le processus ne s'arrête pas dans le délai de grâce.
#[cfg(unix)]
fn terminate(child: &mut Child) {
    use nix::sys::signal::{Signal, kill};
    use nix::unistd::Pid;
    let pid = Pid::from_raw(child.id() as i32);
    let _ = kill(pid, Signal::SIGTERM);
    let deadline = Instant::now() + KILL_GRACE;
    while Instant::now() < deadline {
        if let Ok(Some(_)) = child.try_wait() {
            return;
        }
        thread::sleep(POLL);
    }
    let _ = child.kill();
}

/// Windows n'a pas de SIGTERM pour un processus console sans fenêtre :
/// arrêt immédiat (`TerminateProcess`).
#[cfg(windows)]
fn terminate(child: &mut Child) {
    let _ = child.kill();
}

fn spawn_reader<R: Read + Send + 'static>(
    src: Option<R>,
    stream: Stream,
    tx: mpsc::Sender<(Stream, String)>,
) -> Option<thread::JoinHandle<()>> {
    let src = src?;
    Some(thread::spawn(move || {
        let mut reader = BufReader::new(src);
        let mut buf = Vec::new();
        loop {
            buf.clear();
            match read_segment(&mut reader, &mut buf) {
                Ok(0) => break,
                Ok(_) => {
                    let line = String::from_utf8_lossy(&buf);
                    let line = line.trim_end_matches(['\n', '\r']);
                    if !line.is_empty() && tx.send((stream, line.to_string())).is_err() {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
    }))
}

/// Lit jusqu'à `\n` ou `\r` inclus. Retourne le nombre d'octets lus (0 = EOF).
fn read_segment<R: BufRead>(r: &mut R, out: &mut Vec<u8>) -> std::io::Result<usize> {
    let mut total = 0;
    loop {
        let (done, used) = {
            let available = r.fill_buf()?;
            if available.is_empty() {
                return Ok(total);
            }
            match available.iter().position(|&b| b == b'\n' || b == b'\r') {
                Some(i) => {
                    out.extend_from_slice(&available[..=i]);
                    (true, i + 1)
                }
                None => {
                    out.extend_from_slice(available);
                    (false, available.len())
                }
            }
        };
        r.consume(used);
        total += used;
        if done {
            return Ok(total);
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn sh(script: &str) -> Command {
        let mut c = Command::new("sh");
        c.arg("-c").arg(script);
        c
    }

    #[test]
    fn collects_lines_from_both_streams_and_cr() {
        let mut lines = Vec::new();
        run(
            &mut sh("printf 'a\\nb\\rc\\n'; printf 'err\\n' >&2"),
            &CancelToken::new(),
            |s, l| lines.push((s, l.to_string())),
        )
        .unwrap();
        let out: Vec<_> = lines
            .iter()
            .filter(|(s, _)| *s == Stream::Stdout)
            .map(|(_, l)| l.as_str())
            .collect();
        assert_eq!(out, ["a", "b", "c"]);
        assert!(lines.contains(&(Stream::Stderr, "err".into())));
    }

    #[test]
    fn non_zero_exit_reports_stderr_tail() {
        let err = run(
            &mut sh("echo boom >&2; exit 3"),
            &CancelToken::new(),
            |_, _| {},
        )
        .unwrap_err();
        match err {
            ProcessError::Failed { stderr_tail, .. } => assert_eq!(stderr_tail, "boom"),
            e => panic!("inattendu : {e}"),
        }
    }

    #[test]
    fn missing_program_is_not_found() {
        let err = run(
            &mut Command::new("discogre-programme-inexistant"),
            &CancelToken::new(),
            |_, _| {},
        )
        .unwrap_err();
        assert!(matches!(err, ProcessError::NotFound(_)));
    }

    #[test]
    fn cancel_kills_long_process() {
        let token = CancelToken::new();
        let t2 = token.clone();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(200));
            t2.cancel();
        });
        let start = Instant::now();
        let err = run(&mut sh("exec sleep 60"), &token, |_, _| {}).unwrap_err();
        assert!(matches!(err, ProcessError::Cancelled));
        assert!(start.elapsed() < Duration::from_secs(6));
    }

    #[test]
    fn which_finds_sh() {
        assert!(which("sh").is_some());
        assert!(which("discogre-programme-inexistant").is_none());
    }
}
