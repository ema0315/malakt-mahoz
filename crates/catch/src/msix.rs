use std::io::{Cursor, Write};

use base64::Engine;
use sha2::{Digest, Sha256};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

pub const PACKAGE_NAME: &str = "ema0315.MalaktMahoz";
pub const PUBLISHER: &str = "CN=ema0315, OID.2.25.311729368913984317654407730594956997722=1";
pub const APPLICATION: &str = "App";
pub const BLOCK: usize = 65_536;
const LOGO: &str = "logo.png";

pub fn package_name(folder: &str) -> String {
    let digest = Sha256::digest(folder.to_lowercase().as_bytes());
    let hex: String = digest[..8].iter().map(|b| format!("{b:02x}")).collect();
    format!("{PACKAGE_NAME}.{hex}")
}

pub fn manifest(name: &str, exe: &str, display: &str) -> String {
    let display = escape(display);
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<Package xmlns="http://schemas.microsoft.com/appx/manifest/foundation/windows10" xmlns:uap="http://schemas.microsoft.com/appx/manifest/uap/windows10" xmlns:uap3="http://schemas.microsoft.com/appx/manifest/uap/windows10/3" xmlns:uap10="http://schemas.microsoft.com/appx/manifest/uap/windows10/10" xmlns:rescap="http://schemas.microsoft.com/appx/manifest/foundation/windows10/restrictedcapabilities" IgnorableNamespaces="uap uap3 uap10 rescap">
  <Identity Name="{name}" Publisher="{publisher}" Version="1.0.0.0" ProcessorArchitecture="neutral"/>
  <Properties>
    <DisplayName>{display}</DisplayName>
    <PublisherDisplayName>{display}</PublisherDisplayName>
    <Logo>{LOGO}</Logo>
    <uap10:AllowExternalContent>true</uap10:AllowExternalContent>
  </Properties>
  <Resources>
    <Resource Language="ja-jp"/>
  </Resources>
  <Dependencies>
    <TargetDeviceFamily Name="Windows.Desktop" MinVersion="10.0.19041.0" MaxVersionTested="10.0.26100.0"/>
  </Dependencies>
  <Capabilities>
    <rescap:Capability Name="runFullTrust"/>
    <uap3:Capability Name="userNotificationListener"/>
  </Capabilities>
  <Applications>
    <Application Id="{APPLICATION}" Executable="{exe}" uap10:TrustLevel="mediumIL" uap10:RuntimeBehavior="win32App">
      <uap:VisualElements AppListEntry="none" DisplayName="{display}" Description="{display}" BackgroundColor="transparent" Square150x150Logo="{LOGO}" Square44x44Logo="{LOGO}"/>
    </Application>
  </Applications>
</Package>
"#,
        name = escape(name),
        publisher = escape(PUBLISHER),
        exe = escape(exe),
    )
}

const CONTENT_TYPES: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="png" ContentType="image/png"/><Override PartName="/AppxManifest.xml" ContentType="application/vnd.ms-appx.manifest+xml"/><Override PartName="/AppxBlockMap.xml" ContentType="application/vnd.ms-appx.blockmap+xml"/></Types>"#;

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn options() -> SimpleFileOptions {
    SimpleFileOptions::default()
        .compression_method(CompressionMethod::Stored)
        .large_file(true)
}

pub fn local_header_size(name: &str) -> usize {
    30 + name.len() + 20
}

pub fn block_map(files: &[(&str, &[u8])]) -> String {
    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<BlockMap xmlns=\"http://schemas.microsoft.com/appx/2010/blockmap\" HashMethod=\"http://www.w3.org/2001/04/xmlenc#sha256\">",
    );
    for (name, bytes) in files {
        out.push_str(&format!(
            "<File Name=\"{}\" Size=\"{}\" LfhSize=\"{}\">",
            escape(name),
            bytes.len(),
            local_header_size(name)
        ));
        for block in bytes.chunks(BLOCK) {
            let hash = base64::engine::general_purpose::STANDARD.encode(Sha256::digest(block));
            out.push_str(&format!("<Block Hash=\"{hash}\"/>"));
        }
        out.push_str("</File>");
    }
    out.push_str("</BlockMap>");
    out
}

pub fn package(name: &str, exe: &str, display: &str, logo: &[u8]) -> Result<Vec<u8>, String> {
    let manifest = manifest(name, exe, display);
    let files: [(&str, &[u8]); 2] = [("AppxManifest.xml", manifest.as_bytes()), (LOGO, logo)];
    let map = block_map(&files);
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let fail = |e: &dyn std::fmt::Display| format!("登録用のパッケージを作れませんでした: {e}");
    for (name, bytes) in files.iter().copied().chain([
        ("AppxBlockMap.xml", map.as_bytes()),
        ("[Content_Types].xml", CONTENT_TYPES.as_bytes()),
    ]) {
        zip.start_file(name, options()).map_err(|e| fail(&e))?;
        zip.write_all(bytes).map_err(|e| fail(&e))?;
    }
    zip.finish().map(Cursor::into_inner).map_err(|e| fail(&e))
}
