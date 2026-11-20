if grep -q '^the quick brown fox' notes.txt 2>/dev/null; then echo reward=1.0; else echo reward=0.0; fi
