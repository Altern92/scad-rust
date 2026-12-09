# `metal_loads.json`: fatigue life over a duty cycle

Use a `fatigue_life` case to calculate Basquin S-N life for each stress block and sum damage with the Palmgren-Miner rule. Supply blocks as already-counted cycles: perform rainflow counting (ASTM E1049) before preparing this input. Block-by-block summation misses ranges that cross block boundaries. The stress blocks are nominal MPa; the case multiplies them by `Kf` before the Goodman mean-stress correction.

```json
{
  "cases": [{
    "name": "shaft_duty",
    "type": "fatigue_life",
    "material": "steel",
    "Se_mpa": 250,
    "Sut_mpa": 600,
    "Sy_mpa": 500,
    "f": 0.9,
    "kt": 1,
    "blocks": [
      {"sigma_a_mpa": 300, "sigma_m_mpa": 0, "cycles": 1000},
      {"sigma_a_mpa": 200, "sigma_m_mpa": 150, "cycles": 5000}
    ],
    "required_repetitions": 50,
    "life_factor": 1
  }]
}
```

`Se_mpa` may be supplied directly, or derived from the same material, Sut, surface, loading, diameter, reliability and Marin-factor inputs as a `fatigue` case. A derived steel bending S-N curve uses `f`, defaulting to 0.9 only when `Sut_mpa <= 482 MPa` (70 kpsi); otherwise supply `f`. Axial loading also requires an explicit `f`. Torsion is not supported by this Goodman life model; supply von Mises equivalent stresses with `loading: bending`. An explicit `sn_a_mpa` and `sn_b` pair continues as one line without a knee. Aluminium requires that explicit pair and has no endurance limit in this model.

The model uses Shigley's 10th edition Eq. 6-13 (`S_f = a N^b`), Eq. 6-14 (`a`), Eq. 6-15 (`b`) and Eq. 6-16 (`N`) for the Basquin curve. If any derived steel block exceeds `Se`, blocks at or below `Se` use the Miner-Haibach extension `k = -1/b`, `k2 = 2k - 1`, `N = 1e6 (Se/S_f)^k2`; when all blocks are at or below `Se`, damage remains zero. The Miner rule ignores load-sequence effects. Suggested allowable damage is FKM `D = 0.3` for steel and aluminium (`life_factor = 3.33`); `D = 1.0` is the unconservative textbook limit. Goodman is the default because it is the conservative choice among the Shigley criteria. This is a high-cycle S-N model; any block with predicted life below 1000 cycles fails with a strain-life recommendation.
