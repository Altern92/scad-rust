// Standalone hull-only figure. Shortening HEAD_Z to 15 violates the aspect ratio.
// PROPORTION: z/x = 3.0 +- 0.05
use <../references/organic-patterns.scad>
HEAD_Z = 20;
hull_chain([[0,0,4], [0,0,10], [0,0,HEAD_Z]], 4);
