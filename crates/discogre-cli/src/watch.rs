//! `discogre watch` : surveille le lecteur et rippe automatiquement chaque
//! disque inséré (équivalent de `general.auto_rip = true` en ligne de commande).

use crate::rip::{self, RipArgs};
use discogre_config::Config;
use discogre_core::CancelToken;
use discogre_detect::DriveStatus;
use std::path::Path;
use std::time::{Duration, Instant};

/// Boucle de surveillance : détecte un disque, lance le rip, attend le suivant.
/// Ctrl-C annule le rip en cours, le cas échéant, et arrête la surveillance.
pub fn run(config: &Config, device: &Path, poll_secs: u64) -> anyhow::Result<()> {
    println!(
        "Surveillance de {} (Ctrl-C pour arrêter, poll {}s)…",
        device.display(),
        poll_secs
    );
    let interval = Duration::from_secs(poll_secs.max(1));
    let cancel = crate::install_ctrlc();
    let mut last_had_disc = false;
    while !cancel.is_cancelled() {
        let status = discogre_detect::drive_status(device).unwrap_or(DriveStatus::NoInfo);
        let has_disc = matches!(status, DriveStatus::Ready | DriveStatus::NotReady);
        if has_disc && !last_had_disc {
            println!("\nDisque détecté — lancement du rip…");
            let result = rip::run(
                config,
                RipArgs {
                    device,
                    title: None,
                    tracks: None,
                    no_eject: false,
                    verbose: false,
                },
            );
            match result {
                Ok(()) => {
                    println!("Rip terminé. En attente du disque suivant…\n");
                    discogre_core::notify::notify_rip_finished(
                        &config.notifications,
                        "Disque ripé automatiquement",
                        device,
                        true,
                    );
                }
                // Annulé par l'utilisateur : ni échec à notifier, ni disque suivant.
                Err(e) if cancel.is_cancelled() => return Err(e),
                Err(e) => {
                    eprintln!("échec du rip automatique : {e:#}");
                    discogre_core::notify::notify_rip_finished(
                        &config.notifications,
                        "Échec du rip automatique",
                        device,
                        false,
                    );
                }
            }
        }
        last_had_disc = has_disc;
        wait(interval, &cancel);
    }
    println!("Surveillance arrêtée.");
    Ok(())
}

/// Attend `duration` sans occuper le CPU, ou jusqu'à l'annulation.
fn wait(duration: Duration, cancel: &CancelToken) {
    const STEP: Duration = Duration::from_millis(200);
    let deadline = Instant::now() + duration;
    while !cancel.is_cancelled() {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        std::thread::sleep(left.min(STEP));
    }
}
