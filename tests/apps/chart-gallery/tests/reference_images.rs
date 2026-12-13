//! The website ships static captures. A working chart doesn't help a reader
//! if the checked-in capture still shows the old empty surface.
#[path = "support/plots.rs"]
mod plots;

use std::collections::{hash_map::DefaultHasher, HashMap};
use std::hash::{Hash, Hasher};
use std::path::PathBuf;

#[test]
fn the_published_captures_contain_visible_chart_data() -> anyhow::Result<()> {
    let directory =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../website/site/assets/img/charts");
    let mut blank = Vec::new();
    let mut seen = HashMap::new();
    for (slug, _) in plots::reference_pages() {
        let path = directory.join(format!("{slug}.png"));
        anyhow::ensure!(
            path.is_file(),
            "{slug}: missing chart capture: {}",
            path.display()
        );
        let image = image::open(path)?.into_rgba8();
        // A stale selection can leave real, non-blank marks from another
        // entry. Compare pixels rather than compressed PNG metadata. Keep
        // only a digest per plot and check a potential match byte for byte.
        let mut digest = DefaultHasher::new();
        image.as_raw().hash(&mut digest);
        if let Some(other) = seen.insert(digest.finish(), slug.clone()) {
            let previous = image::open(directory.join(format!("{other}.png")))?.into_rgba8();
            anyhow::ensure!(image != previous, "{slug} repeats the capture for {other}");
        }
        let padding = image.width() * 24 / 800;
        let (w, h) = image.dimensions();
        anyhow::ensure!(
            w > padding * 2 && h > padding * 2,
            "{slug}: invalid screenshot size"
        );
        let chart =
            image::imageops::crop_imm(&image, padding, padding, w - 2 * padding, h - 2 * padding)
                .to_image();
        if !plots::visible_marks(chart.width(), chart.height(), &chart) {
            blank.push(slug);
        }
    }
    assert!(
        blank.is_empty(),
        "captures with no visible series: {blank:?}"
    );
    Ok(())
}
