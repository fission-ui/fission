use fission::prelude::*;
use serde::{de::DeserializeOwned, Deserialize, Serialize};

pub(crate) const PATH: &str = "/products/travel-tripod";
pub(crate) const GALLERY_ID: &str = "product-gallery";
pub(crate) const PURCHASE_ID: &str = "product-purchase";
pub(crate) const INVENTORY: u32 = 8;
pub(crate) const PHOTO_COUNT: usize = 6;
#[cfg(feature = "server")]
pub(crate) const UNIT_PRICE: u32 = 8_999;
pub(crate) const COURIER_FEE: u32 = 1_599;

pub(crate) fn amount(minor: u32) -> String {
    format!("{}.{:02} PLN", minor / 100, minor % 100)
}

pub(crate) fn photo_url(index: usize) -> String {
    format!("/demo/photos/{index}.svg")
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct PhotoPage {
    pub(crate) start: usize,
    pub(crate) photos: Vec<String>,
}

impl PhotoPage {
    pub(crate) fn at(start: usize) -> Self {
        let end = start.saturating_add(3).min(PHOTO_COUNT);
        Self {
            start,
            photos: (start..end).map(photo_url).collect(),
        }
    }
}

pub(crate) struct PhotoJob;
impl JobSpec for PhotoJob {
    const NAME: &'static str = "storefront.photos";
    type Request = usize;
    type Ok = PhotoPage;
    type Err = String;
}
pub(crate) const PHOTOS: JobRef<PhotoJob> = JobRef::new(PhotoJob::NAME);

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Delivery {
    #[default]
    Pickup,
    Courier,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct QuoteRequest {
    pub(crate) quantity: u32,
    pub(crate) delivery: Delivery,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Quote {
    pub(crate) total_minor: u32,
    pub(crate) request: QuoteRequest,
}

impl Quote {
    #[cfg(feature = "server")]
    pub(crate) fn calculate(request: QuoteRequest) -> Option<Self> {
        if !(1..=INVENTORY).contains(&request.quantity) {
            return None;
        }
        let fee = match request.delivery {
            Delivery::Pickup => 0,
            Delivery::Courier => COURIER_FEE,
        };
        Some(Self {
            total_minor: request.quantity * UNIT_PRICE + fee,
            request,
        })
    }
}

pub(crate) struct QuoteJob;
impl JobSpec for QuoteJob {
    const NAME: &'static str = "storefront.quote";
    type Request = QuoteRequest;
    type Ok = Quote;
    type Err = String;
}
pub(crate) const QUOTE: JobRef<QuoteJob> = JobRef::new(QuoteJob::NAME);

pub(crate) fn seed<T: DeserializeOwned>(input: &str) -> Option<T> {
    let input = serde_json::from_str::<serde_json::Value>(input).ok()?;
    serde_json::from_value(input.get("props")?.clone()).ok()
}

#[cfg(target_arch = "wasm32")]
pub(crate) async fn request_json<T: DeserializeOwned>(
    path: &str,
    body: Option<QuoteRequest>,
    ctx: JobCtx,
) -> Result<T, String> {
    use futures_util::future::{select, Either};
    let origin = web_sys::window()
        .and_then(|window| window.location().origin().ok())
        .ok_or("Missing browser origin")?;
    let client = reqwest::Client::new();
    let url = format!("{origin}{path}");
    let request = match body {
        Some(body) => client.post(url).json(&body),
        None => client.get(url),
    };
    let response = async move { request.send().await?.error_for_status()?.json().await };
    // Dropping the in-flight reqwest future aborts the browser fetch. The
    // shared host also discards a completion that races with cancellation.
    match select(Box::pin(response), Box::pin(ctx.cancelled())).await {
        Either::Left((result, _)) => result.map_err(|error| error.to_string()),
        Either::Right(_) => Err("Cancelled".to_owned()),
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) async fn request_json<T: DeserializeOwned>(
    _: &str,
    _: Option<QuoteRequest>,
    _: JobCtx,
) -> Result<T, String> {
    Err("This preview uses the browser island transport".to_owned())
}
