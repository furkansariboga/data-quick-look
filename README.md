<img src="docs/icon.png" width="128" alt="">

# Data Quick Look

Select a SQLite, Parquet or HDF5 file in Finder, press Space, and look at its
tables. Free and open source.

![The table "parts" of a made-up SQLite database, with a list of its other tables](docs/preview.png)

[Türkçe](README.tr.md)

## Install

Needs macOS 10.15 or later on Intel, or macOS 11 or later on Apple silicon. One
app runs on both.

### With Homebrew

```bash
brew install --cask furkansariboga/tap/data-quick-look
```

```bash
open "/Applications/Data Quick Look.app"
```

Open the app once after you install it, and **once again after each
`brew upgrade`**. This tells macOS about the Quick Look extension. Homebrew does
not run on macOS 10.15. There, use the zip.

The app is not notarized. The [cask](https://github.com/furkansariboga/homebrew-tap)
removes the quarantine mark of the download from this app, so Gatekeeper does
not check it. If you do not want this, use the zip.

- Update: `brew upgrade --cask data-quick-look`, then open the app once.
- Uninstall: `brew uninstall --cask data-quick-look`

### With the zip

1. Download `DataQuickLook-….zip` from the [releases](../../releases) and open it.
2. Move **Data Quick Look** to your Applications folder.
3. Open the app. It is not notarized, because that needs a paid Apple account. If
   macOS refuses to open it, choose **Open Anyway** in System Settings > Privacy &
   Security, or run this in Terminal:

   ```bash
   xattr -dr com.apple.quarantine "/Applications/Data Quick Look.app"
   ```

### Open the app once

macOS finds the extension when the app is opened for the first time, and after
each update. Then select a file in Finder and press Space. The app also says
whether the extension is active.

## Files

| Format | Extensions |
| --- | --- |
| SQLite 3 | `.sqlite` `.sqlite3` `.sqlitedb` `.db` `.db3` `.s3db` `.sl3` `.gpkg` `.mbtiles` |
| Parquet | `.parquet` `.pq` `.parq` |
| HDF5 | `.h5` `.hdf5` `.he5` `.h5ad` `.nc4` `.hdf` |

The content decides, not the extension. If a `.db` or `.hdf` file is something
else, the preview says so.

## What it shows

- **SQLite:** tables and views, their columns with types and keys, and their rows.
- **Parquet:** the rows, the columns with types, compression and encodings, and
  the row groups.
- **HDF5:** the tree of groups and datasets, with shapes, types, filters,
  attributes and values. From datasets with three or more dimensions, it shows
  one slice.
- Numbers are on the right, `NULL` is gray, and binary data shows as its size.
- A yellow bar says when you see only a part of the data.
- Finder gets small pictures of the first table, except for `.sqlite`, `.sqlite3`
  and `.db` files. macOS does not let apps make pictures for these.

![A dataset in a made-up HDF5 file, with the tree of groups](docs/preview-hdf5.png)

## Limits

- The preview shows the first 1,000 rows and 200 columns of a table. It has no
  search, no sorting and no export.
- Long texts are cut after 300 characters.
- Reading a table stops after 5 seconds. This can happen with a slow SQLite view.
- A `-wal` file beside a SQLite database holds changes that are not in the
  database yet. The preview does not read it, but it tells you.
- Encrypted files cannot be shown.
- Parquet: a column whose lists have millions of elements cannot be shown. The
  preview tells you.
- HDF5: links to other files, external data and virtual datasets are not
  followed. Compression from plug-ins, such as Blosc, is not supported, except
  LZF, LZ4 and Zstandard. Szip was not tested. The tree stops at 3,000 entries
  and 32 levels.
- HDF4 and classic NetCDF files are other formats. They cannot be shown.

## If the preview does not appear

- Open the app. It says whether the extension is active.
- Another app can show the same files. macOS uses only one of them. Turn the other
  one off in System Settings, under Quick Look extensions.
- Another app can give your files its own type. See which type macOS uses:

  ```bash
  mdls -name kMDItemContentType table.parquet
  ```

  If Data Quick Look does not know that type, please open an issue that names it.
- Restart Quick Look:

  ```bash
  qlmanage -r
  ```

## Privacy and safety

The app never changes your files, and it does not use the network. The extensions
run in the macOS sandbox and can only read the file that is shown. SQLite opens
the database as read-only and immutable, so it creates no files beside it. It
cannot load extensions or attach other databases. The readers for Parquet and
HDF5 are written in Rust. SQLite and Zstandard are C libraries. The tests also
read thousands of damaged files.

## Build

Needs Xcode, CMake, Python 3 and Rust (with `rustup`).

```bash
rustup target add aarch64-apple-darwin x86_64-apple-darwin
```

```bash
python3 -m pip install -r tests/requirements.txt
```

```bash
scripts/build.sh
```

This builds, runs the tests, and writes the app and the zip to `dist/`.
`scripts/install.sh` installs that app for your user account.
`scripts/uninstall.sh` removes it.

| Folder | What it holds |
| --- | --- |
| `core/` | Readers for the three formats, in Rust |
| `mac/` | App, preview extension and thumbnail extension, in Objective-C++ |
| `packaging/icon/` | The app icon; `scripts/make-icon.sh` makes it |
| `tests/` | Makes sample files, and compares what the app reads with SQLite, PyArrow and h5py |

macOS 10.15 is the build target, but no test has run on a 10.15 machine yet.
Reports are welcome.

## Contact

Report problems in the [issues](../../issues), or write to furkansaribogaci@gmail.com.

## License

[MIT](LICENSE). The app includes SQLite (public domain), Zstandard (BSD) and Rust
libraries under free licenses. See [third_party/NOTICES.md](third_party/NOTICES.md),
which is also in the app.

This app is an independent project. It is not affiliated with, or endorsed by, the
projects and companies behind SQLite, Apache Parquet and HDF5. The names only say
which files it opens.
