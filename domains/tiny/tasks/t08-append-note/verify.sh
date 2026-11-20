if [ "$(tail -n 1 notes.md 2>/dev/null)" = "- second" ] && [ "$(wc -l < notes.md 2>/dev/null | tr -d ' ')" = "2" ]; then echo reward=1.0; else echo reward=0.0; fi
