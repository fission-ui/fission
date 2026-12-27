use crate::{FissionServerApp, ProgressiveWorker, WasmIsland};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
/// Kind of independently compiled browser artifact.
pub enum BrowserArtifactKind {
    /// Progressive Web Worker attached to a route.
    Worker,
    /// Hydrated WebAssembly island mounted into the document.
    Island,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
/// Validated build plan for one generated browser artifact shim.
pub struct BrowserArtifactPlan {
    /// Stable worker or island identifier.
    pub id: String,
    /// Artifact execution kind.
    pub kind: BrowserArtifactKind,
    /// Rust entry path exported by the application package.
    pub entry: String,
    /// Additional mount IDs exported from the same compiled island artifact.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub controllers: BTreeMap<String, String>,
    /// Public artifact path expected by the rendered document.
    pub artifact: String,
    /// Directory into which the generated shim crate is written.
    pub shim_dir: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq)]
/// Inputs controlling browser artifact generation and compilation.
pub struct BrowserArtifactBuildOptions {
    /// Application project root.
    pub project_dir: PathBuf,
    /// Root directory for generated shims and compiled assets.
    pub output_dir: PathBuf,
    /// Cargo package that exports worker and island entry functions.
    pub package_name: String,
    /// Whether that package's default features remain enabled.
    pub package_default_features: bool,
    /// Additional package features enabled for artifact builds.
    pub package_features: Vec<String>,
    /// Whether to compile with Cargo's release profile.
    pub release: bool,
    /// Whether `write_shims` also invokes compilation.
    pub compile: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
/// Collection of browser artifacts discovered from an SSR application.
pub struct BrowserArtifactBuild {
    /// Validated worker and island plans in route declaration order.
    pub plans: Vec<BrowserArtifactPlan>,
}

impl BrowserArtifactBuild {
    /// Discovers and validates every worker and island registered by `app`.
    pub fn from_app(app: &FissionServerApp, options: &BrowserArtifactBuildOptions) -> Result<Self> {
        let mut plans: Vec<BrowserArtifactPlan> = Vec::new();
        let mut outputs = BTreeMap::<PathBuf, usize>::new();
        for route in app.routes() {
            let mut ids = BTreeSet::new();
            let mut mounts = BTreeSet::new();
            for island in &route.islands {
                if !ids.insert(&island.id) || !mounts.insert(&island.mount_id) {
                    bail!("duplicate island id or mount on route {}", route.path);
                }
            }
            let workers = route
                .workers
                .iter()
                .map(|worker| worker_plan(worker, options));
            let islands = route
                .islands
                .iter()
                .map(|island| island_plan(island, options));
            for plan in workers.chain(islands) {
                let plan = plan?;
                let output = safe_artifact_output_path(&plan.artifact)
                    .with_context(|| format!("invalid browser artifact path {}", plan.artifact))?;
                if let Some(&index) = outputs.get(&output) {
                    plans[index].merge_controller(plan)?;
                } else {
                    outputs.insert(output, plans.len());
                    plans.push(plan);
                }
            }
        }
        Ok(Self { plans })
    }

    /// Writes generated shim crates and optionally compiles their Wasm artifacts.
    pub fn write_shims(&self, options: &BrowserArtifactBuildOptions) -> Result<()> {
        for plan in &self.plans {
            write_shim(plan, options)?;
            if options.compile {
                compile_shim(plan, options)?;
            }
        }
        Ok(())
    }
}

impl BrowserArtifactPlan {
    fn merge_controller(&mut self, next: Self) -> Result<()> {
        if self.kind != next.kind {
            bail!("worker and island use the same artifact {}", self.artifact);
        }
        let existing = if self.id == next.id {
            Some(&self.entry)
        } else {
            self.controllers.get(&next.id)
        };
        if let Some(entry) = existing {
            if entry != &next.entry {
                bail!("conflicting entries for {} at {}", next.id, self.artifact);
            }
        } else if self.kind == BrowserArtifactKind::Island {
            self.controllers.insert(next.id, next.entry);
        } else if self.entry != next.entry {
            bail!("conflicting worker entries for {}", self.artifact);
        }
        Ok(())
    }
}

pub(crate) fn validate_island_bundle(app: &FissionServerApp, separate: bool) -> Result<()> {
    if !separate {
        let mut urls = app
            .routes()
            .into_iter()
            .flat_map(|route| route.islands.into_iter().map(|island| island.artifact));
        if let Some(url) = urls.next() {
            if urls.any(|other| other != url) {
                bail!("[server.islands].separate_artifacts = false requires one shared island artifact URL");
            }
        }
    }
    Ok(())
}

fn worker_plan(
    worker: &ProgressiveWorker,
    options: &BrowserArtifactBuildOptions,
) -> Result<BrowserArtifactPlan> {
    validate_artifact_id("worker", &worker.id)?;
    let entry = worker
        .entry
        .clone()
        .with_context(|| format!("worker `{}` is missing an entry path", worker.id))?;
    validate_entry_path("worker", &worker.id, &entry)?;
    validate_package_name(&options.package_name)?;
    Ok(BrowserArtifactPlan {
        id: worker.id.clone(),
        kind: BrowserArtifactKind::Worker,
        controllers: BTreeMap::new(),
        entry,
        artifact: worker.artifact.clone(),
        shim_dir: options
            .output_dir
            .join("generated/workers")
            .join(&worker.id),
    })
}

fn island_plan(
    island: &WasmIsland,
    options: &BrowserArtifactBuildOptions,
) -> Result<BrowserArtifactPlan> {
    validate_artifact_id("island", &island.id)?;
    let entry = island
        .entry
        .clone()
        .with_context(|| format!("island `{}` is missing an entry path", island.id))?;
    validate_entry_path("island", &island.id, &entry)?;
    validate_artifact_id("island mount", &island.mount_id)?;
    validate_package_name(&options.package_name)?;
    Ok(BrowserArtifactPlan {
        id: island.id.clone(),
        kind: BrowserArtifactKind::Island,
        controllers: BTreeMap::new(),
        entry,
        artifact: island.artifact.clone(),
        shim_dir: options
            .output_dir
            .join("generated/islands")
            .join(&island.id),
    })
}

fn write_shim(plan: &BrowserArtifactPlan, options: &BrowserArtifactBuildOptions) -> Result<()> {
    let src_dir = plan.shim_dir.join("src");
    fs::create_dir_all(&src_dir)
        .with_context(|| format!("failed to create {}", src_dir.display()))?;
    fs::write(
        plan.shim_dir.join("Cargo.toml"),
        shim_manifest(plan, options),
    )
    .with_context(|| format!("failed to write shim manifest for {}", plan.id))?;
    fs::write(src_dir.join("lib.rs"), shim_source(plan))
        .with_context(|| format!("failed to write shim source for {}", plan.id))?;
    Ok(())
}

fn shim_manifest(plan: &BrowserArtifactPlan, options: &BrowserArtifactBuildOptions) -> String {
    let crate_name = shim_crate_name(plan);
    let dependency_name = options.package_name.replace('-', "_");
    let dependency = dependency_spec(&dependency_name, options, &plan.shim_dir);
    format!(
        r#"[package]
name = "{crate_name}"
version = "0.0.0"
edition = "2021"
publish = false

[lib]
crate-type = ["cdylib"]

[dependencies]
{dependency}

[workspace]
"#,
    )
}

fn dependency_spec(
    dependency_name: &str,
    options: &BrowserArtifactBuildOptions,
    shim_dir: &Path,
) -> String {
    let mut fields = Vec::new();
    if dependency_name != options.package_name {
        fields.push(format!(r#"package = "{}""#, options.package_name));
    }
    fields.push(format!(
        r#"path = "{}""#,
        path_for_manifest(&options.project_dir, shim_dir)
    ));
    if !options.package_default_features {
        fields.push("default-features = false".to_string());
    }
    if !options.package_features.is_empty() {
        let features = options
            .package_features
            .iter()
            .map(|feature| format!(r#""{feature}""#))
            .collect::<Vec<_>>()
            .join(", ");
        fields.push(format!("features = [{features}]"));
    }
    format!("{dependency_name} = {{ {} }}", fields.join(", "))
}

fn shim_source(plan: &BrowserArtifactPlan) -> String {
    // Both names and paths were validated by island_plan. Per-controller
    // exports avoid parsing every event twice just to route it by ID.
    let mut controllers = String::new();
    for (index, (id, path)) in plan.controllers.iter().enumerate() {
        controllers.push_str(&format!(
            r#"
#[export_name = "fission_island_controller_{id}"]
pub unsafe extern "C" fn controller_{index}(ptr: *const u8, len: usize) -> i32 {{
    fission_invoke(ptr, len, |input| fission_store_output({path}(input)))
}}
"#
        ));
    }
    let entry_export = match plan.kind {
        BrowserArtifactKind::Worker => "fission_worker_entry",
        BrowserArtifactKind::Island => "fission_island_entry",
    };
    let event_export = match plan.kind {
        BrowserArtifactKind::Worker => "fission_worker_event",
        BrowserArtifactKind::Island => "fission_island_event",
    };
    format!(
        r###"use std::cell::RefCell;

thread_local! {{
    static FISSION_BRIDGE_OUTPUT: RefCell<Vec<u8>> = RefCell::new(Vec::new());
}}

#[no_mangle]
pub extern "C" fn fission_bridge_alloc(len: usize) -> *mut u8 {{
    let mut buffer = Vec::with_capacity(len);
    buffer.resize(len, 0);
    let ptr = buffer.as_mut_ptr();
    std::mem::forget(buffer);
    ptr
}}

#[no_mangle]
pub unsafe extern "C" fn fission_bridge_dealloc(ptr: *mut u8, len: usize) {{
    if !ptr.is_null() {{
        drop(Vec::from_raw_parts(ptr, len, len));
    }}
}}

#[no_mangle]
pub extern "C" fn fission_bridge_output_ptr() -> *const u8 {{
    FISSION_BRIDGE_OUTPUT.with(|output| output.borrow().as_ptr())
}}

#[no_mangle]
pub extern "C" fn fission_bridge_output_len() -> usize {{
    FISSION_BRIDGE_OUTPUT.with(|output| output.borrow().len())
}}

#[no_mangle]
pub unsafe extern "C" fn {entry_export}(ptr: *const u8, len: usize) -> i32 {{
    fission_call_entry(ptr, len)
}}

#[no_mangle]
pub unsafe extern "C" fn {event_export}(ptr: *const u8, len: usize) -> i32 {{
    fission_call_entry(ptr, len)
}}

unsafe fn fission_call_entry(ptr: *const u8, len: usize) -> i32 {{
    fission_invoke(ptr, len, |input| fission_store_output({entry}(input)))
}}
{controllers}
unsafe fn fission_invoke(ptr: *const u8, len: usize, call: impl FnOnce(&str)) -> i32 {{
    let input = if len == 0 {{
        ""
    }} else if ptr.is_null() {{
        fission_store_output(r#"{{"messages":[{{"type":"error","message":"null bridge input pointer","stack":null}}],"bindings":[]}}"#);
        return 1;
    }} else {{
        match std::str::from_utf8(std::slice::from_raw_parts(ptr, len)) {{
            Ok(input) => input,
            Err(_) => {{
                fission_store_output(r#"{{"messages":[{{"type":"error","message":"bridge input is not valid UTF-8","stack":null}}],"bindings":[]}}"#);
                return 1;
            }}
        }}
    }};
    call(input);
    0
}}

fn fission_store_output(output: impl AsRef<str>) {{
    FISSION_BRIDGE_OUTPUT.with(|buffer| {{
        let mut buffer = buffer.borrow_mut();
        buffer.clear();
        buffer.extend_from_slice(output.as_ref().as_bytes());
    }});
}}
"###,
        entry = plan.entry
    )
}

fn compile_shim(plan: &BrowserArtifactPlan, options: &BrowserArtifactBuildOptions) -> Result<()> {
    // The shim has its own workspace, but its browser imports must use the
    // application's resolved wasm-bindgen version. Seed the lock graph,
    // allowing Cargo to add the generated root package and prune unused deps.
    if is_island_module(plan) {
        if let Some(lock) = options
            .project_dir
            .ancestors()
            .map(|path| path.join("Cargo.lock"))
            .find(|path| path.is_file())
        {
            fs::copy(lock, plan.shim_dir.join("Cargo.lock"))
                .context("failed to seed the island shim lockfile")?;
        }
    }
    let mut command = Command::new("cargo");
    command
        .arg("build")
        .arg("--manifest-path")
        .arg(plan.shim_dir.join("Cargo.toml"))
        .arg("--target")
        .arg("wasm32-unknown-unknown")
        .arg("--message-format=json-render-diagnostics")
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit());
    if options.release {
        command.arg("--release");
    }

    let mut child = command
        .spawn()
        .with_context(|| format!("failed to compile browser artifact `{}`", plan.id))?;
    let stdout = child
        .stdout
        .take()
        .context("cargo did not expose browser artifact build output")?;
    let expected_crate = shim_crate_name(plan).replace('-', "_");
    let mut compiled_wasm = None;
    for line in BufReader::new(stdout).lines() {
        let line = line.context("failed to read browser artifact build output")?;
        if let Some(path) = compiled_wasm_from_cargo_message(&line, &expected_crate) {
            compiled_wasm = Some(path);
        }
        if let Some(rendered) = rendered_cargo_diagnostic(&line) {
            eprint!("{rendered}");
        }
    }
    let status = child
        .wait()
        .with_context(|| format!("failed to wait for browser artifact `{}`", plan.id))?;
    if !status.success() {
        bail!("browser artifact `{}` failed with {status}", plan.id);
    }
    let compiled_wasm = compiled_wasm.with_context(|| {
        format!(
            "cargo did not report a wasm artifact for browser artifact `{}`",
            plan.id
        )
    })?;
    copy_compiled_artifact(plan, options, &compiled_wasm)?;
    Ok(())
}

fn copy_compiled_artifact(
    plan: &BrowserArtifactPlan,
    options: &BrowserArtifactBuildOptions,
    wasm: &Path,
) -> Result<()> {
    let relative = safe_artifact_output_path(&plan.artifact)
        .with_context(|| format!("browser artifact path `{}` is invalid", plan.artifact))?;
    let output = options.output_dir.join(relative);
    if let Some(parent) = output.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("failed to create {}", parent.display()))?;
    }
    if is_island_module(plan) {
        return package_island_module(plan, wasm, &output);
    }
    fs::copy(&wasm, &output).with_context(|| {
        format!(
            "failed to copy browser artifact {} to {}",
            wasm.display(),
            output.display()
        )
    })?;
    Ok(())
}

fn is_island_module(plan: &BrowserArtifactPlan) -> bool {
    plan.kind == BrowserArtifactKind::Island && plan.artifact.ends_with(".mjs")
}

fn package_island_module(plan: &BrowserArtifactPlan, wasm: &Path, output: &Path) -> Result<()> {
    let stem = output
        .file_stem()
        .and_then(|name| name.to_str())
        .context("invalid island module filename")?;
    validate_artifact_id("island module", stem)?;
    let parent = output.parent().context("missing module directory")?;
    // Each invocation starts empty. Reusing the previous bindgen directory
    // also publishes imports from features that are no longer enabled.
    let stage = tempfile::Builder::new()
        .prefix(".bindgen-")
        .tempdir_in(parent)?;
    let status = Command::new("wasm-bindgen")
        .args([
            "--target",
            "web",
            "--no-typescript",
            "--keep-lld-exports",
            "--out-name",
            stem,
        ])
        .arg("--out-dir")
        .arg(stage.path())
        .arg(wasm)
        .status()
        .context(
            "module islands require wasm-bindgen-cli matching the application's wasm-bindgen crate",
        )?;
    if !status.success() {
        bail!("wasm-bindgen failed for island `{}`: {status}", plan.id);
    }
    publish_island_module(stage, output, stem)
}

// wasm-bindgen assigns inline0.js, inline1.js etc. independently for each
// build. Keep its relative imports intact and switch the public entry last.
fn publish_island_module(stage: tempfile::TempDir, output: &Path, stem: &str) -> Result<()> {
    use std::io::Write;
    let parent = output.parent().context("missing module directory")?;
    let permissions = fs::metadata(stage.path().join(format!("{stem}.js")))?.permissions();
    fs::metadata(stage.path().join(format!("{stem}_bg.wasm")))?;
    let hash = island_package_hash(stage.path())?;
    let name = format!("{stem}-{}", &hash.to_hex()[..24]);
    let package = parent.join(&name);
    if let Err(error) = fs::rename(stage.path(), &package) {
        // Another build may already have published this exact package.
        if !package.is_dir() || island_package_hash(&package)? != hash {
            return Err(error.into());
        }
    }
    let mut entry = tempfile::NamedTempFile::new_in(parent)?;
    entry.as_file().set_permissions(permissions)?;
    writeln!(entry, "export {{ default }} from './{name}/{stem}.js';")?;
    writeln!(entry, "export * from './{name}/{stem}.js';")?;
    writeln!(entry, "export const fissionIslandWasmUrl = new URL('./{name}/{stem}_bg.wasm', import.meta.url).href;")?;
    entry.persist(output)?;
    Ok(())
}

fn island_package_hash(dir: &Path) -> Result<blake3::Hash> {
    let mut entries = fs::read_dir(dir)?.collect::<std::io::Result<Vec<_>>>()?;
    entries.sort_by_key(|entry| entry.file_name());
    let mut hash = blake3::Hasher::new();
    for entry in entries {
        let path = entry.path();
        let kind = entry.file_type()?;
        let name = entry.file_name();
        hash.update(name.as_encoded_bytes()).update(&[0]);
        if kind.is_dir() {
            hash.update(b"d")
                .update(island_package_hash(&path)?.as_bytes());
        } else if kind.is_file() {
            let mut file = blake3::Hasher::new();
            file.update_reader(fs::File::open(&path)?)?;
            hash.update(b"f").update(file.finalize().as_bytes());
        } else {
            bail!("unexpected entry in an island package: {}", path.display());
        }
    }
    Ok(hash.finalize())
}

fn compiled_wasm_from_cargo_message(line: &str, expected_crate: &str) -> Option<PathBuf> {
    let message: serde_json::Value = serde_json::from_str(line).ok()?;
    if message.get("reason")?.as_str()? != "compiler-artifact"
        || message.get("target")?.get("name")?.as_str()? != expected_crate
    {
        return None;
    }
    message
        .get("filenames")?
        .as_array()?
        .iter()
        .filter_map(|path| path.as_str())
        .map(PathBuf::from)
        .find(|path| {
            path.extension()
                .is_some_and(|extension| extension == "wasm")
        })
}

fn rendered_cargo_diagnostic(line: &str) -> Option<String> {
    let message: serde_json::Value = serde_json::from_str(line).ok()?;
    if message.get("reason")?.as_str()? != "compiler-message" {
        return None;
    }
    message
        .get("message")?
        .get("rendered")?
        .as_str()
        .map(str::to_owned)
}

fn shim_crate_name(plan: &BrowserArtifactPlan) -> String {
    format!(
        "fission_{}_{}",
        kind_name(plan.kind),
        sanitize_ident(&plan.id)
    )
}

fn safe_artifact_output_path(path: &str) -> Option<PathBuf> {
    let trimmed = path.trim_start_matches('/');
    if trimmed.is_empty() || trimmed.contains('\\') {
        return None;
    }
    let path = Path::new(trimmed);
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            std::path::Component::Normal(segment) => out.push(segment),
            _ => return None,
        }
    }
    Some(out)
}

fn kind_name(kind: BrowserArtifactKind) -> &'static str {
    match kind {
        BrowserArtifactKind::Worker => "worker",
        BrowserArtifactKind::Island => "island",
    }
}

fn sanitize_ident(value: &str) -> String {
    value
        .chars()
        .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '_' })
        .collect()
}

fn path_for_manifest(project_dir: &Path, shim_dir: &Path) -> String {
    let _ = shim_dir;
    project_dir.to_string_lossy().replace('\\', "/")
}

fn validate_artifact_id(kind: &str, id: &str) -> Result<()> {
    if id.is_empty() {
        bail!("{kind} id must not be empty");
    }
    if id == "." || id == ".." || id.contains('/') || id.contains('\\') {
        bail!("{kind} id `{id}` must be a plain path segment");
    }
    if !id
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        bail!("{kind} id `{id}` may only contain ASCII letters, digits, '-' or '_'");
    }
    Ok(())
}

fn validate_package_name(name: &str) -> Result<()> {
    if name.is_empty() {
        bail!("package name must not be empty");
    }
    if !name
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        bail!("package name `{name}` is not safe for generated Cargo manifests");
    }
    Ok(())
}

fn validate_entry_path(kind: &str, id: &str, entry: &str) -> Result<()> {
    let mut segments = entry.split("::").peekable();
    if segments.peek().is_none() {
        bail!("{kind} `{id}` entry path must not be empty");
    }
    for segment in segments {
        if !is_rust_ident(segment) {
            bail!("{kind} `{id}` entry path `{entry}` must be a Rust item path");
        }
    }
    Ok(())
}

fn is_rust_ident(segment: &str) -> bool {
    let mut chars = segment.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first == '_' || first.is_ascii_alphabetic()) {
        return false;
    }
    chars.all(|ch| ch == '_' || ch.is_ascii_alphanumeric())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        FissionServerApp, ProgressiveWorker, ServerRenderPolicy, WasmIsland, WebRouteMode,
    };
    use fission_core::ui::Text;
    use fission_core::{GlobalState, Widget};

    #[derive(Debug, Default)]
    struct State;
    impl GlobalState for State {}

    #[derive(Clone)]
    struct Page;
    impl From<Page> for Widget {
        fn from(_component: Page) -> Self {
            let (_ctx, _view) = fission_core::build::current::<State>();
            Text::new("artifact page").into()
        }
    }
    #[test]
    fn rebuilds_keep_the_previous_module_and_its_relative_imports_together() {
        let root = tempfile::tempdir().unwrap();
        let output = root.path().join("shop.mjs");
        let package = |snippet: &str| {
            let stage = tempfile::tempdir_in(root.path()).unwrap();
            fs::create_dir(stage.path().join("snippets")).unwrap();
            fs::write(stage.path().join("snippets/inline0.js"), snippet).unwrap();
            fs::write(
                stage.path().join("shop.js"),
                "import './snippets/inline0.js';",
            )
            .unwrap();
            fs::write(stage.path().join("shop_bg.wasm"), b"wasm").unwrap();
            publish_island_module(stage, &output, "shop").unwrap();
            let entry = fs::read_to_string(&output).unwrap();
            let path = root.path().join(entry.split('\'').nth(1).unwrap());
            let dir = path.parent().unwrap();
            assert!(dir.join("shop_bg.wasm").is_file());
            assert!(entry.contains("export const fissionIslandWasmUrl"));
            dir.join("snippets/inline0.js")
        };
        let first = package("print");
        let second = package("download");
        assert_ne!(first, second);
        assert_eq!(fs::read_to_string(&first).unwrap(), "print");
        assert_eq!(fs::read_to_string(&second).unwrap(), "download");
        assert_eq!(second, package("download"));
        let incomplete = tempfile::tempdir_in(root.path()).unwrap();
        let previous = fs::read(&output).unwrap();
        assert!(publish_island_module(incomplete, &output, "shop").is_err());
        assert_eq!(fs::read(&output).unwrap(), previous);
    }

    #[test]
    fn shared_url_compiles_once_and_exports_separate_controllers() {
        let options = BrowserArtifactBuildOptions {
            project_dir: ".".into(),
            output_dir: "target".into(),
            package_name: "demo".into(),
            package_default_features: false,
            package_features: vec![],
            release: false,
            compile: false,
        };
        let badge = WasmIsland::new("badge", "/shop.mjs", "badge-root").entry("demo::badge");
        let app = FissionServerApp::new("Shared")
            .server_route_widget::<State, _>("/", "Home", None, Page)
            .island("/", badge.clone())
            .island(
                "/",
                WasmIsland::new("details-panel", "/shop.mjs", "panel").entry("demo::panel"),
            )
            .server_route_widget::<State, _>("/cart", "Cart", None, Page)
            .island("/cart", badge);
        validate_island_bundle(&app, false).unwrap();
        let build = BrowserArtifactBuild::from_app(&app, &options).unwrap();
        assert_eq!(build.plans.len(), 1);
        let shim = shim_source(&build.plans[0]);
        assert!(shim.contains("fission_island_controller_details-panel"));
        assert!(shim.contains("demo::panel(input)"));
        assert!(shim.contains("demo::badge(input)"));
        let invalid = app
            .server_route_widget::<State, _>("/oops", "Conflict", None, Page)
            .island(
                "/oops",
                WasmIsland::new("badge", "/shop.mjs", "root").entry("demo::another"),
            );
        assert!(BrowserArtifactBuild::from_app(&invalid, &options).is_err());
    }

    #[test]
    fn writes_one_shim_per_worker_and_island() {
        let root = std::env::temp_dir().join(format!("fission-artifacts-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let app = FissionServerApp::new("Artifacts")
            .route_widget::<State, _>(
                "/",
                "Home",
                None,
                WebRouteMode::Server(ServerRenderPolicy::default()),
                Page,
            )
            .worker(
                "/",
                ProgressiveWorker::new("filters", "/filters.wasm").entry("demo::filters::boot"),
            )
            .island(
                "/",
                WasmIsland::new("cart", "/cart.wasm", "cart-root").entry("demo::cart::boot"),
            );
        let options = BrowserArtifactBuildOptions {
            project_dir: root.clone(),
            output_dir: root.join("target/fission/server"),
            package_name: "demo".into(),
            package_default_features: true,
            package_features: Vec::new(),
            release: false,
            compile: false,
        };
        let build = BrowserArtifactBuild::from_app(&app, &options).unwrap();
        build.write_shims(&options).unwrap();
        assert!(options
            .output_dir
            .join("generated/workers/filters/src/lib.rs")
            .exists());
        assert!(options
            .output_dir
            .join("generated/islands/cart/src/lib.rs")
            .exists());
        let worker = fs::read_to_string(
            options
                .output_dir
                .join("generated/workers/filters/src/lib.rs"),
        )
        .unwrap();
        assert!(worker.contains("demo::filters::boot"));
        assert!(worker.contains("fission_bridge_alloc"));
        assert!(worker.contains("fission_worker_entry"));
        assert!(worker.contains("fission_worker_event"));
        assert!(worker.contains("fission_call_entry(ptr, len)"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn rejects_path_traversal_ids_and_source_injection_entries() {
        let root =
            std::env::temp_dir().join(format!("fission-artifacts-invalid-{}", std::process::id()));
        let app = FissionServerApp::new("Artifacts")
            .route_widget::<State, _>(
                "/",
                "Home",
                None,
                WebRouteMode::Server(ServerRenderPolicy::default()),
                Page,
            )
            .worker(
                "/",
                ProgressiveWorker::new("../escape", "/escape.wasm").entry("demo::filters::boot"),
            );
        let options = BrowserArtifactBuildOptions {
            project_dir: root.clone(),
            output_dir: root.join("target/fission/server"),
            package_name: "demo".into(),
            package_default_features: true,
            package_features: Vec::new(),
            release: false,
            compile: false,
        };
        assert!(BrowserArtifactBuild::from_app(&app, &options).is_err());

        let app = FissionServerApp::new("Artifacts")
            .route_widget::<State, _>(
                "/",
                "Home",
                None,
                WebRouteMode::Server(ServerRenderPolicy::default()),
                Page,
            )
            .worker(
                "/",
                ProgressiveWorker::new("filters", "/filters.wasm")
                    .entry("demo::filters::boot(); std::process::exit(1)"),
            );
        assert!(BrowserArtifactBuild::from_app(&app, &options).is_err());
    }

    #[test]
    fn finds_compiled_wasm_in_cargo_artifact_messages_without_assuming_target_dir() {
        let line = serde_json::json!({
            "reason": "compiler-artifact",
            "target": {
                "name": "fission_worker_filters",
            },
            "filenames": [
                "/custom/shared/target/wasm32-unknown-unknown/debug/fission_worker_filters.wasm",
            ],
        })
        .to_string();

        assert_eq!(
            compiled_wasm_from_cargo_message(&line, "fission_worker_filters"),
            Some(PathBuf::from(
                "/custom/shared/target/wasm32-unknown-unknown/debug/fission_worker_filters.wasm"
            ))
        );
        assert_eq!(
            compiled_wasm_from_cargo_message(&line, "fission_island_filters"),
            None
        );
    }
}
