#!/usr/bin/env python3
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent))
from _engine import dispatch, load_module

_LEGACY = Path(__file__).resolve().parent / "legacy" / "check_metal_dfm.py"
if __name__ == "__main__":
    dispatch("check_metal_dfm", legacy_path=str(_LEGACY), source_path=str(_LEGACY))
else:
    globals().update(load_module("check_metal_dfm", legacy_path=str(_LEGACY), source_path=str(_LEGACY)))
