"""Compare Rust checkers and corpus validators against the pinned Python oracle.

Run the pinned Python oracle and the selected implementation in separate
directories. Only registered cases run. New commands need their own fixtures
and comparison contract before they are added to this registry.
"""

import argparse
import csv
import hashlib
import io
import json
from functools import partial
from io import BytesIO
import os
from pathlib import Path
import struct
import subprocess
import sys
import tempfile

from corpus_live import compare_live
from corpus_receipts import compare_corpus
from normalize import extent_stdout_matches, json_stdout_matches, tolerances, validation_log_records
from oracle_tree import baseline_commit, checkout_oracle, verify_oracle_environment


SKILL = Path(__file__).resolve().parents[2]
NATIVE_HEADERS = {
    b"\x7fELF", b"\xfe\xed\xfa\xce", b"\xce\xfa\xed\xfe",
    b"\xfe\xed\xfa\xcf", b"\xcf\xfa\xed\xfe", b"\xca\xfe\xba\xbe",
    b"\xbe\xba\xfe\xca", b"\xca\xfe\xba\xbf", b"\xbf\xba\xfe\xca",
}
OPTIONS = """## Architecture options
| Option | Description |
|--|--|
| A | Simple |
| B | Hybrid |
"""
DECISION = """## Decision
| ID | Type | Impact | Statement | Status |
|--|--|--|--|--|
| 1 | Decision | Critical | Keep the current orientation | CONFIRMED |
"""
PARTS = """## Parts and dependency order
| Part | Notes |
|--|--|
| carriage | Fixed |
"""
PLAN = OPTIONS + DECISION + PARTS
LAYOUT = 'LAYOUT = [["carriage", [0, 0, 0]]];\n'


def plan_cases():
    return [
        ("confirmed", ("--plan", "plan.md", "--layout", "layout.scad"),
         {"plan.md": PLAN, "layout.scad": LAYOUT}, 0),
        ("no_decision", ("--plan", "plan.md"), {"plan.md": OPTIONS}, 1),
        ("missing_plan", ("--plan", "absent.md"), {}, 0),
        ("single_architecture", ("--plan", "plan.md"),
         {"plan.md": OPTIONS.replace("| B | Hybrid |\n", "") + DECISION}, 1),
        ("empty_exemption", ("--plan", "plan.md"),
         {"plan.md": "<!-- unrelated -->\n<!-- PLAN_EXEMPT  :  -->\n" + DECISION}, 0),
        ("unplanned_part", ("--plan", "plan.md", "--layout", "layout.scad"),
         {"plan.md": PLAN, "layout.scad": LAYOUT.replace("carriage", "table")}, 1),
        ("tab_heading", ("--plan", "plan.md"),
         {"plan.md": PLAN.replace("## Architecture", "##\tArchitecture")}, 0),
        ("empty_layout", ("--plan", "plan.md", "--layout", "layout.scad"),
         {"plan.md": PLAN, "layout.scad": "// no entries\n"}, 0),
        ("help", ("--help",), {}, 0),
        ("missing_argument", (), {}, 2),
        ("unknown_argument", ("--plan", "plan.md", "--other"), {}, 2),
        ("missing_value", ("--layout",), {}, 2),
        ("repeated_option", ("--plan", "absent.md", "--plan", "plan.md"),
         {"plan.md": PLAN}, 0),
        ("abbreviated_options", ("--pl=plan.md", "--lay", "layout.scad"),
         {"plan.md": PLAN, "layout.scad": LAYOUT}, 0),
        ("argument_terminator", ("--plan", "plan.md", "--", "tail"), {}, 2),
    ]


def assumptions_cases():
    columns = "| ID | Criticality | Statement | Status |\n|---|---|---|---|\n"
    return [
        ("assumptions_resolved", ("--calc", "calculations.md"),
         {"calculations.md": columns + "| A1 | Critical | Measured | Verified |\n"}, 0),
        ("assumptions_critical_open", ("--calc", "calculations.md"),
         {"calculations.md": columns + "| A1 | Critical | Still unknown | Open |\n"}, 1),
        ("assumptions_missing_file", ("--calc", "absent.md"), {}, 4),
    ]


def envelope_cases():
    table = "| Field | Value |\n|---|---|\n"
    flag = ("--envelope", "envelope.md")
    return [
        ("envelope_declared", flag, {"envelope.md": table + "| Load | 10 N |\n"}, 0),
        ("envelope_blank", flag, {"envelope.md": table + "| Load | |\n"}, 1),
        ("envelope_no_table", flag, {"envelope.md": "No declarations.\n"}, 4),
        ("envelope_missing", flag, {}, 0),
    ]


def joint_graph_cases():
    pair = '{"contacts":[{"pair":["a","b"]}]}'
    attach = '[{"part":"a","to":"b"},{"part":"b","to":"a"}]'
    return [
        ("joint_graph_connected", (), {
            "parts/a.scad": "cube(1);\n", "parts/b.scad": "cube(1);\n",
            "joints.json": pair, "attachments.json": attach,
        }, 0),
        ("joint_graph_unjoined_unretained", (), {
            "parts/a.scad": "cube(1);\n", "parts/b.scad": "cube(1);\n",
        }, 3),
        ("joint_graph_no_joint_reason", (), {
            "parts/a.scad": "// NO_JOINT: loose spare\ncube(1);\n",
            "parts/b.scad": "cube(1);\n",
            "joints.json": pair, "attachments.json": '[{"part":"b","to":"a"}]',
        }, 0),
        ("joint_graph_preview_and_build_filter", (), {
            "parts/a.scad": "cube(1);\n",
            "parts/b.scad": "// PREVIEW_FILE: exploded view\ncube(1);\n",
            "parts/library.scad": "// LIBRARY_FILE: shared geometry\nmodule helper() {}\n",
            "parts/c.scad": "cube(1);\n", "build/a.stl": b"stl",
        }, 0),
    ] + joint_geometry_cases()


def joint_geometry_cases():
    args = ("--geometry", "positioned")
    faces = [(0, 2, 1), (3, 0, 1), (3, 1, 2), (3, 2, 0)]

    def tetra(offset):
        vertices = [(0, 0, 0), (4, 0, 0), (0, 4, 0), (0, 0, 4)]
        records = [
            struct.pack("<12fH", 0, 0, 0, *(
                axis + shift for index in face for axis, shift in zip(vertices[index], offset)
            ), 0)
            for face in faces
        ]
        return bytes(80) + struct.pack("<I", len(records)) + b"".join(records)

    src = "cube(4);\n"
    base = {
        "parts/a.scad": src, "parts/b.scad": src,
        "positioned/A.stl": tetra((0, 0, 0)),
        "joints.json": json.dumps({"contacts": [{"pair": ["a", "B"]}, {"pair": ["b", "A"]}]}),
    }
    bridge = {"joints": [{"a": "a", "b": "pin"}, {"a": "pin", "b": "spacer"},
                         {"a": "spacer", "b": "b"}]}
    distant = {**base, "positioned/b.stl": tetra((0, 0, 8))}
    return [
        ("joint_geometry_touching", args, {**base, "positioned/b.stl": tetra((4, 0, 0))}, 0),
        ("joint_geometry_small_gap", args, {**base, "positioned/b.stl": tetra((4.75, 0, 0))}, 0),
        ("joint_geometry_nested", args, {**base, "positioned/b.stl": tetra((0.2, 0.2, 0.2))}, 0),
        ("joint_geometry_diagonal_gap", args, {**base, "positioned/b.stl": tetra((2.4, 2.4, 2.4))}, 3),
        ("joint_geometry_floating", args, distant, 3),
        ("joint_geometry_missing_part", args, base, 3),
        ("joint_geometry_purchase_chain", args, {**distant, "behavior.json": json.dumps(bridge)}, 0),
        ("joint_geometry_printed_bridge", args, {**distant, "behavior.json": json.dumps({
            **bridge, "bodies": {"pin": {"render": [{"MODE": "part"}]}}
        })}, 3),
        ("joint_geometry_malformed_behavior", args, {**distant, "behavior.json": "{"}, 3),
    ]


def extent_cases():
    ascii_stl = b"solid block\nfacet normal 0 0 0\nvertex -1 1 0\nvertex 2 0 3\nvertex 0 4 -2\n"
    header = b"solid".ljust(80, b"\0") + struct.pack("<I", 1)
    binary = header + struct.pack("<12fH", 0, 0, 0, -1, 1, 0, 2, 0, 3, 0, 4, -2, 0)
    return [
        ("extent_usage", (), {}, 4),
        ("extent_ascii", ("a.stl",), {"a.stl": ascii_stl}, 0),
        ("extent_binary", ("b.stl",), {"b.stl": binary}, 0),
        ("extent_two_files", ("a.stl", "b.stl"), {"a.stl": ascii_stl, "b.stl": binary}, 0),
        ("extent_truncated_header", ("bad.stl",), {"bad.stl": b"junk"}, 3),
        ("extent_truncated_record", ("bad.stl",), {"bad.stl": header}, 3),
        ("extent_error_after_result", ("a.stl", "bad.stl"),
         {"a.stl": ascii_stl, "bad.stl": b"junk"}, 3),
    ]




def collisions_cases():
    import numpy as np
    import trimesh

    def box(x=0.0, *, open_mesh=False):
        mesh = trimesh.creation.box(extents=(10.0, 10.0, 10.0))
        if open_mesh:
            mesh.update_faces(np.arange(1, len(mesh.faces)))
            mesh.remove_unreferenced_vertices()
        mesh.apply_translation((x, 0.0, 0.0))
        return mesh.export(file_type="stl")

    separated = {"a.stl": box(), "b.stl": box(100.0)}
    container = trimesh.creation.box(extents=(30.0, 30.0, 30.0))
    container.apply_translation((15.0, 15.0, 15.0))
    deep_plate = trimesh.creation.box(extents=(20.0, 20.0, 0.5))
    deep_plate.apply_translation((15.0, 15.0, 10.25))
    sunk_parts = {
        "block.stl": container.export(file_type="stl"),
        "plate.stl": deep_plate.export(file_type="stl"),
    }
    partial_plate = trimesh.creation.box(extents=(20.0, 20.0, 2.0))
    partial_plate.apply_translation((15.0, 15.0, 30.0))
    partial_parts = {
        "block.stl": container.export(file_type="stl"),
        "plate.stl": partial_plate.export(file_type="stl"),
    }
    return [
        ("collisions_usage", (), {}, 4),
        ("collisions_clear", ("a.stl", "b.stl"), separated, 0),
        ("collisions_near_miss", ("a.stl", "b.stl"),
         {"a.stl": box(), "b.stl": box(10.1)}, 0),
        ("collisions_min_clearance", ("--min-clearance", "0.3", "a.stl", "b.stl"),
         {"a.stl": box(), "b.stl": box(10.2)}, 3),
        ("collisions_interference", ("a.stl", "b.stl"),
         {"a.stl": box(), "b.stl": box(9.5)}, 3),
        ("collisions_sunk_plate_depth", ("block.stl", "plate.stl"), sunk_parts, 3),
        ("collisions_sunk_plate_partial", ("block.stl", "plate.stl"), partial_parts, 3),
        ("collisions_candidate_touch", ("a.stl", "b.stl"),
         {"a.stl": box(), "b.stl": box(10.0)}, 3),
        ("collisions_degraded_open", ("a.stl", "b.stl"),
         {"a.stl": box(), "b.stl": box(100.0, open_mesh=True)}, 2),
        ("collisions_strict_open", ("--strict", "a.stl", "b.stl"),
         {"a.stl": box(), "b.stl": box(100.0, open_mesh=True)}, 3),
        ("collisions_contact_missing_derivation",
         ("--expected-contacts", "contacts.json", "a.stl", "b.stl"),
         {"a.stl": box(), "b.stl": box(9.5),
          "contacts.json": '[{"pair":["a","b"],"expected_interference_mm":[0,1]}]'}, 4),
    ]


def features_cases():
    # Render deterministic parts once; both implementations receive the same bytes.
    examples = {
        "features_fine_pass": ('// EXPECTED_HOLE: [0, 0, 5, "Z", 8]\n$fn=96; difference(){cylinder(d=20,h=10); translate([0,0,-1]) cylinder(d=8,h=12); }\n', 0),
        "features_coarse_fail": ('// EXPECTED_HOLE: [0, 0, 5, "Z", 8]\n$fn=12; difference(){cylinder(d=20,h=10); translate([0,0,-1]) cylinder(d=8,h=12); }\n', 1),
        "features_axis_offset_fail": ('// EXPECTED_HOLE: [0.5, 0, 5, "Z", 8]\n$fn=96; difference(){cylinder(d=20,h=10); translate([0,0,-1]) cylinder(d=8,h=12); }\n', 1),
        "features_pin_as_hole": ('// EXPECTED_HOLE: [10, 0, 10, "Z", 8]\n$fn=48; cube([60,30,4],center=true); translate([10,0,0]) cylinder(d=8,h=15); translate([-15,0,0]) cylinder(d=20,h=15);\n', 4),
        "features_no_declaration": ("cube(1);\n", 0),
        "features_unparsed_declaration": ('// EXPECTED_HOLE: [x, 0, 5, "Z", 8]\ncube(1);\n', 1),
        "features_slot_fail": ('// EXPECTED_HOLE: [10, 10, 5, "Z", 8.0]\n$fa=2; $fs=0.3; difference() { translate([-10,-10,0]) cube([40,40,10]); translate([10,10,-1]) hull() { translate([-11,0,0]) cylinder(d=8,h=12); translate([11,0,0]) cylinder(d=8,h=12); } }\n', 1),
        "features_round_pass": ('// EXPECTED_HOLE: [10, 10, 5, "Z", 8.0]\n$fa=2; $fs=0.3; difference() { translate([-10,-10,0]) cube([40,40,10]); translate([10,10,-1]) cylinder(d=8/cos(180/90),h=12,$fn=90); }\n', 0),
        "features_hex_pass": ('// EXPECTED_HOLE: [10, 10, 5, "Z", 8.0]\n$fa=2; $fs=0.3; difference() { translate([-10,-10,0]) cube([40,40,10]); translate([10,10,-1]) cylinder(d=8/cos(30),h=12,$fn=6); }\n', 0),
    }
    cases = []
    with tempfile.TemporaryDirectory(prefix="scad-feature-cases-") as temp:
        root = Path(temp)
        for name, (source, expected) in examples.items():
            scad = root / f"{name}.scad"
            stl = root / f"{name}.stl"
            scad.write_text(source, encoding="utf-8")
            if name not in {"features_no_declaration", "features_unparsed_declaration"}:
                render = ["openscad", "--backend=Manifold"]
                if name.startswith("features_slot_") or name.startswith("features_round_") or name.startswith("features_hex_"):
                    render.append("--render")
                render.extend(["-o", str(stl), str(scad)])
                subprocess.run(render,
                               check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                               timeout=120)
                mesh = stl.read_bytes()
            else:
                mesh = b"solid unused\nendsolid unused\n"
            cases.append((name, ("--stl", "part.stl", "--scad", "part.scad"),
                          {"part.scad": source, "part.stl": mesh}, expected))
    return cases


def parameter_cases():
    stub = 'use_param("axle_d", "stub", "6mm");\n'
    bearing = 'use_param("axle_d", "bearing", "MR105");\n'
    nested_assert = "assert(f(axle_d) == 6);\n"
    return [
        ("parameter_no_declarations", (), {"model.scad": "cube(1);\n"}, 0),
        ("parameter_same_context", (), {"model.scad": stub + stub}, 0),
        ("parameter_nested_assert", (), {"a.scad": stub + nested_assert,
                                          "parts/b.scad": bearing + nested_assert}, 0),
        ("parameter_wrong_identifier", (), {"a.scad": stub + nested_assert,
                                             "parts/b.scad": bearing + "assert(axle_d2 == 5);\n"}, 3),
        ("parameter_ordered_gaps", (), {"z.scad": bearing + stub, "a.scad": stub}, 3),
        ("parameter_missing_directory", ("--project-dir", "absent"), {}, 4),
    ]



def validation_log_cases():
    base = ("--checker", "sample", "--command", "scad-check test", "--project", "sample-project")
    seed = '{"ts":"2020-01-01T00:00:00+00:00","checker":"existing"}\n'
    return [
        ("validation_log_default_summary", base + ("--exit", "0"), {}, 0),
        ("validation_log_unicode_summary", base + ("--exit", "3", "--summary", "Skylė 5mm"), {}, 0),
        ("validation_log_append", base + ("--exit", "12"), {"observed/validation_log.jsonl": seed}, 0),
    ]



def intake_cases():
    parameter = {"name": "surface", "value": 0.4, "unit": "mm", "status": "estimated"}
    manifest = {
        "goal": "test",
        "envelope": {"max_bounds_xyz_mm": [1, 2, 3], "is_strict": True},
        "interfaces": [],
        "motion": {"has_kinematics": False},
        "parameters": [parameter],
        "dependencies": {},
    }
    unresolved = {**manifest, "parameters": [{**parameter, "status": "unknown"}]}
    bad_unit = {**manifest, "parameters": [{**parameter, "unit": "cm"}]}
    return [
        ("intake_valid", (), {"design_manifest.json": json.dumps(manifest)}, 0),
        ("intake_unknown", (), {"requirements.json": json.dumps(unresolved)}, 3),
        ("intake_schema_failure", ("--manifest", "input.json"), {"input.json": json.dumps(bad_unit)}, 3),
        ("intake_missing_default", (), {}, 2),
    ]


def env_gate_cases():
    return [
        ("env_gate_available", ("--project-dir", "."), {}, 0),
        ("env_gate_missing_openscad", ("--openscad", "./unavailable-openscad"), {}, 5),
        ("env_gate_empty_libraries_json", ("--libs-json",), {}, 0),
        ("env_gate_missing_locked_library", (), {"libs.lock": "UnknownFixtureLibrary fixed-id\n"}, 5),
    ]


def env_gate_stdout_matches(left, right):
    reference = left.splitlines(keepends=True)
    candidate = right.splitlines(keepends=True)
    if left == right:
        return True
    if not reference or not candidate:
        return False
    return (
        reference[0].startswith(b"ENV python=")
        and candidate[0].startswith(b"ENV rust=")
        and reference[1:] == candidate[1:]
    )


def rules_cases():
    manifest = """rules:
  - {id: R-1, rule: sample, applies: always, kind: auto, gate: "bash gate.sh", success_pattern: "CHECK_RESULT sample=PASS"}
"""
    manual = "rules:\n  - {id: R-1, rule: manual sample, applies: always, kind: manual, gate: null}\n"
    duplicate = manual + "  - {id: R-1, rule: duplicate, applies: always, kind: manual, gate: null}\n"
    args = ("--manifest", "fixture.yaml")
    python = "rules:\n  - {id: R-1, rule: python gate, applies: always, kind: auto, gate: \"python3 -c 'import trimesh'\"}\n"
    return [
        ("rules_gate_resolves_python", args, {"fixture.yaml": python}, 0),
        ("rules_manual_only", args, {"fixture.yaml": manual}, 0),
        ("rules_applied_verdict", args, {"fixture.yaml": manifest, "gate.sh": "echo 'CHECK_RESULT sample=PASS'\n"}, 0),
        ("rules_ignore_scad_echo", args, {"fixture.yaml": manifest, "gate.sh": "echo 'ECHO: CHECK_RESULT sample=PASS'\n"}, 3),
        ("rules_duplicate_manifest_id", args, {"fixture.yaml": duplicate}, 4),
    ]


def scad_lint_cases():
    return [
        ("scad_lint_clean", (), {"params.scad": "unit_1U = 44.45;\n"}, 0),
        ("scad_lint_rounded", (), {"params.scad": "unit_1U = 44.5;\n"}, 3),
        ("scad_lint_computed_default", (), {
            "parts/beam.scad": "module beam(len=211) { cube([len, 1, 1]); }\n",
            "assembly.scad": "use <parts/beam.scad>\na=216.5;\nbeam(len=a);\nbeam();\n",
        }, 3),
        ("scad_lint_wrong_project", ("--project-dir", "missing"), {}, 4),
    ]


def margin_cases():
    cases = []
    for name, code in [
        ("margin_provenance_fail", 3),
        ("margin_provenance_pass", 0),
        ("margin_wrong_variable_fail", 3),
        ("margin_wrong_variable_pass", 0),
    ]:
        fixture = SKILL / "tests/fixtures" / name
        files = {path.relative_to(fixture).as_posix(): path.read_bytes() for path in fixture.rglob("*.scad")}
        cases.append((name, ("--scad", "params.scad", "--parts-dir", "parts"), files, code))
    cases.append(("margin_missing_params", ("--scad", "missing.scad"), {}, 4))
    return cases


def dependency_cases():
    args = ("--scad", "params.scad", "--change", "wall", "--parts-dir", "parts")
    inputs = {"params.scad": "wall = 2;\nwidth = 20 + wall;\n", "parts/panel.scad": "cube([width,10,wall]);\n"}
    return [
        ("dependencies_reaches_part", args, inputs, 0),
        ("dependencies_formula_only", args, {"params.scad": inputs["params.scad"]}, 0),
        ("dependencies_missing_parameter", ("--scad", "params.scad", "--change", "missing"), inputs, 2),
        ("dependencies_all", ("--scad", "params.scad", "--all"), inputs, 0),
    ]


def limit_cases():
    lock = json.dumps({
        "schema": 2, "quote": "test fixture",
        "limits": {f"params.scad EXPECTED_BBOX_TOL.{axis}": [0.01, "max"] for axis in "xyz"},
    })
    check = ("check", "--brief")
    return [
        ("limits_unlocked", check, {"params.scad": "// EXPECTED_BBOX_TOL: 0.01\n"}, 2),
        ("limits_locked", check, {"limits.lock": lock, "params.scad": "// EXPECTED_BBOX_TOL: 0.01\n"}, 0),
        ("limits_loosened", check, {"limits.lock": lock, "params.scad": "// EXPECTED_BBOX_TOL: 0.02\n"}, 3),
        ("limits_deleted", check, {"build/.validation_state.json": '{"limits_locked":true}'}, 3),
    ]


def bore_candidate_cases():
    # OpenSCAD exports this source as a difference with a vertical, centered
    # horizontal, and tapered cutter; the first two are bores and the taper is skipped.
    source = """$fn=32;
difference(){
  union(){ cube([40,20,5]); translate([0,0,5]) cylinder(d=4,h=3); }
  translate([10,10,-1]) cylinder(d=5,h=7);
  translate([30,10,2.5]) rotate([0,90,0]) cylinder(d=3,h=20,center=true);
  translate([20,10,0]) cylinder(h=4,r1=1,r2=2);
}
"""
    return [
        ("bore_candidates_nested_cutters", ("--scad", "plate.scad", "--part", "plate"),
         {"plate.scad": source}, 0),
        ("bore_candidates_empty", ("--scad", "plain.scad"),
         {"plain.scad": "cube([2,2,2]);\n"}, 0),
    ]


def stackup_cases():
    return [
        ("stackup_missing_file", ("--project-dir", "."), {}, 2),
        ("stackup_no_chains", ("--project-dir", "."),
         {"stackup.json": '{"chains": []}\n'}, 2),
        ("stackup_worst_pass", ("--project-dir", "."), {
            "stackup.json": '{"chains":[{"name":"axial","links":[{"name":"housing","nominal_mm":40.3,"sign":1,"tol_mm":0.05},{"name":"bearing","nominal_mm":10,"sign":-1,"tol_mm":0.05},{"name":"spacer","nominal_mm":20,"sign":-1,"tol_mm":0.05},{"name":"bearing_b","nominal_mm":10,"sign":-1,"tol_mm":0.05}],"min_gap_mm":0,"max_gap_mm":0.6,"method":"worst"}]}\n'
        }, 0),
        ("stackup_nonfit_rss_warn", ("--project-dir", "."), {
            "stackup.json": '{"chains":[{"name":"axial","links":[{"name":"housing","nominal_mm":40.3,"sign":1,"tol_mm":0.1},{"name":"bearing","nominal_mm":10,"sign":-1,"tol_mm":0.1},{"name":"spacer","nominal_mm":20,"sign":-1,"tol_mm":0.1},{"name":"bearing_b","nominal_mm":10,"sign":-1,"tol_mm":0.1}],"min_gap_mm":0,"method":"rss"}]}\n'
        }, 0),
        ("stackup_worst_fail", ("--project-dir", "."), {
            "stackup.json": '{"chains":[{"name":"axial","links":[{"name":"housing","nominal_mm":40.3,"sign":1,"tol_mm":0.15},{"name":"bearing","nominal_mm":10,"sign":-1,"tol_mm":0.15},{"name":"spacer","nominal_mm":20,"sign":-1,"tol_mm":0.15},{"name":"bearing_b","nominal_mm":10,"sign":-1,"tol_mm":0.15}],"min_gap_mm":0,"method":"worst"}]}\n'
        }, 3),
        ("stackup_iso_asymmetric", ("--project-dir", "."), {
            "stackup.json": '{"chains":[{"name":"bore_fit","min_gap_mm":0.005,"links":[{"name":"bore","nominal_mm":20,"sign":1,"iso":"H7"},{"name":"shaft","nominal_mm":20,"sign":-1,"iso":"g6"}]}]}\n'
        }, 0),
        ("stackup_invalid_sign", ("--project-dir", "."), {
            "stackup.json": '{"chains":[{"name":"bad","links":[{"name":"bad_link","nominal_mm":10,"sign":0,"tol_mm":0.1}]}]}\n'
        }, 4),
        ("stackup_custom_path", ("--project-dir", ".", "--stackup", "declared/tolerance.json"), {
            "declared/tolerance.json": '{"chains":[{"name":"custom","links":[{"name":"plate","nominal_mm":5,"sign":1,"tol_mm":0.01}]}]}\n'
        }, 0),
    ]


def acceptance_cases():
    spec = '{"parts":{"plate":{"bbox":[20,10,5],"through_holes":0}}}'
    lock = json.dumps({"sha256": hashlib.sha256(spec.encode()).hexdigest(), "quote": "fixture quote"})
    approved = {"acceptance.json": spec, "acceptance.lock": lock}
    return [
        ("acceptance_absent", ("check",), {}, 2),
        ("acceptance_unapproved", ("check",), {"acceptance.json": spec}, 3),
        ("acceptance_emit", ("emit",), approved, 0),
        ("acceptance_missing_quote", ("approve",), {"acceptance.json": spec}, 4),
        ("acceptance_changed_spec", ("check",), {**approved, "acceptance.json": spec + "\n"}, 3),
    ]


def release_limit_cases():
    check = ("check",)
    resolution = "$fn = 48;\n$fa = 7;\n$fs = 1.2;\n// EXPECTED_VOLUME_TOL: 3%\n"
    pinned = {
        "params.scad $fn": [48, "min"], "params.scad $fa": [7, "max"],
        "params.scad $fs": [1.2, "max"], "params.scad EXPECTED_VOLUME_TOL %": [3, "max"],
    }

    def lock(schema, limits):
        return json.dumps({"schema": schema, "quote": "test fixture", "limits": limits})

    return [
        ("limits_d9_inventory", check, {"params.scad": resolution}, 2),
        ("limits_d9_equal_resolution", check, {"limits.lock": lock(2, pinned), "params.scad": resolution}, 0),
        ("limits_d9_tighter_resolution", check, {
            "limits.lock": lock(2, pinned), "params.scad": resolution.replace("48", "64").replace("1.2", "0.8"),
        }, 0),
        ("limits_d9_lower_resolution", check, {
            "limits.lock": lock(2, pinned),
            "params.scad": "$fn = 24;\n$fa = 9;\n$fs = 1.5;\n// EXPECTED_VOLUME_TOL: 5%\n",
        }, 3),
        ("limits_d9_removed_resolution", check, {"limits.lock": lock(2, pinned)}, 3),
        ("limits_d9_old_lock_default_override", check, {
            "limits.lock": lock(1, {}), "params.scad": "$fa = 15;\n$fs = 2.7;\n// EXPECTED_VOLUME_TOL: 5%\n",
        }, 3),
    ]


def release_dimension_cases():
    args = ("--stl", "part.stl", "--scad", "part.scad")
    points = [
        (0, 0, 0), (10, 0, 0), (10, 10, 0), (0, 10, 0),
        (0, 0, 10), (10, 0, 10), (10, 10, 10), (0, 10, 10),
    ]
    faces = [
        (0, 2, 1), (0, 3, 2), (4, 5, 6), (4, 6, 7),
        (0, 1, 5), (0, 5, 4), (1, 2, 6), (1, 6, 5),
        (2, 3, 7), (2, 7, 6), (3, 0, 4), (3, 4, 7),
    ]
    frames = [
        struct.pack("<12fH", 0, 0, 0, *(coord for index in face for coord in points[index]), 0)
        for face in faces
    ]
    cube = bytes(80) + struct.pack("<I", len(frames)) + b"".join(frames)

    def compare_cube(name, declarations, code):
        return name, args, {"part.stl": cube, "part.scad": declarations + "\ncube(10);\n"}, code

    return [
        compare_cube("dimensions_d9_volume_exact", "// EXPECTED_VOLUME: 10^3", 0),
        compare_cube("dimensions_d9_volume_wrong", "// EXPECTED_VOLUME: 900", 1),
        compare_cube("dimensions_d9_volume_numerical_tolerance",
                     "// EXPECTED_VOLUME: 995\n// EXPECTED_VOLUME_TOL: 1%", 0),
        compare_cube("dimensions_d9_mass_exact", "// EXPECTED_MASS: 1.24 g @ 1.24 g/cm3", 0),
        compare_cube("dimensions_d9_mass_wrong", "// EXPECTED_MASS: 1.10 @ 1.24", 1),
        compare_cube("dimensions_d9_formula_name_rejected", "// EXPECTED_VOLUME: L*W*H", 1),
        compare_cube("dimensions_d9_volume_with_bbox",
                     "// EXPECTED_BBOX: [10, 10, 10]\n// EXPECTED_VOLUME: 900", 1),
    ]


def incident_cases():
    entry = {
        "id": "INC-2026-11-02-01", "date": "2026-11-02", "title": "Ąžuolo detalė",
        "where": "tool", "symptom": "loose", "root_cause": "fit", "fix": "replace",
        "promoted_to_rule": "not yet",
    }
    def database(*entries):
        return {"inc.json": json.dumps({"schema_version": 1, "entries": entries}, ensure_ascii=False)}

    valid = database(entry)
    args = ("--file", "inc.json")
    add = ("add", *args, "--title", " Repair ", "--where", "fixture", "--fix", "done",
           "--symptom", "gap", "--root-cause", "fit")
    return [
        ("incidents_valid", ("check", *args), valid, 0),
        ("incidents_check_positional", ("check", "inc.json"), valid, 0),
        ("incidents_bad_id", ("check", *args), database({**entry, "id": "BAD-ID"}), 1),
        ("incidents_duplicates", ("check", *args), database(entry, entry), 1),
        ("incidents_empty", ("check", *args), database(), 1),
        ("incidents_missing_file", ("check", *args), {}, 1),
        ("incidents_date_filter", ("list", "--date", "2026-11-01", *args), valid, 0),
        ("incidents_text", ("search", "ĄŽUOLO", *args), valid, 0),
        ("incidents_json", ("search", "ąžuolo", "--json", *args), valid, 0),
        ("incidents_show", ("show", entry["id"], *args), valid, 0),
        ("incidents_unknown", ("show", "not-found", *args), valid, 1),
        ("incidents_append", (*add, "--date", entry["date"], "--promoted-to-rule", "",
                                "--details", " pastaba "), valid, 0),
        ("incidents_reject_date", (*add, "--date", "bad-date"), valid, 2),
    ]


def dimensions_cases():
    args = ("--stl", "part.stl", "--scad", "part.scad")

    def case(name, scad, maximum, exit_code, extras=()):
        x, y, z = maximum
        face = f"facet normal 0 0 0\nouter loop\nvertex 0 0 0\nvertex {x} 0 {z}\nvertex 0 {y} 0\n"
        model = "solid part\n" + face + "endloop\nendfacet\nendsolid part\n"
        return name, (*args, *extras), {"part.stl": model, "part.scad": scad}, exit_code

    expected = "// EXPECTED_BBOX: [40, 20, 10]\n"
    return [
        case("dimensions_exact", expected, (40, 20, 10), 0),
        case("dimensions_wrong", expected, (43, 20, 10), 1),
        case("dimensions_opt_in", "cube(10);", (40, 20, 10), 0),
        case("dimensions_malformed", "// EXPECTED_BBOX: [L, W, H]", (40, 20, 10), 1),
        case("dimensions_user_flat", expected, (40.25, 20, 10), 0, ("--abs-tol", "0.3")),
        case("dimensions_declared_strict", expected + "// EXPECTED_BBOX_TOL: 0.02\n", (39.9, 20, 10), 1),
        ("dimensions_missing_mesh", args, {"part.scad": expected}, 4),
    ]


def topology_cases():
    args = ("--stl", "model.stl", "--scad", "model.scad")
    points = [(0, 0, 0), (4, 0, 0), (0, 4, 0), (0, 0, 4)]
    faces = [(0, 2, 1), (3, 0, 1), (3, 1, 2), (3, 2, 0)]

    def mesh(triangles):
        records = [
            struct.pack("<12fH", 0, 0, 0, *(coord for i in triangle for coord in points[i]), 0)
            for triangle in triangles
        ]
        return bytes(80) + struct.pack("<I", len(records)) + b"".join(records)

    def case(name, declaration, stl, exit_code):
        return name, args, {"model.stl": stl, "model.scad": declaration + "\n"}, exit_code

    zero = "// EXPECTED_THROUGH_HOLES: 000"
    return [
        case("topology_zero", zero, mesh(faces), 0),
        case("topology_hole_absent", "// EXPECTED_THROUGH_HOLES: 1", mesh(faces), 3),
        case("topology_open", zero, mesh(faces[:-1]), 3),
        case("topology_empty", zero, mesh([]), 3),
        case("topology_missing_marker", "cube(10);", mesh(faces), 0),
        case("topology_malformed", "// EXPECTED_THROUGH_HOLES: N", mesh(faces), 3),
        ("topology_missing_mesh", args, {"model.scad": zero}, 4),
    ]


def connectivity_cases():
    args = ("--stl", "model.stl", "--scad", "model.scad")
    tetra = [(0, 0, 0), (4, 0, 0), (0, 4, 0), (0, 0, 4)]
    faces = [(0, 2, 1), (3, 0, 1), (3, 1, 2), (3, 2, 0)]

    def mesh(points, triangles):
        records = [
            struct.pack("<12fH", 0, 0, 0,
                        *(coord for index in triangle for coord in points[index]), 0)
            for triangle in triangles
        ]
        return bytes(80) + struct.pack("<I", len(records)) + b"".join(records)

    single = mesh(tetra, faces)
    separated_points = tetra + [(x + 12, y, z) for x, y, z in tetra]
    separated_faces = faces + [tuple(index + 4 for index in triangle) for triangle in faces]
    separated = mesh(separated_points, separated_faces)
    return [
        ("connectivity_single", args,
         {"model.stl": single, "model.scad": "cube(4);\n"}, 0),
        ("connectivity_disconnected", args,
         {"model.stl": separated, "model.scad": "cube(4);\n"}, 1),
        ("connectivity_declared_bodies", args,
         {"model.stl": separated, "model.scad": "// EXPECTED_BODIES: 2\n"}, 0),
        ("connectivity_missing_stl", args,
         {"model.scad": "cube(4);\n"}, 4),
    ]


def proportions_cases():
    args = ("--scad", "model.scad", "--stl", "model.stl")
    bar = (SKILL / "tests/fixtures/p27_strength/s1/bar.stl").read_bytes()

    def case(name, declaration, exit_code):
        return name, args, {"model.stl": bar, "model.scad": declaration + "\n"}, exit_code

    return [
        case("proportions_bbox", "// PROPORTION: x/y = 2.5 +- 0.01", 0),
        case("proportions_section", "// PROPORTION: w_y@0.5/y = 1 ± 0.01", 0),
        case("proportions_wrong", "// PROPORTION: w_x@0.5/x = 0.7 +- 0.01", 3),
        case("proportions_invalid", "// PROPORTION: width/height = N", 3),
        case("proportions_opt_in", "cube(2);", 0),
        ("proportions_missing_source", args, {"model.stl": bar}, 4),
    ]


def sensitivity_cases():
    args = ("--scad", "part.scad", "--stl", "part.stl")
    original = (SKILL / "tests/fixtures/p27_motion/arm.stl").read_bytes()
    body = "length = 40;\n"
    marker = "// SENSITIVE_TO: length\n"

    def case(name, source, code):
        return name, args, {"part.stl": original, "part.scad": source}, code

    return [
        case("sensitivity_follows_parameter", marker + body + "cube([length, 4, 4]);", 0),
        case("sensitivity_detects_literal", marker + body + "cube([40, 4, 4]);", 3),
        case("sensitivity_missing_parameter", marker + "cube([40, 4, 4]);", 3),
        case("sensitivity_bad_marker", "// SENSITIVE_TO: 123\ncube([40, 4, 4]);", 3),
        case("sensitivity_opt_in", "cube([40, 4, 4]);", 0),
        ("sensitivity_missing_source", args, {"part.stl": original}, 4),
    ]


def silhouette_cases():
    from PIL import Image, ImageDraw

    args = ("--scad", "model.scad", "--stl", "model.stl")
    bar = (SKILL / "tests/fixtures/p27_strength/s1/bar.stl").read_bytes()
    square = Image.new("L", (32, 32), 0)
    triangle = Image.new("L", (32, 32), 255)
    ImageDraw.Draw(triangle).polygon([(0, 31), (31, 31), (15, 0)], fill=0)
    alpha = Image.new("RGBA", (32, 32), (255, 255, 255, 0))
    ImageDraw.Draw(alpha).rectangle((4, 5, 24, 19), fill=(255, 255, 255, 255))

    def case(name, image, declaration, code):
        png = BytesIO()
        image.save(png, format="PNG")
        files = {"model.stl": bar, "model.scad": declaration + "\n", "ref.png": png.getvalue()}
        return name, args, files, code

    front = "// SILHOUETTE: front ref.png >= 0.9"
    return [
        case("silhouette_solid_rectangle", square, front, 0),
        case("silhouette_wrong_outline", triangle, front, 3),
        case("silhouette_alpha_shape", alpha, "// SILHOUETTE: top ref.png >= 1", 0),
        case("silhouette_blank_image", Image.new("L", (4, 4), 255), front, 3),
        case("silhouette_opt_in", square, "cube(10);", 0),
        ("silhouette_missing_source", args, {"model.stl": bar}, 4),
    ]


def bore_reachability_cases():
    open_scad = """$fa=2; $fs=0.3;
difference() {
    cube([20,20,30]);
    translate([10,10,10]) rotate([0,90,0]) cylinder(d=8,h=60,center=true);
}
"""
    sealed_scad = """$fa=2; $fs=0.3;
difference() {
    cube([20,20,30]);
    translate([14,10,10]) rotate([0,90,0]) cylinder(d=8,h=20,center=true);
}
"""
    skin_scad = """difference() {
    cube([20,20,20]);
    translate([-1,10,10]) rotate([0,90,0]) cylinder(d=8,h=11.02,$fn=64);
    translate([10.22,10,10]) rotate([0,90,0]) cylinder(d=8,h=11,$fn=64);
}
"""
    pin_scad = """difference() {
    cube([20,20,20]);
    translate([-1,10,10]) rotate([0,90,0]) cylinder(d=1,h=22,$fn=24);
}
"""
    open_diameter_scad = """difference() {
    cube([20,20,20]);
    translate([-1,10,10]) rotate([0,90,0]) cylinder(d=8/cos(180/64),h=22,$fn=64);
}
"""
    entry = '{"name":"bearing_tower_bore","part":"part","start":[-40,10,10],"end":[10,10,10],"step_mm":0.5}'
    triangle = b"solid open\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 1 0 0\nvertex 0 1 0\nendloop\nendfacet\nendsolid open\n"
    with tempfile.TemporaryDirectory(prefix="scad-bore-reachability-") as temp:
        root = Path(temp)
        rendered = {}
        for name, source in (
            ("open", open_scad),
            ("sealed", sealed_scad),
            ("skin", skin_scad),
            ("pin", pin_scad),
            ("open_diameter", open_diameter_scad),
        ):
            scad = root / f"{name}.scad"
            stl = root / f"{name}.stl"
            scad.write_text(source, encoding="utf-8")
            subprocess.run(
                ["openscad", "--backend=Manifold", "--render", "-o", str(stl), str(scad)],
                check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=120
            )
            rendered[name] = stl.read_bytes()
    base_bore = {"name": "bearing_tower_bore", "part": "part",
                 "start": [-5,10,10], "end": [18,10,10]}
    with_diameter = {**base_bore, "diameter": 8}
    return [
        ("bore_open_pass", ("--bores", "bores.json", "part.stl"),
         {"bores.json": f"[{entry}]", "part.stl": rendered["open"]}, 0),
        ("bore_sealed_fail", ("--bores", "bores.json", "part.stl"),
         {"bores.json": f"[{entry}]", "part.stl": rendered["sealed"]}, 3),
        ("bore_json_wrapper_pass", ("--bores", "bores.json", "part.stl"),
         {"bores.json": f'{{"bores":[{entry}]}}', "part.stl": rendered["open"]}, 0),
        ("bore_unmatched_part", ("--bores", "bores.json", "part.stl"),
         {"bores.json": '[{"name":"x","part":"other","start":[0,0,0],"end":[1,1,1]}]',
          "part.stl": rendered["open"]}, 4),
        ("bore_empty_list", ("--bores", "bores.json", "part.stl"),
         {"bores.json": "[]", "part.stl": rendered["open"]}, 4),
        ("bore_invalid_wrapper", ("--bores", "bores.json", "part.stl"),
         {"bores.json": '{"bores":{}}', "part.stl": rendered["open"]}, 4),
        ("bore_missing_fields", ("--bores", "bores.json", "part.stl"),
         {"bores.json": '[{"name":"x"}]', "part.stl": rendered["open"]}, 4),
        ("bore_invalid_json", ("--bores", "bores.json", "part.stl"),
         {"bores.json": "not-json", "part.stl": rendered["open"]}, 4),
        ("bore_missing_bores_file", ("--bores", "missing.json", "part.stl"),
         {"part.stl": rendered["open"]}, 4),
        ("bore_non_watertight", ("--bores", "bores.json", "part.stl"),
         {"bores.json": f"[{entry}]", "part.stl": triangle}, 4),
        ("bore_near_boundary_inside", ("--bores", "bores.json", "part.stl"),
         {"bores.json": '[{"name":"near","part":"part","start":[3.9999,10,10],"end":[3.9999,10,10]}]',
          "part.stl": rendered["sealed"]}, 3),
        ("bore_near_boundary_outside", ("--bores", "bores.json", "part.stl"),
         {"bores.json": '[{"name":"near","part":"part","start":[4.0001,10,10],"end":[4.0001,10,10]}]',
          "part.stl": rendered["sealed"]}, 0),
        ("bore_missing_stls", ("--bores", "bores.json"),
         {"bores.json": f"[{entry}]"}, 4),
        ("bore_skin_raycast_fail", ("--bores", "bores.json", "part.stl"),
         {"bores.json": f"[{json.dumps(base_bore)}]", "part.stl": rendered["skin"]}, 3),
        ("bore_pinhole_diameter_fail", ("--bores", "bores.json", "part.stl"),
         {"bores.json": f"[{json.dumps(with_diameter)}]", "part.stl": rendered["pin"]}, 3),
        ("bore_open_diameter_pass", ("--bores", "bores.json", "part.stl"),
         {"bores.json": f"[{json.dumps(with_diameter)}]", "part.stl": rendered["open_diameter"]}, 0),
        ("bore_pinhole_centerline_only_note", ("--bores", "bores.json", "part.stl"),
         {"bores.json": f"[{json.dumps(base_bore)}]", "part.stl": rendered["pin"]}, 0),
        ("bore_part_name_exact", ("--bores", "bores.json", "part_extra.stl"),
         {"bores.json": f"[{json.dumps(base_bore)}]", "part_extra.stl": rendered["open"]}, 4),
        ("bore_part_name_case_insensitive", ("--bores", "bores.json", "part.stl"),
         {"bores.json": f"[{json.dumps({**base_bore, 'part': 'PART'})}]", "part.stl": rendered["open"]}, 0),
    ]


def attachment_cases(release=False):
    mesh = (SKILL / "tests/fixtures/p27_motion/arm.stl").read_bytes()
    args = ("--attachments", "attachments.json", "arm.stl")
    entry = {"name": "post", "part": "arm", "at": [25, 0, 0]}

    def case(name, declaration, expected, inputs=None, args_=args):
        files = {"arm.stl": mesh, "attachments.json": json.dumps(declaration)}
        if inputs:
            files.update(inputs)
        return name, args_, files, expected

    inside_result = 3 if release else 0
    return [
        case("attachment_material", [entry], inside_result),
        case("attachment_ring_present", [{**entry, "min_material_mm": 2}], inside_result),
        case("attachment_ring_thin", [{**entry, "min_material_mm": 20}], 3),
        case("attachment_missing_material", [{**entry, "at": [25, 0, 8]}], 3),
        case("attachment_missing_part", [{**entry, "part": "absent"}], 4),
        case("attachment_ambiguous_part", [entry], 3 if release else 4, {"arm_2.stl": mesh}, (*args, "arm_2.stl")),
        case("attachment_missing_point", [{"name": "post", "part": "arm"}], 4),
    ]


def subfeature_overlap_cases():
    mesh = (SKILL / "tests/fixtures/p27_motion/arm.stl").read_bytes()
    other = (SKILL / "tests/fixtures/p27_strength/s1/bar.stl").read_bytes()
    pair = ("left.stl", "right.stl")
    overlap = {pair[0]: mesh, pair[1]: mesh}
    no_volume = "solid nonvolume\nvertex 0 0 0\nvertex 1 0 0\nvertex 0 1 0\nendsolid nonvolume\n"
    return [
        ("subfeature_effective_overlap", pair, overlap, 3),
        ("subfeature_threshold", ("--max-overlap-mm3", "640", *pair), overlap, 0),
        ("subfeature_declared", ("--exempt", "exempt.json", *pair), {
            **overlap, "exempt.json": '{"exempt": [{"pair":["LEFT", "right"],"reason":"declared join"}]}',
        }, 0),
        ("subfeature_bad_exemptions", ("--exempt", "exempt.json", *pair),
         {**overlap, "exempt.json": '{"exempt": "bad"}'}, 4),
        ("subfeature_degraded", pair, {pair[0]: other, pair[1]: no_volume}, 2),
        ("subfeature_single_input", pair[:1], overlap, 4),
    ]


def strength_cases():
    fixtures = SKILL / "tests/fixtures/p27_strength"
    bar = (fixtures / "s1/bar.stl").read_bytes()
    fasteners = (fixtures / "s2/fasteners.json").read_bytes()
    return [
        ("strength_none", (), {}, 2),
        ("strength_missing_mesh", (), {"loads.json": (fixtures / "s1/z.json").read_bytes()}, 3),
        ("strength_flex_along_z", (), {
            "loads.json": (fixtures / "s1/z.json").read_bytes(), "build/positioned/bar.stl": bar,
        }, 3),
        ("strength_flex_along_y", (), {
            "loads.json": (fixtures / "s1/y.json").read_bytes(), "build/positioned/bar.stl": bar,
        }, 0),
        ("strength_flex_oblique", (), {
            "loads.json": (fixtures / "s1/yz.json").read_bytes(), "build/positioned/bar.stl": bar,
        }, 3),
        ("strength_insert_too_shallow", (), {
            "fasteners.json": fasteners, "build/positioned/blk.stl": (fixtures / "s2/blk_655.stl").read_bytes(),
        }, 3),
        ("strength_insert_deep_enough", (), {
            "fasteners.json": fasteners, "build/positioned/blk.stl": (fixtures / "s2/blk_670.stl").read_bytes(),
        }, 0),
    ]


def relations_cases():
    args = ("--project-dir", ".")
    fixture = SKILL / "tests/fixtures/relations_declared"
    with tempfile.TemporaryDirectory(prefix="scad-relations-fixture-") as directory:
        root = Path(directory)
        subprocess.run([sys.executable, str(fixture / "make_meshes.py"), directory],
                       check=True, timeout=120)
        positioned = {f"build/positioned/{mesh.name}": mesh.read_bytes() for mesh in sorted(root.glob("*.stl"))}

    def relation(kind, left, right, **options):
        return {"type": kind, "parts": [left, right], **options}

    z_faces = {"normals": [[0, 0, 1], [0, 0, 1]]}
    z_axis = {"axis": [0, 0, 1]}
    x_plane = {"plane": {"point": [0, 0, 0], "normal": [1, 0, 0]}}
    measured = [
        relation("coplanar", "base", "lid_ok", **z_faces),
        relation("coplanar", "base", "lid_proud", **z_faces),
        relation("coaxial", "plate", "peg_ok", **z_axis),
        relation("coaxial", "plate", "peg_off", **z_axis),
        relation("coaxial", "plate", "peg_tilt", **z_axis),
        relation("coaxial", "plate2", "peg2", near=[185, 0, 5], **z_axis),
        relation("perpendicular", "wall", "bracket_ok"),
        relation("perpendicular", "wall", "bracket_tilt"),
        relation("parallel", "base", "bracket_ok"),
        relation("parallel", "base", "bracket_tilt", angle_deg=1),
        relation("symmetric", "arm_r", "arm_l", **x_plane),
        relation("symmetric", "arm_r", "arm_bad", **x_plane),
    ]

    def case(name, relations, code):
        source = json.dumps({"relations": relations})
        return name, args, {**positioned, "relations.json": source}, code

    return [
        ("relations_missing", args, {}, 2),
        ("relations_empty", args, {"relations.json": "{}"}, 2),
        case("relations_twelve_measurements", measured, 3),
        case("relations_coplanar", measured[:1], 0),
        case("relations_missing_part", [relation("parallel", "base", "nosuch")], 4),
        case("relations_ambiguous_faces", [relation("parallel", "base", "cube")], 4),
        case("relations_multiple_cylinders", [relation("coaxial", "plate2", "peg2", **z_axis)], 4),
        case("relations_missing_mirror_plane", [relation("symmetric", "arm_r", "arm_l")], 4),
    ]


def release_subfeature_cases():
    shape = (SKILL / "tests/fixtures/p27_motion/arm.stl").read_bytes()
    left, right = "motor_tower__cradle.stl", "host__boss.stl"
    meshes = {left: shape, right: shape}
    args = ("--exempt", "exempt.json", left, right)
    return [
        ("subfeature_prefix_not_exempt", args, {**meshes, "exempt.json": '[{"pair":["tower","boss"]}]'}, 3),
        ("subfeature_exact_exemption", args, {**meshes, "exempt.json": '[{"pair":["cradle","boss"]}]'}, 0),
    ]


def fits_cases(*, reject_solid=False):
    fixture = SKILL / "tests/fixtures/fits/make_stls.py"
    seat_fixture = SKILL / "tests/fixtures/fits_seat_depth/make.py"
    args = ("--project-dir", ".", "--positioned", "build/positioned")

    def generated(*shape_args):
        with tempfile.TemporaryDirectory(prefix="f3-fits-") as directory:
            root = Path(directory)
            output = root / "build/positioned"
            output.mkdir(parents=True)
            source = seat_fixture if shape_args[0] == "seat" else fixture
            values = [str(value) for value in shape_args]
            call = ([sys.executable, str(source), str(output), *values[1:]]
                    if values[0] == "seat" else
                    [sys.executable, str(source), str(output), *values])
            subprocess.run(call, check=True, timeout=90, capture_output=True)
            return {f"build/positioned/{path.name}": path.read_bytes()
                    for path in output.glob("*.stl")}

    def pair_fit(shape, declaration, exit_code, name):
        files = generated(*shape)
        files["joints.json"] = json.dumps({"contacts": [{
            "pair": ["peg", "plate"], "fit": {"peg": "peg", "hole": "plate", **declaration},
        }]})
        return name, args, files, exit_code

    near_files = generated("near", "0.2")
    declared_near = {**near_files, "joints.json": json.dumps({"contacts": [{"pair": ["blk_b", "blk_a"]}]})}
    missing = generated(10.0, 10.2)
    missing["joints.json"] = json.dumps({"contacts": [{"pair": ["peg", "plate"], "fit": {
        "peg": "peg", "hole": "missing", "clearance_mm": 0.2,
    }}]})
    unreachable = generated(10.0, 10.2)
    unreachable["joints.json"] = json.dumps({"contacts": [{"pair": ["peg", "plate"], "fit": {
        "peg": "peg", "hole": "plate", "clearance_mm": 0.2,
        "axis": [0, 0, 1], "at": [0, 0, 30],
    }}]})
    seat = generated("seat", "5")
    seat["joints.json"] = json.dumps({"contacts": [{"pair": ["bearing", "housing"], "fit": {
        "peg": "bearing", "hole": "housing", "clearance_mm": 0.02,
        "axis": [0, 0, 1], "at": [0, 0, 9.5], "seat_depth_mm": 7,
    }}]})
    cases = [
        pair_fit((10.0, 10.2), {"clearance_mm": 0.2}, 0, "fits_clearance_pass"),
        pair_fit((10.0, 9.9), {"clearance_mm": 0.2}, 3, "fits_clearance_fail"),
        pair_fit((9.99, 10.01), {"iso286": "H7/g6", "nominal_mm": 10}, 0, "fits_iso_pass"),
        pair_fit((9.99, 10.05), {"iso286": "H7/g6", "nominal_mm": 10}, 3, "fits_iso_hole_fail"),
        pair_fit((9.97, 10.01), {"iso286": "H7/g6", "nominal_mm": 10}, 3, "fits_iso_peg_fail"),
        ("fits_near_warn", args, near_files, 0),
        ("fits_near_strict", args + ("--strict",), near_files, 3),
        ("fits_declared_near_pair", args + ("--strict",), declared_near, 0),
        ("fits_no_positioned", args, {}, 0),
        ("fits_unknown_part", args, missing, 4),
        ("fits_seat_depth_fail", args, seat, 3),
        ("fits_unreachable_section", args, unreachable, 3),
    ]
    if reject_solid:
        cases.append(pair_fit((10.0, 10.2, "solid"), {"clearance_mm": 0.2}, 3, "fits_solid_hole_fail"))
    return cases


def assembly_sequence_cases():
    args = ("--positioned", "positioned")
    maker = SKILL / "tests/fixtures/assembly_sequence/make_stls.py"

    def meshes(case):
        with tempfile.TemporaryDirectory(prefix="f4-assembly-sequence-") as directory:
            output = Path(directory)
            subprocess.run([sys.executable, str(maker), str(output), case],
                           check=True, timeout=60, capture_output=True)
            return {f"positioned/{path.name}": path.read_bytes() for path in output.glob("*.stl")}

    open_parts = meshes("open")
    closed = meshes("closed")
    press = meshes("press")

    def declare(files, entries):
        return {**files, "assembly.json": json.dumps(entries)}

    return [
        ("assembly_missing", args, {}, 0),
        ("assembly_open", args, open_parts, 0),
        ("assembly_closed", args, closed, 3),
        ("assembly_excepted", args, declare(closed, {"inserted_before": [
            {"part": "PIN", "reason": "moulded in"},
        ]}), 0),
        ("assembly_slide", args, meshes("slide"), 0),
        ("assembly_press_unverified", args, press, 2),
        ("assembly_press_declared", args, declare(press, {"press_fit": [
            {"pair": ["block", "pin"], "direction": [0, 0, 1], "reason": "interference fit"},
        ]}), 0),
        ("assembly_all_excepted", args, declare(press, {"flex": [
            {"part": "block"}, {"part": "pin"},
        ]}), 0),
        ("assembly_unknown_part", args, declare(closed, {"flex": [{"part": "gone"}]}), 4),
        ("assembly_timeout", args + ("--time-budget", "-1"), open_parts, 2),
        ("assembly_thinwall", args, meshes("thinwall"), 3),
    ]


def metal_strength_cases():
    import re
    from string import Template

    fixture = SKILL / "tests/fixtures/metal_fatigue_bolt_weld/run_test.sh"
    text = fixture.read_text(encoding="utf-8")
    fields = dict(re.findall(r"^([SBWT]+)='([^\n]*)'$", text, re.MULTILINE))
    content = text.split('cat > "$t/metal_loads.json" <<J\n', 1)[1].split("\nJ\n", 1)[0]
    cases = json.loads(Template(content).substitute(fields))["cases"]
    by_name = {case["name"]: case for case in cases}

    def case(label, data, expected, args=(), filename="metal_loads.json"):
        return label, args, {filename: json.dumps(data)}, expected

    def change(name, *, remove=None, **edits):
        data = {**by_name[name], **edits}
        if remove:
            del data[remove]
        return {"cases": [data]}

    return [
        ("metal_missing", (), {}, 2),
        case("metal_empty", {"cases": []}, 2),
        case("metal_all_loads", {"cases": cases}, 3),
        case("metal_gerber_pass", change("shaft_gerber"), 0),
        case("metal_bolt_pass", change("bolt_ok"), 0),
        case("metal_overloaded_weld", change("weld_fail"), 3),
        case("metal_no_sut", change("shaft_ok", remove="Sut_mpa"), 4),
        case("metal_al_no_cycles", change("al_bracket", remove="cycles"), 4),
        case("metal_bad_class", change("bolt_ok", property_class="7.7"), 4),
        case("metal_no_allow", change("weld_ok", remove="electrode"), 4),
        case("metal_wrong_type", change("weld_ok", type="wrong"), 4),
        case("metal_custom_path", change("weld_ok"), 0, ("--loads", "loads.json"), "loads.json"),
    ]


def printability_cases():
    with tempfile.TemporaryDirectory(prefix="scad-printability-") as temp:
        root = Path(temp)
        meshes = {}
        for name in ("printability_overhang_fail", "printability_wall_fail"):
            output = root / f"{name}.stl"
            source = SKILL / "tests/fixtures" / name / "part.scad"
            subprocess.run(["openscad", "--backend=Manifold", "--render", "-o", str(output), str(source)],
                           check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=120)
            meshes[name] = output.read_bytes()
    return [
        ("printability_overhang_fail", ("--stl", "part.stl"), {"part.stl": meshes["printability_overhang_fail"]}, 3),
        ("printability_wall_fail", ("--stl", "part.stl"), {"part.stl": meshes["printability_wall_fail"]}, 3),
    ]


def release_strength_cases():
    import trimesh

    base = SKILL / "tests/fixtures"
    formulas = base / "strength_formulas"
    with tempfile.TemporaryDirectory(prefix="f4-strength-") as directory:
        output = Path(directory) / "positioned"
        subprocess.run([sys.executable, str(formulas / "make_stls.py"), str(output)],
                       check=True, timeout=60, capture_output=True)
        meshes = {f"build/positioned/{p.name}": p.read_bytes() for p in output.glob("*.stl")}
    script = (base / "strength_shaft_spring/run_test.sh").read_text(encoding="utf-8")
    shaft_spring = json.loads(script.split("<<'J'\n", 1)[1].split("\nJ\n", 1)[0])["cases"]

    def case(name, entries, expect, files=None):
        return name, (), {**(files or {}), "loads.json": json.dumps({"cases": entries})}, expect

    snap = {"type": "snap", "name": "latch", "thickness_mm": 1.5, "width_mm": 5,
            "deflection_mm": 1.2, "E_mpa": 2000, "length_mm": 13.5, "max_strain": 0.017}
    col = {"type": "column", "part": "strut", "from": [0, 0, 0], "to": [0, 0, 120],
           "force_N": 150, "K": 1, "E_mpa": 3500, "material": "PLA Basic", "safety": 1}
    heat = {"type": "thermal", "material": "PLA Basic", "env_temp_c": 50}
    tall = trimesh.creation.box(bounds=[[-2, -4, 0], [2, 4, 120]])
    short = trimesh.creation.box(bounds=[[-2, -2, 0], [2, 2, 20]])
    return [
        ("strength_formulas", (), {**meshes, "loads.json": (formulas / "loads.json").read_bytes()}, 3),
        case("strength_shaft_spring", shaft_spring, 3),
        case("strength_invalid_hollow_shaft", [{**shaft_spring[0], "id_mm": 10}], 4),
        case("strength_coil_bind", [shaft_spring[-1]], 3),
        case("strength_no_spring_datasheet", [{k: v for k, v in shaft_spring[-3].items() if k != "max_shear_mpa"}], 0),
        case("strength_snap_layers", [snap, {**snap, "name": "vertical", "beam_axis": [0, 0, 1]}], 3),
        case("strength_snap_mate", [{**snap, "friction": 0.3, "lead_angle_deg": 30, "max_mate_force_N": 2}], 3),
        case("strength_column_euler", [col], 3,
             {"build/positioned/strut.stl": tall.export(file_type="stl")}),
        case("strength_column_johnson", [{**col, "to": [0, 0, 20], "force_N": 400}], 0,
             {"build/positioned/strut.stl": short.export(file_type="stl")}),
        case("strength_column_gap", [col], 3,
             {"build/positioned/strut.stl": short.export(file_type="stl")}),
        case("strength_hdt_margin", [heat, {**heat, "margin_c": 10}], 3),
        case("strength_negative_margin", [{**heat, "margin_c": -1}], 4),
        case("strength_invalid_case_kind", [{"type": "none"}], 4),
        case("strength_missing_spring_field", [{"type": "spring"}], 4),
    ]


CHECKERS = {
    "check_printability": ("F4", "check-printability", printability_cases),
    "check_metal_strength": ("F4", "check-metal-strength", metal_strength_cases),
    "check_assembly_sequence": ("F4", "check-assembly-sequence", assembly_sequence_cases),
    "check_fits": ("F3", "check-fits", fits_cases),
    "check_relations": ("F3", "check-relations", relations_cases),
    "check_strength": ("F3", "check-strength", strength_cases),
    "check_subfeature_overlap": ("F3", "check-subfeature-overlap", subfeature_overlap_cases),
    "check_attachment": ("F3", "check-attachment", attachment_cases),
    "check_bore_reachability": ("F3", "check-bore-reachability", bore_reachability_cases),
    "check_silhouette": ("F2", "check-silhouette", silhouette_cases),
    "check_collisions": ("F3", "check-collisions", collisions_cases),
    "check_sensitivity": ("F2", "check-sensitivity", sensitivity_cases),
    "check_proportions": ("F2", "check-proportions", proportions_cases),
    "check_connectivity": ("F2", "check-connectivity", connectivity_cases),
    "check_topology": ("F2", "check-topology", topology_cases),
    "check_dimensions": ("F2", "check-dimensions", dimensions_cases),
    "incidents": ("F1", "incidents", incident_cases),
    "stl_extent": ("F2", "stl-extent", extent_cases),
    "check_features": ("F2", "check-features", features_cases),
    "check_service_envelope": ("F1", "check-service-envelope", envelope_cases),
    "check_joint_graph": ("F1", "check-joint-graph", joint_graph_cases),
    "check_param_context": ("F1", "check-param-context", parameter_cases),
    "check_plan": ("F1", "check-plan", plan_cases),
    "check_rules": ("F1", "check-rules", rules_cases),
    "check_scad_lint": ("F1", "check-scad-lint", scad_lint_cases),
    "acceptance": ("F1", "acceptance", acceptance_cases),
    "bore_candidates": ("F1", "bore-candidates", bore_candidate_cases),
    "check_assumptions": ("F1", "check-assumptions", assumptions_cases),
    "check_dependencies": ("F1", "check-dependencies", dependency_cases),
    "check_intake": ("F1", "check-intake", intake_cases),
    "check_limits": ("F1", "check-limits", limit_cases),
    "check_margin_provenance": ("F1", "check-margin-provenance", margin_cases),
    "check_stackup": ("F1", "check-stackup", stackup_cases),
    "validation_log": ("F1", "validation-log", validation_log_cases),
    "env_gate": ("F1", "env-gate", env_gate_cases),
}

CHECKER_ORACLE_CONTRACTS = {
    checker: SKILL / "contract/upstream/d9bb7cc"
    for checker in (
        "check_assumptions", "check_dimensions", "check_intake", "check_joint_graph", "check_limits",
        "check_margin_provenance", "check_param_context", "check_plan", "check_rules",
        "check_scad_lint", "check_service_envelope", "check_stackup", "check_connectivity",
        "check_features", "check_proportions", "check_sensitivity", "check_silhouette",
        "check_topology", "check_relations", "check_bore_reachability", "check_collisions",
        "check_attachment", "check_subfeature_overlap", "check_fits", "check_assembly_sequence", "check_metal_strength", "check_strength",
    )
}


def rust_identity(binary):
    binary = binary.expanduser().resolve(strict=True)
    with binary.open("rb") as stream:
        header = stream.read(4)
        native = header in NATIVE_HEADERS
        if header.startswith(b"MZ"):
            stream.seek(0x3C)
            offset = stream.read(4)
            if len(offset) == 4:
                stream.seek(int.from_bytes(offset, "little"))
                native = stream.read(4) == b"PE\0\0"
        if not native:
            raise ValueError(f"expected a compiled Rust executable, got {binary}")
    version = subprocess.check_output([str(binary), "--version"], text=True, timeout=15).strip()
    commands = set(subprocess.check_output([str(binary), "list"], text=True, timeout=15).splitlines())
    if not version.startswith("scad-check ") or not commands - {"list", "version"}:
        raise ValueError(f"{binary} does not identify as scad-check with native commands")
    return binary, version, commands


def rust_command(binary, command):
    binary, version, commands = rust_identity(binary)
    if command not in commands:
        raise ValueError(f"{binary} does not identify as scad-check with {command}")
    return [str(binary), command], version


def python_environment():
    env = os.environ.copy()
    env["SCAD_ENGINE"] = "py"
    env["COLUMNS"] = "80"
    return env


def execute(command, directory, args, files, env, *, timeout=30):
    directory.mkdir()
    for name, text in files.items():
        data = text if isinstance(text, bytes) else text.encode("utf-8")
        path = directory / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(data)
    result = subprocess.run(
        [*command, *args], cwd=directory, env=env, capture_output=True, timeout=timeout,
    )
    # Windows Python writes CRLF to redirected streams while Rust writes LF.
    return result.returncode, result.stdout.replace(b"\r\n", b"\n"), result.stderr.replace(b"\r\n", b"\n")


def display(value):
    return value.decode("utf-8", errors="backslashreplace") if isinstance(value, bytes) else str(value)


def compare(
    oracle, candidate, cases, root, *, stdout_matches=None, json_matches=None,
    log_records=False, project_heading=False, artifacts=(), case_timeout=30,
):
    if not cases:
        raise ValueError("no registered differential cases ran")
    for case_id, args, files, expected_exit in cases:
        left_dir = root / f"{case_id}-oracle"
        right_dir = root / f"{case_id}-candidate"
        extra_env = {"SCAD_MODELER_LOG_DIR": "observed"} if log_records else {}
        left = execute(oracle, left_dir, args, files, {**python_environment(), **extra_env}, timeout=case_timeout)
        if left[0] != expected_exit:
            raise ValueError(f"{case_id}: unexpected oracle exit {left[0]} (expected {expected_exit})")
        right = execute(candidate[0], right_dir, args, files, {**candidate[1], **extra_env}, timeout=case_timeout)
        if project_heading:
            left = (left[0], left[1].replace(f"Project: {left_dir}\n".encode(), b"Project: <fixture>\n", 1), left[2])
            right = (right[0], right[1].replace(f"Project: {right_dir}\n".encode(), b"Project: <fixture>\n", 1), right[2])
        compare_stdout = json_matches if "--json" in args and left[1].strip() else stdout_matches
        for field, a, b in zip(("exit", "stdout", "stderr"), left, right):
            if field == "stdout" and compare_stdout:
                if compare_stdout(a, b):
                    continue
            elif a == b:
                continue
            yield case_id, field, display(a), display(b)
        for artifact in artifacts:
            left_path = left_dir / artifact
            right_path = right_dir / artifact
            expected = left_path.read_bytes() if left_path.is_file() else None
            actual = right_path.read_bytes() if right_path.is_file() else None
            if expected != actual:
                yield case_id, artifact, display(expected), display(actual)
        if log_records:
            artifact = "observed/validation_log.jsonl"
            try:
                expected = validation_log_records(left_dir / artifact)
                if len(expected) != (2 if artifact in files else 1):
                    raise ValueError("expected the oracle to append exactly one record")
            except (OSError, ValueError) as error:
                raise ValueError(f"{case_id}: invalid oracle validation log: {error}") from error
            try:
                actual = validation_log_records(right_dir / artifact)
            except (OSError, ValueError) as error:
                actual = str(error)
            if actual != expected:
                yield case_id, artifact, repr(expected), repr(actual)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    selector = parser.add_mutually_exclusive_group()
    selector.add_argument("checker", nargs="?", choices=CHECKERS)
    selector.add_argument("--all", action="store_true", help="run all registered checkers")
    selector.add_argument("--phase", choices=("F1", "F2", "F3", "F4", "F5"),
                          help="run registered checkers in this migration phase")
    parser.add_argument("--corpus", nargs="*", type=Path, metavar="RECEIPTS",
                        help="validate paired corpus copies, or compare two saved receipt directories")
    parser.add_argument("--corpus-jobs", type=int, choices=range(1, 5), default=2)
    parser.add_argument("--corpus-engine", choices=("rust", "mixed"), default="rust",
                        help="force all native commands, or dispatch only admitted Rust checkers")
    parser.add_argument("--corpus-timeout", type=int, default=1200)
    parser.add_argument("--case-timeout", type=int, default=30, help="seconds allowed per checker invocation")
    parser.add_argument("--py-vs-baseline", action="store_true")
    parser.add_argument("--oracle-contract", type=Path, help="release contract directory containing commit.txt")
    parser.add_argument("--oracle-repo", type=Path, help="Git repository containing the pinned release commit")
    parser.add_argument("--rust-bin", type=Path, default=Path(os.environ.get("SCAD_CHECK_BIN", SKILL / "bin/scad-check")))
    parser.add_argument("--report", type=Path, help="write TSV differences (empty when all match)")
    args = parser.parse_args()

    if args.corpus is not None and len(args.corpus) not in (0, 2):
        parser.error("--corpus takes either no paths or an oracle and candidate receipt directory")
    run_corpus = args.corpus == []
    if args.oracle_contract and not args.oracle_repo:
        parser.error("--oracle-contract requires --oracle-repo")
    if args.oracle_repo and not args.oracle_contract:
        parser.error("--oracle-repo requires --oracle-contract")
    if args.oracle_contract and args.corpus:
        parser.error("release oracle selection requires a live comparison")
    if args.corpus_timeout <= 0:
        parser.error("--corpus-timeout must be positive")
    if args.case_timeout <= 0:
        parser.error("--case-timeout must be positive")
    if args.phase:
        selected = [checker for checker, spec in CHECKERS.items() if spec[0] == args.phase]
        if not selected:
            parser.error(f"no registered checkers in phase {args.phase}")
    elif args.all:
        selected = list(CHECKERS)
    elif args.checker:
        selected = [args.checker]
    elif args.corpus is not None:
        selected = []
    else:
        parser.error("select a checker, --all, --phase or --corpus")

    configured_oracle = os.environ.get("SCAD_ORACLE_REPO")
    default_oracle = Path(configured_oracle) if configured_oracle else None
    count = 0
    differences = []
    try:
        with tempfile.TemporaryDirectory(prefix="scad-diff-") as temp:
            root = Path(temp)
            oracle_cache = {}
            corpus_baseline = None
            corpus_oracle_skill = None
            if run_corpus:
                corpus_contract = args.oracle_contract
                corpus_baseline = baseline_commit(SKILL, corpus_contract)
                if corpus_contract:
                    verify_oracle_environment(SKILL, corpus_contract)
                corpus_root = root / f"oracle-{corpus_baseline[:12]}"
                corpus_root.mkdir()
                corpus_oracle_skill = checkout_oracle(
                    corpus_root, SKILL, corpus_baseline, args.oracle_repo or default_oracle
                )
                oracle_cache[corpus_baseline] = corpus_oracle_skill
            for checker in selected:
                checker_contract = args.oracle_contract or CHECKER_ORACLE_CONTRACTS.get(checker)
                baseline = baseline_commit(SKILL, checker_contract)
                if checker_contract:
                    verify_oracle_environment(SKILL, checker_contract)
                oracle_repo = args.oracle_repo or default_oracle
                if oracle_repo is None and checker_contract:
                    dev_root = os.environ.get("SCAD_DEV_ROOT")
                    mirror = Path(dev_root) / "oracle/openscad-cad-skills.git" if dev_root else None
                    if mirror is not None and mirror.is_dir():
                        oracle_repo = mirror
                if baseline not in oracle_cache:
                    oracle_root = root / f"oracle-{baseline[:12]}"
                    oracle_root.mkdir()
                    oracle_cache[baseline] = checkout_oracle(
                        oracle_root, SKILL, baseline, oracle_repo
                    )
                oracle_skill = oracle_cache[baseline]
                case_root = root / checker
                case_root.mkdir()
                script = oracle_skill / "scripts" / f"{checker}.py"
                oracle = [sys.executable, str(script)]
                _, native_name, case_factory = CHECKERS[checker]
                if args.py_vs_baseline:
                    command = [sys.executable, str(SKILL / "scripts" / (checker + ".py"))]
                    candidate = command, python_environment()
                    version = f"working Python ({command[1]})"
                else:
                    command, version = rust_command(args.rust_bin, native_name)
                    candidate = command, os.environ.copy()
                if checker == "check_attachment":
                    cases = case_factory(release=baseline.startswith(("d9bb7cc", "e32f860")))
                elif checker == "check_fits":
                    cases = case_factory(reject_solid=baseline.startswith("e32f860"))
                else:
                    cases = case_factory()
                if checker == "check_limits" and baseline.startswith("d9bb7cc"):
                    cases.extend(release_limit_cases())
                if checker == "check_dimensions" and baseline.startswith("d9bb7cc"):
                    cases.extend(release_dimension_cases())
                if checker == "check_strength" and baseline.startswith("d9bb7cc"):
                    cases.extend(release_strength_cases())
                if checker == "check_subfeature_overlap" and baseline.startswith("d9bb7cc"):
                    cases.extend(release_subfeature_cases())
                ids = ", ".join(case[0] for case in cases)
                print(f"{checker}: oracle {baseline} ({sys.executable}) vs {version}", file=sys.stderr)
                print(f"{len(cases)} cases: {ids}", file=sys.stderr)
                contract = checker_contract or SKILL / "contract"
                tolerance_file = contract / "numeric_tol.tsv"
                json_matches = partial(json_stdout_matches, tolerance=tolerances(tolerance_file, checker, "json"))
                stdout_matches = None
                if checker == "stl_extent":
                    stdout_matches = partial(extent_stdout_matches, tolerance=tolerances(tolerance_file, checker, "extent"))
                if checker == "env_gate":
                    stdout_matches = env_gate_stdout_matches
                differences.extend(compare(
                    oracle, candidate, cases, case_root,
                    stdout_matches=stdout_matches, json_matches=json_matches,
                    log_records=checker == "validation_log",
                    project_heading=checker == "check_rules",
                    artifacts=("inc.json",) if checker == "incidents" else (),
                    case_timeout=args.case_timeout,
                ))
                count += len(cases)
            if run_corpus:
                if not args.oracle_contract:
                    verify_oracle_environment(SKILL)
                if args.py_vs_baseline:
                    binary, engine, version = None, "py", f"working Python ({sys.executable})"
                else:
                    binary, version, _ = rust_identity(args.rust_bin)
                    engine = "" if args.corpus_engine == "mixed" else "rust"
                    if args.corpus_engine == "mixed":
                        version = f"{version} (mixed dispatcher)"
                print(f"corpus: oracle {corpus_baseline} ({sys.executable}) vs {version}", file=sys.stderr)
                corpus_count, corpus_differences = compare_live(
                    root, corpus_oracle_skill, SKILL, engine, binary, args.corpus_jobs, args.corpus_timeout,
                )
                count += corpus_count
                differences.extend(corpus_differences)
        if args.corpus:
            corpus_count, corpus_differences = compare_corpus(*args.corpus)
            print("Corpus receipt comparison (no validator executed).", file=sys.stderr)
            count += corpus_count
            differences.extend(corpus_differences)
    except (OSError, ValueError, subprocess.SubprocessError) as error:
        print(f"run_diff: {error}", file=sys.stderr)
        return 2

    return report_results(count, differences, args.report)


def report_results(count, differences, path):
    result = io.StringIO()
    if differences:
        writer = csv.writer(result, dialect="excel-tab", lineterminator="\n")
        writer.writerow(("case", "field", "oracle", "candidate"))
        writer.writerows(differences)
    if path is None:
        sys.stdout.write(result.getvalue())
    else:
        path.write_text(result.getvalue(), encoding="utf-8")
    print(f"{count} cases, {len(differences)} differences.", file=sys.stderr)
    return int(bool(differences))


if __name__ == "__main__":
    sys.exit(main())
