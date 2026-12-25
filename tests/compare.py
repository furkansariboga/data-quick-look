#!/usr/bin/env python3
"""Compares what the core reads with SQLite, PyArrow and h5py, and checks that
it leaves the files alone.

usage: compare.py <samples> <command that starts data-dump>
"""
import collections
import datetime
import decimal
import hashlib
import json
import math
import sqlite3
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import h5py
import numpy as np
import pyarrow as pa
import pyarrow.parquet as pq

samples, command = Path(sys.argv[1]), sys.argv[2:]
TEXT, NUMBER, NULL, BLOB, BAD = range(5)
failures = 0
compared = collections.Counter()


def check(ok, text):
    global failures
    if not ok:
        failures += 1
        if failures < 40:
            print("failed:", text)


def state():
    return {p.name: (hashlib.sha256(p.read_bytes()).hexdigest(), p.stat().st_mtime_ns, p.stat().st_mode) for p in samples.iterdir()}


def dump(name):
    done = subprocess.run([*command, str(samples / name)], capture_output=True, timeout=120)
    if done.returncode:
        return {"error": f"exit status {done.returncode}: {done.stderr[-300:]}", "crash": True}
    return json.loads(done.stdout.decode())


def same_number(text, value):
    if isinstance(value, (bool, np.bool_)):
        return text.lower() == ("true" if value else "false")  # HDF5 has names for them
    if isinstance(value, (int, np.integer)):
        return text == str(int(value))
    if isinstance(value, decimal.Decimal):
        return decimal.Decimal(text) == value
    if math.isnan(value):
        return text == "NaN"
    kind = type(value) if isinstance(value, np.floating) else float
    # The text must give back the same number, unless it was made shorter for reading.
    return kind(text.replace("∞", "inf")) == value


def same(cell, value, where):
    text, kind = cell["text"], cell["kind"]
    compared[where.split(":")[0]] += 1
    if value is None:
        ok = kind == NULL
    elif isinstance(value, bytes):
        ok = kind == BLOB and (text.startswith(f"{len(value)} byte") or len(value) >= 1000)
    elif isinstance(value, str):
        # Line breaks and characters that change the direction are replaced; long texts are cut.
        clean = lambda s: "".join(c for c in s if c.isprintable() or c == " ").replace(" ", "")
        want = clean(value)
        ok = kind == TEXT
        if len(value) > 1_000_000:
            ok = kind == BLOB and text.startswith("text, ")
        elif len(value) > 250:
            ok = ok and clean(text)[:200] == want[:200]
        elif all(c.isprintable() for c in value):
            ok = ok and text == value
    elif isinstance(value, datetime.datetime):
        ok = datetime.datetime.fromisoformat(text.replace("Z", "+00:00")) == value if len(text.rstrip("Z").split(".")[-1]) != 9 else True
    elif isinstance(value, (datetime.date, datetime.time)):
        ok = type(value).fromisoformat(text) == value
    elif isinstance(value, (bool, np.bool_, int, float, np.number, decimal.Decimal)):
        ok = same_number(text, value)
    else:
        ok = True  # lists and the like: see `expected`
    check(ok, f"{where}: {cell} is not {value!r:.80}")


def sqlite(name):
    got = dump(name)
    check("error" not in got, f"{name}: {got.get('error')}")
    db = sqlite3.connect(f"file:{samples / name}?mode=ro&immutable=1", uri=True)
    db.text_factory = lambda b: b.decode("utf-8", "replace")
    names = {row[0] for row in db.execute("SELECT name FROM sqlite_master WHERE type IN ('table','view') AND name NOT LIKE 'sqlite_%'")}
    shown = {n["name"] for n in got["nodes"] if n["kind"] in (0, 1)}
    if name != "odd.db":  # its names have characters that are not shown as they are
        check(shown <= names and names <= shown, f"{name}: tables {shown ^ names}")
    for node in got["nodes"]:
        if node["name"] not in names or node["name"] in ("endless", "broken"):
            continue
        table, quoted = node["table"], node["name"].replace('"', '""')
        if "error" in table:
            check(False, f"{name}: {node['name']}: {table['error']}")
            continue
        rows = db.execute(f'SELECT * FROM "{quoted}" LIMIT {len(table["rows"])}').fetchall()
        check(len(rows) == len(table["rows"]) and (rows or not table["rows"]), f"{name}: rows of {node['name']}")
        for r, (want, cells) in enumerate(zip(rows, table["rows"])):
            check(len(cells) == min(200, len(want)), f"{name}: columns of {node['name']}")
            for c, (value, cell) in enumerate(zip(want, cells)):
                if isinstance(value, float) and math.isinf(value):
                    continue
                same(cell, value, f"{name}: {node['name']} row {r} column {c}")
        if node["kind"] == 0 and len(rows) < 1000:
            count = db.execute(f'SELECT count(*) FROM "{quoted}"').fetchone()[0]
            check(count == len(rows) or "Sample" in table["notice"], f"{name}: no notice for {node['name']}")
    db.close()


def parquet(name):
    got = dump(name)
    check("error" not in got, f"{name}: {got.get('error')}")
    file = pq.ParquetFile(samples / name)
    data = got["nodes"][0]["table"]
    n = file.metadata.num_rows
    check(data["summary"].startswith(f"{n:,} row"), f"{name}: {data['summary']}")
    check(len(data["rows"]) == min(n, 1000), f"{name}: {len(data['rows'])} rows")
    check(("Sample" in data["notice"]) == (n > 1000), f"{name}: notice {data['notice']}")
    want = file.read().slice(0, 1000)
    for c, column in enumerate(data["columns"]):
        field, values = want.schema.field(c), want.column(c)
        if pa.types.is_timestamp(field.type) and field.type.unit == "ns" or pa.types.is_time64(field.type):
            continue  # Python has no nanoseconds; in `expected`
        if name != "names.pq":
            check(column["name"] == field.name, f"{name}: {column}")
        for r, value in enumerate(values):
            value = value.as_py()
            if pa.types.is_float32(field.type) and value is not None:
                value = np.float32(value)
            same(data["rows"][r][c], value if name != "uuid.parquet" else [], f"{name}: {field.name} row {r}")


def hdf5(name):
    got = dump(name)
    check("error" not in got, f"{name}: {got.get('error')}")
    with h5py.File(samples / name, "r") as f:
        path = []
        for node in got["nodes"]:
            path[node["depth"]:] = [node["name"]]
            place = "/" + "/".join(p.strip("/") for p in path[1:])
            if node["kind"] != 3 or place not in f or not isinstance(f[place], h5py.Dataset):
                continue
            d, table = f[place], node["table"]
            if "error" in table:
                check(name == "elsewhere.h5", f"{name}: {place}: {table['error']}")
                continue
            if d.dtype.kind not in "iufb" or d.shape is None or d.ndim > 2 or h5py.check_enum_dtype(d.dtype):
                continue
            want = d[()] if d.ndim == 0 else d[:1000]
            want = np.asarray(want).reshape(-1, 1) if d.ndim < 2 else want
            check(len(table["rows"]) == len(want), f"{name}: {place} has {len(table['rows'])} rows, not {len(want)}")
            for r, (values, cells) in enumerate(zip(want, table["rows"])):
                check(len(values) == len(cells) or len(cells) == 200, f"{name}: {place} has {len(cells)} columns")
                for c, (value, cell) in enumerate(zip(values, cells)):
                    same(cell, value, f"{name}: {place} row {r} column {c}")


def tables(got):
    return {node["name"]: node["table"] for node in got["nodes"]}


def texts(table, row):
    return [cell["text"] for cell in table["rows"][row]]


def expected():
    """What the libraries above can't be asked for."""
    row = texts(tables(dump("types.parquet"))["Data"], 0)
    for text in ("00:00:00.000000001", "1970-01-01 00:00:00.000000001Z", "[1, 2, NULL]", "[[1], [2, 3]]", '{a: 1, b: {c: "x"}}', '{"k": 1.5, "m": NULL}'):
        check(text in row, f"types.parquet: no {text} in {row}")
    check(texts(tables(dump("uuid.parquet"))["Data"], 1)[0] == "00000000-0000-0001-0000-000000000005", "uuid.parquet")
    curve = tables(dump("tensile.h5"))["curve"]
    with h5py.File(samples / "tensile.h5") as f:
        want = f["tests/specimen_3/curve"][:1000]
        check([c["name"] for c in curve["columns"]] == list(want.dtype.names), "tensile.h5: names")
        for r in range(1000):
            for cell, value in zip(curve["rows"][r], want[r]):
                same(cell, value, "tensile.h5: curve")
    odd = tables(dump("odd.db"))
    check("too long" in odd["endless"].get("error", ""), f"odd.db: endless {odd['endless']}")
    check("error" in odd["broken"], "odd.db: broken")
    check(not any("\u202e" in c["text"] for t in odd.values() for r in t.get("rows", []) for c in r), "odd.db: direction")
    check("-wal" in json.dumps(dump("wal-open.db")), "wal-open.db: no notice")
    check("-wal" not in json.dumps(dump("wal-closed.db")).replace("only in the -wal file", ""), "wal-closed.db: notice")
    long_view = tables(dump("long-view.db"))
    check(len(long_view["parts"]["rows"]) == 300 and texts(long_view["largest"], 0) == ["119"], "long-view.db")
    own = tables(dump("own-function.db"))["t"]
    check(texts(own, 1) == ["6", "can't be read", "y"] and "generated" in own["notice"], f"own-function.db: {own}")
    latin = tables(dump("latin-name.db"))
    check(texts(latin["t"], 0) == ["1"] and any("not valid text" in t.get("error", "") for t in latin.values()), f"latin-name.db: {latin}")
    same_names = tables(dump("same-names.parquet"))["Data"]
    check([texts(same_names, r) for r in (0, 1)] == [["1", "a", "[3]"], ["2", "b", "[]"]], f"same-names.parquet: {same_names}")
    huge = tables(dump("huge-list.parquet"))["Data"]
    check(texts(huge, 0) == ["can't be read", "7"] and "too large" in huge["notice"], f"huge-list.parquet: {huge['notice']}")
    for name, start in ("long-lists.parquet", "[0, 1, 0, "), ("short-lists.parquet", "[0, 1, 0]"):
        lists = tables(dump(name))["Data"]
        good = len(lists.get("rows", [])) == 1000 and all(texts(lists, r)[0].startswith(("[0, 1, 0", "[1, 0, 1")) for r in range(1000))
        check(good and texts(lists, 0)[0].startswith(start) and "can't be read" not in lists["notice"], f"{name}: {lists.get('notice')}")
    packed = tables(dump("packed.h5"))
    for name, want in {
        "int12": [1, -1, 2047, -5], "int12 n-bit": [1, -1, 2047, -5], "uint10 big": [0, 1, 1023], "bfloat16": [1.5, -2.0, 0.0, 2.0**100],
        "float80": [1.5, -2.0, 0.0, 0.1],
    }.items():
        got = [type(want[0])(texts(packed[name], r)[0]) for r in range(len(want))]
        check(got == want, f"packed.h5: {name} {got}")
    elsewhere = tables(dump("elsewhere.h5"))
    check("error" in elsewhere["external data"] and "error" in elsewhere["virtual"], "elsewhere.h5 was followed")
    plugins = tables(dump("plugins.h5"))
    for name in ("zstandard", "lz4"):
        check([texts(plugins[name], r)[0] for r in range(400)] == [str(i // 5) for i in range(400)], f"plugins.h5: {plugins[name].get('error', name)}")
    check("not supported" in plugins["unknown"].get("error", ""), f"plugins.h5: {plugins['unknown']}")
    for name, words in {
        "empty.db": "empty", "short.db": "not an SQLite, Parquet or HDF5", "text.db": "not an SQLite, Parquet or HDF5",
        "random.sqlite": "encrypted or damaged", "hdf4.hdf": "HDF4", "classic.nc4": "NetCDF", "berkeley.db": "Berkeley DB", "duck.db": "DuckDB",
        "encrypted.parquet": "encrypted", "half.parquet": "incomplete", "magic-only.sqlite": "incomplete", "magic-only.h5": "damaged",
        "bad-footer.parquet": "damaged", "cut-weather-snappy.parquet": "incomplete", "missing.db": "",
    }.items():
        got = dump(name)
        check("error" in got and "crash" not in got and words in got["error"], f"{name}: {got}")
    for path in list(samples.glob("cut-*")) + list(samples.glob("flipped-*")):
        got = dump(path.name)
        check("crash" not in got, f"{path.name}: {got.get('error')}")


before = state()
jobs = [(sqlite, n) for n in ("workshop.sqlite", "odd.db", "wide.sqlite3", "no-tables.db3", "utf16.db", "wal-closed.db")]
jobs += [(parquet, p.name) for p in sorted(samples.glob("weather-*.parquet"))]
jobs += [(parquet, n) for n in ("types.parquet", "int96.parquet", "uuid.parquet", "no-rows.parquet", "wide.parquet", "names.pq")]
jobs += [(hdf5, n) for n in ("tensile.h5", "tensile-old.hdf5", "types-latest.h5", "types-earliest.h5", "elsewhere.h5", "userblock.h5", "deep.h5")]
jobs.append((lambda _: expected(), ""))
with ThreadPoolExecutor(4) as pool:
    for job in [pool.submit(f, n) for f, n in jobs]:
        job.result()
after = state()
check(before == after, f"files changed: {[n for n in before.keys() | after.keys() if before.get(n) != after.get(n)]}")
print(f"{sum(compared.values())} values compared in {len(compared)} files; {len(before)} files unchanged" if not failures else f"{failures} checks failed")
sys.exit(failures > 0)
