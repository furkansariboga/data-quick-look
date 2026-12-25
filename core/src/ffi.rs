//! The border to C: the interface in `include/data_core.h`. Except for the
//! allocator, all `unsafe` code of the crate is here.
//!
//! Every function trusts its caller to follow the header: pointers are either
//! null or valid, and handles are not used after they were freed.
#![allow(clippy::missing_safety_doc)] // the rules for callers are in core/include/data_core.h

use crate::model::{Control, Document, Error, Limits, Table, View};
use std::ffi::{c_char, c_int, CStr, CString, OsStr};
use std::os::unix::ffi::OsStrExt;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, Once};
use std::time::Duration;

const DAMAGED: &str = "The file is damaged.";

/// Runs `f` on a thread with a large stack, since nested data can go deep. A
/// panic must not unwind into C.
fn guard<T: Send>(f: impl FnOnce() -> Result<T, Error> + Send) -> Result<T, Error> {
    // The messages of panics are not for users, and contain paths of the source code.
    static QUIET: Once = Once::new();
    QUIET.call_once(|| std::panic::set_hook(Box::new(|_| {})));
    std::thread::scope(|scope| {
        let thread = std::thread::Builder::new().stack_size(16 << 20).spawn_scoped(scope, || catch_unwind(AssertUnwindSafe(f)));
        match thread.map(|t| t.join()) {
            Ok(Ok(Ok(result))) => result,
            Ok(_) => Err(DAMAGED.into()),
            Err(e) => Err(e.into()),
        }
    })
}

fn c_string(text: &str) -> CString {
    CString::new(text.replace('\0', "\u{fffd}")).unwrap_or_default()
}

#[repr(C)]
pub struct CNode {
    name: *const c_char,
    detail: *const c_char,
    structure: *const c_char,
    depth: u32,
    kind: u8,
}

/// `DQLDocument`
pub struct DocumentHandle {
    document: Mutex<Box<dyn Document>>,
    control: Arc<Control>,
    format: CString,
    first: usize,
    nodes: Vec<CNode>,
    _texts: Vec<CString>,
}

#[repr(C)]
pub struct CColumn {
    name: *const c_char,
    detail: *const c_char,
    numeric: bool,
}

#[repr(C)]
pub struct CCell {
    text: *const c_char,
    kind: u8,
}

#[repr(C)]
pub struct CTable {
    columns: *const CColumn,
    column_count: usize,
    cells: *const CCell,
    row_count: usize,
    first_row: i64,
    summary: *const c_char,
    notice: *const c_char,
}

/// `DQLTable`. `view` comes first: it is what C sees.
#[repr(C)]
pub struct TableHandle {
    view: CTable,
    columns: Vec<CColumn>,
    cells: Vec<CCell>,
    _texts: Vec<CString>,
}

fn keep(texts: &mut Vec<CString>, text: &str) -> *const c_char {
    texts.push(c_string(text));
    texts[texts.len() - 1].as_ptr()
}

/// Writes the message, cut to fit, and returns the status.
fn report(e: &Error, error: *mut c_char, size: usize) -> c_int {
    let text = e.to_string().replace('\0', "");
    if !error.is_null() && size > 0 {
        let mut n = text.len().min(size - 1);
        while !text.is_char_boundary(n) {
            n -= 1;
        }
        // SAFETY: n + 1 <= size.
        unsafe {
            std::ptr::copy_nonoverlapping(text.as_ptr().cast(), error, n);
            *error.add(n) = 0;
        }
    }
    if *e == Error::Cancelled { 2 } else { 1 }
}

fn seconds(value: f64) -> Duration {
    Duration::from_secs_f64(if value.is_finite() { value.clamp(0.01, 600.0) } else { 10.0 })
}

#[no_mangle]
pub unsafe extern "C" fn dql_open(path: *const c_char, limit: f64, out: *mut *mut DocumentHandle, error: *mut c_char, size: usize) -> c_int {
    // SAFETY: the caller passes a C string and a place for the result.
    let path = PathBuf::from(OsStr::from_bytes(unsafe { CStr::from_ptr(path) }.to_bytes()));
    unsafe { *out = std::ptr::null_mut() };
    let control = Arc::new(Control::new(seconds(limit)));
    match guard(|| crate::open(&path, &control)) {
        Ok(document) => {
            let mut texts = Vec::new();
            let nodes = document
                .nodes()
                .iter()
                .map(|n| CNode {
                    name: keep(&mut texts, &n.name),
                    detail: keep(&mut texts, &n.detail),
                    structure: keep(&mut texts, n.structure),
                    depth: n.depth,
                    kind: n.kind as u8,
                })
                .collect();
            let handle = DocumentHandle {
                format: c_string(document.format()),
                first: document.first(),
                document: Mutex::new(document),
                control,
                nodes,
                _texts: texts,
            };
            unsafe { *out = Box::into_raw(Box::new(handle)) };
            0
        }
        Err(e) => report(&e, error, size),
    }
}

#[no_mangle]
pub unsafe extern "C" fn dql_format(document: *const DocumentHandle) -> *const c_char {
    unsafe { &*document }.format.as_ptr()
}

#[no_mangle]
pub unsafe extern "C" fn dql_first(document: *const DocumentHandle) -> usize {
    unsafe { &*document }.first
}

#[no_mangle]
pub unsafe extern "C" fn dql_nodes(document: *const DocumentHandle, count: *mut usize) -> *const CNode {
    let document = unsafe { &*document };
    unsafe { *count = document.nodes.len() };
    document.nodes.as_ptr()
}

#[no_mangle]
pub unsafe extern "C" fn dql_cancel(document: *const DocumentHandle) {
    unsafe { &*document }.control.cancel();
}

#[no_mangle]
pub unsafe extern "C" fn dql_order(document: *const DocumentHandle) -> u64 {
    unsafe { &*document }.control.order()
}

#[no_mangle]
pub unsafe extern "C" fn dql_close(document: *mut DocumentHandle) {
    if !document.is_null() {
        let contents = unsafe { Box::from_raw(document) }.document;
        let _ = guard(|| {
            drop(contents);
            Ok(())
        });
    }
}

#[no_mangle]
pub unsafe extern "C" fn dql_table(
    document: *const DocumentHandle,
    node: usize,
    structure: bool,
    max_rows: usize,
    max_columns: usize,
    limit: f64,
    order: u64,
    out: *mut *const TableHandle,
    error: *mut c_char,
    size: usize,
) -> c_int {
    let handle = unsafe { &*document };
    unsafe { *out = std::ptr::null() };
    let limits = Limits { rows: max_rows.clamp(1, 100_000), columns: max_columns.clamp(1, 1000), time: seconds(limit) };
    handle.control.restart(order, limits.time);
    if node >= handle.nodes.len() {
        return report(&"There is no such table.".into(), error, size);
    }
    let document = &handle.document;
    let result = guard(|| {
        let mut document = document.lock().unwrap_or_else(|e| e.into_inner());
        document.table(node, if structure { View::Structure } else { View::Data }, &limits)
    });
    match result {
        Ok(table) => {
            unsafe { *out = Box::into_raw(pack(&table)) };
            0
        }
        Err(e) => report(&e, error, size),
    }
}

fn pack(table: &Table) -> Box<TableHandle> {
    let mut texts = Vec::with_capacity(table.cells.len() + 2 * table.columns.len() + 2);
    let columns: Vec<_> = table
        .columns
        .iter()
        .map(|c| CColumn { name: keep(&mut texts, &c.name), detail: keep(&mut texts, &c.detail), numeric: c.numeric })
        .collect();
    let cells: Vec<_> = table.cells.iter().map(|c| CCell { text: keep(&mut texts, &c.text), kind: c.kind as u8 }).collect();
    let view = CTable {
        columns: columns.as_ptr(),
        column_count: columns.len(),
        cells: cells.as_ptr(),
        row_count: table.row_count(),
        first_row: table.first_row.map_or(-1, |n| n as i64),
        summary: keep(&mut texts, &table.summary),
        notice: keep(&mut texts, &table.notices.join("\n")),
    };
    // Moving the vectors into the box does not move what they point to.
    Box::new(TableHandle { view, columns, cells, _texts: texts })
}

#[no_mangle]
pub unsafe extern "C" fn dql_table_free(table: *const TableHandle) {
    if !table.is_null() {
        let table = unsafe { Box::from_raw(table.cast_mut()) };
        debug_assert_eq!((table.columns.len(), table.cells.len()), (table.view.column_count, table.view.column_count * table.view.row_count));
    }
}
