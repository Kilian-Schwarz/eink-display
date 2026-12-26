"""Packt das Programm als eink-<ziel>.tar.gz: gleiche Eingabe, gleiche Bytes."""
import gzip
import io
import pathlib
import sys
import tarfile

source, target = map(pathlib.Path, sys.argv[1:3])
raw = io.BytesIO()
with tarfile.open(fileobj=raw, mode="w", format=tarfile.USTAR_FORMAT) as tar:
    entry = tarfile.TarInfo("eink")
    entry.size = source.stat().st_size
    entry.mode = 0o755
    with source.open("rb") as f:
        tar.addfile(entry, f)
with target.open("wb") as f, gzip.GzipFile("", "wb", 9, f, mtime=0) as gz:
    gz.write(raw.getvalue())
