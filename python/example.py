#!/usr/bin/env python3
"""
Lorekeeper example — basic test generator PoC
==============================================

This script demonstrates how to use the lorekeeper Python bindings to build
a simple AI-powered test generator. It skeletonizes a source file, extracts
each public function, uses its byte range to pull the full implementation,
and asks an LLM to write a pytest test for it.

Setup:
    python -m venv .venv
    source .venv/bin/activate
    pip install maturin google-genai
    maturin develop --release
    export GEMINI_API_KEY=your_key_here
    python example.py <path/to/file.py> [path/to/file.py ...]

Example:
    python example.py ../core/src/discovery.rs
"""

import os
import sys
from pathlib import Path

from google import genai
import lorekeeper


def generate_test(client: genai.Client, item, full_source: str, file_path: str) -> str:
    """Ask the LLM to write a test for a single function."""
    full_body = item.extract(full_source)

    response = client.models.generate_content(
        model="gemini-3.1-flash-lite-preview",
        contents=f"""Write a pytest test for the following function.

File: {file_path}
Signature: {item.signature}

Full implementation:
```
{full_body}
```

Requirements:
- Write one focused test function named test_{item.name}
- Use pytest conventions
- Include a brief docstring explaining what is being tested
- Mock external dependencies if needed
- Only output the test code, no explanation
""",
    )

    return response.text


def process_file(client: genai.Client, file_path: str) -> None:
    path = Path(file_path)

    if not path.exists():
        print(f"  [SKIP] {file_path} — file not found")
        return

    content = path.read_text(encoding="utf-8", errors="ignore")
    skeleton = lorekeeper.skeletonize(str(path), content)

    if not skeleton.is_skeletonized:
        print(f"  [SKIP] {file_path} — unsupported file type")
        return

    # Only generate tests for named public functions.
    # Skip private helpers (leading underscore) and anonymous items.
    public_fns = [
        item for item in skeleton.items
        if item.kind == lorekeeper.PyItemKind.Function
        and item.name
        and not item.name.startswith("_")
    ]

    if not public_fns:
        print(f"  [SKIP] {file_path} — no public functions found")
        return

    print(f"\n{'='*60}")
    print(f"File: {file_path}")
    print(f"Found {len(skeleton.items)} top-level items, {len(public_fns)} public function(s)")
    print(f"{'='*60}")

    tests = []
    for fn in public_fns:
        print(f"  Generating test for: {fn.name}()")
        try:
            test_code = generate_test(client, fn, content, file_path)
            tests.append((fn.name, test_code))
        except Exception as e:
            print(f"  [ERROR] {fn.name}: {e}")

    if not tests:
        return

    # Write tests alongside the source file
    test_file = path.parent / f"test_{path.stem}.py"
    with open(test_file, "w") as f:
        f.write(f'"""Auto-generated tests for {path.name} via lorekeeper."""\n\n')
        f.write("import pytest\n\n\n")
        for _, code in tests:
            f.write(code.strip())
            f.write("\n\n\n")

    print(f"\n  Written: {test_file} ({len(tests)} test(s))")


def show_dependency_info(root: str, files: list[str]) -> None:
    """Show which files are most architecturally central."""
    print(f"\n{'='*60}")
    print("Dependency analysis")
    print(f"{'='*60}")

    graph = lorekeeper.build_dependency_graph(root, files)
    components = graph.ranked_components(10)

    print("\nTop architectural components (by score):\n")
    for c in components:
        if c.size == 1:
            print(f"  {c.members[0]}")
            print(f"    imported by {c.total_in_degree} file(s), score={c.score}")
        else:
            print(f"  [cyclic subsystem, {c.size} files, score={c.score}]")
            for m in c.members:
                print(f"    - {m}")


def main():
    if len(sys.argv) < 2:
        print(__doc__)
        print("Usage: python example.py <file> [file ...]")
        sys.exit(1)

    client = genai.Client(api_key=os.environ["GEMINI_API_KEY"])
    files = sys.argv[1:]

    print("Lorekeeper test generator PoC")
    print(f"Generating tests for {len(files)} file(s)...\n")

    for file_path in files:
        process_file(client, file_path)

    # If multiple files are provided show dependency context for their
    # common root so you can see which files matter most architecturally.
    if len(files) > 1:
        common_root = os.path.commonpath([str(Path(f).resolve().parent) for f in files])
        listing, _ = lorekeeper.list_project_files(common_root)
        all_files = [f for f in listing.splitlines() if f]
        if all_files:
            show_dependency_info(common_root, all_files)


if __name__ == "__main__":
    main()
