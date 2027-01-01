#!/usr/bin/env python3
"""Explicitly enable CDC for one Telos append-only memory log."""
import argparse
from pathlib import Path
import subprocess
import sys

def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--publisher",type=Path,required=True,help="trusted iotaDB scripts/memory-cdc.py")
    for name in ("hub-origin","dataset","source-id"):
        p.add_argument("--"+name,required=True)
    p.add_argument("--memory-file",type=Path,required=True)
    p.add_argument("--include-history",required=True,action="store_true")
    p.add_argument("--approve-continuous-export",required=True,action="store_true")
    p.add_argument("--interval",type=float,default=0)
    a=p.parse_args()
    if not a.publisher.is_file():p.error("trusted shared publisher required")
    return subprocess.run([sys.executable,str(a.publisher.resolve()),"--hub-origin",a.hub_origin,
        "--dataset",a.dataset,"--source-id",a.source_id,"--approve-continuous-export",
        "--interval",str(a.interval),"telos","--memory-file",str(a.memory_file),"--include-history"]).returncode

if __name__=="__main__":
    sys.exit(main())
