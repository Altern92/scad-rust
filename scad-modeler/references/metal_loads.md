# `metal_loads.json`: fatigue life over a duty cycle

Use a `fatigue_life` case to calculate Basquin S-N life for each stress block and sum damage with the Palmgren-Miner rule. The stress blocks are nominal MPa; the case multiplies them by `Kf` before the Goodman mean-stress correction.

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

`Se_mpa` may be supplied directly, or derived from the same material, Sut, surface, loading, diameter, reliability and Marin-factor inputs as a `fatigue` case. A derived steel S-N curve uses `f`, defaulting to 0.9 only when `Sut_mpa <= 490`; otherwise supply `f`. An explicit `sn_a_mpa` and `sn_b` pair overrides the derived curve. Aluminium requires that explicit pair and has no endurance limit in this model.

The model uses Shigley's 10th edition Eqs. 6-13 to 6-16 for the Basquin curve and the Palmgren-Miner rule for cumulative damage. The Miner rule ignores load-sequence effects. This is a high-cycle S-N model; any block with predicted life below 1000 cycles fails with a strain-life recommendation.
