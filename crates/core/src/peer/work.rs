use super::{invalid, optional, Change, Fields, Packet, TASK};
use crate::{
    artifact::{Composition, Kind, Patch},
    attachment::Upload,
    repeat::Rule,
    Error, NewComment, Result, Store, Task, TaskDraft,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use malakt_words::{say, tell};
use std::collections::BTreeMap;

const COMMENT: &str = "comment";
const FILE: &str = "attachment";
const DOCUMENT: &str = "artifact";

pub(super) const TASK_FIELDS: &[&str] = &[
    "title",
    "description",
    "status",
    "due",
    "workspace",
    "start",
    "priority",
    "percent",
    "parent_task",
    "links",
    "categories",
    "urls",
    "estimate",
    "time_basis",
    "repeat",
];

pub(super) fn schema(kind: &str) -> Result<&'static [&'static str]> {
    match kind {
        COMMENT => Ok(&[
            "comment",
            "task_ref",
            "posted",
            "comment_type",
            "pinned",
            "resolved",
        ]),
        FILE => Ok(&["filename", "task_ref", "posted", "bytes"]),
        DOCUMENT => Ok(&["title", "task_ref", "format", "body", "assets"]),
        _ => Err(invalid()),
    }
}

type Add<'a> = dyn FnMut(&str, String, Vec<String>) -> Result<()> + 'a;
type Entry<'a> = (&'a str, &'a str, &'a Fields, bool);

pub(super) fn collect_task(s: &Store, mut t: Task, add: &mut Add<'_>) -> Result<()> {
    let id = t.id;
    t.linked_workspace_ids.sort();
    let repeat = s.repeat(&id)?.map(|v| v.rule);
    add(
        TASK,
        id.clone(),
        vec![
            t.title,
            t.description,
            t.status.as_str().into(),
            t.due.unwrap_or_default(),
            t.workspace_id.unwrap_or_default(),
            t.start.unwrap_or_default(),
            t.priority.to_string(),
            t.percent.to_string(),
            t.parent_id.unwrap_or_default(),
            serde_json::to_string(&t.linked_workspace_ids)?,
            serde_json::to_string(&t.categories)?,
            serde_json::to_string(&t.urls)?,
            serde_json::to_string(&t.estimate)?,
            serde_json::to_string(&t.time_basis)?,
            serde_json::to_string(&repeat)?,
        ],
    )?;
    for v in s.comments(&id)? {
        add(
            COMMENT,
            v.id,
            vec![
                v.body,
                id.clone(),
                v.created_at.to_string(),
                serde_json::to_string(&(v.status, v.review, v.anchor, v.reply_to))?,
                v.pinned.to_string(),
                v.resolved_at.is_some().to_string(),
            ],
        )?;
    }
    for a in s.attachments(&id)? {
        check_size(a.size)?;
        let data = STANDARD.encode(s.attachment_data(&a.id)?);
        add(
            FILE,
            a.id,
            vec![a.name, id.clone(), a.created_at.to_string(), data],
        )?;
    }
    Ok(())
}

fn check_size(size: u64) -> Result<()> {
    if size > 48 * 1024 * 1024 {
        return Err(Error::Invalid(
            say!("同期できる容量を超えました。タスクだけを同期するか、ZIP を使ってください").into(),
        ));
    }
    Ok(())
}

pub(super) fn documents(s: &Store, add: &mut Add<'_>) -> Result<()> {
    for item in s.artifacts()? {
        let a = s.artifact(&item.id)?;
        let mut assets = BTreeMap::new();
        let mut total = 0;
        for f in s.artifact_files(&item.id)? {
            total += f.size as u64;
            check_size(total)?;
            assets.insert(
                f.path.clone(),
                STANDARD.encode(s.artifact_file(&item.id, &f.path)?),
            );
        }
        add(
            DOCUMENT,
            item.id,
            vec![
                a.title,
                a.task_id.unwrap_or_default(),
                a.kind.as_str().to_owned(),
                a.body,
                serde_json::to_string(&assets)?,
            ],
        )?;
    }
    Ok(())
}

fn summary(packet: &Packet, field: &str, value: &str) -> Result<String> {
    let title = |kind: &str, id: &str, field: &str| -> Result<String> {
        Ok(packet
            .rows
            .get(&format!("{kind}.{id}"))
            .and_then(|r| r.get(field))
            .ok_or_else(invalid)?
            .value
            .clone())
    };
    if value.is_empty() {
        return Ok(String::new());
    }
    Ok(match field {
        "task_ref" | "parent_task" => title(TASK, value, "title")?,
        "links" => serde_json::from_str::<Vec<String>>(value)?
            .iter()
            .map(|id| title("workspace", id, "name"))
            .collect::<Result<Vec<_>>>()?
            .join(tell("、")),
        "bytes" => {
            let data = STANDARD.decode(value).map_err(|_| invalid())?;
            format!(
                "{}　{}",
                say!("{n} バイト", n = data.len()),
                &crate::attachment::hash_of(&data)[..12]
            )
        }
        "assets" => serde_json::from_str::<BTreeMap<String, String>>(value)?
            .iter()
            .map(|(k, v)| format!("{k}　{}", &crate::attachment::hash_of(v.as_bytes())[..12]))
            .collect::<Vec<_>>()
            .join(tell("、")),
        _ => value.into(),
    })
}

pub(super) fn describe(change: &mut Change, before: &Packet, after: &Packet) -> Result<()> {
    if matches!(
        change.field.as_str(),
        "task_ref" | "parent_task" | "links" | "bytes" | "assets"
    ) {
        change.before = summary(before, &change.field, &change.before)?;
        change.after = summary(after, &change.field, &change.after)?;
    }
    Ok(())
}

pub(super) fn fill(t: &mut TaskDraft, row: &Fields) -> Result<()> {
    t.priority = row["priority"].value.parse().map_err(|_| invalid())?;
    t.percent = row["percent"].value.parse().map_err(|_| invalid())?;
    t.start = optional(&row["start"].value).map(str::to_owned);
    t.categories = serde_json::from_str(&row["categories"].value)?;
    t.urls = serde_json::from_str(&row["urls"].value)?;
    t.estimate = serde_json::from_str(&row["estimate"].value)?;
    t.time_basis = serde_json::from_str(&row["time_basis"].value)?;
    Ok(())
}

fn relations(s: &mut Store, id: &str, row: &Fields) -> Result<()> {
    let t = s.task(id)?;
    let parent = optional(&row["parent_task"].value);
    if t.parent_id.as_deref() != parent {
        let mut draft = TaskDraft::from(&t);
        draft.parent_id = parent.map(str::to_owned);
        s.update_task(id, &draft)?;
    }
    let links: Vec<String> = serde_json::from_str(&row["links"].value)?;
    if t.workspace_id.is_none() && !links.is_empty() {
        return Err(invalid());
    }
    for ws in &links {
        if t.workspace_id.as_ref() == Some(ws) {
            return Err(invalid());
        }
        if !t.linked_workspace_ids.contains(ws) {
            s.link_task(id, ws)?;
        }
    }
    for ws in &t.linked_workspace_ids {
        if !links.contains(ws) {
            s.unlink_task(id, ws)?;
        }
    }
    let rule: Option<Rule> = serde_json::from_str(&row["repeat"].value)?;
    if s.repeat(id)?.map(|v| v.rule) != rule {
        s.set_repeat(id, rule.as_ref(), &crate::view::now())?;
    }
    Ok(())
}

fn attachment(s: &mut Store, id: &str, row: &Fields, exists: bool) -> Result<()> {
    if exists {
        return Err(Error::Invalid(
            say!("同じ識別子の添付が異なります。同期を中止しました").into(),
        ));
    }
    let bytes = STANDARD
        .decode(&row["bytes"].value)
        .map_err(|_| invalid())?;
    let upload = Upload::from_bytes(&row["filename"].value, bytes)?;
    let time = row["posted"].value.parse().map_err(|_| invalid())?;
    s.add_upload_with_id(&row["task_ref"].value, None, &upload, id.to_owned(), time)?;
    Ok(())
}

fn comments(s: &mut Store, entries: &[Entry<'_>]) -> Result<()> {
    let mut done = vec![];
    let mut pending = vec![];
    for &(_, id, row, exists) in entries.iter().filter(|e| e.0 == COMMENT) {
        let task = &row["task_ref"].value;
        let (status, review, anchor, reply_to) = serde_json::from_str(&row["comment_type"].value)?;
        let time = row["posted"].value.parse().map_err(|_| invalid())?;
        let new = NewComment {
            body: row["comment"].value.clone(),
            status,
            review,
            anchor,
            reply_to,
            ..Default::default()
        };
        if exists {
            let old = s.comment(id)?;
            if old.task_id != *task
                || old.created_at != time
                || old.reply_to != new.reply_to
                || old.status != new.status
                || old.review != new.review
                || old.anchor != new.anchor
            {
                return Err(invalid());
            }
            s.update_comment(id, &new.body)?;
        } else {
            pending.push((task, new, id, time));
        }
        done.push((id, row));
    }
    pending.sort_by_key(|v| v.1.reply_to.is_some());
    for (task, new, id, time) in pending {
        s.write_comment(task, None, &new, false, id.to_owned(), time)?;
    }
    for (id, row) in done {
        s.set_comment_pinned(id, row["pinned"].value.parse().map_err(|_| invalid())?)?;
        let resolved = row["resolved"].value.parse().map_err(|_| invalid())?;
        if s.comment(id)?.resolved_at.is_some() != resolved {
            s.set_comment_resolved(id, resolved)?;
        }
    }
    Ok(())
}

fn document(s: &mut Store, id: &str, row: &Fields, exists: bool) -> Result<()> {
    let task = optional(&row["task_ref"].value);
    let title = &row["title"].value;
    let body = &row["body"].value;
    let kind = Kind::parse(&row["format"].value).ok_or_else(invalid)?;
    let files = serde_json::from_str::<BTreeMap<String, String>>(&row["assets"].value)?
        .into_iter()
        .map(|(path, text)| Ok((path, STANDARD.decode(text).map_err(|_| invalid())?)))
        .collect::<Result<Vec<_>>>()?;
    if exists {
        s.update_artifact(
            id,
            &Patch {
                title: Some(title.clone()),
                body: Some(body.clone()),
                kind: Some(kind),
                task_id: Some(task.map(str::to_owned)),
                files,
                ..Default::default()
            },
        )?;
    } else {
        s.create_artifact_with_id(id.to_owned(), task, title, kind, body, &files)?;
    }
    Ok(())
}

pub(super) fn apply(s: &mut Store, entries: Vec<Entry<'_>>) -> Result<()> {
    let mut composed = BTreeMap::new();
    for &(kind, id, row, exists) in &entries {
        match kind {
            TASK => relations(s, id, row)?,
            FILE => attachment(s, id, row, exists)?,
            DOCUMENT if row["format"].value == Kind::Composed.as_str() => {
                composed.insert(id, (row, exists, Composition::parse(&row["body"].value)?));
            }
            DOCUMENT => document(s, id, row, exists)?,
            COMMENT => (),
            _ => return Err(invalid()),
        }
    }
    while !composed.is_empty() {
        let ready = composed
            .iter()
            .find(|(_, (_, _, v))| {
                v.frame
                    .iter()
                    .chain(v.parts.iter().map(|p| &p.id))
                    .all(|id| !composed.contains_key(id.as_str()))
            })
            .map(|(id, _)| *id)
            .ok_or(Error::Cycle)?;
        let (row, exists, _) = composed.remove(ready).unwrap();
        document(s, ready, row, exists)?;
    }
    comments(s, &entries)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::peer::Selection;

    fn copy(src: &mut Store, dst: &mut Store) -> Result<()> {
        let p = src.peer_packet(Selection::Work)?;
        let q = dst.peer_packet(Selection::Work)?;
        q.review(p)?.apply(dst, &[])
    }

    #[test]
    fn work_round_trip_preserves_links_files_and_replies_and_keeps_other_scopes_private() {
        let mut a = Store::open_in_memory().unwrap();
        let mut b = Store::open_in_memory().unwrap();
        let w = a.create_workspace(None, "n5jsw").unwrap();
        let v = a.create_workspace(None, "4pfg").unwrap();
        let root = a
            .create_task(Some(&w.id), &TaskDraft::titled("46vba"))
            .unwrap();
        let t = a
            .create_task(
                Some(&w.id),
                &TaskDraft {
                    parent_id: Some(root.id.clone()),
                    priority: 2,
                    percent: 40,
                    categories: vec!["3knbj".into()],
                    ..TaskDraft::titled("5vzvq")
                },
            )
            .unwrap();
        a.link_task(&t.id, &v.id).unwrap();
        a.set_repeat(
            &t.id,
            Some(&Rule::workdays("2028-03-06")),
            "2028-03-06 10:00",
        )
        .unwrap();
        let c = a
            .add_comment_with(
                &t.id,
                None,
                &NewComment {
                    review: true,
                    body: "吾輩は猫である。".into(),
                    ..Default::default()
                },
            )
            .unwrap();
        let reply = a
            .add_comment_with(
                &t.id,
                None,
                &NewComment {
                    body: "名前はまだ無い。".into(),
                    reply_to: Some(c.id.clone()),
                    ..Default::default()
                },
            )
            .unwrap();
        a.set_comment_resolved(&c.id, true).unwrap();
        a.set_comment_pinned(&c.id, true).unwrap();
        let f = a
            .add_attachment(&t.id, None, "k7zvj.txt", b"i93pxz")
            .unwrap();
        let doc = a
            .create_artifact_with_files(
                Some(&t.id),
                "5qmk",
                Kind::Markdown,
                "# utx9",
                &[("q5z.png".into(), vec![3, 9, 8])],
            )
            .unwrap();
        for pick in [Selection::Bots, Selection::Tasks, Selection::Profile] {
            let data = serde_json::to_string(&a.peer_packet(pick).unwrap()).unwrap();
            assert!(!data.contains("吾輩") && !data.contains("k7zvj") && !data.contains("5qmk"));
        }
        copy(&mut a, &mut b).unwrap();
        let task = b.task(&t.id).unwrap();
        assert_eq!(task.parent_id, Some(root.id));
        assert_eq!(task.linked_workspace_ids, vec![v.id]);
        assert_eq!(task.priority, 2);
        assert_eq!(task.categories, t.categories);
        assert_eq!(
            b.repeat(&t.id).unwrap().unwrap().rule,
            a.repeat(&t.id).unwrap().unwrap().rule
        );
        assert_eq!(b.attachment_data(&f.id).unwrap(), b"i93pxz");
        assert_eq!(b.artifact_file(&doc.id, "q5z.png").unwrap(), vec![3, 9, 8]);
        assert!(b.comment(&c.id).unwrap().resolved_at.is_some());
        assert!(b.comment(&c.id).unwrap().pinned);
        assert_eq!(
            b.comment(&reply.id).unwrap().reply_to.as_deref(),
            Some(c.id.as_str())
        );
        b.peer_packet(Selection::Tasks).unwrap();
        let check = b
            .peer_packet(Selection::Work)
            .unwrap()
            .review(a.peer_packet(Selection::Work).unwrap())
            .unwrap();
        assert!(check.changes().is_empty(), "{:?}", check.changes());
        b.update_comment(&reply.id, "どこで生れたかとんと見当がつかぬ。")
            .unwrap();
        copy(&mut b, &mut a).unwrap();
        assert_eq!(
            a.comment(&reply.id).unwrap().body,
            b.comment(&reply.id).unwrap().body
        );
        assert_eq!(a.comments(&t.id).unwrap().len(), 2);
    }

    #[test]
    fn work_is_atomic_and_rechecks_the_source_before_apply() {
        let mut a = Store::open_in_memory().unwrap();
        let mut b = Store::open_in_memory().unwrap();
        let t = a.create_task(None, &TaskDraft::titled("n6b5")).unwrap();
        let c = a.add_comment(&t.id, None, "4r7jx").unwrap();
        let mut p = a.peer_packet(Selection::Work).unwrap();
        p.rows
            .get_mut(&format!("comment.{}", c.id))
            .unwrap()
            .get_mut("posted")
            .unwrap()
            .value = "x".into();
        let q = b.peer_packet(Selection::Work).unwrap();
        assert!(q.review(p).unwrap().apply(&mut b, &[]).is_err());
        assert!(b.all_tasks().unwrap().is_empty());
        copy(&mut a, &mut b).unwrap();
        let p = a.peer_packet(Selection::Work).unwrap();
        let q = b.peer_packet(Selection::Work).unwrap();
        b.update_comment(&c.id, "7bqgs").unwrap();
        assert!(q.review(p).unwrap().apply(&mut b, &[]).is_err());
        assert_eq!(b.comment(&c.id).unwrap().body, "7bqgs");
    }

    #[test]
    fn a_review_shows_what_changed_by_name_and_skips_what_is_already_newer_here() {
        let mut a = Store::open_in_memory().unwrap();
        let mut b = Store::open_in_memory().unwrap();
        let w = a.create_workspace(None, "h3nd8wzr").unwrap();
        let v = a.create_workspace(None, "p2wd7ksn").unwrap();
        let t = a
            .create_task(Some(&v.id), &TaskDraft::titled("k3vn8rtc"))
            .unwrap();
        copy(&mut a, &mut b).unwrap();
        let stale = a.peer_packet(Selection::Work).unwrap();
        a.link_task(&t.id, &w.id).unwrap();
        a.add_comment(&t.id, None, "吾輩は猫である。").unwrap();
        let review = b
            .peer_packet(Selection::Work)
            .unwrap()
            .review(a.peer_packet(Selection::Work).unwrap())
            .unwrap();
        let after = |field: &str| {
            review
                .changes()
                .iter()
                .find(|c| c.field == field)
                .map(|c| c.after.as_str())
        };
        assert_eq!(after("links"), Some("h3nd8wzr"));
        assert_eq!(after("task_ref"), Some("k3vn8rtc"));
        assert_eq!(after("title"), None);
        review.apply(&mut b, &[]).unwrap();
        let back = b
            .peer_packet(Selection::Work)
            .unwrap()
            .review(stale)
            .unwrap();
        assert!(back.changes().is_empty(), "{:?}", back.changes());
        back.apply(&mut b, &[]).unwrap();
    }

    #[test]
    fn files_of_a_few_megabytes_are_synced() {
        let mut a = Store::open_in_memory().unwrap();
        let mut b = Store::open_in_memory().unwrap();
        let data = vec![7; 2 * 1024 * 1024];
        let t = a.create_task(None, &TaskDraft::titled("y9fz3wqd")).unwrap();
        let file = a
            .add_attachment(&t.id, None, "p2wd7ksn.bin", &data)
            .unwrap();
        let doc = a
            .create_artifact_with_files(
                None,
                "z3r8wq",
                Kind::Markdown,
                "# 吾輩は猫である",
                &[("k4pz.bin".into(), data.clone())],
            )
            .unwrap();
        copy(&mut a, &mut b).unwrap();
        assert_eq!(b.attachment_data(&file.id).unwrap(), data);
        assert_eq!(b.artifact_file(&doc.id, "k4pz.bin").unwrap(), data);
    }

    #[test]
    fn a_composed_page_is_synced_together_with_the_parts_it_shows() {
        let mut a = Store::open_in_memory().unwrap();
        let mut b = Store::open_in_memory().unwrap();
        let part = a
            .create_artifact(None, "h3nd8wzr", Kind::Markdown, "吾輩は猫である。")
            .unwrap();
        let body = Composition {
            frame: None,
            parts: vec![crate::artifact::Part {
                slot: crate::artifact::MAIN_SLOT.into(),
                id: part.id,
            }],
        }
        .body();
        let page = a
            .create_artifact(None, "q7xk2mvp", Kind::Composed, &body)
            .unwrap();
        copy(&mut a, &mut b).unwrap();
        assert_eq!(b.artifact(&page.id).unwrap().body, page.body);
    }

    #[test]
    fn a_document_that_changed_its_format_keeps_the_new_one_after_a_sync() {
        let mut a = Store::open_in_memory().unwrap();
        let mut b = Store::open_in_memory().unwrap();
        let doc = a
            .create_artifact(None, "q7xk2mvp", Kind::Markdown, "吾輩は猫である。")
            .unwrap();
        copy(&mut a, &mut b).unwrap();
        a.update_artifact(
            &doc.id,
            &Patch {
                kind: Some(Kind::Html),
                body: Some("<p>名前はまだ無い。</p>".into()),
                ..Default::default()
            },
        )
        .unwrap();
        copy(&mut a, &mut b).unwrap();
        assert_eq!(b.artifact(&doc.id).unwrap().kind, Kind::Html);
    }

    #[test]
    fn a_rewritten_document_body_is_copied_again() {
        let mut a = Store::open_in_memory().unwrap();
        let mut b = Store::open_in_memory().unwrap();
        let doc = a
            .create_artifact(None, "q7xk2mvp", Kind::Markdown, "吾輩は猫である。")
            .unwrap();
        copy(&mut a, &mut b).unwrap();
        let patch = Patch {
            body: Some("名前はまだ無い。".into()),
            ..Default::default()
        };
        a.update_artifact(&doc.id, &patch).unwrap();
        copy(&mut a, &mut b).unwrap();
        assert_eq!(b.artifact(&doc.id).unwrap().body, "名前はまだ無い。");
    }
}
