//! Finds out what a file is from its bytes. Names say little: ".db" and ".hdf"
//! are used for many formats.

use crate::model::Error;
use std::fs::File;
use std::os::unix::fs::FileExt;
use std::path::Path;

pub enum Format {
    Sqlite,
    Parquet,
    Hdf5,
}

const HDF5: &[u8; 8] = b"\x89HDF\r\n\x1a\n";

pub fn sniff(path: &Path) -> Result<Format, Error> {
    let file = File::open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err("This is not a file.".into());
    }
    let length = meta.len();
    let mut head = [0u8; 32];
    let n = read(&file, &mut head, 0)?;
    let head = &head[..n];
    if head.is_empty() {
        return Err("The file is empty.".into());
    }
    if head.starts_with(b"SQLite format 3\0") {
        return Ok(Format::Sqlite);
    }
    if head.starts_with(b"PAR1") {
        let mut tail = [0u8; 4];
        if length < 12 || read(&file, &mut tail, length - 4)? != 4 || (&tail != b"PAR1" && &tail != b"PARE") {
            return Err("This Parquet file is incomplete: its end is missing.".into());
        }
        return if &tail == b"PARE" { Err("This Parquet file is encrypted.".into()) } else { Ok(Format::Parquet) };
    }
    if head.starts_with(b"PARE") {
        return Err("This Parquet file is encrypted.".into());
    }
    // An HDF5 file can start with a block for other uses, of 512 bytes or a double of that.
    let mut offset = 0;
    while offset < length.min(1 << 40) {
        let mut magic = [0u8; 8];
        if read(&file, &mut magic, offset)? == 8 && &magic == HDF5 {
            return Ok(Format::Hdf5);
        }
        offset = if offset == 0 { 512 } else { offset * 2 };
    }
    let word = |i: usize| head.get(i..i + 4).unwrap_or_default();
    Err(match head {
        h if h.starts_with(&[0x0e, 0x03, 0x13, 0x01]) => "This is an HDF4 file. Only HDF5 files can be shown.",
        h if h.starts_with(b"CDF\x01") || h.starts_with(b"CDF\x02") || h.starts_with(b"CDF\x05") => {
            "This is a classic NetCDF file. Only NetCDF-4 files, which are HDF5 files, can be shown."
        }
        h if h.starts_with(b"** This file contains an SQLite 2") => "This is a database of SQLite 2. Only SQLite 3 can be shown.",
        _ if word(8) == b"DUCK" => "This is a DuckDB database, not an SQLite database.",
        _ if [[0x62, 0x31, 5, 0], [0x61, 0x15, 6, 0], [0, 5, 0x31, 0x62], [0, 6, 0x15, 0x61]].iter().any(|m| word(12) == m) => {
            "This is a Berkeley DB database, not an SQLite database."
        }
        _ => "This is not an SQLite, Parquet or HDF5 file. It can also be encrypted or damaged.",
    }
    .into())
}

fn read(file: &File, buffer: &mut [u8], offset: u64) -> Result<usize, Error> {
    let mut n = 0;
    while n < buffer.len() {
        match file.read_at(&mut buffer[n..], offset + n as u64) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(n)
}
