if [ "$(cat total.txt 2>/dev/null)" = "42" ]; then echo reward=1.0; else echo reward=0.0; fi
