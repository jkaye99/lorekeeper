# python -m venv .venv
# source .venv/bin/activate
#
# pip install maturin
#
# maturin develop --release
#
# python example.py
#

import lorekeeper

example_function = """
def complex_function(arr: list[int], a: int, b: dict[some_object, int]) -> list[int]:
    l = list()
    # complex logic
    return l
"""

try:
    skeleton = lorekeeper.skeletonize("test.py", example_function)
    print(skeleton)
except Exception as e:
    print(e)


# output:
#
# // [SKETCH] Architectural skeleton of test.py (implementation hidden)
#def complex_function(arr: list[int], a: int, b: dict[some_object, int]) -> list[int]: ...
