//! Lancement de processus externes (ffmpeg, cd-paranoia, flac…) avec lecture
//! ligne à ligne de leurs sorties et annulation coopérative.

use std::collections::VecDeque;
use std::ffi::OsStr;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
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

/// Cherche un exécutable : d'abord à côté de discogre (archive Windows
/// tout-en-un), puis dans le `PATH`. Sous Windows, essaie `PATHEXT`.
pub fn which(program: &str) -> Option<PathBuf> {
    if program.contains('/') || program.contains('\\') {
        let p = PathBuf::from(program);
        return is_executable(&p).then_some(p);
    }
    let pathext = std::env::var("PATHEXT").ok();
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf));
    let path_dirs = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect::<Vec<_>>())
        .unwrap_or_default();
    exe_dir
        .into_iter()
        .chain(path_dirs)
        .flat_map(|dir| candidates(&dir, program, pathext.as_deref()))
        .find(|p| is_executable(p))
}

/// Chemins candidats pour `program` dans `dir`. Sous Windows, un nom sans
/// extension n'est jamais exécutable tel quel : on essaie `PATHEXT`.
fn candidates(dir: &Path, program: &str, pathext: Option<&str>) -> Vec<PathBuf> {
    if !cfg!(windows) || Path::new(program).extension().is_some() {
        return vec![dir.join(program)];
    }
    native_extensions(pathext)
        .into_iter()
        .map(|e| dir.join(format!("{program}{e}")))
        .collect()
}

/// Extensions de `PATHEXT` lançables directement par `CreateProcess` (`.exe`,
/// `.com`, casse ignorée), dans l'ordre de `PATHEXT`. `.bat`/`.cmd` passeraient
/// par `cmd.exe` (le petit-fils survivrait à l'annulation), `.vbs`/`.js` ne
/// sont pas des exécutables.
fn native_extensions(pathext: Option<&str>) -> Vec<&str> {
    let exts: Vec<&str> = pathext
        .unwrap_or_default()
        .split(';')
        .filter(|e| e.eq_ignore_ascii_case(".exe") || e.eq_ignore_ascii_case(".com"))
        .collect();
    if exts.is_empty() {
        vec![".COM", ".EXE"]
    } else {
        exts
    }
}

#[cfg(unix)]
fn is_executable(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(p)
        .map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

#[cfg(windows)]
fn is_executable(p: &Path) -> bool {
    p.is_file()
}

/// `Command` pour un outil externe, résolu par [`which`] ; à défaut le nom
/// nu (l'erreur « introuvable » survient au lancement).
pub fn command(program: &str) -> Command {
    Command::new(which(program).unwrap_or_else(|| PathBuf::from(program)))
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

/// Unix : SIGTERM puis SIGKILL après le délai de grâce.
#[cfg(unix)]
fn terminate(child: &mut Child) {
    use nix::sys::signal::{Signal, kill};
    use nix::unistd::Pid;
    let _ = kill(Pid::from_raw(child.id() as i32), Signal::SIGTERM);
    let deadline = Instant::now() + KILL_GRACE;
    while Instant::now() < deadline {
        if let Ok(Some(_)) = child.try_wait() {
            return;
        }
        thread::sleep(POLL);
    }
    let _ = child.kill();
}

/// Windows : pas de signal gracieux, `TerminateProcess` directement.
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

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    fn sh(script: &str) -> Command {
        let mut c = Command::new("sh");
        c.arg("-c").arg(script);
        c
    }

    #[cfg(unix)]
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

    #[cfg(unix)]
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

    #[cfg(unix)]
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

    #[cfg(unix)]
    #[test]
    fn which_finds_sh() {
        assert!(which("sh").is_some());
        assert!(which("discogre-programme-inexistant").is_none());
    }

    #[test]
    fn which_prefers_exe_dir() {
        let dir = std::env::current_exe()
            .unwrap()
            .parent()
            .unwrap()
            .to_path_buf();
        let name = format!("discogre-outil-{}", std::process::id());
        // Sous Windows, PATHEXT est en majuscules : on crée le fichier tel qu'il sera cherché.
        let file = dir.join(if cfg!(windows) {
            format!("{name}.EXE")
        } else {
            name.clone()
        });
        std::fs::write(&file, b"").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let found = which(&name);
        std::fs::remove_file(&file).unwrap();
        assert_eq!(found, Some(file));
    }

    #[test]
    fn candidates_per_platform() {
        let d = std::path::Path::new("d");
        if cfg!(windows) {
            assert_eq!(
                candidates(d, "ffmpeg", Some(".COM;.EXE;.BAT;.CMD")),
                vec![d.join("ffmpeg.COM"), d.join("ffmpeg.EXE")]
            );
            // Un nom avec extension est pris tel quel.
            assert_eq!(
                candidates(d, "ffmpeg.exe", Some(".EXE")),
                vec![d.join("ffmpeg.exe")]
            );
        } else {
            assert_eq!(
                candidates(d, "ffmpeg", Some(".EXE")),
                vec![d.join("ffmpeg")]
            );
        }
    }

    #[test]
    fn only_exe_and_com_extensions() {
        // Ordre de PATHEXT conservé, casse ignorée ; .BAT/.CMD/.VBS/.JS écartés.
        assert_eq!(
            native_extensions(Some(".bat;.Exe;.CMD;.VBS;.JS;.com;;")),
            vec![".Exe", ".com"]
        );
        assert_eq!(native_extensions(None), vec![".COM", ".EXE"]);
        assert_eq!(native_extensions(Some(".CMD")), vec![".COM", ".EXE"]);
    }

    #[test]
    fn command_falls_back_to_bare_name() {
        let c = command("discogre-programme-inexistant");
        assert_eq!(c.get_program(), "discogre-programme-inexistant");
    }

    #[cfg(windows)]
    #[test]
    fn which_finds_cmd() {
        assert!(which("cmd").is_some());
    }

    #[cfg(windows)]
    #[test]
    fn cancel_kills_child_on_windows() {
        let cancel = CancelToken::new();
        let c2 = cancel.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(500));
            c2.cancel();
        });
        let start = std::time::Instant::now();
        let r = run(
            Command::new("powershell").args(["-NoProfile", "-Command", "Start-Sleep 30"]),
            &cancel,
            |_, _| {},
        );
        assert!(matches!(r, Err(ProcessError::Cancelled)));
        assert!(start.elapsed() < std::time::Duration::from_secs(10));
    }
}
