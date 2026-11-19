if [ "$(cat greeting.txt 2>/dev/null)" = "hello intent" ]; then echo reward=1.0; else echo reward=0.0; fi
