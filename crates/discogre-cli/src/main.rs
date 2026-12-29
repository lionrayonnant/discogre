mod doctor;
mod info;
mod progress;
mod rip;
mod watch;

use clap::{Parser, Subcommand};
use discogre_config::Config;
use discogre_core::{CancelToken, CoreError};
use discogre_detect::{DetectError, OpticalDrive};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::OnceLock;
use tracing_subscriber::EnvFilter;

/// Codes de sortie documentés (spec §9).
pub mod exit {
    pub const ERROR: u8 = 1;
    pub const NO_DISC: u8 = 3;
    pub const MISSING_DEP: u8 = 4;
    pub const CANCELLED: u8 = 130;
}

#[derive(Parser)]
#[command(
    name = "discogre",
    version,
    about = "Dévore vos disques — rip DVD et CD audio"
)]
pub struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,

    /// Lecteur optique, image ISO ou dossier VIDEO_TS (défaut : `device.path` de la configuration)
    #[arg(short, long, global = true)]
    device: Option<PathBuf>,

    /// Profil d'encodage (standard, rapide, archive ou profil utilisateur)
    #[arg(short, long, global = true)]
    profile: Option<String>,

    /// Dossier de sortie (surcharge `general.output_dir`)
    #[arg(short, long, global = true)]
    output: Option<PathBuf>,

    /// Mode verbeux (-v, -vv, -vvv)
    #[arg(short, long, action = clap::ArgAction::Count, global = true)]
    verbose: u8,
}

#[derive(Subcommand)]
enum Commands {
    /// Ripper le disque inséré
    Rip {
        /// Titre DVD à extraire (défaut : titre principal détecté)
        #[arg(short, long)]
        title: Option<u32>,
        /// Pistes CD à extraire, ex. `1,3-5` (défaut : toutes)
        #[arg(long)]
        tracks: Option<String>,
        /// Ne pas éjecter le disque à la fin de l'extraction
        #[arg(long)]
        no_eject: bool,
    },
    /// Afficher les informations du disque
    Info {
        /// Sortie JSON
        #[arg(long)]
        json: bool,
    },
    /// Gérer la configuration
    Config {
        /// Afficher la configuration actuelle
        #[arg(long)]
        show: bool,
        /// Ouvrir le fichier de configuration dans l'éditeur
        #[arg(long)]
        edit: bool,
        /// Créer la configuration par défaut
        #[arg(long)]
        init: bool,
        /// Afficher le chemin du fichier de configuration
        #[arg(long)]
        path: bool,
    },
    /// Vérifier les dépendances système
    Doctor,
    /// Lancer l'interface TUI interactive
    Tui,
    /// Surveiller le lecteur et ripper automatiquement chaque disque inséré
    Watch {
        /// Intervalle de scrutation en secondes (défaut : 5)
        #[arg(long, default_value_t = 5)]
        poll: u64,
    },
    /// Lister les lecteurs optiques
    Drives,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let filter = match cli.verbose {
        0 => "discogre=warn",
        1 => "discogre=info",
        2 => "discogre=debug",
        _ => "discogre=trace",
    };
    // RUST_LOG reste prioritaire s'il est défini.
    let env_filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(filter));
    tracing_subscriber::fmt()
        .with_env_filter(env_filter)
        .with_writer(std::io::stderr)
        .init();

    match run(cli) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("erreur : {e:#}");
            ExitCode::from(exit_code(&e))
        }
    }
}

fn exit_code(e: &anyhow::Error) -> u8 {
    if let Some(c) = e.downcast_ref::<CoreError>() {
        return match c {
            CoreError::NoDisc => exit::NO_DISC,
            CoreError::MissingDependency(_) => exit::MISSING_DEP,
            CoreError::Cancelled => exit::CANCELLED,
            _ => exit::ERROR,
        };
    }
    if let Some(DetectError::NoDisc { .. } | DetectError::NotFound(_)) =
        e.downcast_ref::<DetectError>()
    {
        return exit::NO_DISC;
    }
    exit::ERROR
}

/// Charge la configuration ; une config invalide est une erreur explicite.
fn load_config() -> anyhow::Result<(Config, PathBuf)> {
    let path = Config::config_path();
    let config = Config::load(&path).map_err(|e| anyhow::anyhow!("{} : {e}", path.display()))?;
    Ok((config, path))
}

/// Jeton annulé au premier Ctrl-C ; le second quitte immédiatement.
///
/// Un seul gestionnaire peut être installé par processus : tous les appels
/// partagent donc le même jeton (`watch` enchaîne plusieurs rips).
pub fn install_ctrlc() -> CancelToken {
    static TOKEN: OnceLock<CancelToken> = OnceLock::new();
    TOKEN
        .get_or_init(|| {
            let token = CancelToken::new();
            let t = token.clone();
            let installed = ctrlc::set_handler(move || {
                if t.is_cancelled() {
                    std::process::exit(exit::CANCELLED as i32);
                }
                eprintln!("\nannulation en cours… (Ctrl-C à nouveau pour forcer)");
                t.cancel();
            });
            if let Err(e) = installed {
                tracing::warn!("Ctrl-C ne pourra pas annuler proprement : {e}");
            }
            token
        })
        .clone()
}

fn print_drives() {
    let drives = OpticalDrive::scan();
    if drives.is_empty() {
        println!("Aucun lecteur optique détecté.");
        return;
    }
    for drive in &drives {
        let status = discogre_detect::drive_status(&drive.path)
            .map(|s| s.to_string())
            .unwrap_or_else(|e| e.to_string());
        println!(
            "  {} — {} {} ({status})",
            drive.path.display(),
            drive.vendor,
            drive.model
        );
    }
}

fn run(cli: Cli) -> anyhow::Result<ExitCode> {
    let (config, config_path) = match &cli.command {
        // `config --init/--edit/--path` et `doctor` doivent fonctionner même si la config est invalide.
        Some(Commands::Config { show: false, .. }) | Some(Commands::Doctor) => {
            (Config::default(), Config::config_path())
        }
        _ => load_config()?,
    };
    for opt in config.v1_ignored_options() {
        tracing::warn!("option sans effet : {opt}");
    }
    let device = cli
        .device
        .clone()
        .unwrap_or_else(|| config.device.path.clone());

    match cli.command {
        Some(Commands::Drives) => print_drives(),
        Some(Commands::Doctor) => {
            if !doctor::report() {
                return Ok(ExitCode::from(exit::MISSING_DEP));
            }
        }
        Some(Commands::Info { json }) => info::run(&device, &config, json)?,
        Some(Commands::Rip {
            title,
            tracks,
            no_eject,
        }) => {
            let config = config.resolve(cli.profile.as_deref(), cli.output.as_deref())?;
            rip::run(
                &config,
                rip::RipArgs {
                    device: &device,
                    title,
                    tracks: tracks.as_deref(),
                    no_eject,
                    verbose: cli.verbose > 0,
                },
            )?
        }
        Some(Commands::Config {
            show,
            edit,
            init,
            path,
        }) => config_cmd(&config, &config_path, show, edit, init, path)?,
        Some(Commands::Tui) => {
            #[cfg(feature = "tui")]
            {
                discogre_tui::run(config, device)?;
            }
            #[cfg(not(feature = "tui"))]
            {
                anyhow::bail!(
                    "discogre a été compilé sans support TUI. Recompilez avec --features tui"
                );
            }
        }
        Some(Commands::Watch { poll }) => {
            let config = config.resolve(cli.profile.as_deref(), cli.output.as_deref())?;
            watch::run(&config, &device, poll)?;
        }
        None => {
            println!("discogre — Dévore vos disques\n");
            print_drives();
            println!("\nCommandes : discogre info | rip | tui | doctor  (--help pour l'aide)");
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn config_cmd(
    config: &Config,
    config_path: &std::path::Path,
    show: bool,
    edit: bool,
    init: bool,
    path: bool,
) -> anyhow::Result<()> {
    if path {
        println!("{}", config_path.display());
    } else if init {
        if config_path.exists() {
            anyhow::bail!(
                "{} existe déjà — supprimez-le d'abord pour le régénérer",
                config_path.display()
            );
        }
        Config::default().save(config_path)?;
        println!("Configuration créée : {}", config_path.display());
    } else if show {
        println!("{}", toml::to_string_pretty(config)?);
    } else if edit {
        if !config_path.exists() {
            Config::default().save(config_path)?;
        }
        // $EDITOR peut contenir des arguments (ex. « code -w »).
        let editor = std::env::var("EDITOR")
            .ok()
            .filter(|e| !e.trim().is_empty())
            .unwrap_or_else(|| "nano".to_string());
        let mut parts = editor.split_whitespace();
        let program = parts.next().unwrap_or("nano");
        let status = std::process::Command::new(program)
            .args(parts)
            .arg(config_path)
            .status()
            .map_err(|e| anyhow::anyhow!("impossible de lancer « {program} » : {e}"))?;
        if !status.success() {
            anyhow::bail!("l'éditeur s'est terminé en erreur ({status})");
        }
        // Signale immédiatement une config devenue invalide.
        if let Err(e) = Config::load(config_path) {
            anyhow::bail!("la configuration enregistrée est invalide : {e}");
        }
    } else {
        println!("Utilisez --show, --edit, --init ou --path");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ctrlc_token_is_shared_between_rips() {
        let first = install_ctrlc();
        let second = install_ctrlc();
        first.cancel();
        assert!(second.is_cancelled());
    }
}
