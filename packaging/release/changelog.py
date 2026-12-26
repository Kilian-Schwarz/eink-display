#!/usr/bin/env python3
"""Gibt den Abschnitt einer Version aus CHANGELOG.md aus: changelog.py 2.1.0"""
import os
import pathlib
import re
import sys

root = pathlib.Path(__file__).resolve().parents[2]
text = pathlib.Path(os.environ.get("EINK_CHANGELOG", root / "CHANGELOG.md")).read_text("utf-8")
m = re.search(rf"^## \[{re.escape(sys.argv[1])}\][^\n]*\n(.*?)(?=^## |\Z)", text, re.M | re.S)
if not m or not m[1].strip():
    sys.exit(f"Fehler: Im CHANGELOG fehlt der Abschnitt [{sys.argv[1]}]")
print(m[1].strip())
