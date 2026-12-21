//! Upgrade only known, unmodified generated Android capability bridges.
use anyhow::{bail, Context, Result};
use sha1::{Digest, Sha1};
use std::fs;
use std::path::Path;

const HELPER: &str = "platforms/android/java/rs/fission/runtime/FissionAndroidCapabilities.java";
const MARKER: &str = "platforms/android/.fission-capabilities.sha1";
pub(super) const ACTIVITY: &str = "platforms/android/java/rs/fission/runtime/FissionActivity.java";
const LEGACY_ACTIVITIES: &[&str] = &[
    "2d0283a2db24bbe1de0fdd941519fd4f024683d3", // Minimal GameActivity.
    "7eba2e9440af15c390cd6debafd48151423d3a26", // Video host before incoming intents.
];
const API_VERSION: &str = "public static final int FISSION_BRIDGE_API_VERSION = 2;";
// These identify public, unmodified generated templates, not a security boundary.
const LEGACY_GENERATED: &[&str] = &[
    "52c5592ac2fb0cbc1485a54b1a50d66f9882347d", // Before document pickers/printing.
    "198b2224fe75b1c0d98f80d24a8576d5dc43ebaa", // Initial picker/print template.
];

pub(super) const SPEECH_HELPER: &str =
    "platforms/android/java/rs/fission/runtime/FissionSpeech.java";
pub(super) const SPEECH_SOURCE: &str =
    include_str!("../assets/android/rs/fission/runtime/FissionSpeech.java");
pub(super) const SPEECH_INTENT: &str = r#"        <intent>
            <action android:name="android.intent.action.TTS_SERVICE" />
        </intent>"#;

struct Bridge {
    path: &'static str,
    marker: &'static str,
    api: &'static str,
    required: &'static [&'static str],
}

const CAPABILITIES: Bridge = Bridge {
    path: HELPER,
    marker: MARKER,
    api: "picker/print",
    required: &[
        API_VERSION,
        "public static void beginPickFile(",
        "boolean retainReference,",
        "String[] persistentReferenceErrors,",
        "public static String[] metadataForUri(",
        "public static String persistOpenFileReference(",
        "public static String resolveOpenFileReference(",
        "public static boolean forgetOpenFileReference(",
        "public static int openPickedFileRead(",
        "public static int openPickedFileWrite(",
        "public static String printPdf(",
        "String pdfPath",
    ],
};

const SPEECH: Bridge = Bridge {
    path: SPEECH_HELPER,
    marker: "platforms/android/.fission-speech.sha1",
    api: "speech",
    required: &[
        "public static final int FISSION_SPEECH_API_VERSION = 1;",
        "public static void speak(Context app, long id, String text, float rate, String voice, String language)",
        "public static void stop()",
        "private static native void nativeSpeechEvent(long id, int kind, int start, int end, String message)",
    ],
};

/// Refresh the Android bridges before packaging. Customised obsolete bridges are
/// preserved, with a candidate written next to them for an explicit merge.
pub fn prepare_android_capability_helper(root: &Path) -> Result<()> {
    upgrade_activity(root)?;
    prepare(
        root,
        &CAPABILITIES,
        super::render_android_capabilities_java(),
        LEGACY_GENERATED,
    )?;
    // Unmodified initial speech helper, before the main-looper callback fix.
    prepare(
        root,
        &SPEECH,
        SPEECH_SOURCE,
        &["bea11a23b56fbee6f99556bb8b75223f6cbd6d35"],
    )?;
    ensure_speech_query(root)
}

// Activity is an application extension point. Only refresh the exact stock
// GameActivity hosts that predate incoming intents. In particular, do not
// introduce GameActivity dependencies into a NativeActivity project.
fn upgrade_activity(root: &Path) -> Result<()> {
    let path = root.join(ACTIVITY);
    if path.is_symlink() {
        return Ok(());
    }
    let Some(source) = super::read_optional_string(&path)? else {
        return Ok(());
    };
    if source.contains("fissionMarkNativeBridgeReady(") {
        return Ok(());
    }
    let normalized = format!("{}\n", source.trim_end().replace("\r\n", "\n"));
    let generated = super::render_android_activity_java();
    if LEGACY_ACTIVITIES.contains(&fingerprint(&normalized).as_str()) {
        super::write_file(&path, generated)?;
    } else if source.contains("com.google.androidgamesdk.GameActivity") {
        let candidate = path.with_extension("java.fission-new");
        super::write_file_with_policy(&candidate, generated, super::WritePolicy::PreserveExisting)?;
        eprintln!(
            "Preserved customised {}. Review {} for incoming file delivery.",
            path.display(),
            candidate.display()
        );
    }
    Ok(())
}

// Android 11+ package visibility is a query, not a permission. Locate real
// elements rather than matching commented-out XML. Only splice the insertion
// point: reserialising a user's manifest would change unrelated declarations.
const ANDROID_NS: &str = "http://schemas.android.com/apk/res/android";
const TTS_SERVICE: &str = "android.intent.action.TTS_SERVICE";

fn ensure_speech_query(root: &Path) -> Result<()> {
    let path = root.join("platforms/android/AndroidManifest.xml");
    let Some(manifest) = super::read_optional_string(&path)? else {
        return Ok(());
    };
    let document = roxmltree::Document::parse(&manifest)
        .with_context(|| format!("parse Android manifest {}", path.display()))?;
    let root = document.root_element();
    anyhow::ensure!(
        root.has_tag_name("manifest"),
        "expected <manifest> in {}",
        path.display()
    );
    let mut groups = root.children().filter(|n| n.has_tag_name("queries"));
    if groups.clone().any(|queries| {
        queries
            .children()
            .filter(|n| n.has_tag_name("intent"))
            .any(|intent| {
                intent.children().any(|action| {
                    action.has_tag_name("action")
                        && action.attribute((ANDROID_NS, "name")) == Some(TTS_SERVICE)
                })
            })
    }) {
        return Ok(());
    }

    let group = groups.next();
    let parent = group.unwrap_or(root);
    let intent = match parent.lookup_prefix(ANDROID_NS) {
        Some(prefix) => SPEECH_INTENT.replace("android:name", &format!("{prefix}:name")),
        None => SPEECH_INTENT.replace(
            "<intent>",
            &format!(r#"<intent xmlns:android="{ANDROID_NS}">"#),
        ),
    };
    let (body, indent) = if group.is_some() {
        (intent, "    ")
    } else {
        (format!("    <queries>\n{intent}\n    </queries>"), "")
    };
    let range = parent.range();
    let source = &manifest[range.clone()];
    let mut updated = manifest.clone();
    if source.ends_with("/>") {
        updated.replace_range(
            range.end - 2..range.end,
            &format!(">\n{body}\n{indent}</{}>", parent.tag_name().name()),
        );
    } else {
        let closing = source.rfind("</").context("missing manifest closing tag")?;
        let before = source[..closing].trim_end().len();
        updated.replace_range(
            range.start + before..range.start + closing,
            &format!("\n{body}\n{indent}"),
        );
    }
    fs::write(&path, updated).with_context(|| format!("update speech query in {}", path.display()))
}

pub(super) fn fingerprint(source: &str) -> String {
    format!("{:x}", Sha1::digest(source.as_bytes()))
}

fn prepare(root: &Path, bridge: &Bridge, generated: &str, legacy: &[&str]) -> Result<()> {
    let path = root.join(bridge.path);
    let previous = super::read_optional_string(&path)?;
    let marker = root.join(bridge.marker);
    let recorded = super::read_optional_string(&marker)?;
    let managed = previous.as_ref().is_none_or(|source| {
        // A checkout with core.autocrlf may have converted an otherwise
        // unmodified generated bridge. Never normalise edits other than CRLF.
        let matches = |content: &str| {
            let hash = fingerprint(content);
            content == generated
                || legacy.contains(&hash.as_str())
                || recorded.as_ref().is_some_and(|saved| saved.trim() == hash)
        };
        matches(source) || (source.contains("\r\n") && matches(&source.replace("\r\n", "\n")))
    });
    if managed {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        if previous.as_deref() != Some(generated) {
            fs::write(&path, generated)
                .with_context(|| format!("update managed Android bridge {}", path.display()))?;
        }
        fs::write(marker, fingerprint(generated))?;
        return Ok(());
    }
    let previous = previous.unwrap();
    if bridge
        .required
        .iter()
        .all(|required| previous.contains(required))
    {
        // Do not record a custom file as generated: future upgrades must never
        // silently replace these user changes.
        return Ok(());
    }
    let candidate = path.with_extension("java.fission-new");
    fs::write(&candidate, generated)?;
    bail!(
        "Android's customised capability bridge is incompatible with the current Fission {} API. \
         The original {} was preserved. Merge the updated implementation from {} into it, then rebuild; \
         do not merely change its version marker. Standard unmodified bridges upgrade automatically.",
        bridge.api, path.display(), candidate.display()
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn root() -> std::path::PathBuf {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let target = std::env::var_os("CARGO_TARGET_DIR")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let root = target.join("test-tmp").join(format!(
            "android-bridge-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(root.join(Path::new(HELPER).parent().unwrap())).unwrap();
        root
    }

    #[test]
    fn old_activity_upgrades_once_but_does_not_replace_project_sources() {
        let root = root();
        let path = root.join(ACTIVITY);
        let candidate = path.with_extension("java.fission-new");
        let old = "package rs.fission.runtime;\n\npublic final class FissionActivity extends com.google.androidgamesdk.GameActivity {\n}\n";
        let current = super::super::render_android_activity_java();
        assert!(current.contains("public static void fissionMarkNativeBridgeReady()"));
        prepare_android_capability_helper(&root).unwrap();
        assert!(!path.exists());
        for source in [
            old.to_owned(),
            old.replace('\n', "\r\n"),
            old.trim_end().to_owned(),
        ] {
            fs::write(&path, source).unwrap();
            for _ in 0..2 {
                prepare_android_capability_helper(&root).unwrap();
                assert_eq!(fs::read_to_string(&path).unwrap(), current);
                assert!(!candidate.exists());
            }
        }
        let native = old.replace(
            "com.google.androidgamesdk.GameActivity",
            "android.app.NativeActivity",
        );
        fs::write(&path, &native).unwrap();
        prepare_android_capability_helper(&root).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), native);
        assert!(!candidate.exists());

        let custom = format!("{old}// Locally maintained activity\n");
        fs::write(&path, &custom).unwrap();
        prepare_android_capability_helper(&root).unwrap();
        assert_eq!(fs::read_to_string(&candidate).unwrap(), current);
        fs::write(&candidate, "local merge in progress").unwrap();
        prepare_android_capability_helper(&root).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), custom);
        assert_eq!(
            fs::read_to_string(&candidate).unwrap(),
            "local merge in progress"
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn speech_bridge_install_is_idempotent_and_preserves_custom_queries_and_code() {
        let root = root();
        let manifest = root.join("platforms/android/AndroidManifest.xml");
        fs::write(&manifest, r#"<manifest xmlns:android="http://schemas.android.com/apk/res/android"><queries><package android:name="app.other"/></queries><application/></manifest>"#).unwrap();
        prepare_android_capability_helper(&root).unwrap();
        let path = root.join(SPEECH_HELPER);
        assert_eq!(fs::read_to_string(&path).unwrap(), SPEECH_SOURCE);
        let updated = fs::read_to_string(&manifest).unwrap();
        assert_eq!(updated.matches("<queries>").count(), 1);
        let queries = updated
            .split_once("<queries>")
            .unwrap()
            .1
            .split_once("</queries>")
            .unwrap()
            .0;
        assert!(queries.contains("app.other"));
        assert!(queries.contains(SPEECH_INTENT));
        let custom = format!("{SPEECH_SOURCE}\n// App-specific change\n");
        fs::write(&path, &custom).unwrap();
        prepare_android_capability_helper(&root).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), custom);
        assert_eq!(fs::read_to_string(&manifest).unwrap(), updated);
        let old = custom.replace(
            "public static final int FISSION_SPEECH_API_VERSION = 1;",
            "",
        );
        fs::write(&path, &old).unwrap();
        let error = prepare_android_capability_helper(&root).unwrap_err();
        assert!(error.to_string().contains("speech API"));
        assert_eq!(fs::read_to_string(&path).unwrap(), old);
        assert_eq!(
            fs::read_to_string(path.with_extension("java.fission-new")).unwrap(),
            SPEECH_SOURCE
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn only_a_real_tts_query_counts_and_an_empty_group_is_reused() {
        let root = root();
        let path = root.join("platforms/android/AndroidManifest.xml");
        for queries in [
            r#"<queries />"#,
            r#"<queries><!-- android.intent.action.TTS_SERVICE --></queries>"#,
        ] {
            let input = format!(
                r#"<manifest xmlns:a="{ANDROID_NS}"><!-- <queries></queries> -->{queries}<application/></manifest>"#
            );
            fs::write(&path, input).unwrap();
            ensure_speech_query(&root).unwrap();
            let text = fs::read_to_string(&path).unwrap();
            let doc = roxmltree::Document::parse(&text).unwrap();
            assert!(text.contains("<!-- <queries></queries> -->"));
            assert_eq!(
                doc.descendants()
                    .filter(|n| n.has_tag_name("queries"))
                    .count(),
                1
            );
            assert_eq!(
                doc.descendants()
                    .filter(|action| action.has_tag_name("action")
                        && action.attribute((ANDROID_NS, "name")) == Some(TTS_SERVICE))
                    .count(),
                1
            );
            ensure_speech_query(&root).unwrap();
            assert_eq!(fs::read_to_string(&path).unwrap(), text);
        }
        let malformed = "<manifest><queries></manifest>";
        fs::write(&path, malformed).unwrap();
        assert!(ensure_speech_query(&root).is_err());
        assert_eq!(fs::read_to_string(path).unwrap(), malformed);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn adding_speech_to_an_older_manifest_does_not_duplicate_a_query() {
        let root = root();
        let manifest = root.join("platforms/android/AndroidManifest.xml");
        fs::write(
            &manifest,
            r#"<manifest xmlns:android="http://schemas.android.com/apk/res/android">
    <application/>
</manifest>"#,
        )
        .unwrap();
        prepare_android_capability_helper(&root).unwrap();
        prepare_android_capability_helper(&root).unwrap();
        let updated = fs::read_to_string(&manifest).unwrap();
        assert_eq!(
            updated.matches("android.intent.action.TTS_SERVICE").count(),
            1
        );
        assert!(updated.contains(&format!("<queries>\n{SPEECH_INTENT}\n    </queries>")));
        assert!(updated.contains("<application/>"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn generated_legacy_and_recorded_bridges_upgrade_but_custom_changes_do_not() {
        let root = root();
        let old = "old generated Java\n";
        fs::write(root.join(HELPER), old.replace('\n', "\r\n")).unwrap();
        prepare(
            &root,
            &CAPABILITIES,
            "new generated Java",
            &[&fingerprint(old)],
        )
        .unwrap();
        assert_eq!(
            fs::read_to_string(root.join(HELPER)).unwrap(),
            "new generated Java"
        );
        prepare(&root, &CAPABILITIES, "next generated Java", &[]).unwrap();
        fs::write(root.join(HELPER), "customised Java").unwrap();
        assert!(prepare(&root, &CAPABILITIES, "latest generated Java", &[]).is_err());
        assert_eq!(
            fs::read_to_string(root.join(HELPER)).unwrap(),
            "customised Java"
        );
        assert_eq!(
            fs::read_to_string(root.join(HELPER).with_extension("java.fission-new")).unwrap(),
            "latest generated Java"
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn compatible_custom_bridges_remain_custom_and_missing_methods_fail_early() {
        let root = root();
        let generated = super::super::render_android_capabilities_java();
        let custom = format!("{generated}\n// App-specific change\n");
        fs::write(root.join(HELPER), &custom).unwrap();
        prepare(&root, &CAPABILITIES, generated, &[]).unwrap();
        assert_eq!(fs::read_to_string(root.join(HELPER)).unwrap(), custom);
        assert!(!root.join(MARKER).exists());
        fs::write(
            root.join(HELPER),
            custom.replace(
                "public static void beginPickFile(",
                "private static void renamedPickFile(",
            ),
        )
        .unwrap();
        assert!(prepare(&root, &CAPABILITIES, generated, &[]).is_err());
        fs::remove_dir_all(root).unwrap();
    }
}
