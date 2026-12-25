//! What the readers have in common.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// A sentence for the user.
    Message(String),
    TimedOut,
    Cancelled,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Message(text) => f.write_str(text),
            Error::TimedOut => f.write_str("Reading took too long and was stopped."),
            Error::Cancelled => f.write_str("Cancelled."),
        }
    }
}

impl std::error::Error for Error {}

impl From<&str> for Error {
    fn from(text: &str) -> Self {
        Error::Message(text.into())
    }
}

impl From<String> for Error {
    fn from(text: String) -> Self {
        Error::Message(text)
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Message(format!("The file can't be read: {e}"))
    }
}

/// Ends work that takes too long, or that nobody waits for any more. The readers
/// ask it whenever they read from the file.
#[derive(Debug)]
pub struct Control {
    cancels: AtomicU64,
    /// The number of cancels when the current work was ordered.
    ordered: AtomicU64,
    deadline: Mutex<Instant>,
}

impl Control {
    pub fn new(limit: Duration) -> Self {
        Control { cancels: AtomicU64::new(0), ordered: AtomicU64::new(0), deadline: Mutex::new(Instant::now() + limit) }
    }

    /// For `restart`: a cancel after this call ends the work, even before it starts.
    pub fn order(&self) -> u64 {
        self.cancels.load(Ordering::Relaxed)
    }

    /// Starts the next piece of work.
    pub fn restart(&self, order: u64, limit: Duration) {
        self.ordered.store(order, Ordering::Relaxed);
        *self.deadline.lock().unwrap_or_else(|e| e.into_inner()) = Instant::now() + limit;
    }

    pub fn cancel(&self) {
        self.cancels.fetch_add(1, Ordering::Relaxed);
    }

    pub fn check(&self) -> Result<(), Error> {
        if self.cancels.load(Ordering::Relaxed) != self.ordered.load(Ordering::Relaxed) {
            Err(Error::Cancelled)
        } else if Instant::now() > *self.deadline.lock().unwrap_or_else(|e| e.into_inner()) {
            Err(Error::TimedOut)
        } else {
            Ok(())
        }
    }
}

/// How much of a table is read.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub rows: usize,
    pub columns: usize,
    pub time: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { rows: 1000, columns: 200, time: Duration::from_secs(5) }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum NodeKind {
    Table,
    View,
    Group,
    Dataset,
    Columns,
    RowGroups,
    Information,
}

/// One entry of the sidebar.
#[derive(Debug, Clone)]
pub struct Node {
    pub depth: u32,
    pub kind: NodeKind,
    pub name: String,
    /// Short and gray, next to the name.
    pub detail: String,
    /// The name of the second table, for example "Columns". Empty: there is none.
    pub structure: &'static str,
    /// False for an HDF5 group, which has nothing but attributes.
    pub has_data: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    Data,
    Structure,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum CellKind {
    Text,
    Number,
    Null,
    /// Bytes, of which only the size is shown.
    Blob,
    /// Could not be read.
    Bad,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cell {
    pub kind: CellKind,
    pub text: String,
}

impl Cell {
    pub fn new(kind: CellKind, text: impl Into<String>) -> Self {
        Cell { kind, text: text.into() }
    }
    pub fn text(text: impl Into<String>) -> Self {
        Cell::new(CellKind::Text, text)
    }
    pub fn number(value: impl std::fmt::Display) -> Self {
        Cell::new(CellKind::Number, value.to_string())
    }
    pub fn null() -> Self {
        Cell::new(CellKind::Null, "NULL")
    }
    pub fn blob(size: u64) -> Self {
        Cell::new(CellKind::Blob, crate::text::size(size))
    }
}

#[derive(Debug, Clone, Default)]
pub struct Column {
    pub name: String,
    pub detail: String,
    pub numeric: bool,
}

impl Column {
    pub fn new(name: impl Into<String>, detail: impl Into<String>) -> Self {
        Column { name: name.into(), detail: detail.into(), numeric: false }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Table {
    pub columns: Vec<Column>,
    /// Row by row; its length is a multiple of the number of columns.
    pub cells: Vec<Cell>,
    /// The number of the first row, or none for lists that have no row numbers.
    pub first_row: Option<u64>,
    /// How large the whole table is.
    pub summary: String,
    /// What the user must know about what is shown, for example that it is a sample.
    pub notices: Vec<String>,
}

impl Table {
    pub fn row_count(&self) -> usize {
        self.cells.len().checked_div(self.columns.len()).unwrap_or(0)
    }

    pub fn list(columns: &[&str]) -> Self {
        Table { columns: columns.iter().map(|c| Column::new(*c, "")).collect(), ..Table::default() }
    }

    /// Two columns, for names and values.
    pub fn information(rows: Vec<(String, Cell)>) -> Self {
        let mut table = Table::list(&["Name", "Value"]);
        table.cells = rows.into_iter().flat_map(|(name, value)| [Cell::text(name), value]).collect();
        table
    }

    /// Numbers are right-aligned, and the title of a column goes with them.
    pub fn align(mut self) -> Self {
        let width = self.columns.len();
        for (i, column) in self.columns.iter_mut().enumerate() {
            let mut kinds = self.cells.iter().skip(i).step_by(width).map(|c| c.kind).filter(|k| *k != CellKind::Null).peekable();
            column.numeric = kinds.peek().is_some() && kinds.all(|k| k == CellKind::Number);
        }
        self
    }
}

pub trait Document: Send {
    /// For example "SQLite".
    fn format(&self) -> &'static str;
    fn nodes(&self) -> &[Node];
    /// The entry to show first.
    fn first(&self) -> usize;
    /// The caller has started `Control` with the time limit.
    fn table(&mut self, node: usize, view: View, limits: &Limits) -> Result<Table, Error>;
}

/// The sentence about a sample.
pub fn sample_notice(shown: usize, total: Option<u64>) -> String {
    match total {
        Some(total) => format!("Sample: the first {} of {} rows.", crate::text::grouped(shown as u64), crate::text::grouped(total)),
        None => format!("Sample: the first {} rows.", crate::text::grouped(shown as u64)),
    }
}

pub fn column_notice(shown: usize, total: usize) -> String {
    format!("The first {shown} of {} columns are shown.", crate::text::grouped(total as u64))
}

/// What to say when reading ended early; the rows before that are still shown.
pub fn stopped_notice(error: &Error) -> String {
    match error {
        Error::TimedOut => "Reading took too long, so only a part is shown.".into(),
        other => format!("Reading stopped here. {other}"),
    }
}
