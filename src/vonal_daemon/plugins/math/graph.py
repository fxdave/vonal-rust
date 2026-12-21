# Samples an equation for the math plugin and prints the result as JSON.
# Arguments: header mode lhs rhs a0 a1 b0 b1 n m
#   mode "x": plot y = rhs(x) over x in [a0, a1] with n samples
#   mode "y": plot x = rhs(y) over y in [a0, a1] with n samples
#   mode "implicit": find lhs == rhs on an n*m grid over [a0, a1] x [b0, b1]
import sys, json, math, traceback

header, mode, lhs, rhs = sys.argv[1:5]
a0, a1, b0, b1 = map(float, sys.argv[5:9])
n, m = int(sys.argv[9]), int(sys.argv[10])

ns = {}
exec(header, ns)

try:
    if mode == "x":
        f = eval(compile("lambda x: (" + rhs + ")", "<equation>", "eval"), ns)
    elif mode == "y":
        f = eval(compile("lambda y: (" + rhs + ")", "<equation>", "eval"), ns)
    else:
        f = eval(compile("lambda x, y: (" + lhs + ") - (" + rhs + ")", "<equation>", "eval"), ns)
except SyntaxError as e:
    sys.stderr.write("".join(traceback.format_exception_only(type(e), e)))
    sys.exit(1)

first_error = None


def value(*args):
    """Evaluates f, returns a finite float or None."""
    global first_error
    try:
        v = f(*args)
        if isinstance(v, complex):
            if abs(v.imag) > 1e-9 * max(1.0, abs(v.real)):
                return None
            v = v.real
        v = float(v)
    except Exception as e:
        if first_error is None:
            first_error = "".join(traceback.format_exception_only(type(e), e))
        return None
    return v if math.isfinite(v) else None


# values further than this from 0 are left out, the view can't go there (VIEW_LIMIT)
LIMIT = 1e30


def point(*args):
    """A value that can be drawn, or None."""
    v = value(*args)
    return v if v is not None and abs(v) <= LIMIT else None


def lin(lo, hi, k, count):
    # this way it can't overflow, even when hi - lo is bigger than a float
    t = k / count
    return lo * (1 - t) + hi * t


out = {"mode": mode}
if mode in ("x", "y"):
    ts = [lin(a0, a1, k, n - 1) for k in range(n)]
    vs = [point(t) for t in ts]
    # midpoints help to find jumps (like tan(x) at pi/2)
    mids = [point((ts[k] + ts[k + 1]) / 2) if vs[k] is not None and vs[k + 1] is not None else None
            for k in range(n - 1)]
    out.update(ts=ts, vs=vs, mids=mids)
    valid = any(v is not None for v in vs)
else:
    xs = [lin(a0, a1, i, n) for i in range(n + 1)]
    ys = [lin(b0, b1, j, m) for j in range(m + 1)]
    grid = [[value(x, y) for x in xs] for y in ys]

    def crossing(p, q, fp, fq):
        """Where f changes sign between points p and q (0..1), or None."""
        if fp is None or fq is None or (fp >= 0) == (fq >= 0):
            return None
        lo, hi, flo, fhi = 0.0, 1.0, fp, fq
        for _ in range(12):
            t = (lo + hi) / 2
            ft = value(p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t)
            if ft is None:
                return None
            if (ft >= 0) == (flo >= 0):
                lo, flo = t, ft
            else:
                hi, fhi = t, ft
        # near a root f gets small, near a pole (like 1/x) it gets big
        if min(abs(flo), abs(fhi)) > max(abs(fp), abs(fq)):
            return None
        t = lo + (hi - lo) * flo / (flo - fhi) if flo != fhi else lo
        return round(t, 6)

    # h[j][i]: edge from (xs[i], ys[j]) to (xs[i+1], ys[j])
    h = [[crossing((xs[i], ys[j]), (xs[i + 1], ys[j]), grid[j][i], grid[j][i + 1])
          for i in range(n)] for j in range(m + 1)]
    # v[j][i]: edge from (xs[i], ys[j]) to (xs[i], ys[j+1])
    v = [[crossing((xs[i], ys[j]), (xs[i], ys[j + 1]), grid[j][i], grid[j + 1][i])
          for i in range(n + 1)] for j in range(m)]
    out.update(xs=xs, ys=ys, h=h, v=v)
    valid = any(c is not None for row in grid for c in row)

if not valid and first_error is not None:
    out["error"] = first_error
print(json.dumps(out))
