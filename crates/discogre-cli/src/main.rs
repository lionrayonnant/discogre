use clap::{Parser, Subcommand};
use discogre_config::Config;
use discogre_detect::OpticalDrive;
use std::path::PathBuf;
use tracing_subscriber::EnvFilter;

#[derive(Parser)]
#[command(name = "discogre", version, about = "Dévore vos disques — rip DVD, Blu-ray et CD audio")]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,

    /// Chemin du lecteur optique (défaut : `device.path` de la configuration)
    #[arg(short, long)]
    device: Option<PathBuf>,

    /// Profil d'encodage
    #[arg(short, long)]
    profile: Option<String>,

    /// Dossier de sortie
    #[arg(short, long)]
    output: Option<String>,

    /// Mode verbeux
    #[arg(short, long, action = clap::ArgAction::Count)]
    verbose: u8,
}

#[derive(Subcommand)]
enum Commands {
    /// Ripper le disque inséré
    Rip {
        /// Titre ou piste spécifique à extraire
        #[arg(short, long)]
        title: Option<u32>,
    },
    /// Afficher les informations du disque
    Info,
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
    },
    /// Lancer l'interface TUI interactive
    Tui,
    /// Scanner les lecteurs optiques disponibles
    Drives,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();

    let filter = match cli.verbose {
        0 => "discogre=info",
        1 => "discogre=debug",
        _ => "discogre=trace",
    };
    // RUST_LOG reste prioritaire s'il est défini.
    let env_filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(filter));
    tracing_subscriber::fmt().with_env_filter(env_filter).init();

    let config_path = Config::config_path();
    let config = match Config::load(&config_path) {
        Ok(c) => c,
        Err(e) => {
            // Ne pas masquer une config invalide : on prévient et on continue avec les défauts.
            tracing::warn!("{} : {e} — configuration par défaut utilisée", config_path.display());
            Config::default()
        }
    };
    let device = cli.device.clone().unwrap_or_else(|| config.device.path.clone());

    match cli.command {
        Some(Commands::Drives) => {
            let drives = OpticalDrive::scan();
            if drives.is_empty() {
                println!("Aucun lecteur optique détecté.");
            } else {
                for drive in &drives {
                    println!(
                        "  {} — {} {}",
                        drive.path.display(),
                        drive.vendor,
                        drive.model
                    );
                }
            }
        }
        Some(Commands::Info) => {
            println!("Analyse du disque dans {} ...", device.display());
            anyhow::bail!("commande `info` non implémentée (Phase 1)")
        }
        Some(Commands::Rip { title }) => {
            println!("Rip depuis {} ...", device.display());
            if let Some(t) = title {
                println!("  Titre/piste : {t}");
            }
            anyhow::bail!("commande `rip` non implémentée (Phase 1)")
        }
        Some(Commands::Config { show, edit, init }) => {
            if init {
                if config_path.exists() {
                    anyhow::bail!(
                        "{} existe déjà — supprimez-le d'abord pour le régénérer",
                        config_path.display()
                    );
                }
                Config::default().save(&config_path)?;
                println!("Configuration créée : {}", config_path.display());
            } else if show {
                let content = toml::to_string_pretty(&config)?;
                println!("{content}");
            } else if edit {
                if !config_path.exists() {
                    Config::default().save(&config_path)?;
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
                    .arg(&config_path)
                    .status()
                    .map_err(|e| anyhow::anyhow!("impossible de lancer « {program} » : {e}"))?;
                if !status.success() {
                    anyhow::bail!("l'éditeur s'est terminé en erreur ({status})");
                }
            } else {
                println!("Utilisez --show, --edit ou --init");
            }
        }
        Some(Commands::Tui) => {
            #[cfg(feature = "tui")]
            {
                anyhow::bail!("interface TUI non implémentée (Phase 1)")
            }
            #[cfg(not(feature = "tui"))]
            {
                anyhow::bail!("discogre a été compilé sans support TUI. Recompilez avec --features tui");
            }
        }
        None => {
            println!("discogre — Dévore vos disques");
            println!();
            let drives = OpticalDrive::scan();
            if drives.is_empty() {
                println!("Aucun lecteur optique détecté.");
                println!("Utilisez --help pour voir les options.");
            } else {
                println!("Lecteurs détectés :");
                for drive in &drives {
                    println!(
                        "  {} — {} {}",
                        drive.path.display(),
                        drive.vendor,
                        drive.model
                    );
                }
                println!();
                println!("Insérez un disque ou lancez : discogre rip");
            }
        }
    }

    Ok(())
}
