import ast
import math
import traceback

import formula

MAX_EQUATIONS = 30
# the same as VIEW_LIMIT in Rust, the view can't go further
MAX_DRAWN_VALUE = 1e30
ROOT_REFINEMENT_STEPS = 12

VARIABLES_OF_KIND = {"y_of_x": ["x"], "x_of_y": ["y"], "implicit": ["x", "y"]}


def sample_graph(python_header, equation, area, samples, grid_cells, only_digit_scripts):
    namespace = {}
    exec(python_header, namespace)
    try:
        equations = compile_equations(equation, namespace, only_digit_scripts)
    except SyntaxError as error:
        return {"outcome": "failed", "error": describe_error(error)}
    if equations is None:
        return {"outcome": "not_equations"}

    evaluator = Evaluator()
    graphs = [
        {"label": label, "samples": sample(evaluator, kind, function, area, samples, grid_cells)}
        for label, kind, function in equations[:MAX_EQUATIONS]
    ]
    error = None
    if not evaluator.has_any_value:
        error = evaluator.first_error
    if error is None and len(equations) > MAX_EQUATIONS:
        error = f"Only the first {MAX_EQUATIONS} of {len(equations)} equations are drawn"
    return {"outcome": "sampled", "graphs": graphs, "error": error}


def describe_error(error):
    return "".join(traceback.format_exception_only(type(error), error)).rstrip()


def compile_equations(equation, namespace, only_digit_scripts):
    """[(label, kind, function)], or None when it isn't a list of equations after all"""
    kind, lhs, rhs = equation["kind"], equation["lhs"], equation["rhs"]
    if kind == "list":
        try:
            return compile_list(rhs, namespace, only_digit_scripts)
        except SyntaxError:
            raise
        except Exception:
            # python explains it better when it runs as plain code
            return None
    body = f"({lhs}) - ({rhs})" if kind == "implicit" else f"({rhs})"
    code = f"lambda {', '.join(VARIABLES_OF_KIND[kind])}: {body}"
    return [(None, kind, eval(compile(code, "<equation>", "eval"), namespace))]


def compile_list(expression, namespace, only_digit_scripts):
    tree = ast.parse(expression.strip(), mode="eval").body
    if isinstance(tree, (ast.ListComp, ast.GeneratorExp, ast.SetComp)):
        return compile_comprehension(tree, namespace, only_digit_scripts)
    elements = tree.elts if isinstance(tree, (ast.List, ast.Tuple, ast.Set)) else [tree]
    equations = []
    for element in elements:
        classified = classify(element)
        if classified is None:
            return None
        kind, body = classified
        function = evaluate(make_lambda(kind, body), namespace)
        equations.append((equation_label(element, only_digit_scripts), kind, function))
    return equations


def compile_comprehension(tree, namespace, only_digit_scripts):
    classified = classify(tree.elt)
    if classified is None:
        return None
    kind, body = classified
    loop_variables = sorted(set().union(*(used_names(generator.target) for generator in tree.generators)))
    if set(loop_variables) & set(VARIABLES_OF_KIND[kind]):
        return None
    loop_values = ast.Dict(
        keys=[ast.Constant(name) for name in loop_variables],
        values=[ast.Name(id=name, ctx=ast.Load()) for name in loop_variables],
    )
    function_and_loop_values = ast.Tuple(elts=[make_lambda(kind, body, loop_variables), loop_values], ctx=ast.Load())
    comprehension = ast.ListComp(elt=function_and_loop_values, generators=tree.generators)
    label = equation_label(tree.elt, only_digit_scripts)
    names_in_equation = used_names(tree.elt)
    equations = []
    for function, values in evaluate(comprehension, namespace):
        shown_values = ", ".join(f"{name}={value!r}" for name, value in values.items() if name in names_in_equation)
        equations.append((f"{label}  ({shown_values})" if shown_values else label, kind, function))
    return equations


def classify(equation):
    """The kind and the expression to sample, or None when it's not an equation of x and y"""
    is_equation = (isinstance(equation, ast.Compare) and len(equation.ops) == 1
                   and isinstance(equation.ops[0], ast.Eq))
    if not is_equation:
        return None
    left, right = equation.left, equation.comparators[0]
    left_names, right_names = used_names(left), used_names(right)
    if not (left_names | right_names) & {"x", "y"}:
        return None
    if is_name(left, "y") and "y" not in right_names:
        return "y_of_x", right
    if is_name(right, "y") and "y" not in left_names:
        return "y_of_x", left
    if is_name(left, "x") and "x" not in right_names and "y" in right_names:
        return "x_of_y", right
    if is_name(right, "x") and "x" not in left_names and "y" in left_names:
        return "x_of_y", left
    return "implicit", ast.BinOp(left=left, op=ast.Sub(), right=right)


def used_names(node):
    return {child.id for child in ast.walk(node) if isinstance(child, ast.Name)}


def is_name(node, name):
    return isinstance(node, ast.Name) and node.id == name


def make_lambda(kind, body, loop_variables=()):
    """`lambda x, i=i: body`, the default keeps the value of i for each item of a comprehension"""
    return ast.Lambda(
        args=ast.arguments(
            posonlyargs=[],
            args=[ast.arg(arg=name) for name in [*VARIABLES_OF_KIND[kind], *loop_variables]],
            vararg=None,
            kwonlyargs=[],
            kw_defaults=[],
            kwarg=None,
            defaults=[ast.Name(id=name, ctx=ast.Load()) for name in loop_variables],
        ),
        body=body,
    )


def evaluate(node, namespace):
    tree = ast.fix_missing_locations(ast.Expression(body=node))
    return eval(compile(tree, "<equation>", "eval"), namespace)


def equation_label(node, only_digit_scripts):
    try:
        return formula.Writer(latex=False, only_digit_scripts=only_digit_scripts).text(node)
    except Exception:
        return ast.unparse(node)


def sample(evaluator, kind, function, area, samples, grid_cells):
    if kind == "implicit":
        return {"kind": kind, **sample_implicit(evaluator, function, area, grid_cells)}
    start, end = area["x"] if kind == "y_of_x" else area["y"]
    return {"kind": kind, **sample_function(evaluator, function, start, end, samples)}


class Evaluator:
    def __init__(self):
        self.first_error = None
        self.has_any_value = False

    def finite_value(self, function, *arguments):
        try:
            value = function(*arguments)
            if isinstance(value, complex):
                if abs(value.imag) > 1e-9 * max(1.0, abs(value.real)):
                    return None
                value = value.real
            value = float(value)
        except Exception as error:
            if self.first_error is None:
                self.first_error = describe_error(error)
            return None
        if not math.isfinite(value):
            return None
        self.has_any_value = True
        return value

    def drawable_value(self, function, argument):
        value = self.finite_value(function, argument)
        return value if value is not None and abs(value) <= MAX_DRAWN_VALUE else None


def interpolate(start, end, t):
    # end - start can be bigger than the biggest float
    return start * (1 - t) + end * t


def sample_function(evaluator, function, start, end, count):
    """The middle values help to find jumps, like tan(x) at pi/2"""
    arguments = [interpolate(start, end, k / (count - 1)) for k in range(count)]
    values = [evaluator.drawable_value(function, argument) for argument in arguments]
    middle_values = [
        None if values[k] is None or values[k + 1] is None
        else evaluator.drawable_value(function, (arguments[k] + arguments[k + 1]) / 2)
        for k in range(count - 1)
    ]
    return {"arguments": arguments, "values": values, "middle_values": middle_values}


def sample_implicit(evaluator, function, area, grid_cells):
    """Finds where the function changes sign on the edges of a grid, as 0..1 along each edge"""
    columns, rows = square_cells(area, grid_cells)
    xs = [interpolate(*area["x"], i / columns) for i in range(columns + 1)]
    ys = [interpolate(*area["y"], j / rows) for j in range(rows + 1)]
    corners = [[evaluator.finite_value(function, x, y) for x in xs] for y in ys]

    def crossing(start, end):
        (i0, j0), (i1, j1) = start, end
        return find_crossing(evaluator, function, (xs[i0], ys[j0]), (xs[i1], ys[j1]), corners[j0][i0], corners[j1][i1])

    return {
        "xs": xs,
        "ys": ys,
        "horizontal_crossings": [[crossing((i, j), (i + 1, j)) for i in range(columns)] for j in range(rows + 1)],
        "vertical_crossings": [[crossing((i, j), (i, j + 1)) for i in range(columns + 1)] for j in range(rows)],
    }


def square_cells(area, cells_on_longer_side):
    (x0, x1), (y0, y1) = area["x"], area["y"]
    ratio = (x1 - x0) / (y1 - y0)
    if ratio >= 1:
        return cells_on_longer_side, max(2, math.ceil(cells_on_longer_side / ratio))
    return max(2, math.ceil(cells_on_longer_side * ratio)), cells_on_longer_side


def find_crossing(evaluator, function, start, end, start_value, end_value):
    if start_value is None or end_value is None or (start_value >= 0) == (end_value >= 0):
        return None
    low, high, low_value, high_value = 0.0, 1.0, start_value, end_value
    for _ in range(ROOT_REFINEMENT_STEPS):
        middle = (low + high) / 2
        x = start[0] + (end[0] - start[0]) * middle
        y = start[1] + (end[1] - start[1]) * middle
        middle_value = evaluator.finite_value(function, x, y)
        if middle_value is None:
            return None
        if (middle_value >= 0) == (low_value >= 0):
            low, low_value = middle, middle_value
        else:
            high, high_value = middle, middle_value
    # values get small near a root, but big near a pole, like the one of 1/x
    is_pole = min(abs(low_value), abs(high_value)) > max(abs(start_value), abs(end_value))
    if is_pole:
        return None
    if low_value != high_value:
        low += (high - low) * low_value / (low_value - high_value)
    return round(low, 6)
