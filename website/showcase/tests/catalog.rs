use example_showcase::catalog::Example;
use std::{collections::BTreeSet, fs, path::Path};

#[test]
fn every_learning_project_is_catalogued_or_explicitly_server_only() {
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let project_dirs: BTreeSet<_> = fs::read_dir(examples)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|dir| dir.join("Cargo.toml").is_file())
        .map(|dir| dir.file_name().unwrap().to_string_lossy().to_string())
        .collect();
    let catalog: BTreeSet<_> = Example::ALL
        .into_iter()
        .map(|app| app.slug().to_owned())
        .collect();
    // These examples run a real HTTP server. The canvas showcase cannot host
    // their SSR requests or their independent browser artifacts.
    let server_only: BTreeSet<_> = [String::from("storefront-islands")].into_iter().collect();
    assert_eq!(catalog.len(), Example::ALL.len());
    assert!(server_only.is_disjoint(&catalog));
    assert_eq!(project_dirs, catalog.union(&server_only).cloned().collect());
    for app in Example::ALL {
        assert_eq!(Example::from_slug(app.slug()), Some(app));
    }
    assert_eq!(Example::from_slug("chart-gallery"), None);
}
