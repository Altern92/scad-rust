# What a PASS means, and what it rests on

Read this page before you rely on a PASS. It says what `scad-check` promises, what it takes on trust, and which holes
are known. The idea of one page for this comes from the threat model of Anthropic's Rattle language.

A person reviews the declarations and this page; the program checks the rest. If a declaration is wrong, the program
proves the wrong thing.

## What a PASS means

- The check found something to judge, measured it on the exported mesh or computed it from your declarations, and the
  result was inside the declared limit.
- "Not checked" (exit 2) and "inconclusive" (exit 5) are never a PASS. `scad-check list --exit-map` prints every code.
- A Validation Record names its evidence class. PROVEN and BOUNDED carry a bound; SAMPLED means that only the listed
  points or positions were looked at.

## What a PASS does not mean

- **Nothing you did not declare was checked.** An undeclared load, joint, motion or tolerance chain is not a finding.
- **The part is not certified.** A machine that carries people or loads needs an engineer's review.
- **The print is not covered.** The checks see the ideal mesh. Shrinkage, layer bonding and printer deviation enter only
  through the values you declare.

## What is trusted

A fault in any of these can give a wrong PASS.

| Trusted | Why it matters | What limits the risk |
|---|---|---|
| Your declarations (`joints.json`, `loads.json`, `behavior.json`, …) | They state what "correct" is | `limits.lock` stops a limit from being loosened without your approval |
| Material values and formulas | A wrong constant gives a wrong safety factor | `docs/formulas.md` lists the formulas and their sources |
| OpenSCAD | It turns the source into the mesh that every check reads | The version is part of the render cache key and the approval |
| Manifold and parry3d | They compute the intersections and distances | Fixtures with planted defects |
| Gmsh and CalculiX (optional) | They compute the FEA results | Benchmark cases with reference values |
| OpenCASCADE (optional) | It reads curved STEP faces | Used only in a build with `--features occt` |
| The checker's own code | It turns measurements into verdicts | Tests, fixtures that must fail, planted code mutants and audits |

## Known holes

- **PASS is a rule, not a type.** The code of each check decides when to return PASS, and tests guard that. The compiler
  does not yet refuse a PASS without a judged item. Audits before 3.0 found checks that broke the rule.
- **Some checks only sample.** A defect smaller than the sampling step can be missed: coupled motions and declared
  contacts in `motion-sweep`, the points around each screw axis in `check-fasteners`, poses in `check-behavior`, and wall
  thickness in the printability check. The report or the record says so.
- **A receipt is not independent proof.** Its key is readable by anyone with your user rights, including an agent. It
  catches accidents and stale results, not a dishonest agent.
- **Tool identity covers the program file only**, not the libraries it loads.
- **A timed-out render can leave a process behind** if it starts one in the instant it is being stopped. That does not
  change a verdict: the render is still reported as timed out.
- **Strength is simplified.** Loads are static, creep is not modelled, and the anisotropy of printed parts is only
  approximated. The README lists more under "Limits".

Every audit so far has found something, so expect more. Please report a wrong PASS as an issue: it is the most serious
kind of bug here.
