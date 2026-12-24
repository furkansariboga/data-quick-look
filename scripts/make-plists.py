#!/usr/bin/env python3
"""Writes the Info.plist files of the app and its two extensions.

usage: make-plists.py <version> <output directory>

The list of file types is needed in three places, so it is kept here once.
"""
import plistlib
import sys

# Only shown in the About window.
DEVELOPER = 'Furkan "Asil" Sarıboğa'
YEAR = 2026  # of this version

ID = "io.github.furkansariboga.DataQuickLook"

# Extensions, a name, and the type identifiers that other apps declare for the
# same files. Quick Look compares identifiers literally, and macOS picks one of
# the declarations, so a preview needs all that are in use. To find the one of
# a file: mdls -name kMDItemContentType <file>
FORMATS = [
    ("sqlite", "SQLite database", ["sqlite", "sqlite3", "sqlitedb", "s3db", "sl3", "gpkg", "mbtiles"],
     ["org.sqlite.sqlite3", "org.sqlite.sqlite", "org.sqlite.v3", "com.database.sqlite3", "io.spacebar.sqlite", "io.spacebar.mbtiles"]),
    # Many programs use these extensions for files of their own. The names say no more than that.
    ("database-file", "Database file", ["db", "db3"], []),
    ("parquet", "Apache Parquet table", ["parquet", "pq", "parq"],
     ["org.apache.parquet", "com.rkrug.parquet", "io.spacebar.parquet", "net.parquette.format.parquet"]),
    ("hdf5", "HDF5 data file", ["h5", "hdf5", "he5", "h5ad", "nc4"],
     ["org.hdfgroup.hdf5", "ch.unibe.hdf5", "io.spacebar.h5", "io.spacebar.hdf5"]),
    ("hdf", "HDF data file", ["hdf"], ["org.hdfgroup.hdf"]),
]


def own(name):
    return f"io.github.furkansariboga.{name}"


def common(name, identifier, version, kind):
    return {
        "CFBundleDevelopmentRegion": "en",
        "CFBundleDisplayName": "Data Quick Look",
        "CFBundleExecutable": name,
        "CFBundleIdentifier": identifier,
        "CFBundleInfoDictionaryVersion": "6.0",
        "CFBundleName": "Data Quick Look",
        "CFBundlePackageType": kind,
        "CFBundleShortVersionString": version,
        "CFBundleSupportedPlatforms": ["MacOSX"],
        "CFBundleVersion": version,
        "LSMinimumSystemVersion": "10.15",
        "NSHumanReadableCopyright": "MIT License",
    }


def extension(name, version, point, principal, attributes):
    info = common(name, f"{ID}.{name}", version, "XPC!")
    info["NSExtension"] = {
        "NSExtensionPointIdentifier": point,
        "NSExtensionPrincipalClass": principal,
        "NSExtensionAttributes": attributes,
    }
    return info


def main():
    version, output = sys.argv[1:]
    types = [t for key, _, _, others in FORMATS for t in [own(key)] + others]
    app = common("DataQuickLook", ID, version, "APPL")
    app.update({
        "CFBundleIconFile": "AppIcon",
        "NSHumanReadableCopyright": f"© {YEAR} {DEVELOPER}",
        "LSApplicationCategoryType": "public.app-category.utilities",
        "NSHighResolutionCapable": True,
        "NSPrincipalClass": "NSApplication",
        "NSSupportsAutomaticGraphicsSwitching": True,
        "CFBundleDocumentTypes": [{
            "CFBundleTypeName": "Data file",
            "CFBundleTypeRole": "Viewer",
            "LSHandlerRank": "Alternate",  # never becomes the default by itself
            "LSItemContentTypes": types,
        }],
        "UTImportedTypeDeclarations": [{
            "UTTypeIdentifier": own(key),
            "UTTypeDescription": description,
            "UTTypeConformsTo": ["public.data"],
            "UTTypeTagSpecification": {"public.filename-extension": extensions},
        } for key, description, extensions, _ in FORMATS],
    })
    plists = {
        "App": app,
        "Preview": extension("Preview", version, "com.apple.quicklook.preview", "PreviewViewController",
                             {"QLSupportedContentTypes": types, "QLSupportsSearchableItems": False}),
        "Thumbnail": extension("Thumbnail", version, "com.apple.quicklook.thumbnail", "ThumbnailProvider",
                               {"QLSupportedContentTypes": types, "QLThumbnailMinimumDimension": 16}),
    }
    for name, content in plists.items():
        with open(f"{output}/{name}-Info.plist", "wb") as f:
            plistlib.dump(content, f)


main()
