if [ "$(cat out/deep/hello.txt 2>/dev/null)" = "hi" ]; then echo reward=1.0; else echo reward=0.0; fi
