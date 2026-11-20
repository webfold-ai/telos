#!/bin/sh
# Hidden grader: imports the `solution` package from the working directory and
# prints the fraction of behavioural checks that pass.
exec python3 "$TASK_DIR/hidden/check.py"
