#!/usr/bin/env python3
import os
import sys
sys.path.insert(0, os.path.join(os.path.dirname(__file__), "..", "scripts"))
from _engine import dispatch, load_module
if __name__ == "__main__":
    dispatch('hook_scad_stop_gate', legacy_path=os.path.join(os.path.dirname(__file__), "legacy", 'scad_stop_gate.py'), source_path=__file__, rust_command=["hook", "stop-gate"])
else:
    globals().update(load_module('hook_scad_stop_gate', legacy_path=os.path.join(os.path.dirname(__file__), "legacy", 'scad_stop_gate.py'), source_path=__file__))
