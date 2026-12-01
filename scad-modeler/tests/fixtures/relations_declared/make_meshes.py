# argv: out_dir -- positioned meshes for run_test.sh (all mm, assembly frame)
import os, sys
import numpy as np, trimesh
from trimesh.transformations import rotation_matrix
out = sys.argv[1]
def put(name, m): m.export(os.path.join(out, name + ".stl"))
def box(ex, at):
    b = trimesh.creation.box(extents=ex); b.apply_translation(at); return b
def cyl(r, h, at):
    c = trimesh.creation.cylinder(radius=r, height=h, sections=64); c.apply_translation(at); return c
diff = lambda a, *b: trimesh.boolean.difference([a, *b], engine="manifold")
# base 40x40x20 with a 30x30x3 pocket on top; lids flush (top z 20) and 0.3 mm proud
put("base", diff(box([40, 40, 20], [0, 0, 10]), box([30, 30, 4], [0, 0, 19])))
put("lid_ok", box([29.6, 29.6, 3], [0, 0, 18.5])); put("lid_proud", box([29.6, 29.6, 3], [0, 0, 18.8]))
# plate with a d10 bore at (100, 0); pegs on axis, 0.3 mm off, tilted 2 deg
put("plate", diff(box([30, 30, 10], [100, 0, 5]), cyl(5, 12, [100, 0, 5])))
put("peg_ok", cyl(4.9, 20, [100, 0, 10])); put("peg_off", cyl(4.9, 20, [100.3, 0, 10]))
t = cyl(4.9, 20, [100, 0, 10]); t.apply_transform(rotation_matrix(np.radians(2), [1, 0, 0], [100, 0, 5])); put("peg_tilt", t)
# plate2: two bores (axis selection needs "near"); peg2 in the one at x 185
put("plate2", diff(box([60, 30, 10], [200, 0, 5]), cyl(5, 12, [185, 0, 5]), cyl(5, 12, [215, 0, 5])))
put("peg2", cyl(4.9, 20, [185, 0, 10]))
# wall (normal x) and a bracket plate (normal z), one tilted 3 deg about y
put("wall", box([2, 40, 40], [300, 0, 20])); put("bracket_ok", box([40, 40, 2], [330, 0, 1]))
b = box([40, 40, 2], [330, 0, 1]); b.apply_transform(rotation_matrix(np.radians(3), [0, 1, 0], [330, 0, 1])); put("bracket_tilt", b)
put("cube", box([10, 10, 10], [400, 0, 5]))
# L-shaped arm (not mirror-symmetric in x) at x 10..30; its mirror about x = 0; a translated, unmirrored copy
arm = trimesh.boolean.union([box([20, 10, 5], [10, 5, 2.5]), box([5, 10, 20], [2.5, 5, 10])], engine="manifold")
arm.apply_translation([10, 0, 0]); put("arm_r", arm)
m = arm.copy(); m.apply_transform(np.diag([-1.0, 1, 1, 1])); put("arm_l", m)
c = arm.copy(); c.apply_translation([-40, 0, 0]); put("arm_bad", c)
