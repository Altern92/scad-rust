#!/usr/bin/env python3
from _engine import dispatch, load_module
if __name__ == "__main__":
    dispatch('motion_sweep')
else:
    globals().update(load_module('motion_sweep'))
