"""Disposable local Git fixture. No remotes or user working trees."""
import subprocess as sp
import tempfile
import statistics
import os
import time
import random
from pathlib import Path
from concurrent.futures import ThreadPoolExecutor
from hashlib import sha256

def run(root):
    env = dict(PATH=os.environ['PATH'], HOME=str(root), GIT_CONFIG_NOSYSTEM='1')
    repo=root/'base'
    repo.mkdir()
    def git(*args, cwd=repo):
        return sp.check_output(['git',*args],cwd=cwd,env=env,stderr=sp.PIPE)
    print(git('--version').decode().strip())
    git('init','-q')
    (repo/'Cargo.toml').write_text('[workspace]\n')
    manifest={}
    for i in range(50):
        d=repo/f'pkg{i:02d}'
        d.mkdir()
        for j in range(40):
            data=random.Random(40*i+j).randbytes(4096)
            p=d/f'{j}.bin'
            p.write_bytes(data)
            manifest[str(p.relative_to(repo))]=sha256(data).digest()
    git('add','.')
    git('-c','user.name=Fixture','-c','user.email=test@example.invalid','commit','-qm','fixture')
    head=git('rev-parse','HEAD').decode().strip()
    def checkout(i, sparse):
        tree=root/f'job{i}'
        if sparse:
            git('worktree','add','-q','--detach','--no-checkout',str(tree),head)
            git('sparse-checkout','set','--cone','--sparse-index',f'pkg{i:02d}',cwd=tree)
            git('checkout','-q','--detach',head,cwd=tree)
        else:
            git('worktree','add','-q','--detach',str(tree),head)
        return tree
    for concurrency in (1,4):
        rows={True:[],False:[]}
        with ThreadPoolExecutor(concurrency) as pool:
            for trial in range(6):
                for sparse in (bool(trial%2),not bool(trial%2)):
                    start=time.monotonic_ns()
                    trees=list(pool.map(lambda i:checkout(i,sparse),range(concurrency)))
                    elapsed=(time.monotonic_ns()-start)/1e6
                    rows[sparse].append(round(elapsed,2))
                    for i,tree in enumerate(trees):
                        expected={k:v for k,v in manifest.items() if not sparse or k.startswith(f'pkg{i:02d}/')}
                        actual={str(f.relative_to(tree)):sha256(f.read_bytes()).digest() for f in tree.glob('pkg*/*.bin')}
                        assert actual==expected and (tree/'Cargo.toml').read_bytes()==(repo/'Cargo.toml').read_bytes()
                        git('worktree','remove',str(tree))
        for k,v in rows.items():print(concurrency,'sparse' if k else 'full',statistics.median(v),v,flush=True)
if __name__=='__main__':
    with tempfile.TemporaryDirectory(dir='.') as root:
        run(Path(root).resolve())
