#!/usr/bin/env python3
import os
import sys
sys.path.insert(0, os.path.join(os.path.dirname(__file__), "..", "scripts"))
from _engine import dispatch, load_module
if __name__ == "__main__":
    dispatch('gen_validate_schema', legacy_path=os.path.join(os.path.dirname(__file__), "legacy", 'validate_schema.py'), source_path=__file__, rust_command=["gen", "validate-schema"])
else:
    globals().update(load_module('gen_validate_schema', legacy_path=os.path.join(os.path.dirname(__file__), "legacy", 'validate_schema.py'), source_path=__file__))
