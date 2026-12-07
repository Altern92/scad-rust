# Semantic PMI in AP242 STEP

`scad-check pmi <file.stp> [--json]` reads AP242 semantic PMI from Part 21 entities. It reports tolerance types,
magnitudes and units when present, modifiers, datum-system compartment counts and datum letters, datum features,
dimensional sizes and dimensional locations. A dangling reference from a tolerance is a parse failure. A file with no
semantic geometric tolerances is inconclusive; graphic-only PMI is not semantic PMI.

CAx-IF Recommended Practices for Representation and Presentation of PMI (AP242), v4.1, §6.8 Table 12 allows no datum
references for flatness, cylindricity, straightness and circularity. Parallelism, perpendicularity, angularity,
circular/total runout, coaxiality, concentricity and symmetry allow 1–3 references. Position and line/surface profile
allow none or 1–3. A position tolerance without a datum system is reported as a warning. [Source PDF](https://www.mbx-if.org/home/wp-content/uploads/2024/06/rec_pracs_pmi_v41.pdf).

Graphic PMI presentation, tolerance-zone geometry and GVP validation properties are outside this reader's scope; GVP
validation is a later task. The parser does not validate the geometric correctness of the datum attachments or tolerance
zones.
