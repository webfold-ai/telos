if [ "$(cat all.txt 2>/dev/null)" = "$(printf 'alpha\nbeta')" ]; then echo reward=1.0; else echo reward=0.0; fi
