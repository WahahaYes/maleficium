#!/usr/bin/env python3
"""pack-tex.py <upstream tar> <out zip>: pack Maleficium's TeX files.

The upstream tar is Tectonic's TeX Live 2022 bundle,
https://data1b.fullyjustified.net/tlextras-2022.0r0.tar. The zip holds the same
files with the same bytes, in the same order. Names, order and dates are fixed,
so two runs with one zlib write the same zip. It is published as an asset of the
`tex` release. Prints the zip's sha256.
"""

import hashlib
import sys
import tarfile
import zipfile
from pathlib import Path

UPSTREAM_SHA256 = "425685e124746c15ba9bb8e0596bdaad98fce886afa347fbcf9ec0e9acd7fe79"
# Compressed already, or nearly so.
STORED = (".pfb", ".gz", ".png", ".jpg", ".pdf")
EPOCH = (1980, 1, 1, 0, 0, 0)


def sha256(path: Path) -> str:
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def pack(tar_path: Path, out: Path) -> int:
    """Write the zip and return how many files it holds."""
    names: set[str] = set()
    with tarfile.open(tar_path) as tar, zipfile.ZipFile(out, "w") as pack:
        for member in tar:
            name = member.name.removeprefix("./")
            content = tar.extractfile(member)
            if content is None:
                continue
            if "/" in name or name in names:
                raise ValueError(f"not a flat folder of distinct names: {name}")
            names.add(name)
            info = zipfile.ZipInfo(name, EPOCH)
            info.external_attr = 0o644 << 16
            stored = name.lower().endswith(STORED)
            info.compress_type = zipfile.ZIP_STORED if stored else zipfile.ZIP_DEFLATED
            pack.writestr(info, content.read(), compresslevel=6)
    return len(names)


def main() -> int:
    if len(sys.argv) != 3:
        print("usage: pack-tex.py <upstream tar> <out zip>", file=sys.stderr)
        return 2
    tar_path, out = Path(sys.argv[1]), Path(sys.argv[2])
    if (found := sha256(tar_path)) != UPSTREAM_SHA256:
        print(f"pack-tex: {tar_path} is not the pinned upstream file: {found}", file=sys.stderr)
        return 1
    part = out.with_name(out.name + ".part")
    count = pack(tar_path, part)
    part.replace(out)
    print(f"{sha256(out)}  {out.name}  {count} files, {out.stat().st_size} bytes")
    return 0


if __name__ == "__main__":
    sys.exit(main())
