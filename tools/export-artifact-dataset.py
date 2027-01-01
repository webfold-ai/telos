#!/usr/bin/env python3
"""Explicitly publish one immutable Telos artifact version as a private HF dataset."""
import argparse
import hashlib
import json
import os
import re
import urllib.parse
import urllib.request
from huggingface_hub import HfApi, CommitOperationAdd


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        return None


def validate_origin(value):
    u = urllib.parse.urlsplit(value)
    if not u.hostname or u.username or u.password or u.query or u.fragment or u.path not in ("", "/"):
        raise ValueError("expected origin")
    if u.scheme != "https" and not (u.scheme == "http" and u.hostname in ("127.0.0.1", "localhost", "::1")):
        raise ValueError("HTTPS or loopback only")
    return value.rstrip("/")


def export(origin, token, artifact, version, hub, hub_token, dataset):
    origin, hub = validate_origin(origin), validate_origin(hub)
    if not all(re.fullmatch(r"[A-Za-z0-9_-]{1,128}", x) for x in (artifact, version)):
        raise ValueError("invalid artifact or version")
    opener = urllib.request.build_opener(NoRedirect())
    def get(path, limit):
        req = urllib.request.Request(origin + path, headers={"Authorization": "Bearer " + token})
        with opener.open(req, timeout=60) as reply:
            data = reply.read(limit + 1)
        if len(data) > limit:
            raise ValueError("response limit")
        return data
    prefix = "/v1/artifacts/" + artifact + "/versions"
    metadata = json.loads(get(prefix, 4_000_000))
    match = [v for v in metadata["versions"] if v["id"] == version and v["artifactId"] == artifact]
    if len(match) != 1:
        raise ValueError("unknown version")
    files = match[0]["files"]
    if not 1 <= len(files) <= 255 or sum(f["size"] for f in files) > 5_000_000:
        raise ValueError("inline commit limit")
    operations = []
    seen = set()
    for f in files:
        path = f["path"]
        if not all(re.fullmatch(r"[A-Za-z0-9_.-]{1,96}", p) and p not in (".", "..") for p in path.split("/")) or path in seen:
            raise ValueError("invalid path")
        seen.add(path)
        body = get(prefix + "/" + version + "/raw?" + urllib.parse.urlencode({"path":path}), 4_000_000)
        if len(body) != f["size"] or hashlib.sha256(body).hexdigest() != f["sha256"]:
            raise ValueError("artifact integrity mismatch")
        operations.append(CommitOperationAdd(path_in_repo="artifact/"+path,path_or_fileobj=body))
    # Avoid exporting project metadata, tags, URLs or credentials.
    operations.append(CommitOperationAdd(path_in_repo="source.json",path_or_fileobj=json.dumps({
        "artifact_id":artifact,"version_id":version,"manifest_digest":match[0]["manifestDigest"],
        "files":[{"path":f["path"],"sha256":f["sha256"],"size":f["size"]} for f in files]
    },sort_keys=True).encode()))
    api = HfApi(endpoint=hub, token=hub_token)
    # New destination only: don't replace or mix an unrelated dataset.
    api.create_repo(dataset,repo_type="dataset",private=True)
    parent = api.dataset_info(dataset).sha
    receipt = api.create_commit(dataset,repo_type="dataset",operations=operations,
        commit_message="Publish verified Telos artifact version",parent_commit=parent[:40])
    return {"dataset":dataset,"revision":receipt.oid,"files":len(files)}


if __name__ == "__main__":
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--telos-origin",required=True)
    parser.add_argument("--artifact",required=True)
    parser.add_argument("--version",required=True)
    parser.add_argument("--hub-origin",required=True)
    parser.add_argument("--dataset",required=True)
    parser.add_argument("--approved-export",action="store_true",required=True)
    args=parser.parse_args()
    print(json.dumps(export(args.telos_origin,os.environ["TELOS_TOKEN"],args.artifact,args.version,
        args.hub_origin,os.environ["IOTADB_TOKEN"],args.dataset)))
