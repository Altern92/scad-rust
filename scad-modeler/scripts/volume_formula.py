"""Volume / mass declarations (P42, 2026-11-29) for check_dimensions.py.

CSWA-style check of a part built from a drawing: the volume (or mass) is one number that a wrong hole,
a missing pocket or a wrong wall changes even when the bounding box is right.

    // EXPECTED_VOLUME: 40*30*10 - cyl(3, 10)      mm3; numbers + - * / ^ ( ), PI, sqrt, sin/cos/tan (deg)
    // EXPECTED_VOLUME_TOL: 0.1%                     only needed with PI (an ideal circle the mesh never has)
    // EXPECTED_MASS: 14.88 @ 1.24                   grams at density g/cm3 (solid; infill is not modelled)

circle(r[, n]), cyl(r, h[, n]), cone(r1, r2, h[, n]), sphere(r[, n]) give the EXACT volume of OpenSCAD's own
polygon / polyhedron, n defaulting to the fragments for r under the file's $fn/$fa/$fs (pass n when the
primitive sets its own $fn). Measured against OpenSCAD 2026.10 meshes: equal to 1e-16 (cylinder, cone,
sphere with $fn 7 / 24 and $fa/$fs, linear_extrude of a circle, a box minus a bore). So the default
tolerance is float noise only: max(1e-5 * V, 0.001 mm3). A mass declared with k decimals gets +-0.5e-k g.
The expression is parsed with ast and evaluated from a whitelist: names and calls outside it are a FAIL,
never code.
"""
import ast, math, operator, re

from scad_tessellation import fragments_for_r

VOL_RE = re.compile(r"^\s*//\s*EXPECTED_VOLUME\s*:\s*(\S.*?)\s*$")
VOL_TOL_RE = re.compile(r"^\s*//\s*EXPECTED_VOLUME_TOL\s*:\s*([0-9.]+)\s*%\s*$")
MASS_RE = re.compile(r"^\s*//\s*EXPECTED_MASS\s*:\s*([0-9]+(?:\.([0-9]+))?)\s*g?\s*@\s*([0-9.]+)\s*(?:g/cm\^?3)?\s*$")
REL_TOL, ABS_TOL = 1e-5, 1e-3

_OPS = {ast.Add: operator.add, ast.Sub: operator.sub, ast.Mult: operator.mul, ast.Div: operator.truediv,
        ast.Pow: operator.pow, ast.USub: operator.neg, ast.UAdd: operator.pos}


def poly_area(r, n):
    """Area of OpenSCAD's circle(r) with n fragments: an inscribed regular n-gon."""
    return n / 2.0 * r * r * math.sin(2 * math.pi / n)


def frustum(a1, a2, h):
    """Volume between two similar, aligned polygons of areas a1, a2 a height h apart."""
    return h / 3.0 * (a1 + a2 + math.sqrt(a1 * a2))


def sphere_volume(r, n):
    """OpenSCAD sphere: (n+1)//2 rings at polar angles pi*(i+0.5)/rings, flat end caps."""
    rings = (n + 1) // 2
    z = [r * math.cos(math.pi * (i + 0.5) / rings) for i in range(rings)]
    a = [poly_area(r * math.sin(math.pi * (i + 0.5) / rings), n) for i in range(rings)]
    return sum(frustum(a[i], a[i + 1], z[i] - z[i + 1]) for i in range(rings - 1))


def evaluate(expr, fn, fa, fs):
    """Value of a declared formula, or ValueError naming what is not allowed."""
    frag = lambda r, n=None: int(n) if n else fragments_for_r(r, fn, fa, fs)
    funcs = {
        "circle": lambda r, n=None: poly_area(r, frag(r, n)),
        "cyl": lambda r, h, n=None: poly_area(r, frag(r, n)) * h,
        "cone": lambda r1, r2, h, n=None: frustum(poly_area(r1, frag(max(r1, r2), n)),
                                                 poly_area(r2, frag(max(r1, r2), n)), h),
        "sphere": lambda r, n=None: sphere_volume(r, frag(r, n)),
        "sqrt": math.sqrt,
        "sin": lambda d: math.sin(math.radians(d)), "cos": lambda d: math.cos(math.radians(d)),
        "tan": lambda d: math.tan(math.radians(d)),
    }

    def ev(node):
        if isinstance(node, ast.Expression):
            return ev(node.body)
        if isinstance(node, ast.Constant) and type(node.value) in (int, float):
            return float(node.value)
        if isinstance(node, ast.BinOp) and type(node.op) in _OPS:
            return _OPS[type(node.op)](ev(node.left), ev(node.right))
        if isinstance(node, ast.UnaryOp) and type(node.op) in _OPS:
            return _OPS[type(node.op)](ev(node.operand))
        if isinstance(node, ast.Name) and node.id == "PI":
            return math.pi
        if isinstance(node, ast.Call) and isinstance(node.func, ast.Name) and node.func.id in funcs \
                and not node.keywords:
            return float(funcs[node.func.id](*[ev(a) for a in node.args]))
        raise ValueError(f"'{ast.get_source_segment(expr, node) or type(node).__name__}' is not a number, "
                         f"+ - * / ^ ( ), PI or one of {', '.join(sorted(funcs))}")

    try:
        tree = ast.parse(expr.replace("^", "**"), mode="eval")
    except SyntaxError as e:
        raise ValueError(f"syntax error ({e.msg})")
    expr = expr.replace("^", "**")
    try:
        return ev(tree)
    except (TypeError, ZeroDivisionError, OverflowError) as e:
        raise ValueError(str(e))


def check(scad_path, volume, fn, fa, fs):
    """(declared, lines, failed) for the volume / mass declarations of one part."""
    vols, tol_pct, masses, bad = [], None, [], []
    with open(scad_path, encoding="utf-8", errors="replace") as f:
        for line in f:
            if re.match(r"^\s*//\s*EXPECTED_VOLUME_TOL\b", line):
                m = VOL_TOL_RE.match(line)
                tol_pct = float(m.group(1)) if m else bad.append(line.strip())
            elif re.match(r"^\s*//\s*EXPECTED_VOLUME\b", line):
                m = VOL_RE.match(line)
                vols.append(m.group(1)) if m else bad.append(line.strip())
            elif re.match(r"^\s*//\s*EXPECTED_MASS\b", line):
                m = MASS_RE.match(line)
                masses.append(m) if m else bad.append(line.strip())
    lines, failed = [], False
    for l in bad:
        lines.append(f"FAIL: cannot read declaration `{l}` -- Hint: write // EXPECTED_VOLUME: <formula in mm3>, "
                     "// EXPECTED_VOLUME_TOL: <p>%, // EXPECTED_MASS: <g> @ <g/cm3>")
        failed = True
    for expr in vols:
        try:
            want = evaluate(expr, fn, fa, fs)
        except ValueError as e:
            lines.append(f"FAIL: cannot read EXPECTED_VOLUME `{expr}`: {e} -- Hint: write the formula with literal "
                         "numbers (copy them from the drawing), e.g. 40*30*10 - cyl(3, 10)")
            failed = True
            continue
        if re.search(r"\bPI\b", expr) and tol_pct is None:
            lines.append(f"FAIL: EXPECTED_VOLUME `{expr}` uses PI, an ideal circle the faceted mesh never has "
                         f"(it is {volume:.3f} mm3 against {want:.3f}) -- Hint: write circle/cyl/cone/sphere for the "
                         "exact faceted volume, or declare // EXPECTED_VOLUME_TOL: <p>% with the facet loss you accept")
            failed = True
            continue
        tol = want * tol_pct / 100 if tol_pct is not None else max(REL_TOL * abs(want), ABS_TOL)
        basis = f"declared {tol_pct:g}%" if tol_pct is not None else "exact facet formula, float noise only"
        if abs(volume - want) > tol:
            lines.append(f"FAIL: volume {volume:.3f} mm3, formula `{expr}` = {want:.3f} mm3 "
                         f"(diff {volume - want:+.3f} > tol {tol:.3f}, {basis}) -- a hole, pocket, wall or length "
                         "differs from the drawing -- Hint: find the feature whose size differs (compare the bbox, "
                         "then each hole and pocket) and fix the model or the formula, never the tolerance")
            failed = True
        else:
            lines.append(f"OK: volume {volume:.3f} mm3 = `{expr}` {want:.3f} (tol {tol:.3f}, {basis})")
    for m in masses:
        grams, dec, rho = float(m.group(1)), m.group(2) or "", float(m.group(3))
        mass = volume / 1000.0 * rho
        tol = max(0.5 * 10 ** -len(dec), mass * REL_TOL)
        if abs(mass - grams) > tol:
            lines.append(f"FAIL: mass {mass:.3f} g ({volume:.1f} mm3 x {rho:g} g/cm3), declared {m.group(1)} g "
                         f"(diff {mass - grams:+.3f} > {tol:g} g, from the declared decimals) -- Hint: a size "
                         "differs from the drawing, or the density is not the material's; fix the model, not the mass")
            failed = True
        else:
            lines.append(f"OK: mass {mass:.3f} g = declared {m.group(1)} g at {rho:g} g/cm3 (tol {tol:g} g)")
    return bool(vols or masses or bad), lines, failed
