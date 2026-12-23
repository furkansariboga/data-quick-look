//! Reads data files for Data Quick Look: SQLite databases, Parquet and HDF5.
//!
//! [`open`] looks at the first bytes of a file, not at its name, and returns a
//! [`Document`]: a list of things to look at, each with a table. Only a sample of
//! the rows is read. Files are never changed, and they are not trusted: there are
//! limits for time, memory and depth, and errors come back as sentences.

mod alloc;
pub mod ffi;
mod format;
mod hdf5;
mod model;
mod parquet;
mod sniff;
mod sqlite;
mod text;

pub use model::{Cell, CellKind, Column, Control, Document, Error, Limits, Node, NodeKind, Table, View};

use std::path::Path;
use std::sync::Arc;

/// Opens a file and lists its contents.
pub fn open(path: &Path, control: &Arc<Control>) -> Result<Box<dyn Document>, Error> {
    match sniff::sniff(path)? {
        sniff::Format::Sqlite => Ok(Box::new(sqlite::Database::open(path, control)?)),
        sniff::Format::Parquet => Ok(Box::new(parquet::ParquetFile::open(path, control)?)),
        sniff::Format::Hdf5 => Ok(Box::new(hdf5::H5File::open(path, control)?)),
    }
}
