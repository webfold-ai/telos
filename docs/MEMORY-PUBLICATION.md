# Publish reviewed agent memory to a private Hub dataset

Telos can send a selected append-only memory log or consolidated ATIF v2 trace
to either iotaDB/Lorelake or Hugging Face. The entry point reuses the shared
publisher in [iotaDB PR 71](https://github.com/webfold-ai/iotadb/pull/71).
Install stock `huggingface_hub` and use a trusted checkout of the publisher.

```sh
# Review the entire log (including retractions and superseded records).
sha256sum /path/to/.intent/memory.jsonl
python tools/export-memory-dataset.py \
  --publisher /path/to/iotadb/scripts/publish-memory.py \
  --hub-origin "$HF_ENDPOINT" --dataset org/telos-memory \
  --source-id project-a --reviewed-sha256 "$REVIEWED_SHA256" \
  --approved-export --memory-file /path/to/.intent/memory.jsonl --include-history
```

Use `https://huggingface.co` or the native HTTPS iotaDB origin. Put the matching
destination-scoped credential in `HUB_TOKEN` (never on the command line).
For native iotaDB set `HF_HUB_DISABLE_XET=1` to use qualified basic LFS.
For traces, generate a consolidated ATIF v2 file using:

```sh
telos-runtime trace export --events events.jsonl --format atif --out trace.atif.jsonl
sha256sum trace.atif.jsonl
```

Review the exact bytes, and replace `--memory-file ... --include-history` with
`--atif-file trace.atif.jsonl`. No automatic background export. Do not upload
secrets, unapproved memory, or third-party personal data. The private dataset
is bound to its original source; the exporter checks the pinned source digest
and commits metadata and data atomically with the exact parent. Replay is
read-only. This does not export the entire posting store, arbitrary session
state, or continuous CDC.

```sh
HF_HUB_DISABLE_XET=1 python tools/test-export-memory-dataset.py \
  /path/to/iotadb /path/to/iotadb/target/release/iotadb-server
```

This passed using a real native iotaDB destination with a synthetic Telos
memory log, including no-op replay and mandatory history consent. The test
does not execute the Telos runtime or publish to the public Hugging Face Hub.


## Continuous append-only CDC

For an explicitly approved source and future changes, use a **new** dedicated
private dataset. This is not the same layout as the reviewed snapshot export.

```sh
python tools/sync-memory-dataset.py \
  --publisher /path/to/iotadb/scripts/memory-cdc.py \
  --hub-origin "$HF_ENDPOINT" --dataset org/telos-cdc --source-id project-a \
  --memory-file /path/to/.intent/memory.jsonl --include-history \
  --approve-continuous-export --interval 30
```

HUB_TOKEN is the scoped destination credential. Approval includes historical
and future supersessions/retractions. Stop the process to stop publication.
No source discovery or default background upload. Interval 0 is a single
scheduled cycle. The shared publisher commits an append cursor and immutable
JSONL segments atomically; the reader checks the source prefix on each scan
to detect rewrites and only uploads complete new records. Replay writes nothing,
torn tails are deferred, and restart resumes from the destination cursor.
Local reads still scan the prefix; no claim of O(delta) source reads.
The synthetic source test against durable native iotaDB passed one 130-byte
append after a 294,546-byte initial log and zero payload on replay.
See [iotaDB #71](https://github.com/webfold-ai/iotadb/pull/71).
