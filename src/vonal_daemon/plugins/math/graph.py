# Samples equations for the math plugin and prints the result as JSON.
# Arguments: header mode lhs rhs a0 a1 b0 b1 n m
#   mode "x": plot y = rhs(x) over x in [a0, a1] with n samples
#   mode "y": plot x = rhs(y) over y in [a0, a1] with n samples
#   mode "implicit": find lhs == rhs on an n*m grid over [a0, a1] x [b0, b1]
#   mode "multi": rhs is a list, tuple or comprehension of equations, like
#     [y == x**i for i in range(3)]. Each is sampled over x in [a0, a1] and
#     y in [b0, b1], with n samples or a grid with m cells on the longer side.
#     Prints {"mode": "none"} when rhs isn't a list of equations.
import ast, sys, json, math, traceback

header, mode, lhs, rhs = sys.argv[1:5]
a0, a1, b0, b1 = map(float, sys.argv[5:9])
n, m = int(sys.argv[9]), int(sys.argv[10])

# at most this many equations are drawn at once
MAX_EQUATIONS = 30
# values further than this from 0 are left out, the view can't go there (VIEW_LIMIT)
LIMIT = 1e30

ns = {}
exec(header, ns)

first_error = None


def note_error(e):
    global first_error
    if first_error is None:
        first_error = "".join(traceback.format_exception_only(type(e), e))


def value(f, *args):
    """Evaluates f, returns a finite float or None."""
    try:
        v = f(*args)
        if isinstance(v, complex):
            if abs(v.imag) > 1e-9 * max(1.0, abs(v.real)):
                return None
            v = v.real
        v = float(v)
    except Exception as e:
        note_error(e)
        return None
    return v if math.isfinite(v) else None


def point(f, t):
    """A value that can be drawn, or None."""
    v = value(f, t)
    return v if v is not None and abs(v) <= LIMIT else None


def lin(lo, hi, k, count):
    # this way it can't overflow, even when hi - lo is bigger than a float
    t = k / count
    return lo * (1 - t) + hi * t


def sample_function(f, lo, hi, count):
    """Samples y = f(x) (or x = f(y)) at count points."""
    ts = [lin(lo, hi, k, count - 1) for k in range(count)]
    vs = [point(f, t) for t in ts]
    # midpoints help to find jumps (like tan(x) at pi/2)
    mids = [point(f, (ts[k] + ts[k + 1]) / 2) if vs[k] is not None and vs[k + 1] is not None else None
            for k in range(count - 1)]
    return {"ts": ts, "vs": vs, "mids": mids}, any(v is not None for v in vs)


def sample_implicit(f, x0, x1, y0, y1, cols, rows):
    """Finds where f(x, y) changes sign on a cols*rows grid."""
    xs = [lin(x0, x1, i, cols) for i in range(cols + 1)]
    ys = [lin(y0, y1, j, rows) for j in range(rows + 1)]
    grid = [[value(f, x, y) for x in xs] for y in ys]

    def crossing(p, q, fp, fq):
        """Where f changes sign between points p and q (0..1), or None."""
        if fp is None or fq is None or (fp >= 0) == (fq >= 0):
            return None
        lo, hi, flo, fhi = 0.0, 1.0, fp, fq
        for _ in range(12):
            t = (lo + hi) / 2
            ft = value(f, p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t)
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
          for i in range(cols)] for j in range(rows + 1)]
    # v[j][i]: edge from (xs[i], ys[j]) to (xs[i], ys[j+1])
    v = [[crossing((xs[i], ys[j]), (xs[i], ys[j + 1]), grid[j][i], grid[j + 1][i])
          for i in range(cols + 1)] for j in range(rows)]
    valid = any(c is not None for row in grid for c in row)
    return {"xs": xs, "ys": ys, "h": h, "v": v}, valid


def names(node):
    return {n.id for n in ast.walk(node) if isinstance(n, ast.Name)}


def is_name(node, name):
    return isinstance(node, ast.Name) and node.id == name


def classify(equation):
    """The mode and the expression to sample of `lhs == rhs`, or None when
    it's not an equation of x and y."""
    if not (isinstance(equation, ast.Compare) and len(equation.ops) == 1
            and isinstance(equation.ops[0], ast.Eq)):
        return None
    left, right = equation.left, equation.comparators[0]
    used = names(left) | names(right)
    if not used & {"x", "y"}:
        return None
    if is_name(left, "y") and "y" not in names(right):
        return "x", right
    if is_name(right, "y") and "y" not in names(left):
        return "x", left
    if is_name(left, "x") and "x" not in names(right) and "y" in names(right):
        return "y", right
    if is_name(right, "x") and "x" not in names(left) and "y" in names(left):
        return "y", left
    difference = ast.BinOp(left=left, op=ast.Sub(), right=right)
    return "implicit", difference


def plot_arguments(mode):
    return {"x": ["x"], "y": ["y"], "implicit": ["x", "y"]}[mode]


def make_lambda(mode, body, bound=()):
    """`lambda x, i=i: body`, so a comprehension's variables are kept for each item."""
    args = [ast.arg(arg=a) for a in plot_arguments(mode)] + [ast.arg(arg=b) for b in bound]
    defaults = [ast.Name(id=b, ctx=ast.Load()) for b in bound]
    return ast.Lambda(
        args=ast.arguments(posonlyargs=[], args=args, vararg=None, kwonlyargs=[],
                           kw_defaults=[], kwarg=None, defaults=defaults),
        body=body)


def pretty(node):
    """The equation for people, like y = x², when formula.py is there too"""
    try:
        return Writer(False, plain=globals().get("PLAIN_LABELS", True)).text(node)
    except Exception:
        return ast.unparse(node)


def evaluate(node):
    tree = ast.fix_missing_locations(ast.Expression(body=node))
    return eval(compile(tree, "<equation>", "eval"), ns)


def equations_of(expression):
    """[(label, mode, function)] of a list of equations, or None."""
    tree = ast.parse(expression.strip(), mode="eval").body
    if isinstance(tree, (ast.List, ast.Tuple, ast.Set)):
        items = []
        for element in tree.elts:
            kind = classify(element)
            if kind is None:
                return None
            mode, body = kind
            items.append((pretty(element), mode, evaluate(make_lambda(mode, body))))
        return items
    if isinstance(tree, (ast.ListComp, ast.GeneratorExp, ast.SetComp)):
        kind = classify(tree.elt)
        if kind is None:
            return None
        mode, body = kind
        bound = sorted(set().union(*(names(g.target) for g in tree.generators)))
        if set(bound) & set(plot_arguments(mode)):
            return None
        # each item gives its function and the values of the loop variables
        values = ast.Dict(keys=[ast.Constant(b) for b in bound],
                          values=[ast.Name(id=b, ctx=ast.Load()) for b in bound])
        element = ast.Tuple(elts=[make_lambda(mode, body, bound), values], ctx=ast.Load())
        comprehension = ast.ListComp(elt=element, generators=tree.generators)
        label = pretty(tree.elt)
        # the legend shows the loop variables the equation uses
        used = names(tree.elt)
        items = []
        for f, loop_values in evaluate(comprehension):
            given = ", ".join(f"{k}={v!r}" for k, v in loop_values.items() if k in used)
            items.append((f"{label}  ({given})" if given else label, mode, f))
        return items
    kind = classify(tree)
    if kind is None:
        return None
    mode, body = kind
    return [(pretty(tree), mode, evaluate(make_lambda(mode, body)))]


def grid_size(x0, x1, y0, y1, long):
    """Square cells, `long` of them along the longer side."""
    ratio = (x1 - x0) / (y1 - y0)
    if ratio >= 1:
        return long, max(2, math.ceil(long / ratio))
    return max(2, math.ceil(long * ratio)), long


def single(mode, f):
    if mode == "x":
        return sample_function(f, a0, a1, n)
    if mode == "y":
        return sample_function(f, a0, a1, n)
    return sample_implicit(f, a0, a1, b0, b1, n, m)


def fail(e):
    sys.stderr.write("".join(traceback.format_exception_only(type(e), e)))
    sys.exit(1)


if mode == "multi":
    try:
        equations = equations_of(rhs)
    except SyntaxError as e:
        fail(e)
    except Exception as e:
        # like a NameError in range(...): python says it better as text
        equations = None
    if equations is None:
        print(json.dumps({"mode": "none"}))
        sys.exit(0)
    graphs = []
    valid = False
    for label, kind, f in equations[:MAX_EQUATIONS]:
        if kind == "x":
            samples, ok = sample_function(f, a0, a1, n)
        elif kind == "y":
            samples, ok = sample_function(f, b0, b1, n)
        else:
            cols, rows = grid_size(a0, a1, b0, b1, m)
            samples, ok = sample_implicit(f, a0, a1, b0, b1, cols, rows)
        valid = valid or ok
        graphs.append(dict(samples, mode=kind, label=label))
    out = {"mode": "multi", "graphs": graphs}
    if len(equations) > MAX_EQUATIONS:
        out["error"] = f"Only the first {MAX_EQUATIONS} of {len(equations)} equations are drawn"
    if not valid and first_error is not None:
        out["error"] = first_error
    print(json.dumps(out))
    sys.exit(0)

try:
    if mode == "x":
        f = eval(compile("lambda x: (" + rhs + ")", "<equation>", "eval"), ns)
    elif mode == "y":
        f = eval(compile("lambda y: (" + rhs + ")", "<equation>", "eval"), ns)
    else:
        f = eval(compile("lambda x, y: (" + lhs + ") - (" + rhs + ")", "<equation>", "eval"), ns)
except SyntaxError as e:
    fail(e)

samples, valid = single(mode, f)
out = dict(samples, mode=mode)
if not valid and first_error is not None:
    out["error"] = first_error
print(json.dumps(out))
