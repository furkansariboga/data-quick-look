#!/usr/bin/env python3
"""Writes made-up data files for the tests: make_samples.py <directory>

Needs numpy, pyarrow and h5py. All names and numbers are invented here.
"""
import datetime
import decimal
import math
import os
import random
import shutil
import sqlite3
import struct
import subprocess
import sys
import uuid
from pathlib import Path

import h5py
import numpy as np
import pyarrow as pa
import pyarrow.parquet as pq

out = Path(sys.argv[1])
out.mkdir(parents=True, exist_ok=True)
rng = random.Random(7)
npr = np.random.default_rng(7)

PARTS = ["Bracket", "Flange", "Coupling", "Shaft", "Bearing cap", "Spacer", "Gear 24T", "Gear 36T", "Base plate", "Clamp"]
MATERIALS = ["AlMg3", "S235", "POM", "PA12", "Brass"]
CITIES = ["İzmir", "Zürich", "København", "Kraków", "São Paulo", "東京", "Αθήνα"]


def database(name):
    path = out / name
    for old in out.glob(name + "*"):
        old.unlink()
    return sqlite3.connect(path)


def workshop():
    """The one in the pictures of the README."""
    db = database("workshop.sqlite")
    db.executescript("""
        CREATE TABLE parts (id INTEGER PRIMARY KEY, name TEXT NOT NULL, material TEXT, mass_g REAL, stock INTEGER DEFAULT 0, drawing BLOB, note TEXT);
        CREATE TABLE measurements (id INTEGER PRIMARY KEY, part_id INTEGER NOT NULL REFERENCES parts(id), taken_at TEXT, diameter_mm REAL, ok BOOLEAN);
        CREATE TABLE suppliers (code TEXT PRIMARY KEY, city TEXT, rating REAL) WITHOUT ROWID;
        CREATE VIEW low_stock AS SELECT name, material, stock FROM parts WHERE stock < 20 ORDER BY stock;
    """)
    for i in range(1, 61):
        db.execute("INSERT INTO parts VALUES (?,?,?,?,?,?,?)", (
            i, f"{PARTS[i % 10]} {chr(65 + i // 10)}", rng.choice(MATERIALS), round(rng.uniform(4, 900), 1), rng.randrange(0, 200),
            bytes(rng.randrange(200, 90000)) if i % 3 else None, None if i % 4 else "check the edge\nbefore packing"))
    start = datetime.datetime(2026, 3, 2, 8)
    for i in range(1, 4201):
        db.execute("INSERT INTO measurements VALUES (?,?,?,?,?)", (
            i, rng.randrange(1, 61), (start + datetime.timedelta(minutes=7 * i)).isoformat(sep=" "), round(rng.gauss(24, .02), 4), int(rng.random() > .05)))
    for i, city in enumerate(CITIES):
        db.execute("INSERT INTO suppliers VALUES (?,?,?)", (f"S-{i + 1:02}", city, round(rng.uniform(2, 5), 1)))
    db.commit()
    db.close()


def odd_sqlite():
    db = database("odd.db")
    db.executescript("""
        CREATE TABLE "a ""quoted"" name; DROP TABLE x" ("column with spaces" INT, "select" TEXT, "ü-column" REAL, "" TEXT);
        CREATE TABLE empty_table (a, b, c);
        CREATE TABLE "values" (v);
        CREATE TABLE generated (a INTEGER, b INTEGER GENERATED ALWAYS AS (a * 2) VIRTUAL, c TEXT AS ('x' || a) STORED);
        CREATE VIRTUAL TABLE search USING fts5(title, body);
        CREATE VIRTUAL TABLE boxes USING rtree(id, x0, x1);
        CREATE VIEW broken AS SELECT absent FROM missing;
        CREATE VIEW endless AS WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM c) SELECT count(*) AS n FROM c;
        CREATE VIEW long_list AS WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM c) SELECT x FROM c;
        CREATE VIEW twice AS SELECT a, a, b FROM generated;
    """)
    db.execute('INSERT INTO "a ""quoted"" name; DROP TABLE x" VALUES (1, ?, 2.5, ?)', ("tab\there", "evil \u202egnp.exe"))
    values = [None, 0, -1, 2**63 - 1, -2**63, 0.1, 1e300, -1e-300, 1.0, math.inf, "", "text", "çok güzel 🎉", "line\nbreak\r\nend", "nul\0inside",
              "x" * 5000, "ş" * 5000, "y" * 3_000_000, b"", b"\0\1\2", bytes(20_000_000)]
    db.executemany('INSERT INTO "values" VALUES (?)', [(v,) for v in values])
    db.execute("INSERT INTO \"values\" VALUES (CAST(x'ff41fe' AS TEXT))")
    db.executemany("INSERT INTO generated(a) VALUES (?)", [(1,), (2,), (None,)])
    db.execute("INSERT INTO search VALUES ('first', 'made up text')")
    db.execute("INSERT INTO boxes VALUES (1, 0.5, 2.5)")
    db.commit()
    db.close()

    db = database("wide.sqlite3")
    db.execute(f"CREATE TABLE wide ({', '.join(f'c{i} INTEGER' for i in range(1500))})")
    db.executemany(f"INSERT INTO wide VALUES ({','.join('?' * 1500)})", [[r * 1500 + c for c in range(1500)] for r in range(30)])
    db.commit()
    db.close()
    database("no-tables.db3").executescript("PRAGMA user_version = 7; CREATE TABLE t(a); DROP TABLE t; VACUUM;")
    db = database("utf16.db")
    db.executescript("PRAGMA encoding = 'UTF-16le'; CREATE TABLE t(a TEXT); INSERT INTO t VALUES ('Şu çılgın 🎈'), ('b');")
    db.close()


def difficult_sqlite():
    """Databases that are fine, but need more than the usual."""
    db = database("long-view.db")
    db.executescript(f"""
        CREATE TABLE t(a);
        INSERT INTO t VALUES (1);
        CREATE VIEW parts AS {" UNION ALL ".join(f"SELECT a + {i} AS a FROM t" for i in range(300))};
        CREATE VIEW largest AS SELECT max({", ".join(map(str, range(120)))}) AS m;
    """)
    db.close()
    db = database("own-function.db")
    db.create_function("own", 1, lambda x: x, deterministic=True)
    db.executescript("CREATE TABLE t(a, b AS (own(a)), c); INSERT INTO t VALUES (5, 'x'), (6, 'y');")
    db.close()
    db = database("latin-name.db")
    db.executescript("CREATE TABLE nameXX(b); CREATE TABLE t(a); INSERT INTO t VALUES (1);")
    db.close()
    (out / "latin-name.db").write_bytes((out / "latin-name.db").read_bytes().replace(b"nameXX", b"name\xe9\xff"))


def wal():
    db = database("wal.db")
    db.executescript("PRAGMA journal_mode = WAL; CREATE TABLE t(a); INSERT INTO t VALUES ('in the database'); PRAGMA wal_checkpoint(TRUNCATE);")
    db.execute("PRAGMA wal_autocheckpoint = 0")
    db.execute("INSERT INTO t VALUES ('only in the -wal file')")
    db.commit()
    # Copies of the open files, as if another program still had them open.
    for suffix in ("", "-wal"):
        shutil.copy(out / f"wal.db{suffix}", out / f"wal-open.db{suffix}")
    db.close()
    # In WAL mode, but nothing beside it.
    (out / "wal.db").rename(out / "wal-closed.db")


def big_sqlite(rows):
    db = database("big.sqlite")
    db.execute("CREATE TABLE log (id INTEGER PRIMARY KEY, t REAL, name TEXT, filler TEXT)")
    db.executemany("INSERT INTO log VALUES (?,?,?,?)", ((i, i / 10, f"sensor {i % 13}", "abcdefghij" * 40) for i in range(rows)))
    db.executescript("CREATE INDEX names ON log(name, filler, t); ANALYZE; CREATE TABLE uncounted AS SELECT * FROM log; ")
    db.commit()
    db.close()


def parquet():
    n = 2500
    start = datetime.datetime(2026, 1, 1, tzinfo=datetime.timezone.utc)
    table = pa.table({
        "time": pa.array([start + datetime.timedelta(minutes=10 * i) for i in range(n)], pa.timestamp("ms", tz="UTC")),
        "station": pa.array([CITIES[i % 7] for i in range(n)]).dictionary_encode(),
        "temperature_c": pa.array(np.round(14 + 9 * np.sin(np.arange(n) / 23) + npr.normal(0, .6, n), 2)),
        "humidity": pa.array([None if i % 11 == 5 else int(v) for i, v in enumerate(npr.integers(30, 95, n))], pa.int16()),
        "wind_m_s": pa.array(np.round(npr.gamma(2, 1.7, n), 1), pa.float32()),
        "rain": pa.array([bool(v) for v in npr.random(n) > .8]),
    })
    for codec in ("none", "snappy", "gzip", "zstd", "lz4", "brotli"):
        pq.write_table(table, out / f"weather-{codec}.parquet", compression=codec, row_group_size=900)
    plain = table.set_column(1, "station", table["station"].cast(pa.string()))
    pq.write_table(plain, out / "weather-v2.parquet", compression="zstd", data_page_version="2.0", version="2.6", use_dictionary=False,
                   column_encoding={"temperature_c": "BYTE_STREAM_SPLIT", "time": "DELTA_BINARY_PACKED", "station": "DELTA_BYTE_ARRAY"})

    day = datetime.date(2026, 2, 28)
    D = decimal.Decimal
    types = pa.table({
        "i8": pa.array([-128, None, 127], pa.int8()), "u8": pa.array([0, None, 255], pa.uint8()),
        "u32": pa.array([0, None, 2**32 - 1], pa.uint32()), "u64": pa.array([0, None, 2**64 - 1], pa.uint64()),
        "i64": pa.array([-2**63, None, 2**63 - 1]),
        "f16": pa.array([np.float16(1.5), None, np.float16(-0.25)], pa.float16()),
        "f32": pa.array([0.1, None, float("nan")], pa.float32()), "f64": pa.array([0.1, None, float("-inf")]),
        "dec9": pa.array([D("-1.05"), None, D("12345.67")], pa.decimal128(9, 2)),
        "dec38": pa.array([D("-0.0000000001"), None, D("1234567890123456789012345678.0123456789")], pa.decimal128(38, 10)),
        "date": pa.array([day, None, datetime.date(1900, 1, 1)]),
        "time_ms": pa.array([datetime.time(23, 59, 59, 5000), None, datetime.time(0)], pa.time32("ms")),
        "time_ns": pa.array([1, None, 86_399_999_999_999], pa.time64("ns")),
        "ts_us": pa.array([datetime.datetime(1969, 12, 31, 23, 59, 59, 999999), None, datetime.datetime(2026, 1, 2, 3, 4, 5)], pa.timestamp("us")),
        "ts_ns": pa.array([1, None, 1_767_323_045_123_456_789], pa.timestamp("ns", tz="UTC")),
        "text": pa.array(["", None, "İğne 🎉\nsecond line"]), "bytes": pa.array([b"", None, b"\xff" * 1500]),
        "fixed": pa.array([b"abcd", None, b"wxyz"], pa.binary(4)),
        "list": pa.array([[1, 2, None], None, []], pa.list_(pa.int32())),
        "nested": pa.array([[[1], [2, 3]], None, [[], None]], pa.list_(pa.list_(pa.int64()))),
        "struct": pa.array([{"a": 1, "b": {"c": "x"}}, None, {"a": None, "b": None}]),
        "map": pa.array([[("k", 1.5), ("m", None)], None, []], pa.map_(pa.string(), pa.float64())),
        "null": pa.nulls(3), "bool": pa.array([True, None, False]),
    })
    pq.write_table(types, out / "types.parquet", version="2.6")
    pq.write_table(types.select(["ts_us", "i64"]), out / "int96.parquet", use_deprecated_int96_timestamps=True)
    ids = pa.array([uuid.UUID(int=i << 64 | 5).bytes for i in range(3)], pa.binary(16))
    pq.write_table(pa.table({"id": pa.ExtensionArray.from_storage(pa.uuid(), ids)}), out / "uuid.parquet")
    pq.write_table(table.slice(0, 0), out / "no-rows.parquet")
    pq.write_table(pa.table({f"column_{i}": pa.array([i, i + 1]) for i in range(1200)}), out / "wide.parquet")
    pq.write_table(pa.table({"üç \"kolon\"": [1], "a\nb": [2]}), out / "names.pq")


def difficult_parquet():
    pq.write_table(pa.Table.from_arrays([pa.array([1, 2]), pa.array(["a", "b"]), pa.array([[3], []])], names=["x", "x", "x"]), out / "same-names.parquet")
    # A few hundred bytes that unpack to millions of objects.
    lists = pa.array([np.zeros(30_000_000, "i4")], pa.list_(pa.int32()))
    pq.write_table(pa.table({"list": lists, "n": [7]}), out / "huge-list.parquet", compression="zstd")
    # Many elements, but no large value: long lists, and very many short ones.
    for name, rows, length in ("long-lists.parquet", 5_000, 4_000), ("short-lists.parquet", 4_000_000, 3):
        offsets = pa.array(np.arange(rows + 1, dtype="i4") * length)
        lists = pa.ListArray.from_arrays(offsets, pa.array(np.arange(rows * length, dtype="i4") % 2))
        pq.write_table(pa.table({"list": lists}), out / name, compression="zstd", data_page_size=1 << 18)


def big_parquet(rows):
    schema = pa.schema([("n", pa.int64()), ("x", pa.float64()), ("text", pa.string())])
    with pq.ParquetWriter(out / "big.parquet", schema, compression="zstd") as writer:
        for start in range(0, rows, 1_000_000):
            n = np.arange(start, start + 1_000_000)
            words = pa.DictionaryArray.from_arrays(pa.array(n % 7, pa.int8()), pa.array(CITIES)).cast(pa.string())
            writer.write_batch(pa.record_batch([pa.array(n), pa.array(npr.random(len(n))), words], schema=schema))


def fill_hdf5(f):
    f.attrs["title"] = "Tensile tests (made up)"
    f.attrs["operator"] = "nobody"
    f.attrs["year"] = 2026
    tests = f.create_group("tests")
    strain = np.linspace(0, .2, 1200)
    for i in range(1, 4):
        g = tests.create_group(f"specimen_{i}")
        g.attrs["width_mm"] = 10 + i / 10
        g.attrs["material"] = MATERIALS[i]
        stress = 320 * np.tanh(strain * 40) * (1 + strain) + npr.normal(0, 1.5, 1200)
        curve = np.rec.fromarrays([strain * 5, np.round(strain, 6), np.round(stress, 2)], names="time_s,strain,stress_mpa")
        d = g.create_dataset("curve", data=curve, compression="gzip", shuffle=True, chunks=(200,))
        d.attrs["units"] = ["s", "1", "MPa"]
        g.create_dataset("edges", data=npr.normal(0, 1, (24, 6)).astype("f4"))


def hdf5():
    for name, version in (("tensile.h5", "latest"), ("tensile-old.hdf5", "earliest")):
        with h5py.File(out / name, "w", libver=version) as f:
            fill_hdf5(f)
    for version in ("latest", "earliest"):
        with h5py.File(out / f"types-{version}.h5", "w", libver=version) as f:
            for t in ("i1", "u1", ">i2", "<u4", ">i8", "u8", "f2", ">f4", "f8", "c8", "?"):
                f[f"type {t.replace('<', 'little ').replace('>', 'big ')}"] = np.array([0, 1, 100], t)
            f["scalar"] = 42
            f["scalar text"] = "Merhaba 🎉"
            f["texts"] = ["one", "", "üç\nlines"]
            f["fixed texts"] = np.array([b"ab", b"abcd", b""])
            f["empty"] = h5py.Empty("f4")
            f["no rows"] = np.zeros((0, 3))
            f["cube"] = np.arange(60).reshape(3, 4, 5)
            f["matrix"] = np.arange(12.).reshape(3, 4)
            f.create_dataset("enum", data=[0, 2, 1], dtype=h5py.enum_dtype({"RED": 0, "GREEN": 1, "BLUE": 2}))
            lists = f.create_dataset("lists", (3,), dtype=h5py.vlen_dtype("i4"))
            lists[0], lists[1] = [1, 2, 3], []
            mixed = np.zeros(3, dtype=[("id", "i4"), ("tag", h5py.string_dtype()), ("xyz", "f4", (3,)), ("in", [("a", "u1"), ("b", "S3")])])
            mixed["id"], mixed["tag"], mixed["xyz"], mixed["in"]["b"] = [1, 2, 3], ["a", "bb", "ş"], [[1, 2, 3.5]] * 3, b"xy"
            f["compound"] = mixed
            f["compound matrix"] = mixed[:2].reshape(1, 2)
            f["opaque"] = np.array([b"12345678"] * 2, "V8")
            f["reference"] = np.array([f["cube"].ref, f["cube"].ref], dtype=h5py.ref_dtype)
            f.create_dataset("never written", (5, 2), "i4", fillvalue=-7)
            f.create_dataset("never written chunks", (5, 2), "i4", chunks=(2, 2), fillvalue=9)
            f.create_dataset("growing", (150, 3), "f8", chunks=(7, 3), maxshape=(None, 3), data=np.arange(450.).reshape(150, 3))
            f.create_dataset("growing both", (40, 30), "i4", chunks=(7, 4), maxshape=(None, None), data=np.arange(1200).reshape(40, 30))
            for name, options in {"gzip": dict(compression="gzip", shuffle=True), "lzf": dict(compression="lzf"), "lzf shuffled": dict(compression="lzf", shuffle=True),
                                  "checksum": dict(fletcher32=True), "scale offset": dict(scaleoffset=0)}.items():
                f.create_dataset(f"filter {name}", data=(np.arange(3000) // 7 * 3).reshape(1000, 3), chunks=(128, 3), **options)
            f["group/inner/deep"] = [1.5, 2.5]
            f["group/soft"] = h5py.SoftLink("/matrix")
            f["group/dangling"] = h5py.SoftLink("/not here")
            f["group/external"] = h5py.ExternalLink("tensile.h5", "/tests")
            f["group/loop"] = f["group"]
            f.create_group("no members")
            f["matrix"].attrs.update({"text": "value", "numbers": np.arange(500), "matrix": np.eye(2), "flag": True, "none": h5py.Empty("i4"), "words": ["a", "b"]})
            for i in range(20):  # more than fit into the header
                f["no members"].attrs[f"attribute {i:02}"] = i
    with h5py.File(out / "elsewhere.h5", "w", libver="latest") as f:
        layout = h5py.VirtualLayout((3, 4), "f8")
        layout[:] = h5py.VirtualSource("types-latest.h5", "matrix", (3, 4))
        f.create_virtual_dataset("virtual", layout)
        (out / "raw.bin").write_bytes(b"\7" * 80)
        f.create_dataset("external data", (10,), "f8", external=[("raw.bin", 0, 80)])
        f["fine"] = [1, 2, 3]
    # h5py has no writer for these two, so the chunks are made here.
    with h5py.File(out / "plugins.h5", "w") as f:
        data = (np.arange(400, dtype="<i4") // 5).tobytes()
        lz4 = pa.compress(data, "lz4_raw", asbytes=True)
        for name, number, chunk in (("zstandard", 32015, pa.compress(data, "zstd", asbytes=True)),
                                    ("lz4", 32004, struct.pack(">QII", len(data), len(data), len(lz4)) + lz4), ("unknown", 32001, data)):
            options = h5py.h5p.create(h5py.h5p.DATASET_CREATE)
            options.set_chunk((400,))
            options.set_filter(number, h5py.h5z.FLAG_OPTIONAL, ())
            d = h5py.h5d.create(f.id, name.encode(), h5py.h5t.STD_I32LE, h5py.h5s.create_simple((400,)), options)
            d.write_direct_chunk((0,), chunk)
    with h5py.File(out / "userblock.h5", "w", userblock_size=1024) as f:
        f["x"] = [1, 2, 3]
    with h5py.File(out / "many.h5", "w", libver="latest") as f:
        for i in range(4000):
            f[f"d{i:04}"] = i
    with h5py.File(out / "deep.h5", "w") as f:
        f["/".join("g" * 60) + "/x"] = 1


def packed_hdf5():
    """Numbers that do not fill their bytes."""
    with h5py.File(out / "packed.h5", "w") as f:
        def dataset(name, kind, values, *filters):
            options = h5py.h5p.create(h5py.h5p.DATASET_CREATE)
            for number in filters:
                options.set_chunk((len(values),))
                options.set_filter(number)
            d = h5py.h5d.create(f.id, name, kind, h5py.h5s.create_simple((len(values),)), options)
            d.write(h5py.h5s.ALL, h5py.h5s.ALL, np.array(values))
        short = h5py.h5t.STD_I16LE.copy()
        short.set_precision(12)
        dataset(b"int12", short, [1, -1, 2047, -5])
        dataset(b"int12 n-bit", short, [1, -1, 2047, -5], h5py.h5z.FILTER_NBIT)
        upper = h5py.h5t.STD_U16BE.copy()
        upper.set_precision(10)
        upper.set_offset(6)
        dataset(b"uint10 big", upper, [0, 1, 1023])
        brain = h5py.h5t.IEEE_F16LE.copy()
        brain.set_fields(15, 7, 8, 0, 7)
        brain.set_ebias(127)
        dataset(b"bfloat16", brain, [1.5, -2.0, 0.0, 2.0**100])
        # The long double of Intel processors, on any computer.
        extended = h5py.h5t.IEEE_F64LE.copy()
        extended.set_size(16)
        extended.set_precision(80)
        extended.set_fields(79, 64, 15, 0, 64)
        extended.set_ebias(16383)
        extended.set_norm(h5py.h5t.NORM_NONE)
        dataset(b"float80", extended, [1.5, -2.0, 0.0, 0.1])


def big_hdf5(rows):
    with h5py.File(out / "big.h5", "w") as f:
        d = f.create_dataset("signal", (rows, 16), "f8")  # not compressed: a gigabyte or more
        block = npr.random((250_000, 16))
        for start in range(0, rows, len(block)):
            d[start:start + len(block)] = block
        f.create_dataset("columns", data=npr.random((3000, 4000)), chunks=(3000, 1), compression="gzip", compression_opts=1)


def not_ours():
    files = {
        "empty.db": b"", "short.db": b"SQL", "text.db": b"just some text\n" * 100, "random.sqlite": rng.randbytes(20000),
        "hdf4.hdf": b"\x0e\x03\x13\x01" + bytes(500), "classic.nc4": b"CDF\x01" + bytes(500), "berkeley.db": bytes(12) + struct.pack("<I", 0x61561) + bytes(500),
        "duck.db": bytes(8) + b"DUCK" + bytes(500), "encrypted.parquet": b"PARE" + bytes(100) + b"PARE", "half.parquet": b"PAR1" + bytes(100),
        "magic-only.sqlite": b"SQLite format 3\0", "magic-only.h5": b"\x89HDF\r\n\x1a\n", "bad-footer.parquet": b"PAR1" + bytes(50) + b"\xff\xff\xff\x7fPAR1",
    }
    for name, data in files.items():
        (out / name).write_bytes(data)
    for name in ("workshop.sqlite", "weather-snappy.parquet", "types.parquet", "tensile.h5", "tensile-old.hdf5", "types-latest.h5"):
        data = (out / name).read_bytes()
        stem, extension = name.rsplit(".", 1)
        (out / f"cut-{stem}.{extension}").write_bytes(data[:len(data) * 6 // 10])
        damaged = bytearray(data)
        for _ in range(60):
            damaged[rng.randrange(100, len(data))] ^= 1 << rng.randrange(8)
        (out / f"flipped-{stem}.{extension}").write_bytes(damaged)


if "--big" in sys.argv:
    big_sqlite(700_000)
    big_parquet(20_000_000)
    big_hdf5(12_000_000)
    sys.exit()
workshop()
odd_sqlite()
difficult_sqlite()
wal()
parquet()
difficult_parquet()
hdf5()
packed_hdf5()
not_ours()
print(f"{len(list(out.iterdir()))} files in {out.name}")
