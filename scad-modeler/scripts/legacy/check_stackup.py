#!/usr/bin/env python3
"""1D tolerance stack-up along declared chains: worst case and RSS (P45, 2026-11-29).

Parts that each pass their own fit can still bind together: housing - bearing - spacer - bearing leaves
an axial gap only the sum of every tolerance decides. Nothing else adds them up.

stackup.json {"chains": [{"name", "links": [{"name", "nominal_mm", "sign": +1 | -1, and ONE tolerance:
  "tol_mm": t (symmetric +-t) | "dev_mm": [lower, upper] (mm from nominal) | "iso": "H7" (ISO 286 class,
  table and range in check_fits.py)}], "min_gap_mm" (default 0), "max_gap_mm" (optional, backlash),
  "method": "worst" (default) | "rss"}]}
The gap is sum(sign x size). Each link counts at its mid size, nominal + (lower + upper) / 2, with
half band t = (upper - lower) / 2. Worst case: mid gap -+ sum(t); RSS (statistical): mid gap -+ sqrt(sum(t^2))
(ASME Y14.5 / Drake, Dimensioning and Tolerancing Handbook). method "worst": FAIL when the worst-case gap
leaves [min, max]. method "rss": FAIL when the RSS gap leaves it, WARN when only the worst case does (fits
for most parts in a batch, not all). Printed parts: use the hole/peg tolerance measured on today's
calibration coupon (printer_profile.json), never a guessed FDM default.
shortcut: sizes are declared, not measured on the mesh; upgrade when a chain can name mesh features.

Usage: python3 check_stackup.py --project-dir . [--stackup stackup.json]
Exit: 0 pass, 2 nothing to check, 3 fail, 4 usage.
"""
import argparse
import json
import math
import os
import sys

EXIT_OK, EXIT_NONE, EXIT_FAIL, EXIT_USAGE = 0, 2, 3, 4
EPS = 1e-9   # float noise: 0.30 - 0.40 is -0.10000000000000003


def usage(msg):
    print(f"ERROR: {msg}", file=sys.stderr)
    sys.exit(EXIT_USAGE)


def band(chain, link):
    """(mid size, half band) of one link, mm."""
    where = f"chain {chain}: link {link.get('name', '?')}"
    keys = [k for k in ("tol_mm", "dev_mm", "iso") if k in link]
    if len(keys) != 1:
        usage(f"{where}: give exactly one of tol_mm, dev_mm, iso (got {keys or 'none'})")
    try:
        nom = float(link["nominal_mm"])
    except (KeyError, TypeError, ValueError):
        usage(f"{where}: nominal_mm missing or not a number")
    if keys[0] == "tol_mm":
        lo, hi = -abs(float(link["tol_mm"])), abs(float(link["tol_mm"]))
    elif keys[0] == "dev_mm":
        lo, hi = (float(v) for v in link["dev_mm"])
        if lo > hi:
            usage(f"{where}: dev_mm lower {lo:g} > upper {hi:g}")
    else:
        sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
        from check_fits import iso_limits, ISO
        if link["iso"] not in ISO:
            usage(f"{where}: unknown ISO class {link['iso']!r} (supported: {', '.join(ISO)})")
        try:
            lo, hi = (v - nom for v in iso_limits(link["iso"], nom))
        except ValueError as e:
            usage(f"{where}: {e}")
    return nom + (lo + hi) / 2, (hi - lo) / 2


def check(c):
    nm = c.get("name", "?")
    links = c.get("links") or usage(f"chain {nm}: no links")
    method = c.get("method", "worst")
    if method not in ("worst", "rss"):
        usage(f"chain {nm}: method {method!r} (worst or rss)")
    gap, tsum, tsq = 0.0, 0.0, 0.0
    for ln in links:
        if ln.get("sign") not in (1, -1):
            usage(f"chain {nm}: link {ln.get('name', '?')}: sign must be 1 or -1")
        mid, t = band(nm, ln)
        gap += ln["sign"] * mid
        tsum += t
        tsq += t * t
    rss = math.sqrt(tsq)
    # round off float noise so a zero gap prints 0.000, not -0.000
    gap, lo_w, hi_w, lo_r, hi_r = (round(v, 9) + 0.0 for v in (gap, gap - tsum, gap + tsum, gap - rss, gap + rss))
    gmin, gmax = float(c.get("min_gap_mm", 0.0)), c.get("max_gap_mm")
    judged = (lo_w, hi_w) if method == "worst" else (lo_r, hi_r)
    out, warns = [], []
    if judged[0] < gmin - EPS:
        out.append(f"gap {judged[0]:.3f} < min {gmin:g} ({'worst case' if method == 'worst' else 'rss'}) -- the parts "
                   "can bind -- Hint: lengthen the housing, shorten a spacer, or tighten the tolerance of the link with "
                   "the largest band")
    if gmax is not None and judged[1] > float(gmax) + EPS:
        out.append(f"gap {judged[1]:.3f} > max {float(gmax):g} -- too much play -- Hint: shorten the housing or add a "
                   "shim, or tighten the largest tolerance")
    if method == "rss" and not out and (lo_w < gmin - EPS or (gmax is not None and hi_w > float(gmax) + EPS)):
        warns.append(f"worst case {lo_w:.3f} .. {hi_w:.3f} leaves [{gmin:g}, {gmax if gmax is not None else 'inf'}]: "
                     "most assemblies fit, not every one -- Hint: use method worst for a one-off print")
    head = (f"chain {nm}: mid {gap:.3f}, worst {lo_w:.3f} .. {hi_w:.3f}, RSS {lo_r:.3f} .. {hi_r:.3f} "
            f"(min {gmin:g}{f', max {float(gmax):g}' if gmax is not None else ''}, "
            f"{'worst case' if method == 'worst' else 'rss'})")
    return head, out, warns


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--project-dir", default=".")
    ap.add_argument("--stackup", default="stackup.json")
    a = ap.parse_args()
    p = os.path.join(a.project_dir, a.stackup)
    if not os.path.isfile(p):
        print("SKIP stackup: no stackup.json (no tolerance chain declared)")
        return EXIT_NONE
    try:
        chains = json.load(open(p)).get("chains", [])
    except (ValueError, AttributeError) as e:
        usage(f"{p}: {e}")
    if not chains:
        print("SKIP stackup: stackup.json declares no chains")
        return EXIT_NONE
    fails = 0
    for c in chains:
        try:
            head, out, warns = check(c)
        except (KeyError, TypeError, ValueError) as e:
            usage(f"chain {c.get('name', '?')}: bad field ({e})")
        print(f"{'FAIL' if out else 'WARN' if warns else 'OK  '} {head}")
        for o in out + warns:
            print(f"       {o}")
        fails += bool(out)
    print(f"STACKUP: {len(chains)} chain(s), {fails} failure(s)")
    return EXIT_FAIL if fails else EXIT_OK


if __name__ == "__main__":
    sys.exit(main())
