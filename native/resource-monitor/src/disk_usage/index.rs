use super::{DirRecord, Directory};
use rusqlite::{Connection, OpenFlags, Statement, params};
use serde::Serialize;
use std::{fs, io, path::Path};

pub(super) struct Index(Connection);

impl Index {
    pub(super) fn create(path: &Path) -> io::Result<Self> {
        // A scan writes its own unpublished database. The server publishes it only after commit.
        // Because any failure unlinks this temp file, disabling sync barriers and building indexes
        // once at the end avoids millions of redundant B-tree updates and disk flushes.
        fs::File::create_new(path)?;
        let db = Connection::open(path).map_err(io::Error::other)?;
        db.execute_batch(
            "PRAGMA journal_mode=OFF;
             PRAGMA synchronous=OFF;
             PRAGMA locking_mode=EXCLUSIVE;
             PRAGMA temp_store=MEMORY;
             PRAGMA cache_size=-131072;
             BEGIN;
             CREATE TABLE dirs(id INTEGER PRIMARY KEY, path TEXT, bytes INTEGER, partial INTEGER DEFAULT 0);
             CREATE TABLE entries(parent INTEGER, name TEXT, child INTEGER, bytes INTEGER, ino INTEGER);
             CREATE TABLE scan(partial INTEGER);",
        )
        .map_err(io::Error::other)?;
        Ok(Self(db))
    }

    pub(super) fn writer(&self) -> rusqlite::Result<Writer<'_>> {
        Ok(Writer {
            entry: self
                .0
                .prepare("INSERT INTO entries VALUES (?, ?, NULL, ?, ?)")?,
        })
    }

    pub(super) fn finish(
        self,
        root: &Path,
        sizes: &[Directory],
        dirs: &[DirRecord],
        partial: bool,
        report_progress: bool,
    ) -> rusqlite::Result<()> {
        let db = self.0;
        let phase = |step: u8| {
            if report_progress {
                eprintln!("phase indexing {step} 4");
            }
        };
        phase(1);
        {
            let mut insert_dir =
                db.prepare("INSERT INTO dirs(id, path, bytes, partial) VALUES (?, ?, ?, ?)")?;
            let mut insert_entry =
                db.prepare("INSERT INTO entries(parent, name, child, bytes, ino) VALUES (?, ?, ?, ?, ?)")?;
            insert_dir.execute(params![
                0usize,
                root.to_str(),
                sizes[0].bytes,
                sizes[0].partial
            ])?;
            for dir in dirs {
                let size = sizes[dir.id];
                insert_dir.execute(params![dir.id, dir.path, size.bytes, size.partial])?;
                insert_entry.execute(params![
                    dir.parent,
                    dir.name,
                    dir.id,
                    size.bytes,
                    dir.ino as i64
                ])?;
            }
        }
        db.execute("INSERT INTO scan VALUES(?)", [partial])?;
        phase(2);
        db.execute_batch("CREATE UNIQUE INDEX dirs_path ON dirs(path);")?;
        phase(3);
        db.execute_batch("CREATE INDEX children ON entries(parent,bytes DESC);")?;
        phase(4);
        db.execute_batch(
            "CREATE INDEX largest ON entries(bytes DESC) WHERE child IS NULL;
             COMMIT;",
        )
    }
}

// Keep the prepared statement across batches so the per-file path only binds
// the name and metadata, with no statement-cache lookup or full path allocation.
pub(super) struct Writer<'a> {
    entry: Statement<'a>,
}

impl Writer<'_> {
    pub(super) fn file_entry(
        &mut self,
        parent: usize,
        name: &str,
        bytes: u64,
        ino: u64,
    ) -> rusqlite::Result<()> {
        self.entry.execute(params![parent, name, bytes, ino as i64])?;
        Ok(())
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Page {
    entries: Vec<Row>,
    partial: bool,
    total_bytes: u64,
    more: bool,
}

#[derive(Serialize)]
struct Row {
    path: std::path::PathBuf,
    bytes: u64,
    directory: bool,
    ino: String,
}

fn page(db: &Connection, path: &str, offset: u32, search: Option<&str>) -> rusqlite::Result<Page> {
    let (id, total_bytes, dir_partial) = db.query_row(
        "SELECT id, bytes, partial FROM dirs WHERE path=?",
        [path],
        |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, u64>(1)?,
                row.get::<_, bool>(2)?,
            ))
        },
    )?;
    let scan_partial: bool = db.query_row("SELECT partial FROM scan", [], |row| row.get(0))?;
    let partial = if search.is_some() {
        scan_partial || dir_partial
    } else {
        dir_partial
    };
    // An empty search lists the largest individual files. No search lists immediate children.
    let filter = match search {
        None => "parent=?1",
        Some("") => "child IS NULL",
        Some(_) => "instr(lower(name),lower(?3))>0",
    };
    let mut stmt = db.prepare(&format!(
        "SELECT (SELECT path FROM dirs WHERE id=parent),name,child IS NOT NULL,bytes,ino FROM entries
         WHERE {filter} ORDER BY bytes DESC,rowid LIMIT 101 OFFSET ?2"
    ))?;
    db.create_scalar_function(
        "lower",
        1,
        rusqlite::functions::FunctionFlags::SQLITE_DETERMINISTIC
            | rusqlite::functions::FunctionFlags::SQLITE_UTF8,
        |ctx| Ok(ctx.get::<String>(0)?.to_lowercase()),
    )?;
    stmt.raw_bind_parameter(1, id)?;
    stmt.raw_bind_parameter(2, offset)?;
    if let Some(text) = search.filter(|s| !s.is_empty()) {
        stmt.raw_bind_parameter(3, text)?;
    }
    let mut entries = stmt
        .raw_query()
        .mapped(|row| {
            let dir: String = row.get(0)?;
            let name: String = row.get(1)?;
            Ok(Row {
                path: Path::new(&dir).join(name),
                directory: row.get(2)?,
                bytes: row.get(3)?,
                ino: (row.get::<_, i64>(4)? as u64).to_string(),
            })
        })
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let more = entries.len() > 100;
    entries.truncate(100);
    Ok(Page {
        entries,
        partial,
        total_bytes,
        more,
    })
}

pub(crate) fn list() -> io::Result<()> {
    let mut args = std::env::args().skip(2);
    let invalid = || io::Error::new(io::ErrorKind::InvalidInput, "invalid disk index query");
    let db = Connection::open_with_flags(
        args.next().ok_or_else(invalid)?,
        OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .map_err(io::Error::other)?;
    let path = args.next().ok_or_else(invalid)?;
    let offset = args
        .next()
        .and_then(|s| s.parse().ok())
        .ok_or_else(invalid)?;
    let result = page(&db, &path, offset, args.next().as_deref()).map_err(io::Error::other)?;
    serde_json::to_writer(io::stdout().lock(), &result)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::disk_usage::{Scan, key, measure_indexed};
    use std::collections::HashSet;

    #[test]
    fn saved_index_pages_deep_files_without_another_walk() -> Result<(), Box<dyn std::error::Error>>
    {
        let tmp = std::env::temp_dir()
            .canonicalize()?
            .join(format!("ak-index-{}", std::process::id()));
        let root = tmp.join("volume");
        let deep = root.join("one/two/three/four/five");
        let private = root.join("private");
        fs::create_dir_all(&deep)?;
        fs::create_dir(&private)?;
        fs::write(private.join("backup"), vec![0; 512])?;
        for n in 1..=101 {
            fs::write(deep.join(format!("Backup-{n}")), vec![0; n])?;
        }
        let path = tmp.join("snapshot.sqlite");
        measure_indexed(
            Scan {
                root: root.clone(),
                ignore: HashSet::from([key(&private)]),
                stay: true,
                additional: HashSet::new(),
                apparent: true,
                limit: 0,
                depth: 0,
            },
            Some(Index::create(&path)?),
        )?;
        fs::remove_dir_all(&root)?;
        let db = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let top = page(&db, root.to_str().unwrap(), 0, None)?;
        assert_eq!(top.entries.len(), 1);
        assert_eq!(top.entries[0].bytes, 5151);
        let children = page(&db, deep.to_str().unwrap(), 0, None)?;
        assert_eq!(children.entries.len(), 100);
        assert!(children.more);
        let last = page(&db, root.to_str().unwrap(), 100, Some("BACKUP"))?;
        assert_eq!(last.entries.len(), 1);
        assert!(!last.more);
        assert_eq!(last.entries[0].bytes, 1);
        let largest = page(&db, root.to_str().unwrap(), 0, Some(""))?;
        assert_eq!(largest.entries[0].path, deep.join("Backup-101"));
        drop(db);
        fs::remove_dir_all(tmp)?;
        Ok(())
    }
}
