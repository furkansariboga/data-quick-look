//! Parquet files. Reads the pages that hold the first rows, and nothing else.

use crate::model::{
    column_notice, sample_notice, stopped_notice, Cell, CellKind, Column, Control, Document, Error, Limits, Node, NodeKind, Table, View,
};
use crate::{format, text};
use bytes::Bytes;
use parquet::basic::{ConvertedType, LogicalType, Repetition, TimeUnit, Type as Physical};
use parquet::data_type::Decimal;
use parquet::errors::ParquetError;
use parquet::bloom_filter::Sbbf;
use parquet::column::page::{Page, PageMetadata, PageReader};
use parquet::file::metadata::RowGroupMetaData;
use parquet::file::reader::{ChunkReader, FileReader, Length, RowGroupReader};
use parquet::file::serialized_reader::SerializedFileReader;
use parquet::record::reader::{ReaderIter, RowIter, TreeBuilder};
use parquet::record::Field;
use parquet::schema::types::{SchemaDescriptor, Type, TypePtr};
use std::fs::File;
use std::io::{BufReader, Read};
use std::ops::Range;
use std::os::unix::fs::FileExt;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

const MAX_DEPTH: usize = 40;
/// Bytes that one column unpacks at once, if pages are small enough.
const AT_ONCE: i64 = 16 << 20;
/// Elements of lists that one column reads at once.
const ELEMENTS_AT_ONCE: i64 = 1_000_000;
/// Of lists, that are read before the next row is complete.
const MAX_ELEMENTS: u64 = 5_000_000;
const MAX_MEMORY: usize = 1200 << 20;
const DAMAGED: &str = "The Parquet file is damaged.";

pub struct ParquetFile {
    reader: SerializedFileReader<Source>,
    control: Arc<Control>,
    nodes: Vec<Node>,
    length: u64,
}

/// The file, read only where the reader asks for it and as long as there is time.
#[derive(Clone)]
struct Source {
    file: Arc<File>,
    length: u64,
    control: Arc<Control>,
}

struct Cursor {
    source: Source,
    offset: u64,
}

impl Read for Cursor {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.source.control.check().map_err(std::io::Error::other)?;
        let n = self.source.file.read_at(buffer, self.offset)?;
        self.offset += n as u64;
        Ok(n)
    }
}

impl Length for Source {
    fn len(&self) -> u64 {
        self.length
    }
}

impl ChunkReader for Source {
    type T = BufReader<Cursor>;

    fn get_read(&self, start: u64) -> Result<Self::T, ParquetError> {
        Ok(BufReader::new(Cursor { source: self.clone(), offset: start }))
    }

    fn get_bytes(&self, start: u64, length: usize) -> Result<Bytes, ParquetError> {
        self.control.check().map_err(|e| ParquetError::External(Box::new(e)))?;
        if start.checked_add(length as u64).is_none_or(|end| end > self.length) {
            return Err(ParquetError::EOF("beyond the end of the file".into()));
        }
        let mut buffer = vec![0; length];
        self.file.read_exact_at(&mut buffer, start)?;
        Ok(buffer.into())
    }
}

impl ParquetFile {
    pub fn open(path: &Path, control: &Arc<Control>) -> Result<Self, Error> {
        let file = File::open(path)?;
        let length = file.metadata()?.len();
        let source = Source { file: Arc::new(file), length, control: control.clone() };
        let reader = quiet(|| SerializedFileReader::new(source)).map_err(|e| control.check().err().unwrap_or(e))?;
        let meta = reader.metadata();
        let schema = meta.file_metadata().schema();
        if depth(schema) > MAX_DEPTH {
            return Err("The columns of this file are nested too deeply to show.".into());
        }
        let node = |kind, name: &str, detail: String| Node { depth: 0, kind, name: name.into(), detail, structure: "", has_data: true };
        let nodes = vec![
            node(NodeKind::Table, "Data", String::new()),
            node(NodeKind::Columns, "Columns", text::grouped(schema.get_fields().len() as u64)),
            node(NodeKind::RowGroups, "Row groups", text::grouped(meta.num_row_groups() as u64)),
            node(NodeKind::Information, "Information", String::new()),
        ];
        Ok(ParquetFile { reader, control: control.clone(), nodes, length })
    }

    fn fields(&self) -> &[TypePtr] {
        self.reader.metadata().file_metadata().schema().get_fields()
    }

    fn data(&self, limits: &Limits) -> Result<Table, Error> {
        let fields = self.fields();
        if fields.is_empty() {
            return Err("This file has no columns.".into());
        }
        let shown = &fields[..fields.len().min(limits.columns.max(1))];
        let total = self.reader.metadata().file_metadata().num_rows().max(0) as u64;
        let mut table = Table {
            columns: shown.iter().map(|f| Column::new(text::name(f.name()), text::clean(&type_name(f, 0), 80))).collect(),
            first_row: Some(1),
            summary: format!("{} · {}", text::count(total, "row", "rows"), text::count(fields.len() as u64, "column", "columns")),
            ..Table::default()
        };
        let mut failed = vec![None; shown.len()];
        if let Some(error) = self.rows(shown.len(), limits.rows, &mut table.cells, &mut failed) {
            if error == Error::Cancelled || table.cells.is_empty() {
                return Err(error);
            }
            table.notices.push(stopped_notice(&error));
        }
        let names: Vec<_> = shown.iter().zip(&failed).filter(|(_, e)| e.is_some()).map(|(f, _)| text::name(f.name())).collect();
        if let Some(reason) = failed.iter().flatten().next() {
            table.notices.push(format!("These columns can't be read completely: {}. {reason}", text::clean(&names.join(", "), 200)));
        }
        let count = table.row_count();
        if (count as u64) < total {
            table.notices.push(sample_notice(count, Some(total)));
        }
        if shown.len() < fields.len() {
            table.notices.push(column_notice(shown.len(), fields.len()));
        }
        Ok(table.align())
    }

    /// Appends the first rows; returns why it ended early. A column that can't be
    /// read does not hide the others: `failed` tells why.
    fn rows(&self, shown: usize, limit: usize, cells: &mut Vec<Cell>, failed: &mut [Option<Error>]) -> Option<Error> {
        let fields = self.fields();
        let mut left = limit;
        for index in 0..self.reader.num_row_groups() {
            let count = self.reader.metadata().row_group(index).num_rows().max(0) as u64;
            if left == 0 {
                break;
            }
            if count == 0 {
                continue;
            }
            let group = match quiet(|| self.reader.get_row_group(index)) {
                Ok(g) => g,
                Err(e) => return Some(self.control.check().err().unwrap_or(e)),
            };
            // One reader for each column. The library finds columns by their names,
            // which need not be unique.
            let mut first_leaf = 0;
            let mut readers = Vec::with_capacity(shown);
            for (field, failed) in fields[..shown].iter().zip(failed.iter_mut()) {
                if let Err(e) = self.control.check() {
                    return Some(e);
                }
                let leaves = leaves(field);
                let complete = Arc::new(AtomicU64::new(0));
                let reader = match failed {
                    Some(_) => None,
                    None => quiet(|| column(group.as_ref(), field, first_leaf..first_leaf + leaves, left, &self.control, &complete))
                        .map_err(|e| *failed = Some(e))
                        .ok()
                        .map(|r| (r, complete)),
                };
                readers.push(reader);
                first_leaf += leaves;
            }
            for _ in 0..usize::try_from(count).unwrap_or(usize::MAX).min(left) {
                let start = cells.len();
                for ((field, reader), failed) in fields.iter().zip(&mut readers).zip(failed.iter_mut()) {
                    let value = reader.as_mut().map(|(r, complete)| {
                        let row = quiet(|| r.next().transpose());
                        complete.fetch_add(1, Ordering::Relaxed);
                        row
                    });
                    cells.push(match value {
                        Some(Ok(Some(row))) => match row.get_column_iter().next() {
                            Some((_, value)) => cell(value, field),
                            None => Cell::null(),
                        },
                        other => {
                            if let Some(result) = other {
                                *failed = Some(result.err().unwrap_or_else(|| DAMAGED.into()));
                                *reader = None;
                            }
                            Cell::new(CellKind::Bad, "can't be read")
                        }
                    });
                }
                let error = self.control.check().err().or_else(|| if failed.contains(&None) { None } else { failed[0].take() });
                if error.is_some() {
                    cells.truncate(start);
                    return error;
                }
                left -= 1;
            }
        }
        None
    }

    fn columns(&self) -> Table {
        let meta = self.reader.metadata();
        let mut table = Table::list(&["Column", "Type", "Stored as", "Nulls allowed", "Compression", "Encodings", "Size in file"]);
        let leaves = meta.file_metadata().schema_descr().columns();
        for (i, leaf) in leaves.iter().enumerate().take(2000) {
            let mut size = 0u64;
            let mut codecs = Vec::new();
            let mut encodings = Vec::new();
            for group in meta.row_groups().iter().take(1000) {
                let Some(chunk) = group.columns().get(i) else { continue };
                size = size.saturating_add(chunk.compressed_size().max(0) as u64);
                add(&mut codecs, codec(&format!("{:?}", chunk.compression())));
                chunk.encodings().for_each(|e| add(&mut encodings, format!("{e:?}")));
            }
            table.cells.extend([
                Cell::text(text::name(&leaf.path().string())),
                Cell::text(text::name(&type_name(leaf.self_type(), 0))),
                Cell::text(physical(leaf.self_type())),
                Cell::text(if leaf.max_def_level() > 0 { "yes" } else { "no" }),
                Cell::text(codecs.join(", ")),
                Cell::text(encodings.join(", ")),
                Cell::new(CellKind::Number, text::size(size)),
            ]);
        }
        table.summary = text::count(leaves.len() as u64, "stored column", "stored columns");
        if leaves.len() > 2000 {
            table.notices.push(format!("The first 2,000 of {} columns are listed.", text::grouped(leaves.len() as u64)));
        }
        table.align()
    }

    fn row_groups(&self) -> Table {
        let groups = self.reader.metadata().row_groups();
        let mut table = Table::list(&["Rows", "Size in file", "Size unpacked"]);
        table.first_row = Some(1);
        for g in groups.iter().take(2000) {
            table.cells.extend([
                Cell::number(text::grouped(g.num_rows().max(0) as u64)),
                Cell::new(CellKind::Number, text::size(g.compressed_size().max(0) as u64)),
                Cell::new(CellKind::Number, text::size(g.total_byte_size().max(0) as u64)),
            ]);
        }
        table.summary = text::count(groups.len() as u64, "row group", "row groups");
        if groups.len() > 2000 {
            table.notices.push(sample_notice(2000, Some(groups.len() as u64)));
        }
        table.align()
    }

    fn information(&self) -> Table {
        let meta = self.reader.metadata();
        let file = meta.file_metadata();
        let mut rows = vec![
            ("Format".to_string(), Cell::text(format!("Parquet, version {}", file.version()))),
            ("File size".into(), Cell::text(text::size(self.length))),
            ("Rows".into(), Cell::text(text::grouped(file.num_rows().max(0) as u64))),
            ("Columns".into(), Cell::text(text::grouped(file.schema().get_fields().len() as u64))),
            ("Row groups".into(), Cell::text(text::grouped(meta.num_row_groups() as u64))),
        ];
        if let Some(writer) = file.created_by() {
            rows.push(("Written by".into(), Cell::text(text::cell(writer))));
        }
        for pair in file.key_value_metadata().into_iter().flatten().take(500) {
            let value = pair.value.as_deref().unwrap_or_default();
            // A copy of the schema in Arrow's own binary form.
            let value = if pair.key == "ARROW:schema" { Cell::blob(value.len() as u64) } else { Cell::text(text::cell(value)) };
            rows.push((text::name(&pair.key), value));
        }
        Table::information(rows)
    }
}

impl Document for ParquetFile {
    fn format(&self) -> &'static str {
        "Parquet"
    }
    fn nodes(&self) -> &[Node] {
        &self.nodes
    }
    fn first(&self) -> usize {
        0
    }
    fn table(&mut self, node: usize, _view: View, limits: &Limits) -> Result<Table, Error> {
        match self.nodes[node].kind {
            NodeKind::Columns => Ok(self.columns()),
            NodeKind::RowGroups => Ok(self.row_groups()),
            NodeKind::Information => Ok(self.information()),
            _ => self.data(limits),
        }
    }
}

/// A reader for one column of a row group, with everything that is inside of it.
/// `complete` counts the rows that it gave.
fn column(
    group: &dyn RowGroupReader,
    field: &TypePtr,
    leaves: Range<usize>,
    rows: usize,
    control: &Arc<Control>,
    complete: &Arc<AtomicU64>,
) -> Result<ReaderIter, ParquetError> {
    let schema = Type::group_type_builder("schema").with_fields(vec![field.clone()]).build()?;
    let schema = Arc::new(SchemaDescriptor::new(Arc::new(schema)));
    let chunks = group.metadata().columns().get(leaves.clone()).ok_or_else(|| ParquetError::General("missing columns".into()))?;
    let size: i64 = chunks.iter().fold(0, |n, c| n.saturating_add(c.uncompressed_size().max(0)));
    let meta = RowGroupMetaData::builder(schema.clone()).set_num_rows(group.metadata().num_rows()).set_column_metadata(chunks.to_vec()).build()?;
    // Long texts and long lists are read in small batches.
    let count = group.metadata().num_rows().max(1);
    let elements = chunks.iter().map(|c| c.num_values()).max().unwrap_or(0);
    let batch = (AT_ONCE / (size / count).max(1)).min(ELEMENTS_AT_ONCE / (elements / count).max(1));
    let part = Part { group, meta, first: leaves.start, control, complete };
    TreeBuilder::new().with_batch_size((batch.clamp(1, 1024) as usize).min(rows)).as_iter(schema, &part)
}

/// Some columns of a row group, as if there were no others.
struct Part<'a> {
    group: &'a dyn RowGroupReader,
    meta: RowGroupMetaData,
    first: usize,
    control: &'a Arc<Control>,
    complete: &'a Arc<AtomicU64>,
}

impl RowGroupReader for Part<'_> {
    fn metadata(&self) -> &RowGroupMetaData {
        &self.meta
    }
    fn num_columns(&self) -> usize {
        self.meta.num_columns()
    }
    fn get_column_page_reader(&self, i: usize) -> Result<Box<dyn PageReader>, ParquetError> {
        let repeated = self.meta.column(i).column_descr().max_rep_level() > 0;
        Ok(Box::new(Pages {
            inner: self.group.get_column_page_reader(self.first + i)?,
            repeated,
            control: self.control.clone(),
            complete: self.complete.clone(),
            row: 0,
            elements: 0,
        }))
    }
    fn get_column_bloom_filter(&self, _: usize) -> Option<&Sbbf> {
        None
    }
    fn get_row_iter(&self, _: Option<Type>) -> Result<RowIter<'_>, ParquetError> {
        Err(ParquetError::General("not used".into()))
    }
}

/// Stops before a small file unpacks to more than there is memory for. The library
/// makes an object of every element of a list, and holds a whole row.
struct Pages {
    inner: Box<dyn PageReader>,
    repeated: bool,
    control: Arc<Control>,
    complete: Arc<AtomicU64>,
    /// How many rows were complete, and the elements that were read since then.
    row: u64,
    elements: u64,
}

impl PageReader for Pages {
    fn get_next_page(&mut self) -> Result<Option<Page>, ParquetError> {
        let too_large = || Err(ParquetError::External(Box::new(Error::from("A value is too large to show."))));
        self.control.check().map_err(|e| ParquetError::External(Box::new(e)))?;
        if crate::alloc::used() > MAX_MEMORY {
            return too_large();
        }
        let page = self.inner.get_next_page()?;
        if let Some(page) = page.as_ref().filter(|p| self.repeated && p.is_data_page()) {
            let row = self.complete.load(Ordering::Relaxed);
            if row != self.row {
                (self.row, self.elements) = (row, 0);
            }
            self.elements += u64::from(page.num_values());
            if self.elements > MAX_ELEMENTS {
                return too_large();
            }
        }
        Ok(page)
    }
    fn peek_next_page(&mut self) -> Result<Option<PageMetadata>, ParquetError> {
        self.inner.peek_next_page()
    }
    fn skip_next_page(&mut self) -> Result<(), ParquetError> {
        self.inner.skip_next_page()
    }
    fn at_record_boundary(&mut self) -> Result<bool, ParquetError> {
        self.inner.at_record_boundary()
    }
}

impl Iterator for Pages {
    type Item = Result<Page, ParquetError>;
    fn next(&mut self) -> Option<Self::Item> {
        self.get_next_page().transpose()
    }
}

/// The library panics for some damaged files. The rows before that are kept.
fn quiet<T>(f: impl FnOnce() -> Result<T, ParquetError>) -> Result<T, Error> {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(ParquetError::NYI(what))) => Err(Error::Message(format!("This part of Parquet is not supported: {}.", text::clean(&what, 120)))),
        Ok(Err(ParquetError::External(e))) if e.is::<Error>() => Err(e.downcast_ref::<Error>().cloned().unwrap_or_else(|| DAMAGED.into())),
        Ok(Err(e)) if e.to_string().contains("ncrypt") => Err("This Parquet file is encrypted.".into()),
        _ => Err(DAMAGED.into()),
    }
}

fn add(list: &mut Vec<String>, item: String) {
    if !list.contains(&item) {
        list.push(item);
    }
}

/// "ZSTD(ZstdLevel(1))" -> "ZSTD"
fn codec(name: &str) -> String {
    match name.split('(').next().unwrap_or_default() {
        "UNCOMPRESSED" => "none".into(),
        name => name.into(),
    }
}

fn depth(t: &Type) -> usize {
    // Without recursion: the depth is not known yet.
    let mut deepest = 0;
    let mut open = vec![(t, 1)];
    while let Some((t, level)) = open.pop() {
        deepest = deepest.max(level);
        if t.is_group() && level <= MAX_DEPTH {
            open.extend(t.get_fields().iter().map(|f| (f.as_ref(), level + 1)));
        }
    }
    deepest
}

/// The number of stored columns inside of a column.
fn leaves(t: &Type) -> usize {
    if t.is_group() { t.get_fields().iter().map(|f| leaves(f)).sum() } else { 1 }
}

fn physical(t: &Type) -> String {
    match t {
        Type::PrimitiveType { physical_type: Physical::FIXED_LEN_BYTE_ARRAY, type_length, .. } => format!("{type_length} bytes"),
        Type::PrimitiveType { physical_type, .. } => physical_type.to_string(),
        Type::GroupType { .. } => String::new(),
    }
}

fn unit(unit: &TimeUnit) -> (&'static str, i64) {
    match unit {
        TimeUnit::MILLIS => ("ms", 1_000),
        TimeUnit::MICROS => ("µs", 1_000_000),
        TimeUnit::NANOS => ("ns", 1_000_000_000),
    }
}

fn type_name(t: &Type, level: usize) -> String {
    let info = t.get_basic_info();
    let (logical, converted) = (info.logical_type_ref(), info.converted_type());
    if let Type::GroupType { fields, .. } = t {
        let child = |t: &Type| if level > 3 { "…".to_string() } else { type_name(t, level + 1) };
        let is_list = matches!(logical, Some(LogicalType::List)) || converted == ConvertedType::LIST;
        let is_map = matches!(logical, Some(LogicalType::Map)) || matches!(converted, ConvertedType::MAP | ConvertedType::MAP_KEY_VALUE);
        if let ([only], true) = (fields.as_slice(), is_list || is_map) {
            return match only.is_group().then(|| only.get_fields()) {
                Some([key, value]) if is_map => format!("map<{}, {}>", child(key), child(value)),
                Some([element]) if is_list => format!("list<{}>", child(element)),
                _ => format!("list<{}>", child(only)),
            };
        }
        let mut parts: Vec<String> = fields.iter().take(8).map(|f| format!("{}: {}", f.name(), child(f))).collect();
        if fields.len() > 8 {
            parts.push("…".into());
        }
        let text = format!("struct<{}>", parts.join(", "));
        return if info.has_repetition() && info.repetition() == Repetition::REPEATED { format!("list<{text}>") } else { text };
    }
    let name = match logical {
        Some(LogicalType::String) => "string".into(),
        Some(LogicalType::Enum) => "enum".into(),
        Some(LogicalType::Json) => "json".into(),
        Some(LogicalType::Bson) => "bson".into(),
        Some(LogicalType::Uuid) => "uuid".into(),
        Some(LogicalType::Date) => "date".into(),
        Some(LogicalType::Float16) => "float16".into(),
        Some(LogicalType::Unknown) => "null".into(),
        Some(LogicalType::Time(t)) => format!("time[{}]", unit(&t.unit).0),
        Some(LogicalType::Timestamp(t)) => format!("timestamp[{}{}]", unit(&t.unit).0, if t.is_adjusted_to_u_t_c { ", UTC" } else { "" }),
        _ => match converted {
            ConvertedType::UTF8 => "string".into(),
            ConvertedType::ENUM => "enum".into(),
            ConvertedType::JSON => "json".into(),
            ConvertedType::BSON => "bson".into(),
            ConvertedType::DATE => "date".into(),
            ConvertedType::DECIMAL => format!("decimal({}, {})", t.get_precision(), t.get_scale()),
            ConvertedType::TIME_MILLIS => "time[ms]".into(),
            ConvertedType::TIME_MICROS => "time[µs]".into(),
            ConvertedType::TIMESTAMP_MILLIS => "timestamp[ms, UTC]".into(),
            ConvertedType::TIMESTAMP_MICROS => "timestamp[µs, UTC]".into(),
            ConvertedType::INTERVAL => "interval".into(),
            ConvertedType::NONE => match t.get_physical_type() {
                Physical::BOOLEAN => "bool".into(),
                Physical::INT32 => "int32".into(),
                Physical::INT64 => "int64".into(),
                Physical::INT96 => "timestamp[int96]".into(),
                Physical::FLOAT => "float32".into(),
                Physical::DOUBLE => "float64".into(),
                Physical::BYTE_ARRAY => "binary".into(),
                Physical::FIXED_LEN_BYTE_ARRAY => format!("binary[{}]", physical(t).trim_end_matches(" bytes")),
            },
            other => other.to_string().to_lowercase().replace('_', ""),
        },
    };
    if info.has_repetition() && info.repetition() == Repetition::REPEATED && level == 0 { format!("list<{name}>") } else { name }
}

fn cell(value: &Field, t: &Type) -> Cell {
    match value {
        Field::Null => Cell::null(),
        Field::Bytes(b) if !special(t, b.len()) => Cell::blob(b.len() as u64),
        Field::Str(s) => Cell::text(text::from_bytes(s.as_bytes())),
        Field::Byte(_) | Field::Short(_) | Field::Int(_) | Field::UByte(_) | Field::UShort(_) | Field::UInt(_) | Field::ULong(_)
        | Field::Float16(_) | Field::Float(_) | Field::Double(_) | Field::Decimal(_) => Cell::new(CellKind::Number, scalar(value, Some(t))),
        Field::Long(_) if !special(t, 8) => Cell::new(CellKind::Number, scalar(value, Some(t))),
        Field::Group(_) | Field::ListInternal(_) | Field::MapInternal(_) => {
            let mut out = String::new();
            nested(value, Some(t), &mut out);
            Cell::text(text::cell(&out))
        }
        _ => Cell::text(scalar(value, Some(t))),
    }
}

/// Types that the library returns as plain numbers or bytes.
fn special(t: &Type, length: usize) -> bool {
    match t.get_basic_info().logical_type_ref() {
        Some(LogicalType::Uuid) => length == 16,
        Some(LogicalType::Timestamp(t)) => t.unit == TimeUnit::NANOS,
        Some(LogicalType::Time(t)) => t.unit == TimeUnit::NANOS,
        _ => false,
    }
}

fn scalar(value: &Field, t: Option<&Type>) -> String {
    let logical = t.and_then(|t| t.get_basic_info().logical_type_ref());
    // Old files only have a converted type, which means UTC.
    let utc = !matches!(logical, Some(LogicalType::Timestamp(t)) if !t.is_adjusted_to_u_t_c);
    match value {
        Field::Null => "NULL".into(),
        Field::Bool(b) => b.to_string(),
        Field::Byte(n) => n.to_string(),
        Field::Short(n) => n.to_string(),
        Field::Int(n) => n.to_string(),
        Field::Long(n) => match logical {
            Some(LogicalType::Timestamp(t)) if t.unit == TimeUnit::NANOS => format::timestamp(*n, 1_000_000_000, utc),
            Some(LogicalType::Time(t)) if t.unit == TimeUnit::NANOS => format::time(*n, 1_000_000_000),
            _ => n.to_string(),
        },
        Field::UByte(n) => n.to_string(),
        Field::UShort(n) => n.to_string(),
        Field::UInt(n) => n.to_string(),
        Field::ULong(n) => n.to_string(),
        Field::Float16(x) => format!("{:?}", x.to_f32()),
        Field::Float(x) => format!("{x:?}"),
        Field::Double(x) => format!("{x:?}"),
        Field::Decimal(d) => decimal(d),
        Field::Str(s) => format!("\"{}\"", text::from_bytes(s.as_bytes())),
        Field::Bytes(b) => match (logical, b.data()) {
            (Some(LogicalType::Uuid), b) if b.len() == 16 => {
                let hex: String = b.iter().map(|b| format!("{b:02x}")).collect();
                format!("{}-{}-{}-{}-{}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..])
            }
            (_, b) => format!("({})", text::size(b.len() as u64)),
        },
        Field::Date(days) => format::date(i64::from(*days)),
        Field::TimeMillis(n) => format::time(i64::from(*n), 1_000),
        Field::TimeMicros(n) => format::time(*n, 1_000_000),
        Field::TimestampMillis(n) => format::timestamp(*n, 1_000, utc && !matches!(t, Some(t) if t.is_primitive() && t.get_physical_type() == Physical::INT96)),
        Field::TimestampMicros(n) => format::timestamp(*n, 1_000_000, utc),
        Field::Group(_) | Field::ListInternal(_) | Field::MapInternal(_) => String::new(),
    }
}

/// Lists as [a, b], structs as {name: value}, maps as {key: value}. Ends when it is
/// longer than a cell can be.
fn nested(value: &Field, t: Option<&Type>, out: &mut String) {
    let fields = t.filter(|t| t.is_group()).map(|t| t.get_fields()).unwrap_or_default();
    let full = |out: &String| out.len() > text::MAX_CELL * 4;
    match value {
        Field::Group(row) => {
            out.push('{');
            for (i, (name, value)) in row.get_column_iter().enumerate() {
                if full(out) {
                    break;
                }
                out.push_str(if i > 0 { ", " } else { "" });
                out.push_str(name);
                out.push_str(": ");
                nested(value, fields.iter().find(|f| f.name() == name).map(|f| f.as_ref()), out);
            }
            out.push('}');
        }
        Field::ListInternal(list) => {
            // list > repeated group > element, or just repeated element
            let element = fields.first().map(|f| match f.is_group().then(|| f.get_fields()) {
                Some([only]) => only.as_ref(),
                _ => f.as_ref(),
            });
            out.push('[');
            for (i, value) in list.elements().iter().enumerate() {
                if full(out) {
                    break;
                }
                out.push_str(if i > 0 { ", " } else { "" });
                nested(value, element.or(t), out);
            }
            out.push(']');
        }
        Field::MapInternal(map) => {
            let pair = fields.first().filter(|f| f.is_group()).map(|f| f.get_fields()).unwrap_or_default();
            out.push('{');
            for (i, (key, value)) in map.entries().iter().enumerate() {
                if full(out) {
                    break;
                }
                out.push_str(if i > 0 { ", " } else { "" });
                nested(key, pair.first().map(|t| t.as_ref()), out);
                out.push_str(": ");
                nested(value, pair.get(1).map(|t| t.as_ref()), out);
            }
            out.push('}');
        }
        value => out.push_str(&scalar(value, t)),
    }
}

fn decimal(d: &Decimal) -> String {
    let bytes = d.data();
    let scale = d.scale().clamp(0, 100) as usize;
    if bytes.len() > 32 {
        return format!("({} digits)", d.precision());
    }
    // Long division by ten, on the magnitude.
    let negative = bytes.first().is_some_and(|b| b & 0x80 != 0);
    let mut magnitude = bytes.to_vec();
    if negative {
        let mut carry = true;
        for b in magnitude.iter_mut().rev() {
            let (value, overflow) = (!*b).overflowing_add(u8::from(carry));
            *b = value;
            carry = overflow;
        }
    }
    let mut digits = Vec::new();
    while magnitude.iter().any(|b| *b != 0) {
        let mut rest = 0u32;
        for b in &mut magnitude {
            let value = rest << 8 | u32::from(*b);
            *b = (value / 10) as u8;
            rest = value % 10;
        }
        digits.push(b'0' + rest as u8);
    }
    while digits.len() <= scale {
        digits.push(b'0');
    }
    let mut out = String::from(if negative { "-" } else { "" });
    for (i, digit) in digits.iter().enumerate().rev() {
        out.push(*digit as char);
        if i == scale && scale > 0 {
            out.push('.');
        }
    }
    out
}
