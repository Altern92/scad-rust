# Engineering formula catalog

Purpose: every calculation that can change a PASS/FAIL verdict in `scad-rust` must be traceable to a formula ID, a source and a test. This catalog is the formalized basis for that traceability, so that people and AI agents can implement, test and maintain the Rust algorithms against it.

Status: planning reference. None of these formulas is implemented unless the code says so. The catalog is a broad starting point for 26 engineering areas. It is not an exhaustive set of engineering formulas and not an independently validated implementation specification. Full ISO, ASTM, ASME and EN methods contain further coefficients, exceptions and procedures that are not reproduced here, and the formulas were not systematically compared with the current Rust code.

"Required" means required for a specific declared feature. It is not a requirement that every part must undergo every calculation.

Sources: see [literature-review.md](literature-review.md).

Notes on source labels. Author-year keys (for example Shewchuk (1997)) mark formulas that clearly come from that work. Standards and books are cited by designation without a year. Where no source is evident the entry says "textbook (general mechanics)". Entries marked "> Review note" are translation-time observations; the formula is kept as received.

## Areas

| ID  | Area                                    | Priority |
| --- | --------------------------------------- | -------- |
| F01 | Vector and analytic geometry            | P0       |
| F02 | Mesh topology                           | P0       |
| F03 | Numerical accuracy and error            | P0       |
| F04 | Mass, volume and inertia                | P0       |
| F05 | Distances, collisions and contacts      | P0       |
| F06 | Continuous Collision Detection          | P1       |
| F07 | Tolerances and fits                     | P0       |
| F08 | Statistics and Monte Carlo              | P1       |
| F09 | Statics                                 | P0       |
| F10 | Strength of materials                   | P0       |
| F11 | Beams, shafts, springs                  | P0       |
| F12 | Bolts, threads and joints               | P0       |
| F13 | Bearings and tribology                  | P1       |
| F14 | Gears and drives                        | P0       |
| F15 | Kinematics                              | P1       |
| F16 | Dynamics                                | P1       |
| F17 | FEA                                     | P1       |
| F18 | Vibration and modal analysis            | P1       |
| F19 | Fatigue and durability                  | P1       |
| F20 | Thermal analysis                        | P2       |
| F21 | SDF and voxel analysis                  | P1       |
| F22 | 3D printing                             | P1       |
| F23 | CNC machining                           | P1       |
| F24 | Sheet metal and welding                 | P1       |
| F25 | Optimization and sensitivity analysis   | P2       |
| F26 | Verifier quality metrics                | P0       |

P0 is the basis of the current verification core. P1 is the nearest functional expansion. P2 is a later extension.

## F01. Vector and analytic geometry

Basis for `scad-core`, `scad-geom2d` and `scad-mesh`.

| ID      | Calculation                | Formula                                                                                                  | Source |
| ------- | -------------------------- | -------------------------------------------------------------------------------------------------------- | ------ |
| GEO-001 | Vector length              | $\lVert\mathbf v\rVert=\sqrt{x^2+y^2+z^2}$                                                               | textbook (general mechanics) |
| GEO-002 | Distance between points    | $d=\lVert\mathbf a-\mathbf b\rVert$                                                                      | textbook (general mechanics) |
| GEO-003 | Dot product                | $\mathbf a\cdot\mathbf b=\sum_i a_i b_i$                                                                 | textbook (general mechanics) |
| GEO-004 | Cross product              | $\mathbf a\times\mathbf b$                                                                               | textbook (general mechanics) |
| GEO-005 | Normalization              | $\hat{\mathbf v}=\mathbf v/\lVert\mathbf v\rVert$                                                        | textbook (general mechanics) |
| GEO-006 | Angle between vectors      | $\theta=\operatorname{atan2}(\lVert\mathbf a\times\mathbf b\rVert,\mathbf a\cdot\mathbf b)$              | textbook (general mechanics) |
| GEO-007 | Projection onto an axis    | $s=\mathbf v\cdot\hat{\mathbf u}$                                                                        | textbook (general mechanics) |
| GEO-008 | Triangle area              | $A=\tfrac12\lVert(\mathbf b-\mathbf a)\times(\mathbf c-\mathbf a)\rVert$                                 | textbook (general mechanics) |
| GEO-009 | Triangle normal            | $\mathbf n=\dfrac{(\mathbf b-\mathbf a)\times(\mathbf c-\mathbf a)}{\lVert(\mathbf b-\mathbf a)\times(\mathbf c-\mathbf a)\rVert}$ | textbook (general mechanics) |
| GEO-010 | Distance to a plane        | $d=\dfrac{\lvert\mathbf n\cdot\mathbf p+b\rvert}{\lVert\mathbf n\rVert}$                                 | textbook (general mechanics) |
| GEO-011 | Line parametrization       | $\mathbf p(t)=\mathbf p_0+t\mathbf v$                                                                    | textbook (general mechanics) |
| GEO-012 | Rigid-body transformation  | $\mathbf p'=R\mathbf p+\mathbf t$                                                                        | textbook (general mechanics) |
| GEO-013 | Inverse transformation     | $\mathbf p=R^T(\mathbf p'-\mathbf t)$                                                                    | textbook (general mechanics) |

### GEO-014. Polygon area, shoelace formula

```math
A_s=\frac12\sum_{i=1}^{n}(x_i y_{i+1}-x_{i+1}y_i)
```

The geometric area is $\lvert A_s\rvert$; the sign gives the orientation. Source: textbook (general mechanics).

### GEO-015. Rodrigues rotation formula

```math
R(\theta)=I+\sin\theta\,K+(1-\cos\theta)K^2
```

$K$ is the skew-symmetric matrix of the unit rotation axis. Used for mechanism motion, gears, hinges and coordinate frames. Source: Lynch & Park, Modern Robotics.

### GEO-016. Exact orientation predicates

```math
\operatorname{orient2d}(a,b,c)=\det\begin{bmatrix}a_x-c_x&a_y-c_y\\ b_x-c_x&b_y-c_y\end{bmatrix}
```

```math
\operatorname{orient3d}(a,b,c,d)=\det\begin{bmatrix}a_x-d_x&a_y-d_y&a_z-d_z\\ b_x-d_x&b_y-d_y&b_z-d_z\\ c_x-d_x&c_y-d_y&c_z-d_z\end{bmatrix}
```

For critical geometric operations, use Shewchuk's adaptive-precision predicates instead of a fixed `epsilon`. Source: Shewchuk (1997).

## F02. Mesh topology and geometric integrity

### TOP-001. Euler characteristic

```math
\chi=V-E+F
```

$V$, $E$, $F$ are the numbers of vertices, edges and faces. Source: textbook (general mechanics).

### TOP-002. Topological genus

For a set of closed orientable surfaces:

```math
g=C-\frac{\chi}{2}
```

$C$ is the number of connected surface components and $g$ is the sum of their genera. $g=0$: no handle; $g=1$: one handle; $g=2$: two handles.

Caveat: the topological genus is not a universal count of drilled holes. Complex geometries need additional recognition of constructive features.

### TOP-003–008. Required mesh invariants

| ID  | Condition                                                              |
| --- | ---------------------------------------------------------------------- |
| TOP-003 | Every edge of a closed manifold surface belongs to exactly two faces   |
| TOP-004 | Adjacent triangles have opposite orientation along a shared edge       |
| TOP-005 | No zero-area triangles                                                 |
| TOP-006 | No non-finite coordinates                                              |
| TOP-007 | No disallowed self-intersections                                       |
| TOP-008 | Local vertex topology satisfies the manifold conditions                |

These are required algorithmic conditions, although not all of them are expressed as a single formula.

## F03. Numerical accuracy and uncertainty

One of the most important future parts of the `scad-rust` architecture.

### NUM-001. OpenSCAD circle approximation error

```math
e=R\left(1-\cos\frac{\pi}{n}\right)
```

### NUM-002. Effective inscribed-circle diameter

```math
D_{\mathrm{eff}}=D\cos\frac{\pi}{n}
```

### NUM-003. Minimum number of segments

To keep the radial error of an idealized regular polygon at most $\varepsilon$:

```math
n_{\min}=\max\left(3,\left\lceil\frac{\pi}{\arccos(1-\varepsilon/R)}\right\rceil\right)
```

Domain: $R>0$, $0<\varepsilon<R$.

Example: nominal diameter 50 mm (R = 25 mm), maximum radial error $\varepsilon = 0.010$ mm gives $n_{\min}=112$, i.e. `$fn = 112`, with a theoretical radial error of 0.009834 mm.

This applies directly to task P64 in `NEXT.md`. It is not a universal error formula for the surfaces of arbitrary imported STL files.

### NUM-004. Absolute and relative error

```math
e_a=\lvert x-x_{\mathrm{ref}}\rvert
```

```math
e_r=\frac{\lvert x-x_{\mathrm{ref}}\rvert}{\lvert x_{\mathrm{ref}}\rvert}
```

The relative error is undefined when the reference value is zero.

### NUM-005. Comparison of numeric values

```math
\lvert a-b\rvert\le\varepsilon_a+\varepsilon_r\max(\lvert a\rvert,\lvert b\rvert)
```

A suitable general comparison form. The concrete tolerances must depend on the measured quantity and the algorithm.

### NUM-006. Uncertainty interval

```math
x\in[x_{\min},x_{\max}]
```

```math
x_{\min}=\hat x-e_-,\qquad x_{\max}=\hat x+e_+
```

The errors need not be symmetric.

### NUM-007. Verdict against a minimum requirement

For the requirement $x\ge L$:

```math
\text{Verdict}=\begin{cases}\text{PASS}&x_{\min}\ge L\\ \text{FAIL}&x_{\max}<L\\ \text{INCONCLUSIVE}&\text{otherwise}\end{cases}
```

One of the most important rules of the whole verification system. It holds when the interval is a justified conservative bound, not merely a statistical confidence interval.

### NUM-008. Error propagation

```math
u_y^2=J\Sigma J^T
```

$J$ is the vector of sensitivity derivatives and $\Sigma$ is the covariance matrix of the inputs. Expanded form:

```math
u_y^2=\sum_i\left(\frac{\partial f}{\partial x_i}\right)^2u_i^2+2\sum_{i<j}\frac{\partial f}{\partial x_i}\frac{\partial f}{\partial x_j}\operatorname{Cov}(x_i,x_j)
```

First-order uncertainty propagation as described in NIST TN 1297. Source: JCGM 100; NIST TN 1297.

### NUM-009. Richardson extrapolation and grid convergence index (GCI)

For three systematically refined grids ordered fine-to-coarse, let $\phi_1,\phi_2,\phi_3$ be the
computed quantity. In 3D, compute the characteristic mesh size from the mesh itself as
$h=(V/N)^{1/3}$, where $V$ is the summed element volume and $N$ is the element count (Celik et al.,
equation 1); then $r_{21}=h_2/h_1$, $r_{32}=h_3/h_2$. With equal refinement ratio $r$,
$p=|\ln|e_{32}/e_{21}||/\ln r$, where $e_{21}=\phi_2-\phi_1$ and $e_{32}=\phi_3-\phi_2$.
For unequal ratios, solve the Celik et al. fixed-point equation

```math
p=\frac{1}{\ln r_{21}}\left|\ln\left|\frac{e_{32}}{e_{21}}\right|+q(p)\right|,
\qquad q(p)=\ln\left(\frac{r_{21}^{p}-s}{r_{32}^{p}-s}\right),
\qquad s=\operatorname{sign}(e_{32}/e_{21})
```

Then $\phi_{ext}=(r_{21}^{p}\phi_1-\phi_2)/(r_{21}^{p}-1)$ and
$GCI_{21}=F_s |(\phi_1-\phi_2)/\phi_1|/(r_{21}^{p}-1)$;
$GCI_{32}=F_s |(\phi_2-\phi_3)/\phi_2|/(r_{32}^{p}-1)$. The implementation reports $e_a$,
$e_{ext}$, and both GCIs as percentages, with $F_s=1.25$ for three grids. Opposite signs of
$e_{21}$ and $e_{32}$ are oscillatory; ratios at or below 1.3, fewer than three grids, or identical
$\phi$ values do not support a convergence result. These are empirical estimates, not proven error
bounds.

Source: Celik, I. B., Ghia, U., Roache, P. J., Freitas, C. J., Coleman, H., and Raad, P. E. (2008),
“Procedure for Estimation and Reporting of Uncertainty Due to Discretization in CFD Applications,”
*Journal of Fluids Engineering* 130(7), 078001, equations 3a–7, doi:10.1115/1.2960953.

## F04. Volume, mass and moments of inertia

Relevant to `scad-mesh`, `check-strength`, `check-dynamics`, FEA and optimization.

| ID       | Calculation                | Formula                                                       | Source |
| -------- | -------------------------- | ------------------------------------------------------------- | ------ |
| MASS-001 | Volume of a cuboid         | $V=abc$                                                       | textbook (general mechanics) |
| MASS-002 | Volume of a cylinder       | $V=\pi r^2h$                                                  | textbook (general mechanics) |
| MASS-003 | Volume of a hollow cylinder | $V=\pi h(R^2-r^2)$                                           | textbook (general mechanics) |
| MASS-004 | Volume of a sphere         | $V=\tfrac43\pi r^3$                                           | textbook (general mechanics) |
| MASS-005 | Volume of a cone           | $V=\tfrac13\pi r^2h$                                          | textbook (general mechanics) |
| MASS-006 | Volume of a torus          | $V=2\pi^2Rr^2$                                                | textbook (general mechanics) |
| MASS-007 | Mass                       | $m=\rho V$                                                    | textbook (general mechanics) |
| MASS-008 | Weight force               | $F_g=mg$                                                      | textbook (general mechanics) |
| MASS-009 | Assembly mass              | $m=\sum_i m_i$                                                | textbook (general mechanics) |
| MASS-010 | Assembly center of mass    | $\mathbf c=\dfrac{\sum_i m_i\mathbf c_i}{\sum_i m_i}$         | textbook (general mechanics) |

### MASS-011. Volume of a closed triangulated solid

```math
V=\frac16\sum_{i=1}^{N}\mathbf a_i\cdot(\mathbf b_i\times\mathbf c_i)
```

$\mathbf a_i,\mathbf b_i,\mathbf c_i$ are the vertices of the oriented triangle. Source: Mirtich (1996).

### MASS-012. Volume centroid

```math
V_i=\frac{\det(\mathbf a_i,\mathbf b_i,\mathbf c_i)}{6}
```

```math
\mathbf c=\frac{1}{4V}\sum_i V_i(\mathbf a_i+\mathbf b_i+\mathbf c_i)
```

For a homogeneous body the volume centroid equals the center of mass. These calculations require closed, consistently oriented geometry without disallowed self-intersections. Source: Mirtich (1996).

> Review note: the symbol $\mathbf c$ is used both for the centroid and for the triangle vertex $\mathbf c_i$; the formula is correct (each tetrahedron with the origin has centroid $(\mathbf a_i+\mathbf b_i+\mathbf c_i)/4$) but the implementation spec should rename one of them.

### MASS-013. Inertia tensor

```math
\mathbf I=\int_V\rho\begin{bmatrix}y^2+z^2&-xy&-xz\\ -xy&x^2+z^2&-yz\\ -xz&-yz&x^2+y^2\end{bmatrix}dV
```

Source: Mirtich (1996).

### MASS-014. Parallel-axis (Steiner) theorem

```math
\mathbf I_O=\mathbf I_C+m\left[(\mathbf d\cdot\mathbf d)\mathbf 1-\mathbf d\mathbf d^T\right]
```

Source: textbook (general mechanics).

### MASS-015. Rotation of the inertia tensor

```math
\mathbf I'=R\mathbf I R^T
```

Source: textbook (general mechanics).

### MASS-016. Analytic inertia references

| Body                                       | Moment of inertia                 |
| ------------------------------------------ | --------------------------------- |
| Solid cylinder about its longitudinal axis | $I=\tfrac12mr^2$                  |
| Hollow cylinder                            | $I=\tfrac12m(R^2+r^2)$            |
| Solid sphere                               | $I=\tfrac25mr^2$                  |
| Cuboid about the central x axis            | $I_x=\tfrac{m}{12}(b^2+c^2)$      |

Source: textbook (general mechanics). Main scientific source for F04: Mirtich (1996), "Fast and Accurate Computation of Polyhedral Mass Properties".

## F05. Collisions, distances and geometric contact

Source for COL-001 to COL-008: textbook (general mechanics).

### COL-001. Minimum distance

```math
d(A,B)=\min_{\mathbf a\in A,\,\mathbf b\in B}\lVert\mathbf a-\mathbf b\rVert
```

### COL-002. Intersection volume

```math
V_{\mathrm{overlap}}=\operatorname{Vol}(A\cap B)
```

### COL-003. Symmetric-difference volume

```math
V_\Delta=\operatorname{Vol}(A\triangle B)
```

```math
V_\Delta=V_A+V_B-2V_{A\cap B}
```

Directly applicable to `BodyRegistry` and task P65.

### COL-004. Intersection over Union

```math
\mathrm{IoU}=\frac{V_{A\cap B}}{V_{A\cup B}}
```

Useful for comparing geometry revisions, but a high IoU does not prove functionality.

### COL-005. Penetration depth

For a translational-separation model of rigid bodies:

```math
p(A,B)=\inf_{\mathbf t}\left\{\lVert\mathbf t\rVert:\operatorname{int}(A+\mathbf t)\cap\operatorname{int}(B)=\varnothing\right\}
```

The minimal translation needed to remove the intersection of the interiors.

### COL-006. Hausdorff distance

```math
d_H(A,B)=\max\left\{\sup_{a\in A}\inf_{b\in B}\lVert a-b\rVert,\ \sup_{b\in B}\inf_{a\in A}\lVert b-a\rVert\right\}
```

Used by `scad-diff`, STEP-versus-STL comparison and tessellation quality.

### COL-007. AABB distance

For each coordinate axis:

```math
\delta_i=\max(0,\,A_{\min,i}-B_{\max,i},\,B_{\min,i}-A_{\max,i})
```

```math
d_{\mathrm{AABB}}=\sqrt{\sum_i\delta_i^2}
```

A conservative lower bound of the minimum distance between bodies, useful for broad-phase pruning.

### COL-008. Containment ratio

```math
r_{\mathrm{containment}}=\frac{V_{A\cap B}}{\min(V_A,V_B)}
```

A ratio close to 1 means the smaller body lies almost entirely inside the other. A specific permitted ratio, for example 25 %, is not a universal physical law; it must be documented as a project inspection policy.

## F06. Continuous Collision Detection (CCD)

Section source: Wang et al. (2021).

### CCD-001. Distance between moving bodies

```math
d(t)=d(A(t),B(t))
```

### CCD-002. First time of impact

```math
t_{\mathrm{impact}}=\inf\{t\ge0:d(t)\le d_{\mathrm{limit}}\}
```

For $d_{\mathrm{limit}}=0$ this finds the start of contact. For a positive limit it finds the moment the minimum permitted gap is violated.

### CCD-003. Bound on maximum relative speed

```math
V_{\max}\le\lVert\mathbf v_A-\mathbf v_B\rVert+\lVert\boldsymbol\omega_A\rVert r_A+\lVert\boldsymbol\omega_B\rVert r_B
```

The right-hand side is a valid conservative bound if the velocities are bounded over the whole checked interval and $r_A,r_B$ are the maximum distances from the centers of rotation.

### CCD-004. Conservative advancement

```math
d(t+\Delta t)\ge d(t)-V_{\max}\Delta t
```

### CCD-005. Permitted time step

```math
\Delta t\le\frac{d_{\mathrm{lower}}-d_{\mathrm{limit}}}{V_{\max}}
```

Applies when the numerator and $V_{\max}$ are positive. Stationary bodies, already existing contact and unsolvable intervals must be handled separately.

Main source: Wang et al. (2021), "A Large-scale Benchmark and an Inclusion-based Algorithm for Continuous Collision Detection", which analyses falsely missed collisions, conservative bounds and degenerate cases.

## F07. Tolerances, fits and GD&T

### TOL-001–008. Basic tolerance formulas

| ID      | Calculation                    | Formula                              | Source |
| ------- | ------------------------------ | ------------------------------------ | ------ |
| TOL-001 | Upper size limit               | $D_{\max}=D_0+ES$                    | ISO 286 |
| TOL-002 | Lower size limit               | $D_{\min}=D_0+EI$                    | ISO 286 |
| TOL-003 | Tolerance width                | $T=D_{\max}-D_{\min}$                | ISO 286 |
| TOL-004 | Nominal diametral clearance    | $C=D-d$                              | ISO 286 |
| TOL-005 | Minimum clearance              | $C_{\min}=D_{\min}-d_{\max}$         | ISO 286 |
| TOL-006 | Maximum clearance              | $C_{\max}=D_{\max}-d_{\min}$         | ISO 286 |
| TOL-007 | Maximum interference           | $I_{\max}=d_{\max}-D_{\min}$         | ISO 286 |
| TOL-008 | Radial clearance               | $C_r=(D-d)/2$                        | ISO 286 |

Example (hole and shaft fit): hole diameter 10.030 mm, shaft diameter 10.000 mm, each with a tolerance of ±0.010 mm gives a minimum diametral clearance of 0.010 mm and a maximum of 0.050 mm, i.e. a clearance fit. The model assumes ideal cylindrical surfaces and ignores form errors.

### TOL-009. Worst-case tolerance chain

```math
Y=\sum_{i=1}^{n}a_iX_i
```

For the half-widths of symmetric tolerances:

```math
t_Y=\sum_i\lvert a_i\rvert t_i
```

Source: textbook (general mechanics).

### TOL-010. RSS statistical tolerance chain

For independent variables:

```math
\sigma_Y=\sqrt{\sum_i a_i^2\sigma_i^2}
```

RSS must not be treated as a guaranteed worst-case bound. Source: textbook (general mechanics).

### TOL-011. Jacobian–Torsor spatial tolerances

```math
\Delta\mathbf q=\begin{bmatrix}\Delta x&\Delta y&\Delta z&\Delta\theta_x&\Delta\theta_y&\Delta\theta_z\end{bmatrix}^T
```

```math
\Delta\mathbf y\approx J\Delta\mathbf q
```

A first-order model for small spatial deviations. Source: Desrochers et al. (2003).

### TOL-012. Effect of an angular error

For small angles:

```math
\delta\approx L\theta
```

Exact lateral displacement of a point rotated about a fixed axis in the corresponding plane:

```math
\delta=L\sin\theta
```

Source: textbook (general mechanics).

### TOL-013–016. Geometric relation checks

| #   | Calculation                              | Formula                                                                             |
| --- | ---------------------------------------- | ----------------------------------------------------------------------------------- |
| 013 | Parallelism angular error                | $\theta=\arccos\lvert\hat n_1\cdot\hat n_2\rvert$                                   |
| 014 | Perpendicularity error                   | $\theta=\lvert\arccos(\hat n_1\cdot\hat n_2)-\pi/2\rvert$                           |
| 015 | Distance between parallel axes           | $d=\lVert(\mathbf p_2-\mathbf p_1)\times\hat{\mathbf u}\rVert$                      |
| 016 | Flatness deviation along a chosen direction | $f=\max_i(\hat n\cdot p_i)-\min_i(\hat n\cdot p_i)$                              |

> Review note (first two rows of TOL-013–016): `arccos` of a dot product is ill-conditioned for nearly parallel or nearly perpendicular normals (a rounding error of $10^{-16}$ in the dot product becomes about $10^{-8}$ rad). A numerically safer equivalent is $\operatorname{atan2}(\lVert\hat n_1\times\hat n_2\rVert,\lvert\hat n_1\cdot\hat n_2\rvert)$.

Normative GD&T flatness evaluation requires finding the minimum tolerance zone, not merely using a chosen plane normal.

Sources: ISO 286, ISO 1101, ISO 5459, ISO 14405 and ASME Y14.5 families; Desrochers et al. (2003) for the Jacobian–Torsor model; Jacobian–Torsor with Monte Carlo statistical tolerancing (J. Comput. Des. Eng. 7(2), 2020).

## F08. Statistics, Monte Carlo and manufacturing quality

| ID       | Calculation                  | Formula                                                  | Source |
| -------- | ---------------------------- | -------------------------------------------------------- | ------ |
| STAT-001 | Mean                         | $\bar x=\frac1N\sum_i x_i$                               | textbook (general mechanics) |
| STAT-002 | Sample variance              | $s^2=\dfrac{\sum_i(x_i-\bar x)^2}{N-1}$                  | textbook (general mechanics) |
| STAT-003 | Standard deviation           | $s=\sqrt{s^2}$                                           | textbook (general mechanics) |
| STAT-004 | Covariance                   | $\operatorname{Cov}(X,Y)=E[(X-\mu_X)(Y-\mu_Y)]$          | textbook (general mechanics) |
| STAT-005 | Correlation                  | $r=\operatorname{Cov}(X,Y)/(\sigma_X\sigma_Y)$           | textbook (general mechanics) |
| STAT-006 | Standard error of the mean   | $SE=s/\sqrt N$                                           | textbook (general mechanics) |
| STAT-007 | Monte Carlo failure estimate | $\hat p=N_{\mathrm{fail}}/N$                             | JCGM 101 |
| STAT-008 | Approximate Monte Carlo error | $SE_p=\sqrt{\hat p(1-\hat p)/N}$                        | JCGM 101 |
| STAT-009 | Process capability           | $C_p=(USL-LSL)/(6\sigma)$                                | textbook (general mechanics) |
| STAT-010 | Centered process capability  | $C_{pk}=\min(USL-\mu,\,\mu-LSL)/(3\sigma)$               | textbook (general mechanics) |

### STAT-011. Manufacturing reject probability

```math
P_{\mathrm{fail}}=P(X<LSL)+P(X>USL)
```

For a normal distribution:

```math
P_{\mathrm{fail}}=\Phi\left(\frac{LSL-\mu}{\sigma}\right)+1-\Phi\left(\frac{USL-\mu}{\sigma}\right)
```

### STAT-012. Interpreting zero detected defects

If no defect is found in an independent sample of $N$ trials, the one-sided 95 % upper bound of the defect probability is:

```math
p_{\max}=1-0.05^{1/N}
```

Approximately, for large samples:

```math
p_{\max}\approx\frac3N
```

This matters when evaluating the `scad-rust` benchmarks themselves: zero false results in a small sample does not mean a zero error probability in the whole population.

Sources: NIST Measurement Uncertainty; JCGM 100 and JCGM 101 (Monte Carlo methodology).

## F09. Statics

Static beam equilibrium: loads and support reactions. Source for the whole area: textbook (general mechanics), classical statics and elasticity.

| ID       | Calculation               | Formula                                     |
| -------- | ------------------------- | ------------------------------------------- |
| MECH-001 | Force equilibrium         | $\sum\mathbf F=0$                           |
| MECH-002 | Moment equilibrium        | $\sum\mathbf M=0$                           |
| MECH-003 | Moment of a force         | $\mathbf M=\mathbf r\times\mathbf F$        |
| MECH-004 | Normal stress             | $\sigma=F/A$                                |
| MECH-005 | Mean shear stress         | $\tau=F_s/A$                                |
| MECH-006 | Strain                    | $\varepsilon=\Delta L/L$                    |
| MECH-007 | Hooke's law               | $\sigma=E\varepsilon$                       |
| MECH-008 | Axial deformation         | $\Delta L=FL/(EA)$                          |
| MECH-009 | Stiffness                 | $k=F/\delta$                                |
| MECH-010 | Elastic energy            | $U=\tfrac12F\delta$                         |
| MECH-011 | Static friction limit     | $F_f\le\mu_sN$                              |
| MECH-012 | Sliding friction          | $F_f=\mu_kN$                                |
| MECH-013 | Mean contact pressure     | $p=F/A$                                     |

## F10. Strength of materials and failure criteria

Source for the whole area: textbook (general mechanics).

### STR-001. Shear modulus of an isotropic material

```math
G=\frac{E}{2(1+\nu)}
```

### STR-002. Von Mises equivalent stress

```math
\sigma_{\mathrm{VM}}=\sqrt{\frac{(\sigma_x-\sigma_y)^2+(\sigma_y-\sigma_z)^2+(\sigma_z-\sigma_x)^2}{2}+3(\tau_{xy}^2+\tau_{yz}^2+\tau_{zx}^2)}
```

### STR-003. In-plane principal stresses

```math
\sigma_{1,2}=\frac{\sigma_x+\sigma_y}{2}\pm\sqrt{\left(\frac{\sigma_x-\sigma_y}{2}\right)^2+\tau_{xy}^2}
```

### STR-004. Tresca criterion

```math
\sigma_{\mathrm{Tresca}}=\max(\lvert\sigma_1-\sigma_2\rvert,\lvert\sigma_2-\sigma_3\rvert,\lvert\sigma_3-\sigma_1\rvert)
```

### STR-005. Safety factor

```math
n=\frac{S_{\mathrm{limit}}}{\sigma_{\mathrm{equiv}}}
```

### STR-006. Allowable stress

```math
\sigma_{\mathrm{allow}}=\frac{S_{\mathrm{limit}}}{n_{\mathrm{required}}}
```

Caveat: the von Mises criterion is best suited to yielding of isotropic ductile metals. It must not be applied automatically to all plastics, brittle materials or orthotropic printed parts.

## F11. Beams, shafts, springs and buckling

Main sources for the area: MIT OpenCourseWare 2.001 Mechanics & Materials and 16.001 Materials and Structures (textbook (general mechanics)).

### BEAM-001–005. Cross-section properties

| #   | Cross-section                      | Area or geometric moment      |
| --- | ---------------------------------- | ----------------------------- |
| 001 | Rectangle                          | $A=bh$                        |
| 002 | Rectangle, second moment of area   | $I=bh^3/12$                   |
| 003 | Solid circle                       | $I=\pi d^4/64$                |
| 004 | Hollow circle                      | $I=\pi(D^4-d^4)/64$           |
| 005 | Circular shaft, polar moment       | $J=\pi(D^4-d^4)/32$           |

### BEAM-006. Bending stress

```math
\sigma_b=\frac{My}{I}
```

Maximum at the extreme fiber:

```math
\sigma_{\max}=\frac{Mc}{I}
```

### BEAM-007. Transverse shear in a beam

```math
\tau=\frac{VQ}{Ib}
```

For beam load cases, the checker takes the peak of $VQ/(Ib)$ over the height of each section, from the section
contours: $Q$ is the first moment about the centroid of the area on one side of the cut, $b$ the total material width
at the cut. It judges every height where the width changes, with the width on both sides of a step (the narrower one
governs), and the neutral axis. The load is split along the principal axes and the two peaks are combined as a root
sum of squares. The result is never below `1.5 V/A`. A solid rectangle gives `1.5 V/A`, a thin round tube tends to
`2 V/A`, and a thin web gives more. When the contours do not give the value, the case is INCONCLUSIVE.

Validity: the stress is the mean over the width $b$. It is below the real peak where walls of different thickness
share one cut, or where a thin wall is oblique to the principal axes.

### BEAM-008–011. Standard beam deflections

| #   | Case                                 | Maximum deflection                    |
| --- | ------------------------------------ | ------------------------------------- |
| 008 | Cantilever, end load                 | $\delta_{\max}=\dfrac{FL^3}{3EI}$     |
| 009 | Cantilever, distributed load         | $\delta_{\max}=\dfrac{wL^4}{8EI}$     |
| 010 | Two supports, central load           | $\delta_{\max}=\dfrac{FL^3}{48EI}$    |
| 011 | Two supports, distributed load       | $\delta_{\max}=\dfrac{5wL^4}{384EI}$  |

### BEAM-012. Shaft torsional stress

```math
\tau_{\max}=\frac{Tr}{J}
```

### BEAM-013. Shaft angle of twist

```math
\theta=\frac{TL}{GJ}
```

### BEAM-014. Combined bending and torsion

```math
\sigma_{\mathrm{VM}}=\sqrt{\sigma_b^2+3\tau^2}
```

> Review note: here $\tau$ must be the torsional shear stress only; transverse shear (BEAM-007) and axial stress are neglected, which is a common simplification for shafts but must be stated in the validity domain.

### BEAM-015. Euler buckling load

```math
P_{\mathrm{cr}}=\frac{\pi^2EI}{(KL)^2}
```

$K$ is the effective-length factor.

| Support type                    | Idealized K |
| ------------------------------- | ----------- |
| Both ends fixed                 | 0.5         |
| One end fixed, other pinned     | about 0.7   |
| Both ends pinned                | 1.0         |
| Cantilever                      | 2.0         |

Euler's formula holds for slender, elastically buckling members with the corresponding support conditions.

### BEAM-016. Slenderness ratio

```math
\lambda=\frac{KL}{r_g},\qquad r_g=\sqrt{\frac IA}
```

### SPR-001. Stiffness of a cylindrical helical spring

```math
k=\frac{Gd^4}{8D^3N_a}
```

### SPR-002. Spring deflection

```math
\delta=\frac Fk
```

### SPR-003. Wahl correction factor

```math
C=\frac Dd
```

```math
K_w=\frac{4C-1}{4C-4}+\frac{0.615}{C}
```

### SPR-004. Maximum shear stress in a spring

```math
\tau_{\max}=K_w\frac{8FD}{\pi d^3}
```

### SNAP-001. Deflection of a rectangular cantilever snap-fit

```math
\delta=\frac{4FL^3}{Ebh^3}
```

### SNAP-002. Maximum strain of a snap-fit

```math
\varepsilon_{\max}\approx\frac{3h\delta}{2L^2}
```

The last two formulas hold for small deformations and constant-section cantilevers. Large snap-fit deformations may need a nonlinear model.

## F12. Bolts, threads and mechanical joints

Main source for the area: NASA-RP-1228 (R. T. Barrett, NASA Fastener Design Manual), which covers tightening torque, joint loads, tension, shear, fatigue and thread stripping. Other formulas in the area: textbook (general mechanics).

### BOLT-001. Tensile stress area of a metric thread

The usual approximate model of an ISO metric thread:

```math
A_s\approx\frac{\pi}{4}(d-0.9382P)^2
```

### BOLT-002. Tensile stress

```math
\sigma_t=\frac{F_t}{A_s}
```

### BOLT-003. Bolt preload from tightening torque

```math
F_i=\frac{T}{Kd}
```

$K$ is a coefficient that lumps friction and thread conditions. It must not be assumed to be a constant 0.2 in all cases.

### BOLT-004. Axial bolt stiffness

```math
k_b\approx\frac{EA}{L}
```

For a bolt of non-uniform section:

```math
\frac1{k_b}=\sum_i\frac{L_i}{E_iA_i}
```

### BOLT-005. Distribution of external load

```math
C=\frac{k_b}{k_b+k_m}
```

```math
F_b=F_i+CF_{\mathrm{ext}}
```

### BOLT-006. Remaining clamp force

```math
F_m=F_i-(1-C)F_{\mathrm{ext}}
```

### BOLT-007. Joint separation load

```math
F_{\mathrm{sep}}=\frac{F_i}{1-C}
```

This model applies to an idealized linear preloaded joint up to the point of separation.

### BOLT-008. Slip protection

```math
F_{\mathrm{slip}}\le\mu N_{\mathrm{clamp}}
```

> Review note: $F_{\mathrm{slip}}$ is the slip capacity here ($\mu N_{\mathrm{clamp}}$); the check is that the applied transverse load is at most this capacity, and a safety factor is needed. The notation is ambiguous as written.

### BOLT-009. Thread engagement count

```math
N_{\mathrm{threads}}=\frac{L_e}{P}
```

### BOLT-010. Thread-stripping model (conservative minimum of two sources)

```math
F_{\mathrm{strip}}\approx\tau_{\mathrm{allow}}A_{\mathrm{shear}},\qquad A_{\mathrm{shear}}=\min\left(A_{\mathrm{H28}},A_{\mathrm{RP1228}}\right)
```

```math
A_{\mathrm{H28}}=\pi nL_eD\left[\frac{1}{2n}+0.57735\,(D-E)\right],\qquad A_{\mathrm{RP1228}}=\frac{\pi EL_e}{3},\qquad E=D-0.649519P,\quad n=\frac{1}{P}
```

$A_{\mathrm{H28}}$ is the internal-thread shear area of NBS Handbook H28 (1969) App. 5, at basic diameters ($E$ is the basic pitch diameter). $A_{\mathrm{RP1228}}$ is NASA RP-1228 (Barrett, 1990) p. 21, $P=\pi d_mF_sL/3$ with $d_m\approx$ pitch diameter, $F_s$ the material ultimate or yield shear stress and an empirical $1/3$ for thread mismatch ($1/2$ for perfectly mated threads). The checker puts its allowable shear (strength / safety) in place of $F_s$. The two differ by $A_{\mathrm{H28}}/A_{\mathrm{RP1228}}=2.625D/E$ (2.94 for M3x0.5), so RP-1228 governs; taking the minimum can only turn a pass into a failure. $E\le0$ is an input error. Neither model is calibrated for printed plastic threads; the true shear area depends on the thread profile, diameters, engagement length and materials, so the result stays ESTIMATED.

### BOLT-011. Bearing (contact) stress at a hole

```math
\sigma_{\mathrm{bearing}}\approx\frac{F}{td}
```

### BOLT-012. Pin in double shear

```math
\tau=\frac{F}{2A}
```

## F13. Bearings, contact and tribology

### BRG-001. Equivalent dynamic bearing load

```math
P=XF_r+YF_a
```

$X,Y$ depend on the bearing type and on manufacturer data. Source: ISO 281.

### BRG-002. Basic bearing rating life

```math
L_{10}=\left(\frac CP\right)^p
```

The result is in millions of revolutions. Ball bearings: $p=3$. Roller bearings: $p=10/3$. Source: ISO 281.

### BRG-003. Life in hours

```math
L_{10h}=\frac{10^6}{60n}\left(\frac CP\right)^p
```

Source: ISO 281.

### BRG-004. Modified rating life

```math
L_{nm}=a_1a_{\mathrm{ISO}}\left(\frac CP\right)^p
```

Source: ISO 281.

### BRG-005. Static safety factor

```math
s_0=\frac{C_0}{P_0}
```

Source: ISO 76. The normative basis of these formulas is ISO 281 and ISO 76 plus the catalogs of the specific bearing manufacturers.

### CONT-001. Hertz effective elastic modulus

```math
\frac1{E^*}=\frac{1-\nu_1^2}{E_1}+\frac{1-\nu_2^2}{E_2}
```

### CONT-002. Effective radius of two convex spherical surfaces

```math
\frac1{R^*}=\frac1{R_1}+\frac1{R_2}
```

### CONT-003. Hertz contact radius

```math
a=\left(\frac{3FR^*}{4E^*}\right)^{1/3}
```

### CONT-004. Maximum contact pressure

```math
p_0=\frac{3F}{2\pi a^2}
```

These Hertz formulas are for idealized elastic, small-contact-zone, non-conforming spherical contact. They are not a universal formula for all bearing contacts. Source: textbook (general mechanics), Hertz contact theory.

### WEAR-001. Archard wear model

```math
V_w=K\frac{Fs}{H}
```

$K$ is an experimentally determined wear coefficient, $s$ is the sliding distance and $H$ is the material hardness. Source: textbook (general mechanics).

## F14. Gears and mechanical drives

Highly relevant to this project, because the repository already documents cases of wrong gear center distance and jamming.

### GEAR-001–008. Standard involute geometry

| #   | Calculation                    | Formula                    |
| --- | ------------------------------ | -------------------------- |
| 001 | Module                         | $m=d/z$                    |
| 002 | Pitch diameter                 | $d=mz$                     |
| 003 | Circular pitch                 | $p=\pi m$                  |
| 004 | Base diameter                  | $d_b=d\cos\alpha$          |
| 005 | Standard outside diameter      | $d_a=m(z+2)$               |
| 006 | Standard root diameter         | $d_f=m(z-2.5)$             |
| 007 | Standard center distance       | $a_0=m(z_1+z_2)/2$         |
| 008 | Absolute transmission ratio    | $i=z_2/z_1$                |

The diameter formulas are for standard, uncorrected external spur gears with a full-depth tooth profile. Source: ISO 6336; KHK Gear Technical Reference.

### GEAR-009. Involute function

```math
\operatorname{inv}(\alpha)=\tan\alpha-\alpha
```

The angle is in radians.

### GEAR-010. Involute coordinates

```math
x=r_b(\cos t+t\sin t)
```

```math
y=r_b(\sin t-t\cos t)
```

### GEAR-011. Working pressure angle

For a pair of corrected external spur gears under standard design conditions:

```math
\operatorname{inv}(\alpha_w)=\operatorname{inv}(\alpha)+\frac{2(x_1+x_2)\tan\alpha}{z_1+z_2}
```

$x_1,x_2$ are the profile shift coefficients.

### GEAR-012. Corrected center distance

```math
a=a_0\frac{\cos\alpha}{\cos\alpha_w}
```

For BOSL2, the `gear_dist()` results of the specific library version must also be checked, including automatic profile correction and other arguments. Source: BOSL2 gears documentation.

### GEAR-013. Minimum tooth count without undercut

For an uncorrected standard gear with addendum coefficient 1:

```math
z_{\min}\approx\frac2{\sin^2\alpha}
```

### GEAR-014. Tangential tooth force

```math
F_t=\frac{2T}{d_w}
```

### GEAR-015. Radial force

```math
F_r=F_t\tan\alpha_w
```

> Review note: this form is for spur gears. For helical gears the radial force is $F_t\tan\alpha_n/\cos\beta$ (equivalently $F_t\tan\alpha_t$ with the transverse pressure angle).

### GEAR-016. Axial force of a helical gear

```math
F_a=F_t\tan\beta
```

### GEAR-017. Ratio of angular velocities

For a pair of external gears:

```math
\omega_2=-\omega_1\frac{z_1}{z_2}
```

### GEAR-018. Output torque

```math
T_2=\eta iT_1
```

### GEAR-019. Contact ratio

For a pair of external involute spur gears:

```math
\varepsilon_\alpha=\frac{\sqrt{r_{a1}^2-r_{b1}^2}+\sqrt{r_{a2}^2-r_{b2}^2}-a\sin\alpha_w}{\pi m\cos\alpha}
```

### GEAR-020. Simplified Lewis tooth bending stress

```math
\sigma_b\approx\frac{F_t}{bmY}
```

$Y$ must be the Lewis form factor appropriate to the module-based convention in use.

The Lewis method is only an initial estimate. A full normative gear strength analysis needs the ISO 6336 tooth-root, surface-fatigue and other load factors.

Required sources: ISO 6336; BOSL2 gears documentation; KHK Gear Technical Reference.

## F15. Kinematics and mechanism motion

| ID      | Calculation                       | Formula                                              | Source |
| ------- | --------------------------------- | ---------------------------------------------------- | ------ |
| KIN-001 | Linear displacement               | $x=x_0+vt$                                           | textbook (general mechanics) |
| KIN-002 | Displacement, constant acceleration | $x=x_0+v_0t+\frac12at^2$                           | textbook (general mechanics) |
| KIN-003 | Velocity                          | $v=v_0+at$                                           | textbook (general mechanics) |
| KIN-004 | Angular displacement              | $\theta=\theta_0+\omega_0t+\frac12\alpha t^2$        | textbook (general mechanics) |
| KIN-005 | RPM to rad/s                      | $\omega=2\pi n/60$                                   | textbook (general mechanics) |
| KIN-006 | Tangential velocity               | $v=\omega r$                                         | textbook (general mechanics) |
| KIN-007 | Centripetal acceleration          | $a_c=\omega^2r$                                      | textbook (general mechanics) |
| KIN-008 | Tangential acceleration           | $a_t=\alpha r$                                       | textbook (general mechanics) |
| KIN-009 | Lead-screw displacement           | $x=l\theta/(2\pi)$                                   | textbook (general mechanics) |
| KIN-010 | Lead-screw speed                  | $v=ln/60$                                            | textbook (general mechanics) |

For lead screws, $l$ is the lead (travel per revolution), which for a multi-start thread differs from the thread pitch.

### KIN-011. Homogeneous transformation

```math
T=\begin{bmatrix}R&\mathbf t\\ 0&1\end{bmatrix}
```

### KIN-012. Kinematic chain

```math
T_{\mathrm{end}}=T_1T_2\cdots T_n
```

### KIN-013. Kinematic Jacobian

```math
\dot{\mathbf x}=J(\mathbf q)\dot{\mathbf q}
```

### KIN-014. Transforming loads to joints

```math
\boldsymbol\tau=J^T\mathbf W
```

### KIN-015. Singular configuration detection

```math
J=U\Sigma V^T
```

```math
\kappa(J)=\frac{\sigma_{\max}}{\sigma_{\min}}
```

Singularity assessment must consider the matrix rank, the scaling of the physical units and the numerical tolerance.

Source for KIN-011 to KIN-015: Lynch & Park, Modern Robotics: Mechanics, Planning, and Control.

## F16. Dynamics, motors and actuators

| ID      | Calculation                              | Formula                                              | Source |
| ------- | ---------------------------------------- | ---------------------------------------------------- | ------ |
| DYN-001 | Newton's second law                      | $\mathbf F=m\mathbf a$                               | textbook (general mechanics) |
| DYN-002 | Torque about a fixed principal axis      | $T=I\alpha$                                          | textbook (general mechanics) |
| DYN-003 | Torque of the weight force               | $\mathbf T_g=\mathbf r\times m\mathbf g$             | textbook (general mechanics) |
| DYN-004 | Linear kinetic energy                    | $E_k=mv^2/2$                                         | textbook (general mechanics) |
| DYN-005 | Rotational kinetic energy                | $E_r=\boldsymbol\omega^T I\boldsymbol\omega/2$       | textbook (general mechanics) |
| DYN-006 | Mechanical power                         | $P=Fv$                                               | textbook (general mechanics) |
| DYN-007 | Rotational power                         | $P=T\omega$                                          | textbook (general mechanics) |
| DYN-008 | Efficiency                               | $\eta=P_{\mathrm{out}}/P_{\mathrm{in}}$              | textbook (general mechanics) |
| DYN-009 | Gearbox reflected inertia                | $I_{\mathrm{ref}}=I_{\mathrm{load}}/i^2$             | textbook (general mechanics) |
| DYN-010 | Lead-screw torque                        | $T=Fl/(2\pi\eta)$                                    | textbook (general mechanics) |
| DYN-011 | Idealized braking time                   | $t=v/a$                                              | textbook (general mechanics) |
| DYN-012 | Idealized braking distance               | $s=v^2/(2a)$                                         | textbook (general mechanics) |

> Review note (DYN-009, DYN-010): DYN-009 is correct only if $i$ is defined as the speed reduction ratio (input speed over output speed). DYN-010 is the driving torque (raising a load); the back-driving case uses a different efficiency expression.

### DYN-013. Rigid-body rotation equation

```math
\boldsymbol\tau=I\dot{\boldsymbol\omega}+\boldsymbol\omega\times(I\boldsymbol\omega)
```

Source: Lynch & Park, Modern Robotics.

### DYN-014. General mechanism dynamics

```math
M(q)\ddot q+C(q,\dot q)\dot q+g(q)+f(q,\dot q)=\tau
```

A long-term direction for robot, CNC and complex-drive analysis. Source: Lynch & Park, Modern Robotics.

### DYN-015. Required RMS motor torque

```math
T_{\mathrm{RMS}}=\sqrt{\frac{\sum_i T_i^2t_i}{\sum_i t_i}}
```

Motor selection must also assess peak torques, the speed–torque characteristic, supply limits and the thermal regime. Source: textbook (general mechanics).

## F17. Finite element analysis (FEA)

One of the most complex parts of the system.

### FEA-001. Static equilibrium in a continuum

```math
\nabla\cdot\boldsymbol\sigma+\mathbf b=0
```

### FEA-002. Small-strain tensor

```math
\boldsymbol\varepsilon=\frac12(\nabla\mathbf u+\nabla\mathbf u^T)
```

### FEA-003. Material constitutive equation

```math
\boldsymbol\sigma=D\boldsymbol\varepsilon
```

### FEA-004. Isotropic elastic constants

```math
\lambda=\frac{E\nu}{(1+\nu)(1-2\nu)}
```

```math
\mu=G=\frac{E}{2(1+\nu)}
```

### FEA-005. Isotropic elasticity matrix

Using engineering shear strains:

```math
D=\begin{bmatrix}\lambda+2\mu&\lambda&\lambda&0&0&0\\ \lambda&\lambda+2\mu&\lambda&0&0&0\\ \lambda&\lambda&\lambda+2\mu&0&0&0\\ 0&0&0&\mu&0&0\\ 0&0&0&0&\mu&0\\ 0&0&0&0&0&\mu\end{bmatrix}
```

### FEA-006. Tetrahedron volume

```math
V_e=\frac16\left\lvert\det(\mathbf b-\mathbf a,\ \mathbf c-\mathbf a,\ \mathbf d-\mathbf a)\right\rvert
```

The implementation must also check the sign of the oriented determinant and degeneracies.

### FEA-007. Displacement interpolation

```math
\mathbf u(x)=\sum_{i=1}^{4}N_i(x)\mathbf u_i
```

### FEA-008. Element strains

```math
\boldsymbol\varepsilon_e=B_e\mathbf u_e
```

### FEA-009. Element stiffness matrix

```math
K_e=\int_{V_e}B_e^TDB_e\,dV
```

For a linear tetrahedron with a constant material matrix:

```math
K_e=V_eB_e^TDB_e
```

### FEA-010. Assembly of the global stiffness matrix

```math
K=\sum_e A_e^TK_eA_e
```

### FEA-011. Global FEA equation

```math
K\mathbf u=\mathbf F
```

### FEA-012. Element stresses

```math
\boldsymbol\sigma_e=DB_e\mathbf u_e
```

### FEA-013. Elastic energy

```math
U=\frac12\mathbf u^TK\mathbf u
```

### FEA-014. Residual of the numerical solution

```math
\mathbf r=\mathbf F_f-K_{ff}\mathbf u_f-K_{fc}\mathbf u_c
```

The residual is evaluated on the free degrees of freedom; support reactions are checked separately.

### FEA-015. Relative residual

```math
r_{\mathrm{rel}}=\frac{\lVert\mathbf r\rVert}{\lVert\mathbf F_f-K_{fc}\mathbf u_c\rVert}
```

For a zero denominator an absolute criterion is needed.

### FEA-016. Mesh convergence estimate

```math
e_h=\frac{\lvert Q_h-Q_{h/2}\rvert}{\lvert Q_{h/2}\rvert}
```

### FEA-017. Richardson extrapolation

```math
Q_{\mathrm{ext}}=Q_{h/2}+\frac{Q_{h/2}-Q_h}{2^p-1}
```

$p$ is a justified convergence order of the method. Valid in the asymptotic convergence range, for a mesh refinement ratio of 2.

### FEA-018. Experimental model error

```math
e_{\mathrm{validation}}=Q_{\mathrm{simulation}}-Q_{\mathrm{experiment}}
```

### Required FEA benchmarks

| Benchmark                     | What it checks                        |
| ----------------------------- | ------------------------------------- |
| Uniformly stretched bar       | Displacements and stresses            |
| Cantilever beam               | Bending deformations                  |
| Twisted shaft                 | Shear stresses                        |
| Patch test                    | Reproduction of constant strain       |
| Plate with a hole             | Stress concentration                  |
| Thick-walled cylinder         | Radial and hoop stresses              |
| Rigid-body motion             | Zero strain energy                    |
| Free, unconstrained model     | Singular-system diagnostics           |

Sources: analytical stiffness matrices for tetrahedral elements (Comput. Methods Appl. Mech. Eng. article cited in the catalog); NASA-STD-7009B; NASA-HDBK-7009. Textbook (general mechanics) for FEA-001 to FEA-005.

## F18. Vibration and modal analysis

Source for the area: textbook (general mechanics), classical vibration theory.

### MODAL-001. Natural frequency of a single degree of freedom system

```math
\omega_n=\sqrt{\frac km}
```

```math
f_n=\frac1{2\pi}\sqrt{\frac km}
```

### MODAL-002. Damping ratio

```math
\zeta=\frac{c}{2\sqrt{km}}
```

### MODAL-003. Damped natural frequency

```math
\omega_d=\omega_n\sqrt{1-\zeta^2}
```

Valid for $0\le\zeta<1$.

### MODAL-004. Dynamic FEA equation

```math
M\ddot{\mathbf u}+C\dot{\mathbf u}+K\mathbf u=\mathbf F(t)
```

### MODAL-005. Modal frequency computation

```math
K\boldsymbol\phi=\omega^2M\boldsymbol\phi
```

### MODAL-006. Rayleigh quotient

```math
\omega^2\approx\frac{\boldsymbol\phi^TK\boldsymbol\phi}{\boldsymbol\phi^TM\boldsymbol\phi}
```

### MODAL-007. Gear mesh frequency

```math
f_{\mathrm{mesh}}=\frac{zn}{60}
```

### MODAL-008. Dynamic amplification factor

For a single-degree-of-freedom harmonic force model:

```math
DAF=\frac1{\sqrt{(1-r^2)^2+(2\zeta r)^2}}
```

```math
r=\frac{\omega}{\omega_n}
```

Example: the DAF peak grows as damping falls (curves for $\zeta=0.05$ and $\zeta=0.2$ in the original interactive plot, $r$ from 0 to 2).

This analysis is needed for CNC machine frames, motor mounts, robot manipulators and other moving mechanisms.

## F19. Fatigue, cyclic loading and durability

Main sources for the area: Shigley's Mechanical Engineering Design, ASTM E466, ASTM E606/E606M, ASTM E1049.

### FAT-001. Mean stress

```math
\sigma_m=\frac{\sigma_{\max}+\sigma_{\min}}2
```

### FAT-002. Stress amplitude

```math
\sigma_a=\frac{\sigma_{\max}-\sigma_{\min}}2
```

### FAT-003. Load cycle ratio

```math
R=\frac{\sigma_{\min}}{\sigma_{\max}}
```

### FAT-004. Modified Goodman criterion

```math
\frac{\sigma_a}{S_e}+\frac{\sigma_m}{S_u}\le\frac1n
```

For fatigue cases with normal and shear mean stress, the implementation uses the equivalent mean
`hypot(Kf * max(sigma_m, 0), sqrt(3) * Kfs * tau_m)`. Thus compressive normal mean is dropped,
while mean shear always contributes. The first-cycle yield check retains the full equivalent mean
`hypot(Kf * sigma_m, sqrt(3) * Kfs * tau_m)`.

### FAT-005. Soderberg criterion

```math
\frac{\sigma_a}{S_e}+\frac{\sigma_m}{S_y}\le\frac1n
```

### FAT-006. Gerber criterion

Limit curve:

```math
\frac{\sigma_a}{S_e}+\left(\frac{\sigma_m}{S_u}\right)^2=1
```

### FAT-007. ASME elliptic criterion

```math
\left(\frac{\sigma_a}{S_e}\right)^2+\left(\frac{\sigma_m}{S_y}\right)^2=\frac1{n^2}
```

The Goodman, Soderberg and Gerber curves are idealized limit curves for positive mean stress.

### FAT-008. Marin corrections

```math
S_e=k_ak_bk_ck_dk_ek_fS'_e
```

The factors must be determined for the specific material, surface, size, loading, temperature and required reliability.

### FAT-009. Fatigue stress concentration

```math
K_f=1+q(K_t-1)
```

### FAT-010. Basquin model

```math
\sigma_a=\sigma'_f(2N_f)^b
```

For `fatigue_life`, Shigley's S-N form is `S_f = a N^b` (Eq. 6-13), with `a = (f S_ut)^2/S_e` (Eq. 6-14), `b = -(1/3) log10(f S_ut/S_e)` (Eq. 6-15), and `N = (S_f/a)^(1/b)` (Eq. 6-16). This is the docs' `sigma'_f (2N)^b` form with `a = sigma'_f 2^b`.

### FAT-011. Palmgren–Miner cumulative damage

```math
D=\sum_i\frac{n_i}{N_i}
```

For repeated duty cycles, `D = required_repetitions * sum_i(n_i/N_i)` and `life_repetitions = 1/sum_i(n_i/N_i)`.

Nominal failure criterion:

```math
D\ge1
```

Miner's rule ignores load-sequence and material-history effects, so it is not an absolute durability guarantee.

> Review note (FAT-006): the Gerber line is written as the limit curve ($n=1$), while FAT-004 and FAT-005 include the safety factor $n$; to use FAT-006 with a safety factor the form is $n\sigma_a/S_e+(n\sigma_m/S_u)^2=1$.

## F20. Thermal analysis

Relevant in the future for `scad-thermal`, bearing joints, CNC accuracy and electronics enclosures. Source for the area: textbook (general mechanics), classical heat transfer.

| ID        | Calculation                       | Formula                                 |
| --------- | --------------------------------- | --------------------------------------- |
| THERM-001 | Linear thermal expansion          | $\Delta L=\alpha L_0\Delta T$           |
| THERM-002 | Thermal strain                    | $\varepsilon_T=\alpha\Delta T$          |
| THERM-003 | Stress in a fully constrained bar | $\sigma=-E\alpha\Delta T$               |
| THERM-004 | Heat quantity                     | $Q=mc_p\Delta T$                        |
| THERM-005 | Fourier heat flux                 | $\mathbf q=-k\nabla T$                  |
| THERM-006 | Conduction through a wall         | $\dot Q=kA\Delta T/L$                   |
| THERM-007 | Convection                        | $\dot Q=hA(T_s-T_\infty)$               |
| THERM-008 | Thermal resistance                | $R_{\mathrm{th}}=L/(kA)$                |
| THERM-009 | Temperature difference            | $\Delta T=\dot QR_{\mathrm{th}}$        |
| THERM-010 | Thermal diffusivity               | $a=k/(\rho c_p)$                        |

### THERM-011. Thermal radiation

For a surface radiating to a large isothermal environment under the corresponding assumptions:

```math
\dot Q=\epsilon\sigma_{\mathrm{SB}}A\left(T_s^4-T_{\mathrm{sur}}^4\right)
```

Temperatures in kelvin.

### THERM-012. Transient heat equation

```math
\rho c_p\frac{\partial T}{\partial t}=\nabla\cdot(k\nabla T)+\dot q_v
```

### THERM-013. Thermomechanical material model

```math
\boldsymbol\sigma=D(\boldsymbol\varepsilon-\boldsymbol\varepsilon_T)
```

### THERM-014. Temperature effect on shaft-hole clearance

```math
C(T)=D_0(1+\alpha_D\Delta T_D)-d_0(1+\alpha_d\Delta T_d)
```

The catalog recommends including this formula before full thermal FEA, because it is easy to implement and directly useful for mechanical designs.

## F21. Signed distance fields, voxel and cavity analysis

### SDF-001. Signed distance field

```math
\phi(\mathbf x)=s(\mathbf x)\min_{\mathbf y\in\partial\Omega}\lVert\mathbf x-\mathbf y\rVert
```

Chosen convention: $\phi<0$ inside the body, $\phi=0$ on the surface, $\phi>0$ outside. Source: textbook (general mechanics).

### SDF-002. Generalized winding number

```math
w(\mathbf p)=\frac1{4\pi}\sum_i\Omega_i(\mathbf p)
```

Source: Jacobson et al. (2013).

### SDF-003. Solid angle of a triangle

Let $\mathbf a,\mathbf b,\mathbf c$ be the triangle vertices as vectors relative to the point $\mathbf p$:

```math
\Omega=2\operatorname{atan2}\left(\det(\mathbf a,\mathbf b,\mathbf c),\,D\right)
```

```math
D=\lVert\mathbf a\rVert\lVert\mathbf b\rVert\lVert\mathbf c\rVert+(\mathbf a\cdot\mathbf b)\lVert\mathbf c\rVert+(\mathbf b\cdot\mathbf c)\lVert\mathbf a\rVert+(\mathbf c\cdot\mathbf a)\lVert\mathbf b\rVert
```

For a properly oriented, closed, embedded surface the winding number is normally 1 inside and 0 outside. For messy meshes the results must be interpreted with care. Source: Jacobson et al. (2013).

### SDF-004. Voxel volume

```math
V_{\mathrm{voxel}}=h_xh_yh_z
```

### SDF-005. Volume of a discretized body

```math
V\approx N_{\mathrm{occupied}}h_xh_yh_z
```

### SDF-006. Maximum distance from voxel center to corner

```math
e_{\mathrm{cell}}=\frac12\sqrt{h_x^2+h_y^2+h_z^2}
```

For a cubic voxel:

```math
e_{\mathrm{cell}}=\frac{\sqrt3}{2}h
```

This is a geometric bound for a single cell, not an automatic error guarantee for the whole voxel algorithm.

### SDF-007. Approximate local thickness analysis

Under certain medial-axis interpretations:

```math
t(\mathbf x)=2\lvert\phi(\mathbf x)\rvert
```

This is the diameter of the inscribed sphere on the medial axis, not a universal wall thickness at any point of the object.

### SDF-008. SDF Boolean operations

```math
\phi_{A\cup B}=\min(\phi_A,\phi_B)
```

```math
\phi_{A\cap B}=\max(\phi_A,\phi_B)
```

```math
\phi_{A\setminus B}=\max(\phi_A,-\phi_B)
```

These operations describe the sign and the zero surface correctly, but the result is not necessarily an exact Euclidean signed distance field.

Main source: Jacobson et al. (2013), "Robust Inside-Outside Segmentation Using Generalized Winding Numbers"; SDF approximation literature. Source for SDF-004 to SDF-008: textbook (general mechanics).

## F22. 3D printing and orthotropic materials

Manufacturer documentation confirms that permissible overhangs and wall thickness depend on the nozzle and the specific print parameters (Prusa Knowledge Base). Source for PRINT-001 to PRINT-009: textbook (general mechanics).

### PRINT-001. Number of layers

For a constant layer height:

```math
N=\left\lceil\frac Hh\right\rceil
```

### PRINT-002. Approximate number of perimeters

```math
N_p\approx\frac{t_{\mathrm{wall}}}{w_e}
```

The slicer must confirm the real toolpath structure.

### PRINT-003. Horizontal layer offset

If $\theta$ is measured from the vertical:

```math
\Delta x=h\tan\theta
```

### PRINT-004. Nominal overlap of adjacent layers

For a simplified extrudate of uniform width:

```math
w_{\mathrm{overlap}}\approx\max(0,w_e-\Delta x)
```

### PRINT-005. Volumetric material flow

```math
\dot V=A_ev
```

With a rectangular extrudate approximation:

```math
\dot V\approx w_ehv
```

### PRINT-006. Volume of filament used

```math
V_f=\frac{\pi d_f^2}{4}L_f
```

### PRINT-007. Approximate part mass

```math
m\approx\rho\left(V_{\mathrm{shell}}+\phi_{\mathrm{infill}}V_{\mathrm{core}}\right)
```

### PRINT-008. Shrinkage compensation

For a uniform directional shrinkage coefficient:

```math
L_{\mathrm{CAD}}=\frac{L_{\mathrm{target}}}{1-s}
```

### PRINT-009. Print time

```math
t\approx\sum_i\frac{L_i}{v_i}+t_{\mathrm{overhead}}
```

Real time depends on acceleration, corners, retractions and printer control.

### ORTHO-001. Orthotropic compliance matrix

FDM parts need three principal material directions. In an orthotropic model the material properties depend on direction.

```math
\boldsymbol\varepsilon=S\boldsymbol\sigma
```

```math
S=\begin{bmatrix}1/E_1&-\nu_{21}/E_2&-\nu_{31}/E_3&0&0&0\\ -\nu_{12}/E_1&1/E_2&-\nu_{32}/E_3&0&0&0\\ -\nu_{13}/E_1&-\nu_{23}/E_2&1/E_3&0&0&0\\ 0&0&0&1/G_{23}&0&0\\ 0&0&0&0&1/G_{13}&0\\ 0&0&0&0&0&1/G_{12}\end{bmatrix}
```

Source: Tröger et al. (2024).

### ORTHO-002. Constitutive stiffness matrix

```math
D=S^{-1}
```

Source: Tröger et al. (2024).

### ORTHO-003. Reciprocity of Poisson's ratios

```math
\frac{\nu_{ij}}{E_i}=\frac{\nu_{ji}}{E_j}
```

Source: Tröger et al. (2024).

### ORTHO-004. Physical stability of the material model

```math
\boldsymbol\varepsilon^TD\boldsymbol\varepsilon>0
```

For all nonzero strains. The implementation must check symmetry and positive definiteness of the matrix. Source: Tröger et al. (2024).

Particularly important scientific source: Tröger et al. (2024), "Identification, uncertainty quantification and validation of orthotropic material properties for additively manufactured polymers", Mechanics of Materials, which covers experimental identification of orthotropic properties, uncertainty and validation.

## F23. CNC milling and manufacturing verification

Source for the area: Sandvik Coromant, Milling formulas and definitions.

| ID      | Calculation                      | Formula                                           |
| ------- | -------------------------------- | ------------------------------------------------- |
| CNC-001 | Cutting speed, m/min             | $v_c=\pi Dn/1000$                                 |
| CNC-002 | Spindle speed, rpm               | $n=1000v_c/(\pi D)$                               |
| CNC-003 | Feed rate, mm/min                | $v_f=f_zz_cn$                                     |
| CNC-004 | Material removal rate, mm³/min   | $Q=a_pa_ev_f$                                     |
| CNC-005 | Approximate cutting power, kW    | $P_c=a_pa_ev_fk_c/(60\cdot10^6)$                  |
| CNC-006 | Torque, Nm                       | $T=P_c\cdot1000/\omega$                           |
| CNC-007 | Tool length-to-diameter ratio    | $\lambda=L/D$                                     |
| CNC-008 | Minimum inside corner radius     | $r_{\mathrm{corner}}\ge r_{\mathrm{tool}}$        |

> Review note (CNC-005, CNC-006): the units are only consistent with $a_p,a_e$ in mm, $v_f$ in mm/min and $k_c$ in N/mm² for $P_c$ in kW; CNC-006 then needs $\omega$ in rad/s so that $P_c\cdot1000$ is in W.

### CNC-009. Scallop height left by a ball-end mill

For an idealized cross-section on a flat surface:

```math
h_s=R-\sqrt{R^2-(s/2)^2}
```

### CNC-010. Maximum permitted stepover

```math
s=2\sqrt{2Rh_s-h_s^2}
```

These formulas are needed to assess accuracy and surface quality.

## F24. Sheet metal and welding analysis

### SHEET-001. Bend allowance

```math
BA=\theta(R+Kt)
```

### SHEET-002. Outside setback

```math
OSSB=(R+t)\tan\frac\theta2
```

### SHEET-003. Bend deduction

```math
BD=2\,OSSB-BA
```

### SHEET-004. Flat-pattern length

When two corresponding outside flange dimensions are used:

```math
L_{\mathrm{flat}}=L_1+L_2-BD
```

### SHEET-005. Bend radius ratio

```math
r_t=\frac Rt
```

The minimum permitted ratio depends on the material, its temper, the rolling direction and the manufacturing technology. The K factor must be determined from the real bending technology or from manufacturer data. Source: textbook (general mechanics); calibrated bend tables from the manufacturer.

> Review note (SHEET-001, SHEET-002): $\theta$ must be the bend (deflection) angle in radians for BA and the same bend angle in SHEET-002; confusing it with the included angle ($\pi-\theta$) is a common error and is not stated in the catalog.

### WELD-001. Theoretical effective throat of an equal-leg fillet weld

```math
a=\frac{s}{\sqrt2}\approx0.707s
```

### WELD-002. Effective weld area

```math
A_w=aL_{\mathrm{eff}}
```

### WELD-003. Mean shear stress

```math
\tau=\frac F{A_w}
```

### WELD-004. Simplified bending stress of a weld group

```math
\sigma=\frac{Mc}{I_w}
```

The line-group implementation resolves out-of-plane bending in the principal axes of the line
second-moment matrix. A collinear group can resist bending along its line, but a moment about the
line's own axis has no resistance in this model and is reported as FAIL.

### WELD-005. Combined nominal stress

```math
\sigma_{\mathrm{eq}}=\sqrt{\sigma^2+3\tau^2}
```

> Review note: this is a simplified nominal combination. EN 1993-1-8 uses separate components for fillet welds (a combination of normal and shear stress with additional strength limits), so this form must not be used for normative checks.

Normative checks of welded structures need the criteria of specific standards, for example EN 1993-1-8, EN 1993-1-9 and the corresponding AWS D1.1 provisions.

## F25. Parametric optimization and sensitivity analysis

Source for the area: textbook (general mechanics), standard optimization theory.

### OPT-001. Optimization problem

```math
\min_{\mathbf x}f(\mathbf x)
```

Subject to the constraints:

```math
g_i(\mathbf x)\le0
```

```math
h_j(\mathbf x)=0
```

### OPT-002. Minimizing structural mass

```math
\min_{\mathbf x}\sum_i\rho_iV_i(\mathbf x)
```

### OPT-003. Central-difference sensitivity

```math
\frac{\partial f}{\partial x_i}\approx\frac{f(\mathbf x+h\mathbf e_i)-f(\mathbf x-h\mathbf e_i)}{2h}
```

### OPT-004. Normalized sensitivity

```math
S_i=\frac{x_i}{f}\frac{\partial f}{\partial x_i}
```

### OPT-005. Constraint margin

For example, for a maximum stress requirement:

```math
m_\sigma=\sigma_{\mathrm{allow}}-\sigma_{\mathrm{actual}}
```

### OPT-006. Pareto dominance

Solution A dominates B if:

```math
f_i(A)\le f_i(B)\quad\forall i
```

and the inequality is strict for at least one objective function.

### OPT-007. Structural stiffness optimization

In a linear model:

```math
C=\mathbf F^T\mathbf u
```

Minimizing this quantity (compliance) increases the stiffness for the declared loads. This is the basis of the future `scad-optimization` functionality.

## F26. Quality metrics of the verifier itself

These formulas are treated as equally important as the mechanics and geometry formulas. Source for VER-001 to VER-010: textbook (general mechanics), standard classification metrics.

| ID      | Metric                                | Formula                                        |
| ------- | ------------------------------------- | ---------------------------------------------- |
| VER-001 | Defect detection (recall)             | $TP/(TP+FN)$                                   |
| VER-002 | Diagnostic precision                  | $TP/(TP+FP)$                                   |
| VER-003 | Missed-defect rate                    | $FN/(TP+FN)$                                   |
| VER-004 | False-alarm rate                      | $FP/(FP+TN)$                                   |
| VER-005 | F1 score                              | $2PR/(P+R)$                                    |
| VER-006 | Mutation score                        | $N_{\mathrm{killed}}/N_{\mathrm{eligible}}$    |
| VER-007 | Coverage of verified requirements     | $N_{\mathrm{verified}}/N_{\mathrm{required}}$  |
| VER-008 | Performance speedup                   | $S=t_{\mathrm{old}}/t_{\mathrm{new}}$          |
| VER-009 | Parallel execution efficiency         | $\eta=S/N_{\mathrm{workers}}$                  |

Defect detection is treated as the positive result, therefore:

- TP: a real defect was detected.
- TN: a good model was correctly accepted.
- FP: a false alarm.
- FN: a real defect that was missed.

Example (benchmark): for the previously documented `scad-rust` benchmark of 35 defects and 9 control models, with all defects detected (TP = 35), all clean models accepted (TN = 9) and no false FAIL (FP = 0) or false PASS (FN = 0): recall 100.00 %, precision 100.00 %, false PASS 0.00 %, false FAIL 0.00 %. By STAT-012 such a result on 35 defects does not mean a zero miss probability (the 95 % upper bound on the miss rate is about $3/35\approx8.6\,\%$).

### VER-010. Amdahl's law

```math
S(N)=\frac1{(1-p)+p/N}
```

$p$ is the fraction of work executed in parallel. This formula helps decide whether it is worthwhile to optimize the CPU, GPU, distributed executors, rendering or the test infrastructure. Source: textbook (general mechanics).

### VER-011. Metamorphic testing invariants

| Operation                           | Required relation                  |
| ----------------------------------- | ---------------------------------- |
| Translation of geometry             | $V'=V$                             |
| Rigid rotation                      | $d'=d$                             |
| Uniform scaling                     | $V'=s^3V$                          |
| Area scaling                        | $A'=s^2A$                          |
| Mass scaling at constant density    | $m'=s^3m$                          |
| Inertia scaling                     | $I'=s^5I$                          |
| Doubling the load in linear FEA     | $u'=2u$                            |
| Commutativity of Boolean union      | $A\cup B=B\cup A$                  |
| Difference of a body with itself    | $A\setminus A=\varnothing$         |
| Distance symmetry                   | $d(A,B)=d(B,A)$                    |

These invariants are an excellent basis for automatically generated Rust tests. Method: Chen et al. (2018); the individual relations are textbook.

> Review note: $I'=s^5I$ holds for the mass moment of inertia at constant density; for the area moment of inertia (BEAM-001–005) the scaling is $s^4$. The table row should say "mass moment of inertia".

## Sources

Sources: see [literature-review.md](literature-review.md).

Not all of the standards named in this catalog are freely available. Normative formulas, coefficient tables and special exceptions must be checked against the legally available text of the specific edition of the standard.

## Registry proposal (Engineering Formula Registry)

The catalog recommends not keeping formulas only in a Markdown document, but building a formal, machine-readable formula registry, the **Engineering Formula Registry**.

```
scad-rust/
├── research/
│   ├── bibliography.toml
│   └── standards.toml
│
├── formulas/
│   ├── geometry/
│   ├── topology/
│   ├── numerical/
│   ├── mass_properties/
│   ├── collisions/
│   ├── ccd/
│   ├── tolerances/
│   ├── statistics/
│   ├── mechanics/
│   ├── strength/
│   ├── fasteners/
│   ├── bearings/
│   ├── gears/
│   ├── kinematics/
│   ├── dynamics/
│   ├── fea/
│   ├── modal/
│   ├── fatigue/
│   ├── thermal/
│   ├── sdf/
│   ├── additive/
│   ├── cnc/
│   ├── sheet_metal/
│   ├── welding/
│   └── verification/
│
├── specifications/
├── benchmarks/
└── scad-modeler/rust/
```

### Example specification of one formula

```toml
id = "BEAM-006"
name = "Elastic beam bending stress"
version = "1.0.0"

equation = "sigma = M * y / I"

source = "MIT Mechanics and Materials I"
source_url = "https://ocw.mit.edu/courses/2-001-mechanics-materials-i-fall-2006/pages/lecture-notes/"

assumptions = [
  "linear_elastic_material",
  "small_deformation",
  "valid_beam_theory",
  "positive_section_inertia"
]

[inputs]
M = "N_mm"
y = "mm"
I = "mm4"

[output]
sigma = "MPa"

[validation]
reject_nan = true
reject_infinity = true
require_positive_inertia = true

[[test]]
M = 1000.0
y = 5.0
I = 1000.0
expected_sigma = 5.0

[[negative_test]]
M = 1000.0
y = 5.0
I = 0.0
expected = "USAGE_ERROR"
```

This lets every implemented formula have a unique ID, a version, a scientific source, a physical model, input units, application limits and tests.

## Formula acceptance checklist

Mandatory acceptance procedure for every formula (14 items):

- [ ] Primary scientific or normative source verified
- [ ] All variables and units defined
- [ ] Physical assumptions documented
- [ ] Application limits defined
- [ ] NaN, Infinity and invalid inputs are checked
- [ ] Division by zero is handled
- [ ] An analytic PASS test exists
- [ ] An analytic FAIL test exists
- [ ] A boundary-value test exists
- [ ] Numerical uncertainty assessed
- [ ] Mutation or property testing performed
- [ ] An independent reference exists, where possible
- [ ] Result integrated into a Validation Record
- [ ] Known limitations documented

## Final calculation architecture

Recommendation: every `scad-rust` calculation that influences the final PASS or FAIL must be traceable to a specific formula, algorithm, source and verification test.

An AI agent must not be allowed to invent physics coefficients, universal tolerances or material properties on its own.

This catalog is a broad initial mathematical basis for 26 engineering areas. It is not yet an exhaustive set of all possible engineering formulas, nor an independently validated implementation specification. Full ISO, ASTM, ASME and EN methods contain additional coefficients, application exceptions and calculation procedures. Their full texts were not extracted at this stage, and the given formulas were not systematically compared with each implementation in the current Rust code.

The key point is that the project now has a clear direction: a verification and engineering-calculation engine that is based on scientific methods, testable and numerically controlled.
