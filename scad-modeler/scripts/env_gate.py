#!/usr/bin/env python3
from _engine import dispatch, load_module
if __name__ == "__main__":
    dispatch('env_gate')
else:
    globals().update(load_module('env_gate'))
