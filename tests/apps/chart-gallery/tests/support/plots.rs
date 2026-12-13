use std::path::{Path, PathBuf};

pub fn reference_pages() -> Vec<(String, bool)> {
    let root =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../website/content/reference/charts");
    let mut pages = Vec::new();
    collect(&root, &mut pages);
    pages.sort();
    assert!(!pages.is_empty(), "expected chart reference pages");
    assert!(
        pages.windows(2).all(|pair| pair[0].0 != pair[1].0),
        "ambiguous chart slugs"
    );
    pages
}

fn collect(dir: &Path, pages: &mut Vec<(String, bool)>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            collect(&path, pages);
            continue;
        }
        if !matches!(
            path.extension().and_then(|v| v.to_str()),
            Some("md" | "mdx")
        ) {
            continue;
        }
        let slug = path.file_stem().unwrap().to_str().unwrap();
        if slug == "overview" {
            continue;
        }
        let scene = dir.ends_with("3d-and-gl") || slug.starts_with("monitoring-3d-");
        pages.push((slug.to_string(), scene));
    }
}

// Measure the plot, not the title, legend, axis labels or sidebar. Require
// colour AND contrast with the surrounding scene: a solid surface, however
// saturated, is not a chart. The control cases below pin this distinction.
pub fn visible_marks(width: u32, height: u32, bytes: &[u8]) -> bool {
    if width < 100 || height < 100 {
        return false;
    }
    let stride = width as usize * 4;
    assert_eq!(bytes.len(), stride * height as usize);
    let mut count = 0usize;
    let mut first = usize::MAX;
    let mut last = 0;
    for (y, row) in bytes.chunks_exact(stride).enumerate() {
        if y < height as usize / 5 || y >= height as usize * 9 / 10 {
            continue;
        }
        let edge = &row[stride / 16 / 4 * 4..];
        for (x, rgba) in row
            .chunks_exact(4)
            .enumerate()
            .take(width as usize * 4 / 5)
            // The root of a horizontal tree sits just inside the left
            // plot edge (~9% of the capture). Do not cut it away and
            // leave only one column of nodes to measure.
            .skip(width as usize / 12)
        {
            let [r, g, b, a] = [rgba[0], rgba[1], rgba[2], rgba[3]];
            if a < 128 || r.max(g).max(b) - r.min(g).min(b) < 44 {
                continue;
            }
            if (0..3).all(|i| rgba[i].abs_diff(edge[i]) < 30) {
                continue;
            }
            count += 1;
            first = first.min(x);
            last = last.max(x);
            if count > 40 && last - first > width as usize / 20 {
                return true;
            }
        }
    }
    false
}
