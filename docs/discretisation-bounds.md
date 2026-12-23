# Discretised checker limits

This note separates a sampling interval from an uncertainty enclosure. A pitch or step is not, on its own, a bound
on a derived distance, thickness, or volume. The code references below point to the implementation that determines
the claim. “Mesh surface” means the supplied STL triangles; it does not bound STL tessellation error against the CAD
design.

## Checkers that sample geometry

### `voxel_audit`

`scad-mesh/src/voxel.rs:81-105,126-233,235-250` constructs cell-centre samples and classifies them using scanline
winding (with a containment fallback). Components are connected by six axis neighbours. Component bounds expand
the centre of each selected voxel by half a pitch in each coordinate. A centre can be as far as `sqrt(3)*pitch/2`
from a cell corner; that is a location/coverage distance, not a component-volume error bound. A derived width using
two independently uncertain surfaces could differ by as much as `sqrt(3)*pitch` under that coverage model, but the
reported axis-run width is not an enclosed continuous width. A gap/cavity with a cross-section narrower than one
pitch can fall between sample columns and disappear; a feature is only guaranteed to contain a grid centre if it
contains a ball of diameter at least `sqrt(3)*pitch` (strictly greater avoids a boundary-only centre).

The audit record in `scad-checks/src/voxel_audit.rs:17-56` uses the proven but deliberately broad interval
`[0, max(sampled estimate, mesh bounding-box volume)]` for total cavity volume and records
`min_detectable_mm = sqrt(3)*pitch` as a sampling caveat. Component widths and bounds remain sampled outputs; their reported values are not continuous
enclosures and must not be used as tolerance proofs. This checker has no pass/fail requirement verdict, so it cannot
certify a requirement below that sampling size.

### `motion_sweep`

`scad-checks/src/motion_sweep.rs:78-122` records finite pose sampling and explicitly says a clash narrower than the
step can occur between poses. The swept interval is angular: surface-location error is zero only at the tested poses
for the supplied triangle meshes; no finite mm bound follows from `step_deg` without a radius and a bound on the
motion path. At radius `r`, adjacent poses are separated by an arc of approximately `r*step_deg*pi/180`; a collision
window narrower than a step may be missed. Thus there is no universal smallest missable feature in mm. Sampled-only
pairs make no continuous-clearance claim. Pairs certified by conservative advancement use the measured mesh
distance and vertex-speed bounds instead (`add_motion_record_scope`, around lines 125-151); unresolved intervals
remain explicitly unresolved. No pitch-derived distance uncertainty is placed in the record.

### `collisions`

`scad-checks/src/collisions.rs:348-380,416-432` queries distance/contact on the input triangle meshes and records a
zero-width proven interval for that mesh query. There is no spatial sample pitch here, so the query's surface and
distance error for the supplied triangles is zero (apart from floating-point implementation details not represented
by this interval). No feature on the mesh is skipped by a voxel grid; features absent from the STL, including ones
smoothed away by upstream tessellation, cannot be detected. The `mesh_resolution_mm` field is currently zero, not a
sampling pitch.

### `printability`

* Wall thickness is measured by inward rays (`thickness` in `scad-checks/src/printability.rs`): one from the centroid
  of every sampled face, and, on a face with an edge longer than the wall limit, one next to each corner and a fixed
  grid of 21 points between them. Two flat faces are closest above a corner of one of them, so a taper is measured at
  its thin end. The extra rays ignore a far face more than 30 degrees off parallel: there the ray measures the
  distance to a sharp edge, which the knife-edge warning covers. The measured thickness has no enclosure. Not seen: a
  thin spot between two edges that cross inside large faces and fall between the grid points. Since 2.0.0
  `--wall-samples` defaults to 0 (every face); a run that sampled only some faces, or whose centroid rays still miss
  after re-casts, is INCONCLUSIVE.
* Maximum thick section tests voxel centres and measures twice the nearest mesh-surface distance at each interior
  centre: `scad-checks/src/printability.rs:650-710`. The pitch starts at `max(limit/20, cbrt(bounding-box volume / 2,000,000))`
  and grows by 3% steps until the grid fits the two-million-centre budget. Distance-to-surface is 1-Lipschitz, so
  moving to the nearest centre (at most `sqrt(3)*pitch/2`) changes the inscribed-ball diameter by at most
  `sqrt(3)*pitch`. The sampled maximum is a lower bound; a solid core thinner than the grid-centre coverage diameter
  `sqrt(3)*pitch` can contain no centre. The gate fails on a sampled value above the limit, passes only when the
  sampled maximum plus `sqrt(3)*pitch` is at or below it, and otherwise returns INCONCLUSIVE (exit 5). Its record
  stores the one-sided proven interval `[sampled maximum, sampled maximum + sqrt(3)*pitch]`.
* Drain-path voxel checks use centre classification and a conservative `2*sqrt(3)*pitch` interval at
  `scad-checks/src/printability.rs:779-880,1490-1537`. The centre coverage error is `sqrt(3)*pitch/2` per surface;
  a two-surface width can therefore move by `sqrt(3)*pitch`. The current two-times wider record is conservative for
  that simple width comparison, but connectivity/topology is not proven by a width bound: a drain route narrower
  than the grid coverage size can be missed or marked undecided. The code records a sampled/inconclusive result for
  undecided routes; a trapped-core failure remains FAIL. Drain requirement decisions below the recorded sampling
  resolution are not a pass claim.
* The in-place gap uses `scad_mesh::query::distance` on each candidate pair of component meshes
  (`sampled_gap`, around lines 607-650). This is the exact minimum separation for the supplied triangle meshes,
  or zero when they intersect; the printed location is found by projecting between the surfaces. A containment check remains for one body inside another. It does not bound any
  difference between the STL and the intended CAD surfaces.
* Overhang uses supplied face normals (`p38_overhang` call around lines 1260-1270), not a voxel pitch. It measures
  the tessellated mesh faces and cannot account for upstream surface tessellation error.

## Names containing `pitch` or `step` that are not uncertainty inputs

### `strength`

`scad-checks/src/strength.rs:197-214` advances a formula-driven search in fixed 0.25 mm increments for a candidate
thread engagement geometry. The step selects candidate positions; it is not reported as uncertainty and does not
bound the analytic strength formula. Surface-location error and a smallest feature missed are therefore not
defined by this step. The separate `pitch_mm` values are thread pitches, physical input parameters, not sampling.

### `scad_lint`

`scad-checks/src/scad_lint.rs:145-155` uses “pitch” in the EIA-310 hole-spacing rule text and pattern. It performs
source-text linting; there are no sampled surfaces, distance uncertainties, or missed geometric features.

### `check_limits`

`scad-checks/src/check_limits.rs:350-365,414-430` includes `pitch_mm` and motion `step_deg` in approved input
declarations. It protects parameter values; it does not convert them into a measured uncertainty. For actual
geometric sweep limitations, see `motion_sweep` above.

### `margin_provenance`

`scad-checks/src/margin_provenance.rs:15-20` recognizes variable names ending in `_pitch` while tracing source
assertions and margin use. It parses declarations and does not discretise or measure geometry, so there is no
surface-location, distance/thickness error, or feature detection size.

### `fasteners`

The `pitch(f)` calls at `scad-checks/src/fasteners.rs:314-360,459` read physical thread pitch for fastener geometry.
The only record interval in this checker (`57-90,583-662`) is a separate empirical facet-deviation volume allowance
for blocked access. It is not derived from thread pitch or voxel sampling. The interval applies only to the
intersection-volume calculation on the supplied mesh; it does not bound the location error of a hidden feature or
the upstream tessellation error.

The mount check for covered host holes (`covered_host_holes`) does discretise: it follows the host's own mesh edges in
the contact plane in steps of at most 1 mm, so a hole is found at any face size, and adds up to 400 000 surface samples.
Points within 1.5 mm form one group; a group wider than 20 mm is dropped, and a hole whose surroundings are not host
material at 3, 6 or 10 mm is not reported. Flat face groups below 1 mm² are not examined.

### `metal_strength`

`scad-checks/src/metal_strength.rs:456-470` reads `pitch_mm` as a thread dimension in a formula-based bolted-joint
calculation. Its records at `90-108,435-451,665-684` have no pitch-derived uncertainty. This is not a spatial
sampling step; no surface error or smallest missed feature is implied.

## Decision rule

When a checker has a proven bound, its measured interval must cover the full worst case before returning PASS or
FAIL; overlap with a limit is INCONCLUSIVE. When sampling cannot guarantee detection of a feature relevant to a
requirement, records must state `min_detectable_mm` (or an equivalent explicit resolution) and a requirement below
that scale is UNVERIFIED. Do not infer this minimum from pitch alone for algorithms whose sample placement or
topology has no such proof.
