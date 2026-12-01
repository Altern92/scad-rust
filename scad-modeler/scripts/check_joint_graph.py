#!/usr/bin/env python3
from _engine import dispatch, load_module
if __name__ == "__main__":
    dispatch('check_joint_graph')
else:
    globals().update(load_module('check_joint_graph'))
