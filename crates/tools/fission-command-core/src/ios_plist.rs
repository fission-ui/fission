//! Scene setup is part of every iOS host, not an optional capability. Existing
//! projects may already own the scene delegate and privacy strings, so sync
//! only supplies missing top-level entries and leaves their XML intact.
use std::fs;
use std::path::Path;

use anyhow::{Context, Result};
use roxmltree::{Document, ParsingOptions};

use super::{write_file_with_policy, FissionProject, PlatformCapability, WritePolicy};

type Entry = (&'static str, &'static str);

// Winit owns the window. No Swift delegate, storyboard or second window is needed.
const APPLICATION_SCENE: &str = r#"<dict>
    <key>UIApplicationSupportsMultipleScenes</key>
    <false/>
    <key>UISceneConfigurations</key>
    <dict>
      <key>UIWindowSceneSessionRoleApplication</key>
      <array>
        <dict>
          <key>UISceneConfigurationName</key>
          <string>Default</string>
        </dict>
      </array>
    </dict>
  </dict>"#;

const PDF_DOCUMENTS: &str = r#"<array>
    <dict>
      <key>CFBundleTypeName</key>
      <string>PDF Document</string>
      <key>CFBundleTypeRole</key>
      <string>Viewer</string>
      <key>LSHandlerRank</key>
      <string>Alternate</string>
      <key>LSItemContentTypes</key>
      <array>
        <string>com.adobe.pdf</string>
      </array>
    </dict>
  </array>"#;

fn info_entries(project: &FissionProject) -> Vec<Entry> {
    use PlatformCapability::*;

    let has = |capability| project.capabilities.contains(&capability);
    let mut entries = vec![("UIApplicationSceneManifest", APPLICATION_SCENE)];
    if has(IncomingFiles) {
        entries.push(("CFBundleDocumentTypes", PDF_DOCUMENTS));
    }
    if has(Nfc) {
        entries.push((
            "NFCReaderUsageDescription",
            "<string>This app uses NFC to scan nearby tags when you request it.</string>",
        ));
    }
    if has(Biometric) {
        entries.push((
            "NSFaceIDUsageDescription",
            "<string>This app uses biometrics to authenticate you when you request it.</string>",
        ));
    }
    if has(Bluetooth) {
        entries.push((
            "NSBluetoothAlwaysUsageDescription",
            "<string>This app uses Bluetooth when you request nearby-device features.</string>",
        ));
    }
    if has(BarcodeScanner) {
        entries.push((
            "NSCameraUsageDescription",
            "<string>This app uses the camera to scan barcodes when you request it.</string>",
        ));
    } else if has(Camera) {
        entries.push((
            "NSCameraUsageDescription",
            "<string>This app uses the camera when you request camera features.</string>",
        ));
    }
    if has(Geolocation) {
        entries.push(("NSLocationWhenInUseUsageDescription", "<string>This app uses your location when you request location-aware features.</string>"));
    } else if has(Wifi) {
        entries.push(("NSLocationWhenInUseUsageDescription", "<string>This app uses location permission where the platform requires it for Wi-Fi information.</string>"));
    }
    if has(Microphone) {
        entries.push((
            "NSMicrophoneUsageDescription",
            "<string>This app uses the microphone when you request audio capture.</string>",
        ));
    }
    entries
}

fn entitlements(project: &FissionProject) -> Vec<Entry> {
    let mut entries = Vec::new();
    if project.capabilities.contains(&PlatformCapability::Nfc) {
        entries.push((
            "com.apple.developer.nfc.readersession.formats",
            "<array>\n    <string>NDEF</string>\n  </array>",
        ));
    }
    if project.capabilities.contains(&PlatformCapability::Wifi) {
        entries.push(("com.apple.developer.networking.wifi-info", "<true/>"));
        entries.push((
            "com.apple.developer.networking.HotspotConfiguration",
            "<true/>",
        ));
    }
    entries
}

fn render(entries: impl IntoIterator<Item = Entry>) -> String {
    entries
        .into_iter()
        .map(|(key, value)| format!("  <key>{key}</key>\n  {value}\n"))
        .collect()
}

pub(super) fn info_defaults(project: &FissionProject) -> String {
    render(info_entries(project))
}

pub(super) fn render_entitlements(project: &FissionProject) -> String {
    let entries = render(entitlements(project));
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
{entries}</dict>
</plist>
"#
    )
}

pub(super) fn sync(root: &Path, project: &FissionProject) -> Result<()> {
    let ios = root.join("platforms/ios");
    let info = ios.join("Info.plist");
    if info.exists() {
        insert_missing(&info, info_entries(project))?;
    }

    let entries = entitlements(project);
    if !entries.is_empty() {
        let path = ios.join("Entitlements.plist");
        if path.exists() {
            insert_missing(&path, entries)?;
        } else {
            write_file_with_policy(
                &path,
                &render_entitlements(project),
                WritePolicy::PreserveExisting,
            )?;
        }
    }
    Ok(())
}

fn insert_missing(path: &Path, entries: Vec<Entry>) -> Result<()> {
    let mut xml =
        fs::read_to_string(path).with_context(|| format!("failed to read {}", path.display()))?;
    let doc = Document::parse_with_options(
        &xml,
        ParsingOptions {
            // Apple's standard property-list DOCTYPE; leave external resolution disabled.
            allow_dtd: true,
            ..Default::default()
        },
    )
    .with_context(|| format!("failed to parse {}", path.display()))?;
    let plist = doc.root_element();
    let dict = plist
        .first_element_child()
        .filter(|child| plist.has_tag_name("plist") && child.has_tag_name("dict"))
        .with_context(|| format!("{} requires a root plist dictionary", path.display()))?;

    // A nested document type, scene or entitlement can contain both a </dict>
    // and keys identical to the ones we need. Neither identifies a root entry.
    let additions = render(entries.into_iter().filter(|(key, _)| {
        !dict
            .children()
            .any(|child| child.has_tag_name("key") && child.text() == Some(*key))
    }));
    if additions.is_empty() {
        return Ok(());
    }

    let range = dict.range();
    let content = &xml[range.clone()];
    if content.ends_with("/>") {
        xml.replace_range(range.end - 2..range.end, &format!(">\n{additions}</dict>"));
    } else {
        let close = content
            .rfind("</dict")
            .context("missing root dictionary end tag")?;
        xml.insert_str(range.start + close, &additions);
    }
    fs::write(path, xml).with_context(|| format!("failed to write {}", path.display()))
}
