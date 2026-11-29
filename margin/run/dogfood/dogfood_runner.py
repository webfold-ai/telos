#!/usr/bin/env python3
"""Compatibility entry point for the single constructed dogfood trace runner."""

from pathlib import Path
import runpy

# Retain the old executable path and importable helpers without a second model.
_implementation = Path(__file__).resolve().parents[2] / "scripts" / "dogfood" / "dogfood_runner.py"
globals().update({
    name: value
    for name, value in runpy.run_path(str(_implementation)).items()
    if not name.startswith("__")
})

if __name__ == "__main__":
    main()
