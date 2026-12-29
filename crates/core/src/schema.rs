use rusqlite::{Connection, TransactionBehavior};

pub(crate) const MIGRATIONS: &[&str] = &[
    r#"
    CREATE TABLE workspaces (
        id TEXT PRIMARY KEY NOT NULL,
        parent_id TEXT REFERENCES workspaces(id) ON DELETE CASCADE,
        name TEXT NOT NULL,
        position INTEGER NOT NULL DEFAULT 0,
        created_at INTEGER NOT NULL,
        updated_at INTEGER NOT NULL
    ) STRICT;
    CREATE INDEX workspaces_parent ON workspaces(parent_id, position);

    CREATE TABLE people (
        id TEXT PRIMARY KEY NOT NULL,
        name TEXT NOT NULL,
        is_self INTEGER NOT NULL DEFAULT 0,
        note TEXT NOT NULL DEFAULT '',
        created_at INTEGER NOT NULL,
        updated_at INTEGER NOT NULL
    ) STRICT;

    CREATE TABLE tasks (
        id TEXT PRIMARY KEY NOT NULL,
        workspace_id TEXT REFERENCES workspaces(id) ON DELETE CASCADE,
        title TEXT NOT NULL,
        description TEXT NOT NULL DEFAULT '',
        status TEXT NOT NULL,
        priority INTEGER NOT NULL DEFAULT 0,
        start TEXT,
        due TEXT,
        percent INTEGER NOT NULL DEFAULT 0,
        parent_id TEXT REFERENCES tasks(id) ON DELETE SET NULL,
        position INTEGER NOT NULL DEFAULT 0,
        created_at INTEGER NOT NULL,
        updated_at INTEGER NOT NULL,
        completed_at INTEGER
    ) STRICT;
    CREATE INDEX tasks_workspace ON tasks(workspace_id, position);
    CREATE INDEX tasks_due ON tasks(due) WHERE due IS NOT NULL;
    CREATE INDEX tasks_parent ON tasks(parent_id) WHERE parent_id IS NOT NULL;

    CREATE TABLE task_categories (
        task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
        category TEXT NOT NULL,
        PRIMARY KEY (task_id, category)
    ) STRICT, WITHOUT ROWID;
    CREATE INDEX task_categories_category ON task_categories(category);

    CREATE TABLE task_assignees (
        task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
        person_id TEXT NOT NULL REFERENCES people(id) ON DELETE CASCADE,
        PRIMARY KEY (task_id, person_id)
    ) STRICT, WITHOUT ROWID;
    CREATE INDEX task_assignees_person ON task_assignees(person_id);

    CREATE TABLE comments (
        id TEXT PRIMARY KEY NOT NULL,
        task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
        author_id TEXT REFERENCES people(id) ON DELETE SET NULL,
        body TEXT NOT NULL,
        pinned INTEGER NOT NULL DEFAULT 0,
        created_at INTEGER NOT NULL,
        updated_at INTEGER NOT NULL
    ) STRICT;
    CREATE INDEX comments_task ON comments(task_id, created_at);

    CREATE TABLE changes (
        id TEXT PRIMARY KEY NOT NULL,
        task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
        field TEXT NOT NULL,
        old_value TEXT NOT NULL,
        new_value TEXT NOT NULL,
        created_at INTEGER NOT NULL
    ) STRICT;
    CREATE INDEX changes_task ON changes(task_id, created_at);

    CREATE TABLE settings (
        key TEXT PRIMARY KEY NOT NULL,
        value TEXT NOT NULL
    ) STRICT, WITHOUT ROWID;
    "#,
    r#"
    ALTER TABLE task_assignees ADD COLUMN roles TEXT NOT NULL DEFAULT 'R';
    ALTER TABLE task_assignees ADD COLUMN completed_at INTEGER;
    "#,
    r#"
    ALTER TABLE comments ADD COLUMN status TEXT;
    ALTER TABLE comments ADD COLUMN review INTEGER NOT NULL DEFAULT 0;
    ALTER TABLE comments ADD COLUMN anchor TEXT;
    ALTER TABLE comments ADD COLUMN reply_to TEXT REFERENCES comments(id) ON DELETE CASCADE;
    ALTER TABLE comments ADD COLUMN resolved_at INTEGER;
    ALTER TABLE comments ADD COLUMN mentions TEXT NOT NULL DEFAULT '';
    CREATE INDEX comments_reply ON comments(reply_to);
    "#,
    r#"
    CREATE TABLE blobs (
        hash TEXT PRIMARY KEY NOT NULL,
        size INTEGER NOT NULL,
        compressed INTEGER NOT NULL,
        data BLOB NOT NULL
    ) STRICT;
    CREATE TABLE attachments (
        id TEXT PRIMARY KEY NOT NULL,
        task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
        author_id TEXT REFERENCES people(id) ON DELETE SET NULL,
        name TEXT NOT NULL,
        size INTEGER NOT NULL,
        hash TEXT NOT NULL REFERENCES blobs(hash),
        created_at INTEGER NOT NULL
    ) STRICT;
    CREATE INDEX attachments_task ON attachments(task_id, created_at);
    CREATE INDEX attachments_hash ON attachments(hash);
    CREATE TRIGGER attachments_drop_blob AFTER DELETE ON attachments
    WHEN NOT EXISTS (SELECT 1 FROM attachments WHERE hash = OLD.hash)
    BEGIN
        DELETE FROM blobs WHERE hash = OLD.hash;
    END;
    "#,
    r#"
    ALTER TABLE workspaces ADD COLUMN date TEXT;
    CREATE TABLE task_defaults (
        workspace_id TEXT PRIMARY KEY NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
        data TEXT NOT NULL
    ) STRICT;
    "#,
    r#"
    CREATE TABLE task_links (
        task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
        workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
        created_at INTEGER NOT NULL,
        PRIMARY KEY (task_id, workspace_id)
    ) STRICT, WITHOUT ROWID;
    CREATE INDEX task_links_workspace ON task_links(workspace_id);
    "#,
    r#"
    CREATE TABLE notices (
        id TEXT PRIMARY KEY NOT NULL,
        kind TEXT NOT NULL,
        task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
        task_title TEXT NOT NULL,
        actor TEXT NOT NULL DEFAULT '',
        comment_id TEXT REFERENCES comments(id) ON DELETE SET NULL,
        excerpt TEXT NOT NULL DEFAULT '',
        status TEXT,
        done_count INTEGER NOT NULL DEFAULT 0,
        total_count INTEGER NOT NULL DEFAULT 0,
        created_at INTEGER NOT NULL,
        read_at INTEGER,
        delivered_at INTEGER,
        dedupe TEXT UNIQUE
    ) STRICT;
    CREATE INDEX notices_created ON notices(created_at);
    CREATE INDEX notices_task ON notices(task_id);
    "#,
    r#"
    CREATE TABLE tickets (
        id TEXT PRIMARY KEY NOT NULL,
        task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
        secret_hash TEXT NOT NULL UNIQUE,
        person_id TEXT REFERENCES people(id) ON DELETE CASCADE,
        whole_task INTEGER NOT NULL,
        created_at INTEGER NOT NULL,
        expires_at INTEGER NOT NULL,
        redeemed_at INTEGER,
        comment_id TEXT REFERENCES comments(id) ON DELETE SET NULL
    ) STRICT;
    CREATE INDEX tickets_task ON tickets(task_id);
    "#,
    r#"
    ALTER TABLE workspaces ADD COLUMN icon TEXT;
    ALTER TABLE workspaces ADD COLUMN color TEXT;
    "#,
    r#"
    CREATE TABLE reminder_links (
        kind TEXT NOT NULL,
        key TEXT NOT NULL,
        external TEXT NOT NULL,
        hash TEXT NOT NULL,
        done INTEGER NOT NULL DEFAULT 0,
        PRIMARY KEY (kind, key)
    ) STRICT, WITHOUT ROWID;
    "#,
    r#"
    CREATE TABLE custom_icons (
        name TEXT PRIMARY KEY NOT NULL,
        data BLOB NOT NULL,
        created_at INTEGER NOT NULL
    ) STRICT, WITHOUT ROWID;
    "#,
    r#"
    CREATE TABLE person_workspaces (
        person_id TEXT NOT NULL REFERENCES people(id) ON DELETE CASCADE,
        workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
        PRIMARY KEY (person_id, workspace_id)
    ) STRICT, WITHOUT ROWID;
    "#,
    r#"
    CREATE TABLE task_alerts (
        task_id TEXT PRIMARY KEY NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
        timed TEXT,
        date TEXT
    ) STRICT, WITHOUT ROWID;
    ALTER TABLE notices ADD COLUMN due TEXT;
    "#,
    r#"
    CREATE TABLE ai_rules (
        id TEXT PRIMARY KEY NOT NULL,
        workspace_id TEXT REFERENCES workspaces(id) ON DELETE CASCADE,
        name TEXT NOT NULL,
        body TEXT NOT NULL DEFAULT '',
        enabled INTEGER NOT NULL DEFAULT 1,
        apply TEXT NOT NULL DEFAULT 'always',
        position INTEGER NOT NULL DEFAULT 0,
        created_at INTEGER NOT NULL,
        updated_at INTEGER NOT NULL
    ) STRICT;
    CREATE INDEX ai_rules_workspace ON ai_rules(workspace_id, position);
    INSERT INTO ai_rules(id, workspace_id, name, body, created_at, updated_at)
        SELECT lower(hex(randomblob(13))), NULL, 'いつも AI に伝えること', trim(value),
               CAST(strftime('%s', 'now') AS INTEGER) * 1000,
               CAST(strftime('%s', 'now') AS INTEGER) * 1000
        FROM settings WHERE key = 'ai.context' AND trim(value) <> '';
    INSERT INTO ai_rules(id, workspace_id, name, body, created_at, updated_at)
        SELECT lower(hex(randomblob(13))), w.id, 'AI に伝えること', trim(s.value),
               CAST(strftime('%s', 'now') AS INTEGER) * 1000,
               CAST(strftime('%s', 'now') AS INTEGER) * 1000
        FROM settings s JOIN workspaces w ON s.key = 'ai.context.ws.' || w.id
        WHERE trim(s.value) <> '';
    DELETE FROM settings WHERE key = 'ai.context' OR key GLOB 'ai.context.ws.*';
    "#,
    r#"
    ALTER TABLE tasks ADD COLUMN created_by TEXT NOT NULL DEFAULT '';
    ALTER TABLE tasks ADD COLUMN updated_by TEXT NOT NULL DEFAULT '';
    ALTER TABLE changes ADD COLUMN actor TEXT NOT NULL DEFAULT '';
    ALTER TABLE comments ADD COLUMN actor TEXT NOT NULL DEFAULT '';
    "#,
    r#"
    CREATE TABLE task_urls (
        task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
        position INTEGER NOT NULL,
        url TEXT NOT NULL,
        PRIMARY KEY (task_id, position)
    ) STRICT, WITHOUT ROWID;
    "#,
    r#"
    CREATE TABLE task_repeats (
        id TEXT PRIMARY KEY NOT NULL,
        task_id TEXT NOT NULL UNIQUE REFERENCES tasks(id) ON DELETE CASCADE,
        rule TEXT NOT NULL,
        ai TEXT NOT NULL DEFAULT '',
        at TEXT NOT NULL,
        next_at TEXT NOT NULL,
        created_at INTEGER NOT NULL,
        updated_at INTEGER NOT NULL
    ) STRICT;
    CREATE INDEX task_repeats_next ON task_repeats(next_at);
    CREATE TABLE repeat_last (
        repeat_id TEXT PRIMARY KEY NOT NULL,
        at TEXT NOT NULL
    ) STRICT, WITHOUT ROWID;
    CREATE TABLE repeat_ai (
        task_id TEXT PRIMARY KEY NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
        prompt TEXT NOT NULL,
        failed INTEGER NOT NULL DEFAULT 0,
        created_at INTEGER NOT NULL
    ) STRICT, WITHOUT ROWID;
    "#,
    r#"
    CREATE TABLE schedules (
        id TEXT PRIMARY KEY NOT NULL,
        workspace_id TEXT REFERENCES workspaces(id) ON DELETE CASCADE,
        title TEXT NOT NULL,
        rule TEXT NOT NULL,
        ai TEXT NOT NULL DEFAULT '',
        assignees TEXT NOT NULL DEFAULT '[]',
        due_days INTEGER,
        due_time TEXT,
        enabled INTEGER NOT NULL DEFAULT 1,
        next_at TEXT NOT NULL,
        position INTEGER NOT NULL DEFAULT 0,
        created_at INTEGER NOT NULL,
        updated_at INTEGER NOT NULL
    ) STRICT;
    CREATE INDEX schedules_workspace ON schedules(workspace_id, position);
    CREATE INDEX schedules_next ON schedules(next_at);
    CREATE TABLE schedule_last (
        schedule_id TEXT PRIMARY KEY NOT NULL,
        at TEXT NOT NULL
    ) STRICT;
    "#,
    r#"
    CREATE TABLE access_keys (
        id TEXT PRIMARY KEY NOT NULL,
        name TEXT NOT NULL,
        secret_hash TEXT NOT NULL UNIQUE,
        hint TEXT NOT NULL,
        read_only INTEGER NOT NULL DEFAULT 0,
        while_locked INTEGER NOT NULL DEFAULT 0,
        created_at INTEGER NOT NULL,
        used_at INTEGER
    ) STRICT;
    "#,
    r#"
    ALTER TABLE schedules ADD COLUMN task TEXT NOT NULL DEFAULT '{}';
    CREATE TABLE schedule_files (
        id TEXT PRIMARY KEY NOT NULL,
        schedule_id TEXT NOT NULL REFERENCES schedules(id) ON DELETE CASCADE,
        name TEXT NOT NULL,
        size INTEGER NOT NULL,
        hash TEXT NOT NULL REFERENCES blobs(hash),
        created_at INTEGER NOT NULL
    ) STRICT;
    CREATE INDEX schedule_files_schedule ON schedule_files(schedule_id, created_at);
    CREATE INDEX schedule_files_hash ON schedule_files(hash);
    DROP TRIGGER attachments_drop_blob;
    CREATE TRIGGER attachments_drop_blob AFTER DELETE ON attachments
    WHEN NOT EXISTS (SELECT 1 FROM attachments WHERE hash = OLD.hash)
     AND NOT EXISTS (SELECT 1 FROM schedule_files WHERE hash = OLD.hash)
    BEGIN
        DELETE FROM blobs WHERE hash = OLD.hash;
    END;
    CREATE TRIGGER schedule_files_drop_blob AFTER DELETE ON schedule_files
    WHEN NOT EXISTS (SELECT 1 FROM attachments WHERE hash = OLD.hash)
     AND NOT EXISTS (SELECT 1 FROM schedule_files WHERE hash = OLD.hash)
    BEGIN
        DELETE FROM blobs WHERE hash = OLD.hash;
    END;
    "#,
    r#"
    ALTER TABLE access_keys ADD COLUMN starts TEXT;
    ALTER TABLE access_keys ADD COLUMN expires TEXT;
    ALTER TABLE access_keys ADD COLUMN windows TEXT NOT NULL DEFAULT '[]';
    "#,
    r#"
    CREATE TABLE work_logs (
        id TEXT PRIMARY KEY NOT NULL,
        task_id TEXT REFERENCES tasks(id) ON DELETE CASCADE,
        started_at INTEGER NOT NULL,
        ended_at INTEGER NOT NULL,
        seconds INTEGER NOT NULL
    ) STRICT;
    CREATE INDEX work_logs_task ON work_logs(task_id, ended_at);
    CREATE INDEX work_logs_ended ON work_logs(ended_at);
    "#,
    r#"
    CREATE TABLE caldav_accounts (
        id TEXT PRIMARY KEY NOT NULL,
        url TEXT NOT NULL,
        username TEXT NOT NULL,
        addresses TEXT NOT NULL DEFAULT '[]',
        created_at INTEGER NOT NULL
    ) STRICT;
    CREATE TABLE caldav_calendars (
        id TEXT PRIMARY KEY NOT NULL,
        account_id TEXT NOT NULL REFERENCES caldav_accounts(id) ON DELETE CASCADE,
        href TEXT NOT NULL,
        name TEXT NOT NULL,
        read_only INTEGER NOT NULL DEFAULT 0,
        workspace_id TEXT,
        token TEXT,
        synced_at INTEGER,
        position INTEGER NOT NULL DEFAULT 0,
        UNIQUE (account_id, href)
    ) STRICT;
    CREATE UNIQUE INDEX caldav_calendars_workspace ON caldav_calendars(workspace_id)
        WHERE workspace_id IS NOT NULL;
    CREATE TABLE caldav_items (
        calendar_id TEXT NOT NULL REFERENCES caldav_calendars(id) ON DELETE CASCADE,
        href TEXT NOT NULL,
        task_id TEXT NOT NULL UNIQUE,
        uid TEXT NOT NULL,
        etag TEXT NOT NULL,
        ics TEXT NOT NULL,
        base TEXT NOT NULL,
        PRIMARY KEY (calendar_id, href)
    ) STRICT;
    CREATE TABLE caldav_people (
        account_id TEXT NOT NULL REFERENCES caldav_accounts(id) ON DELETE CASCADE,
        uri TEXT NOT NULL,
        person_id TEXT NOT NULL,
        PRIMARY KEY (account_id, uri)
    ) STRICT;
    "#,
    r#"
    ALTER TABLE tasks ADD COLUMN estimate TEXT;
    ALTER TABLE tasks ADD COLUMN time_basis TEXT;
    ALTER TABLE tasks ADD COLUMN started_at INTEGER;
    ALTER TABLE tasks ADD COLUMN assigned_at INTEGER;
    ALTER TABLE workspaces ADD COLUMN time_basis TEXT;
    UPDATE tasks SET started_at = (
        SELECT MIN(c.created_at) FROM changes c
        WHERE c.task_id = tasks.id
          AND ((c.field = 'status' AND c.new_value = 'in_process')
               OR (c.field = 'created' AND json_valid(c.new_value)
                   AND json_extract(c.new_value, '$.status') = 'in_process'))
          AND c.created_at >= COALESCE((
              SELECT MAX(d.created_at) FROM changes d
              WHERE d.task_id = tasks.id AND d.field = 'status' AND d.new_value = 'needs_action'), 0)
    ) WHERE status <> 'needs_action';
    UPDATE tasks SET assigned_at = COALESCE((
        SELECT MAX(c.created_at) FROM changes c
        WHERE c.task_id = tasks.id
          AND ((c.field = 'assignees' AND c.old_value = '' AND c.new_value <> '')
               OR (c.field = 'created' AND json_valid(c.new_value)
                   AND json_extract(c.new_value, '$.assignees') IS NOT NULL))
    ), created_at)
    WHERE EXISTS (SELECT 1 FROM task_assignees a WHERE a.task_id = tasks.id);
    "#,
    r#"
    ALTER TABLE tasks ADD COLUMN pr TEXT;
    "#,
    r#"
    CREATE TABLE notices_new (
        id TEXT PRIMARY KEY NOT NULL,
        kind TEXT NOT NULL,
        task_id TEXT REFERENCES tasks(id) ON DELETE CASCADE,
        task_title TEXT NOT NULL,
        actor TEXT NOT NULL DEFAULT '',
        comment_id TEXT REFERENCES comments(id) ON DELETE SET NULL,
        excerpt TEXT NOT NULL DEFAULT '',
        status TEXT,
        done_count INTEGER NOT NULL DEFAULT 0,
        total_count INTEGER NOT NULL DEFAULT 0,
        created_at INTEGER NOT NULL,
        read_at INTEGER,
        delivered_at INTEGER,
        dedupe TEXT UNIQUE,
        due TEXT,
        text TEXT NOT NULL DEFAULT ''
    ) STRICT;
    INSERT INTO notices_new(id, kind, task_id, task_title, actor, comment_id, excerpt, status,
                            done_count, total_count, created_at, read_at, delivered_at, dedupe, due)
        SELECT id, kind, task_id, task_title, actor, comment_id, excerpt, status,
               done_count, total_count, created_at, read_at, delivered_at, dedupe, due
        FROM notices;
    DROP TABLE notices;
    ALTER TABLE notices_new RENAME TO notices;
    CREATE INDEX notices_created ON notices(created_at);
    CREATE INDEX notices_task ON notices(task_id);
    "#,
    r#"
    ALTER TABLE access_keys ADD COLUMN keyless INTEGER NOT NULL DEFAULT 0;
    INSERT INTO access_keys(id, name, secret_hash, hint, read_only, while_locked, created_at, keyless)
    SELECT id, 'キーなし', 'keyless:' || id, '', v IS 'read', 0,
           CAST(strftime('%s', 'now') AS INTEGER) * 1000, 1
    FROM (SELECT upper(hex(randomblob(13))) AS id,
                 (SELECT value FROM settings WHERE key = 'mcp.keyless') AS v)
    WHERE v IS NULL OR v IN ('full', 'read');
    DELETE FROM settings WHERE key = 'mcp.keyless';
    "#,
    r#"
    ALTER TABLE caldav_accounts ADD COLUMN name TEXT NOT NULL DEFAULT '';
    "#,
    r#"
    CREATE TABLE ai_bots (
        id TEXT PRIMARY KEY NOT NULL,
        name TEXT NOT NULL,
        instructions TEXT NOT NULL DEFAULT '',
        icon TEXT,
        color TEXT,
        motion TEXT NOT NULL DEFAULT 'float',
        memory TEXT NOT NULL DEFAULT '',
        position INTEGER NOT NULL DEFAULT 0,
        created_at INTEGER NOT NULL,
        updated_at INTEGER NOT NULL
    ) STRICT;
    INSERT INTO ai_bots(id, name, created_at, updated_at)
        VALUES (lower(hex(randomblob(13))), 'AI bot',
                CAST(strftime('%s', 'now') AS INTEGER) * 1000,
                CAST(strftime('%s', 'now') AS INTEGER) * 1000);
    "#,
    r#"
    CREATE TABLE import_keys (
        source TEXT NOT NULL,
        key TEXT NOT NULL,
        task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
        PRIMARY KEY (source, key)
    ) STRICT, WITHOUT ROWID;
    CREATE INDEX import_keys_task ON import_keys(task_id);
    "#,
    r#"
    ALTER TABLE ai_bots ADD COLUMN check_in TEXT;
    ALTER TABLE notices ADD COLUMN chat_id TEXT;
    "#,
    r#"
    ALTER TABLE comments ADD COLUMN agent_run TEXT NOT NULL DEFAULT '';
    "#,
    r#"
    CREATE TABLE bot_routines (
        id TEXT PRIMARY KEY NOT NULL,
        workspace_id TEXT REFERENCES workspaces(id) ON DELETE CASCADE,
        bot_id TEXT NOT NULL REFERENCES ai_bots(id) ON DELETE CASCADE,
        name TEXT NOT NULL,
        rule TEXT NOT NULL,
        prompt TEXT NOT NULL DEFAULT '',
        enabled INTEGER NOT NULL DEFAULT 1,
        next_at TEXT NOT NULL,
        position INTEGER NOT NULL DEFAULT 0,
        created_at INTEGER NOT NULL,
        updated_at INTEGER NOT NULL
    ) STRICT;
    CREATE INDEX bot_routines_workspace ON bot_routines(workspace_id, position);
    CREATE INDEX bot_routines_next ON bot_routines(next_at);
    CREATE INDEX bot_routines_bot ON bot_routines(bot_id);
    CREATE TABLE routine_last (
        routine_id TEXT PRIMARY KEY NOT NULL,
        at TEXT NOT NULL
    ) STRICT;
    CREATE TABLE routine_now (
        routine_id TEXT PRIMARY KEY NOT NULL REFERENCES bot_routines(id) ON DELETE CASCADE,
        created_at INTEGER NOT NULL
    ) STRICT;
    "#,
    r#"
    CREATE TABLE artifacts (
        id TEXT PRIMARY KEY NOT NULL,
        task_id TEXT REFERENCES tasks(id) ON DELETE CASCADE,
        title TEXT NOT NULL,
        kind TEXT NOT NULL DEFAULT 'html',
        body TEXT NOT NULL DEFAULT '',
        created_at INTEGER NOT NULL,
        updated_at INTEGER NOT NULL
    ) STRICT;
    CREATE INDEX artifacts_task ON artifacts(task_id);
    "#,
    r#"
    ALTER TABLE ai_bots ADD COLUMN background TEXT;
    "#,
    r#"
    CREATE TABLE task_log (
        slot INTEGER PRIMARY KEY NOT NULL,
        n INTEGER NOT NULL,
        id TEXT,
        who INTEGER
    ) STRICT;
    WITH RECURSIVE slots(slot) AS (SELECT -1 UNION ALL SELECT slot + 1 FROM slots WHERE slot < 63)
    INSERT INTO task_log SELECT slot, 0, NULL, NULL FROM slots;
    "#,
    r#"
    CREATE TABLE catch_rules (
        id TEXT PRIMARY KEY NOT NULL,
        name TEXT NOT NULL,
        app TEXT NOT NULL DEFAULT '',
        text TEXT NOT NULL DEFAULT '',
        skip TEXT NOT NULL DEFAULT '',
        prompt TEXT NOT NULL DEFAULT '',
        enabled INTEGER NOT NULL DEFAULT 1,
        position INTEGER NOT NULL DEFAULT 0,
        created_at INTEGER NOT NULL,
        updated_at INTEGER NOT NULL
    ) STRICT;
    CREATE TABLE catch_jobs (
        id TEXT PRIMARY KEY NOT NULL,
        rule TEXT NOT NULL,
        prompt TEXT NOT NULL,
        source TEXT NOT NULL,
        app TEXT NOT NULL,
        title TEXT NOT NULL,
        body TEXT NOT NULL,
        failed INTEGER NOT NULL DEFAULT 0,
        created_at INTEGER NOT NULL
    ) STRICT;
    "#,
    r#"
    ALTER TABLE ai_bots ADD COLUMN bubbles TEXT;
    "#,
    r#"
    CREATE INDEX notices_unread ON notices(chat_id) WHERE read_at IS NULL;
    CREATE INDEX notices_undelivered ON notices(created_at)
        WHERE delivered_at IS NULL AND read_at IS NULL;
    "#,
    r#"
    CREATE TABLE ai_usage (
        day TEXT NOT NULL,
        service TEXT NOT NULL,
        model TEXT NOT NULL,
        requests INTEGER NOT NULL DEFAULT 0,
        input INTEGER NOT NULL DEFAULT 0,
        output INTEGER NOT NULL DEFAULT 0,
        cache_read INTEGER NOT NULL DEFAULT 0,
        cache_write INTEGER NOT NULL DEFAULT 0,
        reported REAL NOT NULL DEFAULT 0,
        PRIMARY KEY (day, service, model)
    ) STRICT, WITHOUT ROWID;
    "#,
    r#"
    CREATE TABLE artifact_files (
        artifact_id TEXT NOT NULL REFERENCES artifacts(id) ON DELETE CASCADE,
        path TEXT NOT NULL,
        data BLOB NOT NULL,
        PRIMARY KEY (artifact_id, path)
    ) STRICT, WITHOUT ROWID;
    "#,
    r#"
    CREATE TABLE client_certs (
        id TEXT PRIMARY KEY NOT NULL,
        name TEXT NOT NULL,
        path TEXT NOT NULL,
        created_at INTEGER NOT NULL
    ) STRICT;
    CREATE TABLE artifact_hosts (
        artifact_id TEXT NOT NULL REFERENCES artifacts(id) ON DELETE CASCADE,
        origin TEXT NOT NULL,
        allowed INTEGER NOT NULL,
        cert_id TEXT REFERENCES client_certs(id) ON DELETE SET NULL,
        PRIMARY KEY (artifact_id, origin)
    ) STRICT, WITHOUT ROWID;
    "#,
    concat!(
        "ALTER TABLE ai_rules ADD COLUMN preset TEXT;
    INSERT INTO ai_rules(id, workspace_id, name, body, position, created_at, updated_at, preset)
        SELECT lower(hex(randomblob(13))), NULL, '",
        crate::skills::direct_edit!(name),
        "', '",
        crate::skills::direct_edit!(body),
        "',
               (SELECT COALESCE(MAX(position) + 1, 0) FROM ai_rules WHERE workspace_id IS NULL),
               CAST(strftime('%s', 'now') AS INTEGER) * 1000,
               CAST(strftime('%s', 'now') AS INTEGER) * 1000, '",
        crate::skills::direct_edit!(key),
        "'
        WHERE (SELECT COUNT(*) FROM ai_rules WHERE workspace_id IS NULL) < 50;
    "
    ),
    r#"
    CREATE TABLE artifact_objects (
        artifact_id TEXT NOT NULL REFERENCES artifacts(id) ON DELETE CASCADE,
        hash TEXT NOT NULL,
        size INTEGER NOT NULL,
        compressed INTEGER NOT NULL,
        data BLOB NOT NULL,
        UNIQUE (artifact_id, hash)
    ) STRICT;
    CREATE TABLE artifact_versions (
        artifact_id TEXT NOT NULL REFERENCES artifacts(id) ON DELETE CASCADE,
        n INTEGER NOT NULL,
        title TEXT NOT NULL,
        kind TEXT NOT NULL,
        body TEXT NOT NULL,
        files TEXT NOT NULL DEFAULT '[]',
        by TEXT NOT NULL DEFAULT '',
        restored INTEGER,
        added INTEGER NOT NULL DEFAULT 0,
        removed INTEGER NOT NULL DEFAULT 0,
        at INTEGER NOT NULL,
        PRIMARY KEY (artifact_id, n)
    ) STRICT, WITHOUT ROWID;
    CREATE TRIGGER artifact_versions_stay BEFORE UPDATE ON artifact_versions
    BEGIN
        SELECT RAISE(ABORT, 'artifact versions are kept as they were saved');
    END;
    CREATE TRIGGER artifact_versions_kept BEFORE DELETE ON artifact_versions
    WHEN EXISTS (SELECT 1 FROM artifacts WHERE id = OLD.artifact_id)
    BEGIN
        SELECT RAISE(ABORT, 'artifact versions are kept while the artifact is there');
    END;
    CREATE TRIGGER artifact_objects_stay BEFORE UPDATE ON artifact_objects
    BEGIN
        SELECT RAISE(ABORT, 'artifact objects are kept as they were saved');
    END;
    CREATE TRIGGER artifact_objects_kept BEFORE DELETE ON artifact_objects
    WHEN EXISTS (SELECT 1 FROM artifacts WHERE id = OLD.artifact_id)
    BEGIN
        SELECT RAISE(ABORT, 'artifact objects are kept while the artifact is there');
    END;
    "#,
    r#"
    CREATE TABLE phones (
        id TEXT PRIMARY KEY NOT NULL,
        name TEXT NOT NULL,
        public_key TEXT NOT NULL UNIQUE,
        while_locked INTEGER NOT NULL DEFAULT 0,
        created_at INTEGER NOT NULL,
        used_at INTEGER
    ) STRICT, WITHOUT ROWID;
    "#,
    r#"
    ALTER TABLE phones ADD COLUMN can_edit INTEGER NOT NULL DEFAULT 1;
    ALTER TABLE phones DROP COLUMN while_locked;
    "#,
    r#"
    ALTER TABLE ai_rules RENAME TO ai_skills;
    ALTER TABLE ai_skills ADD COLUMN description TEXT NOT NULL DEFAULT '';
    DROP INDEX ai_rules_workspace;
    CREATE INDEX ai_skills_workspace ON ai_skills(workspace_id, position);
    "#,
    r#"
    CREATE TABLE outbox (
        name TEXT NOT NULL,
        id TEXT NOT NULL,
        was TEXT,
        batch TEXT NOT NULL,
        PRIMARY KEY (batch, name, id)
    ) STRICT, WITHOUT ROWID;
    "#,
    r#"
    CREATE TABLE outbox_packed (
        batch TEXT PRIMARY KEY NOT NULL,
        packed BLOB NOT NULL
    ) STRICT;
    "#,
    concat!(
        "INSERT INTO ai_skills(id, workspace_id, name, body, description, position, created_at, updated_at, preset, apply)
        SELECT lower(hex(randomblob(13))), NULL, '",
        crate::skills::add_language!(name),
        "', '",
        crate::skills::add_language!(body),
        "', '",
        crate::skills::add_language!(description),
        "',
               (SELECT COALESCE(MAX(position) + 1, 0) FROM ai_skills WHERE workspace_id IS NULL),
               CAST(strftime('%s', 'now') AS INTEGER) * 1000,
               CAST(strftime('%s', 'now') AS INTEGER) * 1000, '",
        crate::skills::add_language!(key),
        "', 'fit'
        WHERE NOT EXISTS (SELECT 1 FROM ai_skills WHERE preset = '",
        crate::skills::add_language!(key),
        "');
    "
    ),
    r#"
    ALTER TABLE bot_routines ADD COLUMN repo TEXT NOT NULL DEFAULT '';
    ALTER TABLE bot_routines ADD COLUMN branch TEXT NOT NULL DEFAULT '';
    CREATE TABLE routine_head (
        routine_id TEXT PRIMARY KEY NOT NULL REFERENCES bot_routines(id) ON DELETE CASCADE,
        watched TEXT NOT NULL,
        head TEXT NOT NULL,
        before TEXT NOT NULL DEFAULT ''
    ) STRICT;
    "#,
    r#"
    ALTER TABLE bot_routines ADD COLUMN hook INTEGER NOT NULL DEFAULT 0;
    CREATE TABLE routine_hook (
        routine_id TEXT PRIMARY KEY NOT NULL REFERENCES bot_routines(id) ON DELETE CASCADE,
        body TEXT NOT NULL
    ) STRICT;
    "#,
    "ALTER TABLE bot_routines ADD COLUMN watch TEXT NOT NULL DEFAULT '';",
    r#"
    ALTER TABLE bot_routines ADD COLUMN on_task TEXT NOT NULL DEFAULT '';
    CREATE TABLE routine_task (
        routine_id TEXT PRIMARY KEY NOT NULL REFERENCES bot_routines(id) ON DELETE CASCADE,
        seen INTEGER NOT NULL,
        found TEXT NOT NULL DEFAULT ''
    ) STRICT;
    CREATE INDEX changes_created ON changes(created_at);
    "#,
    r#"
    CREATE TABLE plugin_task (
        plugin TEXT NOT NULL,
        kind TEXT NOT NULL,
        seen INTEGER NOT NULL,
        PRIMARY KEY (plugin, kind)
    ) STRICT;
    "#,
    r#"
    CREATE TABLE task_feed (
        seq INTEGER PRIMARY KEY NOT NULL,
        task_id TEXT NOT NULL,
        kind TEXT NOT NULL,
        actor TEXT NOT NULL,
        at INTEGER NOT NULL
    ) STRICT;
    UPDATE routine_task SET seen = 0;
    UPDATE plugin_task SET seen = 0;
    "#,
    r#"
    CREATE TABLE settings_by_rowid (
        key TEXT PRIMARY KEY NOT NULL,
        value TEXT NOT NULL
    ) STRICT;
    INSERT INTO settings_by_rowid SELECT key, value FROM settings;
    DROP TABLE settings;
    ALTER TABLE settings_by_rowid RENAME TO settings;
    "#,
    r#"
    ALTER TABLE notices ADD COLUMN removed_at INTEGER;
    "#,
];

pub(crate) fn migrate(conn: &mut Connection) -> rusqlite::Result<()> {
    if at(conn)? >= MIGRATIONS.len() {
        return Ok(());
    }
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    for sql in MIGRATIONS.iter().skip(at(&tx)?) {
        tx.execute_batch(sql)?;
    }
    if at(&tx)? < MIGRATIONS.len() {
        tx.pragma_update(None, "user_version", MIGRATIONS.len() as i64)?;
    }
    tx.commit()
}

fn at(conn: &Connection) -> rusqlite::Result<usize> {
    conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
        .map(|version| version as usize)
}

pub(crate) fn version() -> usize {
    MIGRATIONS.len()
}

#[cfg(test)]
mod tests {
    use rusqlite::Connection;

    #[test]
    fn a_new_file_is_opened_from_many_places_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("h4v8qz.sqlite3");
        std::thread::scope(|scope| {
            let opened: Vec<_> = (0..8)
                .map(|_| scope.spawn(|| crate::Store::open(&path).map(|_| ())))
                .collect();
            for one in opened {
                one.join().unwrap().unwrap();
            }
        });
        let conn = Connection::open(&path).unwrap();
        assert_eq!(super::at(&conn).unwrap(), super::version());
    }

    #[test]
    fn the_rules_before_skills_all_become_skills_unchanged_beside_the_default_one() {
        let mut conn = Connection::open_in_memory().unwrap();
        let before = super::MIGRATIONS
            .iter()
            .position(|sql| sql.contains("ADD COLUMN preset"))
            .unwrap();
        for sql in &super::MIGRATIONS[..before] {
            conn.execute_batch(sql).unwrap();
        }
        conn.pragma_update(None, "user_version", before as i64)
            .unwrap();
        conn.execute_batch(
            "INSERT INTO workspaces(id, name, created_at, updated_at) VALUES ('w', 'q7xk2mvp', 0, 0);
             INSERT INTO ai_rules(id, workspace_id, name, body, enabled, apply, position, created_at, updated_at)
                 VALUES ('r1', NULL, 'w3n8c5rd', '名前はまだ無い。', 0, 'chat', 4, 11, 12),
                        ('r2', NULL, 't6rc1vbn', 'どこで生れたか', 1, 'always', 7, 13, 14),
                        ('r3', 'w', 'p5tj2xnc', '何でも薄暗い', 1, 'auto', 0, 15, 16);",
        )
        .unwrap();
        super::migrate(&mut conn).unwrap();
        type Row = (
            String,
            Option<String>,
            String,
            String,
            i64,
            String,
            i64,
            Option<String>,
        );
        let rules: Vec<Row> = conn
            .prepare(
                "SELECT id, workspace_id, name, body, enabled, apply, position, preset \
                 FROM ai_skills ORDER BY workspace_id, position",
            )
            .unwrap()
            .query_map([], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                ))
            })
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        let row =
            |id: &str, ws: Option<&str>, name: &str, body: &str, on: i64, apply: &str, at: i64| {
                (
                    id.to_owned(),
                    ws.map(str::to_owned),
                    name.to_owned(),
                    body.to_owned(),
                    on,
                    apply.to_owned(),
                    at,
                    None,
                )
            };
        let preset = crate::skills::PRESETS[0];
        assert_eq!(rules.len(), 5);
        assert_eq!(
            rules[0],
            row("r1", None, "w3n8c5rd", "名前はまだ無い。", 0, "chat", 4)
        );
        assert_eq!(
            rules[1],
            row("r2", None, "t6rc1vbn", "どこで生れたか", 1, "always", 7)
        );
        assert_eq!(rules[3].7.as_deref(), Some(crate::skills::PRESETS[1].key));
        assert_eq!(
            rules[4],
            row("r3", Some("w"), "p5tj2xnc", "何でも薄暗い", 1, "auto", 0)
        );
        let added = &rules[2];
        assert_eq!(
            (
                &added.1,
                added.2.as_str(),
                added.3.as_str(),
                added.4,
                added.5.as_str(),
                added.6
            ),
            (&None, preset.name, preset.body, 1, "always", 8)
        );
        assert_eq!(added.7.as_deref(), Some(preset.key));
        let stamps: Vec<(i64, i64)> = conn
            .prepare(
                "SELECT created_at, updated_at FROM ai_skills WHERE preset IS NULL ORDER BY id",
            )
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(stamps, [(11, 12), (13, 14), (15, 16)]);
    }

    #[test]
    fn a_long_setting_is_kept_off_the_tree_of_the_keys() {
        let mut conn = Connection::open_in_memory().unwrap();
        let before = super::MIGRATIONS.len() - 1;
        for sql in &super::MIGRATIONS[..before] {
            conn.execute_batch(sql).unwrap();
        }
        conn.pragma_update(None, "user_version", before as i64)
            .unwrap();
        let long = "q7xk2mvp".repeat(4096);
        conn.execute(
            "INSERT INTO settings(key, value) VALUES ('ai.chat.t4hz9w', ?1)",
            [&long],
        )
        .unwrap();
        super::migrate(&mut conn).unwrap();
        let inside_keys: bool = conn
            .query_row(
                "SELECT wr FROM pragma_table_list WHERE name = 'settings'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let kept: String = conn
            .query_row(
                "SELECT value FROM settings WHERE key = 'ai.chat.t4hz9w'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!((inside_keys, kept), (false, long));
    }

    #[test]
    fn upgrades_assignees_from_the_first_version() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(super::MIGRATIONS[0]).unwrap();
        conn.pragma_update(None, "user_version", 1).unwrap();
        conn.execute_batch(
            "INSERT INTO people(id, name, is_self, created_at, updated_at) VALUES ('p', 'zcqb7stw', 0, 0, 0);
             INSERT INTO tasks(id, title, description, status, priority, position, created_at, updated_at)
             VALUES ('t', 'えて', '', 'needs_action', 0, 0, 0, 0);
             INSERT INTO task_assignees(task_id, person_id) VALUES ('t', 'p');",
        )
        .unwrap();
        super::migrate(&mut conn).unwrap();
        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(version as usize, super::MIGRATIONS.len());
        let (roles, done): (String, Option<i64>) = conn
            .query_row(
                "SELECT roles, completed_at FROM task_assignees WHERE task_id = 't'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!((roles.as_str(), done), ("R", None));
        super::migrate(&mut conn).unwrap();
    }

    #[test]
    fn moves_the_keyless_setting_into_rules() {
        for (value, rules) in [
            (None, Some(false)),
            (Some("full"), Some(false)),
            (Some("read"), Some(true)),
            (Some("off"), None),
            (Some("maybe"), None),
        ] {
            let mut conn = Connection::open_in_memory().unwrap();
            for sql in &super::MIGRATIONS[..26] {
                conn.execute_batch(sql).unwrap();
            }
            conn.pragma_update(None, "user_version", 26).unwrap();
            if let Some(value) = value {
                conn.execute(
                    "INSERT INTO settings(key, value) VALUES ('mcp.keyless', ?1)",
                    [value],
                )
                .unwrap();
            }
            conn.execute_batch(
                "INSERT INTO access_keys(id, name, secret_hash, hint, created_at) \
                 VALUES ('k', '鍵', 'h', 'abcd', 0);",
            )
            .unwrap();
            super::migrate(&mut conn).unwrap();
            let found: Vec<(String, bool, bool, String)> = conn
                .prepare(
                    "SELECT name, read_only, while_locked, secret_hash FROM access_keys \
                     WHERE keyless = 1",
                )
                .unwrap()
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
                .unwrap()
                .collect::<rusqlite::Result<_>>()
                .unwrap();
            assert_eq!(found.len(), usize::from(rules.is_some()), "{value:?}");
            if let (Some(read_only), Some(rule)) = (rules, found.first()) {
                assert_eq!(
                    (rule.0.as_str(), rule.1, rule.2),
                    ("キーなし", read_only, false)
                );
                assert!(rule.3.starts_with("keyless:"));
            }
            let left: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM settings WHERE key = 'mcp.keyless'",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(left, 0);
            let keyless: bool = conn
                .query_row("SELECT keyless FROM access_keys WHERE id = 'k'", [], |r| {
                    r.get(0)
                })
                .unwrap();
            assert!(!keyless);
        }
    }

    #[test]
    fn moves_the_ai_context_into_rules() {
        let mut conn = Connection::open_in_memory().unwrap();
        for sql in &super::MIGRATIONS[..13] {
            conn.execute_batch(sql).unwrap();
        }
        conn.pragma_update(None, "user_version", 13).unwrap();
        conn.execute_batch(
            "INSERT INTO workspaces(id, name, created_at, updated_at) VALUES ('w', '仕事', 0, 0);
             INSERT INTO settings(key, value) VALUES ('ai.context', ' た時ばかりは ');
             INSERT INTO settings(key, value) VALUES ('ai.context.ws.w', 'PR は優先度を高');
             INSERT INTO settings(key, value) VALUES ('ai.context.ws.gone', 'いう考もなかったから');
             INSERT INTO settings(key, value) VALUES ('ai.provider', 'claude');",
        )
        .unwrap();
        super::migrate(&mut conn).unwrap();
        let rules: Vec<(Option<String>, String, String, i64, String)> = conn
            .prepare(
                "SELECT workspace_id, name, body, enabled, apply FROM ai_skills \
                 ORDER BY workspace_id, position",
            )
            .unwrap()
            .query_map([], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(
            rules,
            vec![
                (
                    None,
                    "いつも AI に伝えること".into(),
                    "た時ばかりは".into(),
                    1,
                    "always".into()
                ),
                (
                    None,
                    crate::skills::PRESETS[0].name.into(),
                    crate::skills::PRESETS[0].body.into(),
                    1,
                    "always".into()
                ),
                (
                    None,
                    crate::skills::PRESETS[1].name.into(),
                    crate::skills::PRESETS[1].body.into(),
                    1,
                    "fit".into()
                ),
                (
                    Some("w".into()),
                    "AI に伝えること".into(),
                    "PR は優先度を高".into(),
                    1,
                    "always".into()
                ),
            ]
        );
        let left: Vec<String> = conn
            .prepare("SELECT key FROM settings ORDER BY key")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(left, vec!["ai.provider".to_owned()]);
    }

    #[test]
    fn fills_start_and_assign_times_from_history() {
        let mut conn = Connection::open_in_memory().unwrap();
        for sql in &super::MIGRATIONS[..23] {
            conn.execute_batch(sql).unwrap();
        }
        conn.pragma_update(None, "user_version", 23).unwrap();
        conn.execute_batch(
            r#"INSERT INTO people(id, name, is_self, created_at, updated_at) VALUES ('p', 'zcqb7stw', 0, 0, 0);
             INSERT INTO tasks(id, title, description, status, priority, position, created_at, updated_at)
             VALUES ('done', 'a', '', 'completed', 0, 0, 100, 0),
                    ('again', 'b', '', 'in_process', 0, 1, 100, 0),
                    ('born', 'c', '', 'in_process', 0, 2, 100, 0),
                    ('todo', 'd', '', 'needs_action', 0, 3, 100, 0),
                    ('old', 'e', '', 'completed', 0, 4, 100, 0);
             INSERT INTO task_assignees(task_id, person_id) VALUES ('done', 'p'), ('born', 'p'), ('old', 'p');
             INSERT INTO changes(id, task_id, field, old_value, new_value, created_at) VALUES
               ('1', 'done', 'created', '', '{"status":"needs_action"}', 100),
               ('2', 'done', 'status', 'needs_action', 'in_process', 200),
               ('3', 'done', 'assignees', '', 'p', 250),
               ('4', 'done', 'status', 'in_process', 'completed', 300),
               ('5', 'again', 'status', 'needs_action', 'in_process', 200),
               ('6', 'again', 'status', 'in_process', 'needs_action', 300),
               ('7', 'again', 'status', 'needs_action', 'in_process', 400),
               ('8', 'born', 'created', '', '{"status":"in_process","assignees":"p"}', 100),
               ('9', 'todo', 'status', 'needs_action', 'in_process', 200),
               ('10', 'todo', 'status', 'in_process', 'needs_action', 300);"#,
        )
        .unwrap();
        super::migrate(&mut conn).unwrap();
        let times: Vec<(String, Option<i64>, Option<i64>)> = conn
            .prepare("SELECT id, started_at, assigned_at FROM tasks ORDER BY position")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(
            times,
            vec![
                ("done".into(), Some(200), Some(250)),
                ("again".into(), Some(400), None),
                ("born".into(), Some(100), Some(100)),
                ("todo".into(), None, None),
                ("old".into(), None, Some(100)),
            ]
        );
    }

    #[test]
    fn keeps_notices_and_allows_ones_without_a_task() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.pragma_update(None, "foreign_keys", true).unwrap();
        for sql in &super::MIGRATIONS[..25] {
            conn.execute_batch(sql).unwrap();
        }
        conn.pragma_update(None, "user_version", 25).unwrap();
        conn.execute_batch(
            r#"INSERT INTO tasks(id, title, description, status, priority, position, created_at, updated_at)
             VALUES ('t', 'してい', '', 'needs_action', 0, 0, 100, 0);
             INSERT INTO notices(id, kind, task_id, task_title, created_at, read_at, delivered_at, dedupe, due)
             VALUES ('n', 'due', 't', 'してい', 200, NULL, 210, 'due:t:2026-11-28:0', '2026-11-28');"#,
        )
        .unwrap();
        super::migrate(&mut conn).unwrap();
        let kept: (String, Option<String>, Option<i64>, String, String) = conn
            .query_row(
                "SELECT kind, task_id, delivered_at, dedupe, text FROM notices WHERE id = 'n'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .unwrap();
        assert_eq!(
            kept,
            (
                "due".into(),
                Some("t".into()),
                Some(210),
                "due:t:2026-11-28:0".into(),
                String::new()
            )
        );
        conn.execute(
            "INSERT INTO notices(id, kind, task_id, task_title, created_at, text) \
             VALUES ('x', 'timer', NULL, '', 300, 'タイマーが終わりました')",
            [],
        )
        .unwrap();
        conn.execute("DELETE FROM tasks WHERE id = 't'", [])
            .unwrap();
        let ids: Vec<String> = conn
            .prepare("SELECT id FROM notices")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(ids, ["x"]);
    }
}
