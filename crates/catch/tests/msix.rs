use std::io::{Cursor, Read};

use malakt_catch::msix;

fn entries(bytes: &[u8]) -> Vec<(String, Vec<u8>, u64)> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    (0..zip.len())
        .map(|i| {
            let mut file = zip.by_index(i).unwrap();
            let lfh = file.data_start() - file.header_start();
            let mut data = Vec::new();
            file.read_to_end(&mut data).unwrap();
            (file.name().to_owned(), data, lfh)
        })
        .collect()
}

#[test]
fn the_package_holds_the_manifest_the_logo_the_block_map_and_the_types_in_order() {
    let bytes = msix::package("y3bm", "q7xk2mvp.exe", "r4tn", b"w8dz").unwrap();
    let names: Vec<String> = entries(&bytes).into_iter().map(|e| e.0).collect();
    assert_eq!(
        names,
        [
            "AppxManifest.xml",
            "logo.png",
            "AppxBlockMap.xml",
            "[Content_Types].xml"
        ]
    );
}

#[test]
fn the_block_map_matches_the_bytes_and_headers_in_the_package() {
    let logo = vec![7u8; msix::BLOCK + 10];
    let bytes = msix::package("y3bm", "q7xk2mvp.exe", "r4tn", &logo).unwrap();
    let all = entries(&bytes);
    let manifest = &all[0].1;
    assert_eq!(all[1].1, logo);
    for (name, _, lfh) in &all {
        assert_eq!(*lfh as usize, msix::local_header_size(name), "{name}");
    }
    let expected = msix::block_map(&[("AppxManifest.xml", manifest), ("logo.png", &logo)]);
    assert_eq!(String::from_utf8(all[2].1.clone()).unwrap(), expected);
    assert_eq!(expected.matches("<Block ").count(), 3);
}

#[test]
fn the_manifest_names_the_program_and_asks_to_read_notifications() {
    let manifest = msix::manifest("y3bm", "q7xk2mvp.exe", "r4tn & w8dz");
    assert!(manifest.contains(r#"Executable="q7xk2mvp.exe""#));
    assert!(manifest.contains("<DisplayName>r4tn &amp; w8dz</DisplayName>"));
    assert!(manifest.contains(r#"<uap3:Capability Name="userNotificationListener"/>"#));
    assert!(manifest.contains(r#"<Identity Name="y3bm""#));
    assert!(manifest.contains(r#"<Application Id="App""#));
    assert!(manifest.contains(&format!(r#"Publisher="{}""#, msix::PUBLISHER)));
}

#[test]
fn an_unsigned_package_names_the_unsigned_publisher() {
    assert!(msix::PUBLISHER.ends_with(", OID.2.25.311729368913984317654407730594956997722=1"));
    assert!(msix::PUBLISHER.starts_with("CN="));
}

#[test]
fn each_folder_gets_its_own_package_name() {
    let one = msix::package_name(r"C:\q7xk2mvp\r4tn");
    assert_eq!(one, msix::package_name(r"c:\Q7XK2MVP\R4TN"));
    assert_ne!(one, msix::package_name(r"C:\q7xk2mvp\w8dz"));
    let hash = one
        .strip_prefix(&format!("{}.", msix::PACKAGE_NAME))
        .unwrap();
    assert_eq!(hash.len(), 16);
    assert!(hash.chars().all(|c| c.is_ascii_hexdigit()));
    assert!(one.len() <= 50);
}

#[test]
fn markup_in_a_notification_is_read_as_plain_text() {
    assert_eq!(
        malakt_catch::plain("<b>q7xk</b> &amp; <a href=\"r4tn\">w8dz</a> &lt;3"),
        "q7xk & w8dz <3"
    );
    assert!(malakt_catch::own(" R4TN ", &["r4tn".to_owned()]));
    assert!(!malakt_catch::own("w8dz", &["r4tn".to_owned()]));
}
