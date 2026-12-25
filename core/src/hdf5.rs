//! HDF5 files, also as NetCDF-4 and AnnData use them.
//!
//! Links to other files and data in other files are never followed: no resolver
//! for them is set. The reader has no plug-ins.

use crate::model::{
    column_notice, sample_notice, stopped_notice, Cell, CellKind, Column, Control, Document, Error, Limits, Node, NodeKind, Table, View,
};
use crate::text;
use hdf5_reader::btree_v1::collect_btree_v1_leaves_storage;
use hdf5_reader::btree_v2::{collect_btree_v2_records_storage, BTreeV2Header, BTreeV2Record};
use hdf5_reader::error::Error as H5Error;
use hdf5_reader::fractal_heap::FractalHeap;
use hdf5_reader::group::Group;
use hdf5_reader::io::Cursor;
use hdf5_reader::local_heap::LocalHeap;
use hdf5_reader::messages::link::LinkTarget;
use hdf5_reader::messages::datatype::{StringPadding, StringSize, VarLenKind};
use hdf5_reader::messages::{self, HdfMessage};
use hdf5_reader::storage::{Storage, StorageBuffer};
use hdf5_reader::symbol_table::SymbolTableNode;
use hdf5_reader::{ByteOrder, Dataset, Datatype, FilterRegistry, H5Type, Hdf5File, OpenOptions, RawAttribute, SliceInfo, SliceInfoElem};
use std::cmp::Ordering;
use std::fs::File;
use std::io::Read;
use std::iter::Peekable;
use std::os::unix::fs::FileExt;
use std::path::Path;
use std::str::Chars;
use std::sync::Arc;

const MAX_NODES: usize = 3000;
const MAX_DEPTH: u32 = 32;
const MAX_CHUNK: usize = 256 << 20;
/// For one read of rows.
const MAX_READ: usize = 64 << 20;

pub struct H5File {
    file: Hdf5File,
    control: Arc<Control>,
    nodes: Vec<Node>,
    objects: Vec<Object>,
    first: usize,
    notices: Vec<String>,
    length: u64,
}

enum Object {
    Group(Group),
    Dataset(Box<Dataset>),
    Failed(Error),
    Information,
}

struct Source {
    file: File,
    length: u64,
    control: Arc<Control>,
}

impl Storage for Source {
    fn len(&self) -> u64 {
        self.length
    }

    fn read_range(&self, offset: u64, len: usize) -> Result<StorageBuffer, H5Error> {
        self.control.check().map_err(|e| H5Error::Other(e.to_string()))?;
        let available = self.length.saturating_sub(offset);
        if len as u64 > available {
            return Err(H5Error::UnexpectedEof { offset, needed: len as u64, available });
        }
        if len > 2 * MAX_CHUNK {
            return Err(H5Error::ResourceLimit("a very large block".into()));
        }
        let mut buffer = vec![0; len];
        self.file.read_exact_at(&mut buffer, offset)?;
        Ok(StorageBuffer::from_vec(buffer))
    }
}

impl H5File {
    pub fn open(path: &Path, control: &Arc<Control>) -> Result<Self, Error> {
        let file = File::open(path)?;
        let length = file.metadata()?.len();
        let source = Source { file, length, control: control.clone() };
        let options = OpenOptions {
            filter_registry: Some(filters()),
            max_chunk_bytes: MAX_CHUNK,
            max_read_bytes: MAX_READ,
            ..OpenOptions::default()
        };
        let fail = |e: H5Error| control.check().err().unwrap_or_else(|| convert(&e));
        let file = Hdf5File::from_storage_with_options(Arc::new(source), options).map_err(fail)?;
        let root = file.root_group().map_err(fail)?;
        let mut this =
            H5File { file, control: control.clone(), nodes: Vec::new(), objects: Vec::new(), first: 0, notices: Vec::new(), length };
        this.walk(root, "/", 0, &mut Vec::new());
        match control.check() {
            Err(Error::Cancelled) => return Err(Error::Cancelled),
            Err(_) => this.notices.push("This file has very many objects. Not all of them are listed.".into()),
            Ok(()) if this.nodes.len() >= MAX_NODES => {
                this.notices.push(format!("Only the first {} objects are listed.", text::grouped(MAX_NODES as u64)));
            }
            Ok(()) => {}
        }
        // A table with rows says the most about a file.
        let elements = |o: &Object| if let Object::Dataset(d) = o { d.num_elements().unwrap_or(0) } else { 0 };
        this.first = (this.objects.iter().position(|o| elements(o) > 1))
            .or_else(|| this.objects.iter().position(|o| elements(o) > 0))
            .unwrap_or(0);
        this.push(NodeKind::Information, 0, "Information", String::new(), Object::Information);
        Ok(this)
    }

    fn push(&mut self, kind: NodeKind, depth: u32, name: &str, detail: String, object: Object) {
        let structure = if matches!(kind, NodeKind::Group | NodeKind::Dataset) { "Attributes" } else { "" };
        self.nodes.push(Node { depth, kind, name: text::name(name), detail, structure, has_data: true });
        self.objects.push(object);
    }

    fn walk(&mut self, group: Group, name: &str, depth: u32, above: &mut Vec<u64>) {
        // The reader gives up when it can't understand one of the members.
        let members = group.member_names().or_else(|e| match link_names(&self.file, group.address()) {
            Ok(names) if !names.is_empty() => Ok(sort_out(&group, names)),
            _ => Err(e),
        });
        let address = group.address();
        let index = self.nodes.len();
        self.push(NodeKind::Group, depth, name, String::new(), Object::Group(group.clone()));
        let (mut groups, mut datasets) = match members {
            Ok(m) => m,
            Err(e) => {
                self.nodes[index].detail = "can't be read".into();
                self.objects[index] = Object::Failed(self.reason(&e));
                return;
            }
        };
        // A group can contain itself.
        if above.contains(&address) {
            self.nodes[index].detail = "link to a group above".into();
            return;
        }
        if depth >= MAX_DEPTH && !(groups.is_empty() && datasets.is_empty()) {
            self.nodes[index].detail = "more groups inside".into();
            return;
        }
        // Large groups are stored in the order of a hash.
        groups.sort_by(|a, b| natural(a, b));
        datasets.sort_by(|a, b| natural(a, b));
        above.push(address);
        for name in datasets {
            if self.nodes.len() >= MAX_NODES || self.control.check().is_err() {
                break;
            }
            match group.dataset(&name) {
                Ok(d) => {
                    let detail = shape(&d);
                    self.push(NodeKind::Dataset, depth + 1, &name, detail, Object::Dataset(Box::new(d)));
                }
                Err(e) => {
                    let reason = self.reason(&e);
                    self.push(NodeKind::Dataset, depth + 1, &name, "can't be read".into(), Object::Failed(reason));
                }
            }
        }
        for name in groups {
            if self.nodes.len() >= MAX_NODES || self.control.check().is_err() {
                break;
            }
            match group.group(&name) {
                Ok(g) => self.walk(g, &name, depth + 1, above),
                Err(e) => {
                    let reason = self.reason(&e);
                    self.push(NodeKind::Group, depth + 1, &name, "can't be read".into(), Object::Failed(reason));
                }
            }
        }
        above.pop();
    }

    fn reason(&self, e: &H5Error) -> Error {
        self.control.check().err().unwrap_or_else(|| convert(e))
    }

    fn offset_size(&self) -> usize {
        usize::from(self.file.superblock().offset_size)
    }

    fn members(&self, index: usize) -> Table {
        let mut table = Table::list(&["Name", "Kind", "Shape", "Type"]);
        let depth = self.nodes[index].depth;
        for (node, object) in self.nodes[index + 1..].iter().zip(&self.objects[index + 1..]) {
            if node.depth <= depth {
                break;
            }
            if node.depth > depth + 1 {
                continue;
            }
            let (shape, kind) = match object {
                Object::Dataset(d) => (shape(d), type_name(d.dtype(), 0)),
                _ => (node.detail.clone(), String::new()),
            };
            table.cells.extend([
                Cell::text(node.name.clone()),
                Cell::text(if node.kind == NodeKind::Group { "group" } else { "dataset" }),
                Cell::text(shape),
                Cell::text(kind),
            ]);
        }
        table.summary = text::count(table.row_count() as u64, "member", "members");
        table
    }

    fn attributes(&self, attributes: Result<Vec<RawAttribute>, H5Error>, group: &Group) -> Result<Table, Error> {
        let mut attributes = attributes.map_err(|e| self.reason(&e))?;
        attributes.sort_by(|a, b| natural(a.name(), b.name()));
        let resolve = |r: &[u8], size: usize| group.resolve_vlen_reference_bytes(r, size);
        let render = Render { offset_size: self.offset_size(), resolve: &resolve };
        let mut table = Table::list(&["Name", "Value", "Type"]);
        for a in attributes.iter().take(2000) {
            let m = a.message();
            let elements = m.dataspace.num_elements().unwrap_or(0);
            let value = if m.dataspace.dims.is_empty() && elements == 1 {
                render.cell(&m.datatype, &m.raw_data)
            } else if elements == 0 {
                Cell::text("(empty)")
            } else {
                Cell::text(text::cell(&render.list(&m.datatype, &m.raw_data, elements, 0)))
            };
            let mut kind = type_name(&m.datatype, 0);
            if !m.dataspace.dims.is_empty() {
                kind = format!("{kind}, {}", dims(&m.dataspace.dims));
            }
            table.cells.extend([Cell::text(text::name(a.name())), value, Cell::text(kind)]);
        }
        table.summary = text::count(attributes.len() as u64, "attribute", "attributes");
        Ok(table)
    }

    fn data(&self, dataset: &Dataset, limits: &Limits) -> Result<Table, Error> {
        let shape = dataset.shape();
        let dtype = dataset.dtype();
        let elements = dataset.num_elements().map_err(|e| self.reason(&e))?;
        let mut table = Table { first_row: Some(0), summary: self.summary(dataset), ..Table::default() };
        // A row is one element of a list, or the last dimension of anything larger.
        let (row_count, column_count) = match shape {
            [] => (elements.min(1), 1),
            [n] => (*n, 1),
            [.., rows, columns] => (*rows, *columns),
        };
        let fields = match dtype {
            Datatype::Compound { fields, .. } if shape.len() < 2 && !fields.is_empty() => Some(fields.as_slice()),
            _ => None,
        };
        let total_columns = fields.map_or(column_count, |f| f.len() as u64);
        let shown = total_columns.min(limits.columns.max(1) as u64) as usize;
        let kind = type_name(dtype, 0);
        table.columns = match fields {
            Some(fields) => fields[..shown].iter().map(|f| Column::new(text::name(&f.name), type_name(&f.datatype, 0))).collect(),
            None if shape.len() < 2 => vec![Column::new("Value", kind)],
            None => (0..shown).map(|i| Column::new(i.to_string(), if i == 0 { kind.clone() } else { String::new() })).collect(),
        };
        if elements == 0 || shown == 0 {
            if table.columns.is_empty() {
                table.columns = vec![Column::new("Value", type_name(dtype, 0))];
            }
            return Ok(table);
        }
        if shape.len() > 2 {
            let zeros = "0, ".repeat(shape.len() - 2);
            table.notices.push(format!("This dataset has {} dimensions. Shown is the part [{zeros}:, :].", shape.len()));
        }
        let rows = row_count.min(limits.rows as u64);
        let width = if fields.is_some() || shape.len() < 2 { 1 } else { shown };
        let row_bytes = dataset.raw_element_size().map_err(|e| self.reason(&e))?.max(1).saturating_mul(width);
        // Whole chunks, so that none is unpacked twice.
        let chunk = dataset.chunks().and_then(|c| c.get(shape.len().max(2) - 2).copied()).unwrap_or(1000).max(1);
        let step = u64::from(chunk).max(100).min((MAX_READ / row_bytes) as u64).max(1);
        let resolve = |r: &[u8], size: usize| dataset.resolve_vlen_reference_bytes(r, size);
        let render = Render { offset_size: self.offset_size(), resolve: &resolve };
        let packed = if fields.is_none() { dataset.raw_datatype().ok().and_then(|raw| Packed::parse(&raw)) } else { None };
        let mut start = 0;
        while start < rows {
            let end = (start + step).min(rows);
            let mut selections = vec![SliceInfoElem::Index(0); shape.len().saturating_sub(2)];
            if !shape.is_empty() {
                selections.push(SliceInfoElem::Slice { start, end, step: 1 });
            }
            if shape.len() > 1 {
                selections.push(SliceInfoElem::Slice { start: 0, end: shown as u64, step: 1 });
            }
            let values = self.control.check().and_then(|()| {
                let read = if shape.is_empty() { dataset.read_array::<Raw>() } else { dataset.read_slice::<Raw>(&SliceInfo { selections }) };
                read.map_err(|e| self.reason(&e))
            });
            let mut failed = None;
            match values {
                Err(e) => failed = Some(e),
                Ok(values) => {
                    for (i, value) in values.iter().enumerate() {
                        // Texts of variable length are read one by one.
                        if i % 256 == 0 {
                            if let Err(e) = self.control.check() {
                                failed = Some(e);
                                break;
                            }
                        }
                        match fields {
                            None => table.cells.push(match &packed {
                                Some(p) => Cell::new(CellKind::Number, p.text(&value.0).unwrap_or_else(|| hex(&value.0))),
                                None => render.cell(dtype, &value.0),
                            }),
                            Some(fields) => table.cells.extend(fields[..shown].iter().map(|f| {
                                let part = value.0.get(f.byte_offset as usize..).unwrap_or_default();
                                render.cell(&f.datatype, part)
                            })),
                        }
                    }
                }
            }
            if let Some(e) = failed {
                table.cells.truncate(table.row_count() * table.columns.len());
                if e == Error::Cancelled || table.cells.is_empty() {
                    return Err(e);
                }
                table.notices.push(stopped_notice(&e));
                break;
            }
            start = end;
        }
        let count = table.row_count();
        if (count as u64) < row_count {
            table.notices.push(sample_notice(count, Some(row_count)));
        }
        if (shown as u64) < total_columns {
            table.notices.push(column_notice(shown, total_columns as usize));
        }
        Ok(table.align())
    }

    /// Shape, type, and how it is stored.
    fn summary(&self, dataset: &Dataset) -> String {
        let mut parts = vec![shape(dataset), type_name(dataset.dtype(), 0)];
        if let Some(chunks) = dataset.chunks() {
            parts.push(format!("chunks of {}", dims(&chunks.iter().map(|c| u64::from(*c)).collect::<Vec<_>>())));
        }
        if let Ok(header) = self.file.get_or_parse_header(dataset.address()) {
            for message in &header.messages {
                if let HdfMessage::FilterPipeline(p) = message {
                    parts.extend(p.filters.iter().map(|f| filter_name(f.id)));
                }
            }
        }
        parts.retain(|p| !p.is_empty());
        parts.join(" · ")
    }

    fn information(&self) -> Table {
        let superblock = self.file.superblock();
        let count = |kind| {
            let n = text::grouped(self.nodes.iter().filter(|n| n.kind == kind).count() as u64);
            if self.notices.is_empty() { n } else { format!("at least {n}") }
        };
        let mut rows = vec![
            ("Format".to_string(), Cell::text("HDF5")),
            ("File size".into(), Cell::text(text::size(self.length))),
            ("Groups".into(), Cell::text(count(NodeKind::Group))),
            ("Datasets".into(), Cell::text(count(NodeKind::Dataset))),
            ("Superblock version".into(), Cell::number(superblock.version)),
        ];
        if superblock.base_address > 0 {
            rows.push(("User block".into(), Cell::text(text::size(superblock.base_address))));
        }
        Table::information(rows)
    }
}

impl Document for H5File {
    fn format(&self) -> &'static str {
        "HDF5"
    }
    fn nodes(&self) -> &[Node] {
        &self.nodes
    }
    fn first(&self) -> usize {
        self.first
    }
    fn table(&mut self, node: usize, view: View, limits: &Limits) -> Result<Table, Error> {
        let mut table = match (&self.objects[node], view) {
            (Object::Information, _) => self.information(),
            (Object::Failed(e), _) => return Err(e.clone()),
            (Object::Group(_), View::Data) => self.members(node),
            (Object::Group(g), View::Structure) => self.attributes(g.raw_attributes(), g)?,
            (Object::Dataset(d), View::Data) => self.data(d, limits)?,
            (Object::Dataset(d), View::Structure) => {
                let root = self.file.root_group().map_err(|e| self.reason(&e))?;
                self.attributes(d.raw_attributes(), &root)?
            }
        };
        table.notices.splice(0..0, self.notices.iter().cloned());
        Ok(table)
    }
}

/// The names of all links in a group, without a look at what they lead to.
fn link_names(file: &Hdf5File, address: u64) -> Result<Vec<String>, H5Error> {
    let (storage, superblock) = (file.storage(), file.superblock());
    let (offsets, lengths) = (superblock.offset_size, superblock.length_size);
    let mut names = Vec::new();
    for message in &file.get_or_parse_header(address)?.messages {
        match message {
            HdfMessage::Link(link) if !matches!(link.target, LinkTarget::External { .. }) => names.push(link.name.clone()),
            HdfMessage::LinkInfo(info) if info.fractal_heap_address != u64::MAX => {
                let heap = FractalHeap::parse_at_storage(storage, info.fractal_heap_address, offsets, lengths)?;
                let tree = BTreeV2Header::parse_at_storage(storage, info.btree_name_index_address, offsets, lengths)?;
                for record in collect_btree_v2_records_storage(storage, &tree, offsets, lengths, None, &[], None)? {
                    let BTreeV2Record::LinkNameHash { heap_id, .. } = record else { continue };
                    let bytes = heap.get_object_storage(&heap_id, storage, offsets, lengths)?;
                    let link = messages::link::parse(&mut Cursor::new(&bytes), offsets, lengths, bytes.len())?;
                    if !matches!(link.target, LinkTarget::External { .. }) {
                        names.push(link.name);
                    }
                }
            }
            HdfMessage::SymbolTable(table) => {
                let heap = LocalHeap::parse_at_storage(storage, table.heap_address, offsets, lengths)?;
                for (_, leaf) in collect_btree_v1_leaves_storage(storage, table.btree_address, offsets, lengths, None, &[], None)? {
                    let count = storage.read_range(leaf, 8)?;
                    let count = usize::from(u16::from_le_bytes([count[6], count[7]]));
                    let bytes = storage.read_range(leaf, 8 + count * (2 * usize::from(offsets) + 24))?;
                    for entry in SymbolTableNode::parse(&mut Cursor::new(&bytes), offsets, lengths)?.entries {
                        names.push(heap.get_string_storage(entry.link_name_offset, storage)?);
                    }
                }
            }
            _ => {}
        }
        if names.len() > MAX_NODES {
            break;
        }
    }
    Ok(names)
}

/// Groups first. What is neither, because it can't be read, goes to the datasets.
fn sort_out(group: &Group, names: Vec<String>) -> (Vec<String>, Vec<String>) {
    names.into_iter().partition(|name| group.group(name).is_ok())
}

/// Compares numbers inside of names by their value.
fn natural(a: &str, b: &str) -> Ordering {
    let (mut x, mut y) = (a.chars().peekable(), b.chars().peekable());
    let number = |i: &mut Peekable<Chars<'_>>| {
        let mut n = 0u128;
        while let Some(d) = i.peek().and_then(|c| c.to_digit(10)) {
            n = n.saturating_mul(10).saturating_add(u128::from(d));
            i.next();
        }
        n
    };
    loop {
        let order = match (x.peek().copied(), y.peek().copied()) {
            (None, None) => return a.cmp(b),
            (Some(c), Some(d)) if c.is_ascii_digit() && d.is_ascii_digit() => number(&mut x).cmp(&number(&mut y)),
            (c, d) => {
                x.next();
                y.next();
                c.map(|c| c.to_ascii_lowercase()).cmp(&d.map(|d| d.to_ascii_lowercase()))
            }
        };
        if order != Ordering::Equal {
            return order;
        }
    }
}

/// The bytes of one element as they are in the file.
#[derive(Clone)]
struct Raw(Box<[u8]>);

impl H5Type for Raw {
    fn hdf5_type() -> Datatype {
        Datatype::Opaque { size: 0, tag: String::new() }
    }
    fn from_bytes(bytes: &[u8], _: &Datatype) -> Result<Self, H5Error> {
        Ok(Raw(bytes.into()))
    }
    fn element_size(dtype: &Datatype) -> usize {
        size_of(dtype, 8)
    }
}

/// Bytes of one element. A reference to a value of variable length has a count,
/// an address and an index.
fn size_of(dtype: &Datatype, offset_size: usize) -> usize {
    match dtype {
        Datatype::FixedPoint { size, .. }
        | Datatype::FloatingPoint { size, .. }
        | Datatype::Reference { size, .. }
        | Datatype::Bitfield { size, .. } => usize::from(*size),
        Datatype::String { size: StringSize::Fixed(n), .. } => *n as usize,
        Datatype::String { size: StringSize::Variable, .. } | Datatype::VarLen { .. } => 8 + offset_size,
        Datatype::Compound { size, .. } | Datatype::Opaque { size, .. } => *size as usize,
        Datatype::Array { base, dims } => {
            dims.iter().fold(size_of(base, offset_size), |n, d| n.saturating_mul(usize::try_from(*d).unwrap_or(usize::MAX)))
        }
        Datatype::Enum { base, .. } => size_of(base, offset_size),
    }
}

/// Turns values into text.
struct Render<'a> {
    offset_size: usize,
    #[allow(clippy::type_complexity)]
    resolve: &'a dyn Fn(&[u8], usize) -> Result<Vec<u8>, H5Error>,
}

impl Render<'_> {
    fn cell(&self, dtype: &Datatype, bytes: &[u8]) -> Cell {
        let Some(bytes) = bytes.get(..size_of(dtype, self.offset_size)) else {
            return Cell::new(CellKind::Bad, "can't be read");
        };
        match dtype {
            Datatype::FixedPoint { .. } => Cell::number(integer(dtype, bytes)),
            Datatype::FloatingPoint { byte_order, .. } => match float(bytes, *byte_order) {
                Some(text) => Cell::new(CellKind::Number, text),
                None => Cell::text(hex(bytes)),
            },
            Datatype::Opaque { size, .. } => Cell::blob(u64::from(*size)),
            Datatype::String { .. } | Datatype::VarLen { kind: VarLenKind::String, .. } => match self.string(dtype, bytes) {
                Some(text) => Cell::text(text),
                None => Cell::new(CellKind::Bad, "can't be read"),
            },
            _ => Cell::text(text::cell(&self.text(dtype, bytes, 0))),
        }
    }

    fn string(&self, dtype: &Datatype, bytes: &[u8]) -> Option<String> {
        let loaded;
        let (bytes, padding) = match dtype {
            Datatype::String { size: StringSize::Fixed(_), padding, .. } => (bytes, *padding),
            _ => {
                loaded = (self.resolve)(bytes, 1).ok()?;
                (loaded.as_slice(), StringPadding::NullTerminate)
            }
        };
        let bytes = match padding {
            StringPadding::NullTerminate | StringPadding::NullPad => bytes.split(|b| *b == 0).next().unwrap_or_default(),
            StringPadding::SpacePad => bytes.trim_ascii_end(),
        };
        Some(text::from_bytes(bytes))
    }

    fn text(&self, dtype: &Datatype, bytes: &[u8], depth: usize) -> String {
        if depth > 8 {
            return "…".into();
        }
        let Some(bytes) = bytes.get(..size_of(dtype, self.offset_size)) else { return "?".into() };
        match dtype {
            Datatype::FixedPoint { .. } => integer(dtype, bytes),
            Datatype::FloatingPoint { byte_order, .. } => float(bytes, *byte_order).unwrap_or_else(|| hex(bytes)),
            Datatype::Bitfield { byte_order, .. } => {
                let mut bytes = bytes.to_vec();
                if *byte_order == ByteOrder::LittleEndian {
                    bytes.reverse();
                }
                hex(&bytes)
            }
            Datatype::Enum { base, members } => match members.iter().find(|m| m.value == bytes) {
                Some(m) => m.name.clone(),
                None => self.text(base, bytes, depth + 1),
            },
            Datatype::String { .. } | Datatype::VarLen { kind: VarLenKind::String, .. } => match self.string(dtype, bytes) {
                Some(text) if depth > 0 => format!("\"{text}\""),
                Some(text) => text,
                None => "?".into(),
            },
            Datatype::Compound { fields, .. } => {
                let mut out = String::from("{");
                for (i, f) in fields.iter().enumerate() {
                    if out.len() > text::MAX_CELL * 4 {
                        break;
                    }
                    out.push_str(if i > 0 { ", " } else { "" });
                    let value = self.text(&f.datatype, bytes.get(f.byte_offset as usize..).unwrap_or_default(), depth + 1);
                    out.push_str(&format!("{}: {value}", f.name));
                }
                out + "}"
            }
            Datatype::Array { base, dims } => self.list(base, bytes, dims.iter().fold(1, |a, b| a.saturating_mul(*b)), depth),
            Datatype::VarLen { base, .. } => {
                let count = bytes.first_chunk::<4>().map_or(0, |b| u32::from_le_bytes(*b));
                match (self.resolve)(bytes, size_of(base, self.offset_size)) {
                    Ok(values) => self.list(base, &values, u64::from(count), depth),
                    Err(_) => "?".into(),
                }
            }
            Datatype::Opaque { size, .. } => format!("({})", text::size(u64::from(*size))),
            Datatype::Reference { .. } => "reference".into(),
        }
    }

    /// [a, b, c], up to the length of a cell.
    fn list(&self, base: &Datatype, bytes: &[u8], count: u64, depth: usize) -> String {
        let size = size_of(base, self.offset_size);
        let mut out = String::from("[");
        for i in 0..usize::try_from(count).unwrap_or(usize::MAX) {
            if out.len() > text::MAX_CELL * 4 {
                break;
            }
            let Some(part) = i.checked_mul(size).and_then(|at| bytes.get(at..at.checked_add(size)?)).filter(|_| size > 0) else { break };
            out.push_str(if i > 0 { ", " } else { "" });
            out.push_str(&self.text(base, part, depth + 1));
        }
        out + "]"
    }
}

/// A number that does not fill its bytes in the usual way, for example 12 bits
/// in 2 bytes, a long double or a bfloat16.
struct Packed {
    big_endian: bool,
    /// The first bit, and how many there are.
    bits: (u32, u32),
    kind: PackedKind,
}

enum PackedKind {
    Integer { signed: bool },
    Float { sign: u32, exponent: (u32, u32), fraction: (u32, u32), bias: u32, hidden_one: bool },
}

impl Packed {
    /// From the description in the file. None for the usual numbers and other types.
    fn parse(raw: &[u8]) -> Option<Packed> {
        let (class, flags) = (raw.first()? & 15, raw.get(1..4)?);
        let size = u32::from_le_bytes(*raw.get(4..)?.first_chunk()?);
        let half = |at: usize| raw.get(at..at + 2).map(|b| u32::from(u16::from_le_bytes([b[0], b[1]])));
        if size == 0 || size > 16 || class > 1 || flags[0] & 0x41 > 1 {
            return None;
        }
        let bits = (half(8)?, half(10)?);
        let inside = |(first, count): (u32, u32)| count > 0 && first + count <= size * 8;
        let kind = if class == 0 {
            if bits == (0, size * 8) {
                return None;
            }
            PackedKind::Integer { signed: flags[0] & 8 != 0 }
        } else {
            let p = raw.get(12..20)?;
            let bias = u32::from_le_bytes([p[4], p[5], p[6], p[7]]);
            let (exponent, fraction) = ((u32::from(p[0]), u32::from(p[1])), (u32::from(p[2]), u32::from(p[3])));
            if matches!((size, exponent, fraction, bias), (2, (10, 5), (0, 10), 15) | (4, (23, 8), (0, 23), 127) | (8, (52, 11), (0, 52), 1023)) {
                return None;
            }
            if !inside(exponent) || !inside(fraction) || exponent.1 > 30 || u32::from(flags[1]) >= size * 8 {
                return None;
            }
            PackedKind::Float { sign: u32::from(flags[1]), exponent, fraction, bias, hidden_one: flags[0] >> 4 & 3 == 2 }
        };
        inside(bits).then_some(Packed { big_endian: flags[0] & 1 != 0, bits, kind })
    }

    fn text(&self, bytes: &[u8]) -> Option<String> {
        if bytes.len() > 16 {
            return None;
        }
        let join = |all: u128, b: &u8| all << 8 | u128::from(*b);
        let value = if self.big_endian { bytes.iter().fold(0, join) } else { bytes.iter().rev().fold(0, join) };
        let part = |(first, count): (u32, u32)| value >> first << (128 - count) >> (128 - count);
        match self.kind {
            PackedKind::Integer { signed: true } => Some((((value >> self.bits.0) << (128 - self.bits.1)) as i128 >> (128 - self.bits.1)).to_string()),
            PackedKind::Integer { signed: false } => Some(part(self.bits).to_string()),
            PackedKind::Float { sign, exponent, fraction, bias, hidden_one } => {
                let (e, f) = (part(exponent) as i64, part(fraction));
                let sign = if value >> sign & 1 != 0 { -1.0 } else { 1.0f64 };
                // Without a hidden one, the first bit of the fraction stands for the one.
                let point = i64::from(fraction.1) - i64::from(!hidden_one);
                let below = f << (128 - point as u32 % 128);
                if e == (1 << exponent.1) - 1 {
                    return Some(format!("{:?}", if point > 0 && below != 0 { f64::NAN } else { sign * f64::INFINITY }));
                }
                let f = if hidden_one && e > 0 { f | 1 << fraction.1 } else { f };
                if f == 0 {
                    return Some(format!("{:?}", sign * 0.0));
                }
                let power = e.max(1) - i64::from(bias) - point;
                let half = power / 2;
                let x = f as f64 * 2f64.powi(half as i32) * 2f64.powi((power - half) as i32);
                // Too large or too small for the numbers here.
                (x.is_finite() && x != 0.0).then(|| format!("{:?}", sign * x))
            }
        }
    }
}

fn integer(dtype: &Datatype, bytes: &[u8]) -> String {
    let Datatype::FixedPoint { signed, byte_order, .. } = dtype else { return String::new() };
    if bytes.is_empty() || bytes.len() > 16 {
        return hex(bytes);
    }
    let mut value = 0u128;
    for i in 0..bytes.len() {
        value = value << 8 | u128::from(if *byte_order == ByteOrder::BigEndian { bytes[i] } else { bytes[bytes.len() - 1 - i] });
    }
    let spare = 128 - 8 * bytes.len() as u32;
    if *signed { ((value << spare) as i128 >> spare).to_string() } else { value.to_string() }
}

fn float(bytes: &[u8], order: ByteOrder) -> Option<String> {
    let mut b = bytes.to_vec();
    if order == ByteOrder::BigEndian {
        b.reverse();
    }
    match *b.as_slice() {
        [a, b] => {
            let half = u16::from_le_bytes([a, b]);
            let sign = if half & 0x8000 != 0 { -1.0 } else { 1.0f32 };
            let (exponent, fraction) = (i32::from(half >> 10 & 31), f32::from(half & 0x3ff));
            let value = match exponent {
                0 => fraction * 2f32.powi(-24),
                31 if fraction == 0.0 => f32::INFINITY,
                31 => f32::NAN,
                e => (1.0 + fraction / 1024.0) * 2f32.powi(e - 15),
            };
            Some(format!("{:?}", sign * value))
        }
        [a, b, c, d] => Some(format!("{:?}", f32::from_le_bytes([a, b, c, d]))),
        [a, b, c, d, e, f, g, h] => Some(format!("{:?}", f64::from_le_bytes([a, b, c, d, e, f, g, h]))),
        _ => None,
    }
}

fn hex(bytes: &[u8]) -> String {
    let mut out = String::from("0x");
    bytes.iter().take(32).for_each(|b| out.push_str(&format!("{b:02x}")));
    out + if bytes.len() > 32 { "…" } else { "" }
}

fn dims(shape: &[u64]) -> String {
    shape.iter().map(|n| text::grouped(*n)).collect::<Vec<_>>().join(" × ")
}

fn shape(dataset: &Dataset) -> String {
    match dataset.shape() {
        [] if dataset.num_elements().unwrap_or(0) == 0 => "empty".into(),
        [] => "single value".into(),
        [n] => text::count(*n, "value", "values"),
        shape => dims(shape),
    }
}

fn type_name(dtype: &Datatype, depth: usize) -> String {
    let base = |t: &Datatype| if depth > 2 { "…".to_string() } else { type_name(t, depth + 1) };
    match dtype {
        Datatype::FixedPoint { size, signed, .. } => format!("{}int{}", if *signed { "" } else { "u" }, u32::from(*size) * 8),
        Datatype::FloatingPoint { size, .. } => format!("float{}", u32::from(*size) * 8),
        Datatype::Bitfield { size, .. } => format!("bits{}", u32::from(*size) * 8),
        Datatype::String { size: StringSize::Fixed(n), .. } => format!("string[{n}]"),
        Datatype::String { .. } | Datatype::VarLen { kind: VarLenKind::String, .. } => "string".into(),
        Datatype::VarLen { base: b, .. } => format!("list<{}>", base(b)),
        Datatype::Array { base: b, dims } => format!("{}[{}]", base(b), dims.iter().map(u64::to_string).collect::<Vec<_>>().join(", ")),
        Datatype::Compound { fields, .. } => match fields.as_slice() {
            // As h5py and others store them.
            [r, i] if r.name == "r" && i.name == "i" => "complex".into(),
            f => format!("compound of {}", f.len()),
        },
        Datatype::Enum { members, .. } => {
            let mut names: Vec<_> = members.iter().map(|m| m.name.as_str()).collect();
            names.sort_unstable();
            if names == ["FALSE", "TRUE"] { "bool".into() } else { "enum".into() }
        }
        Datatype::Opaque { size, .. } => format!("bytes[{size}]"),
        Datatype::Reference { .. } => "reference".into(),
    }
}

fn filter_name(id: u16) -> String {
    match id {
        1 => "gzip",
        2 => "shuffle",
        3 => "checksum",
        4 => "szip",
        5 => "n-bit",
        6 => "scale-offset",
        307 => "bzip2",
        32000 => "LZF",
        32001 => "Blosc",
        32004 => "LZ4",
        32008 => "bitshuffle",
        32013 => "ZFP",
        32015 => "Zstandard",
        32026 => "Blosc2",
        id => return format!("filter {id}"),
    }
    .into()
}

fn convert(e: &H5Error) -> Error {
    match e {
        H5Error::Context { source, .. } => convert(source),
        H5Error::Io(e) if e.kind() == std::io::ErrorKind::OutOfMemory => "This needs too much memory.".into(),
        H5Error::Io(e) => Error::Message(format!("The file can't be read: {e}")),
        H5Error::UnsupportedLayoutClass(3) => "This is a virtual dataset. Its data is in other datasets, which are not opened.".into(),
        H5Error::UnsupportedFilter(what) => {
            let id = what.rsplit(' ').next().and_then(|n| n.parse().ok());
            Error::Message(format!("The compression of this dataset is not supported: {}.", id.map_or_else(|| what.clone(), filter_name)))
        }
        H5Error::ResourceLimit(_) => "The chunks or values of this dataset are too large for a preview.".into(),
        e if e.to_string().to_lowercase().contains("external") => "The data is in another file, which is not opened.".into(),
        e if e.to_string().starts_with("unsupported") => Error::Message(format!("This part of HDF5 is not supported: {}.", text::clean(&e.to_string(), 150))),
        _ => "This part of the file is damaged.".into(),
    }
}

/// The filters of the reader, and two more that are common.
fn filters() -> FilterRegistry {
    let mut registry = FilterRegistry::new();
    let failed = |what: &str| H5Error::DecompressionError(what.into());
    registry.register(
        32000,
        Box::new(move |filter, data, _| {
            let size = filter.client_data.get(2).map_or(0, |n| *n as usize);
            if size > MAX_CHUNK {
                return Err(H5Error::ResourceLimit("LZF".into()));
            }
            lzf(data, size).ok_or_else(|| failed("LZF"))
        }),
    );
    registry.register(
        32015,
        Box::new(move |_, data, _| {
            let mut out = Vec::new();
            let decoder = zstd::stream::read::Decoder::with_buffer(data).map_err(|_| failed("Zstandard"))?;
            decoder.take(MAX_CHUNK as u64 + 1).read_to_end(&mut out).map_err(|_| failed("Zstandard"))?;
            if out.len() > MAX_CHUNK { Err(H5Error::ResourceLimit("Zstandard".into())) } else { Ok(out) }
        }),
    );
    registry
}

/// LZF, the fast compression of h5py. A control byte below 32 starts that many
/// plain bytes plus one; any other one is a copy of what came before.
fn lzf(data: &[u8], size: usize) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(size);
    let mut at = 0;
    while at < data.len() {
        let control = usize::from(data[at]);
        at += 1;
        if control < 32 {
            out.extend_from_slice(data.get(at..at + control + 1)?);
            at += control + 1;
        } else {
            let mut length = control >> 5;
            if length == 7 {
                length += usize::from(*data.get(at)?);
                at += 1;
            }
            let back = ((control & 31) << 8) + usize::from(*data.get(at)?) + 1;
            at += 1;
            let from = out.len().checked_sub(back)?;
            for i in from..from + length + 2 {
                out.push(out[i]);
            }
        }
        if out.len() > size {
            return None;
        }
    }
    Some(out)
}
