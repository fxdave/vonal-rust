import contextlib
import sys

import formula
import graph

TASKS = {
    "write_formula": formula.write_formula,
    "sample_graph": graph.sample_graph,
}


def run(task, **arguments):
    # stdout is for the answer, but the user's code may print too
    with contextlib.redirect_stdout(sys.stderr):
        return TASKS[task](**arguments)
