#!/usr/bin/env bash
# Render/validate every part under parts/ plus assembly.scad, in one call.
# Auto-discovers files (globs parts/*.scad) rather than a hand-maintained list,
# so it can't silently skip a part someone forgot to register.
#
# Usage:
#   scripts/validate_scad.sh --all              # every part + assembly.scad
#   scripts/validate_scad.sh <part_basename>     # just parts/<name>.scad
#   scripts/validate_scad.sh path/to/part.scad   # one file outside parts/ (openscad-cad)
#
# Flags used below (--hardwarnings, --check-parameters, --check-parameter-ranges)
# were confirmed present via `openscad --help` on 2026-08-16 -- see
# references/setup-notes.md in this skill if that ever needs re-checking.
#
# FAILURE POLICY (changed 2026-08-19, see INCIDENTS.md): this script does NOT
# stop at the first failure. An earlier version used `set -e`, so an
# unrelated early failure (e.g. an unresolved Critical assumption in
# calculations.md) aborted the whole run before connectivity, bore-
# reachability or mechanics checks ever executed -- and there was no way to
# tell "this check failed" from "this check never ran" from the exit code
# alone. That produced a real, confirmed failure mode: a model reported
# "R-04/R-09 show FAIL, but I manually verified the geometry separately" --
# an unverified self-assessment standing in for a gate that never actually
# ran, exactly what the whole rules-enforcement design exists to prevent.
# Every independent check below now runs regardless of earlier failures,
# and the script emits one machine-parseable `CHECK_RESULT <name>=STATUS`
# line per independent check (STATUS is PASS, FAIL, or SKIP) so a caller
# (check_rules.py) can determine one specific check's real verdict without
# it being conflated with an unrelated failure elsewhere in the same run.
# The script's own exit code is non-zero if ANYTHING failed, for a human
# running it directly.

set -uo pipefail

OPENSCAD=${OPENSCAD:-openscad}
BUILD_DIR=${BUILD_DIR:-build}
BACKEND=${BACKEND:-Manifold}
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
MODE=${1:---all}
# Every `python3` below now means the interpreter that has the mesh libraries (P1, 2026-11-01).
. "$SCRIPT_DIR/resolve_python.sh"

OVERALL_FAIL=0

# Best-effort validation-run logging (added 2026-08-21, see INCIDENTS.md):
# appends one JSON line per CHECK_RESULT to a machine-local log (see
# scripts/validation_log.py for why and where). Never blocks or fails the
# actual validation run -- stderr/exit are swallowed.
# Coverage counters. log_check() is the single place every check already
# reports through, so counting here covers all of them without touching 30
# call sites. "validate_scad_all" is the run's own verdict, not a check, and
# is excluded. A run that passed while half the surface was SKIP is a
# different claim from one that passed with everything exercised
# (INCIDENTS.md, 2026-09-12) -- and until now nothing told them apart.
CHK_PASS=0
CHK_FAIL=0
CHK_SKIP=0
CHK_INC=0
CHK_ADV=0
log_check() {
    if [ "$1" != "validate_scad_all" ]; then
        # Four outcomes, not two. A check that ran and could not determine an
        # answer is NOT the same as one that does not apply, and neither is a
        # success. SARIF result.kind names three of these (pass / fail /
        # notApplicable) and adds open for "could not determine"; TTCN-3 makes
        # inconc and none first-class verdicts; pytest exits 6 rather than 0
        # when nothing was collected. Collapsing them hides exactly the case
        # that matters (adversarial cross-field review, 2026-09-12).
        case "$4" in
            SKIP:*) CHK_SKIP=$((CHK_SKIP + 1)) ;;
            INCONCLUSIVE:*) CHK_INC=$((CHK_INC + 1)) ;;
            ADVISORY:*) CHK_ADV=$((CHK_ADV + 1)) ;;
            *) if [ "$2" -eq 0 ]; then CHK_PASS=$((CHK_PASS + 1)); else CHK_FAIL=$((CHK_FAIL + 1)); fi ;;
        esac
    fi
    python3 "$SCRIPT_DIR/validation_log.py" --checker "$1" --exit "$2" \
        --command "$3" --summary "$4" --project "$PWD" >/dev/null 2>&1 || true
}

# OpenSCAD's cache and mesh statistics: ~10 lines per render that no check reads, but an
# agent reading this log pays for every one. SCAD_VERBOSE=1 keeps the full log.
render_log() {
    if [ "${SCAD_VERBOSE:-0}" = 1 ]; then cat; return; fi
    grep -vE '^(Geometries in cache|Geometry cache size|CGAL Polyhedrons in cache|CGAL cache size|Total rendering time|Rendering Polygon Mesh|Compiling design|Parsing design|Done\.$|[[:space:]]+(Top level object is a|Status:|Genus:|Vertices:|Facets:))' || true
}

check_openscad() {
    # Fatal, unlike everything below: no check in this script can produce a
    # meaningful result without OpenSCAD, so there is nothing to gain by
    # continuing past this one.
    if ! command -v "$OPENSCAD" >/dev/null 2>&1; then
        echo "ERROR: OpenSCAD not found ($OPENSCAD). Install it first." >&2
        exit 1
    fi
    "$OPENSCAD" --version
}

# validate_file: renders one .scad file and runs its per-part checks.
# Returns 0/1 (does NOT exit) so the caller can continue to the next part
# even if this one fails -- sets PART_CONNECTIVITY_FAIL=1 on a connectivity
# failure specifically (read by the caller to build the aggregate
# CHECK_RESULT connectivity= line).
PART_CONNECTIVITY_FAIL=0

# Per-check coverage counters (added 2026-09-12, INCIDENTS.md). 4 checkers were
# never invoked by this script and 3 more ran silently, so "All validations
# passed." could be printed while most of the check surface had not executed --
# a project with exit 0 was not an auditable statement. Every check below now
# emits a CHECK_RESULT line even when it did not run, so the caller can count
# what actually happened instead of assuming it.
DIM_DECLARED=0
DIM_FAIL=0
FEAT_DECLARED=0
FEAT_FAIL=0
TOPO_DECLARED=0
TOPO_FAIL=0
SENS_DECLARED=0   # P13: // SENSITIVE_TO: param
SENS_FAIL=0
PROP_DECLARED=0  # P6: // PROPORTION: / // SILHOUETTE: (openscad-organic)
PROP_FAIL=0
SIL_DECLARED=0
SIL_FAIL=0
PREVIEW_COUNT=0
DECL_MISSING=""   # P15: parts with no size / through-hole declaration
RENDER_FAIL=0
RENDER_FAILED_FILES=""
LIB_COUNT=0
CONN_RAN=0
LIB_SKIPPED=""

validate_file() {
    local scad="$1"
    local stl="$2"
    local this_failed=0
    echo "--- Validating $scad -> $stl ---"

    # A preview file renders several variants side by side so a human can
    # compare them; it is NOT one printable part. Its bbox is the bounding box
    # of the whole arrangement and its "bodies" are the loose variants -- so
    # connectivity, EXPECTED_BBOX and EXPECTED_HOLE are all meaningless on it,
    # and running them anyway produced a standing false FAIL on every run
    # (INCIDENTS.md, 2026-09-12: post.scad renders a 2U and a 1U post 12mm
    # apart, 47.979 x 17.979 x 96.389 against a declared 18 x 18 x 88.9, and
    # reported "2 disconnected bodies"). A check that cries wolf every run is
    # how a FAIL gets trained into background noise, so declare the file and
    # the geometry checks below step aside -- but the render above still runs,
    # and a preview that stops compiling is still an error.
    #
    # Same opt-in shape as the three markers already in use (EXPECTED_BBOX,
    # EXPECTED_HOLE, EXPECTED_BODIES): an explicit written statement in the
    # part file, never a silent guess.
    local is_preview=0
    if grep -q '^[[:space:]]*//[[:space:]]*PREVIEW_FILE' "$scad"; then
        is_preview=1
        PREVIEW_COUNT=$((PREVIEW_COUNT + 1))
        echo "SKIP: $scad declares PREVIEW_FILE -- geometry checks (connectivity/bbox/features) do not apply to a multi-variant preview."
    fi

    mkdir -p "$(dirname "$stl")"
    # A part that does not render was never checked. That used to leave NO
    # trace beyond an ERROR line and the generic summary, which meant
    # connectivity could still print PASS while a part had never been built
    # (INCIDENTS.md, 2026-09-12: front_swerve_module/parts/a_arm.scad renders
    # an empty top level -- "Current top level object is empty." -- and openscad
    # still exits 0, so only the missing STL reveals it). A false PASS is worse
    # than a false FAIL: it is a check that claims to have looked and did not.
    # openscad's own words for "the file defines things but instantiates
    # nothing". Captured rather than streamed so the two very different causes
    # below can be told apart; still echoed in full either way.
    render_out="$(mktemp)"
    "$OPENSCAD" --backend="$BACKEND" \
        --hardwarnings \
        --check-parameters=true \
        --check-parameter-ranges=true \
        -o "$stl" "$scad" >"$render_out" 2>&1
    render_rc=$?
    render_log < "$render_out"

    # A shared module library renders nothing by construction -- see the long
    # note on the empty-STL branch below. openscad reports it as "Current top
    # level object is empty." AND exits non-zero, so this has to be tested
    # before the generic render failure, not after it.
    # P26 / AC-5 (Fable audit e10): "defines a module" was taken as "is a library", so a part that lost its
    # top-level call passed --all with render/connectivity/declarations=PASS. A library now says so in writing.
    if grep -qi "top level object is empty" "$render_out" \
        && grep -qE '^[[:space:]]*//[[:space:]]*LIBRARY_FILE[[:space:]]*:[[:space:]]*[^[:space:]]' "$scad"; then
        rm -f "$render_out"
        LIB_COUNT=$((LIB_COUNT + 1))
        echo "SKIP: $scad declares LIBRARY_FILE and renders no geometry -- a shared module library, not a printable part."
        return 0
    fi
    if grep -qi "top level object is empty" "$render_out"; then
        rm -f "$render_out"
        echo "ERROR: $scad renders nothing (no top-level call, or a boolean that removes everything). A shared module library declares // LIBRARY_FILE: <reason>." >&2
        RENDER_FAIL=1
        RENDER_FAILED_FILES="$RENDER_FAILED_FILES $scad"
        return 1
    fi
    rm -f "$render_out"

    if [ "$render_rc" -ne 0 ]; then
        echo "ERROR: render failed: $scad" >&2
        RENDER_FAIL=1
        RENDER_FAILED_FILES="$RENDER_FAILED_FILES $scad"
        return 1
    fi
    if [ ! -s "$stl" ]; then
        # No STL means the geometry checks below cannot run. Two very different
        # reasons produce that, and only one of them is a defect:
        #
        #   shared module library -- defines module(s), calls none, so it
        #     renders nothing by construction. 8 files across 5 projects are
        #     this: rack_v4/parts/{peg_joint,plate}.scad, v4/v8's
        #     plate_common.scad, front_swerve_module/parts/a_arm.scad -- each
        #     with 2-5 modules and 0 top-level calls. Reporting these as a
        #     failure would put a standing FAIL on 5 of 11 projects, and a FAIL
        #     that fires on a file that is CORRECT is how FAILs stop being read.
        #
        #   a part whose top-level call is missing or whose boolean cancels
        #     everything -- a real defect, and the reason this branch exists.
        #
        # Library files are SKIPPED with the reason spelled out rather than
        # silently passing: they are still named in the run, so a file that was
        # MEANT to be printable and lost its top-level call shows up as SKIP
        # instead of vanishing (INCIDENTS.md, 2026-09-12).
        echo "ERROR: STL is empty: $stl (the file rendered no geometry -- check for a missing top-level module call)" >&2
        RENDER_FAIL=1
        RENDER_FAILED_FILES="$RENDER_FAILED_FILES $scad"
        return 1
    fi
    echo "OK: $(du -h "$stl" | cut -f1)"

    # Connectivity check: MANDATORY by default for parts/*.scad (not
    # assembly.scad, which is legitimately many disconnected printed parts
    # in one coordinate space). Unlike EXPECTED_BBOX/EXPECTED_HOLE this is
    # not opt-in -- a single printed part silently rendering as two
    # unconnected islands is a real, previously-uncaught failure mode
    # (INCIDENTS.md, 2026-08-19: a leg-radius fix for one collision broke
    # the legs' contact with the disc they were supposed to hold up, and
    # nothing checked for it because no check looked for it). Declare
    # `// EXPECTED_BODIES: N` in the part file for the rare intentional case.
    # P26 / AC-6 (Fable audit e7): a lone file (the openscad-cad path) printed connectivity=PASS without the check
    if [ "$is_preview" -eq 0 ] && { [[ "$scad" == parts/* ]] || { [ "$MODE" != "--all" ] && [ "$(basename "$scad")" != "assembly.scad" ]; }; }; then
        CONN_RAN=1
        if ! python3 "$SCRIPT_DIR/check_connectivity.py" --stl "$stl" --scad "$scad"; then
            PART_CONNECTIVITY_FAIL=1
            this_failed=1
        fi
    fi

    # P15: the size and hole checks below are opt-in per comment, so a part that
    # declares nothing passed them all -- a 62 % thinner gear went green (audit M4,
    # 2026-11-01). Every printable part must declare, or say in writing why not.
    if [ "$is_preview" -eq 0 ] && [ "$(basename "$scad")" != "assembly.scad" ]; then
        grep -Eq '^[[:space:]]*//[[:space:]]*(EXPECTED_BBOX[[:space:]]*:|NO_BBOX[[:space:]]*:[[:space:]]*[^[:space:]])' "$scad" \
            || DECL_MISSING="$DECL_MISSING  $scad: no // EXPECTED_BBOX: [x, y, z] (or // NO_BBOX: <reason>)\n"
        grep -Eq '^[[:space:]]*//[[:space:]]*(EXPECTED_THROUGH_HOLES[[:space:]]*:|NO_THROUGH_HOLES_CHECK[[:space:]]*:[[:space:]]*[^[:space:]])' "$scad" \
            || DECL_MISSING="$DECL_MISSING  $scad: no // EXPECTED_THROUGH_HOLES: N (or // NO_THROUGH_HOLES_CHECK: <reason>)\n"
    fi

    # Bounding-box check: only runs if the part declares an expected size via
    # `// EXPECTED_BBOX: [x, y, z]` -- catches a part that renders fine and
    # *looks* right but is subtly the wrong size (wrong -D override, a units
    # slip, a parameter that didn't thread through correctly).
    if [ "$is_preview" -eq 0 ] && grep -Eq '^[[:space:]]*//[[:space:]]*EXPECTED_(BBOX|VOLUME|MASS)[[:space:]]*:' "$scad"; then
        DIM_DECLARED=$((DIM_DECLARED + 1))
        if ! python3 "$SCRIPT_DIR/check_dimensions.py" --stl "$stl" --scad "$scad"; then
            this_failed=1
            DIM_FAIL=1
        fi
    fi

    # Feature check: a bbox is nearly blind to inscribed-polygon undersizing,
    # which is what actually makes a bore too tight. Any part declaring
    # `// EXPECTED_HOLE: [x, y, z, "Z", d]` gets its bores measured
    # flat-to-flat instead.
    if [ "$is_preview" -eq 0 ] && grep -q '^[[:space:]]*//[[:space:]]*EXPECTED_HOLE' "$scad"; then
        FEAT_DECLARED=$((FEAT_DECLARED + 1))
        if ! python3 "$SCRIPT_DIR/check_features.py" --stl "$stl" --scad "$scad"; then
            this_failed=1
            FEAT_FAIL=1
        fi
    fi

    # Through-hole count from topology (P12): a blind or skin-sealed bore passes
    # every check above. Opt-in via `// EXPECTED_THROUGH_HOLES: N`.
    if [ "$is_preview" -eq 0 ] && grep -q '^[[:space:]]*//[[:space:]]*EXPECTED_THROUGH_HOLES' "$scad"; then
        TOPO_DECLARED=$((TOPO_DECLARED + 1))
        if ! python3 "$SCRIPT_DIR/check_topology.py" --stl "$stl" --scad "$scad"; then
            this_failed=1
            TOPO_FAIL=1
        fi
    fi

    # P13: `// SENSITIVE_TO: param` -- re-render with param x1.5; unchanged geometry = the part
    # hard-codes a number where it claims to follow the parameter.
    if [ "$is_preview" -eq 0 ] && grep -q '^[[:space:]]*//[[:space:]]*SENSITIVE_TO' "$scad"; then
        SENS_DECLARED=$((SENS_DECLARED + 1))
        if ! python3 "$SCRIPT_DIR/check_sensitivity.py" --stl "$stl" --scad "$scad"; then
            this_failed=1
            SENS_FAIL=1
        fi
    fi

    # P6: proportions from the researched source, and the outline against a reference image.
    if [ "$is_preview" -eq 0 ] && grep -q '^[[:space:]]*//[[:space:]]*PROPORTION' "$scad"; then
        PROP_DECLARED=$((PROP_DECLARED + 1))
        python3 "$SCRIPT_DIR/check_proportions.py" --stl "$stl" --scad "$scad" || { this_failed=1; PROP_FAIL=1; }
    fi
    if [ "$is_preview" -eq 0 ] && grep -q '^[[:space:]]*//[[:space:]]*SILHOUETTE' "$scad"; then
        SIL_DECLARED=$((SIL_DECLARED + 1))
        python3 "$SCRIPT_DIR/check_silhouette.py" --stl "$stl" --scad "$scad" || { this_failed=1; SIL_FAIL=1; }
    fi

    return $this_failed
}

# Environment gate (P1, 2026-11-01): missing modules / OpenSCAD / an included
# library would make every CHECK_RESULT below a verdict on the tools, not the
# geometry. One env=FAIL line, the fix, exit 5 -- nothing else is reported.
python3 "$SCRIPT_DIR/env_gate.py" --project-dir . --openscad "$OPENSCAD" || exit 5
check_openscad

# Analytic pre-flight gate (added 2026-08-21, see INCIDENTS.md): runs FIRST,
# before any part is rendered. Evaluates every assert() in params.scad --
# where declared clearances/interferences should be checked algebraically
# against confirmed parameters (e.g. r1+r2+clearance <= center_distance) --
# at near-zero cost, since no real geometry is rendered. This exists because
# the single most expensive class of defect found this project (a 12-round
# investigation into a hidden collision) was PURELY algebraic: two circular
# features' outer radii summed to more than their actual center distance, a
# one-line assert() away from being caught for free instead of requiring a
# full mesh export + Python collision analysis + human interpretation.
#
# Mechanism: OpenSCAD's assert() failure does NOT change the process exit
# code on its own (confirmed directly) -- only combined with --hardwarnings
# turning the resulting "Current top level object is empty" into a hard
# failure does it become detectable via exit code. But a bare params.scad
# with no geometry ALSO trips that same "empty object" warning even when
# every assert() passes, which would make this gate always fail regardless
# of correctness. Fixed by wrapping params.scad with a trivial placeholder
# solid (cube(1)) that only renders if every assert() above it passed --
# confirmed directly: a passing wrapper renders the cube (exit 0), a failing
# assert halts evaluation before the cube statement is ever reached (exit 1,
# no output file), both verified against real assert-pass/assert-fail cases.
if [ -f params.scad ]; then
    mkdir -p "$BUILD_DIR"
    tmp_wrapper=$(mktemp -t analytic_preflight_XXXXXX.scad)
    trap 'rm -f "$tmp_wrapper"' EXIT
    printf 'include <%s/params.scad>\ncube(1);\n' "$PWD" > "$tmp_wrapper"
    preflight_log=$(mktemp -t analytic_preflight_log_XXXXXX)
    if "$OPENSCAD" --backend="$BACKEND" --hardwarnings \
        -o "$BUILD_DIR/.analytic_preflight.stl" "$tmp_wrapper" > "$preflight_log" 2>&1; then
        echo "CHECK_RESULT analytic_bounds=PASS"
        log_check "analytic_bounds" 0 "openscad --hardwarnings params.scad preflight" "PASS"
    else
        echo "CHECK_RESULT analytic_bounds=FAIL"
        if grep -q "^ERROR: Assertion" "$preflight_log"; then
            echo "FAIL: an assert() in params.scad failed -- fix the source parameters" >&2
            echo "before any part is rendered, not after:" >&2
            grep -E "^ERROR: Assertion" "$preflight_log" >&2
        else
            # P14: an unknown function (BOSL2 2.0.782 dropped worm_gear_thickness) is only a
            # WARNING; --hardwarnings stops on it, and blaming an assert() sent the reader astray.
            echo "FAIL: params.scad stopped on a warning under --hardwarnings (not an assert):" >&2
            grep -E "^(WARNING|ERROR|TRACE):" "$preflight_log" >&2 || cat "$preflight_log" >&2
        fi
        OVERALL_FAIL=1
        log_check "analytic_bounds" 1 "openscad --hardwarnings params.scad preflight" \
            "FAIL: params.scad preflight ($(grep -m1 -E "^(ERROR: Assertion|WARNING:)" "$preflight_log" || echo 'see stderr'))"
    fi
    rm -f "$tmp_wrapper" "$preflight_log" "$BUILD_DIR/.analytic_preflight.stl"
else
    echo "CHECK_RESULT analytic_bounds=SKIP"
    log_check "analytic_bounds" 0 "n/a" "SKIP: no params.scad"
fi

# Margin-provenance guard (added 2026-08-22, see INCIDENTS.md, Phase-2
# Pattern 1): catches a params.scad assert() whose "safe" verdict omits a
# clearance term the real geometry applies separately -- runs right after
# the analytic pre-flight gate, since it's the same near-zero-cost,
# no-rendering-needed class of check.
if [ -f params.scad ]; then
    if python3 "$SCRIPT_DIR/check_margin_provenance.py" --scad params.scad --parts-dir parts; then
        echo "CHECK_RESULT margin_provenance=PASS"
        log_check "margin_provenance" 0 "check_margin_provenance.py --scad params.scad" "PASS"
    else
        echo "CHECK_RESULT margin_provenance=FAIL"
        OVERALL_FAIL=1
        log_check "margin_provenance" 1 "check_margin_provenance.py --scad params.scad" "FAIL"
    fi
else
    echo "CHECK_RESULT margin_provenance=SKIP"
    log_check "margin_provenance" 0 "n/a" "SKIP: no params.scad"
fi

# Parameter-context manifest guard (added 2026-08-22, see INCIDENTS.md,
# Phase-2 Pattern 3): opt-in via use_param() declarations anywhere in the
# project; a no-op if none are present, so a project that hasn't adopted
# this convention isn't affected.
if python3 "$SCRIPT_DIR/check_param_context.py" --project-dir .; then
    echo "CHECK_RESULT param_context=PASS"
    log_check "param_context" 0 "check_param_context.py --project-dir ." "PASS"
else
    echo "CHECK_RESULT param_context=FAIL"
    OVERALL_FAIL=1
    log_check "param_context" 1 "check_param_context.py --project-dir ." "FAIL"
fi

# Static lint (P2): a numeric default that one caller computes and another
# omits (beam 211 vs 216.5), and rounded standard constants (1U 44.5 vs 44.45).
lint_extra=(); [[ "$MODE" == *.scad ]] && lint_extra=(--scad "$MODE")
if python3 "$SCRIPT_DIR/check_scad_lint.py" --project-dir . ${lint_extra[@]+"${lint_extra[@]}"}; then
    echo "CHECK_RESULT scad_lint=PASS"
    log_check "scad_lint" 0 "check_scad_lint.py --project-dir ." "PASS"
else
    echo "CHECK_RESULT scad_lint=FAIL"
    OVERALL_FAIL=1
    log_check "scad_lint" 1 "check_scad_lint.py --project-dir ." "FAIL"
fi

# Project-level checks (run once, not per part) -- both opt-in by existence,
# so a project that hasn't adopted these conventions yet isn't broken by
# them. See references/planning.md for the decisions-log Criticality
# convention and templates/service_envelope.md for the envelope fields.
# These target "wrong/unverified initial assumptions" and "service-load
# mismatch" specifically -- the two failure categories a 2026-08-19
# Perplexity failure-analysis research pass found to have the strongest
# real-world evidence as root causes, which nothing else in this chain
# checks (every other check validates geometry against the calculation
# table, not whether the calculation table's own inputs were right).
#
# These run and are reported, but -- per the failure policy above -- do NOT
# prevent the geometry checks below from running too.
if [ -f calculations.md ]; then
    if python3 "$SCRIPT_DIR/check_assumptions.py" --calc calculations.md; then
        echo "CHECK_RESULT assumptions=PASS"
        log_check "assumptions" 0 "check_assumptions.py --calc calculations.md" "PASS"
    else
        echo "CHECK_RESULT assumptions=FAIL"
        OVERALL_FAIL=1
        log_check "assumptions" 1 "check_assumptions.py --calc calculations.md" "FAIL"
    fi
else
    echo "CHECK_RESULT assumptions=SKIP"
    log_check "assumptions" 0 "n/a" "SKIP: no calculations.md"
fi

if [ ! -f service_envelope.md ]; then
    # P15: the checker returns 0 on a missing file; that is "not declared", not PASS.
    echo "CHECK_RESULT service_envelope=SKIP"
    log_check "service_envelope" 0 "n/a" "SKIP: no service_envelope.md -- see templates/service_envelope.md"
elif python3 "$SCRIPT_DIR/check_service_envelope.py" --envelope service_envelope.md; then
    echo "CHECK_RESULT service_envelope=PASS"
    log_check "service_envelope" 0 "check_service_envelope.py --envelope service_envelope.md" "PASS"
else
    echo "CHECK_RESULT service_envelope=FAIL"
    OVERALL_FAIL=1
    log_check "service_envelope" 1 "check_service_envelope.py --envelope service_envelope.md" "FAIL"
fi

# Enforces §0.5 Planning actually happened (>=2 architecture options or a
# declared exemption, a confirmed decision, every layout.scad part present
# in the plan) rather than existing only as prose a model could skip under
# pressure -- the same gap that let the rear_axle incident happen in the
# first place (INCIDENTS.md, 2026-08-18). Opt-in by plan.md's existence.
shopt -s nullglob; _plan_parts=(parts/*.scad); shopt -u nullglob
if [ ! -f plan.md ] && [ ${#_plan_parts[@]} -ge 3 ]; then
    # P15: §0.5 makes the plan mandatory for 3+ parts; check_plan.py returned 0 without one.
    echo "CHECK_RESULT plan=FAIL"
    echo "  -> ${#_plan_parts[@]} parts and no plan.md: §0.5 planning is required for 3+ parts (templates/plan.md)."
    OVERALL_FAIL=1
    log_check "plan" 1 "n/a" "FAIL: no plan.md for ${#_plan_parts[@]} parts"
elif [ ! -f plan.md ]; then
    echo "CHECK_RESULT plan=SKIP"
    log_check "plan" 0 "n/a" "SKIP: no plan.md (fewer than 3 parts, not required)"
elif python3 "$SCRIPT_DIR/check_plan.py" --plan plan.md \
    $([ -f layout.scad ] && echo --layout layout.scad); then
    echo "CHECK_RESULT plan=PASS"
    log_check "plan" 0 "check_plan.py --plan plan.md" "PASS"
else
    echo "CHECK_RESULT plan=FAIL"
    OVERALL_FAIL=1
    log_check "plan" 1 "check_plan.py --plan plan.md" "FAIL"
fi

# P5: the numbers the user approved (acceptance.json, sha256-locked) -- a part may not
# declare anything else, and the spec may not change without a new approval.
python3 "$SCRIPT_DIR/acceptance.py" check --project-dir .; _acc_rc=$?
if [ "$_acc_rc" -eq 2 ]; then
    echo "CHECK_RESULT acceptance=SKIP"
    log_check "acceptance" 0 "n/a" "SKIP: no acceptance.json -- the approved numbers live only in the part files"
elif [ "$_acc_rc" -eq 0 ]; then
    echo "CHECK_RESULT acceptance=PASS"
    log_check "acceptance" 0 "acceptance.py check" "PASS"
else
    echo "CHECK_RESULT acceptance=FAIL"
    OVERALL_FAIL=1
    log_check "acceptance" 1 "acceptance.py check" "FAIL"
fi

# P25: the limits the gates read (max_gap, max_deg, clearance, safety, BBOX_TOL, NO_* opt-outs) may be
# tightened, never loosened, without the user's words (limits.lock).
python3 "$SCRIPT_DIR/check_limits.py" check --brief --project-dir .; _lim_rc=$?
if [ "$_lim_rc" -eq 2 ]; then
    echo "CHECK_RESULT limits=SKIP"
    log_check "limits" 0 "n/a" "SKIP: no limits.lock -- run check_limits.py check, show the user, approve --quote"
elif [ "$_lim_rc" -eq 0 ]; then
    echo "CHECK_RESULT limits=PASS"
    log_check "limits" 0 "check_limits.py check" "PASS"
else
    echo "CHECK_RESULT limits=FAIL"
    OVERALL_FAIL=1
    log_check "limits" 1 "check_limits.py check" "FAIL (exit $_lim_rc)"
fi

if [[ "$MODE" == "--all" ]]; then
    shopt -s nullglob
    parts=(parts/*.scad)
    shopt -u nullglob
    if [ ${#parts[@]} -eq 0 ]; then
        # A run that rendered nothing is not a pass. Following the skill's own
        # templates used to land here: templates/README.md said to copy files to
        # scad/, the gate globs parts/ relative to the CURRENT directory, and the
        # result was 'WARNING: no files found under parts/*.scad' followed by
        # 'All validations passed.' with nothing rendered, measured or checked
        # (INCIDENTS.md 2026-09-12, found by an adversarial review). Measured on
        # that exact layout today: exit 0, 17 checks reported, 0 parts.
        echo "ERROR: no parts/*.scad found under $(pwd) -- NOTHING was rendered or checked. Either run this from the project root (the directory that contains parts/ and assembly.scad), or the project has no parts yet. Reporting this as a failure, because a green run that examined nothing is the one verdict worse than a red one." >&2
        if [ ! -d parts ] && [ -d scad/parts ]; then
            echo "  -> found scad/parts/ instead. validate_scad.sh operates on the project ROOT: cd scad && bash .../validate_scad.sh --all" >&2
        fi
        OVERALL_FAIL=1
    fi
    # ${parts[@]+"${parts[@]}"} not "${parts[@]}": bash 3.2 (macOS's default
    # /bin/bash, frozen at GPLv2, no bash 4.4+) treats a plain "${array[@]}"
    # expansion of a declared-but-empty array as an unbound variable under
    # `set -u`, even though ${#parts[@]} correctly reports 0 -- confirmed by
    # hitting this directly (INCIDENTS.md, 2026-08-19). This idiom is the
    # standard cross-version-safe empty-array guard.
    for scad in ${parts[@]+"${parts[@]}"}; do
        base="$(basename "$scad" .scad)"
        validate_file "$scad" "$BUILD_DIR/$base.stl" || OVERALL_FAIL=1
    done
    if [ -f assembly.scad ]; then
        validate_file "assembly.scad" "$BUILD_DIR/assembly.stl" || OVERALL_FAIL=1
    fi

    # Render is the precondition of every geometry check below: a part that
    # produced no STL was never examined by any of them, so it gets its own
    # check and it vetoes connectivity=PASS below (INCIDENTS.md, 2026-09-12).
    if [ "$RENDER_FAIL" -eq 0 ]; then
        echo "CHECK_RESULT render=PASS"
        if [ "$LIB_COUNT" -gt 0 ]; then
            echo "INFO: $LIB_COUNT file(s) are shared module libraries (define modules, instantiate none) -- skipped, not printable parts."
            log_check "render" 0 "validate_scad.sh --all" "PASS: every printable parts/*.scad produced a non-empty STL; $LIB_COUNT library file(s) skipped"
        else
            log_check "render" 0 "validate_scad.sh --all" "PASS: every parts/*.scad produced a non-empty STL"
        fi
    else
        echo "CHECK_RESULT render=FAIL"
        OVERALL_FAIL=1
        echo "  - no STL produced for:" >&2
        for f in $RENDER_FAILED_FILES; do echo "      $f" >&2; done
        log_check "render" 1 "validate_scad.sh --all" "FAIL: no STL for$RENDER_FAILED_FILES"
    fi

    if [ ${#parts[@]} -eq 0 ]; then
        echo "CHECK_RESULT connectivity=SKIP"
        log_check "connectivity" 0 "validate_scad.sh --all" "SKIP: no parts/*.scad"
    elif [ "$RENDER_FAIL" -ne 0 ]; then
        echo "CHECK_RESULT connectivity=FAIL"
        log_check "connectivity" 1 "validate_scad.sh --all" "FAIL:$RENDER_FAILED_FILES never rendered, so connectivity was never measured"
    elif [ "$PART_CONNECTIVITY_FAIL" -eq 0 ]; then
        echo "CHECK_RESULT connectivity=PASS"
        log_check "connectivity" 0 "validate_scad.sh --all" "PASS (${#parts[@]} part(s), $PREVIEW_COUNT preview file(s) excluded)"
    else
        echo "CHECK_RESULT connectivity=FAIL"
        log_check "connectivity" 1 "validate_scad.sh --all" "FAIL: see part-level check_connectivity.py output above"
    fi

    # P4: every printable part is joined to something (joints.json contact, attachments.json
    # part/"to", or // NO_JOINT: <reason>). Runs after the parts loop so build/ knows which
    # files rendered (a shared module library renders nothing and is not a part).
    _jg_out=$(python3 "$SCRIPT_DIR/check_joint_graph.py" --project-dir . 2>&1); _jg_rc=$?
    [ -n "$_jg_out" ] && echo "$_jg_out"
    if [ "$_jg_rc" -eq 0 ] && echo "$_jg_out" | grep -q '^SKIP'; then
        echo "CHECK_RESULT joints=SKIP"
        log_check "joints" 0 "n/a" "SKIP: fewer than 2 printable parts"
    elif [ "$_jg_rc" -eq 0 ]; then
        echo "CHECK_RESULT joints=PASS"
        log_check "joints" 0 "check_joint_graph.py --project-dir ." "PASS"
    else
        echo "CHECK_RESULT joints=FAIL"
        OVERALL_FAIL=1
        log_check "joints" 1 "check_joint_graph.py --project-dir ." "FAIL"
    fi

    # P23 (INC-2026-11-18-01): joints declared above are only words. behavior.json makes the
    # geometry prove them: every body (parts AND vitamins) touches what holds it, at every pose
    # of the declared motion, nothing interpenetrates, and the assembly stands on the ground.
    if [ -f behavior.json ]; then
        _bh_out=$(python3 "$SCRIPT_DIR/check_behavior.py" --project-dir . 2>&1); _bh_rc=$?
        echo "$_bh_out"
        if [ "$_bh_rc" -eq 0 ]; then
            echo "CHECK_RESULT behavior=PASS"
            log_check "behavior" 0 "check_behavior.py --project-dir ." "PASS"
        else
            echo "CHECK_RESULT behavior=FAIL"
            OVERALL_FAIL=1
            log_check "behavior" 1 "check_behavior.py --project-dir ." "FAIL (exit $_bh_rc)"
        fi
    elif [ -f assembly.scad ] && [ "$(grep -L -E '^[[:space:]]*//[[:space:]]*(PREVIEW_FILE|LIBRARY_FILE)' ${parts[@]+"${parts[@]}"} </dev/null 2>/dev/null | wc -l)" -ge 2 ]; then
        # P26 / AC-2 (Fable audit 2026-11-19): without behavior.json an assembly with a floating part passed rc=0
        echo "CHECK_RESULT behavior=FAIL"
        echo "  -> assembly with 2+ printable parts and no behavior.json: nothing proves the parts touch, move without collision and stand. Copy templates/behavior.json to the project root and list every part as a body."
        OVERALL_FAIL=1
        log_check "behavior" 1 "validate_scad.sh --all" "FAIL: 2+ part assembly without behavior.json"
    else
        echo "CHECK_RESULT behavior=SKIP"
        echo "  -> no behavior.json: nothing checks that the assembled parts and purchased parts really touch, move without collision and stand. Copy templates/behavior.json to the project root."
        log_check "behavior" 0 "n/a" "SKIP: no behavior.json -- see templates/behavior.json"
    fi

    # Bore-reachability check: opt-in via a project-root bores.json declaring
    # each bearing/shaft/fastener bore's axis segment (see §0.6 in SKILL.md
    # for why -- a sealed bore passes every other check here, since a fully
    # enclosed cavity is still one connected watertight shell). Runs once
    # against every rendered part STL, after the parts loop above so the
    # STLs it needs already exist.
    if [ -f bores.json ]; then
        shopt -s nullglob
        built_stls=("$BUILD_DIR"/*.stl)
        shopt -u nullglob
        if [ ${#built_stls[@]} -gt 0 ]; then
            if python3 "$SCRIPT_DIR/check_bore_reachability.py" --bores bores.json ${built_stls[@]+"${built_stls[@]}"}; then
                echo "CHECK_RESULT bore_reachability=PASS"
                log_check "bore_reachability" 0 "check_bore_reachability.py --bores bores.json (via validate_scad.sh)" "PASS"
            else
                echo "CHECK_RESULT bore_reachability=FAIL"
                OVERALL_FAIL=1
                log_check "bore_reachability" 1 "check_bore_reachability.py --bores bores.json (via validate_scad.sh)" "FAIL"
            fi
        else
            echo "CHECK_RESULT bore_reachability=SKIP"
            log_check "bore_reachability" 0 "n/a" "SKIP: bores.json present but no built STLs"
        fi
    else
        # Absent declaration used to mean NO line at all -- indistinguishable
        # from "this check does not exist" (INCIDENTS.md, 2026-09-12).
        echo "CHECK_RESULT bore_reachability=SKIP"
        log_check "bore_reachability" 0 "n/a" "SKIP: no bores.json -- generate candidates from the CSG tree: python3 $SCRIPT_DIR/bore_candidates.py --scad parts/<part>.scad > bores.json, keep the real bores; until then no bore is checked for reachability"
    fi

    # Attachment-point check: opt-in via a project-root attachments.json
    # declaring where each part is fastened to another part. Every other
    # check here asks whether a part is correct; none asks whether it has
    # anything on it to attach WITH. A bare platform with no bosses, flanges
    # or holes passes connectivity (one solid) and dimensions (right size)
    # while being impossible to fasten to anything -- confirmed live
    # (INCIDENTS.md 2026-09-11, side panels). Runs against the rendered part
    # STLs, after the parts loop above so they already exist.
    if [ -f attachments.json ]; then
        shopt -s nullglob
        attach_stls=("$BUILD_DIR"/*.stl)
        shopt -u nullglob
        if [ ${#attach_stls[@]} -gt 0 ]; then
            if python3 "$SCRIPT_DIR/check_attachment.py" --attachments attachments.json ${attach_stls[@]+"${attach_stls[@]}"}; then
                echo "CHECK_RESULT attachment=PASS"
                log_check "attachment" 0 "check_attachment.py --attachments attachments.json (via validate_scad.sh)" "PASS"
            else
                echo "CHECK_RESULT attachment=FAIL"
                OVERALL_FAIL=1
                log_check "attachment" 1 "check_attachment.py --attachments attachments.json (via validate_scad.sh)" "FAIL"
            fi
        else
            # INCONCLUSIVE, not SKIP. The declaration EXISTS and names real
            # fastening points, so the check applies -- it simply could not run
            # because nothing was rendered. Calling this "not applicable" let
            # R-18 report PASS for a project whose attachments were never
            # examined: the same vacuous pass already fixed for R-04 and R-09
            # (found 2026-09-12 by simulating every check value against every
            # success_pattern, after three rules kept accepting SKIP).
            echo "CHECK_RESULT attachment=INCONCLUSIVE"
            log_check "attachment" 0 "INCONCLUSIVE" "INCONCLUSIVE: attachments.json present but no built STLs -- the declared points were never examined"
        fi
    else
        echo "CHECK_RESULT attachment=SKIP"
        log_check "attachment" 0 "n/a" "SKIP: no attachments.json -- copy templates/attachments.json to the project root and fill it in; until then no part is checked for having anything to fasten WITH"
    fi

    # Sub-feature overlap: opt-in via a `// SUBFEATURES: a, b, c` line in a part
    # file (2+ names). Each named sub-feature is rendered SOLO through the part
    # file's own guarded SUBFEATURE switch (see templates/part_template.scad)
    # and compared before union(). Once union()ed the overlap is invisible:
    # union() of two overlapping solids is still one valid watertight single-
    # body shell, so connectivity and dimensions both stay clean -- real
    # incident, a bearing tower overlapped a motor cradle by 419mm3 inside one
    # part (INCIDENTS.md, 2026-08-19).
    #
    # Run PER PART, never across parts: each part's sub-features live in that
    # part's LOCAL coordinates, so comparing sub-features of two different
    # parts would compare two unrelated origins and report meaningless overlap
    # (measured: 196779 mm3 between base.stl and frame_module.stl that way).
    SUBFEAT_PARTS=0
    SUBFEAT_STLS=0
    SUBFEAT_FAIL=0
    for scad in ${parts[@]+"${parts[@]}"}; do
        sf_line=$(grep -m1 '^[[:space:]]*//[[:space:]]*SUBFEATURES:' "$scad" || true)
        [ -n "$sf_line" ] || continue
        sf_names=$(printf '%s' "$sf_line" | sed 's/^[^:]*://' | tr ',' ' ')
        sf_n=0
        for x in $sf_names; do sf_n=$((sf_n + 1)); done
        [ "$sf_n" -ge 2 ] || continue
        SUBFEAT_PARTS=$((SUBFEAT_PARTS + 1))
        sf_base=$(basename "$scad" .scad)
        mkdir -p "$BUILD_DIR/subfeatures"
        sf_stls=()
        for x in $sf_names; do
            sf_out="$BUILD_DIR/subfeatures/${sf_base}__${x}.stl"
            if $OPENSCAD --backend="$BACKEND" --hardwarnings \
                -D "SUBFEATURE=\"$x\"" -o "$sf_out" "$scad" >/dev/null 2>&1 \
                && [ -s "$sf_out" ]; then
                sf_stls+=("$sf_out")
            else
                # d9 audit A10: every declared sub-feature must participate in the overlap check.
                echo "FAIL: $sf_base declares // SUBFEATURES but sub-feature '$x' rendered nothing solo -- it was never compared. Hint: fix the SUBFEATURE dispatch (name spelled the same as in the // SUBFEATURES line)."
                SUBFEAT_FAIL=1
            fi
        done
        if [ ${#sf_stls[@]} -ge 2 ]; then
            SUBFEAT_STLS=$((SUBFEAT_STLS + ${#sf_stls[@]}))
            # fusions.json declares sub-features that are MEANT to overlap (a
            # boss blending into its tower). The checker takes --exempt for
            # exactly that, but validate_scad.sh never passed it, so a project
            # that declared an intentional fusion still got a hard FAIL -- the
            # declaration was a no-op in the only automated path (found by an
            # adversarial review, INCIDENTS.md 2026-09-12).
            sf_exempt=""
            [ -f fusions.json ] && sf_exempt="--exempt fusions.json"
            if ! python3 "$SCRIPT_DIR/check_subfeature_overlap.py" $sf_exempt ${sf_stls[@]+"${sf_stls[@]}"}; then
                SUBFEAT_FAIL=1
            fi
        fi
    done
    # The reason goes on STDOUT as well as to the log: a bare SKIP line tells a
    # reader that something did not run but not how to make it run, which is
    # how this check sat unused across every project (INCIDENTS.md,
    # 2026-09-12).
    if [ "$SUBFEAT_PARTS" -eq 0 ]; then
        echo "CHECK_RESULT subfeature_overlap=SKIP"
        echo "  -> no part declares '// SUBFEATURES: a, b, c' (2+ names), so no sub-feature was compared. Add the line and give each name its own module; see templates/part_template.scad. Until then an overlap inside one part's own union() is invisible to every other check."
        log_check "subfeature_overlap" 0 "n/a" "SKIP: no part declares // SUBFEATURES with 2+ names -- see templates/part_template.scad"
    elif [ "$SUBFEAT_STLS" -lt 2 ] && [ "$SUBFEAT_FAIL" -eq 0 ]; then
        echo "CHECK_RESULT subfeature_overlap=SKIP"
        echo "  -> SUBFEATURES declared but fewer than 2 sub-features rendered solo -- check the guarded SUBFEATURE dispatch in the part file (templates/part_template.scad)."
        log_check "subfeature_overlap" 0 "n/a" "SKIP: SUBFEATURES declared but fewer than 2 sub-features rendered solo"
    elif [ "$SUBFEAT_FAIL" -eq 0 ]; then
        echo "CHECK_RESULT subfeature_overlap=PASS"
        log_check "subfeature_overlap" 0 "check_subfeature_overlap.py (via validate_scad.sh)" "PASS ($SUBFEAT_PARTS part(s), $SUBFEAT_STLS sub-feature STL(s))"
    else
        echo "CHECK_RESULT subfeature_overlap=FAIL"
        OVERALL_FAIL=1
        log_check "subfeature_overlap" 1 "check_subfeature_overlap.py (via validate_scad.sh)" "FAIL"
    fi

    # Mechanics auto-trigger: opt-in via joints.json declaring a non-empty
    # "motion" array (motion_sweep.py's own documented convention -- see its
    # docstring, NOT design_manifest.json.motion, which two of this skill's
    # own reference docs proposed independently and inconsistently with each
    # other and with this already-tested script; joints.json is the one
    # that's real). When present: static collision detection is ALWAYS the
    # precondition of the dynamic sweep (a sweep over geometry that already
    # collides at rest is meaningless -- references/validation_decision_tree.md),
    # so both run here, in that order, automatically -- closing the gap where
    # a moving assembly could pass validate_scad.sh --all without either ever
    # having been run by anyone remembering to.
    #
    # Both checks need each part positioned in the shared assembly coordinate
    # system, not the per-part local-origin STLs the loop above produces
    # (SKILL.md §4) -- so this renders one positioned STL per part via
    # assembly.scad's MODE="part"/PART="<name>" switch (SKILL.md §6) before
    # calling either check.
    mechanics_ran=0
    mechanics_reported=0
    # The positioned render is gated on assembly.scad, NOT on joints.json.
    # Joints.json is a declaration of what is MEANT to touch; collisions do not
    # need it to FIND an overlap -- check_collisions.py takes --expected-contacts
    # as optional and, without it, reports unintended interference plus a
    # paste-ready stub. Gating the whole block on joints.json was a
    # chicken-and-egg: the check that would have produced the first declaration
    # never ran because the declaration did not exist (INCIDENTS.md, 2026-09-12).
    if [ -f assembly.scad ]; then
        has_motion=$(python3 -c "
import json, sys
import os
if not os.path.isfile('joints.json'):
    sys.exit(1)
try:
    d = json.load(open('joints.json'))
except Exception:
    sys.exit(1)
motion = d.get('motion') if isinstance(d, dict) else None
sys.exit(0 if motion else 1)
" && echo yes || echo no)
        if [ "$has_motion" = "yes" ]; then
            mechanics_ran=1
        fi
        {
            echo "--- Rendering positioned parts (assembly coordinates) for the collisions check ---"
            mkdir -p "$BUILD_DIR/positioned"
            rm -f "$BUILD_DIR/positioned/"*.stl  # P26 / AC-17: a part that no longer renders must not leave a stale mesh
            shopt -s nullglob
            positioned_stls=()
            for scad in ${parts[@]+"${parts[@]}"}; do
                base="$(basename "$scad" .scad)"
                pstl="$BUILD_DIR/positioned/$base.stl"
                "$OPENSCAD" --backend="$BACKEND" --hardwarnings \
                    -D 'MODE="part"' -D "PART=\"$base\"" \
                    -o "$pstl" assembly.scad 2>&1 | render_log
                if [ "${PIPESTATUS[0]}" -eq 0 ] && [ -s "$pstl" ]; then
                    positioned_stls+=("$pstl")
                fi
            done
            # P26 / AC-21: LAYOUT instances that reuse a part file (mirror copies like upper_arm_l)
            # are parts too; without their own STL the left side of an axle was never checked.
            if [ -f layout.scad ]; then
                for inst in $(python3 -c 'import re,sys
print(" ".join(dict.fromkeys(re.findall(r"^\s*\[\s*\"([A-Za-z0-9_]+)\"", open("layout.scad").read(), re.M))))'); do
                    [ -e "$BUILD_DIR/positioned/$inst.stl" ] && continue
                    pstl="$BUILD_DIR/positioned/$inst.stl"
                    "$OPENSCAD" --backend="$BACKEND" --hardwarnings \
                        -D 'MODE="part"' -D "PART=\"$inst\"" \
                        -o "$pstl" assembly.scad 2>&1 | render_log
                    if [ "${PIPESTATUS[0]}" -eq 0 ] && [ -s "$pstl" ]; then
                        positioned_stls+=("$pstl")
                    else
                        rm -f "$pstl"
                    fi
                done
            fi
            shopt -u nullglob

            # A positioned part is supposed to be ONE part sitting in assembly
            # coordinates (SKILL.md 6: -D 'MODE="part"' -D 'PART="name"').
            # That only works if assembly.scad guards its own default, with
            #   MODE = is_undef(MODE) ? "assembly" : MODE;
            # A plain `MODE = 1;` REASSIGNS the variable and defeats -D
            # entirely, so every "part" render silently produces the WHOLE
            # ASSEMBLY. Measured on server_rack_modular_v4 (2026-09-12): 17
            # positioned STLs of ~12.5MB each, every pair then reporting
            # "penetration depth 170.000 mm" -- 136 meaningless collisions out
            # of 17 identical copies. Collisions on garbage are worse than no
            # collisions, because they look like a result.
            #
            # Tripwire: an STL's byte size is 84 + 50*triangles, so a positioned
            # part at >= 80% of the full assembly's size is not a part. This has
            # to run BEFORE any checker consumes them.
            # Compare BOUNDING BOXES, not file sizes. Size was the first
            # attempt and it produced a false positive on the very first
            # complete test project (2026-09-12): a base plate with four screw
            # holes plus a centre bore carries more triangles than the small
            # assembly it belongs to, so an 80%-of-assembly-size rule called
            # it "the whole assembly". A part equals the assembly's bbox only
            # if it IS the assembly.
            # Delegated to stl_extent.py, which reads BOTH STL encodings.
            # The first inline version assumed a binary STL; OpenSCAD writes
            # ASCII by default, so it raised on every file -- and the call was
            # wrapped in "|| echo 0", turning that failure into a silent
            # "nothing is suspicious". The tripwire then detected nothing at
            # all and nothing said so, which is the same silent-fallback
            # mistake this file exists to prevent elsewhere. Caught by
            # re-measuring the case it was built for: v4 again reported 136
            # collision pairs at an identical 170.000mm (INCIDENTS.md,
            # 2026-09-12).
            positioned_bogus=0
            # 2+ parts only: a one-part assembly IS its part's bbox (P8 agent eval, 2026-11-01)
            if [ -s "$BUILD_DIR/assembly.stl" ] && [ ${#positioned_stls[@]} -gt 1 ]; then
                if ! extents=$(python3 "$SCRIPT_DIR/stl_extent.py" "$BUILD_DIR/assembly.stl" ${positioned_stls[@]+"${positioned_stls[@]}"}); then
                    echo "ERROR: could not measure bounding boxes for the positioned parts (stl_extent.py failed). Refusing to guess whether they are real parts: the collision checks are skipped rather than run on geometry of unknown provenance." >&2
                    echo "CHECK_RESULT collisions=INCONCLUSIVE"
                    log_check "collisions" 0 "INCONCLUSIVE" "INCONCLUSIVE: stl_extent.py could not read the rendered STLs"
                    positioned_bogus=-1
                else
                    positioned_bogus=$(printf '%s\n' "$extents" | python3 -c '
import sys
rows = [l.split() for l in sys.stdin.read().strip().split(chr(10)) if l.strip()]
asm = [float(x) for x in rows[0]]
n = sum(1 for r in rows[1:] if all(abs(float(r[a]) - asm[a]) < 0.01 for a in range(3)))
print(n if n >= 2 else 0)  # P26 / AC-4: one enclosure may span the assembly; copies of it are 2+
')
                fi
            fi
            if [ "$positioned_bogus" -gt 0 ]; then
                echo "ERROR: $positioned_bogus of ${#positioned_stls[@]} positioned part(s) have exactly the assembly's bounding box -- assembly.scad's MODE/PART switch did not take effect, so every 'part' is a copy of the full assembly. Fix assembly.scad to guard its default (SKILL.md §6): MODE = is_undef(MODE) ? \"assembly\" : MODE; -- a plain MODE = 1; reassigns the variable and defeats -D. Collision checks are skipped: running them on N copies of the assembly produces N*(N-1)/2 meaningless overlaps." >&2
                echo "CHECK_RESULT collisions=INCONCLUSIVE"
                log_check "collisions" 0 "INCONCLUSIVE" "INCONCLUSIVE: assembly.scad MODE/PART switch not working ($positioned_bogus part(s) sized as the whole assembly)"
                echo "CHECK_RESULT mechanics=FAIL"
                OVERALL_FAIL=1
                log_check "mechanics" 1 "validate_scad.sh --all" "FAIL: positioned render produced the whole assembly, not parts"
                mechanics_ran=1
            fi

            if [ ${#positioned_stls[@]} -ge 2 ] && [ "$positioned_bogus" -eq 0 ]; then
                # Static collisions ALWAYS run on positioned parts. The
                # declaration is optional: without it check_collisions.py still
                # finds unintended interference and prints a stub to paste.
                contacts_arg=""
                [ -f joints.json ] && contacts_arg="--expected-contacts joints.json"
                if python3 "$SCRIPT_DIR/check_collisions.py" $contacts_arg \
                    ${positioned_stls[@]+"${positioned_stls[@]}"} ; then
                    echo "CHECK_RESULT collisions=PASS"
                    log_check "collisions" 0 "check_collisions.py (via validate_scad.sh)" "PASS"
                else
                    echo "CHECK_RESULT collisions=FAIL"
                    OVERALL_FAIL=1
                    log_check "collisions" 1 "check_collisions.py (via validate_scad.sh)" "FAIL"
                fi
                # P26 / AC-1: every declared joint must touch on the positioned meshes
                if [ -f joints.json ] || [ -f attachments.json ]; then
                    _cg_out=$(python3 "$SCRIPT_DIR/check_joint_graph.py" --project-dir . --geometry "$BUILD_DIR/positioned" 2>&1); _cg_rc=$?
                    echo "$_cg_out"
                    if [ $_cg_rc -eq 0 ] && grep -q '^SKIP' <<< "$_cg_out"; then
                        echo "CHECK_RESULT contact_geometry=SKIP"
                    elif [ $_cg_rc -eq 0 ]; then
                        echo "CHECK_RESULT contact_geometry=PASS"
                        log_check "contact_geometry" 0 "check_joint_graph.py --geometry" "PASS"
                    else
                        echo "CHECK_RESULT contact_geometry=FAIL"
                        OVERALL_FAIL=1
                        log_check "contact_geometry" 1 "check_joint_graph.py --geometry" "FAIL (exit $_cg_rc)"
                    fi
                else
                    echo "CHECK_RESULT contact_geometry=SKIP"
                fi
                # P35: can every part be taken out along a straight line (assembly order)?
                _as_out=$(python3 "$SCRIPT_DIR/check_assembly_sequence.py" --project-dir . --positioned "$BUILD_DIR/positioned" 2>&1); _as_rc=$?
                echo "$_as_out"
                if [ $_as_rc -eq 0 ] && grep -q '^SKIP' <<< "$_as_out"; then
                    echo "CHECK_RESULT assembly_sequence=SKIP"
                    log_check "assembly_sequence" 0 "check_assembly_sequence.py" "SKIP: no positioned STLs"
                elif [ $_as_rc -eq 0 ]; then
                    echo "CHECK_RESULT assembly_sequence=PASS"
                    log_check "assembly_sequence" 0 "check_assembly_sequence.py" "PASS"
                elif [ $_as_rc -eq 2 ]; then
                    echo "CHECK_RESULT assembly_sequence=INCONCLUSIVE"
                    log_check "assembly_sequence" 0 "INCONCLUSIVE" "INCONCLUSIVE: assembly sequence not decided (exit $_as_rc)"
                else
                    echo "CHECK_RESULT assembly_sequence=FAIL"
                    OVERALL_FAIL=1
                    log_check "assembly_sequence" 1 "check_assembly_sequence.py" "FAIL (exit $_as_rc)"
                fi
                # P32 / P36: declared fits hold (hole = peg + clearance, ISO 286) and no undeclared near-contact
                _ft_out=$(python3 "$SCRIPT_DIR/check_fits.py" --project-dir . --positioned "$BUILD_DIR/positioned" 2>&1); _ft_rc=$?
                echo "$_ft_out"
                if [ $_ft_rc -eq 0 ] && grep -q '^SKIP' <<< "$_ft_out"; then
                    echo "CHECK_RESULT fits=SKIP"
                    log_check "fits" 0 "check_fits.py" "SKIP: no fit declared, no near-contact"
                elif [ $_ft_rc -eq 0 ]; then
                    echo "CHECK_RESULT fits=PASS"
                    log_check "fits" 0 "check_fits.py" "PASS"
                else
                    echo "CHECK_RESULT fits=FAIL"
                    OVERALL_FAIL=1
                    log_check "fits" 1 "check_fits.py" "FAIL (exit $_ft_rc)"
                fi
                if [ "$has_motion" = "yes" ]; then
                    if python3 "$SCRIPT_DIR/motion_sweep.py" --joints joints.json \
                        ${positioned_stls[@]+"${positioned_stls[@]}"} ; then
                        echo "CHECK_RESULT mechanics=PASS"
                        log_check "mechanics" 0 "motion_sweep.py (via validate_scad.sh)" "PASS"
                    else
                        echo "CHECK_RESULT mechanics=FAIL"
                        OVERALL_FAIL=1
                        log_check "mechanics" 1 "motion_sweep.py (via validate_scad.sh)" "FAIL"
                    fi
                fi
            elif [ "$positioned_bogus" -eq 0 ] && [ "$has_motion" != "yes" ] && \
                 [ "$(grep -L '^[[:space:]]*//[[:space:]]*PREVIEW_FILE' parts/*.scad </dev/null 2>/dev/null | wc -l)" -le 1 ]; then
                # one printable part: nothing to collide with (P8 agent eval, 2026-11-01)
                echo "CHECK_RESULT collisions=SKIP"
                log_check "collisions" 0 "n/a" "SKIP: one printable part, no pair to check"
            elif [ "$positioned_bogus" -eq 0 ]; then
                echo "WARNING: fewer than 2 parts rendered via MODE=\"part\" -- collisions cannot run. Check that assembly.scad's MODE/PART switch matches SKILL.md §6 and that parts/*.scad basenames match layout.scad's part names." >&2
                echo "CHECK_RESULT collisions=INCONCLUSIVE"
                log_check "collisions" 0 "INCONCLUSIVE" "INCONCLUSIVE: fewer than 2 positioned parts rendered"
                if [ "$has_motion" = "yes" ]; then
                    echo "CHECK_RESULT mechanics=FAIL"
                    OVERALL_FAIL=1
                    log_check "mechanics" 1 "validate_scad.sh --all" "FAIL: fewer than 2 positioned parts rendered"
                fi
            fi
        }
    fi
    if [ "$mechanics_ran" -eq 0 ] && [ "${mechanics_reported:-0}" -eq 0 ]; then
        # collisions is NOT skipped here any more: it runs on positioned parts
        # whenever assembly.scad exists, declaration or not. Only the dynamic
        # sweep needs a motion block.
        # The INCONCLUSIVE case needs BOTH: motion actually declared AND nowhere
        # to render it. Merely HAVING a joints.json is not enough -- a project can
        # ship one with an EMPTY motion array (that is how it documents "there is
        # no motion"), and then the check does not apply at all. The first version
        # tested only the file's existence, so every such project got INCONCLUSIVE:
        # a false positive introduced 2026-09-12 and reported the same day by an
        # agent whose own project hit it.
        motion_declared=$(python3 -c "
import json, os, sys
if not os.path.isfile('joints.json'):
    sys.exit(1)
try:
    d = json.load(open('joints.json'))
except Exception:
    sys.exit(1)
motion = d.get('motion') if isinstance(d, dict) else None
sys.exit(0 if motion else 1)
" 2>/dev/null && echo yes || echo no)
        if [ "$motion_declared" = "yes" ] && [ ! -f assembly.scad ]; then
            # The check APPLIES (motion is declared) but cannot be carried out.
            # That is INCONCLUSIVE, not "not applicable": the next action is to
            # add assembly.scad, not to conclude the sweep was unnecessary.
            echo "CHECK_RESULT mechanics=INCONCLUSIVE"
            echo "  -> joints.json declares motion but there is no assembly.scad, so positioned parts cannot be rendered and the sweep was NOT run."
            log_check "mechanics" 0 "INCONCLUSIVE" "INCONCLUSIVE: joints.json declares motion but assembly.scad is missing -- positioned parts cannot be rendered"
            mechanics_reported=1
        else
            echo "CHECK_RESULT mechanics=SKIP"
            log_check "mechanics" 0 "n/a" "SKIP: no joints.json motion declared"
        fi
    fi

    # Fastener paths (INC-2026-11-08-01): every screw in fasteners.json as a line through the
    # POSITIONED parts -- head room under later panels, free shank, pilot, thread bite, no two
    # screws crossing. attachments.json only probes one point per part and missed all of these.
    if [ -f fasteners.json ]; then
        # P20: positioned STLs written by a Python/trimesh script count too -- no assembly.scad needed
        if compgen -G "$BUILD_DIR/positioned/*.stl" >/dev/null; then
            if python3 "$SCRIPT_DIR/check_fasteners.py" --fasteners fasteners.json; then
                echo "CHECK_RESULT fasteners=PASS"
                log_check "fasteners" 0 "check_fasteners.py (via validate_scad.sh)" "PASS"
            else
                echo "CHECK_RESULT fasteners=FAIL"
                log_check "fasteners" 1 "check_fasteners.py (via validate_scad.sh)" "FAIL"
            fi
        else
            echo "CHECK_RESULT fasteners=INCONCLUSIVE"
            log_check "fasteners" 0 "INCONCLUSIVE" "INCONCLUSIVE: fasteners.json present but no positioned STLs in build/positioned -- no screw path was examined"
        fi
    else
        echo "CHECK_RESULT fasteners=SKIP"
        log_check "fasteners" 0 "n/a" "SKIP: no fasteners.json -- copy templates/fasteners.json; until then no screw is checked for head room, crossings or thread bite"
    fi

    # P24 strength (INC-2026-11-18-07): insert holes cut at the knurl OD passed every gate. Declared
    # inserts ("insert" in fasteners.json) and loads.json cases are measured on build/positioned.
    # Parts that talk about heat-set inserts without one declared fail: silence is how Ø4.6 shipped.
    python3 "$SCRIPT_DIR/check_strength.py" --project-dir . ; str_rc=$?
    ins_text=$(grep -il "heat-set\|heat set\|insert" parts/*.scad 2>/dev/null | head -3 | tr '\n' ' ')
    if [ "$str_rc" -eq 0 ]; then
        echo "CHECK_RESULT strength=PASS"
        log_check "strength" 0 "check_strength.py (via validate_scad.sh)" "PASS"
    elif [ "$str_rc" -eq 2 ] && [ -n "$ins_text" ] && [ -f fasteners.json ]; then
        echo "FAIL: strength, $ins_text mention heat-set inserts but fasteners.json declares none -- add \"insert\": \"M3\", \"insert_in\": \"<part>\" to each insert screw (references/inserts.json)"
        echo "CHECK_RESULT strength=FAIL"
        log_check "strength" 1 "check_strength.py (via validate_scad.sh)" "FAIL: inserts mentioned, none declared"
    elif [ "$str_rc" -eq 2 ]; then
        echo "CHECK_RESULT strength=SKIP"
        log_check "strength" 0 "n/a" "SKIP: no insert declared and no loads.json -- templates/loads.json for a load case; until then no part is checked for strength"
    else
        echo "CHECK_RESULT strength=FAIL"
        log_check "strength" 1 "check_strength.py (via validate_scad.sh)" "FAIL (exit $str_rc)"
    fi

    # P45: declared tolerance chains (stackup.json) must keep their worst-case or RSS gap in range.
    _su_out=$(python3 "$SCRIPT_DIR/check_stackup.py" --project-dir . 2>&1); _su_rc=$?
    echo "$_su_out"
    if [ "$_su_rc" -eq 2 ]; then
        echo "CHECK_RESULT stackup=SKIP"
        log_check "stackup" 0 "check_stackup.py" "SKIP: no stackup.json"
    elif [ "$_su_rc" -eq 0 ]; then
        echo "CHECK_RESULT stackup=PASS"
        log_check "stackup" 0 "check_stackup.py" "PASS"
    else
        echo "CHECK_RESULT stackup=FAIL"
        OVERALL_FAIL=1
        log_check "stackup" 1 "check_stackup.py" "FAIL (exit $_su_rc)"
    fi

    # P53-P55: metal fatigue, bolted joints, welds (metal_loads.json), analytic
    _mt_out=$(python3 "$SCRIPT_DIR/check_metal_strength.py" --project-dir . 2>&1); _mt_rc=$?
    echo "$_mt_out"
    if [ $_mt_rc -eq 2 ]; then
        echo "CHECK_RESULT metal=SKIP"
        log_check "metal" 0 "check_metal_strength.py" "SKIP: no metal_loads.json"
    elif [ $_mt_rc -eq 0 ]; then
        echo "CHECK_RESULT metal=PASS"
        log_check "metal" 0 "check_metal_strength.py" "PASS"
    else
        echo "CHECK_RESULT metal=FAIL"
        OVERALL_FAIL=1
        log_check "metal" 1 "check_metal_strength.py" "FAIL (exit $_mt_rc)"
    fi
    # P49b: declared geometric relations between positioned parts.
    _rl_out=$(python3 "$SCRIPT_DIR/check_relations.py" --project-dir . 2>&1); _rl_rc=$?
    echo "$_rl_out"
    if [ "$_rl_rc" -eq 2 ]; then
        echo "CHECK_RESULT relations=SKIP"
        log_check "relations" 0 "check_relations.py" "SKIP: no relations.json"
    elif [ "$_rl_rc" -eq 0 ]; then
        echo "CHECK_RESULT relations=PASS"
        log_check "relations" 0 "check_relations.py" "PASS"
    else
        echo "CHECK_RESULT relations=FAIL"
        OVERALL_FAIL=1
        log_check "relations" 1 "check_relations.py" "FAIL (exit $_rl_rc)"
    fi

    # dimensions/features are opt-in PER PART (// EXPECTED_BBOX / EXPECTED_HOLE),
    # and previously said nothing when no part declared them. Same silent-gap
    # class as above.
    if [ "$PREVIEW_COUNT" -gt 0 ]; then
        echo "INFO: $PREVIEW_COUNT file(s) declared PREVIEW_FILE -- connectivity/bbox/features skipped for those, by declaration."
    fi

    if [ "$DIM_DECLARED" -eq 0 ]; then
        echo "CHECK_RESULT dimensions=SKIP"
        log_check "dimensions" 0 "n/a" "SKIP: no part declares EXPECTED_BBOX, EXPECTED_VOLUME or EXPECTED_MASS"
    elif [ "$DIM_FAIL" -eq 0 ]; then
        echo "CHECK_RESULT dimensions=PASS"
        log_check "dimensions" 0 "validate_scad.sh --all" "PASS ($DIM_DECLARED part(s) declared)"
    else
        echo "CHECK_RESULT dimensions=FAIL"
        log_check "dimensions" 1 "validate_scad.sh --all" "FAIL: see check_dimensions.py output above"
    fi

    if [ "$FEAT_DECLARED" -eq 0 ]; then
        echo "CHECK_RESULT features=SKIP"
        log_check "features" 0 "n/a" "SKIP: no part declares // EXPECTED_HOLE"
    elif [ "$FEAT_FAIL" -eq 0 ]; then
        echo "CHECK_RESULT features=PASS"
        log_check "features" 0 "validate_scad.sh --all" "PASS ($FEAT_DECLARED part(s) declared)"
    else
        echo "CHECK_RESULT features=FAIL"
        log_check "features" 1 "validate_scad.sh --all" "FAIL: see check_features.py output above"
    fi

    if [ "$TOPO_DECLARED" -eq 0 ]; then
        echo "CHECK_RESULT topology=SKIP"
        log_check "topology" 0 "n/a" "SKIP: no part declares // EXPECTED_THROUGH_HOLES"
    elif [ "$TOPO_FAIL" -eq 0 ]; then
        echo "CHECK_RESULT topology=PASS"
        log_check "topology" 0 "validate_scad.sh --all" "PASS ($TOPO_DECLARED part(s) declared)"
    else
        echo "CHECK_RESULT topology=FAIL"
        log_check "topology" 1 "validate_scad.sh --all" "FAIL: see check_topology.py output above"
    fi
    if [ "$SENS_DECLARED" -eq 0 ]; then
        echo "CHECK_RESULT sensitivity=SKIP"
        log_check "sensitivity" 0 "n/a" "SKIP: no // SENSITIVE_TO declared"
    elif [ "$SENS_FAIL" -eq 0 ]; then
        echo "CHECK_RESULT sensitivity=PASS"
        log_check "sensitivity" 0 "validate_scad.sh --all" "PASS ($SENS_DECLARED part(s) declared)"
    else
        echo "CHECK_RESULT sensitivity=FAIL"
        log_check "sensitivity" 1 "validate_scad.sh --all" "FAIL: see check_sensitivity.py output above"
    fi
    if [ "$PROP_DECLARED" -eq 0 ]; then
        echo "CHECK_RESULT proportions=SKIP"
        log_check "proportions" 0 "n/a" "SKIP: no // PROPORTION declared"
    elif [ "$PROP_FAIL" -eq 0 ]; then
        echo "CHECK_RESULT proportions=PASS"
        log_check "proportions" 0 "validate_scad.sh --all" "PASS ($PROP_DECLARED part(s) declared)"
    else
        echo "CHECK_RESULT proportions=FAIL"
        log_check "proportions" 1 "validate_scad.sh --all" "FAIL: see check_proportions.py output above"
    fi
    if [ "$SIL_DECLARED" -eq 0 ]; then
        echo "CHECK_RESULT silhouette=SKIP"
        log_check "silhouette" 0 "n/a" "SKIP: no // SILHOUETTE declared"
    elif [ "$SIL_FAIL" -eq 0 ]; then
        echo "CHECK_RESULT silhouette=PASS"
        log_check "silhouette" 0 "validate_scad.sh --all" "PASS ($SIL_DECLARED part(s) declared)"
    else
        echo "CHECK_RESULT silhouette=FAIL"
        log_check "silhouette" 1 "validate_scad.sh --all" "FAIL: see check_silhouette.py output above"
    fi

    # --- Checkers that exist in scripts/ but are NOT gates here -------------
    # Named explicitly so the absence of a check is a written statement rather
    # than an omission nobody can see (INCIDENTS.md, 2026-09-12). Each one is
    # deliberately NOT wired as a pass/fail gate, with the reason recorded:
    #
    # printability   -- runs on any STL, but on 2026-09-12 it FAILED 4/4 real
    #                   parts of server_rack_modular (overhang area > 0 on any
    #                   FDM part with a fillet or a hole; minimum wall read
    #                   0.014mm, a degenerate-sliver measurement, not a wall).
    #                   As a gate it would fail every project, which is noise,
    #                   not signal. Needs threshold work first.
    # subfeature_overlap -- IS wired (see the // SUBFEATURES block above); it
    #                   reports SKIP from there when no part declares names,
    #                   which is the honest verdict rather than a second line.
    # intake         -- opt-in Stage 0 manifest; no manifest = nothing to check.
    # dependencies   -- change-propagation engine, run on demand with --change;
    #                   it answers "what must be recomputed", it is not a gate.
    # ADVISORY, not SKIP. This checker RAN -- it examined 4 of 4 real parts and
    # found something in every one. Calling that SKIP ("did not run / cannot
    # determine") is a false statement about the tool and it hides the finding
    # from whoever maintains this next. Found by the adversarial cross-field
    # review, 2026-09-12.
    #
    # The rule for a noisy check is a false-positive BUDGET, not suppression:
    # Google Tricorder requires <=10% effective false positives for an advisory
    # check and ZERO for a blocking one; where a check could not meet that they
    # fixed the root cause or DELETED it, and their stated lesson is that
    # suppression "resulted in hidden bugs". Measured FP rate here is 4/4 = 100%,
    # past the >50% "not worth integrating" line, so it stays advisory and reports.
    echo "CHECK_RESULT printability=ADVISORY"
    log_check "printability" 0 "ADVISORY" "ADVISORY: runs and reports, does not gate -- measured 4/4 real parts flagged (~100% FP), past the >50% 'not worth integrating' line. Run scripts/check_printability.py --stl <stl> directly and judge each finding."

    # S-4 (GenKit handoff, 2026-11-01): with a design_manifest.json the verdict is
    # check_intake.py's; it used to be SKIP unconditionally. requirements.json alone
    # stays SKIP: GenKit uses that name for its generator input (another schema).
    if [ -f design_manifest.json ]; then
        if python3 "$SCRIPT_DIR/check_intake.py" --manifest design_manifest.json; then
            echo "CHECK_RESULT intake=PASS"
            log_check "intake" 0 "check_intake.py --manifest design_manifest.json" "PASS"
        else
            echo "CHECK_RESULT intake=FAIL"
            OVERALL_FAIL=1
            log_check "intake" 1 "check_intake.py --manifest design_manifest.json" "FAIL"
        fi
    elif [ -f requirements.json ]; then
        echo "CHECK_RESULT intake=SKIP"
        log_check "intake" 0 "n/a" "SKIP: only requirements.json (may be a GenKit generator input, another schema) -- run check_intake.py --manifest requirements.json directly if it is a design spec"
    else
        echo "CHECK_RESULT intake=SKIP"
        log_check "intake" 0 "n/a" "SKIP: no design_manifest.json -- the Stage-0 requirement spec was never produced; see references/intake_and_analysis.md"
    fi
    echo "CHECK_RESULT dependencies=SKIP"
    log_check "dependencies" 0 "n/a" "SKIP: on-demand analysis (--change), not a gate"
else
    # A path ending in .scad is a lone part outside parts/ -- openscad-cad's single
    # bracket goes through this same gate instead of hand-run checkers (P10).
    if [[ "$MODE" == *.scad ]]; then scad="$MODE"; else scad="parts/$MODE.scad"; fi
    if [ ! -f "$scad" ]; then
        echo "ERROR: $scad not found" >&2
        exit 1
    fi
    validate_file "$scad" "$BUILD_DIR/$(basename "$scad" .scad).stl" || OVERALL_FAIL=1
    # Single-part mode must report like every other run. SKILL.md tells the
    # reader to trust the CHECK_RESULT lines and the COVERAGE line, and this
    # mode used to print NEITHER for the per-part checks -- it emitted only the
    # project-level gates above, so a part whose connectivity or bbox was wrong
    # still ended in "All validations passed." with no verdict line naming it
    # (adversarial review, INCIDENTS.md 2026-09-12).
    if [ "$PART_CONNECTIVITY_FAIL" -eq 0 ] && [ "$CONN_RAN" -eq 0 ]; then
        echo "CHECK_RESULT connectivity=SKIP"
        log_check "connectivity" 0 "n/a" "SKIP: not run on $scad (preview or assembly file)"
    elif [ "$PART_CONNECTIVITY_FAIL" -eq 0 ]; then
        echo "CHECK_RESULT connectivity=PASS"
        log_check "connectivity" 0 "validate_scad.sh $MODE" "PASS (single part)"
    else
        echo "CHECK_RESULT connectivity=FAIL"
        log_check "connectivity" 1 "validate_scad.sh $MODE" "FAIL (single part)"
    fi
    if [ "$DIM_DECLARED" -eq 0 ]; then
        echo "CHECK_RESULT dimensions=SKIP"
        log_check "dimensions" 0 "n/a" "SKIP: no EXPECTED_BBOX, EXPECTED_VOLUME or EXPECTED_MASS in $scad"
    elif [ "$DIM_FAIL" -eq 0 ]; then
        echo "CHECK_RESULT dimensions=PASS"
        log_check "dimensions" 0 "validate_scad.sh $MODE" "PASS"
    else
        echo "CHECK_RESULT dimensions=FAIL"
        log_check "dimensions" 1 "validate_scad.sh $MODE" "FAIL"
    fi
    if [ "$FEAT_DECLARED" -eq 0 ]; then
        echo "CHECK_RESULT features=SKIP"
        log_check "features" 0 "n/a" "SKIP: no // EXPECTED_HOLE in $scad"
    elif [ "$FEAT_FAIL" -eq 0 ]; then
        echo "CHECK_RESULT features=PASS"
        log_check "features" 0 "validate_scad.sh $MODE" "PASS"
    else
        echo "CHECK_RESULT features=FAIL"
        log_check "features" 1 "validate_scad.sh $MODE" "FAIL"
    fi
    if [ "$TOPO_DECLARED" -eq 0 ]; then
        echo "CHECK_RESULT topology=SKIP"
        log_check "topology" 0 "n/a" "SKIP: no // EXPECTED_THROUGH_HOLES in $scad"
    elif [ "$TOPO_FAIL" -eq 0 ]; then
        echo "CHECK_RESULT topology=PASS"
        log_check "topology" 0 "validate_scad.sh $MODE" "PASS"
    else
        echo "CHECK_RESULT topology=FAIL"
        log_check "topology" 1 "validate_scad.sh $MODE" "FAIL"
    fi
    if [ "$SENS_DECLARED" -eq 0 ]; then
        echo "CHECK_RESULT sensitivity=SKIP"
        log_check "sensitivity" 0 "n/a" "SKIP: no // SENSITIVE_TO declared"
    elif [ "$SENS_FAIL" -eq 0 ]; then
        echo "CHECK_RESULT sensitivity=PASS"
        log_check "sensitivity" 0 "validate_scad.sh $MODE" "PASS ($SENS_DECLARED part(s) declared)"
    else
        echo "CHECK_RESULT sensitivity=FAIL"
        log_check "sensitivity" 1 "validate_scad.sh $MODE" "FAIL: see check_sensitivity.py output above"
    fi
    if [ "$PROP_DECLARED" -eq 0 ]; then
        echo "CHECK_RESULT proportions=SKIP"
        log_check "proportions" 0 "n/a" "SKIP: no // PROPORTION declared"
    elif [ "$PROP_FAIL" -eq 0 ]; then
        echo "CHECK_RESULT proportions=PASS"
        log_check "proportions" 0 "validate_scad.sh $MODE" "PASS ($PROP_DECLARED part(s) declared)"
    else
        echo "CHECK_RESULT proportions=FAIL"
        log_check "proportions" 1 "validate_scad.sh $MODE" "FAIL: see check_proportions.py output above"
    fi
    if [ "$SIL_DECLARED" -eq 0 ]; then
        echo "CHECK_RESULT silhouette=SKIP"
        log_check "silhouette" 0 "n/a" "SKIP: no // SILHOUETTE declared"
    elif [ "$SIL_FAIL" -eq 0 ]; then
        echo "CHECK_RESULT silhouette=PASS"
        log_check "silhouette" 0 "validate_scad.sh $MODE" "PASS ($SIL_DECLARED part(s) declared)"
    else
        echo "CHECK_RESULT silhouette=FAIL"
        log_check "silhouette" 1 "validate_scad.sh $MODE" "FAIL: see check_silhouette.py output above"
    fi
    echo "INFO: single-part mode ($MODE) runs the per-part geometry checks and the project-level
  gates above. It does NOT render the assembly, so collisions / mechanics / sub-feature
  overlap are not evaluated -- run validate_scad.sh --all from the project root for those."
fi

if [ -z "$DECL_MISSING" ]; then
    echo "CHECK_RESULT declarations=PASS"
    log_check "declarations" 0 "validate_scad.sh $MODE" "PASS"
else
    echo "CHECK_RESULT declarations=FAIL"
    printf '%b' "$DECL_MISSING"
    echo "  -> without these the size and through-hole checks never run on that part. Add the line, or the NO_ form with a reason."
    echo "  -> project from before this gate (2026-11-01)? references/validation.md, \"Migrating an older project\"."
    OVERALL_FAIL=1
    log_check "declarations" 1 "validate_scad.sh $MODE" "FAIL: part(s) without EXPECTED_BBOX / EXPECTED_THROUGH_HOLES"
fi

if [[ "$MODE" == "--all" ]]; then
    # Report every outcome separately. "N skipped" used to fold together
    # "does not apply here", "ran but could not determine", and "ran but is not
    # a gate" -- three different facts with three different next actions
    # (adversarial cross-field review, 2026-09-12).
    echo "COVERAGE: $CHK_PASS passed, $CHK_FAIL failed, $CHK_SKIP not-applicable, $CHK_INC inconclusive, $CHK_ADV advisory ($((CHK_PASS + CHK_FAIL + CHK_SKIP + CHK_INC + CHK_ADV)) checks reported)."
    if [ "$CHK_INC" -gt 0 ]; then
        echo "  $CHK_INC check(s) RAN AND COULD NOT DETERMINE an answer -- this is the one outcome that must never be read as success. Each one above says why."
    fi
    if [ "$CHK_SKIP" -gt 0 ]; then
        echo "  $CHK_SKIP check(s) did not apply to this project -- each names the declaration or file it needs."
    fi
fi

if [[ "$MODE" != "--all" ]]; then
    echo "COVERAGE: $CHK_PASS passed, $CHK_FAIL failed, $CHK_SKIP not-applicable, $CHK_INC inconclusive, $CHK_ADV advisory ($((CHK_PASS + CHK_FAIL + CHK_SKIP + CHK_INC + CHK_ADV)) checks reported, single-part mode)."
fi

# --- leave a trace, and name the next command --------------------------------
#
# Two problems this closes, both measured 2026-09-12.
#
# 1. A run left no evidence it had happened. Opening a project could not tell
#    you whether it had ever been validated, or when -- the only record was a
#    central log in the home directory that nothing in the project pointed at.
#    A stale result and a fresh one looked identical.
#
# 2. The next command was documented 600 lines into SKILL.md, and an agent
#    skipped it: it ran one checker by hand, declared success, and shipped a
#    part that check_connectivity.py would have failed instantly. A reminder in
#    the last line of output is read; a reminder in §8 is remembered, or not.
# P15: INCONCLUSIVE is not success (audit M8: exit 0 and "All validations passed.").
# INC-2026-11-18-08: gates that only call log_check with a failure (fasteners) left OVERALL_FAIL at 0,
# so --all printed "1 failed" and then "All executed checks passed" with exit 0. Every failed check counts.
if [ "$OVERALL_FAIL" -ne 0 ] || [ "$CHK_FAIL" -gt 0 ]; then VERDICT=FAIL
elif [ "$CHK_INC" -gt 0 ]; then VERDICT=INCONCLUSIVE
else VERDICT=PASS; fi
mkdir -p "$BUILD_DIR" 2>/dev/null || true
if [ -d "$BUILD_DIR" ] && [ -w "$BUILD_DIR" ]; then
    state="$BUILD_DIR/.validation_state.json"
    prev_state=""; [ -f "$state" ] && prev_state=$(cat "$state" 2>/dev/null)
    {
        printf '{"when":"%s","mode":"%s","verdict":"%s",' \
            "$(date -u +%Y-%m-%dT%H:%M:%SZ)" "$MODE" \
            "$VERDICT"
        printf '"coverage":{"passed":%d,"failed":%d,"not_applicable":%d,"inconclusive":%d,"advisory":%d},' \
            "$CHK_PASS" "$CHK_FAIL" "$CHK_SKIP" "$CHK_INC" "$CHK_ADV"
        # P14: the library versions this verdict was made with.
        printf '"libs":%s,' "$(python3 "$SCRIPT_DIR/env_gate.py" --project-dir . --libs-json 2>/dev/null || echo '{}')"
        printf '"sources":{'
        first=1
        lone=(); [[ "$MODE" == *.scad && "$MODE" != parts/* ]] && lone=("$MODE")
        # root-level files the lone target use/includes (e.g. panel_lib.scad) were compiled by this run too
        if [ ${#lone[@]} -gt 0 ] && [ -f "$MODE" ]; then
            while IFS= read -r dep; do
                [[ "$dep" == /* || "$dep" == */* ]] && continue
                [ -f "$dep" ] && [ "$dep" != "$MODE" ] && lone+=("$dep")
            done < <(grep -oE '^[[:space:]]*(use|include)[[:space:]]*<[^>]+>' "$MODE" | sed -E 's/.*<([^>]+)>/\1/')
        fi
        # root-level libraries the parts include as ../X.scad (e.g. panel_lib.scad) are compiled with them
        if [ ${#lone[@]} -eq 0 ]; then
            while IFS= read -r dep; do
                [ -f "$dep" ] && lone+=("$dep")
            done < <(cat parts/*.scad 2>/dev/null | grep -oE '^[[:space:]]*(use|include)[[:space:]]*<\.\./[^/>]+>' | sed -E 's/.*<\.\.\/([^>]+)>/\1/' | sort -u)
        fi
        for f in params.scad layout.scad assembly.scad parts/*.scad ${lone[@]+"${lone[@]}"}; do
            [ -f "$f" ] || continue
            h=$(shasum -a 256 "$f" 2>/dev/null | cut -d" " -f1)
            [ -n "$h" ] || continue
            [ "$first" -eq 1 ] || printf ','
            first=0
            printf '"%s":"%s"' "$f" "$h"
        done
        printf '}}\n'
    } > "$state" 2>/dev/null || rm -f "$state"
    # Single-file runs used to overwrite the state, so validating render/a.scad then render/b.scad
    # dropped a.scad's hash and the stop gate blocked forever (2026-11-13). Keep earlier entries
    # whose file is unchanged since that run; a changed file still needs a fresh run.
    if [ -n "$prev_state" ] && [ -f "$state" ]; then
        PREV_STATE="$prev_state" python3 - "$state" <<'PYEOF' 2>/dev/null || true
import hashlib, json, os, sys
p = sys.argv[1]
new = json.load(open(p)); prev = json.loads(os.environ["PREV_STATE"]); old = prev.get("sources") or {}
src = new.setdefault("sources", {})
for f, h in old.items():
    if f not in src and os.path.isfile(f) and hashlib.sha256(open(f, "rb").read()).hexdigest() == h:
        src[f] = h
# P26 / AC-10 (Fable audit e1): a single-file run overwrote an --all receipt, dropping "mode" and
# "declarations", so the stop gate stopped guarding them. Keep the --all receipt; record this run apart.
if prev.get("mode") == "--all" and new.get("mode") != "--all":
    single = {k: new[k] for k in ("when", "mode", "verdict") if k in new}
    new = {**prev, "sources": src, "last_single": single}
tmp = p + ".tmp"; json.dump(new, open(tmp, "w"), separators=(",", ":")); os.replace(tmp, p)
PYEOF
    fi
    # P25 / AC-1: the receipt also pins the declaration files (behavior.json, loads.json, ...) and the
    # skill version this verdict came from; the stop gate blocks when a declaration changes after it.
    if [ "$MODE" = "--all" ] && [ -f "$state" ]; then
        PREV_STATE="$prev_state" SKILL_VER=$(cat "$SCRIPT_DIR/../INSTALLED_COMMIT" 2>/dev/null || echo "dev-$(git -C "$SCRIPT_DIR" rev-parse --short HEAD 2>/dev/null || echo unknown)") \
        python3 - "$state" <<'PYEOF' 2>/dev/null || true
import glob, hashlib, json, os, sys
p = sys.argv[1]; s = json.load(open(p))
s["declarations"] = {f: hashlib.sha256(open(f, "rb").read()).hexdigest() for f in sorted(glob.glob("*.json"))}
s["skill"] = os.environ.get("SKILL_VER", "unknown")
# P26 / AC-13: once a limits.lock existed, its absence is a FAIL (sticky until approve writes a new one)
try:
    was = json.loads(os.environ.get("PREV_STATE") or "{}").get("limits_locked", False)
except ValueError:
    was = False
s["limits_locked"] = os.path.isfile("limits.lock") or bool(was)
tmp = p + ".tmp"; json.dump(s, open(tmp, "w"), separators=(",", ":")); os.replace(tmp, p)
PYEOF
    fi
    # P28 HMAC receipt: the stop gate trusts only a receipt signed with this machine's key (receipt_sign.py).
    if [ -f "$state" ] && ! python3 "$SCRIPT_DIR/receipt_sign.py" sign "$state" 2>/dev/null; then
        echo "WARNING: could not sign $state (key: \${SCAD_RECEIPT_KEY:-~/.config/scad-modeler/receipt.key}); the stop gate will treat it as unsigned." >&2
    fi
fi

echo
echo "NEXT: ${SCAD_PY:-python3} $SCRIPT_DIR/check_rules.py --project-dir ."
echo "      This re-runs the pipeline above and reports every rule's verdict (including"
echo "      MANUAL ones you must self-assess). It is not optional: a result nobody"
echo "      re-ran is a result nobody checked."

if [ "$VERDICT" = PASS ]; then
    echo "All executed checks passed ($CHK_PASS passed, $CHK_SKIP not-applicable, $CHK_ADV advisory)."
    log_check "validate_scad_all" 0 "validate_scad.sh $MODE" "all executed checks passed"
    exit 0
elif [ "$VERDICT" = INCONCLUSIVE ]; then
    echo "NOT VERIFIED: $CHK_INC check(s) could not determine an answer -- see the INCONCLUSIVE lines above."
    log_check "validate_scad_all" 2 "validate_scad.sh $MODE" "inconclusive"
    exit 2
fi
echo "FAIL: at least one check above failed -- see CHECK_RESULT lines for which." >&2
log_check "validate_scad_all" 1 "validate_scad.sh $MODE" "at least one CHECK_RESULT above is FAIL"
exit 1
