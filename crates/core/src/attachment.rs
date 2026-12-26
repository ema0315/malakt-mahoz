use malakt_words::say;
use std::io::{Cursor, Read, Seek, SeekFrom, Write};
use std::path::Path;

use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;
use flate2::Compression;
use rusqlite::{params, Connection, OptionalExtension, Row};
use sha2::{Digest, Sha256};

use crate::model::*;
use crate::text::normalize_line;
use crate::{Error, Result, Store};

const COLUMNS: &str = "id, task_id, author_id, name, size, hash, created_at";

pub fn hash_of(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

pub fn clean_name(name: &str) -> String {
    let name = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let name: String = normalize_line(name)
        .chars()
        .filter(|c| !c.is_control())
        .collect();
    let name = name.trim().trim_matches('.').trim();
    if name.is_empty() {
        "file".to_owned()
    } else {
        name.to_owned()
    }
}

fn attachment_in(conn: &Connection, id: &str) -> Result<Attachment> {
    let sql = format!("SELECT {COLUMNS} FROM attachments WHERE id = ?1");
    conn.prepare_cached(&sql)?
        .query_row(params![id], from_row)
        .optional()?
        .ok_or_else(|| Error::NotFound(say!("添付"; "in").into()))
}

fn blob_in(conn: &Connection, hash: &str) -> Result<Vec<u8>> {
    let (size, compressed, data): (i64, bool, Vec<u8>) = conn
        .prepare_cached("SELECT size, compressed, data FROM blobs WHERE hash = ?1")?
        .query_row(params![hash], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .optional()?
        .ok_or_else(|| Error::NotFound(say!("添付の中身").into()))?;
    unpack(size, compressed, data)
        .ok_or_else(|| Error::Invalid(say!("添付の中身が壊れています").into()))
}

pub(crate) fn unpack(size: i64, compressed: bool, data: Vec<u8>) -> Option<Vec<u8>> {
    if !compressed {
        return Some(data);
    }
    let mut out = Vec::with_capacity(size as usize);
    DeflateDecoder::new(data.as_slice())
        .take(size as u64 + 1)
        .read_to_end(&mut out)
        .ok()?;
    (out.len() as i64 == size).then_some(out)
}

pub fn read_from(path: &Path, id: &str) -> Result<(Attachment, Vec<u8>)> {
    let conn = Connection::open_with_flags(
        path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    let attachment = attachment_in(&conn, id)?;
    let data = blob_in(&conn, &attachment.hash)?;
    Ok((attachment, data))
}

fn from_row(r: &Row<'_>) -> rusqlite::Result<Attachment> {
    Ok(Attachment {
        id: r.get(0)?,
        task_id: r.get(1)?,
        author_id: r.get(2)?,
        name: r.get(3)?,
        size: r.get::<_, i64>(4)? as u64,
        hash: r.get(5)?,
        created_at: r.get(6)?,
    })
}

pub(crate) fn put_blob(conn: &Connection, hash: &str, bytes: &[u8]) -> Result<()> {
    let exists: bool = conn
        .prepare_cached("SELECT EXISTS(SELECT 1 FROM blobs WHERE hash = ?1)")?
        .query_row(params![hash], |r| r.get(0))?;
    if exists {
        return Ok(());
    }
    let packed = pack(bytes)?;
    let (compressed, data) = match &packed {
        Some(packed) => (true, packed.as_slice()),
        None => (false, bytes),
    };
    write_blob(conn, hash, bytes.len() as u64, compressed, data)
}

pub(crate) fn pack(bytes: &[u8]) -> Result<Option<Vec<u8>>> {
    let mut encoder = DeflateEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(bytes)?;
    let packed = encoder.finish()?;
    Ok((packed.len() * 10 < bytes.len() * 9).then_some(packed))
}

fn write_blob(
    conn: &Connection,
    hash: &str,
    size: u64,
    compressed: bool,
    data: &[u8],
) -> Result<()> {
    conn.prepare_cached(
        "INSERT INTO blobs(hash, size, compressed, data) VALUES (?1, ?2, ?3, ?4) \
         ON CONFLICT(hash) DO NOTHING",
    )?
    .execute(params![hash, size as i64, compressed, data])?;
    Ok(())
}

pub(crate) fn put_upload(conn: &Connection, upload: &Upload) -> Result<()> {
    write_blob(
        conn,
        &upload.hash,
        upload.size,
        upload.compressed,
        &upload.data,
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Upload {
    pub name: String,
    pub size: u64,
    pub hash: String,
    compressed: bool,
    data: Vec<u8>,
}

impl Upload {
    pub fn from_bytes(name: &str, bytes: Vec<u8>) -> Result<Self> {
        Self::from_bytes_within(name, bytes, MAX_ATTACHMENT_BYTES)
    }

    pub fn from_path(path: &Path) -> Result<Self> {
        Self::from_path_within(path, MAX_ATTACHMENT_BYTES)
    }

    fn from_bytes_within(name: &str, bytes: Vec<u8>, limit: u64) -> Result<Self> {
        if bytes.len() as u64 > limit {
            let size = bytes.len() as u64;
            let (name, zipped) = zipped(name, bytes.as_slice(), size, limit)?;
            return Self::packed(name, zipped);
        }
        Self::packed(clean_name(name), bytes)
    }

    fn from_path_within(path: &Path, limit: u64) -> Result<Self> {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let file = std::fs::File::open(path)?;
        let size = file.metadata()?.len();
        if size > limit {
            let (name, zipped) = zipped(&name, std::io::BufReader::new(file), size, limit)?;
            return Self::packed(name, zipped);
        }
        let mut bytes = Vec::with_capacity(size as usize);
        file.take(limit + 1).read_to_end(&mut bytes)?;
        Self::from_bytes_within(&name, bytes, limit)
    }

    fn packed(name: String, bytes: Vec<u8>) -> Result<Self> {
        let hash = hash_of(&bytes);
        let size = bytes.len() as u64;
        Ok(match pack(&bytes)? {
            Some(data) => Upload {
                name,
                size,
                hash,
                compressed: true,
                data,
            },
            None => Upload {
                name,
                size,
                hash,
                compressed: false,
                data: bytes,
            },
        })
    }
}

fn too_big_even_zipped(limit: u64) -> Error {
    Error::Invalid(say!(
        "zip に圧縮しても {limit} を超えるため添付できません",
        limit = crate::view::format_bytes(limit)
    ))
}

fn zipped(name: &str, mut source: impl Read, size: u64, limit: u64) -> Result<(String, Vec<u8>)> {
    let inner = clean_name(name);
    let over = std::rc::Rc::new(std::cell::Cell::new(false));
    let mut zip = zip::ZipWriter::new(Capped {
        out: Cursor::new(Vec::new()),
        over: over.clone(),
        limit,
    });
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .large_file(size >= u32::MAX as u64);
    zip.start_file(inner.as_str(), options)?;
    let mut chunk = vec![0u8; 1024 * 1024];
    loop {
        let n = source.read(&mut chunk)?;
        if n == 0 {
            break;
        }
        zip.write_all(&chunk[..n])?;
        if over.get() {
            break;
        }
    }
    let capped = zip.finish()?;
    if over.get() || capped.out.get_ref().len() as u64 > limit {
        return Err(too_big_even_zipped(limit));
    }
    Ok((format!("{inner}.zip"), capped.out.into_inner()))
}

struct Capped {
    out: Cursor<Vec<u8>>,
    over: std::rc::Rc<std::cell::Cell<bool>>,
    limit: u64,
}

impl Write for Capped {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if self.over.get() || self.out.position() + buf.len() as u64 > self.limit {
            self.over.set(true);
            return Ok(buf.len());
        }
        self.out.write(buf)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.out.flush()
    }
}

impl Seek for Capped {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        self.out.seek(pos)
    }
}

pub(crate) fn insert(conn: &Connection, a: &Attachment) -> rusqlite::Result<usize> {
    conn.prepare_cached(
        "INSERT INTO attachments(id, task_id, author_id, name, size, hash, created_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) \
         ON CONFLICT(id) DO UPDATE SET name = excluded.name, author_id = excluded.author_id",
    )?
    .execute(params![
        a.id,
        a.task_id,
        a.author_id,
        a.name,
        a.size as i64,
        a.hash,
        a.created_at
    ])
}

impl Store {
    pub fn add_attachment(
        &mut self,
        task_id: &str,
        author_id: Option<&str>,
        name: &str,
        bytes: &[u8],
    ) -> Result<Attachment> {
        let upload = Upload::from_bytes(name, bytes.to_vec())?;
        self.add_upload(task_id, author_id, &upload)
    }

    pub fn add_upload(
        &mut self,
        task_id: &str,
        author_id: Option<&str>,
        upload: &Upload,
    ) -> Result<Attachment> {
        self.add_upload_with_id(task_id, author_id, upload, new_id(), now_ms())
    }

    pub(crate) fn add_upload_with_id(
        &mut self,
        task_id: &str,
        author_id: Option<&str>,
        upload: &Upload,
        id: Id,
        created_at: i64,
    ) -> Result<Attachment> {
        self.task(task_id)?;
        let attachment = Attachment {
            id,
            task_id: task_id.to_owned(),
            author_id: author_id.map(str::to_owned),
            name: clean_name(&upload.name),
            size: upload.size,
            hash: upload.hash.clone(),
            created_at,
        };
        let tx = crate::store::writing(&mut self.conn)?;
        put_upload(&tx, upload)?;
        insert(&tx, &attachment)?;
        tx.commit()?;
        Ok(attachment)
    }

    pub fn attachments(&self, task_id: &str) -> Result<Vec<Attachment>> {
        let sql =
            format!("SELECT {COLUMNS} FROM attachments WHERE task_id = ?1 ORDER BY created_at, id");
        let mut stmt = self.conn.prepare_cached(&sql)?;
        let rows = stmt.query_map(params![task_id], from_row)?;
        let listed: Vec<_> = rows.collect::<rusqlite::Result<_>>()?;
        self.know(listed.iter().map(|one| (&one.id, &one.name)));
        Ok(listed)
    }

    pub fn attachment(&self, id: &str) -> Result<Attachment> {
        attachment_in(&self.conn, id).map_err(|error| match error {
            Error::NotFound(_) => self.missing(id, say!("添付"; "in")),
            error => error,
        })
    }

    pub fn attachment_data(&self, id: &str) -> Result<Vec<u8>> {
        let attachment = self.attachment(id)?;
        self.blob(&attachment.hash)
    }

    pub(crate) fn blob(&self, hash: &str) -> Result<Vec<u8>> {
        blob_in(&self.conn, hash)
    }

    pub fn delete_attachment(&mut self, id: &str) -> Result<()> {
        let n = self
            .conn
            .execute("DELETE FROM attachments WHERE id = ?1", params![id])?;
        if n == 0 {
            return Err(self.missing(id, say!("添付"; "in")));
        }
        Ok(())
    }

    pub(crate) fn all_attachments(&self) -> Result<Vec<Attachment>> {
        let sql = format!("SELECT {COLUMNS} FROM attachments ORDER BY id");
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map([], from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub(crate) fn blob_bytes(&self) -> Result<u64> {
        Ok(self.conn.query_row(
            "SELECT COALESCE(SUM(LENGTH(data)), 0) FROM blobs",
            [],
            |r| r.get::<_, i64>(0),
        )? as u64)
    }
}

#[cfg(test)]
mod tests {
    use super::{clean_name, hash_of, Upload};
    use crate::model::*;
    use crate::{Error, Store};
    use std::io::Read;

    fn setup() -> (Store, Task) {
        let mut s = Store::open_in_memory().unwrap();
        let task = s
            .create_task(None, &TaskDraft::titled("だ無いどこで"))
            .unwrap();
        (s, task)
    }

    fn noise(len: usize) -> Vec<u8> {
        let mut x: u32 = 0x1234_5678;
        (0..len)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                (x >> 24) as u8
            })
            .collect()
    }

    #[test]
    fn names_are_reduced_to_a_safe_file_name() {
        assert_eq!(clean_name("C:\\Users\\me\\だかフワ.pdf"), "だかフワ.pdf");
        assert_eq!(clean_name("../../etc/passwd"), "passwd");
        assert_eq!(clean_name(" メモ\u{0007}.txt "), "メモ.txt");
        assert_eq!(clean_name(".."), "file");
        assert_eq!(clean_name(""), "file");
    }

    #[test]
    fn hash_is_sha256_hex() {
        assert_eq!(
            hash_of(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn add_list_read_and_delete() {
        let (mut s, task) = setup();
        let text = "うのは。".repeat(1000).into_bytes();
        let a = s
            .add_attachment(&task.id, None, "dir/うのは.txt", &text)
            .unwrap();
        assert_eq!(a.name, "うのは.txt");
        assert_eq!(a.size, text.len() as u64);
        assert!(!a.is_image());
        let image = noise(4096);
        let b = s
            .add_attachment(&task.id, None, "写真.PNG", &image)
            .unwrap();
        assert!(b.is_image());
        assert_eq!(s.attachments(&task.id).unwrap(), [a.clone(), b.clone()]);
        assert_eq!(s.attachment_data(&a.id).unwrap(), text);
        assert_eq!(s.attachment_data(&b.id).unwrap(), image);
        s.delete_attachment(&a.id).unwrap();
        assert_eq!(s.attachments(&task.id).unwrap(), [b]);
        assert!(matches!(
            s.delete_attachment(&a.id),
            Err(Error::NotFound(_))
        ));
        assert!(matches!(s.attachment_data(&a.id), Err(Error::NotFound(_))));
    }

    #[test]
    fn a_read_only_connection_reads_the_file_and_its_content() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("q7xk2mvp.db");
        let mut s = Store::open(&path).unwrap();
        let task = s
            .create_task(None, &TaskDraft::titled("だ無いどこで"))
            .unwrap();
        let text = "吾輩は猫である。\n".repeat(2000).into_bytes();
        let a = s
            .add_attachment(&task.id, None, "名前はまだ無い.txt", &text)
            .unwrap();
        let (read, data) = super::read_from(&path, &a.id).unwrap();
        assert_eq!(read, a);
        assert_eq!(data, text);
        assert!(matches!(
            super::read_from(&path, "q7xk2mvp"),
            Err(Error::NotFound(_))
        ));
    }

    #[test]
    fn compressible_files_take_less_space() {
        let (mut s, task) = setup();
        let text = "別段恐ろしいとも\n".repeat(20_000).into_bytes();
        s.add_attachment(&task.id, None, "log.txt", &text).unwrap();
        let stored = s.blob_bytes().unwrap();
        assert!(stored * 20 < text.len() as u64, "{stored} / {}", text.len());
        let image = noise(100_000);
        s.add_attachment(&task.id, None, "photo.jpg", &image)
            .unwrap();
        assert_eq!(s.blob_bytes().unwrap(), stored + image.len() as u64);
    }

    #[test]
    fn same_content_is_stored_once() {
        let (mut s, task) = setup();
        let other = s.create_task(None, &TaskDraft::titled("安")).unwrap();
        let bytes = noise(50_000);
        let a = s.add_attachment(&task.id, None, "a.bin", &bytes).unwrap();
        let once = s.blob_bytes().unwrap();
        let b = s.add_attachment(&task.id, None, "b.bin", &bytes).unwrap();
        let c = s.add_attachment(&other.id, None, "c.bin", &bytes).unwrap();
        assert_eq!(a.hash, c.hash);
        assert_eq!(s.blob_bytes().unwrap(), once);
        s.delete_attachment(&a.id).unwrap();
        s.delete_attachment(&b.id).unwrap();
        assert_eq!(s.blob_bytes().unwrap(), once);
        assert_eq!(s.attachment_data(&c.id).unwrap(), bytes);
        s.delete_attachment(&c.id).unwrap();
        assert_eq!(s.blob_bytes().unwrap(), 0);
    }

    #[test]
    fn deleting_the_task_or_workspace_frees_the_content() {
        let (mut s, task) = setup();
        s.add_attachment(&task.id, None, "a.bin", &noise(10_000))
            .unwrap();
        let ws = s.create_workspace(None, "イベント").unwrap();
        let inside = s
            .create_task(Some(&ws.id), &TaskDraft::titled("中"))
            .unwrap();
        s.add_attachment(&inside.id, None, "b.bin", &noise(20_000))
            .unwrap();
        assert_eq!(s.blob_bytes().unwrap(), 30_000);
        s.delete_task(&task.id).unwrap();
        assert_eq!(s.blob_bytes().unwrap(), 20_000);
        s.delete_workspace(&ws.id).unwrap();
        assert_eq!(s.blob_bytes().unwrap(), 0);
    }

    #[test]
    fn a_big_file_is_zipped_and_any_number_of_files_is_kept() {
        let (mut s, task) = setup();
        let limit = MAX_ATTACHMENT_BYTES as usize;
        let big = vec![0u8; limit + 1];
        let zipped = s.add_attachment(&task.id, None, "big.bin", &big).unwrap();
        assert_eq!(zipped.name, "big.bin.zip");
        let at_limit = s
            .add_attachment(&task.id, None, "ok.bin", &big[..limit])
            .unwrap();
        assert_eq!(at_limit.name, "ok.bin");
        assert_eq!(at_limit.size, MAX_ATTACHMENT_BYTES);
        let empty = s.add_attachment(&task.id, None, "empty.txt", b"").unwrap();
        assert_eq!(s.attachment_data(&empty.id).unwrap(), b"");
        for i in 3..520 {
            s.add_attachment(&task.id, None, &format!("{i}.txt"), b"x")
                .unwrap();
        }
        assert_eq!(s.attachments(&task.id).unwrap().len(), 520);
        assert!(matches!(
            s.add_attachment("に載", None, "a.txt", b"x"),
            Err(Error::NotFound(_))
        ));
    }

    fn unzipped(bytes: Vec<u8>) -> (String, Vec<u8>) {
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        assert_eq!(archive.len(), 1);
        let mut entry = archive.by_index(0).unwrap();
        let name = entry.name().to_owned();
        let mut inside = Vec::new();
        entry.read_to_end(&mut inside).unwrap();
        (name, inside)
    }

    #[test]
    fn files_over_the_limit_are_attached_as_zip() {
        let (mut s, task) = setup();
        let text = "q7xk2mvp\n".repeat(LIMIT as usize / 8);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("k3vz9q.log");
        std::fs::write(&path, &text).unwrap();
        let upload = Upload::from_path_within(&path, LIMIT).unwrap();
        assert_eq!(upload.name, "k3vz9q.log.zip");
        let a = s.add_upload(&task.id, None, &upload).unwrap();
        assert_eq!(a.name, "k3vz9q.log.zip");
        assert!(a.size < LIMIT / 10, "{}", a.size);
        let (name, inside) = unzipped(s.attachment_data(&a.id).unwrap());
        assert_eq!(name, "k3vz9q.log");
        assert_eq!(inside, text.as_bytes());
    }

    const LIMIT: u64 = 100_000;

    #[test]
    fn files_up_to_the_limit_are_attached_as_they_are() {
        let (mut s, task) = setup();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("m2xq7v.bin");
        let bytes = noise(LIMIT as usize);
        std::fs::write(&path, &bytes).unwrap();
        let upload = Upload::from_path_within(&path, LIMIT).unwrap();
        let a = s.add_upload(&task.id, None, &upload).unwrap();
        assert_eq!(a.name, "m2xq7v.bin");
        assert_eq!(a.size, LIMIT);
        assert_eq!(s.attachment_data(&a.id).unwrap(), bytes);
    }

    #[test]
    fn files_still_over_the_limit_after_zip_are_not_attached() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("p8wd3n.mp4");
        let bytes = noise(LIMIT as usize + 1);
        std::fs::write(&path, &bytes).unwrap();
        let refused = super::too_big_even_zipped(LIMIT).to_string();
        let error = Upload::from_path_within(&path, LIMIT).unwrap_err();
        assert_eq!(error.to_string(), refused);
        let error = Upload::from_bytes_within("p8wd3n.mp4", bytes, LIMIT).unwrap_err();
        assert_eq!(error.to_string(), refused);
        assert!(super::too_big_even_zipped(MAX_ATTACHMENT_BYTES)
            .to_string()
            .ends_with("zip に圧縮しても 100.0 MB を超えるため添付できません"));
    }

    fn rewrite(zip: &[u8], f: impl Fn(&str, Vec<u8>) -> Option<Vec<u8>>) -> Vec<u8> {
        use std::io::{Cursor, Read, Write};
        let mut input = zip::ZipArchive::new(Cursor::new(zip)).unwrap();
        let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for i in 0..input.len() {
            let mut entry = input.by_index(i).unwrap();
            let name = entry.name().to_owned();
            let mut bytes = Vec::new();
            entry.read_to_end(&mut bytes).unwrap();
            if let Some(bytes) = f(&name, bytes) {
                out.start_file(name, zip::write::SimpleFileOptions::default())
                    .unwrap();
                out.write_all(&bytes).unwrap();
            }
        }
        out.finish().unwrap().into_inner()
    }

    fn exported(s: &Store) -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        crate::archive::export(s, &mut out).unwrap();
        out.into_inner()
    }

    #[test]
    fn export_and_import_carry_the_files() {
        let (mut s, task) = setup();
        let text = "うのは。".repeat(500).into_bytes();
        let image = noise(30_000);
        let a = s
            .add_attachment(&task.id, None, "うのは.txt", &text)
            .unwrap();
        let b = s
            .add_attachment(&task.id, None, "写真.png", &image)
            .unwrap();
        s.add_attachment(&task.id, None, "とも思わな.png", &image)
            .unwrap();
        let zip = exported(&s);
        let names: Vec<String> = {
            let z = zip::ZipArchive::new(std::io::Cursor::new(&zip)).unwrap();
            z.file_names()
                .filter(|n| n.starts_with("files/"))
                .map(str::to_owned)
                .collect()
        };
        assert_eq!(names.len(), 2);
        assert!(names.iter().all(|n| n.is_ascii()));

        let mut other = Store::open_in_memory().unwrap();
        let manifest = crate::archive::import(&mut other, std::io::Cursor::new(&zip)).unwrap();
        assert_eq!(manifest.counts.attachments, 3);
        assert_eq!(
            other.attachments(&task.id).unwrap(),
            s.attachments(&task.id).unwrap()
        );
        assert_eq!(other.attachment_data(&a.id).unwrap(), text);
        assert_eq!(other.attachment_data(&b.id).unwrap(), image);
        crate::archive::import(&mut other, std::io::Cursor::new(&zip)).unwrap();
        assert_eq!(other.attachments(&task.id).unwrap().len(), 3);
        assert_eq!(other.blob_bytes().unwrap(), s.blob_bytes().unwrap());
    }

    #[test]
    fn import_rejects_broken_or_missing_files_and_changes_nothing() {
        let (mut s, task) = setup();
        s.add_attachment(&task.id, None, "a.bin", &noise(1000))
            .unwrap();
        let zip = exported(&s);
        let broken = rewrite(&zip, |name, mut bytes| {
            if name.starts_with("files/") {
                bytes[0] ^= 1;
            }
            Some(bytes)
        });
        let missing = rewrite(&zip, |name, bytes| {
            (!name.starts_with("files/")).then_some(bytes)
        });
        for bad in [broken, missing] {
            let mut other = Store::open_in_memory().unwrap();
            let result = crate::archive::import(&mut other, std::io::Cursor::new(&bad));
            assert!(matches!(result, Err(Error::Invalid(_))), "{result:?}");
            assert!(other.task(&task.id).is_err());
            assert_eq!(other.blob_bytes().unwrap(), 0);
        }
        let hash = s.attachments(&task.id).unwrap()[0].hash.clone();
        let evil = rewrite(&zip, |name, bytes| {
            if name == "data/attachments.json" {
                let text = String::from_utf8(bytes).unwrap();
                Some(text.replace(&hash, "../../manifest.json").into_bytes())
            } else {
                Some(bytes)
            }
        });
        let mut other = Store::open_in_memory().unwrap();
        assert!(matches!(
            crate::archive::import(&mut other, std::io::Cursor::new(&evil)),
            Err(Error::Invalid(_))
        ));
    }

    #[test]
    fn exports_made_before_attachments_still_import() {
        let (s, task) = setup();
        let old = rewrite(&exported(&s), |name, bytes| match name {
            "data/attachments.json" => None,
            "manifest.json" => {
                let mut v: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
                v["counts"].as_object_mut().unwrap().remove("attachments");
                Some(serde_json::to_vec(&v).unwrap())
            }
            _ => Some(bytes),
        });
        let mut other = Store::open_in_memory().unwrap();
        let manifest = crate::archive::import(&mut other, std::io::Cursor::new(&old)).unwrap();
        assert_eq!(manifest.counts.attachments, 0);
        assert!(other.task(&task.id).is_ok());
    }

    #[test]
    fn 一割以上縮むときだけ圧縮して置く() {
        let (mut s, task) = setup();
        let half = noise(3000);
        let mut bytes = half.clone();
        bytes.extend_from_slice(&half);
        let a = s
            .add_attachment(&task.id, None, "捕え.bin", &bytes)
            .unwrap();
        assert!(s.blob_bytes().unwrap() < bytes.len() as u64 * 9 / 10);
        assert_eq!(s.attachment_data(&a.id).unwrap(), bytes);
    }

    #[test]
    fn 記録より大きく膨らむ中身は壊れているとして読まない() {
        let (mut s, task) = setup();
        let text = "うのは。".repeat(1000).into_bytes();
        let a = s.add_attachment(&task.id, None, "a.txt", &text).unwrap();
        s.conn
            .execute("UPDATE blobs SET size = size - 1", [])
            .unwrap();
        assert!(matches!(s.attachment_data(&a.id), Err(Error::Invalid(_))));
    }
}
