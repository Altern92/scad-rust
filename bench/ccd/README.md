# CCD sampling miss measurements

The deterministic regression fixture sweeps a 0.1 mm blade linearly through a 0.1 mm post. The analytic contact interval is the combined 0.2 mm collision width divided by linear speed. `detected` records the current `motion-sweep` verdict; its test reruns every row against the fixture.

A useful miss predictor is `collision width < Vmax * step`. This is a conservative heuristic, not a proof: sampling can still detect contacts in that regime depending on phase. Here the collision width is the combined 0.2 mm width along travel and Vmax is the linear contact-point speed in mm per degree. The table contains 1 predicted miss out of 3 rows; the current checker misses that contact and detects the two finer-step controls. The current fixture set exercises linear motion only.
