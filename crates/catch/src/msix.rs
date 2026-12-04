use sha2::{Digest, Sha256};

pub const PACKAGE_NAME: &str = "ema0315.MalaktMahoz";
pub const PUBLISHER: &str = "CN=ema0315";
pub const APPLICATION: &str = "App";
pub const MANIFEST: &str = "AppxManifest.xml";
pub const LOGO: &str = "logo.png";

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

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
