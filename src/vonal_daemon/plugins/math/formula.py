# Writes a python expression as LaTeX or Unicode math, for "Copy formula".
# Arguments: format ("latex", "unicode" or "all") expression. Prints the result,
# or for "all" a JSON object with both.
#   y == 3**x               ->  y = 3^{x}                  /  y = 3ˣ
#   x**2 + y**2 == 25       ->  x^{2} + y^{2} = 25         /  x² + y² = 25
#   [y == x**i for i in range(1, 5)]
#                           ->  y = x^{i},\quad i = 1, \ldots, 4  /  y = xⁱ,  i = 1, …, 4
import ast, json, re, sys

GREEK = ["alpha", "beta", "gamma", "delta", "epsilon", "zeta", "eta", "theta", "iota",
         "kappa", "lambda", "mu", "nu", "xi", "pi", "rho", "sigma", "tau", "upsilon",
         "phi", "chi", "psi", "omega", "Gamma", "Delta", "Theta", "Lambda", "Xi", "Pi",
         "Sigma", "Upsilon", "Phi", "Psi", "Omega"]
GREEK_UNICODE = dict(zip(GREEK, "αβγδεζηθικλμνξπρστυφχψωΓΔΘΛΞΠΣΥΦΨΩ"))
# python's lambda is a keyword, so people write lam or lamda
ALIASES = {"lam": "lambda", "lamda": "lambda", "inf": "infty", "tau": "tau"}

SUPERSCRIPT = dict(zip("0123456789+-−=()abcdefghijklmnoprstuvwxyzABDEGHIJKLMNOPRTUVWαβγδεθιφχ.",
                       "⁰¹²³⁴⁵⁶⁷⁸⁹⁺⁻⁻⁼⁽⁾ᵃᵇᶜᵈᵉᶠᵍʰⁱʲᵏˡᵐⁿᵒᵖʳˢᵗᵘᵛʷˣʸᶻᴬᴮᴰᴱᴳᴴᴵᴶᴷᴸᴹᴺᴼᴾᴿᵀᵁⱽᵂᵅᵝᵞᵟᵋᶿᶥᵠᵡ·"))
SUBSCRIPT = dict(zip("0123456789+-−=()aehijklmnoprstuvx", "₀₁₂₃₄₅₆₇₈₉₊₋₋₌₍₎ₐₑₕᵢⱼₖₗₘₙₒₚᵣₛₜᵤᵥₓ"))
# vonal draws text with fonts which only have these: digits
PLAIN_SCRIPT = set("0123456789")

# python function: (latex, unicode)
FUNCTIONS = {
    "sin": ("\\sin", "sin"), "cos": ("\\cos", "cos"), "tan": ("\\tan", "tan"),
    "asin": ("\\arcsin", "arcsin"), "acos": ("\\arccos", "arccos"), "atan": ("\\arctan", "arctan"),
    "sinh": ("\\sinh", "sinh"), "cosh": ("\\cosh", "cosh"), "tanh": ("\\tanh", "tanh"),
    "asinh": ("\\operatorname{arsinh}", "arsinh"), "acosh": ("\\operatorname{arcosh}", "arcosh"),
    "atanh": ("\\operatorname{artanh}", "artanh"),
    "log": ("\\ln", "ln"), "log10": ("\\log_{10}", "log₁₀"), "log2": ("\\log_{2}", "log₂"),
    "log1p": ("\\operatorname{log1p}", "log1p"), "gamma": ("\\Gamma", "Γ"),
    "sec": ("\\sec", "sec"), "csc": ("\\csc", "csc"), "cot": ("\\cot", "cot"),
}

# how strongly things bind, higher is tighter
COMPARE, OR, AND, NOT, ADD, MUL, UNARY, POW, ATOM = range(9)


# modules whose names are left out: math.pi is pi
MODULES = {"math", "cmath", "np", "numpy", "statistics", "random", "fractions", "decimal"}


def is_module(node):
    return isinstance(node, ast.Name) and node.id in MODULES


class Writer:
    def __init__(self, latex, plain=False):
        self.latex = latex
        # only superscripts and subscripts of PLAIN_SCRIPT, for vonal's own fonts
        self.plain = plain
        # some of it couldn't be written as math, and is shown as code
        self.has_code = False

    def __call__(self, node):
        """(text, precedence)"""
        method = getattr(self, "w_" + type(node).__name__, None)
        if method is None:
            return self.verbatim(ast.unparse(node)), ATOM
        return method(node)

    def text(self, node):
        return self(node)[0]

    def wrap(self, node, at_least):
        text, precedence = self(node)
        return self.paren(text) if precedence < at_least else text

    def paren(self, text):
        return f"\\left({text}\\right)" if self.latex else f"({text})"

    def verbatim(self, code):
        self.has_code = True
        return f"\\texttt{{{code}}}" if self.latex else code

    # atoms
    def w_Constant(self, node):
        value = node.value
        if isinstance(value, bool) or value is None:
            return (f"\\text{{{value}}}" if self.latex else str(value)), ATOM
        if isinstance(value, str):
            return (f"\\text{{``{value}''}}" if self.latex else f"“{value}”"), ATOM
        if isinstance(value, complex):
            return self.number(value.imag) + "i", ATOM
        return self.number(value), ATOM

    def number(self, value):
        text = repr(value)
        if "e" in text and isinstance(value, float):
            mantissa, exponent = text.split("e")
            exponent = str(int(exponent))
            if self.latex:
                return f"{mantissa} \\cdot 10^{{{exponent}}}"
            return f"{mantissa}·10{self.superscript(exponent) or '^' + exponent}"
        return text

    def w_Name(self, node):
        return self.name(node.id), ATOM

    def w_Attribute(self, node):
        # math.pi is pi, but "a".upper is code
        if not is_module(node.value):
            return self.verbatim(ast.unparse(node)), ATOM
        return self.name(node.attr), ATOM

    def name(self, name):
        name = ALIASES.get(name, name)
        base, _, index = name.partition("_")
        if base in GREEK or base == "infty":
            base = f"\\{base}" if self.latex else GREEK_UNICODE.get(base, "∞")
        elif len(base) > 1 and self.latex:
            base = f"\\mathrm{{{base}}}"
        if not index:
            return base
        if self.latex:
            return f"{base}_{{{index}}}"
        return base + (self.subscript(index) or "_" + index)

    def superscript(self, text):
        text = text.replace(" ", "")
        if text and all(c in SUPERSCRIPT and (not self.plain or c in PLAIN_SCRIPT) for c in text):
            return "".join(SUPERSCRIPT[c] for c in text)
        return None

    def subscript(self, text):
        if text and all(c in SUBSCRIPT and (not self.plain or c in PLAIN_SCRIPT) for c in text):
            return "".join(SUBSCRIPT[c] for c in text)
        return None

    # operators
    def w_BinOp(self, node):
        op = type(node.op).__name__
        if op == "Add":
            return f"{self.wrap(node.left, ADD)} + {self.wrap(node.right, ADD)}", ADD
        if op == "Sub":
            minus = "-" if self.latex else "−"
            return f"{self.wrap(node.left, ADD)} {minus} {self.wrap(node.right, MUL)}", ADD
        if op == "Mult":
            left, right = self.wrap(node.left, MUL), self.wrap(node.right, MUL + 1)
            if self.juxtapose(node.left, node.right):
                # \pi x, not \pix
                space = " " if self.latex and re.search(r"\\[a-zA-Z]+$", left) and right[0].isalpha() else ""
                # i sin(x) and x² sin(x), not isin(x), but 2sin(x)
                if not self.latex and isinstance(node.right, ast.Call) and left[-1] not in "0123456789)":
                    space = " "
                return f"{left}{space}{right}", MUL
            return f"{left} \\cdot {right}" if self.latex else f"{left}·{right}", MUL
        if op == "Div":
            if self.latex:
                return f"\\frac{{{self.text(node.left)}}}{{{self.text(node.right)}}}", ATOM
            return f"{self.wrap(node.left, MUL)}/{self.wrap(node.right, UNARY)}", MUL
        if op == "FloorDiv":
            if self.latex:
                return f"\\left\\lfloor \\frac{{{self.text(node.left)}}}{{{self.text(node.right)}}} \\right\\rfloor", ATOM
            return f"⌊{self.text(node.left)}/{self.text(node.right)}⌋", ATOM
        if op == "Mod":
            mod = " \\bmod " if self.latex else " mod "
            return f"{self.wrap(node.left, MUL)}{mod}{self.wrap(node.right, MUL + 1)}", MUL
        if op == "Pow":
            return self.power(node.left, node.right)
        return self.verbatim(ast.unparse(node)), ATOM

    def juxtapose(self, left, right):
        """2x, xy, 2sin(x), x sin(x), x²y or 2(x − 1)(x + 1) are written without a dot"""

        def short_name(node):
            if isinstance(node, ast.Attribute):
                node = ast.Name(id=node.attr)
            if not isinstance(node, ast.Name):
                return False
            base = ALIASES.get(node.id, node.id).partition("_")[0]
            return len(base) == 1 or base in GREEK

        def in_parens(node):
            return isinstance(node, ast.BinOp) and isinstance(node.op, (ast.Add, ast.Sub))

        def is_number(node):
            return (isinstance(node, ast.Constant) and isinstance(node.value, (int, float))
                    and not isinstance(node.value, bool))

        def power_of_short(node):
            return isinstance(node, ast.BinOp) and isinstance(node.op, ast.Pow) and (
                short_name(node.left) or in_parens(node.left))

        left_ok = (is_number(left) or short_name(left) or in_parens(left) or power_of_short(left)
                   or (isinstance(left, ast.BinOp) and isinstance(left.op, ast.Mult)
                       and self.juxtapose(left.left, left.right)))
        right_ok = (short_name(right) or isinstance(right, ast.Call) or in_parens(right)
                    or power_of_short(right))
        # x·2 and 2·3 keep the dot
        return left_ok and right_ok and not (is_number(left) and in_parens(left))

    def power(self, base, exponent):
        # e**x is the same as exp(x)
        base_text = self.wrap(base, ATOM)
        if self.latex:
            return f"{base_text}^{{{self.text(exponent)}}}", POW
        raised = self.superscript(self.text(exponent))
        if raised:
            return base_text + raised, POW
        return f"{base_text}^{self.wrap(exponent, ATOM)}", POW

    def w_UnaryOp(self, node):
        op = type(node.op).__name__
        if op == "USub":
            minus = "-" if self.latex else "−"
            return minus + self.wrap(node.operand, UNARY), UNARY
        if op == "UAdd":
            return "+" + self.wrap(node.operand, UNARY), UNARY
        if op == "Not":
            return ("\\lnot " if self.latex else "¬") + self.wrap(node.operand, NOT), NOT
        return "~" + self.wrap(node.operand, UNARY), UNARY

    def w_BoolOp(self, node):
        if isinstance(node.op, ast.And):
            joiner, precedence = (" \\land ", AND) if self.latex else (" ∧ ", AND)
        else:
            joiner, precedence = (" \\lor ", OR) if self.latex else (" ∨ ", OR)
        return joiner.join(self.wrap(v, precedence + 1) for v in node.values), precedence

    def w_Compare(self, node):
        symbols = {
            "Eq": ("=", "="), "NotEq": ("\\neq", "≠"), "Lt": ("<", "<"), "LtE": ("\\leq", "≤"),
            "Gt": (">", ">"), "GtE": ("\\geq", "≥"), "In": ("\\in", "∈"), "NotIn": ("\\notin", "∉"),
        }
        parts = [self.wrap(node.left, ADD)]
        for op, right in zip(node.ops, node.comparators):
            symbol = symbols.get(type(op).__name__)
            if symbol is None:
                return self.verbatim(ast.unparse(node)), ATOM
            parts += [symbol[0] if self.latex else symbol[1], self.wrap(right, ADD)]
        return " ".join(parts), COMPARE

    def w_IfExp(self, node):
        body, test, orelse = self.text(node.body), self.text(node.test), self.text(node.orelse)
        if self.latex:
            return f"\\begin{{cases}} {body} & {test} \\\\ {orelse} & \\text{{otherwise}} \\end{{cases}}", ATOM
        return f"{body} if {test}, else {orelse}", COMPARE

    # functions
    def w_Call(self, node):
        name = node.func.id if isinstance(node.func, ast.Name) else (
            node.func.attr if isinstance(node.func, ast.Attribute) and is_module(node.func.value) else None)
        args = node.args
        if name is None or node.keywords:
            return self.verbatim(ast.unparse(node)), ATOM
        one = len(args) == 1
        if name == "sqrt" and one:
            if self.latex:
                return f"\\sqrt{{{self.text(args[0])}}}", ATOM
            return "√" + self.wrap(args[0], ATOM), POW
        if name == "cbrt" and one:
            if self.latex:
                return f"\\sqrt[3]{{{self.text(args[0])}}}", ATOM
            return "∛" + self.wrap(args[0], ATOM), POW
        if name in ("abs", "fabs") and one:
            text = self.text(args[0])
            return (f"\\left|{text}\\right|" if self.latex else f"|{text}|"), ATOM
        if name in ("floor", "ceil") and one:
            text = self.text(args[0])
            if self.latex:
                return f"\\left\\l{name} {text} \\right\\r{name}", ATOM
            return (f"⌊{text}⌋" if name == "floor" else f"⌈{text}⌉"), ATOM
        if name == "exp" and one:
            return self.power(ast.Name(id="e"), args[0])
        if name == "pow" and len(args) == 2:
            return self.power(args[0], args[1])
        if name == "factorial" and one:
            return self.wrap(args[0], ATOM) + "!", POW
        if name == "log" and len(args) == 2:
            base = self.text(args[1])
            if self.latex:
                return f"\\log_{{{base}}}{self.paren(self.text(args[0]))}", ATOM
            return f"log{self.subscript(base) or '_' + base}({self.text(args[0])})", ATOM
        arguments = ", ".join(self.text(a) for a in args)
        if name in FUNCTIONS:
            function = FUNCTIONS[name][0 if self.latex else 1]
        elif self.latex:
            function = name if len(name) == 1 else f"\\operatorname{{{name}}}"
        else:
            function = name
        return function + self.paren(arguments), ATOM

    # lists of equations
    def w_List(self, node, brackets=("[", "]")):
        if node.elts and all(isinstance(e, ast.Compare) for e in node.elts):
            joiner = ",\\quad " if self.latex else ",  "
            return joiner.join(self.text(e) for e in node.elts), COMPARE
        # values, like the set in `i in {1, 2}`
        inner = ", ".join(self.text(e) for e in node.elts)
        if len(node.elts) == 1 and brackets[0] == "(":
            inner += ","
        left, right = brackets
        if self.latex:
            left, right = left.replace("{", "\\{"), right.replace("}", "\\}")
            return f"\\left{left}{inner}\\right{right}", ATOM
        return left + inner + right, ATOM

    def w_Tuple(self, node):
        return self.w_List(node, ("(", ")"))

    def w_Set(self, node):
        return self.w_List(node, ("{", "}"))

    def w_ListComp(self, node, brackets=("[", "]")):
        joiner = ",\\quad " if self.latex else ",  "
        element = self.text(node.elt)
        conditions = []
        for generator in node.generators:
            conditions.append(self.loop(generator))
            conditions += [self.text(condition) for condition in generator.ifs]
        # equations, each one drawn: y = xⁱ,  i = 1, …, 4
        if isinstance(node.elt, ast.Compare) or brackets is None:
            return joiner.join([element] + conditions), COMPARE
        # values: like a set, [i | i = 0, …, 9,  i mod 3 = 0]
        left, right = brackets
        if self.latex:
            left, right = left.replace("{", "\\{"), right.replace("}", "\\}")
            return f"\\left{left} {element} \\mid {joiner.join(conditions)} \\right{right}", ATOM
        return f"{left}{element} | {', '.join(conditions)}{right}", ATOM

    def w_SetComp(self, node):
        return self.w_ListComp(node, ("{", "}"))

    def w_GeneratorExp(self, node):
        # in a call, like sum(i for i in range(5)): without brackets
        return self.w_ListComp(node, None)

    def loop(self, generator):
        """i = 1, …, 4 for range(1, 5), i ∈ {1, 2} for a list"""
        target = self.text(generator.target)
        iterable = generator.iter
        dots = "\\ldots" if self.latex else "…"
        numbers = self.range_numbers(iterable)
        if numbers is not None:
            start, stop, step = numbers
            values = list(range(start, stop, step))
            if len(values) <= 3:
                shown = ", ".join(map(str, values))
            else:
                shown = f"{values[0]}, {values[1]}, {dots}, {values[-1]}" if step != 1 else f"{values[0]}, {dots}, {values[-1]}"
            return f"{target} = {shown}" if values else f"{target} \\in \\emptyset" if self.latex else f"{target} ∈ ∅"
        if isinstance(iterable, (ast.List, ast.Tuple, ast.Set)):
            items = ", ".join(self.text(e) for e in iterable.elts)
            return f"{target} \\in \\{{{items}\\}}" if self.latex else f"{target} ∈ {{{items}}}"
        symbol = "\\in" if self.latex else "∈"
        return f"{target} {symbol} {self.text(iterable)}"

    def range_numbers(self, node):
        if not (isinstance(node, ast.Call) and isinstance(node.func, ast.Name) and node.func.id == "range"):
            return None
        try:
            numbers = [ast.literal_eval(a) for a in node.args]
        except ValueError:
            return None
        if not all(isinstance(n, int) for n in numbers) or not 1 <= len(numbers) <= 3:
            return None
        if len(numbers) == 1:
            return 0, numbers[0], 1
        if len(numbers) == 2:
            return numbers[0], numbers[1], 1
        return numbers[0], numbers[1], numbers[2] or 1


def convert(form, expression):
    """form is latex, unicode, or plain: unicode which vonal's fonts can show"""
    return write(form, expression)[0]


def write(form, expression):
    """The text, and whether all of it is math, without code"""
    tree = ast.parse(expression.strip(), mode="eval").body
    writer = Writer(form == "latex", form == "plain")
    text = writer.text(tree)
    return text, not writer.has_code


# graph.py uses this file too, with AS_LIBRARY set
if __name__ == "__main__" and not globals().get("AS_LIBRARY"):
    form, expression = sys.argv[1:3]
    try:
        if form == "all":
            written = {f: write(f, expression) for f in ("latex", "unicode", "plain")}
            result = {f: text for f, (text, _) in written.items()}
            result["exact"] = written["latex"][1]
            print(json.dumps(result))
        else:
            print(convert(form, expression))
    except SyntaxError as e:
        sys.stderr.write(f"{e.msg}\n")
        sys.exit(1)
