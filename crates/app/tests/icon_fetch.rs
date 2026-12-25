use std::io::{Read, Write};

use malakt_mahoz::favicon::fetch;

fn png(size: u32) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(size, size, image::Rgba([200, 40, 10, 255]))
        .write_to(&mut out, image::ImageFormat::Png)
        .unwrap();
    out.into_inner()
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
