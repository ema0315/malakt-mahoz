use ureq::tls::RootCerts;

#[cfg(not(target_os = "android"))]
pub fn server_roots() -> RootCerts {
    RootCerts::PlatformVerifier
}

#[cfg(target_os = "android")]
pub fn server_roots() -> RootCerts {
    use std::os::unix::fs::MetadataExt;
    use std::path::{Path, PathBuf};
    let updated = Path::new("/apex/com.android.conscrypt/cacerts");
    let system = match updated.is_dir() {
        true => updated,
        false => Path::new("/system/etc/security/cacerts"),
    };
    let user = std::fs::metadata("/proc/self").map_or(0, |own| own.uid() / 100_000);
    let own = PathBuf::from(format!("/data/misc/user/{user}"));
    let certs = trusted(
        system,
        &own.join("cacerts-added"),
        &own.join("cacerts-removed"),
    );
    match certs.is_empty() {
        true => RootCerts::WebPki,
        false => RootCerts::new_with_certs(&certs),
    }
}

#[cfg(any(target_os = "android", test))]
fn trusted(
    system: &std::path::Path,
    added: &std::path::Path,
    removed: &std::path::Path,
) -> Vec<ureq::tls::Certificate<'static>> {
    use ureq::tls::Certificate;
    let files = |folder: &std::path::Path| {
        let files = std::fs::read_dir(folder).into_iter().flatten().flatten();
        files.map(|file| file.path()).collect::<Vec<_>>()
    };
    let kept = files(system).into_iter().filter(|file| {
        file.file_name()
            .is_some_and(|name| !removed.join(name).exists())
    });
    kept.chain(files(added))
        .filter_map(|file| std::fs::read(file).ok())
        .filter_map(|data| match data.first() {
            Some(0x30) => Some(Certificate::from_der(&data).to_owned()),
            _ => Certificate::from_pem(&data).ok(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::Engine;
    use std::fs;

    #[test]
    fn android_trusts_the_system_and_the_added_certificates_but_not_the_removed_ones() {
        let dir = tempfile::tempdir().unwrap();
        let [system, added, removed] = ["k3vn8rtc", "y9fz3wqd", "h4wq8n1z"].map(|name| {
            let folder = dir.path().join(name);
            fs::create_dir(&folder).unwrap();
            folder
        });
        let der = |last: u8| vec![0x30, 1, last];
        let pem = |last: u8| {
            let text = base64::engine::general_purpose::STANDARD.encode(der(last));
            format!("-----BEGIN CERTIFICATE-----\n{text}\n-----END CERTIFICATE-----\nq7xk2mvp\n")
        };
        fs::write(system.join("a.0"), pem(1)).unwrap();
        fs::write(system.join("b.0"), pem(2)).unwrap();
        fs::write(removed.join("b.0"), der(2)).unwrap();
        fs::write(added.join("c.0"), der(3)).unwrap();
        let certs = trusted(&system, &added, &removed);
        let found: Vec<&[u8]> = certs.iter().map(|cert| cert.der()).collect();
        assert_eq!(found, [der(1), der(3)]);
    }
}
