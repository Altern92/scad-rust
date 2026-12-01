#!/usr/bin/env python3
from _engine import dispatch, load_module
if __name__ == "__main__":
    dispatch("validation_log")
else:
    globals().update(load_module("validation_log"))
