//! SQLite databases.
//!
//! The database is opened read-only and as "immutable": SQLite then takes no
//! locks and never creates a -wal, -shm or -journal file next to it.

use crate::model::{
    column_notice, sample_notice, stopped_notice, Cell, CellKind, Column, Control, Document, Error, Limits, Node, NodeKind, Table, View,
};
use crate::text;
use rusqlite::config::DbConfig;
use rusqlite::hooks::{AuthAction, AuthContext, Authorization};
use rusqlite::limits::Limit;
use rusqlite::types::ValueRef;
use rusqlite::{Connection, ErrorCode, OpenFlags};
use std::fs::File;
use std::io::{ErrorKind, Read};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Longer texts are not loaded; the cell tells their size.
const MAX_TEXT: u64 = 1_000_000;
const MAX_TABLES: usize = 5000;
/// For counting rows, which reads the whole table.
const COUNT_TIME: Duration = Duration::from_millis(400);

pub struct Database {
    connection: Connection,
    control: Arc<Control>,
    /// A second, shorter time limit, in milliseconds after `start`. 0: none.
    shorter: Arc<AtomicU64>,
    start: Instant,
    nodes: Vec<Node>,
    /// Without the names that are not UTF-8: SQLite can't be asked for those here.
    names: Vec<Option<String>>,
    without_count: Vec<bool>,
    notices: Vec<String>,
    information: Vec<(String, Cell)>,
}

impl Database {
    pub fn open(path: &Path, control: &Arc<Control>) -> Result<Self, Error> {
        let mut header = [0u8; 100];
        let mut file = File::open(path)?;
        let length = file.metadata()?.len();
        file.read_exact(&mut header).map_err(|_| Error::from("The database is incomplete."))?;
        let be32 = |i: usize| u32::from_be_bytes([header[i], header[i + 1], header[i + 2], header[i + 3]]);
        let page_size = match u16::from_be_bytes([header[16], header[17]]) {
            1 => 65536,
            n => u64::from(n),
        };
        let wal = header[18] == 2 || header[19] == 2;

        // Percent-encoding keeps ? and # in a name from being taken as options.
        let mut uri = String::from("file:");
        for &b in path.canonicalize().unwrap_or_else(|_| path.into()).as_os_str().as_bytes() {
            if b.is_ascii_alphanumeric() || b"/-_.~".contains(&b) {
                uri.push(b as char);
            } else {
                uri.push_str(&format!("%{b:02X}"));
            }
        }
        uri.push_str("?immutable=1&mode=ro");
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI | OpenFlags::SQLITE_OPEN_FULL_MUTEX;
        let mut connection = Connection::open_with_flags(&uri, flags).map_err(convert)?;
        let start = Instant::now();
        let shorter = Arc::new(AtomicU64::new(0));
        protect(&mut connection, control, &shorter, start).map_err(convert)?;

        let mut notices = Vec::new();
        match beside(path, "-wal") {
            Beside::Content => notices.push(
                "There is a -wal file next to this database. Recent changes in it are not shown.".to_string(),
            ),
            Beside::Unknown if wal => notices.push(
                "This database uses a write-ahead log (-wal file). If there is one next to it, recent changes are missing here.".to_string(),
            ),
            _ => {}
        }
        if matches!(beside(path, "-journal"), Beside::Content) {
            notices.push("There is a -journal file next to this database: a change was not finished, so the contents can be wrong.".into());
        }
        let pages = u64::from(be32(28));
        // The page count in the header is only valid if these two numbers agree.
        if page_size > 0 && be32(24) == be32(92) && pages > length.div_ceil(page_size) {
            notices.push("The database is incomplete: its end is missing.".into());
        }

        let mut this = Database {
            connection,
            control: control.clone(),
            shorter,
            start,
            nodes: Vec::new(),
            names: Vec::new(),
            without_count: Vec::new(),
            notices,
            information: Vec::new(),
        };
        let hidden = match this.list() {
            Ok(hidden) => hidden,
            Err(Error::Message(m)) => {
                let wal_only = wal && pages <= 1 && !this.notices.is_empty();
                return Err(if wal_only { "All data of this database is still in its -wal file, which can't be shown.".into() } else { Error::Message(m) });
            }
            Err(e) => return Err(e),
        };
        let encoding = match be32(56) {
            2 => "UTF-16 (little-endian)",
            3 => "UTF-16 (big-endian)",
            _ => "UTF-8",
        };
        let mut rows = vec![
            ("Format".to_string(), Cell::text("SQLite 3")),
            ("File size".into(), Cell::text(text::size(length))),
            ("Tables".into(), Cell::number(this.nodes.iter().filter(|n| n.kind == NodeKind::Table).count())),
            ("Views".into(), Cell::number(this.nodes.iter().filter(|n| n.kind == NodeKind::View).count())),
        ];
        if hidden > 0 {
            rows.push(("Internal tables (not listed)".into(), Cell::number(hidden)));
        }
        rows.push(("Page size".into(), Cell::text(text::size(page_size))));
        rows.push(("Text encoding".into(), Cell::text(encoding)));
        rows.push(("Journal".into(), Cell::text(if wal { "Write-ahead log (WAL)" } else { "Rollback journal" })));
        rows.push(("User version".into(), Cell::number(be32(60) as i32)));
        rows.push(("Application ID".into(), Cell::text(format!("0x{:08x}", be32(68)))));
        let v = be32(96);
        if v > 0 {
            rows.push(("Written by SQLite".into(), Cell::text(format!("{}.{}.{}", v / 1_000_000, v / 1000 % 1000, v % 1000))));
        }
        this.information = rows;
        this.names.push(None);
        this.without_count.push(false);
        this.nodes.push(node(NodeKind::Information, "Information", "", false));
        Ok(this)
    }

    /// Fills `nodes`; returns the number of internal tables.
    fn list(&mut self) -> Result<usize, Error> {
        let mut hidden = 0;
        let mut statement = self
            .connection
            .prepare("SELECT name, type FROM pragma_table_list WHERE schema = 'main' ORDER BY type = 'view', name COLLATE NOCASE")
            .map_err(convert)?;
        let mut rows = statement.query([]).map_err(convert)?;
        let mut extra = 0usize;
        while let Some(row) = rows.next().map_err(convert)? {
            let bytes = |i: usize| match row.get_ref(i) {
                Ok(ValueRef::Text(t)) => t,
                _ => b"".as_slice(),
            };
            let exact = std::str::from_utf8(bytes(0)).ok().map(String::from);
            let (name, kind) = (String::from_utf8_lossy(bytes(0)), String::from_utf8_lossy(bytes(1)));
            if kind == "shadow" || name.to_ascii_lowercase().starts_with("sqlite_") {
                hidden += 1;
                continue;
            }
            if self.nodes.len() == MAX_TABLES {
                extra += 1;
                continue;
            }
            let (kind, detail) = match kind.as_ref() {
                "view" => (NodeKind::View, "view"),
                "virtual" => (NodeKind::Table, "virtual"),
                _ => (NodeKind::Table, ""),
            };
            let detail = if exact.is_some() { detail } else { "can't be read" };
            self.nodes.push(node(kind, &name, detail, exact.is_some()));
            self.without_count.push(false);
            self.names.push(exact);
        }
        if extra > 0 {
            self.notices.push(format!("{} more tables are not listed.", text::grouped(extra as u64)));
        }
        Ok(hidden)
    }

    fn columns(&self, name: &str) -> Result<Vec<SqlColumn>, Error> {
        let mut statement = self
            .connection
            .prepare("SELECT name, type, \"notnull\", dflt_value, pk, hidden FROM pragma_table_xinfo(?1) WHERE hidden <> 1 ORDER BY cid")
            .map_err(convert)?;
        let rows = statement
            .query_map([name], |row| {
                let string = |i: usize| -> rusqlite::Result<Option<String>> {
                    Ok(match row.get_ref(i)? {
                        ValueRef::Text(t) => Some(String::from_utf8_lossy(t).into_owned()),
                        _ => None,
                    })
                };
                Ok(SqlColumn {
                    name: string(0)?.unwrap_or_default(),
                    kind: string(1)?.unwrap_or_default(),
                    not_null: row.get(2)?,
                    default: string(3)?,
                    key: row.get(4)?,
                    generated: row.get::<_, i64>(5)? >= 2,
                })
            })
            .map_err(convert)?;
        rows.collect::<rusqlite::Result<_>>().map_err(convert)
    }

    fn name(&self, index: usize) -> Result<String, Error> {
        self.names[index].clone().ok_or_else(|| "The name of this table is not valid text, so it can't be read.".into())
    }

    fn data(&mut self, index: usize, limits: &Limits) -> Result<Table, Error> {
        let name = self.name(index)?;
        let is_view = self.nodes[index].kind == NodeKind::View;
        let columns = self.columns(&name)?;
        if columns.is_empty() {
            return Err("This table has no columns that can be shown.".into());
        }
        let shown = &columns[..columns.len().min(limits.columns.max(1))];
        let mut table = Table {
            columns: shown.iter().map(|c| Column::new(text::name(&c.name), text::name(&c.kind))).collect(),
            first_row: Some(1),
            notices: self.notices.clone(),
            ..Table::default()
        };
        // The type goes first, so that large values stay in the file.
        let expressions = |generated: bool| -> String {
            let parts: Vec<String> = (shown.iter())
                .map(|c| {
                    if c.generated && !generated {
                        return "'unreadable', 0".into();
                    }
                    let c = quote(&c.name);
                    format!(
                        "typeof({c}), CASE WHEN typeof({c}) = 'blob' THEN length({c}) \
                         WHEN typeof({c}) = 'text' AND octet_length({c}) > {MAX_TEXT} THEN octet_length({c}) ELSE {c} END"
                    )
                })
                .collect();
            parts.join(", ")
        };
        let limit = limits.rows + 1;
        // A view is computed once, inside; its columns are then used several times.
        let source = if is_view { format!("(SELECT * FROM {} LIMIT {limit})", quote(&name)) } else { quote(&name) };
        let sql = |generated| format!("SELECT {} FROM {source} LIMIT {limit}", expressions(generated));
        let mut more = false;
        let mut stopped = None;
        {
            let mut statement = match self.connection.prepare(&sql(true)) {
                // A generated column can need a function of the program that made the file.
                Err(_) if shown.iter().any(|c| c.generated) => {
                    let statement = self.connection.prepare(&sql(false)).map_err(convert)?;
                    table.notices.push("The generated columns can't be computed here.".into());
                    statement
                }
                other => other.map_err(convert)?,
            };
            let mut rows = statement.query([]).map_err(convert)?;
            loop {
                match rows.next() {
                    Ok(None) => break,
                    Ok(Some(row)) => {
                        if table.row_count() == limits.rows {
                            more = true;
                            break;
                        }
                        for i in 0..shown.len() {
                            let kind = row.get_ref(2 * i).map_err(convert)?;
                            let value = row.get_ref(2 * i + 1).map_err(convert)?;
                            table.cells.push(cell(kind, value));
                        }
                    }
                    Err(e) => {
                        stopped = Some(self.reason(e));
                        break;
                    }
                }
            }
        }
        let complete = stopped.is_none();
        if let Some(error) = stopped {
            if error == Error::Cancelled || table.cells.is_empty() {
                return Err(error);
            }
            table.notices.push(stopped_notice(&error));
        }
        let size = text::count(columns.len() as u64, "column", "columns");
        if more {
            let total = self.count(index, &name);
            table.summary = match &total {
                Total::Exact(n) => format!("{} · {size}", text::count(*n, "row", "rows")),
                Total::About(n) => format!("about {} · {size}", text::count(*n, "row", "rows")),
                Total::Unknown => format!("number of rows unknown · {size}"),
            };
            table.notices.push(sample_notice(limits.rows, if let Total::Exact(n) = total { Some(n) } else { None }));
        } else if complete {
            table.summary = format!("{} · {size}", text::count(table.row_count() as u64, "row", "rows"));
        } else {
            table.summary = size;
        }
        if shown.len() < columns.len() {
            table.notices.push(column_notice(shown.len(), columns.len()));
        }
        Ok(table.align())
    }

    fn structure(&self, index: usize) -> Result<Table, Error> {
        let columns = self.columns(&self.name(index)?)?;
        let mut table = Table::list(&["Column", "Type", "Key", "Not null", "Default"]);
        for c in &columns {
            let kind = if c.generated { format!("{} (generated)", c.kind) } else { c.kind.clone() };
            table.cells.extend([
                Cell::text(text::name(&c.name)),
                Cell::text(text::name(kind.trim())),
                Cell::text(match c.key {
                    0 => String::new(),
                    1 => "primary key".into(),
                    n => format!("primary key, part {n}"),
                }),
                Cell::text(if c.not_null { "yes" } else { "" }),
                Cell::text(c.default.as_deref().map(text::cell).unwrap_or_default()),
            ]);
        }
        table.summary = text::count(columns.len() as u64, "column", "columns");
        table.notices.clone_from(&self.notices);
        Ok(table)
    }

    /// The exact number when counting is quick, else what ANALYZE noted.
    fn count(&mut self, index: usize, name: &str) -> Total {
        if !self.without_count[index] {
            self.shorter.store((self.start.elapsed() + COUNT_TIME).as_millis() as u64, Ordering::Relaxed);
            let count = self.connection.query_row(&format!("SELECT COUNT(*) FROM {}", quote(name)), [], |r| r.get::<_, i64>(0));
            self.shorter.store(0, Ordering::Relaxed);
            if let Ok(n) = count {
                return Total::Exact(n.max(0) as u64);
            }
            self.without_count[index] = true;
        }
        let noted = self.connection.query_row("SELECT stat FROM sqlite_stat1 WHERE tbl = ?1 LIMIT 1", [name], |r| r.get::<_, String>(0));
        match noted.ok().and_then(|s| s.split(' ').next().and_then(|n| n.parse().ok())) {
            Some(n) => Total::About(n),
            None => Total::Unknown,
        }
    }

    /// Why a statement ended early.
    fn reason(&self, e: rusqlite::Error) -> Error {
        if e.sqlite_error_code() == Some(ErrorCode::OperationInterrupted) {
            return self.control.check().err().unwrap_or(Error::TimedOut);
        }
        convert(e)
    }
}

impl Document for Database {
    fn format(&self) -> &'static str {
        "SQLite"
    }
    fn nodes(&self) -> &[Node] {
        &self.nodes
    }
    fn first(&self) -> usize {
        0
    }
    fn table(&mut self, node: usize, view: View, limits: &Limits) -> Result<Table, Error> {
        if self.nodes[node].kind == NodeKind::Information {
            let mut table = Table::information(self.information.clone());
            table.notices.clone_from(&self.notices);
            return Ok(table);
        }
        let result = match view {
            View::Data => self.data(node, limits),
            View::Structure => self.structure(node),
        };
        // An interrupted statement can fail anywhere; say why.
        result.map_err(|e| self.control.check().err().filter(|_| matches!(&e, Error::Message(m) if m.contains("interrupted"))).unwrap_or(e))
    }
}

enum Total {
    Exact(u64),
    About(u64),
    Unknown,
}

struct SqlColumn {
    name: String,
    kind: String,
    not_null: bool,
    default: Option<String>,
    key: i64,
    generated: bool,
}

/// Everything that a hostile database could use is off or limited.
fn protect(connection: &mut Connection, control: &Arc<Control>, shorter: &Arc<AtomicU64>, start: Instant) -> rusqlite::Result<()> {
    connection.set_db_config(DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true)?;
    connection.set_db_config(DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA, false)?;
    connection.set_db_config(DbConfig::SQLITE_DBCONFIG_ENABLE_TRIGGER, false)?;
    connection.set_db_config(DbConfig::SQLITE_DBCONFIG_ENABLE_FTS3_TOKENIZER, false)?;
    // SQLite calls the whole database malformed when one view exceeds a limit for
    // its text, so those limits stay as other programs have them.
    for (limit, value) in [
        (Limit::SQLITE_LIMIT_LENGTH, 64 << 20),
        (Limit::SQLITE_LIMIT_SQL_LENGTH, 4 << 20),
        (Limit::SQLITE_LIMIT_EXPR_DEPTH, 1000),
        (Limit::SQLITE_LIMIT_COMPOUND_SELECT, 500),
        (Limit::SQLITE_LIMIT_VDBE_OP, 250_000),
        (Limit::SQLITE_LIMIT_FUNCTION_ARG, 1000),
        (Limit::SQLITE_LIMIT_ATTACHED, 0),
        (Limit::SQLITE_LIMIT_LIKE_PATTERN_LENGTH, 100),
        (Limit::SQLITE_LIMIT_TRIGGER_DEPTH, 10),
        (Limit::SQLITE_LIMIT_WORKER_THREADS, 0),
    ] {
        connection.set_limit(limit, value)?;
    }
    // Sorting in a view must not write a file, and must not take all memory.
    connection.execute_batch(
        "PRAGMA temp_store = MEMORY; PRAGMA mmap_size = 0; PRAGMA cell_size_check = ON; PRAGMA query_only = ON; PRAGMA hard_heap_limit = 536870912;",
    )?;
    let (control, shorter) = (control.clone(), shorter.clone());
    connection.progress_handler(
        2000,
        Some(move || {
            let limit = shorter.load(Ordering::Relaxed);
            control.check().is_err() || (limit > 0 && start.elapsed().as_millis() as u64 > limit)
        }),
    )?;
    // Virtual tables such as R*Tree prepare statements that write, but the file is
    // read-only. What must not run at all is refused here.
    connection.authorizer(Some(|context: AuthContext<'_>| match context.action {
        AuthAction::Attach { .. } | AuthAction::Detach { .. } | AuthAction::Transaction { .. } | AuthAction::Savepoint { .. } => Authorization::Deny,
        AuthAction::Function { function_name } if function_name.eq_ignore_ascii_case("load_extension") => Authorization::Deny,
        AuthAction::Pragma { pragma_name, .. }
            if !["table_list", "table_xinfo", "data_version", "page_size"].iter().any(|p| pragma_name.eq_ignore_ascii_case(p)) =>
        {
            Authorization::Deny
        }
        _ => Authorization::Allow,
    }))?;
    Ok(())
}

enum Beside {
    Nothing,
    Content,
    /// The sandbox does not let us look.
    Unknown,
}

fn beside(path: &Path, suffix: &str) -> Beside {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    match std::fs::metadata(name) {
        Ok(meta) if meta.len() > 0 => Beside::Content,
        Ok(_) => Beside::Nothing,
        Err(e) if e.kind() == ErrorKind::NotFound => Beside::Nothing,
        Err(_) => Beside::Unknown,
    }
}

fn node(kind: NodeKind, name: &str, detail: &str, table: bool) -> Node {
    Node { depth: 0, kind, name: text::name(name), detail: detail.into(), structure: if table { "Columns" } else { "" }, has_data: true }
}

fn quote(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

fn cell(kind: ValueRef<'_>, value: ValueRef<'_>) -> Cell {
    let kind = if let ValueRef::Text(t) = kind { t } else { b"" };
    match (kind, value) {
        (b"unreadable", _) => Cell::new(CellKind::Bad, "can't be read"),
        (b"blob", ValueRef::Integer(n)) => Cell::blob(n.max(0) as u64),
        (b"text", ValueRef::Integer(n)) => Cell::new(CellKind::Blob, format!("text, {}", text::size(n.max(0) as u64))),
        (_, ValueRef::Null) => Cell::null(),
        (_, ValueRef::Integer(n)) => Cell::number(n),
        (_, ValueRef::Real(x)) => Cell::number(format_args!("{x:?}")),
        (_, ValueRef::Text(t)) => Cell::text(text::from_bytes(t)),
        (_, ValueRef::Blob(b)) => Cell::blob(b.len() as u64),
    }
}

fn convert(e: rusqlite::Error) -> Error {
    match e.sqlite_error_code() {
        Some(ErrorCode::DatabaseCorrupt) => "The database is damaged.".into(),
        Some(ErrorCode::NotADatabase) => "The database is damaged or encrypted.".into(),
        Some(ErrorCode::OutOfMemory) => "This needs too much memory.".into(),
        Some(ErrorCode::TooBig) => "A value is too large to show.".into(),
        Some(ErrorCode::AuthorizationForStatementDenied) => "This table or view uses something that is not allowed in a preview.".into(),
        _ => {
            let text = match e {
                rusqlite::Error::SqliteFailure(_, Some(m)) => m,
                rusqlite::Error::SqlInputError { msg, .. } => msg,
                other => other.to_string(),
            };
            Error::Message(format!("SQLite reports: {}.", text::clean(&text, 200)))
        }
    }
}
