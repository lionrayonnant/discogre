//! État de la TUI et gestion des touches (sans entrée/sortie : testable).

use crate::mascot::{Anim, Mascot};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use discogre_config::{BUILTIN_PROFILES, Config};
use discogre_core::cd::{CdAnalysis, CdJob};
use discogre_core::dvd::{DvdAnalysis, DvdJob, StreamSelection};
use discogre_core::{Analysis, DiscMap, ProgressEvent, Stage};
use discogre_detect::{DriveStatus, OpticalDrive};
use discogre_dvd::select::MIN_DURATION_SECS;
use discogre_metadata::AlbumMetadata;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// Identifiant d'un rip lancé depuis la TUI.
pub type JobId = u64;

/// Message reçu des threads de travail.
#[derive(Debug)]
pub enum Msg {
    Analysis(Result<Analysis, String>),
    Event(JobId, ProgressEvent),
    JobDone(JobId, Result<PathBuf, String>),
}

/// Action demandée à la boucle principale.
#[derive(Debug)]
pub enum Action {
    /// Quitter en annulant les rips en cours.
    Quit,
    RefreshDrives,
    Analyze(PathBuf),
    StartDvd(JobId, Box<DvdJob>),
    StartCd(JobId, Box<CdJob>),
    Cancel(JobId),
}

/// Un rip et son avancement.
pub struct JobView {
    pub id: JobId,
    pub drive: PathBuf,
    /// Le rip lit encore le disque.
    pub drive_busy: bool,
    pub view: ProgressView,
    pub result: Option<Result<PathBuf, String>>,
}

impl JobView {
    pub fn is_running(&self) -> bool {
        self.result.is_none()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HomeFocus {
    Sources,
    Jobs,
}

#[derive(Debug, Clone)]
pub struct DriveEntry {
    pub path: PathBuf,
    pub name: String,
    pub status: Option<DriveStatus>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DvdFocus {
    Titles,
    Audio,
    Subtitles,
}

pub struct DvdView {
    pub analysis: Box<DvdAnalysis>,
    /// Titres affichés (≥ 1 min).
    pub titles: Vec<u32>,
    pub cursor: usize,
    pub focus: DvdFocus,
    pub audio: Vec<bool>,
    pub subs: Vec<bool>,
    pub audio_cursor: usize,
    pub sub_cursor: usize,
}

impl DvdView {
    fn new(analysis: Box<DvdAnalysis>) -> Self {
        let mut titles: Vec<u32> = analysis
            .disc
            .titles
            .iter()
            .filter(|t| t.duration_secs >= MIN_DURATION_SECS)
            .map(|t| t.index)
            .collect();
        if titles.is_empty() {
            titles = analysis.disc.titles.iter().map(|t| t.index).collect();
        }
        let cursor = analysis
            .selection
            .main
            .and_then(|m| titles.iter().position(|t| *t == m))
            .unwrap_or(0);
        let mut v = Self {
            analysis,
            titles,
            cursor,
            focus: DvdFocus::Titles,
            audio: vec![],
            subs: vec![],
            audio_cursor: 0,
            sub_cursor: 0,
        };
        v.reset_streams();
        v
    }

    pub fn current(&self) -> Option<&discogre_dvd::DvdTitle> {
        self.titles
            .get(self.cursor)
            .and_then(|i| self.analysis.disc.title(*i))
    }

    fn reset_streams(&mut self) {
        let (a, s) = self
            .current()
            .map(|t| (t.audio_streams.len(), t.subtitle_streams.len()))
            .unwrap_or((0, 0));
        self.audio = vec![true; a];
        self.subs = vec![true; s];
        self.audio_cursor = 0;
        self.sub_cursor = 0;
    }

    fn selection(&self) -> StreamSelection {
        let pick = |v: &[bool]| {
            (!v.iter().all(|b| *b)).then(|| {
                v.iter()
                    .enumerate()
                    .filter(|(_, b)| **b)
                    .map(|(i, _)| i)
                    .collect()
            })
        };
        StreamSelection {
            audio: pick(&self.audio),
            subtitles: pick(&self.subs),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditTarget {
    TrackTitle(u32),
    AlbumTitle,
    AlbumArtist,
}

pub struct Edit {
    pub target: EditTarget,
    pub buffer: String,
}

pub struct CdView {
    pub analysis: Box<CdAnalysis>,
    pub release: usize,
    pub album: AlbumMetadata,
    pub tracks: Vec<u32>,
    pub selected: Vec<bool>,
    pub cursor: usize,
    pub edit: Option<Edit>,
}

impl CdView {
    fn new(analysis: Box<CdAnalysis>) -> Self {
        let tracks: Vec<u32> = analysis.toc.audio_tracks().map(|t| t.number).collect();
        let album = analysis
            .releases
            .first()
            .cloned()
            .unwrap_or_else(|| AlbumMetadata::unknown(&tracks));
        Self {
            selected: vec![true; tracks.len()],
            analysis,
            release: 0,
            album,
            tracks,
            cursor: 0,
            edit: None,
        }
    }

    fn track_title(&self, n: u32) -> String {
        self.album
            .track(n)
            .map(|t| t.title.clone())
            .unwrap_or_else(|| format!("Piste {n}"))
    }

    fn set_track_title(&mut self, n: u32, title: String) {
        if let Some(t) = self.album.tracks.iter_mut().find(|t| t.number == n) {
            t.title = title;
        } else {
            let mut unknown = AlbumMetadata::unknown(&[n]);
            let mut t = unknown.tracks.remove(0);
            t.title = title;
            self.album.tracks.push(t);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StageState {
    Pending,
    Running,
    Done,
}

pub struct ProgressView {
    pub title: String,
    pub stages: Vec<(Stage, StageState)>,
    pub current: u64,
    pub total: u64,
    pub message: String,
    pub log: Vec<String>,
    pub started: Instant,
    /// Point de référence pour l'ETA de l'étape courante.
    pub anchor: Option<(Instant, u64)>,
    pub cancelling: bool,
    /// Carte des secteurs du titre (DVD) et fraction lue.
    pub disc: Option<(DiscMap, f64)>,
    /// Rip de CD (sinon DVD) : fixe l'unité de `current`.
    pub cd: bool,
    pub stage_started: Instant,
    /// Derniers relevés de `current`, pour la vitesse instantanée.
    pub samples: VecDeque<(Instant, u64)>,
    pub warnings: usize,
}

/// Unité de `current` / `total` pour l'étape en cours.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    /// Secondes de média (ffmpeg).
    Seconds,
    /// Secteurs audio de 2 352 octets.
    CdSectors,
    /// Éléments (pistes…).
    Count,
}

/// Fenêtre de calcul de la vitesse instantanée.
const RATE_WINDOW: Duration = Duration::from_secs(8);

impl ProgressView {
    fn new(title: String, stages: &[Stage], cd: bool) -> Self {
        Self {
            title,
            stages: stages.iter().map(|s| (*s, StageState::Pending)).collect(),
            current: 0,
            total: 0,
            message: String::new(),
            log: Vec::new(),
            started: Instant::now(),
            anchor: None,
            cancelling: false,
            disc: None,
            cd,
            stage_started: Instant::now(),
            samples: VecDeque::new(),
            warnings: 0,
        }
    }

    pub fn running_stage(&self) -> Option<(usize, Stage)> {
        self.stages
            .iter()
            .position(|(_, s)| *s == StageState::Running)
            .map(|i| (i, self.stages[i].0))
    }

    pub fn unit(&self) -> Unit {
        match (self.cd, self.running_stage().map(|(_, s)| s)) {
            (true, Some(Stage::Extract)) => Unit::CdSectors,
            (false, Some(Stage::Extract | Stage::Encode)) => Unit::Seconds,
            _ => Unit::Count,
        }
    }

    /// Vitesse récente, en unités de `current` par seconde.
    pub fn rate(&self) -> Option<f64> {
        let (t0, v0) = *self.samples.front()?;
        let (t1, v1) = *self.samples.back()?;
        let dt = t1.duration_since(t0).as_secs_f64();
        (dt >= 1.5 && v1 >= v0).then(|| (v1 - v0) as f64 / dt)
    }

    /// Secondes restantes estimées pour l'étape courante.
    pub fn eta_secs(&self) -> Option<u64> {
        let (t0, v0) = self.anchor?;
        let elapsed = t0.elapsed().as_secs_f64();
        let done = self.current.saturating_sub(v0) as f64;
        if elapsed < 3.0 || done <= 0.0 || self.total == 0 {
            return None;
        }
        let rate = done / elapsed;
        Some((self.total.saturating_sub(self.current) as f64 / rate) as u64)
    }

    fn apply(&mut self, e: ProgressEvent) {
        match e {
            ProgressEvent::StageChanged(s) => {
                for (st, state) in &mut self.stages {
                    if *state == StageState::Running {
                        *state = StageState::Done;
                    }
                    if *st == s && s != Stage::Done {
                        *state = StageState::Running;
                    }
                }
                self.current = 0;
                self.total = 0;
                self.message.clear();
                self.anchor = None;
                self.stage_started = Instant::now();
                self.samples.clear();
            }
            ProgressEvent::Progress {
                current,
                total,
                message,
            } => {
                if total > 0 && self.anchor.is_none() {
                    self.anchor = Some((Instant::now(), current));
                }
                if total > 0 {
                    let now = Instant::now();
                    if self.samples.back().is_some_and(|(_, v)| *v > current) {
                        self.samples.clear();
                    }
                    self.samples.push_back((now, current));
                    while self.samples.len() > 2
                        && now.duration_since(self.samples[1].0) >= RATE_WINDOW
                    {
                        self.samples.pop_front();
                    }
                }
                self.current = current;
                self.total = total;
                self.message = message;
            }
            ProgressEvent::Warning(w) => {
                self.warnings += 1;
                self.log.push(format!("⚠ {w}"))
            }
            ProgressEvent::Log(l) => self.log.push(l),
            ProgressEvent::Finished { output_path } => {
                self.log.push(format!("→ {}", output_path.display()))
            }
            ProgressEvent::Error(e) => self.log.push(format!("✗ {e}")),
            ProgressEvent::DriveReleased => self
                .log
                .push("lecteur libéré : Échap pour ripper un autre disque".into()),
            ProgressEvent::DiscMap(m) => self.disc = Some((m, 0.0)),
            ProgressEvent::DiscRead(f) => {
                if let Some((_, read)) = &mut self.disc {
                    *read = f;
                }
            }
        }
    }
}

pub enum Screen {
    Home {
        cursor: usize,
    },
    Analyzing {
        device: PathBuf,
        since: Instant,
    },
    Dvd(Box<DvdView>),
    Cd(Box<CdView>),
    /// Détail d'un rip (en cours ou terminé).
    Job(JobId),
}

pub struct App {
    pub config: Config,
    pub profiles: Vec<String>,
    pub profile: usize,
    pub drives: Vec<DriveEntry>,
    /// Source passée en argument (`--device`), proposée en tête de liste.
    pub device: PathBuf,
    pub screen: Screen,
    /// Message d'état (erreur d'analyse…) affiché sur l'accueil.
    pub notice: Option<String>,
    pub running: bool,
    pub jobs: Vec<JobView>,
    next_job: JobId,
    pub home_focus: HomeFocus,
    pub job_cursor: usize,
    /// Premier `q` pendant des rips : le second quitte.
    quit_armed: bool,
    pub mascot: Mascot,
    /// Dernière touche pressée : l'ogre s'endort après une longue inactivité.
    last_input: Instant,
}

/// Inactivité au bout de laquelle l'ogre s'endort sur l'accueil.
const SLEEP_AFTER: Duration = Duration::from_secs(120);

/// Animation de l'ogre pour un rip.
fn job_anim(j: &JobView) -> Anim {
    let v = &j.view;
    match &j.result {
        Some(Ok(_)) => Anim::Heureux,
        Some(Err(_)) => Anim::Triste,
        None if v.cancelling => Anim::Colere,
        None => match v.stages.iter().find(|(_, s)| *s == StageState::Running) {
            Some((Stage::Metadata, _)) => Anim::Chercher,
            // Sprint final sur les 10 derniers pour cent.
            Some((Stage::Extract, _)) if v.total > 0 && v.current * 10 >= v.total * 9 => {
                Anim::Course
            }
            Some((Stage::Extract, _)) => Anim::Manger,
            Some((Stage::Encode, _)) => Anim::Encoder,
            Some((Stage::Tag | Stage::Verify, _)) => Anim::Verifier,
            Some((Stage::Done, _)) => Anim::Porter,
            Some((Stage::Detect | Stage::Analyze, _)) | None => Anim::Examiner,
        },
    }
}

impl App {
    pub fn new(config: Config, device: PathBuf) -> Self {
        // Le profil `gpu` (VAAPI) n'est pas pris en charge sous Windows.
        let mut profiles: Vec<String> = BUILTIN_PROFILES
            .iter()
            .filter(|p| !(cfg!(windows) && **p == "gpu"))
            .map(|s| s.to_string())
            .collect();
        for p in config.profiles.keys() {
            if !profiles.contains(p) {
                profiles.push(p.clone());
            }
        }
        let profile = profiles
            .iter()
            .position(|p| *p == config.general.default_profile)
            .unwrap_or(0);
        Self {
            config,
            profiles,
            profile,
            drives: Vec::new(),
            device,
            screen: Screen::Home { cursor: 0 },
            notice: None,
            running: true,
            jobs: Vec::new(),
            next_job: 1,
            home_focus: HomeFocus::Sources,
            job_cursor: 0,
            quit_armed: false,
            mascot: Mascot::new(Instant::now()),
            last_input: Instant::now(),
        }
    }

    /// Animation de fond de l'ogre, déduite de l'écran et des rips.
    fn mascot_base(&self, now: Instant) -> Anim {
        match &self.screen {
            Screen::Analyzing { since, .. }
                if now.saturating_duration_since(*since).as_secs() < 3 =>
            {
                Anim::Examiner
            }
            Screen::Analyzing { .. } => Anim::Marche,
            Screen::Dvd(_) | Screen::Cd(_) => Anim::Affame,
            Screen::Job(id) => self.job(*id).map(job_anim).unwrap_or(Anim::Idle),
            Screen::Home { .. } => {
                if let Some(j) = self.jobs.iter().find(|j| j.is_running()) {
                    job_anim(j)
                } else if self.drives.is_empty()
                    || now.saturating_duration_since(self.last_input) >= SLEEP_AFTER
                {
                    Anim::Dormir
                } else if self
                    .drives
                    .iter()
                    .any(|d| d.status == Some(DriveStatus::Ready))
                {
                    Anim::Affame
                } else if self
                    .drives
                    .iter()
                    .any(|d| d.status == Some(DriveStatus::TrayOpen))
                {
                    Anim::Ramasser
                } else {
                    Anim::Idle
                }
            }
        }
    }

    /// Met à jour l'animation de fond ; à appeler avant chaque rendu.
    pub fn tick_mascot(&mut self, now: Instant) {
        let base = self.mascot_base(now);
        self.mascot.set_base(base, now);
    }

    fn react(&mut self, anim: Anim, secs: f64) {
        self.mascot
            .react(anim, Duration::from_secs_f64(secs), Instant::now());
    }

    pub fn job(&self, id: JobId) -> Option<&JobView> {
        self.jobs.iter().find(|j| j.id == id)
    }

    fn job_mut(&mut self, id: JobId) -> Option<&mut JobView> {
        self.jobs.iter_mut().find(|j| j.id == id)
    }

    pub fn running_jobs(&self) -> usize {
        self.jobs.iter().filter(|j| j.is_running()).count()
    }

    /// Un rip en cours lit-il ce lecteur ?
    pub fn drive_busy(&self, path: &std::path::Path) -> bool {
        self.jobs
            .iter()
            .any(|j| j.is_running() && j.drive_busy && j.drive == path)
    }

    fn add_job(&mut self, drive: PathBuf, view: ProgressView) -> JobId {
        let id = self.next_job;
        self.next_job += 1;
        self.jobs.push(JobView {
            id,
            drive,
            drive_busy: true,
            view,
            result: None,
        });
        self.screen = Screen::Job(id);
        id
    }

    fn go_home(&mut self) {
        self.screen = Screen::Home { cursor: 0 };
    }

    /// Lecteurs détectés ; la source demandée est ajoutée si ce n'est pas un lecteur listé
    /// (un chemin vide signifie « aucune source » : rien n'est ajouté).
    pub fn set_drives(&mut self, drives: Vec<OpticalDrive>) {
        self.drives = drives
            .into_iter()
            .map(|d| DriveEntry {
                status: discogre_detect::drive_status(&d.path).ok(),
                name: format!("{} {}", d.vendor, d.model).trim().to_string(),
                path: d.path,
            })
            .collect();
        if !self.device.as_os_str().is_empty() && !self.drives.iter().any(|d| d.path == self.device)
        {
            self.drives.insert(
                0,
                DriveEntry {
                    path: self.device.clone(),
                    name: String::new(),
                    status: discogre_detect::drive_status(&self.device).ok(),
                },
            );
        }
    }

    pub fn profile_name(&self) -> &str {
        &self.profiles[self.profile]
    }

    pub fn is_editing(&self) -> bool {
        matches!(&self.screen, Screen::Cd(v) if v.edit.is_some())
    }

    pub fn on_msg(&mut self, msg: Msg) {
        match msg {
            Msg::Analysis(Ok(Analysis::Dvd(a))) => {
                self.screen = Screen::Dvd(Box::new(DvdView::new(a)))
            }
            Msg::Analysis(Ok(Analysis::Cd(a))) => {
                if !a.releases.is_empty() {
                    self.react(Anim::Heureux, 3.0);
                }
                self.screen = Screen::Cd(Box::new(CdView::new(a)))
            }
            Msg::Analysis(Err(e)) => {
                self.react(Anim::Erreur, 4.0);
                self.notice = Some(e);
                self.screen = Screen::Home { cursor: 0 };
            }
            Msg::Event(id, e) => {
                match &e {
                    ProgressEvent::Warning(_) => self.react(Anim::Surpris, 2.0),
                    ProgressEvent::DriveReleased => self.react(Anim::Ejecter, 2.0),
                    _ => {}
                }
                if let Some(j) = self.job_mut(id) {
                    if matches!(e, ProgressEvent::DriveReleased) {
                        j.drive_busy = false;
                    }
                    j.view.apply(e);
                }
            }
            Msg::JobDone(id, result) => {
                let cancelled = self.job(id).is_some_and(|j| j.view.cancelling);
                match &result {
                    Ok(_) => self.react(Anim::Victoire, 5.0),
                    Err(_) if cancelled => self.react(Anim::Colere, 2.5),
                    Err(_) => self.react(Anim::Erreur, 5.0),
                }
                if let Some(j) = self.job_mut(id) {
                    j.drive_busy = false;
                    j.result = Some(result);
                }
                if self.running_jobs() == 0 {
                    self.quit_armed = false;
                }
            }
        }
    }

    pub fn on_key(&mut self, key: KeyEvent) -> Option<Action> {
        self.last_input = Instant::now();
        let ctrl_c =
            key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL);
        if self.is_editing() {
            return self.on_edit_key(key);
        }
        if ctrl_c || key.code == KeyCode::Char('q') {
            let n = self.running_jobs();
            // Rips en cours : la première demande prévient, la seconde annule et quitte.
            if n > 0 && !self.quit_armed {
                self.quit_armed = true;
                self.notice = Some(format!(
                    "{n} rip(s) en cours : q de nouveau pour les annuler et quitter"
                ));
                return None;
            }
            self.running = false;
            return Some(Action::Quit);
        }
        self.quit_armed = false;
        let up = matches!(key.code, KeyCode::Up | KeyCode::Char('k'));
        let down = matches!(key.code, KeyCode::Down | KeyCode::Char('j'));
        let n_drives = self.drives.len();
        let n_jobs = self.jobs.len();
        if n_jobs == 0 {
            self.home_focus = HomeFocus::Sources;
        }
        self.job_cursor = self.job_cursor.min(n_jobs.saturating_sub(1));
        match &mut self.screen {
            Screen::Home { cursor } if self.home_focus == HomeFocus::Jobs => {
                if up {
                    self.job_cursor = self.job_cursor.saturating_sub(1);
                } else if down && self.job_cursor + 1 < n_jobs {
                    self.job_cursor += 1;
                }
                let _ = cursor;
                match key.code {
                    KeyCode::Tab => self.home_focus = HomeFocus::Sources,
                    KeyCode::Char('r') => return Some(Action::RefreshDrives),
                    KeyCode::Enter => {
                        let id = self.jobs.get(self.job_cursor)?.id;
                        self.screen = Screen::Job(id);
                    }
                    KeyCode::Char('d') | KeyCode::Delete
                        if self
                            .jobs
                            .get(self.job_cursor)
                            .is_some_and(|j| !j.is_running()) =>
                    {
                        self.jobs.remove(self.job_cursor);
                    }
                    _ => {}
                }
                None
            }
            Screen::Home { cursor } => {
                if up {
                    *cursor = cursor.saturating_sub(1);
                } else if down && *cursor + 1 < n_drives {
                    *cursor += 1;
                }
                match key.code {
                    KeyCode::Tab if n_jobs > 0 => {
                        self.home_focus = HomeFocus::Jobs;
                        None
                    }
                    KeyCode::Char('r') => Some(Action::RefreshDrives),
                    KeyCode::Enter => {
                        let path = self.drives.get(*cursor).map(|d| d.path.clone())?;
                        if self.drive_busy(&path) {
                            self.notice = Some(format!(
                                "{} est en cours de lecture par un rip",
                                path.display()
                            ));
                            return None;
                        }
                        self.notice = None;
                        self.screen = Screen::Analyzing {
                            device: path.clone(),
                            since: Instant::now(),
                        };
                        Some(Action::Analyze(path))
                    }
                    _ => None,
                }
            }
            Screen::Analyzing { .. } => None,
            Screen::Dvd(v) => {
                match key.code {
                    KeyCode::Esc => {
                        self.go_home();
                        return None;
                    }
                    KeyCode::Tab => {
                        v.focus = match v.focus {
                            DvdFocus::Titles => DvdFocus::Audio,
                            DvdFocus::Audio => DvdFocus::Subtitles,
                            DvdFocus::Subtitles => DvdFocus::Titles,
                        };
                    }
                    KeyCode::Char('p') => {
                        self.profile = (self.profile + 1) % self.profiles.len();
                    }
                    KeyCode::Char(' ') => match v.focus {
                        DvdFocus::Audio => {
                            if let Some(b) = v.audio.get_mut(v.audio_cursor) {
                                *b = !*b;
                            }
                        }
                        DvdFocus::Subtitles => {
                            if let Some(b) = v.subs.get_mut(v.sub_cursor) {
                                *b = !*b;
                            }
                        }
                        DvdFocus::Titles => {}
                    },
                    KeyCode::Enter => return self.start_dvd(),
                    _ => {}
                }
                if up || down {
                    let (cur, len) = match v.focus {
                        DvdFocus::Titles => (&mut v.cursor, v.titles.len()),
                        DvdFocus::Audio => (&mut v.audio_cursor, v.audio.len()),
                        DvdFocus::Subtitles => (&mut v.sub_cursor, v.subs.len()),
                    };
                    let before = *cur;
                    if up {
                        *cur = cur.saturating_sub(1);
                    } else if *cur + 1 < len {
                        *cur += 1;
                    }
                    if v.focus == DvdFocus::Titles && *cur != before {
                        v.reset_streams();
                    }
                }
                None
            }
            Screen::Cd(v) => {
                if up {
                    v.cursor = v.cursor.saturating_sub(1);
                } else if down && v.cursor + 1 < v.tracks.len() {
                    v.cursor += 1;
                }
                match key.code {
                    KeyCode::Esc => self.go_home(),
                    KeyCode::Char(' ') => {
                        if let Some(b) = v.selected.get_mut(v.cursor) {
                            *b = !*b;
                        }
                    }
                    KeyCode::Char('m') if v.analysis.releases.len() > 1 => {
                        v.release = (v.release + 1) % v.analysis.releases.len();
                        v.album = v.analysis.releases[v.release].clone();
                    }
                    KeyCode::Char('e') => {
                        if let Some(&n) = v.tracks.get(v.cursor) {
                            v.edit = Some(Edit {
                                target: EditTarget::TrackTitle(n),
                                buffer: v.track_title(n),
                            });
                        }
                    }
                    KeyCode::Char('a') => {
                        v.edit = Some(Edit {
                            target: EditTarget::AlbumTitle,
                            buffer: v.album.title.clone(),
                        })
                    }
                    KeyCode::Char('A') => {
                        v.edit = Some(Edit {
                            target: EditTarget::AlbumArtist,
                            buffer: v.album.artist.clone(),
                        })
                    }
                    KeyCode::Enter => return self.start_cd(),
                    _ => {}
                }
                None
            }
            Screen::Job(id) => {
                let id = *id;
                match key.code {
                    KeyCode::Char('c') => {
                        let j = self.job_mut(id)?;
                        if j.is_running() && !j.view.cancelling {
                            j.view.cancelling = true;
                            return Some(Action::Cancel(id));
                        }
                        None
                    }
                    // Le rip continue en arrière-plan.
                    KeyCode::Esc | KeyCode::Enter => {
                        let finished = self.job(id).is_some_and(|j| !j.is_running());
                        if key.code == KeyCode::Enter && !finished {
                            return None;
                        }
                        self.home_focus = HomeFocus::Jobs;
                        self.job_cursor = self.jobs.iter().position(|j| j.id == id).unwrap_or(0);
                        self.go_home();
                        Some(Action::RefreshDrives)
                    }
                    _ => None,
                }
            }
        }
    }

    fn on_edit_key(&mut self, key: KeyEvent) -> Option<Action> {
        let Screen::Cd(v) = &mut self.screen else {
            return None;
        };
        let edit = v.edit.as_mut()?;
        match key.code {
            KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                edit.buffer.push(c)
            }
            KeyCode::Backspace => {
                edit.buffer.pop();
            }
            KeyCode::Esc => v.edit = None,
            KeyCode::Enter => {
                let Edit { target, buffer } = v.edit.take()?;
                let value = buffer.trim().to_string();
                if !value.is_empty() {
                    match target {
                        EditTarget::TrackTitle(n) => v.set_track_title(n, value),
                        EditTarget::AlbumTitle => v.album.title = value,
                        EditTarget::AlbumArtist => v.album.artist = value,
                    }
                }
            }
            _ => {}
        }
        None
    }

    fn start_dvd(&mut self) -> Option<Action> {
        let Screen::Dvd(v) = &self.screen else {
            return None;
        };
        let title = v.current()?.clone();
        let config = match self.config.resolve(Some(self.profile_name()), None) {
            Ok(c) => c,
            Err(e) => {
                self.notice = Some(e.to_string());
                return None;
            }
        };
        let mut job = DvdJob::new(
            &v.analysis,
            &title,
            config.clone(),
            config.general.auto_eject,
        );
        job.streams = v.selection();
        let name = v.analysis.display_name().unwrap_or_else(|| "DVD".into());
        let view = ProgressView::new(
            format!(
                "{name} — titre {} (profil {})",
                title.index,
                self.profile_name()
            ),
            &[
                Stage::Metadata,
                Stage::Extract,
                Stage::Encode,
                Stage::Verify,
                Stage::Tag,
            ],
            false,
        );
        let id = self.add_job(job.source.clone(), view);
        Some(Action::StartDvd(id, Box::new(job)))
    }

    fn start_cd(&mut self) -> Option<Action> {
        let Screen::Cd(v) = &self.screen else {
            return None;
        };
        let tracks: Vec<u32> = v
            .tracks
            .iter()
            .zip(&v.selected)
            .filter(|(_, s)| **s)
            .map(|(n, _)| *n)
            .collect();
        if tracks.is_empty() {
            return None;
        }
        let config = self.config.clone();
        let mut job = CdJob::new(
            &v.analysis,
            Some(v.release),
            Some(tracks),
            config.clone(),
            config.general.auto_eject,
        );
        job.album = v.album.clone();
        let title = format!("{} — {}", v.album.artist, v.album.title);
        let view = ProgressView::new(
            title,
            &[
                Stage::Metadata,
                Stage::Extract,
                Stage::Verify,
                Stage::Encode,
                Stage::Tag,
            ],
            true,
        );
        let id = self.add_job(job.device.clone(), view);
        Some(Action::StartCd(id, Box::new(job)))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crossterm::event::KeyEvent;

    pub fn key(c: KeyCode) -> KeyEvent {
        KeyEvent::new(c, KeyModifiers::NONE)
    }

    pub fn cd_analysis() -> Box<CdAnalysis> {
        let toc = discogre_cd::Toc::from_offsets(1, &[0, 15000, 30000], 45000, &[]);
        Box::new(CdAnalysis {
            info: discogre_detect::DiscInfo {
                disc_type: discogre_detect::DiscType::CdAudio,
                label: None,
                size_bytes: 0,
                device_path: "/dev/sr0".into(),
                source: discogre_detect::SourceKind::Drive,
                status: DriveStatus::Ready,
            },
            musicbrainz_id: toc.musicbrainz_id(),
            toc,
            releases: vec![],
            warnings: vec![],
        })
    }

    pub fn app() -> App {
        let mut a = App::new(Config::default(), "/dev/sr0".into());
        a.drives = vec![DriveEntry {
            path: "/dev/sr0".into(),
            name: "Lecteur".into(),
            status: Some(DriveStatus::Ready),
        }];
        a
    }

    #[test]
    fn no_drive_and_empty_device_gives_empty_list() {
        // Sans lecteur détecté, la CLI passe un chemin vide.
        let mut a = App::new(Config::default(), PathBuf::new());
        a.set_drives(vec![]);
        assert!(a.drives.is_empty(), "aucune entrée au chemin vide");
        assert_eq!(a.mascot_base(Instant::now()), Anim::Dormir, "aucun disque");
        assert!(a.on_key(key(KeyCode::Enter)).is_none());
        assert!(a.on_key(key(KeyCode::Down)).is_none());
        assert!(matches!(a.screen, Screen::Home { cursor: 0 }));
    }

    #[test]
    fn mascot_follows_screens_and_stages() {
        let mut a = app();
        let now = Instant::now();
        assert_eq!(a.mascot_base(now), Anim::Affame, "disque prêt");
        a.drives[0].status = Some(DriveStatus::TrayOpen);
        assert_eq!(a.mascot_base(now), Anim::Ramasser);
        assert_eq!(a.mascot_base(now + SLEEP_AFTER), Anim::Dormir);
        a.drives.clear();
        assert_eq!(a.mascot_base(now), Anim::Dormir, "aucun lecteur");

        let mut a = app();
        a.on_key(key(KeyCode::Enter));
        assert_eq!(a.mascot_base(Instant::now()), Anim::Examiner);
        assert_eq!(
            a.mascot_base(Instant::now() + Duration::from_secs(5)),
            Anim::Marche
        );
        a.on_msg(Msg::Analysis(Ok(Analysis::Cd(cd_analysis()))));
        a.on_key(key(KeyCode::Enter));
        let stage = |a: &mut App, s| a.on_msg(Msg::Event(1, ProgressEvent::StageChanged(s)));
        let base = |a: &App| a.mascot_base(Instant::now());
        stage(&mut a, Stage::Metadata);
        assert_eq!(base(&a), Anim::Chercher);
        stage(&mut a, Stage::Extract);
        assert_eq!(base(&a), Anim::Manger);
        a.on_msg(Msg::Event(
            1,
            ProgressEvent::Progress {
                current: 95,
                total: 100,
                message: String::new(),
            },
        ));
        assert_eq!(base(&a), Anim::Course, "sprint final");
        stage(&mut a, Stage::Encode);
        assert_eq!(base(&a), Anim::Encoder);
        // Sur l'accueil, l'ogre suit le rip en cours.
        a.on_key(key(KeyCode::Esc));
        assert_eq!(base(&a), Anim::Encoder);

        a.on_msg(Msg::Event(1, ProgressEvent::Warning("rayure".into())));
        assert_eq!(a.mascot.frame(Instant::now()).0, Anim::Surpris);
        a.on_msg(Msg::JobDone(1, Err("illisible".into())));
        assert_eq!(a.mascot.frame(Instant::now()).0, Anim::Erreur);
        a.tick_mascot(Instant::now());
        assert_eq!(
            a.mascot.frame(Instant::now() + Duration::from_secs(6)).0,
            Anim::Affame,
            "réaction terminée : retour au disque prêt"
        );
    }

    #[test]
    fn home_enter_starts_analysis_and_q_quits() {
        let mut a = app();
        assert!(
            matches!(a.on_key(key(KeyCode::Enter)), Some(Action::Analyze(p)) if p.as_path() == std::path::Path::new("/dev/sr0"))
        );
        assert!(matches!(a.screen, Screen::Analyzing { .. }));
        a.on_msg(Msg::Analysis(Err("pas de disque".into())));
        assert!(matches!(a.screen, Screen::Home { .. }));
        assert_eq!(a.notice.as_deref(), Some("pas de disque"));
        assert!(matches!(
            a.on_key(key(KeyCode::Char('q'))),
            Some(Action::Quit)
        ));
        assert!(!a.running);
    }

    #[test]
    fn cd_edit_select_and_start() {
        let mut a = app();
        a.on_msg(Msg::Analysis(Ok(Analysis::Cd(cd_analysis()))));
        // Désélectionner la piste 2, renommer la piste 1, l'album.
        a.on_key(key(KeyCode::Down));
        a.on_key(key(KeyCode::Char(' ')));
        a.on_key(key(KeyCode::Up));
        a.on_key(key(KeyCode::Char('e')));
        assert!(a.is_editing());
        for _ in 0.."Piste 1".len() {
            a.on_key(key(KeyCode::Backspace));
        }
        for c in "Intro q".chars() {
            a.on_key(key(KeyCode::Char(c)));
        }
        a.on_key(key(KeyCode::Enter));
        assert!(
            !a.is_editing(),
            "« q » tapé pendant l'édition ne quitte pas"
        );
        a.on_key(key(KeyCode::Char('a')));
        a.on_key(key(KeyCode::Esc));
        let Some(Action::StartCd(_, job)) = a.on_key(key(KeyCode::Enter)) else {
            panic!("rip CD attendu");
        };
        assert_eq!(job.tracks, [1, 3]);
        assert_eq!(job.album.track(1).unwrap().title, "Intro q");
        assert_eq!(job.album.title, "Album inconnu", "édition annulée");
        assert!(matches!(a.screen, Screen::Job(1)));
    }

    #[test]
    fn progress_events_cancel_and_done() {
        let mut a = app();
        a.on_msg(Msg::Analysis(Ok(Analysis::Cd(cd_analysis()))));
        let Some(Action::StartCd(id, _)) = a.on_key(key(KeyCode::Enter)) else {
            panic!()
        };
        a.on_msg(Msg::Event(id, ProgressEvent::StageChanged(Stage::Extract)));
        a.on_msg(Msg::Event(
            id,
            ProgressEvent::Progress {
                current: 10,
                total: 100,
                message: "piste 1".into(),
            },
        ));
        a.on_msg(Msg::Event(id, ProgressEvent::Warning("rayure".into())));
        a.on_msg(Msg::Event(99, ProgressEvent::Warning("autre rip".into())));
        let p = &a.job(id).unwrap().view;
        assert_eq!(p.current, 10);
        assert!(p.stages.contains(&(Stage::Extract, StageState::Running)));
        assert_eq!(p.log, ["⚠ rayure"]);
        assert!(matches!(
            a.on_key(key(KeyCode::Char('c'))),
            Some(Action::Cancel(i)) if i == id
        ));
        assert!(
            a.on_key(key(KeyCode::Char('c'))).is_none(),
            "une seule annulation"
        );
        // q : avertit d'abord, puis quitte.
        assert!(a.on_key(key(KeyCode::Char('q'))).is_none());
        assert!(a.running && a.notice.is_some());
        a.on_msg(Msg::JobDone(id, Err("opération annulée".into())));
        assert!(matches!(a.job(id).unwrap().result, Some(Err(_))));
        assert!(matches!(
            a.on_key(key(KeyCode::Enter)),
            Some(Action::RefreshDrives)
        ));
        assert!(matches!(a.screen, Screen::Home { .. }));
        assert_eq!(a.home_focus, HomeFocus::Jobs);
        // Rip terminé : retiré avec d ; q quitte directement.
        a.on_key(key(KeyCode::Char('d')));
        assert!(a.jobs.is_empty());
        assert!(matches!(
            a.on_key(key(KeyCode::Char('q'))),
            Some(Action::Quit)
        ));
    }

    #[test]
    fn second_disc_while_first_encodes() {
        let mut a = app();
        a.on_msg(Msg::Analysis(Ok(Analysis::Cd(cd_analysis()))));
        let Some(Action::StartCd(first, _)) = a.on_key(key(KeyCode::Enter)) else {
            panic!()
        };
        // Retour à l'accueil pendant l'extraction : le lecteur est occupé.
        a.on_key(key(KeyCode::Esc));
        a.on_key(key(KeyCode::Tab));
        assert_eq!(a.home_focus, HomeFocus::Sources);
        assert!(a.on_key(key(KeyCode::Enter)).is_none());
        assert!(a.notice.as_deref().unwrap().contains("en cours de lecture"));

        // Extraction finie : le lecteur est libre, le rip continue.
        a.on_msg(Msg::Event(
            first,
            ProgressEvent::StageChanged(Stage::Encode),
        ));
        a.on_msg(Msg::Event(first, ProgressEvent::DriveReleased));
        assert!(matches!(
            a.on_key(key(KeyCode::Enter)),
            Some(Action::Analyze(_))
        ));
        a.on_msg(Msg::Analysis(Ok(Analysis::Cd(cd_analysis()))));
        let Some(Action::StartCd(second, _)) = a.on_key(key(KeyCode::Enter)) else {
            panic!()
        };
        assert_ne!(first, second);
        assert_eq!(a.running_jobs(), 2);
        a.on_msg(Msg::JobDone(first, Ok("/rips/A".into())));
        assert_eq!(a.running_jobs(), 1);
        assert!(a.job(second).unwrap().drive_busy);
    }
}
