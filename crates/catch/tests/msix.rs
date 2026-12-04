use malakt_catch::msix;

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
fn the_publisher_is_a_plain_subject_name() {
    assert!(msix::PUBLISHER.starts_with("CN="));
    assert!(!msix::PUBLISHER.contains("OID."));
    assert_eq!(msix::MANIFEST, "AppxManifest.xml");
    let manifest = msix::manifest("y3bm", "q7xk2mvp.exe", "r4tn");
    assert!(manifest.contains(&format!(r#"<Logo>{}</Logo>"#, msix::LOGO)));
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
