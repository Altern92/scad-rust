#!/usr/bin/env python3
from pathlib import Path
from _engine import dispatch, load_module

_LEGACY = Path(__file__).resolve().parent / "legacy" / "check_stackup.py"
if __name__ == "__main__":
    dispatch("check_stackup", legacy_path=str(_LEGACY), source_path=str(_LEGACY))
else:
    globals().update(load_module("check_stackup", legacy_path=str(_LEGACY), source_path=str(_LEGACY)))
