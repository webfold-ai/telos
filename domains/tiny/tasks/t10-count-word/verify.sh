if [ "$(cat count.txt 2>/dev/null)" = "3" ]; then echo reward=1.0; else echo reward=0.0; fi
