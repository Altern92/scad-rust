// Plate with a 10 mm through hole; rendered at several $fn for the H5 metamorphic tests:
//   openscad -D fn=N -o hole_fnN.stl hole_plate.scad   (N = 8, 16, 32, 64, 128)
// EXPECTED_HOLE: [10, 10, 2.5, "Z", 10]
fn = 32;
difference() {
    cube([20, 20, 5]);
    translate([10, 10, -1]) cylinder(d = 10, h = 7, $fn = fn);
}
