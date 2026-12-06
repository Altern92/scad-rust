# Motion sweep and continuous collision detection

`scad-check motion-sweep` evaluates every moving pair at sampled poses. For a pair driven by one linear driver or one revolute driver about a fixed axis, it also certifies each interval between consecutive samples using conservative advancement.

At the interval start `t0`, the checker measures the exact mesh distance `d0`. It bounds the moving vertices' speed relative to the other body by `Vmax`: `|v|` for translation, or `|omega| * max_vertex_radius_to_axis` for rotation. The distance is therefore bounded below by `d0 - Vmax * (t - t0)`. If that lower bound remains above the pair's required clearance through `t1`, the interval is safe. Otherwise the checker advances by `(d - required_gap) / Vmax`, measures again, and repeats.

This is conservative for the supported motion: a certified interval cannot contain a collision or clearance violation. It does not create a collision from the bound; a failure is reported only when a mesh query at an evaluated pose measures it. When the proposed step is below `1e-6` of the interval, the checker measures one minimum-step probe: a measured violation is FAIL, and otherwise the interval is INCONCLUSIVE. More than 64 advancement iterations also leaves the interval INCONCLUSIVE. Existing measured failures retain precedence over unresolved intervals.

Coupled drivers and general paths retain finite pose sampling and are explicitly reported as `sampled, not continuous`. Sampling alone can miss an event between poses and is not a continuous guarantee. The method uses f64 bounds and adds no dependencies.
