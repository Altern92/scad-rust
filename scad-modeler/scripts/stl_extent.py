#!/usr/bin/env python3
from _engine import dispatch, load_module
if __name__ == "__main__":
    dispatch('stl_extent')
else:
    globals().update(load_module('stl_extent'))
