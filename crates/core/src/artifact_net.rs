use malakt_words::say;
use rusqlite::{params, OptionalExtension, Row};
use serde::{Deserialize, Serialize};

use crate::model::{new_id, now_ms};
use crate::{Error, Result, Store};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Host {
    pub artifact_id: String,
    pub origin: String,
    pub allowed: bool,
    pub cert_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cert {
    pub id: String,
    pub name: String,
    pub path: String,
    pub created_at: i64,
}

pub fn origin_of(url: &str) -> Option<String> {
    let url = url.trim();
    let (scheme, rest) = url.split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    let default_port = match scheme.as_str() {
        "https" => ":443",
        "http" => ":80",
        _ => return None,
    };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..end];
    let authority = authority.rsplit_once('@').map_or(authority, |(_, a)| a);
    let authority = authority.to_ascii_lowercase();
    let authority = authority.strip_suffix(default_port).unwrap_or(&authority);
    if authority.is_empty() || authority.starts_with(':') {
        return None;
    }
    Some(format!("{scheme}://{authority}"))
}

fn host_row(row: &Row) -> rusqlite::Result<Host> {
    Ok(Host {
        artifact_id: row.get(0)?,
        origin: row.get(1)?,
        allowed: row.get::<_, i64>(2)? != 0,
        cert_id: row.get(3)?,
    })
}

fn cert_row(row: &Row) -> rusqlite::Result<Cert> {
    Ok(Cert {
        id: row.get(0)?,
        name: row.get(1)?,
        path: row.get(2)?,
        created_at: row.get(3)?,
    })
}

fn clean_origin(origin: &str) -> Result<String> {
    origin_of(origin).ok_or_else(|| {
        Error::Invalid(say!(
            "{origin} は http か https の送り先ではありません",
            origin
        ))
    })
}

impl Store {
    pub fn artifact_hosts(&self) -> Result<Vec<Host>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT artifact_id, origin, allowed, cert_id FROM artifact_hosts \
             ORDER BY artifact_id, origin",
        )?;
        let rows = stmt.query_map([], host_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn artifact_host(&self, artifact: &str, origin: &str) -> Result<Option<Host>> {
        let origin = clean_origin(origin)?;
        Ok(self
            .conn
            .prepare_cached(
                "SELECT artifact_id, origin, allowed, cert_id FROM artifact_hosts \
                 WHERE artifact_id = ?1 COLLATE NOCASE AND origin = ?2",
            )?
            .query_row(params![artifact, origin], host_row)
            .optional()?)
    }

    pub fn set_artifact_host(
        &mut self,
        artifact: &str,
        origin: &str,
        allowed: bool,
        cert: Option<&str>,
    ) -> Result<Host> {
        let artifact_id = self.artifact(artifact)?.id;
        let origin = clean_origin(origin)?;
        let cert_id = match cert {
            Some(id) => Some(self.client_cert(id)?.id),
            None => None,
        };
        self.conn
            .prepare_cached(
                "INSERT INTO artifact_hosts(artifact_id, origin, allowed, cert_id) \
                 VALUES (?1, ?2, ?3, ?4) ON CONFLICT(artifact_id, origin) DO UPDATE SET \
                 allowed = excluded.allowed, cert_id = excluded.cert_id",
            )?
            .execute(params![artifact_id, origin, i64::from(allowed), cert_id])?;
        Ok(Host {
            artifact_id,
            origin,
            allowed,
            cert_id,
        })
    }

    pub fn forget_artifact_host(&mut self, artifact: &str, origin: &str) -> Result<()> {
        let origin = clean_origin(origin)?;
        self.conn.execute(
            "DELETE FROM artifact_hosts WHERE artifact_id = ?1 COLLATE NOCASE AND origin = ?2",
            params![artifact, origin],
        )?;
        Ok(())
    }

    pub fn client_certs(&self) -> Result<Vec<Cert>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, name, path, created_at FROM client_certs ORDER BY created_at, id",
        )?;
        let rows = stmt.query_map([], cert_row)?;
        let listed: Vec<_> = rows.collect::<rusqlite::Result<_>>()?;
        self.know(listed.iter().map(|one| (&one.id, &one.name)));
        Ok(listed)
    }

    pub fn client_cert(&self, id: &str) -> Result<Cert> {
        self.conn
            .prepare_cached("SELECT id, name, path, created_at FROM client_certs WHERE id = ?1")?
            .query_row(params![id], cert_row)
            .optional()?
            .ok_or_else(|| self.missing(id, say!("証明書"; "in")))
    }

    pub fn add_client_cert(&mut self, id: Option<&str>, name: &str, path: &str) -> Result<Cert> {
        let name = name.trim();
        let path = path.trim();
        if path.is_empty() {
            return Err(Error::Invalid(
                say!("証明書のファイルを選んでください").into(),
            ));
        }
        let cert = Cert {
            id: id.map_or_else(new_id, str::to_owned),
            name: if name.is_empty() { path } else { name }.to_owned(),
            path: path.to_owned(),
            created_at: now_ms(),
        };
        self.conn.execute(
            "INSERT INTO client_certs(id, name, path, created_at) VALUES (?1, ?2, ?3, ?4)",
            params![cert.id, cert.name, cert.path, cert.created_at],
        )?;
        Ok(cert)
    }

    pub fn remove_client_cert(&mut self, id: &str) -> Result<()> {
        let n = self
            .conn
            .execute("DELETE FROM client_certs WHERE id = ?1", params![id])?;
        if n == 0 {
            return Err(self.missing(id, say!("証明書"; "in")));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::artifact::Kind;

    fn store_with_artifact() -> (Store, String) {
        let mut store = Store::open_in_memory().unwrap();
        let id = store
            .create_artifact(None, "q7xk2mvp", Kind::Html, "<p>q7xk2mvp</p>")
            .unwrap()
            .id;
        (store, id)
    }

    #[test]
    fn an_origin_is_the_scheme_and_the_host_of_a_url() {
        assert_eq!(
            origin_of("https://Api.Q7xk2mvp.example/v1/a?b#c").as_deref(),
            Some("https://api.q7xk2mvp.example")
        );
        assert_eq!(
            origin_of("https://q7xk2mvp.example:443/a").as_deref(),
            Some("https://q7xk2mvp.example")
        );
        assert_eq!(
            origin_of("http://q7xk2mvp.example:8080").as_deref(),
            Some("http://q7xk2mvp.example:8080")
        );
        assert_eq!(
            origin_of("http://w8dz@127.0.0.1:80/a").as_deref(),
            Some("http://127.0.0.1")
        );
        assert_eq!(origin_of("artifact://aq7xk2mvp/"), None);
    }

    #[test]
    fn a_host_is_saved_and_read_back_with_its_certificate() {
        let (mut store, id) = store_with_artifact();
        let cert = store
            .add_client_cert(None, "w8dz.p12", "/q7xk2mvp/w8dz.p12")
            .unwrap();
        assert_eq!(store.client_certs().unwrap(), vec![cert.clone()]);
        let saved = store
            .set_artifact_host(
                &id.to_ascii_lowercase(),
                "https://q7xk2mvp.example/a",
                true,
                Some(&cert.id),
            )
            .unwrap();
        assert_eq!(saved.artifact_id, id);
        assert_eq!(saved.origin, "https://q7xk2mvp.example");
        assert_eq!(
            store
                .artifact_host(&id, "https://q7xk2mvp.example/b")
                .unwrap(),
            Some(saved.clone())
        );
        assert_eq!(store.artifact_hosts().unwrap(), vec![saved]);
        store
            .set_artifact_host(&id, "https://q7xk2mvp.example", false, None)
            .unwrap();
        let read = store
            .artifact_host(&id, "https://q7xk2mvp.example")
            .unwrap()
            .unwrap();
        assert!(!read.allowed);
        assert_eq!(read.cert_id, None);
    }

    #[test]
    fn a_host_of_one_artifact_is_not_one_of_another() {
        let (mut store, id) = store_with_artifact();
        let other = store
            .create_artifact(None, "w8dz", Kind::Html, "")
            .unwrap()
            .id;
        store
            .set_artifact_host(&id, "https://q7xk2mvp.example", true, None)
            .unwrap();
        assert_eq!(
            store
                .artifact_host(&other, "https://q7xk2mvp.example")
                .unwrap(),
            None
        );
    }

    #[test]
    fn forgetting_a_host_asks_again() {
        let (mut store, id) = store_with_artifact();
        store
            .set_artifact_host(&id, "https://q7xk2mvp.example", true, None)
            .unwrap();
        store
            .forget_artifact_host(&id, "https://q7xk2mvp.example")
            .unwrap();
        assert_eq!(
            store
                .artifact_host(&id, "https://q7xk2mvp.example")
                .unwrap(),
            None
        );
    }

    #[test]
    fn removing_a_certificate_keeps_the_host_without_it() {
        let (mut store, id) = store_with_artifact();
        let cert = store.add_client_cert(None, "", "/q7xk2mvp.p12").unwrap();
        assert_eq!(cert.name, "/q7xk2mvp.p12");
        store
            .set_artifact_host(&id, "https://q7xk2mvp.example", true, Some(&cert.id))
            .unwrap();
        store.remove_client_cert(&cert.id).unwrap();
        assert!(store.client_certs().unwrap().is_empty());
        let host = store
            .artifact_host(&id, "https://q7xk2mvp.example")
            .unwrap()
            .unwrap();
        assert!(host.allowed);
        assert_eq!(host.cert_id, None);
    }

    #[test]
    fn deleting_the_artifact_deletes_its_hosts() {
        let (mut store, id) = store_with_artifact();
        store
            .set_artifact_host(&id, "https://q7xk2mvp.example", true, None)
            .unwrap();
        store.delete_artifact(&id).unwrap();
        assert!(store.artifact_hosts().unwrap().is_empty());
    }
}
