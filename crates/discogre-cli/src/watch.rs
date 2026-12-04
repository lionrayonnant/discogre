//! `discogre watch` : surveille le lecteur et rippe automatiquement chaque
//! disque inséré (équivalent de `general.auto_rip = true` en ligne de commande).

use crate::rip::{self, RipArgs};
use discogre_config::Config;
use discogre_core::{CancelToken, CoreError};
use discogre_detect::DriveStatus;
use std::path::Path;
use std::time::Duration;

/// Boucle de surveillance : détecte un disque, lance le rip, attend le suivant.
pub fn run(config: &Config, device: &Path, poll_secs: u64) -> anyhow::Result<()> {
    watch(config, device, poll_secs, &crate::ctrlc_token())
}

/// Le jeton n'est jamais réinitialisé : un Ctrl-C annule le rip en cours
/// (le même jeton est utilisé par `rip::run`) puis arrête la surveillance.
fn watch(
    config: &Config,
    device: &Path,
    poll_secs: u64,
    cancel: &CancelToken,
) -> anyhow::Result<()> {
    println!(
        "Surveillance de {} (Ctrl-C pour arrêter, poll {}s)…",
        device.display(),
        poll_secs
    );
    let interval = Duration::from_secs(poll_secs.max(1));
    let mut last_had_disc = false;
    while !cancel.is_cancelled() {
        let status = discogre_detect::drive_status(device).unwrap_or(DriveStatus::NoInfo);
        let has_disc = disc_present(status);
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
            if cancel.is_cancelled() {
                break;
            }
            match result {
                // Succès : `rip::run` a déjà notifié, avec le vrai chemin de sortie.
                Ok(()) => println!("Rip terminé. En attente du disque suivant…\n"),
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
        // Attend sans occuper le CPU, en surveillant le jeton chaque seconde.
        let mut remaining = interval;
        while remaining.as_secs() > 0 && !cancel.is_cancelled() {
            std::thread::sleep(Duration::from_secs(1));
            remaining -= Duration::from_secs(1);
        }
    }
    Err(CoreError::Cancelled.into())
}

/// Seul `Ready` déclenche un rip : sous Windows, un lecteur vide ou un tiroir
/// ouvert répond `NotReady` ; sous Linux, `NotReady` est transitoire (montée
/// en vitesse). `detect_drive` gère déjà les nouvelles tentatives.
fn disc_present(status: DriveStatus) -> bool {
    status == DriveStatus::Ready
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_ready_triggers_rip() {
        assert!(disc_present(DriveStatus::Ready));
        for s in [
            DriveStatus::NotReady,
            DriveStatus::NoDisc,
            DriveStatus::TrayOpen,
            DriveStatus::NoInfo,
        ] {
            assert!(!disc_present(s), "{s:?}");
        }
    }

    #[test]
    fn cancelled_token_stops_watch() {
        let cancel = discogre_core::CancelToken::new();
        cancel.cancel();
        let e = watch(
            &Config::default(),
            Path::new("/nonexistent/discogre-watch"),
            1,
            &cancel,
        )
        .unwrap_err();
        assert_eq!(crate::exit_code(&e), crate::exit::CANCELLED);
    }
}
