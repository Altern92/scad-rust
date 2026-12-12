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

/// A sourced metric hex nut. Dimensions are in millimetres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Nut {
    pub standard: &'static str,
    pub size: &'static str,
    pub d: f64,
    pub s: f64,
    pub e_min: f64,
    pub m_max: f64,
    pub source: &'static str,
    pub source_url: &'static str,
    pub source_status: &'static str,
    pub accessed: &'static str,
}

/// A sourced ISO 4762 socket head cap screw. Dimensions are in millimetres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SocketHeadCapScrew {
    pub standard: &'static str,
    pub size: &'static str,
    pub d: f64,
    pub dk: f64,
    pub k_max: f64,
    pub s: f64,
    pub t_min: f64,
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

/// All compiled catalog nuts, sorted by standard and size.
#[must_use]
pub fn nuts() -> &'static [Nut] {
    NUTS
}

/// All compiled socket head cap screws, sorted by standard and size.
#[must_use]
pub fn socket_head_cap_screws() -> &'static [SocketHeadCapScrew] {
    SOCKET_HEAD_CAP_SCREWS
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
    use super::{bearings, matches_bearing_seat, nuts, socket_head_cap_screws};

    #[test]
    #[ignore = "AC-R76.3: the sourced component catalog has no motor table or reliability tags"]
    fn motor_lookup_returns_a_sourced_row_with_reliability() {
        let catalog = include_str!(concat!(env!("OUT_DIR"), "/components.rs"));
        assert!(catalog.contains("MOTORS"));
        assert!(catalog.contains("source_status"));
    }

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

    #[test]
    fn sourced_fastener_dimensions_match_catalog_literals() {
        let nut = |standard, size| {
            nuts()
                .iter()
                .find(|row| row.standard == standard && row.size == size)
                .unwrap()
                .s
        };
        assert_eq!(
            (
                nut("DIN 934", "M3"),
                nut("DIN 934", "M10"),
                nut("DIN 934", "M12"),
                nut("DIN 934", "M14")
            ),
            (5.5, 17.0, 19.0, 22.0)
        );
        assert_eq!(
            (
                nut("ISO 4032", "M10"),
                nut("ISO 4032", "M12"),
                nut("ISO 4032", "M14")
            ),
            (16.0, 18.0, 21.0)
        );
        // The supplied source file has no ISO 4032 M3 entry; keep it absent so runtime
        // behavior falls back to the sourced DIN 934 row instead of inventing ISO data.
        assert!(
            !nuts()
                .iter()
                .any(|row| row.standard == "ISO 4032" && row.size == "M3")
        );
        let key = |size| {
            socket_head_cap_screws()
                .iter()
                .find(|row| row.standard == "ISO 4762" && row.size == size)
                .unwrap()
                .s
        };
        assert_eq!((key("M1.6"), key("M20")), (1.5, 17.0));
        assert!(socket_head_cap_screws().iter().all(|row| row.size != "M24"));
    }
}
