use std::sync::Arc;
use std::time::Duration;

use gpui_kit::{Context, RenderImage};

use crate::browser::Page;
use crate::term::Terms;

pub const PREFIX: &str = "icon:";
pub const ICON_PX: u32 = 64;
const FETCH_TIME: Duration = Duration::from_secs(20);

pub const SCRIPT: &str = r#"(() => {
  if (window.top !== window) return;
  let sent = null;
  const sized = (link, size) =>
    (link.getAttribute("sizes") || "").toLowerCase().split(/\s+/).includes(size);
  const best = () => {
    const links = Array.from(document.querySelectorAll('link[rel~="icon" i][href]')).filter(
      (link) => !link.media || window.matchMedia(link.media).matches
    );
    const pick =
      links.find((link) => sized(link, "32x32")) ||
      links.find((link) => /svg/i.test(link.type || "") || sized(link, "any")) ||
      links.find((link) => sized(link, "16x16")) ||
      links[0];
    if (pick && pick.href) return pick.href;
    return /^https?:$/.test(location.protocol) ? location.origin + "/favicon.ico" : "";
  };
  const tell = () => {
    const href = best();
    if (!href || href === sent) return;
    sent = href;
    try { window.ipc.postMessage("icon:" + href); } catch (_) {}
  };
  const watch = () => {
    tell();
    const head = document.head || document.documentElement;
    if (!head) return;
    new MutationObserver(tell).observe(head, {
      childList: true,
      subtree: true,
      attributes: true,
      attributeFilter: ["href", "rel", "sizes", "media", "type"],
    });
  };
  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", watch, { once: true });
  } else {
    watch();
  }
  window.addEventListener("pageshow", (event) => {
    if (event.persisted) {
      sent = null;
      tell();
    }
  });
})();"#;

pub fn origin(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return None;
    }
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let host = &rest[..end];
    let host = host.rsplit('@').next().unwrap_or(host);
    (!host.is_empty()).then(|| format!("{}://{host}", scheme.to_ascii_lowercase()))
}

pub fn data_bytes(url: &str) -> Option<Result<Vec<u8>, String>> {
    let rest = url.strip_prefix("data:")?;
    let Some((meta, payload)) = rest.split_once(',') else {
        return Some(Err("data: の URL にカンマがありません".to_owned()));
    };
    let raw = unescape(payload);
    if meta.to_ascii_lowercase().ends_with(";base64") {
        use base64::Engine;
        let text: Vec<u8> = raw
            .into_iter()
            .filter(|b| !b.is_ascii_whitespace())
            .collect();
        return Some(
            base64::engine::general_purpose::STANDARD
                .decode(text)
                .map_err(|e| e.to_string()),
        );
    }
    Some(Ok(raw))
}

fn unescape(text: &str) -> Vec<u8> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let hex = bytes
            .get(at + 1..at + 3)
            .and_then(|pair| std::str::from_utf8(pair).ok())
            .and_then(|pair| u8::from_str_radix(pair, 16).ok());
        match (bytes[at], hex) {
            (b'%', Some(byte)) => {
                out.push(byte);
                at += 3;
            }
            (byte, _) => {
                out.push(byte);
                at += 1;
            }
        }
    }
    out
}

pub fn fetch(url: &str) -> Result<Vec<u8>, String> {
    if let Some(bytes) = data_bytes(url) {
        return bytes;
    }
    if !crate::browser::is_web(url) {
        return Err(format!("{url} は読める場所ではありません"));
    }
    let tls = ureq::tls::TlsConfig::builder()
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .build();
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .tls_config(tls)
        .timeout_global(Some(FETCH_TIME))
        .build()
        .into();
    let mut response = agent.get(url).call().map_err(|e| e.to_string())?;
    response.body_mut().read_to_vec().map_err(|e| e.to_string())
}

pub fn picture(bytes: &[u8]) -> Result<Arc<RenderImage>, String> {
    let png = crate::icons::shrink_to(bytes, ICON_PX)?;
    let mut pixels = image::load_from_memory_with_format(&png, image::ImageFormat::Png)
        .map_err(|e| e.to_string())?
        .into_rgba8();
    for pixel in pixels.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Ok(Arc::new(RenderImage::new(vec![image::Frame::new(pixels)])))
}

#[derive(Clone)]
pub enum Slot {
    Loading,
    Ready(Arc<RenderImage>),
    Missing,
}

impl Terms {
    pub fn favicon(&self, page: &Page) -> Option<Arc<RenderImage>> {
        match self.favicons.get(page.icon_url()?) {
            Some(Slot::Ready(image)) => Some(image.clone()),
            _ => None,
        }
    }

    pub fn favicon_wanted(&self, page: &Page) -> Option<String> {
        let url = page.icon_url()?;
        (!self.favicons.contains_key(url)).then(|| url.to_owned())
    }

    pub fn want_favicon(&mut self, url: String, cx: &mut Context<Self>) {
        if self.favicons.contains_key(&url) {
            return;
        }
        if let Some(bytes) = data_bytes(&url) {
            let slot = match bytes.and_then(|bytes| picture(&bytes)) {
                Ok(image) => Slot::Ready(image),
                Err(_) => Slot::Missing,
            };
            self.favicons.insert(url, slot);
            cx.notify();
            return;
        }
        self.favicons.insert(url.clone(), Slot::Loading);
        let (sender, receiver) = async_channel::bounded(1);
        let asked = url.clone();
        let started = std::thread::Builder::new()
            .name("favicon".into())
            .spawn(move || sender.send_blocking(fetch(&asked).and_then(|b| picture(&b))));
        if started.is_err() {
            self.favicons.insert(url, Slot::Missing);
            return;
        }
        cx.spawn(async move |this, cx| {
            let slot = match receiver.recv().await {
                Ok(Ok(image)) => Slot::Ready(image),
                Ok(Err(_)) | Err(_) => Slot::Missing,
            };
            this.update(cx, |this, cx| {
                this.favicons.insert(url, slot);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn favicon_again(&mut self, url: &str) {
        if matches!(self.favicons.get(url), Some(Slot::Missing)) {
            self.favicons.remove(url);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    fn png(size: u32) -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(size, size, image::Rgba([200, 40, 10, 255]))
            .write_to(&mut out, image::ImageFormat::Png)
            .unwrap();
        out.into_inner()
    }

    fn ico(size: u32) -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(size, size, image::Rgba([10, 40, 200, 255]))
            .write_to(&mut out, image::ImageFormat::Ico)
            .unwrap();
        out.into_inner()
    }

    #[test]
    fn the_origin_is_the_scheme_and_host_of_a_web_address() {
        assert_eq!(
            origin("https://q7xk2mvp.example/a/b?c=1#d").as_deref(),
            Some("https://q7xk2mvp.example")
        );
        assert_eq!(
            origin("HTTP://q7xk2mvp.example:8080").as_deref(),
            Some("http://q7xk2mvp.example:8080")
        );
        assert_eq!(origin("about:blank"), None);
        assert_eq!(origin("file:///w3n8c5rd/a.html"), None);
    }

    #[test]
    fn data_addresses_hold_their_bytes() {
        assert_eq!(
            data_bytes("data:image/svg+xml,%3Csvg%3E").unwrap().unwrap(),
            b"<svg>"
        );
        assert_eq!(
            data_bytes("data:image/png;base64,cTd4aw==")
                .unwrap()
                .unwrap(),
            b"q7xk"
        );
        assert!(data_bytes("https://q7xk2mvp.example/favicon.ico").is_none());
    }

    #[test]
    fn png_ico_and_svg_icons_become_pictures_no_larger_than_the_icon_size() {
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><rect width="16" height="16" fill="red"/></svg>"#;
        for (bytes, side) in [
            (png(16), 16),
            (png(256), ICON_PX),
            (ico(32), 32),
            (svg.to_vec(), ICON_PX),
        ] {
            let image = picture(&bytes).unwrap();
            let size = image.size(0);
            assert_eq!((size.width.0 as u32, size.height.0 as u32), (side, side));
        }
    }

    #[test]
    fn an_icon_is_read_from_its_web_address() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let body = png(16);
        let served = body.clone();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut asked = [0u8; 1024];
            let read = stream.read(&mut asked).unwrap();
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                served.len()
            );
            stream.write_all(head.as_bytes()).unwrap();
            stream.write_all(&served).unwrap();
            String::from_utf8_lossy(&asked[..read]).into_owned()
        });
        let got = fetch(&format!("http://127.0.0.1:{port}/favicon.ico")).unwrap();
        assert_eq!(got, body);
        assert!(server.join().unwrap().starts_with("GET /favicon.ico "));
        assert!(fetch("file:///w3n8c5rd/a.ico").is_err());
    }
}
