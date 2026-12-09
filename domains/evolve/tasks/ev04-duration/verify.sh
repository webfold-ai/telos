#!/bin/sh
# Hidden grader: imports the solution from the working directory and prints the
# fraction of behavioural checks that pass. TASK_DIR is set by the runner.
exec python3 "$TASK_DIR/hidden/check.py"
