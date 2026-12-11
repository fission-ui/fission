//! Structured diagnostics and telemetry for the Fission rendering pipeline.
//!
//! Provides a global, thread-safe diagnostics system that emits structured JSON
//! events covering every stage of the frame lifecycle. Configure via environment
//! variables ([`init_from_env()`]) or programmatically ([`init()`]).
//!
//! # Quick start
//!
//! ```rust,ignore
//! use fission_diagnostics::prelude::*;
//! init_from_env();
//! begin_frame(None);
//! emit(DiagCategory::Layout, DiagLevel::Debug, DiagEventKind::LayoutSummary {
//!     nodes: 100, dirty_count: 2, full_rebuild: false, duration_ns: 500_000,
//! });
//! end_frame(FrameStats::default());
//! ```

use once_cell::sync::OnceCell;
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fs::{File, OpenOptions};
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

// --------- Public Types ---------

/// Severity level for diagnostic events.
///
/// Ordered from most to least severe: `Error` > `Warn` > `Info` > `Debug` > `Trace`.
/// The [`allows()`](DiagLevel::allows) method checks if a given level passes the
/// configured minimum threshold.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "lowercase")]
pub enum DiagLevel {
    Error,
    Warn,
    Info,
    Debug,
    Trace,
}

impl DiagLevel {
    pub fn allows(self, level: DiagLevel) -> bool {
        use DiagLevel::*;
        let a = match self {
            Error => 0,
            Warn => 1,
            Info => 2,
            Debug => 3,
            Trace => 4,
        };
        let b = match level {
            Error => 0,
            Warn => 1,
            Info => 2,
            Debug => 3,
            Trace => 4,
        };
        b <= a
    }
}

/// Pipeline subsystem that a diagnostic event belongs to.
///
/// Used for category-based filtering. Enable specific categories via the
/// `FISSION_DIAG` environment variable (comma-separated, or `*` for all).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash, Ord, PartialOrd)]
#[serde(rename_all = "lowercase")]
pub enum DiagCategory {
    Frame,
    Diff,
    Layout,
    Paint,
    Raster,
    Input,
    Semantics,
    Animation,
    Media,
    Invariants,
    Test,
}

/// The top-level diagnostic event envelope.
///
/// Contains metadata (schema version, timestamp, frame number, category, level)
/// and the concrete event payload ([`DiagEventKind`]).
/// Serialized as a single JSON line (JSONL).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiagEvent {
    pub schema_version: u16, // v1 = 1
    pub timestamp_ns: u64,
    pub frame_no: u64,
    pub category: DiagCategory,
    pub level: DiagLevel,
    #[serde(flatten)]
    pub event: DiagEventKind,
}

/// The concrete payload for a diagnostic event.
///
/// Each variant covers a specific pipeline stage or cross-cutting concern.
/// Serialized with `#[serde(tag = "kind", content = "payload")]`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", content = "payload")]
pub enum DiagEventKind {
    FrameStart {
        root: Option<u128>,
    },
    FrameEnd {
        stats: FrameStats,
    },

    DiffSummary {
        nodes_total: u32,
        nodes_created: u32,
        nodes_removed: u32,
        nodes_changed: u32,
        dirty_layout: u32,
        dirty_paint: u32,
    },

    LayoutSummary {
        nodes: u32,
        dirty_count: u32,
        full_rebuild: bool,
        duration_ns: u64,
    },
    LayoutOverflow {
        node: u128,
        debug_name: String,
        parent: Option<u128>,
        parent_debug_name: Option<String>,
        parent_layout: Option<String>,
        text: bool,
        min_w: f32,
        max_w: Option<f32>,
        min_h: f32,
        max_h: Option<f32>,
        laid_out_w: f32,
        laid_out_h: f32,
        content_w: f32,
        content_h: f32,
    },

    PaintSummary {
        segments_reused: u32,
        segments_regenerated: u32,
        paint_ops_total: u32,
    },
    PaintNode {
        node: u128,
        note: Option<String>,
    },
    PaintNodeRect {
        node: u128,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        note: Option<String>,
    },

    NodeProps {
        node: u128,
        op_tag: String,
        flex_grow: f32,
        flex_shrink: f32,
        width: Option<f32>,
        height: Option<f32>,
    },

    RasterSummary {
        cache_hits: u32,
        cache_misses: u32,
        tiles_rasterized: u32,
    },
    ImageCacheSummary {
        renderer: String,
        entries: u64,
        weighted_bytes: u64,
        max_bytes: u64,
        pending: u64,
        hits: u64,
        misses: u64,
        loads_started: u64,
        loads_completed: u64,
        loads_failed: u64,
        evictions: u64,
        offscreen_skips: u64,
    },
    RendererSelected {
        active: String,
        requested: String,
        backend: Option<String>,
        adapter: Option<String>,
        fallback_reason: Option<String>,
        width: u32,
        height: u32,
        scale_factor: f64,
    },
    FramePerformance {
        renderer: String,
        total_ms: f64,
    },
    FrameStagePerformance {
        renderer: String,
        update_ms: f64,
        build_ms: f64,
        layout_ms: f64,
        post_layout_ms: f64,
        #[serde(default)]
        focus_reconcile_ms: f64,
        #[serde(default)]
        runtime_post_layout_ms: f64,
        #[serde(default)]
        scrollbar_update_ms: f64,
        #[serde(default)]
        accessibility_update_ms: f64,
        prepare_ms: f64,
        render_present_ms: f64,
        #[serde(default)]
        surface_acquire_ms: f64,
        #[serde(default)]
        surface_blit_ms: f64,
        #[serde(default)]
        surface_submit_ms: f64,
        #[serde(default)]
        screenshot_ms: f64,
        #[serde(default)]
        surface_present_ms: f64,
        #[serde(default)]
        software_render_ms: f64,
        #[serde(default)]
        software_scene_recording_ms: f64,
        #[serde(default)]
        software_rasterization_ms: f64,
        #[serde(default)]
        software_output_copy_ms: f64,
        #[serde(default)]
        software_upload_ms: f64,
        total_ms: f64,
        rebuilt: bool,
        nodes: u32,
        layout_updates: u32,
        paint_hits: u32,
        paint_misses: u32,
    },
    InputLatency {
        renderer: String,
        latency_ms: f64,
    },

    AnimationSummary {
        active_count: u32,
        started: u32,
        replaced: u32,
        ended: u32,
    },

    MediaSummary {
        video_nodes: u32,
        audio_nodes: u32,
        embeds_total: u32,
    },

    // Overlay/Portal + Anchor diagnostics (layout investigation helpers)
    PortalsComposed {
        portal_count: u32,
    },
    AnchorPlacement {
        widget: u128,
        node: u128,
        rect_x: f32,
        rect_y: f32,
        rect_w: f32,
        rect_h: f32,
        place_left: f32,
        place_top: f32,
        note: Option<String>,
    },

    InvariantViolation {
        kind: String,
        node: Option<u128>,
        details: String,
        dump_ref: Option<String>,
    },

    InputEvent {
        kind: String,
        target: Option<u128>,
        position: Option<(f32, f32)>,
    },
    /// An action reached its reducer but could not be dispatched.
    ///
    /// The serialized action payload is deliberately excluded because it may
    /// contain credentials or other application secrets.
    ActionDispatchFailed {
        action_id: u128,
        target: u128,
        failure_kind: String,
    },

    MediaEvent {
        kind: String,
        id: Option<u128>,
        duration_ms: Option<u64>,
        position_ms: Option<u64>,
    },

    // Text input auto-scroll diagnostics
    TextInputAutoScroll {
        scroll_id: u128,
        text_id: u128,
        text_len: u32,
        measured_w: f32,
        line_h: f32,
        viewport_x: f32,
        viewport_w: f32,
        content_w: f32,
        caret_abs_x: f32,
        offset_before: f32,
        offset_after: f32,
    },

    // General scrolling diagnostics
    ScrollExtent {
        node: u128,
        viewport_w: f32,
        viewport_h: f32,
        content_w: f32,
        content_h: f32,
        note: Option<String>,
    },
    ScrollUpdate {
        node: u128,
        axis: String,
        point_x: f32,
        point_y: f32,
        delta: f32,
        old_offset: f32,
        new_offset: f32,
        max_offset: f32,
        viewport_w: f32,
        viewport_h: f32,
        content_w: f32,
        content_h: f32,
    },
    ScrollPaintTranslate {
        node: u128,
        axis: String,
        offset: f32,
        translate_x: f32,
        translate_y: f32,
    },
    TextLayoutPerformance {
        text_len: u32,
        is_rich: bool,
        duration_ns: u64,
    },
}

/// Summary statistics for a completed frame, attached to [`DiagEventKind::FrameEnd`].
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct FrameStats {
    pub dirty_nodes: u32,
    pub layout_updates: u32,
    pub paint_misses: u32,
    pub paint_hits: u32,
    pub video_surfaces: u32,
}

/// Configuration for the diagnostics system.
///
/// Controls which categories and levels are emitted, the output sink, and
/// the sampling rate.
#[derive(Debug, Clone)]
pub struct DiagnosticsConfig {
    pub enabled_categories: BTreeSet<DiagCategory>,
    pub min_level: DiagLevel,
    pub sink: DiagSink,
    pub sampling: f32,
}

impl Default for DiagnosticsConfig {
    fn default() -> Self {
        Self {
            enabled_categories: BTreeSet::new(),
            min_level: DiagLevel::Error,
            sink: DiagSink::Stdout,
            sampling: 1.0,
        }
    }
}

// --------- Sinks ---------

/// Output destination for diagnostic events.
#[derive(Debug, Clone)]
pub enum DiagSink {
    Stdout,
    File(PathBuf),
    RingBuffer(usize),
    Disabled,
}

trait SinkImpl: Send + Sync {
    fn write(&self, event: &DiagEvent);
}

struct StdoutSinkImpl;
impl SinkImpl for StdoutSinkImpl {
    fn write(&self, event: &DiagEvent) {
        // JSONL for stable tooling integration
        if let Ok(line) = serde_json::to_string(event) {
            write_stdout(event.level, &line);
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn write_stdout(_level: DiagLevel, line: &str) {
    println!("{line}");
}

#[cfg(all(target_arch = "wasm32", feature = "web-console"))]
fn write_stdout(level: DiagLevel, line: &str) {
    let line = wasm_bindgen::JsValue::from_str(line);
    if matches!(level, DiagLevel::Error) {
        web_sys::console::error_1(&line);
    } else {
        web_sys::console::log_1(&line);
    }
}

#[cfg(all(target_arch = "wasm32", not(feature = "web-console")))]
fn write_stdout(_level: DiagLevel, _line: &str) {}

struct FileSinkImpl {
    file: RwLock<File>,
}
impl SinkImpl for FileSinkImpl {
    fn write(&self, event: &DiagEvent) {
        if let Ok(s) = serde_json::to_string(event) {
            let mut f = self.file.write();
            let _ = f.write_all(s.as_bytes());
            let _ = f.write_all(b"\n");
        }
    }
}

struct RingBufferSinkImpl {
    // very simple ring buffer of JSON strings for now
    buf: RwLock<Vec<String>>,
    cap: usize,
}
impl SinkImpl for RingBufferSinkImpl {
    fn write(&self, event: &DiagEvent) {
        if let Ok(s) = serde_json::to_string(event) {
            let mut w = self.buf.write();
            if w.len() >= self.cap {
                w.remove(0);
            }
            w.push(s);
        }
    }
}

// --------- Global Diagnostics ---------

struct DiagnosticsInner {
    config: DiagnosticsConfig,
    sink_impl: Box<dyn SinkImpl>,
    frame_no: AtomicU64,
    timestamp_ns: AtomicU64,
}

impl DiagnosticsInner {
    fn should_emit(&self, cat: &DiagCategory, level: DiagLevel) -> bool {
        if matches!(self.config.sink, DiagSink::Disabled) {
            return false;
        }
        if !self.config.enabled_categories.contains(cat) {
            return false;
        }
        self.config.min_level.allows(level)
    }
}

static DIAGNOSTICS: OnceCell<RwLock<DiagnosticsInner>> = OnceCell::new();

/// Initialize the diagnostics system from environment variables.
///
/// Reads `FISSION_DIAG` (categories), `FISSION_DIAG_LEVEL`, `FISSION_DIAG_SINK`,
/// and `FISSION_DIAG_SAMPLING`. See the crate-level documentation for details.
pub fn init_from_env() {
    // Categories
    let cats = std::env::var("FISSION_DIAG").unwrap_or_default();
    let enabled_categories: BTreeSet<DiagCategory> = cats
        .split(',')
        .filter_map(|s| match s.trim().to_lowercase().as_str() {
            "frame" => Some(DiagCategory::Frame),
            "diff" => Some(DiagCategory::Diff),
            "layout" => Some(DiagCategory::Layout),
            "paint" => Some(DiagCategory::Paint),
            "raster" => Some(DiagCategory::Raster),
            "input" => Some(DiagCategory::Input),
            "semantics" => Some(DiagCategory::Semantics),
            "animation" => Some(DiagCategory::Animation),
            "media" => Some(DiagCategory::Media),
            "invariants" => Some(DiagCategory::Invariants),
            "test" => Some(DiagCategory::Test),
            "*" => None, // handled below
            _ => None,
        })
        .collect();

    // Level
    let min_level = match std::env::var("FISSION_DIAG_LEVEL")
        .unwrap_or_default()
        .to_lowercase()
        .as_str()
    {
        "error" => DiagLevel::Error,
        "warn" => DiagLevel::Warn,
        "info" => DiagLevel::Info,
        "debug" => DiagLevel::Debug,
        "trace" => DiagLevel::Trace,
        _ => DiagLevel::Warn,
    };

    // Sink
    let sink_env = std::env::var("FISSION_DIAG_SINK").unwrap_or_default();
    let sink = if sink_env.starts_with("file:") {
        DiagSink::File(PathBuf::from(sink_env.trim_start_matches("file:")))
    } else if sink_env.starts_with("ipc:") {
        // Not implemented v1; fallback to stdout
        DiagSink::Stdout
    } else if sink_env == "stdout" || sink_env.is_empty() {
        DiagSink::Stdout
    } else {
        DiagSink::Disabled
    };

    let sampling = std::env::var("FISSION_DIAG_SAMPLING")
        .ok()
        .and_then(|s| s.parse::<f32>().ok())
        .unwrap_or(1.0);

    let mut cfg = DiagnosticsConfig {
        enabled_categories,
        min_level,
        sink,
        sampling,
    };

    // Handle wildcard * for categories (enable all)
    if cats.split(',').any(|s| s.trim() == "*") {
        cfg.enabled_categories = [
            DiagCategory::Frame,
            DiagCategory::Diff,
            DiagCategory::Layout,
            DiagCategory::Paint,
            DiagCategory::Raster,
            DiagCategory::Input,
            DiagCategory::Semantics,
            DiagCategory::Animation,
            DiagCategory::Media,
            DiagCategory::Invariants,
            DiagCategory::Test,
        ]
        .into_iter()
        .collect();
    }

    init(cfg);
}

/// Initialize the diagnostics system with the given configuration.
///
/// Can only be called once (uses `OnceCell`). Subsequent calls are silently ignored.
pub fn init(config: DiagnosticsConfig) {
    let sink_impl: Box<dyn SinkImpl> = match &config.sink {
        DiagSink::Stdout => Box::new(StdoutSinkImpl),
        DiagSink::File(path) => {
            let file = OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
                .unwrap();
            Box::new(FileSinkImpl {
                file: RwLock::new(file),
            })
        }
        DiagSink::RingBuffer(cap) => Box::new(RingBufferSinkImpl {
            buf: RwLock::new(Vec::with_capacity(*cap)),
            cap: *cap,
        }),
        DiagSink::Disabled => Box::new(StdoutSinkImpl), // won't be used
    };

    let inner = DiagnosticsInner {
        config,
        sink_impl,
        frame_no: AtomicU64::new(0),
        timestamp_ns: AtomicU64::new(0),
    };
    let _ = DIAGNOSTICS.set(RwLock::new(inner));
}

fn with_diag_mut<T>(f: impl FnOnce(&mut DiagnosticsInner) -> T) -> Option<T> {
    DIAGNOSTICS.get().map(|cell| {
        let mut guard = cell.write();
        f(&mut *guard)
    })
}

/// Mark the start of a new frame. Increments the frame counter and emits a
/// [`DiagEventKind::FrameStart`] event.
pub fn begin_frame(root: Option<u128>) {
    let _ = with_diag_mut(|d| {
        let ts = d.timestamp_ns.fetch_add(16666666, Ordering::Relaxed) + 1; // ~60fps increment
        let fno = d.frame_no.fetch_add(1, Ordering::Relaxed) + 1;
        let ev = DiagEvent {
            schema_version: 1,
            timestamp_ns: ts,
            frame_no: fno,
            category: DiagCategory::Frame,
            level: DiagLevel::Debug,
            event: DiagEventKind::FrameStart { root },
        };
        if d.should_emit(&ev.category, ev.level) {
            d.sink_impl.write(&ev);
        }
    });
}

/// Mark the end of the current frame, attaching the given [`FrameStats`].
pub fn end_frame(stats: FrameStats) {
    let _ = with_diag_mut(|d| {
        let ts = d.timestamp_ns.fetch_add(1, Ordering::Relaxed) + 1;
        let fno = d.frame_no.load(Ordering::Relaxed);
        let ev = DiagEvent {
            schema_version: 1,
            timestamp_ns: ts,
            frame_no: fno,
            category: DiagCategory::Frame,
            level: DiagLevel::Debug,
            event: DiagEventKind::FrameEnd { stats },
        };
        if d.should_emit(&ev.category, ev.level) {
            d.sink_impl.write(&ev);
        }
    });
}

/// Emit a diagnostic event if the given category and level pass the current filter.
///
/// This is the primary entry point for all diagnostic events. The event is
/// automatically timestamped and tagged with the current frame number.
pub fn emit(category: DiagCategory, level: DiagLevel, event: DiagEventKind) {
    let _ = with_diag_mut(|d| {
        if !d.should_emit(&category, level) {
            return;
        }
        let ts = d.timestamp_ns.fetch_add(1, Ordering::Relaxed) + 1;
        let fno = d.frame_no.load(Ordering::Relaxed);
        let ev = DiagEvent {
            schema_version: 1,
            timestamp_ns: ts,
            frame_no: fno,
            category,
            level,
            event,
        };
        d.sink_impl.write(&ev);
    });
}

/// Convenience re-exports for common diagnostic operations.
pub mod prelude {
    pub use super::{
        begin_frame, emit, end_frame, init_from_env, DiagCategory, DiagEventKind, DiagLevel,
        FrameStats,
    };
}

// --------- Snapshot Provider (v1 minimal) ---------

/// The type of snapshot that a [`SnapshotProvider`] can produce.
#[derive(Debug, Clone, Copy)]
pub enum SnapshotKind {
    Layout,
}

/// A serialized snapshot blob containing JSON data.
#[derive(Debug, Clone)]
pub struct SnapshotBlob {
    pub kind: SnapshotKind,
    pub json: String,
}

/// Trait for components that can produce a JSON snapshot of their internal state.
pub trait SnapshotProvider {
    fn snapshot(&self, kind: SnapshotKind) -> Option<SnapshotBlob>;
}

#[cfg(test)]
mod tests {
    use super::DiagEventKind;

    #[test]
    fn renderer_selected_diagnostic_serializes_renderer_identity() {
        let event = DiagEventKind::RendererSelected {
            active: "webgpu-vello".to_string(),
            requested: "auto".to_string(),
            backend: Some("BrowserWebGpu".to_string()),
            adapter: Some("Chrome".to_string()),
            fallback_reason: None,
            width: 1280,
            height: 720,
            scale_factor: 2.0,
        };
        let json = serde_json::to_string(&event).expect("serialize renderer diagnostic");
        assert!(json.contains("RendererSelected"));
        assert!(json.contains("webgpu-vello"));
        assert!(json.contains("BrowserWebGpu"));
    }

    #[test]
    fn action_dispatch_failure_diagnostic_contains_no_action_payload_or_raw_error() {
        let event = DiagEventKind::ActionDispatchFailed {
            action_id: 42,
            target: 7,
            failure_kind: "action_deserialization".to_string(),
        };
        let json = serde_json::to_string(&event).expect("serialize action failure diagnostic");
        let value: serde_json::Value =
            serde_json::from_str(&json).expect("parse action failure diagnostic");
        let fields = value
            .get("payload")
            .and_then(serde_json::Value::as_object)
            .expect("diagnostic event payload object");

        assert!(json.contains("ActionDispatchFailed"));
        assert!(json.contains("action_deserialization"));
        assert_eq!(fields.len(), 3);
        assert!(fields.contains_key("action_id"));
        assert!(fields.contains_key("target"));
        assert!(fields.contains_key("failure_kind"));
        assert!(!fields.contains_key("action_payload"));
        assert!(!json.contains("error"));
        assert!(!json.contains("credential-value"));
    }

    #[test]
    fn older_frame_stage_events_default_new_breakdown_fields() {
        let value = serde_json::json!({
            "kind": "FrameStagePerformance",
            "payload": {
                "renderer": "native-software-upload",
                "update_ms": 1.0,
                "build_ms": 2.0,
                "layout_ms": 3.0,
                "post_layout_ms": 4.0,
                "prepare_ms": 5.0,
                "render_present_ms": 6.0,
                "total_ms": 12.0,
                "rebuilt": true,
                "nodes": 13,
                "layout_updates": 14,
                "paint_hits": 15,
                "paint_misses": 16
            }
        });

        let event: DiagEventKind =
            serde_json::from_value(value).expect("deserialize older frame event");
        let DiagEventKind::FrameStagePerformance {
            focus_reconcile_ms,
            runtime_post_layout_ms,
            scrollbar_update_ms,
            accessibility_update_ms,
            surface_acquire_ms,
            surface_blit_ms,
            surface_submit_ms,
            screenshot_ms,
            surface_present_ms,
            software_render_ms,
            software_scene_recording_ms,
            software_rasterization_ms,
            software_output_copy_ms,
            software_upload_ms,
            ..
        } = event
        else {
            panic!("expected frame stage event");
        };

        assert_eq!(focus_reconcile_ms, 0.0);
        assert_eq!(runtime_post_layout_ms, 0.0);
        assert_eq!(scrollbar_update_ms, 0.0);
        assert_eq!(accessibility_update_ms, 0.0);
        assert_eq!(surface_acquire_ms, 0.0);
        assert_eq!(surface_blit_ms, 0.0);
        assert_eq!(surface_submit_ms, 0.0);
        assert_eq!(screenshot_ms, 0.0);
        assert_eq!(surface_present_ms, 0.0);
        assert_eq!(software_render_ms, 0.0);
        assert_eq!(software_scene_recording_ms, 0.0);
        assert_eq!(software_rasterization_ms, 0.0);
        assert_eq!(software_output_copy_ms, 0.0);
        assert_eq!(software_upload_ms, 0.0);
    }
}
