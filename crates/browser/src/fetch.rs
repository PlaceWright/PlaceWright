//! The pack loader's one function, over the page's `fetch`.

use placewright_pack::{Answer, Fetch, FetchError, Reply, Span};
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{Headers, Request, RequestInit, Response};

/// Fetches with the page's `fetch`. A location is a URL, relative to the page or not.
pub struct PageFetch;

impl Fetch for PageFetch {
    fn fetch(&mut self, location: &str, span: Option<Span>, reply: Reply) {
        let location = location.to_owned();
        wasm_bindgen_futures::spawn_local(async move {
            reply.send(get(&location, span, false).await);
        });
    }

    fn fetch_again(&mut self, location: &str, span: Option<Span>, reply: Reply) {
        let location = location.to_owned();
        wasm_bindgen_futures::spawn_local(async move {
            reply.send(get(&location, span, true).await);
        });
    }
}

fn failed(error: JsValue) -> FetchError {
    FetchError::Failed(
        error
            .as_string()
            .or_else(|| {
                error
                    .dyn_ref::<js_sys::Error>()
                    .map(|error| String::from(error.message()))
            })
            .unwrap_or_else(|| format!("{error:?}")),
    )
}

async fn get(location: &str, span: Option<Span>, afresh: bool) -> Answer {
    let window = web_sys::window().ok_or_else(|| FetchError::Failed("no window".to_owned()))?;
    let init = RequestInit::new();
    init.set_method("GET");
    if afresh {
        // The browser's cache can be what hangs, and then every fetch of this URL that so
        // much as writes to it hangs too.
        init.set_cache(web_sys::RequestCache::NoStore);
    }
    if let Some(span) = span {
        let headers = Headers::new().map_err(failed)?;
        let range = match span {
            Span::At { start, len } => format!("bytes={start}-{}", start + len.max(1) - 1),
            Span::Last { len } => format!("bytes=-{len}"),
        };
        headers.set("Range", &range).map_err(failed)?;
        init.set_headers_headers(&headers);
    }
    let request = Request::new_with_str_and_init(location, &init).map_err(failed)?;
    let response: Response = JsFuture::from(window.fetch_with_request(&request))
        .await
        .map_err(failed)?
        .dyn_into()
        .map_err(failed)?;
    match response.status() {
        200 | 206 => {}
        404 | 410 => return Err(FetchError::NotFound),
        status => return Err(FetchError::Status(status)),
    }
    let length: Option<u64> = response
        .headers()
        .get("Content-Length")
        .ok()
        .flatten()
        .and_then(|value| value.parse().ok());
    let body = JsFuture::from(response.array_buffer().map_err(failed)?)
        .await
        .map_err(failed)?;
    let bytes = js_sys::Uint8Array::new(&body).to_vec();
    match length {
        Some(length) if (bytes.len() as u64) < length => Err(FetchError::Truncated {
            expected: length,
            got: bytes.len() as u64,
        }),
        _ => Ok(bytes),
    }
}
