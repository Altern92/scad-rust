# Mesh behavior contract

This document records the mesh semantics that Rust implementations and tests
must preserve. The native implementation lives in `rust/crates/scad-mesh` and
`rust/crates/scad-checks`; use the relevant `scad-check <subcommand>` for
project-level checks.

| Operation | Required behavior |
|---|---|
| Mesh construction | Reject non-finite coordinates. Preserve indexed vertices and faces unless an operation explicitly compacts or repairs them. |
| Vertex merging | Use the documented coordinate quantization and tolerance in the Rust implementation; do not silently substitute pairwise-distance clustering. Consider only vertices referenced by mesh faces. |
| Point containment | Cull points outside the mesh bounds, use ray parity for closed solids, and treat surface-point results as undefined. Non-watertight meshes must not be reported as verified solids. |
| Surface sampling | Weight triangles by area. A supplied seed must make sampling repeatable within the Rust implementation; cross-language random-number sequences are not part of the contract. |
| Even surface sampling | Use the documented area-based default radius and oversample before removing nearby points. Returning fewer than requested is valid and must be reported. |
| Volume validity | A valid volume is watertight, consistently wound, finite, and has positive volume. |
| Connected components | Split by face adjacency. Preserve the documented component-size and watertight filtering rules; an unqualified split must not imply that every connected face component is returned. |

Keep focused regression cases with the Rust mesh tests whenever one of these
behaviors changes. external package source paths and runtimes are not
part of this repository's contract.
