if grep -qx 'mode=prod' config.ini 2>/dev/null && grep -qx 'port=8080' config.ini 2>/dev/null; then echo reward=1.0; else echo reward=0.0; fi
