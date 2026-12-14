//! Diagnostic : `cargo run -p discogre-dvd --example dvd_dump -- /dev/sr0 [titre]` (`D:` sous Windows)
use discogre_dvd::{DvdDisc, format_duration};

fn main() {
    let path = std::env::args()
        .nth(1)
        .unwrap_or_else(|| if cfg!(windows) { "D:" } else { "/dev/sr0" }.into());
    let disc = DvdDisc::open(path.as_ref()).expect("ouverture");
    println!("label {:?} geometry {:?}", disc.volume_label, disc.geometry);
    for t in &disc.titles {
        let sorted = t.cells.windows(2).all(|w| w[1].0 >= w[0].1);
        println!(
            "{:>3} vts{:>2}/{:<2} {:>8} ch{:>3} cells{:>4} back{:>3} uniqcells{:>4} size{:>6}Mo audio{} subs{} {:?} first={:?} last={:?} {}",
            t.index,
            t.vts,
            t.vts_ttn,
            format_duration(t.duration_secs),
            t.chapters,
            t.cells.len(),
            t.backward_jumps(),
            {
                let mut c = t.cells.clone();
                c.sort();
                c.dedup();
                c.len()
            },
            t.size_bytes / 1_000_000,
            t.audio_streams.len(),
            t.subtitle_streams.len(),
            t.video.aspect,
            t.cells.first(),
            t.cells.last(),
            if sorted { "MONO" } else { "" }
        );
    }
    if let Some(t) = std::env::args()
        .nth(2)
        .and_then(|n| disc.title(n.parse().ok()?))
    {
        let secs: f64 = t.extents.iter().map(|e| e.duration_secs).sum();
        println!(
            "titre {} : {} cellules, {secs:.0} s",
            t.index,
            t.extents.len()
        );
        for e in &t.extents {
            println!(
                "  {:>8} – {:>8}  {:>6.1} s",
                e.first, e.last, e.duration_secs
            );
        }
    }
    for w in &disc.warnings {
        println!("W {w}");
    }
}
