//! `discogre rip`.

use crate::info::{channels, video_summary};
use crate::progress::CliSink;
use discogre_config::Config;
use discogre_core::cd::{CdJob, parse_tracks, rip_cd};
use discogre_core::dvd::{DvdJob, rip_dvd};
use discogre_core::{Analysis, run_job};
use discogre_dvd::format_duration;
use std::path::Path;
use std::time::Instant;

pub struct RipArgs<'a> {
    pub device: &'a Path,
    pub title: Option<u32>,
    pub tracks: Option<&'a str>,
    pub no_eject: bool,
    pub verbose: bool,
}

pub fn run(config: &Config, args: RipArgs) -> anyhow::Result<()> {
    let started = Instant::now();
    println!("Analyse de {} …", args.device.display());
    let analysis = discogre_core::analyze(args.device, config)?;
    match analysis {
        Analysis::Dvd(a) => {
            if args.tracks.is_some() {
                eprintln!("⚠ --tracks ignoré pour un DVD (utilisez --title)");
            }
            let title = a.pick(args.title)?;
            if a.selection.obfuscated && args.title.is_none() {
                eprintln!(
                    "⚠ playlists obfusquées probables : titre {} retenu, vérifiez le résultat \
                     (`discogre info` liste les titres)",
                    title.index
                );
            }
            println!(
                "DVD « {} » — titre {} ({}, {} chapitres, {})",
                a.display_name().unwrap_or_else(|| "sans nom".into()),
                title.index,
                format_duration(title.duration_secs),
                title.chapters,
                video_summary(title)
            );
            for s in &title.audio_streams {
                println!(
                    "  audio : {} {} {}",
                    s.language.as_deref().unwrap_or("??"),
                    s.codec,
                    channels(s.channels)
                );
            }
            println!(
                "Profil « {} » : {:?} crf {} ({:?}) → {}",
                config.general.default_profile,
                config.dvd.codec,
                config.dvd.crf,
                config.dvd.speed,
                config.general.output_dir.display()
            );
            let eject = config.general.auto_eject && !args.no_eject;
            let job = DvdJob::new(&a, title, config.clone(), eject);
            let cancel = crate::ctrlc_token();
            let sink = CliSink::new(args.verbose);
            let result = run_job(&config.general.temp_dir, &sink, &cancel, |ctx, work| {
                rip_dvd(&job, ctx, work)
            });
            sink.finish();
            let out = result?;
            let size = std::fs::metadata(&out).map(|m| m.len()).unwrap_or(0);
            let ratio = if title.size_bytes > 0 {
                format!(
                    " ({:.0} % du titre d'origine)",
                    size as f64 * 100.0 / title.size_bytes as f64
                )
            } else {
                String::new()
            };
            println!(
                "\n✓ Terminé en {} : {}\n  {:.2} Go{ratio}",
                format_duration(started.elapsed().as_secs_f64()),
                out.display(),
                size as f64 / 1e9
            );
            discogre_core::notify::notify_rip_finished(
                &config.notifications,
                &format!("DVD ripé : {}", out.display()),
                &out,
                true,
            );
        }
        Analysis::Cd(a) => {
            if args.title.is_some() {
                eprintln!("⚠ --title ignoré pour un CD (utilisez --tracks)");
            }
            for w in &a.warnings {
                eprintln!("⚠ {w}");
            }
            let available: Vec<u32> = a.toc.audio_tracks().map(|t| t.number).collect();
            let tracks = args
                .tracks
                .map(|t| parse_tracks(t, &available))
                .transpose()?;
            let eject = config.general.auto_eject && !args.no_eject;
            let job = CdJob::new(&a, None, tracks, config.clone(), eject);
            println!(
                "CD « {} — {} » : {} piste(s) → {:?} vers {}",
                job.album.artist,
                job.album.title,
                job.tracks.len(),
                config.cd.format,
                config.general.output_dir.display()
            );
            let cancel = crate::ctrlc_token();
            let sink = CliSink::new(args.verbose);
            let result = run_job(&config.general.temp_dir, &sink, &cancel, |ctx, work| {
                rip_cd(&job, ctx, work)
            });
            sink.finish();
            let dir = result?;
            println!(
                "\n✓ Terminé en {} : {}\n  journal : {}",
                format_duration(started.elapsed().as_secs_f64()),
                dir.display(),
                dir.join("rip.log").display()
            );
            discogre_core::notify::notify_rip_finished(
                &config.notifications,
                &format!("CD ripé : {}", dir.display()),
                &dir,
                true,
            );
        }
    }
    Ok(())
}
