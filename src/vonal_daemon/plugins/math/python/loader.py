import json
import sys
import types

call = json.load(sys.stdin)
for name, source in call["modules"]:
    module = types.ModuleType(name)
    exec(compile(source, f"{name}.py", "exec"), module.__dict__)
    sys.modules[name] = module
print(json.dumps(sys.modules["tasks"].run(**call["task"])))
