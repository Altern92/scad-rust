/// A sourced catalog bearing. Dimensions are in millimetres.
#[derive(Clone, Copy, Debug, PartialEq)]
#[allow(non_snake_case)]
pub struct Bearing {
    pub id: &'static str,
    pub d: f64,
    pub D: f64,
    pub B: f64,
    pub source: &'static str,
    pub source_url: &'static str,
    pub source_status: &'static str,
    pub accessed: &'static str,
}

include!(concat!(env!("OUT_DIR"), "/components.rs"));

/// All compiled bearings, sorted by catalog ID.
#[must_use]
pub fn bearings() -> &'static [Bearing] {
    BEARINGS
}

/// Catalog bearings whose outside diameter and width fit a measured seat.
/// A seat smaller than the catalog diameter is never treated as a press fit.
#[must_use]
pub fn matches_bearing_seat(seat_diameter: f64, seat_depth: f64) -> Vec<&'static Bearing> {
    let mut matches = bearings()
        .iter()
        .filter(|bearing| {
            seat_diameter >= bearing.D
                && seat_diameter <= bearing.D + 0.1
                && seat_depth >= bearing.B - 0.2
                && seat_depth <= bearing.B + 0.5
        })
        .collect::<Vec<_>>();
    matches.sort_by(|a, b| a.id.cmp(b.id));
    matches
}

#[cfg(test)]
mod tests {
    use super::{bearings, matches_bearing_seat};

    #[test]
    fn sourced_catalog_has_nine_bearings_and_the_608_dimensions() {
        assert_eq!(bearings().len(), 9);
        let dimensions = bearings()
            .iter()
            .find(|bearing| bearing.id == "608")
            .map(|bearing| (bearing.d, bearing.D, bearing.B));
        assert_eq!(dimensions, Some((8.0, 22.0, 7.0)));
    }

    #[test]
    fn measured_seat_matches_608_only_with_catalog_clearance_windows() {
        let matches = matches_bearing_seat(22.03, 7.0);
        assert_eq!(
            matches.iter().map(|bearing| bearing.id).collect::<Vec<_>>(),
            ["608"]
        );
        assert!(matches_bearing_seat(21.9, 7.0).is_empty());
        assert!(matches_bearing_seat(22.03, 12.0).is_empty());
    }
}
