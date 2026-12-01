"""Numeric comparison for outputs whose contract permits rounding drift."""

from datetime import datetime
from decimal import Decimal
import csv
import json
import re


NUMBER = rb"-?\d+(?:\.\d+)?(?:[eE][+-]?\d+)?"
EXTENT_ROW = re.compile(rb"(" + NUMBER + rb") (" + NUMBER + rb") (" + NUMBER + rb")\n")


def tolerances(path, checker, pattern):
    with path.open(encoding="utf-8", newline="") as stream:
        rows = {(row["checker"], row["pattern"]): (Decimal(row["abs"]), Decimal(row["rel"]))
                for row in csv.DictReader(stream, dialect="excel-tab")}
    for key in ((checker, pattern), (checker, "*"), ("*", pattern), ("*", "*")):
        if key in rows:
            absolute, relative = rows[key]
            if not all(value.is_finite() and value >= 0 for value in (absolute, relative)):
                raise ValueError(f"invalid tolerances for {key}")
            return absolute, relative
    raise ValueError(f"no tolerances for {checker}/{pattern}")


def close_enough(expected, actual, tolerance):
    absolute, relative = tolerance
    return abs(actual - expected) <= absolute + relative * abs(expected)


def extent_stdout_matches(oracle, candidate, tolerance=(Decimal("1e-6"), Decimal("1e-6"))):
    """Compare the three STL extents per line, preserving line count and shape."""
    oracle_rows = oracle.splitlines(keepends=True)
    candidate_rows = candidate.splitlines(keepends=True)
    if len(oracle_rows) != len(candidate_rows):
        return False
    for oracle_row, candidate_row in zip(oracle_rows, candidate_rows):
        left = EXTENT_ROW.fullmatch(oracle_row)
        right = EXTENT_ROW.fullmatch(candidate_row)
        if left is None or right is None:
            if oracle_row != candidate_row:
                return False
            continue
        for expected, actual in zip(left.groups(), right.groups()):
            if not close_enough(Decimal(expected.decode("ascii")), Decimal(actual.decode("ascii")), tolerance):
                return False
    return True



def json_stdout_matches(oracle, candidate, tolerance):
    def invalid_constant(name):
        raise ValueError(f"nonfinite JSON number: {name}")

    def parse(data):
        return json.loads(data, parse_int=Decimal, parse_float=Decimal, parse_constant=invalid_constant)

    def matches(expected, actual):
        if type(expected) is not type(actual):
            return False
        if isinstance(expected, Decimal):
            return close_enough(expected, actual, tolerance)
        if isinstance(expected, dict):
            return expected.keys() == actual.keys() and all(matches(value, actual[key]) for key, value in expected.items())
        if isinstance(expected, list):
            return len(expected) == len(actual) and all(matches(left, right) for left, right in zip(expected, actual))
        return expected == actual

    expected = parse(oracle)
    try:
        actual = parse(candidate)
    except (UnicodeError, ValueError):
        return False
    return matches(expected, actual)


def validation_log_records(path):
    records = []
    for line in path.read_text(encoding="utf-8").splitlines():
        record = json.loads(line)
        timestamp = record.get("ts") if isinstance(record, dict) else None
        if not isinstance(timestamp, str):
            raise ValueError("missing validation log timestamp")
        parsed = datetime.fromisoformat(timestamp)
        if parsed.isoformat(timespec="seconds") != timestamp or not timestamp.endswith("+00:00"):
            raise ValueError(f"unexpected validation log timestamp: {timestamp}")
        records.append({**record, "ts": "<UTC timestamp>"})
    if not records:
        raise ValueError("empty validation log")
    return records
