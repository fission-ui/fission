use super::*;

#[test]
fn generated_starter_teaches_compose_as_the_default_authoring_api() {
    assert!(APP_RS.contains("fission_component!"));
    assert!(APP_RS.contains("on_press: |_, state, _cx|"));
    assert!(APP_RS.contains("key: \"increment\""));
    assert!(APP_RS.contains("semantics_identifier(\"counter.increment\")"));
    assert!(!APP_RS.contains("impl From<CounterApp> for Widget"));
    assert!(!APP_RS.contains("#[fission_reducer(Increment)]"));
}

#[test]
fn generated_android_handoff_keeps_the_entry_symbol_out_of_the_app_crate() {
    assert!(APP_LIB.contains("pub use fission::shell::AndroidApp;"));
    assert!(APP_LIB.contains("pub fn run_with_android_app(app_handle: AndroidApp)"));
    assert!(!APP_LIB.contains("unsafe"));
    assert!(!APP_LIB.contains("#[no_mangle]"));
    assert!(!APP_LIB.contains("#[unsafe(no_mangle)]"));
}

fn unique_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "fission-command-core-{name}-{}",
        std::process::id()
    ));
    fs::remove_dir_all(&dir).ok();
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn web_bootstrap_imports_the_cargo_library_not_the_display_name() {
    let dir = unique_dir("web-bootstrap-library-name");
    fs::write(
        dir.join("Cargo.toml"),
        "[package]\nname = \"qualification-package\"\nversion = \"0.1.0\"\n\n[lib]\nname = \"qualification_runtime\"\n",
    )
    .unwrap();
    let project = FissionProject {
        app: AppConfig {
            name: "Friendly Display Name".to_string(),
            app_id: "com.example.qualification".to_string(),
            splash: None,
        },
        targets: BTreeSet::from([Target::Web]),
        capabilities: BTreeSet::new(),
        native: NativeConfig::default(),
    };

    let bootstrap = render_web_bootstrap(&dir, &project);

    assert!(bootstrap.contains("./pkg/qualification_runtime.js"));
    assert!(!bootstrap.contains("Friendly Display Name"));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn target_sync_preserves_features_not_owned_by_the_cli() {
    let dir = unique_dir("target-sync-preserves-features");
    fs::write(
        dir.join("Cargo.toml"),
        "[package]\nname = \"qualification\"\nversion = \"0.1.0\"\n\n[dependencies]\nfission = { version = \"0.16.0\", default-features = false, features = [\"desktop\", \"scene2d\", \"game\", \"physics-rapier2d\"] }\n",
    )
    .unwrap();
    let project = FissionProject {
        app: AppConfig {
            name: "Qualification".to_string(),
            app_id: "com.example.qualification".to_string(),
            splash: None,
        },
        targets: BTreeSet::from([Target::Linux, Target::Web]),
        capabilities: BTreeSet::new(),
        native: NativeConfig::default(),
    };

    sync_cargo_fission_dependency(&dir, &project, None).unwrap();

    let manifest = fs::read_to_string(dir.join("Cargo.toml")).unwrap();
    for feature in ["desktop", "web", "scene2d", "game", "physics-rapier2d"] {
        assert!(
            manifest.contains(&format!("\"{feature}\"")),
            "missing preserved feature {feature}: {manifest}"
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn project_assets_stage_nested_resources_and_replace_stale_output() {
    let dir = unique_dir("stage-project-assets");
    let project = dir.join("project");
    let destination = dir.join("destination");
    fs::create_dir_all(project.join("assets/intelligence")).unwrap();
    fs::create_dir_all(destination.join("assets/stale")).unwrap();
    fs::write(
        project.join("assets/intelligence/base.pdb.zst"),
        b"signed base",
    )
    .unwrap();
    fs::write(destination.join("assets/stale/old"), b"stale").unwrap();

    let staged = stage_project_assets(&project, &destination)
        .unwrap()
        .expect("assets directory should be staged");

    assert_eq!(staged, destination.join("assets"));
    assert_eq!(
        fs::read(staged.join("intelligence/base.pdb.zst")).unwrap(),
        b"signed base"
    );
    assert!(!staged.join("stale/old").exists());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn project_assets_are_optional_but_must_be_a_directory_when_present() {
    let dir = unique_dir("stage-project-assets-validation");
    let project = dir.join("project");
    let destination = dir.join("destination");
    fs::create_dir_all(&project).unwrap();

    assert_eq!(stage_project_assets(&project, &destination).unwrap(), None);

    fs::write(project.join("assets"), b"not a directory").unwrap();
    let error = stage_project_assets(&project, &destination).unwrap_err();
    assert!(error.to_string().contains("project assets path"));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn windows_release_sync_updates_appx_identity() {
    let dir = unique_dir("windows-release-sync");
    let windows_dir = dir.join("platforms/windows");
    fs::create_dir_all(&windows_dir).unwrap();
    fs::write(
        dir.join("fission.toml"),
        r#"[package.windows]
identity_name = "Example.App"
publisher = "CN=Example & Co"
"#,
    )
    .unwrap();
    let manifest = windows_dir.join("Package.appxmanifest");
    fs::write(
        &manifest,
        r#"<Package>
  <Identity Name="Old.App" Publisher="CN=Old" Version="0.0.0.0" />
</Package>
"#,
    )
    .unwrap();

    sync_release_platform_config(
        &dir,
        Target::Windows,
        &ReleaseVersionConfig {
            version: Some("1.2.3".to_string()),
            build: Some(42),
        },
    )
    .unwrap();

    let updated = fs::read_to_string(&manifest).unwrap();
    assert!(updated.contains(r#"Name="Example.App""#));
    assert!(updated.contains(r#"Publisher="CN=Example &amp; Co""#));
    assert!(updated.contains(r#"Version="1.2.3.42""#));
}

#[test]
fn windows_release_sync_rejects_invalid_version() {
    let dir = unique_dir("windows-release-invalid-version");
    let windows_dir = dir.join("platforms/windows");
    fs::create_dir_all(&windows_dir).unwrap();
    fs::write(
        windows_dir.join("Package.appxmanifest"),
        r#"<Package><Identity Version="0.0.0.0" /></Package>"#,
    )
    .unwrap();

    let error = sync_release_platform_config(
        &dir,
        Target::Windows,
        &ReleaseVersionConfig {
            version: Some("1.2.beta".to_string()),
            build: Some(1),
        },
    )
    .unwrap_err();

    assert!(error
        .to_string()
        .contains("Windows package version `1.2.beta` must be numeric"));
}

#[test]
fn windows_scaffold_includes_opt_in_nsis_shortcut_identity_support() {
    let dir = unique_dir("windows-shortcut-aumid-scaffold");
    let project = FissionProject {
        app: AppConfig {
            name: "Example App".to_string(),
            app_id: "com.example.app".to_string(),
            splash: None,
        },
        targets: BTreeSet::from([Target::Windows]),
        capabilities: BTreeSet::new(),
        native: NativeConfig::default(),
    };

    scaffold_windows_bundle(&dir, &project, WritePolicy::Overwrite).unwrap();

    let source =
        fs::read_to_string(dir.join("platforms/windows/shortcut-aumid-helper.cpp")).unwrap();
    assert!(source.contains("PKEY_AppUserModel_ID"));
    assert!(source.contains("length > 128"));
    assert!(source.contains("std::iswspace"));

    let build =
        fs::read_to_string(dir.join("platforms/windows/build-shortcut-aumid-helper.ps1")).unwrap();
    assert!(build.contains(r#"[ValidateSet("x64", "arm64")]"#));
    assert!(build.contains("/MT"));
    assert!(build.contains("Microsoft.VisualStudio.Component.VC.Tools.ARM64"));
    assert!(build.contains("propsys.lib"));

    let nsis =
        fs::read_to_string(dir.join("platforms/windows/fission-shortcut-aumid.nsh")).unwrap();
    assert!(nsis.contains("nsExec::ExecToStack"));
    assert!(nsis.contains("FissionEmbedShortcutAppUserModelIdHelper"));
    assert!(nsis.contains("FissionSetShortcutAppUserModelId"));
    assert!(nsis.contains("Abort"));
    assert!(!nsis.contains("WinShell"));

    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn windows_shortcut_identity_support_is_opt_in() {
    let source = render_windows_shortcut_aumid_helper_source();
    let build = render_windows_shortcut_aumid_helper_build_script();
    let nsis = render_windows_shortcut_aumid_nsis_include();

    assert!(source.contains("argv[2]"));
    assert!(build.contains("$Architecture"));
    assert!(nsis.contains("APP_USER_MODEL_ID"));
    assert!(!nsis.contains("APP_USER_MODEL_ID ="));
    assert!(!nsis.contains("!define FISSION_APP_USER_MODEL_ID"));
}

fn android_project() -> FissionProject {
    FissionProject {
        app: AppConfig {
            name: "Text Session Demo".to_string(),
            app_id: "com.example.text_session".to_string(),
            splash: None,
        },
        targets: BTreeSet::from([Target::Android]),
        capabilities: BTreeSet::new(),
        native: NativeConfig::default(),
    }
}

#[test]
fn android_launch_theme_refresh_upgrades_only_generated_styles() {
    let dir = unique_dir("android-launch-theme");
    // Keep init's generated guidance inside the fixture even with an in-repo TMPDIR.
    fs::create_dir(dir.join(".git")).unwrap();
    init_project(&dir, None, None, None).unwrap();
    assert!(dir.join("AGENTS.md").is_file());
    add_targets(&dir, &[Target::Android]).unwrap();
    let mut project = read_project_config(&dir).unwrap();
    let styles = dir.join("platforms/android/res/values/styles.xml");
    let generated = fs::read_to_string(&styles).unwrap();
    let current = r#"parent="Theme.AppCompat.NoActionBar""#;
    let legacy = r#"parent="@android:style/Theme.Material.NoActionBar""#;
    assert!(generated.contains(current));
    let previous = generated.replace(current, legacy).replace('\n', "\r\n");
    fs::write(&styles, &previous).unwrap();
    for _ in 0..2 {
        sync_platform_config(&dir, &project).unwrap();
        assert_eq!(fs::read_to_string(&styles).unwrap(), generated);
    }

    fs::write(dir.join("assets/launch.xml"), "<animated-vector />").unwrap();
    project.app.splash = Some(SplashConfig {
        background_color: None,
        image: None,
        resize_mode: None,
        android_animated_icon: Some("assets/launch.xml".into()),
        android_animation_duration_ms: Some(650),
    });
    sync_platform_config(&dir, &project).unwrap();
    let animated = fs::read_to_string(&styles).unwrap();
    assert!(animated.contains("@drawable/fission_splash_animated_icon"));
    assert!(animated.contains(">650</item>"));
    fs::write(&styles, animated.replace(current, legacy)).unwrap();
    sync_platform_config(&dir, &project).unwrap();
    assert_eq!(fs::read_to_string(&styles).unwrap(), animated);

    project.app.splash = None;
    let edited = previous.replace("</resources>", "<style name=\"Custom\" /></resources>");
    fs::write(&styles, &edited).unwrap();
    sync_platform_config(&dir, &project).unwrap();
    assert_eq!(fs::read_to_string(&styles).unwrap(), edited);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn android_launch_theme_only_targets_the_framework_activity_without_an_override() {
    let dir = unique_dir("android-launch-activity");
    let project = android_project();
    fs::create_dir_all(dir.join("assets")).unwrap();
    fs::write(dir.join("assets/app-icon.png"), DEFAULT_APP_ICON_PNG).unwrap();
    scaffold_android_bundle(&dir, &project, WritePolicy::Overwrite).unwrap();
    let manifest = dir.join("platforms/android/AndroidManifest.xml");
    let source = r#"<manifest xmlns:a="http://schemas.android.com/apk/res/android">
  <application>
    <activity a:name=".Other" a:exported="true" />
    <activity a:name="rs.fission.runtime.FissionActivity" a:exported="true" />
  </application>
</manifest>"#;
    fs::write(&manifest, source).unwrap();
    let expected = source.replace(
        r#"a:name="rs.fission.runtime.FissionActivity""#,
        r#"a:name="rs.fission.runtime.FissionActivity" a:theme="@style/FissionLaunchTheme""#,
    );
    for _ in 0..2 {
        splash::apply_platform_splash_config(&dir, &project).unwrap();
        assert_eq!(fs::read_to_string(&manifest).unwrap(), expected);
    }
    let custom = expected.replace("@style/FissionLaunchTheme", "@style/CustomHost");
    fs::write(&manifest, &custom).unwrap();
    splash::apply_platform_splash_config(&dir, &project).unwrap();
    assert_eq!(fs::read_to_string(&manifest).unwrap(), custom);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn android_gradle_refresh_keeps_project_dependencies_and_custom_scripts() {
    let dir = unique_dir("android-gradle-abi-upgrade");
    let mut project = android_project();
    project.native.modules.push(NativeModuleConfig {
        name: "playback".to_owned(),
        android: NativeAndroidModuleConfig {
            source_dirs: vec!["native/android/java".to_owned()],
            gradle_dependencies: vec!["androidx.media3:media3-exoplayer:1.6.1".to_owned()],
            ..Default::default()
        },
        ..Default::default()
    });
    scaffold_android_bundle(&dir, &project, WritePolicy::Overwrite).unwrap();
    let android = dir.join("platforms/android");
    let gradle = android.join("app/build.gradle.kts");
    let current = fs::read_to_string(&gradle).unwrap();
    let legacy = current.replace(
        r#"System.getenv("FISSION_ANDROID_ABI") ?: "arm64-v8a""#,
        r#""arm64-v8a""#,
    );
    assert_ne!(legacy, current);
    let custom_filter =
        "android.productFlavors.named(\"device\") { ndk.abiFilters += listOf(\"arm64-v8a\") }\n";
    fs::write(&gradle, format!("{legacy}{custom_filter}")).unwrap();
    let apk = android.join("package-apk.sh");
    let custom = "#!/bin/bash\n# custom native-entry/Cargo.toml jniLibs/arm64-v8a\n";
    fs::write(&apk, custom).unwrap();
    let run = android.join("run-emulator.sh");
    let custom_run =
        "#!/bin/bash\n# --abi \"google_apis/arm64-v8a\"\n\"$ADB\" install -r \"$APK\"\n";
    fs::write(&run, custom_run).unwrap();
    for _ in 0..2 {
        apply_native_module_config(&dir, &project).unwrap();
        apply_mobile_run_script_hardening(&dir, &project).unwrap();
        assert_eq!(fs::read_to_string(&apk).unwrap(), custom);
        assert_eq!(fs::read_to_string(&run).unwrap(), custom_run);
        assert_eq!(
            fs::read_to_string(android.join("run-emulator.sh.fission-new")).unwrap(),
            render_android_run_script(&project)
        );
        assert_eq!(
            fs::read_to_string(android.join("package-apk.sh.fission-new")).unwrap(),
            render_android_package_script(&project)
        );
        assert_eq!(
            fs::read_to_string(&gradle).unwrap(),
            format!("{current}{custom_filter}")
        );
        let modules = fs::read_to_string(android.join("native-modules.gradle")).unwrap();
        assert!(modules.contains("androidx.media3:media3-exoplayer:1.6.1"));
        assert!(modules.contains("native/android/java"));
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn android_scaffold_uses_game_activity_text_host() {
    let dir = unique_dir("android-game-activity-scaffold");
    let project = android_project();

    scaffold_android_bundle(&dir, &project, WritePolicy::Overwrite).unwrap();

    assert!(dir
        .join("platforms/android/java/rs/fission/runtime/FissionAndroidCapabilities.java")
        .exists());
    let capabilities = fs::read_to_string(
        dir.join("platforms/android/java/rs/fission/runtime/FissionAndroidCapabilities.java"),
    )
    .unwrap();
    assert!(capabilities.contains("Intent.ACTION_OPEN_DOCUMENT"));
    assert!(capabilities.contains("Intent.ACTION_CREATE_DOCUMENT"));
    assert!(capabilities.contains("nativeFilePickerResult"));
    let speech_path = dir.join("platforms/android/java/rs/fission/runtime/FissionSpeech.java");
    let speech = fs::read_to_string(&speech_path).unwrap();
    assert!(speech.contains("onRangeStart"));
    assert!(speech.contains("nativeSpeechEvent"));
    assert!(!dir
        .join("platforms/android/java/rs/fission/runtime/FissionFileSystem.java")
        .exists());

    let activity = fs::read_to_string(
        dir.join("platforms/android/java/rs/fission/runtime/FissionActivity.java"),
    )
    .unwrap();
    assert!(activity.contains("extends GameActivity"));
    assert!(activity.contains("com.google.androidgamesdk.GameActivity"));
    assert!(activity.contains("onNewIntent(Intent intent)"));
    assert!(activity.contains("nativeIncomingFile"));
    assert!(activity.contains("descriptor.detachFd()"));

    let gradle = fs::read_to_string(dir.join("platforms/android/app/build.gradle.kts")).unwrap();
    assert!(gradle
        .contains(r#"abiFilters += listOf(System.getenv("FISSION_ANDROID_ABI") ?: "arm64-v8a")"#));
    assert!(gradle.contains("org.jetbrains.kotlin:kotlin-bom:1.8.22"));
    assert!(gradle.contains("androidx.appcompat:appcompat:1.7.0"));
    assert!(gradle.contains("androidx.games:games-activity:4.4.0"));

    let manifest = fs::read_to_string(dir.join("platforms/android/AndroidManifest.xml")).unwrap();
    assert!(manifest.contains("rs.fission.runtime.FissionActivity"));
    assert!(manifest.contains("android:hasCode=\"true\""));
    assert!(manifest.contains(android_bridge::SPEECH_INTENT));

    // Platform sync also runs on existing projects with no optional capabilities.
    let custom = format!("{speech}\n// Project-specific speech settings\n");
    fs::write(&speech_path, &custom).unwrap();
    apply_platform_capability_config(&dir, &project).unwrap();
    assert_eq!(fs::read_to_string(&speech_path).unwrap(), custom);
    assert_eq!(
        fs::read_to_string(dir.join("platforms/android/AndroidManifest.xml")).unwrap(),
        manifest
    );

    let entry_manifest =
        fs::read_to_string(dir.join("platforms/android/native-entry/Cargo.toml")).unwrap();
    assert!(entry_manifest.contains("[workspace]"));
    assert!(entry_manifest.contains("path = \"../../..\""));
    let entrypoint =
        fs::read_to_string(dir.join("platforms/android/native-entry/src/lib.rs")).unwrap();
    assert!(entrypoint.contains("#[unsafe(no_mangle)]"));
    assert!(entrypoint.contains(
        "// SAFETY: Android activity loading requires this unique exported symbol and signature."
    ));
    assert!(!entrypoint.contains("unsafe {"));
    assert!(entrypoint.contains("run_with_android_app(app_handle)"));

    for script in ["package-apk.sh", "package-aab.sh"] {
        let package = fs::read_to_string(dir.join("platforms/android").join(script)).unwrap();
        assert!(package.contains("aarch64-linux-android) FISSION_ANDROID_ABI=arm64-v8a"));
        assert!(package.contains("x86_64-linux-android) FISSION_ANDROID_ABI=x86_64"));
        assert!(package.contains("jniLibs/$FISSION_ANDROID_ABI"));
        assert!(package.contains("--manifest-path \"$SCRIPT_DIR/native-entry/Cargo.toml\""));
    }

    fs::remove_dir_all(dir).unwrap();
}

fn ios_project() -> FissionProject {
    FissionProject {
        app: AppConfig {
            name: "Scene Demo".to_string(),
            app_id: "com.example.scenedemo".to_string(),
            splash: None,
        },
        targets: BTreeSet::from([Target::Ios]),
        capabilities: BTreeSet::new(),
        native: NativeConfig::default(),
    }
}

fn assert_default_scene(info: &plist::Dictionary) {
    let scene = info["UIApplicationSceneManifest"].as_dictionary().unwrap();
    assert_eq!(
        scene["UIApplicationSupportsMultipleScenes"].as_boolean(),
        Some(false)
    );
    let roles = scene["UISceneConfigurations"].as_dictionary().unwrap();
    let configs = roles["UIWindowSceneSessionRoleApplication"]
        .as_array()
        .unwrap();
    assert_eq!(configs.len(), 1);
    let config = configs[0].as_dictionary().unwrap();
    assert_eq!(
        config["UISceneConfigurationName"].as_string(),
        Some("Default")
    );
    // The Winit window already owns the view controller.
    assert!(!config.contains_key("UISceneDelegateClassName"));
    assert!(!config.contains_key("UISceneStoryboardFile"));
}

#[test]
fn ios_scaffold_and_existing_project_without_capabilities_use_the_same_scene() {
    let mut project = ios_project();
    project.app.name = "Scan & Save".to_string();
    let generated = render_ios_plist(&project, "scene_demo");
    let fresh: plist::Dictionary = plist::from_bytes(generated.as_bytes()).unwrap();
    assert_default_scene(&fresh);
    assert_eq!(fresh["CFBundleDisplayName"].as_string(), Some("Scan&Save"));

    let dir = unique_dir("ios-scene-upgrade");
    fs::create_dir_all(dir.join("platforms/ios")).unwrap();
    let path = dir.join("platforms/ios/Info.plist");
    fs::write(&path, r#"<plist version="1.0"><dict/></plist>"#).unwrap();
    apply_platform_capability_config(&dir, &project).unwrap();
    let migrated: plist::Dictionary = plist::from_file(&path).unwrap();
    assert_default_scene(&migrated);
    assert!(!dir.join("platforms/ios/Entitlements.plist").exists());
    fs::write(&path, &generated).unwrap();
    apply_platform_capability_config(&dir, &project).unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), generated);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn ios_sync_preserves_custom_scene_and_inserts_only_missing_root_permissions() {
    use PlatformCapability::*;
    let mut project = ios_project();
    project.capabilities = BTreeSet::from([
        IncomingFiles,
        Nfc,
        Wifi,
        Geolocation,
        Camera,
        BarcodeScanner,
        Microphone,
        Bluetooth,
        Biometric,
    ]);
    let dir = unique_dir("ios-scene-preserve");
    let ios = dir.join("platforms/ios");
    fs::create_dir_all(&ios).unwrap();
    let path = ios.join("Info.plist");
    let entitlements = ios.join("Entitlements.plist");
    let custom = r#"<key>UIApplicationSceneManifest</key>
  <dict>
    <key>UIApplicationSupportsMultipleScenes</key><true/>
    <key>UISceneConfigurations</key>
    <dict>
      <key>UIWindowSceneSessionRoleApplication</key>
      <array><dict>
        <key>UISceneDelegateClassName</key><string>Acme.CustomDelegate</string>
      </dict></array>
    </dict>
  </dict>"#;
    fs::write(
        &path,
        format!(
            r#"<plist version="1.0"><dict>
  {custom}
  <key>NSCameraUsageDescription</key><string>Scan a parcel</string>
  <key>Nested</key><dict><key>NFCReaderUsageDescription</key><string>Nested NFC</string></dict>
  <!-- <key>NSFaceIDUsageDescription</key> -->
</dict></plist><!-- trailing </dict> -->"#
        ),
    )
    .unwrap();
    fs::write(
        &entitlements,
        r#"<plist version="1.0"><dict>
  <key>Nested</key><dict><key>Unrelated</key><true/></dict>
</dict></plist>"#,
    )
    .unwrap();

    apply_platform_capability_config(&dir, &project).unwrap();
    let after = fs::read_to_string(&path).unwrap();
    let entitlements_after = fs::read(&entitlements).unwrap();
    assert!(after.contains(custom));
    assert_eq!(
        after
            .matches("<key>UIApplicationSceneManifest</key>")
            .count(),
        1
    );
    assert_eq!(
        after.matches("<key>NSCameraUsageDescription</key>").count(),
        1
    );
    assert_eq!(
        after
            .matches("<key>NSLocationWhenInUseUsageDescription</key>")
            .count(),
        1
    );
    let info: plist::Dictionary = plist::from_bytes(after.as_bytes()).unwrap();
    assert_eq!(
        info["NSCameraUsageDescription"].as_string(),
        Some("Scan a parcel")
    );
    assert!(info["CFBundleDocumentTypes"].as_array().is_some());
    for key in [
        "NFCReaderUsageDescription",
        "NSBluetoothAlwaysUsageDescription",
        "NSFaceIDUsageDescription",
        "NSMicrophoneUsageDescription",
        "NSLocationWhenInUseUsageDescription",
    ] {
        assert!(info[key].as_string().is_some(), "{key}");
    }
    let grants: plist::Dictionary = plist::from_bytes(&entitlements_after).unwrap();
    assert_eq!(grants["Nested"].as_dictionary().unwrap().len(), 1);
    assert_eq!(
        grants["com.apple.developer.networking.wifi-info"].as_boolean(),
        Some(true)
    );
    assert_eq!(
        grants["com.apple.developer.networking.HotspotConfiguration"].as_boolean(),
        Some(true)
    );
    assert_eq!(
        grants["com.apple.developer.nfc.readersession.formats"]
            .as_array()
            .unwrap()[0]
            .as_string(),
        Some("NDEF")
    );

    apply_platform_capability_config(&dir, &project).unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), after);
    assert_eq!(fs::read(&entitlements).unwrap(), entitlements_after);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn ios_sync_does_not_rewrite_a_plist_without_a_root_dictionary() {
    let dir = unique_dir("ios-unexpected-plist");
    fs::create_dir_all(dir.join("platforms/ios")).unwrap();
    let path = dir.join("platforms/ios/Info.plist");
    let original = r#"<plist version="1.0"><array><dict/></array></plist>"#;
    fs::write(&path, original).unwrap();
    let err = apply_platform_capability_config(&dir, &ios_project()).unwrap_err();
    assert!(err.to_string().contains("Info.plist"));
    assert_eq!(fs::read_to_string(&path).unwrap(), original);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn incoming_file_associations_are_opt_in_for_native_targets() {
    let project = FissionProject {
        app: AppConfig {
            name: "Incoming File Demo".to_string(),
            app_id: "com.example.incoming_file".to_string(),
            splash: None,
        },
        targets: BTreeSet::from([Target::Android, Target::Ios]),
        capabilities: BTreeSet::from([PlatformCapability::IncomingFiles]),
        native: NativeConfig::default(),
    };

    let android = render_android_manifest(&project);
    assert!(android.contains("android.intent.action.VIEW"));
    assert!(android.contains("android.intent.action.SEND_MULTIPLE"));
    assert!(android.contains("android:mimeType=\"application/pdf\""));

    let ios = render_ios_plist(&project, "incoming_file");
    assert!(ios.contains("CFBundleDocumentTypes"));
    assert!(ios.contains("com.adobe.pdf"));
    let ios_host = render_ios_host_native_capabilities_swift();
    assert!(ios_host.contains("sceneWillConnect(options:"));
    assert!(ios_host.contains("sceneOpenURLContexts"));
    assert!(ios_host.contains("fission_ios_receive_opened_file"));

    let project_without_file_association = FissionProject {
        capabilities: BTreeSet::new(),
        ..project
    };
    assert!(!render_android_manifest(&project_without_file_association)
        .contains("android.intent.action.VIEW"));
    assert!(
        !render_ios_plist(&project_without_file_association, "incoming_file")
            .contains("CFBundleDocumentTypes")
    );
}

#[test]
fn android_filesystem_capability_installs_only_its_generated_bridge() {
    let dir = unique_dir("android-filesystem-scaffold");
    let project = FissionProject {
        app: AppConfig {
            name: "Files Demo".to_string(),
            app_id: "com.example.files".to_string(),
            splash: None,
        },
        targets: BTreeSet::from([Target::Android]),
        capabilities: BTreeSet::from([PlatformCapability::FileSystem]),
        native: NativeConfig::default(),
    };

    scaffold_android_bundle(&dir, &project, WritePolicy::Overwrite).unwrap();

    let bridge = fs::read_to_string(
        dir.join("platforms/android/java/rs/fission/runtime/FissionFileSystem.java"),
    )
    .unwrap();
    assert!(bridge.contains("Intent.ACTION_OPEN_DOCUMENT_TREE"));
    assert!(bridge.contains("takePersistableUriPermission"));
    assert!(bridge.contains("ParcelFileDescriptor"));

    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn macos_release_sync_updates_info_plist_version() {
    let dir = unique_dir("macos-release-sync");
    let macos_dir = dir.join("platforms/macos");
    fs::create_dir_all(&macos_dir).unwrap();
    let plist = macos_dir.join("Info.plist");
    fs::write(
        &plist,
        r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0">
<dict>
  <key>CFBundleShortVersionString</key>
  <string>0.0.1</string>
  <key>CFBundleVersion</key>
  <string>1</string>
</dict>
</plist>
"#,
    )
    .unwrap();

    sync_release_platform_config(
        &dir,
        Target::Macos,
        &ReleaseVersionConfig {
            version: Some("1.2.3".to_string()),
            build: Some(42),
        },
    )
    .unwrap();

    let updated = fs::read_to_string(&plist).unwrap();
    assert!(updated.contains("<string>1.2.3</string>"));
    assert!(updated.contains("<string>42</string>"));
}

#[test]
fn project_config_includes_release_package_defaults() {
    let dir = unique_dir("release-package-defaults");
    let project = FissionProject {
        app: AppConfig {
            name: "release-demo".to_string(),
            app_id: "com.example.release_demo".to_string(),
            splash: None,
        },
        targets: BTreeSet::from([Target::Android, Target::Ios, Target::Macos, Target::Windows]),
        capabilities: BTreeSet::new(),
        native: NativeConfig::default(),
    };

    write_project_config(&dir, &project).unwrap();

    let text = fs::read_to_string(dir.join("fission.toml")).unwrap();
    assert!(text.contains("version = \"0.1.0\""));
    assert!(text.contains("build = 1"));
    assert!(text.contains("[package.android]"));
    assert!(text.contains("package_name = \"com.example.release_demo\""));
    assert!(text.contains("keystore_env = \"ANDROID_KEYSTORE\""));
    assert!(text.contains("[package.ios]"));
    assert!(text.contains("bundle_id = \"com.example.release_demo\""));
    assert!(text.contains("[package.macos]"));
    assert!(text.contains("marketing_version = \"0.1.0\""));
    assert!(text.contains("build_number = \"1\""));
    assert!(text.contains("[package.windows]"));
    assert!(text.contains("identity_name = \"com.example.release.demo\""));
    assert!(text.contains("certificate_base64_env = \"WINDOWS_CERTIFICATE_BASE64\""));
    assert!(text.contains("[distribution.play_store]"));
    assert!(text
        .contains("service_account_json_base64_env = \"PLAY_STORE_SERVICE_ACCOUNT_JSON_BASE64\""));
    assert!(text.contains("[distribution.app_store]"));
    assert!(text.contains("api_key_base64_env = \"APP_STORE_CONNECT_API_KEY_BASE64\""));
    assert!(text.contains("[distribution.microsoft_store]"));
    assert!(text.contains("client_secret_env = \"MICROSOFT_STORE_CLIENT_SECRET\""));
}

#[test]
fn target_aliases_parse_legacy_names_and_write_canonical_names() {
    assert_eq!(
        <Target as clap::ValueEnum>::from_str("site", true).unwrap(),
        Target::Site
    );
    assert_eq!(
        <Target as clap::ValueEnum>::from_str("server", true).unwrap(),
        Target::Server
    );

    let dir = unique_dir("target-aliases");
    fs::write(
        dir.join("fission.toml"),
        r#"targets = ["site", "server"]

[app]
name = "Alias Demo"
app_id = "com.example.alias"
"#,
    )
    .unwrap();

    let project = read_project_config(&dir).unwrap();
    assert!(project.targets.contains(&Target::Site));
    assert!(project.targets.contains(&Target::Server));

    write_project_config(&dir, &project).unwrap();
    let updated = fs::read_to_string(dir.join("fission.toml")).unwrap();
    assert!(updated.contains("\"static-site\""));
    assert!(updated.contains("\"ssr\""));
    assert!(!updated.contains("\"site\""));
    assert!(!updated.contains("\"server\""));
}

#[test]
fn filesystem_capability_accepts_alias_and_serializes_canonical_name() {
    assert_eq!(
        <PlatformCapability as clap::ValueEnum>::from_str("file-system", true).unwrap(),
        PlatformCapability::FileSystem
    );
    assert_eq!(
        serde_json::to_string(&PlatformCapability::FileSystem).unwrap(),
        "\"filesystem\""
    );
}

#[test]
fn static_site_uses_the_scaffold_path_created_by_add_target() {
    assert_eq!(
        Target::Site.scaffold_relative_path(),
        "platforms/site/README.md"
    );
}

#[test]
fn app_id_accepts_short_id_alias() {
    let dir = unique_dir("app-id-alias");
    fs::write(
        dir.join("fission.toml"),
        r#"targets = ["android"]

[app]
name = "Alias Demo"
id = "com.example.alias"
"#,
    )
    .unwrap();

    let project = read_project_config(&dir).unwrap();
    assert_eq!(project.app.app_id, "com.example.alias");
}
