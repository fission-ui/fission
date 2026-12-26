use crate::motion_support::{slot_id, SLOT_SURFACE};
use fission_core::authoring::{IrBuilder, LowerWidget, LoweringContext};
use fission_core::ui::SemanticsRegion;
use fission_core::{Widget, WidgetId};
use fission_ir::Role;
use fission_ir::{EmbedKind, LayoutOp, Op};
use serde::{Deserialize, Serialize};

const IMPLICIT_WEB_VIEW_ID_SALT: u32 = 0x5745_4256;

/// Embeds a web document inside a graphical Fission application.
///
/// Native shells register a platform web view, while Web lowers the same
/// contract to an iframe. Static site, SSR, and Terminal builds do not provide
/// an interactive embedded browser surface.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WebView {
    /// Stable identity used to retain and update the platform-owned surface.
    pub id: WidgetId,
    /// Absolute or application-supported URL loaded by the embedded browser.
    pub url: String,
    /// Optional user-agent override where the platform web-view API supports it.
    pub user_agent: Option<String>,
    /// Accessible name describing the embedded document.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Optional logical width; surrounding constraints apply when absent.
    pub width: Option<f32>,
    /// Optional logical height; surrounding constraints apply when absent.
    pub height: Option<f32>,
}

impl Default for WebView {
    fn default() -> Self {
        Self::new(WidgetId::from_u128(0), "")
    }
}

impl WebView {
    /// Creates a Web view with stable identity and the document URL to load.
    pub fn new(id: WidgetId, url: impl Into<String>) -> Self {
        Self {
            id,
            url: url.into(),
            user_agent: None,
            label: None,
            width: None,
            height: None,
        }
    }
}

impl From<WebView> for Widget {
    fn from(mut component: WebView) -> Self {
        let (ctx, _) = fission_core::build::current::<()>();
        // A Compose scope identifies the wrapper, not the native browser
        // registered by WebView::new. Allocate only for the default sentinel.
        if component.id.as_u128() == 0 {
            if let Some(id) =
                fission_core::build::next_implicit_widget_id(IMPLICIT_WEB_VIEW_ID_SALT)
            {
                component.id = id;
            }
        }
        let this = &component;

        ctx.register_web_view(fission_core::registry::WebRegistration {
            node_id: this.id,
            url: this.url.clone(),
            user_agent: this.user_agent.clone(),
        });

        // An embedded document is opaque to the host's accessibility tree, so
        // it has to carry a name saying what it contains. Falls back to the URL
        // rather than announcing an unnamed frame.
        SemanticsRegion::new(fission_core::authoring::custom_widget(
            "WebView",
            WebViewLowerer {
                id: this.id,
                url: this.url.clone(),
                width: this.width,
                height: this.height,
            },
        ))
        .id(this.id)
        .role(Role::Group)
        .label(this.label.clone().unwrap_or_else(|| this.url.clone()))
        .into()
    }
}

#[derive(Debug)]
struct WebViewLowerer {
    id: WidgetId,
    url: String,
    width: Option<f32>,
    height: Option<f32>,
}

impl LowerWidget for WebViewLowerer {
    fn lower_dyn(&self, cx: &mut LoweringContext) -> WidgetId {
        // The semantics wrapper can already own the public ID. Only the IR
        // node needs a distinct slot; the host still addresses the original ID.
        let id = cx.widget_node_id(slot_id(self.id, SLOT_SURFACE));

        let builder = IrBuilder::new(
            id,
            Op::Layout(LayoutOp::Embed {
                kind: EmbedKind::Web,
                widget_id: self.id,
                width: self.width,
                height: self.height,
            }),
        );

        builder.build(cx)
    }

    fn stable_key(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.id.hash(&mut h);
        self.url.hash(&mut h);
        h.finish()
    }
}
