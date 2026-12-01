#!/usr/bin/env python3
import os
import sys
sys.path.insert(0, os.path.join(os.path.dirname(__file__), "..", "scripts"))
from _engine import dispatch, load_module
if __name__ == "__main__":
    dispatch('gen_emit_part', legacy_path=os.path.join(os.path.dirname(__file__), "legacy", 'emit_part.py'), source_path=__file__, rust_command=["gen", "emit-part"])
else:
    globals().update(load_module('gen_emit_part', legacy_path=os.path.join(os.path.dirname(__file__), "legacy", 'emit_part.py'), source_path=__file__))
