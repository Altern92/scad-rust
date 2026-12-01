//! ISO 286 deviations in micrometres from the pinned d9bb7cc check_fits table.

const RANGES: [f64; 6] = [3.0, 6.0, 10.0, 18.0, 30.0, 50.0];
type Deviations = [Option<(i16, i16)>; 5];
const ISO: [(&str, Deviations); 14] = [
    (
        "H7",
        [
            Some((0, 12)),
            Some((0, 15)),
            Some((0, 18)),
            Some((0, 21)),
            Some((0, 25)),
        ],
    ),
    (
        "H8",
        [
            Some((0, 18)),
            Some((0, 22)),
            Some((0, 27)),
            Some((0, 33)),
            Some((0, 39)),
        ],
    ),
    (
        "g6",
        [
            Some((-12, -4)),
            Some((-14, -5)),
            Some((-17, -6)),
            Some((-20, -7)),
            Some((-25, -9)),
        ],
    ),
    (
        "h6",
        [
            Some((-8, 0)),
            Some((-9, 0)),
            Some((-11, 0)),
            Some((-13, 0)),
            Some((-16, 0)),
        ],
    ),
    (
        "k6",
        [
            Some((1, 9)),
            Some((1, 10)),
            Some((1, 12)),
            Some((2, 15)),
            Some((2, 18)),
        ],
    ),
    (
        "p6",
        [
            Some((12, 20)),
            Some((15, 24)),
            Some((18, 29)),
            Some((22, 35)),
            Some((26, 42)),
        ],
    ),
    (
        "H9",
        [
            Some((0, 30)),
            Some((0, 36)),
            Some((0, 43)),
            Some((0, 52)),
            None,
        ],
    ),
    (
        "H11",
        [
            Some((0, 75)),
            Some((0, 90)),
            Some((0, 110)),
            Some((0, 130)),
            None,
        ],
    ),
    (
        "c11",
        [
            Some((-145, -70)),
            Some((-170, -80)),
            Some((-205, -95)),
            Some((-240, -110)),
            None,
        ],
    ),
    (
        "d9",
        [
            Some((-60, -30)),
            Some((-76, -40)),
            Some((-93, -50)),
            Some((-117, -65)),
            None,
        ],
    ),
    (
        "f7",
        [
            Some((-22, -10)),
            Some((-28, -13)),
            Some((-34, -16)),
            Some((-41, -20)),
            None,
        ],
    ),
    (
        "n6",
        [
            Some((8, 16)),
            Some((10, 19)),
            Some((12, 23)),
            Some((15, 28)),
            None,
        ],
    ),
    (
        "s6",
        [
            Some((19, 27)),
            Some((23, 32)),
            Some((28, 39)),
            Some((35, 48)),
            None,
        ],
    ),
    (
        "u6",
        [Some((23, 31)), Some((28, 37)), Some((33, 44)), None, None],
    ),
];

pub(super) fn deviations(class: &str, nominal: f64) -> Result<(f64, f64), String> {
    let row = ISO.iter().find(|(key, _)| *key == class).ok_or_else(|| {
        let supported = ISO.map(|(key, _)| key).join(", ");
        format!("unknown ISO class '{class}' (supported: {supported})")
    })?;
    let band = RANGES
        .windows(2)
        .position(|limits| limits[0] < nominal && nominal <= limits[1])
        .ok_or_else(|| {
            format!("nominal {nominal:?} mm outside the supported range over 3 up to 50 mm")
        })?;
    let (lower, upper) = row.1[band]
        .ok_or_else(|| format!("{class} at {nominal} mm is not in the verified table"))?;
    Ok((f64::from(lower) / 1000.0, f64::from(upper) / 1000.0))
}
