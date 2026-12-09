//! Fixed Python bridges for the source-connected workload oracle.
//!
//! Two Python processes, two trust levels:
//!
//! * [`EVALUATOR`] -- trusted. Runs on the host runtime, imports only the
//!   standard library, and mints the sole verdict. Unchanged.
//! * [`candidate_worker_script`] -- the TRUSTED RELAY. The only holder of Rust's
//!   frame channel and the only writer on it. It owns the framing: it validates
//!   each leaf answer against the request it is answering, builds every
//!   JSON-RPC frame itself, and keeps the leaf's liveness (a per-request drain
//!   token, no leftover unconsumed output, a clean leaf exit) inside the pass
//!   condition.
//! * [`SOLUTION_LEAF`] -- UNTRUSTED. Imports `solution` and answers with
//!   payloads only: `{"id":N,"value":..}` or `{"id":N,"error":{..}}`. It holds
//!   no descriptor of Rust's channel -- neither an inherited one
//!   (`close_fds=True`) nor a re-opened one (its own PID namespace, so no
//!   `/proc/<relay>/fd/1` entry exists) -- and it never emits a JSON-RPC frame
//!   and never emits a grade.
//!
//! The candidate-runner leaf is what closes MAX-PAYLOAD-FORGE: a candidate that
//! reached the *previous* host's own protocol pipe could dictate a
//! `{"id":1,"result":..}` payload for the outstanding request and `os._exit(0)`
//! to suppress the real answer, scoring 15/15 with nothing implemented. A
//! candidate that shares a process with a protocol pipe can always write that
//! pipe's shape, so no check *inside* that process can refuse it. Here the pipe
//! belongs to the leaf, the leaf answers `value` rather than `result`, and the
//! relay — a different process, holding Rust's channel — builds the frame. See
//! `artifacts/space-bunny-evolution/sb-2026-10-01/reports/oracle-security-posture.md`.
//!
//! What this does **not** close, and cannot: a candidate that simply RETURNS a
//! memorised answer scores the same. `tests/oracle_integrity.rs`
//! `memorising_the_case_table_is_not_closed_by_any_framing_change` is the
//! ceiling, measured at 15/15 with no descriptor access at all. A forge must
//! never be credited with closing that: it is a property of the public case
//! table, not of the framing.

pub(super) const EVALUATOR: &str = r#"
import builtins, collections, json, random, sys, time
task, expression, expected = sys.argv[1:]

def _pack(value):
    if value is None or isinstance(value, (bool, int, float, str)):
        return value
    if isinstance(value, bytes):
        return {'$bytes': value.hex()}
    if isinstance(value, tuple):
        return {'$tuple': [_pack(item) for item in value]}
    if isinstance(value, list):
        return [_pack(item) for item in value]
    if isinstance(value, dict):
        return {'$dict': [[_pack(key), _pack(item)] for key, item in value.items()]}
    raise TypeError('unsupported RPC argument: ' + type(value).__name__)

def _unpack(value):
    if isinstance(value, list):
        return [_unpack(item) for item in value]
    if isinstance(value, dict):
        if set(value) == {'$bytes'}:
            return bytes.fromhex(value['$bytes'])
        if set(value) == {'$tuple'}:
            return tuple(_unpack(item) for item in value['$tuple'])
        if set(value) == {'$dict'}:
            return {_unpack(pair[0]): _unpack(pair[1]) for pair in value['$dict']}
        if set(value) == {'$ref'}:
            return RemoteObject(value['$ref'])
    return value

def _error_mro(raw):
    # The worker packs the candidate exception's ancestry as a JSON list of
    # {'name', 'builtin'} entries. `builtin` is true only when the class object
    # IS the canonical builtin exception of that name, snapshotted before the
    # candidate was imported, so neither a shadow class reusing a builtin name
    # nor an import-time rebinding of `builtins` marks it canonical. A legacy
    # bare-name list carries no identity evidence and fails closed to a
    # `BaseException`-anchored placeholder.
    try:
        decoded = json.loads(raw)
    except ValueError:
        return None
    if not isinstance(decoded, list) or not decoded:
        return None
    entries = []
    for part in decoded:
        if not isinstance(part, dict) or set(part) != {'name', 'builtin'}:
            return None
        if not isinstance(part['name'], str) or not isinstance(part['builtin'], bool):
            return None
        entries.append(part)
    return entries

def _canonical_ancestors(entries):
    # Canonical BUILTIN ancestors in MRO order, by object identity. `builtin` is
    # set by the worker only when the class object IS the `builtins` attribute of
    # its own name, so a shadow class that reuses a builtin name is excluded.
    # This is the representation the rejection matching reads: it is complete
    # enough to answer any `isinstance(candidate, builtin)` question, and it is
    # decided without constructing the candidate's class.
    ancestors = []
    for entry in entries:
        if not entry['builtin']:
            continue
        known = getattr(builtins, entry['name'], None)
        if isinstance(known, type) and issubclass(known, BaseException):
            ancestors.append(known)
    return ancestors

def _zero_arg_builtin(cls):
    # Probe only canonical builtin classes. Some builtin exceptions
    # (Unicode*Error, *ExceptionGroup) require constructor arguments, so a host
    # proxy for them must fall back to a constructible ancestor that still
    # preserves the domain the case table observes. The candidate's class is
    # never constructed here.
    try:
        cls()
    except BaseException:
        return False
    return True

def _proxy_type(entries):
    # Host-side proxy for the candidate error. It never constructs the
    # candidate's class: the bases are the maximal zero-arg-constructible
    # canonical builtin ancestors, so a Unicode*Error proxies to UnicodeError
    # and an ExceptionGroup proxies to Exception. The proxy exists only so the
    # evaluator's own `except` clauses (ValueError in
    # `_intent_overdraw_preserves`) keep working; rejection matching itself
    # reads the carried ancestry.
    if not entries:
        return BaseException
    ancestry = _canonical_ancestors(entries)
    constructible = [cls for cls in ancestry if _zero_arg_builtin(cls)]
    bases = [
        cls
        for cls in constructible
        if not any(other is not cls and issubclass(other, cls) for other in constructible)
    ]
    if not bases:
        # Fail closed: an unrecognized ancestry must never be promoted into an
        # `Exception` subclass, so a custom `class Abort(BaseException)` cannot
        # falsely satisfy the broad case.
        return BaseException
    return type(entries[0]['name'], tuple(bases), {})

def _rpc(path, object_id, member, args):
    _rpc.ident += 1
    request = {'jsonrpc': '2.0', 'id': _rpc.ident, 'method': 'invoke',
               'params': {'path': path, 'object': object_id, 'member': member,
                          'args': [_pack(item) for item in args]}}
    print(json.dumps(request, separators=(',', ':')), flush=True)
    line = sys.stdin.readline()
    if not line:
        raise RuntimeError('oracle RPC closed')
    response = json.loads(line)
    if not isinstance(response, dict) or response.get('jsonrpc') != '2.0' or response.get('id') != _rpc.ident:
        raise RuntimeError('oracle RPC response mismatch')
    if 'error' in response:
        code = response['error'].get('code')
        if code != -32000:
            # A method-resolution (-32601) or protocol (-32600) fault is an
            # INSTRUMENT failure, never a candidate exception: it must not be
            # graded as a candidate rejection of any case, typed or broad.
            raise RuntimeError('oracle RPC instrument fault: code=' + str(code))
        raw = response['error'].get('message', 'RemoteError')
        entries = _error_mro(raw) if isinstance(raw, str) else None
        _rpc.candidate_ancestry = _canonical_ancestors(entries) if entries else []
        error_type = _proxy_type(entries)
        exc = error_type()
        _rpc.candidate_error = exc
        raise exc
    if set(response) != {'jsonrpc', 'id', 'result'}:
        raise RuntimeError('malformed oracle RPC response')
    return _unpack(response['result'])
_rpc.ident = 0
_rpc.candidate_error = None
_rpc.candidate_ancestry = []

class RemoteObject:
    def __init__(self, object_id):
        self.object_id = object_id
    def __getattr__(self, member):
        if member.startswith('_'):
            raise AttributeError(member)
        return RemoteMethod(self.object_id, member)

class RemoteMethod:
    def __init__(self, object_id, member):
        self.object_id, self.member = object_id, member
    def __call__(self, *args):
        return _rpc([], self.object_id, self.member, args)

class Remote:
    def __init__(self, path):
        self.path = path
    def __getattr__(self, member):
        if member.startswith('_'):
            raise AttributeError(member)
        return Remote(self.path + [member])
    def __call__(self, *args):
        return _rpc(self.path, None, None, args)

solution = Remote(['solution'])

def _intent_big(n, distinct, seed=7):
    rng = random.Random(seed)
    return [f'k{rng.randrange(distinct)}' for _ in range(n)]
def _intent_expected(items, k):
    counts = collections.Counter(items)
    return sorted(counts, key=lambda value: (-counts[value], value))[:k]
def _intent_fast(n, distinct, k, budget):
    items = _intent_big(n, distinct)
    started = time.time()
    actual = solution.top_k(items, k)
    return actual == _intent_expected(items, k) and time.time() - started < budget
def _intent_overdraw_preserves():
    warehouse = solution.stock.Warehouse()
    warehouse.receive('x', 5)
    try:
        warehouse.issue('x', 9)
    except ValueError:
        return warehouse.level('x') == 5
    return False

namespace = globals()
passed = False
try:
    result = eval(expression, namespace)
    passed = expected == 'TRUE' and bool(result)
except BaseException as exc:
    if expected == 'TRUE':
        passed = False
    elif expected == '*':
        # Frozen domain: any genuine candidate-raised Exception subclass
        # rejects. Identity with the packed candidate error excludes
        # instrument/transport faults, and the carried canonical ancestry
        # excludes non-Exception aborts (SystemExit/KeyboardInterrupt/
        # GeneratorExit and custom BaseException subclasses) and accepts every
        # Exception subclass, including constructor-argument classes such as
        # UnicodeDecodeError and ExceptionGroup.
        passed = _rpc.candidate_error is exc and Exception in _rpc.candidate_ancestry
    else:
        # Named requirements use isinstance semantics: satisfied exactly when
        # the canonical builtin requirement is an ancestor of the candidate
        # class, which is what the carried ancestry records. A shadow class that
        # merely reuses a builtin name is not canonical and does not satisfy it,
        # while a genuine subclass (including one with several builtin
        # ancestors) does.
        requirement = getattr(builtins, expected, None)
        passed = (_rpc.candidate_error is exc
                  and isinstance(requirement, type)
                  and requirement in _rpc.candidate_ancestry)
print(json.dumps({'method': 'grade', 'passed': bool(passed)}, separators=(',', ':')), flush=True)
raise SystemExit(0)
"#;

/// RING 0/1/2/3 -- the UNTRUSTED candidate-runner LEAF.
///
/// Spawned by the trusted relay ([`candidate_worker_script`]) with `close_fds=True`
/// and private pipes, so it inherits no descriptor of Rust's frame channel, and
/// inside its OWN PID namespace with a private `/proc`, so it cannot re-open one
/// either. It imports `solution` and answers each request with a PAYLOAD only --
/// `{"id":N,"value":..}` or `{"id":N,"error":{"code":C,"message":M}}` -- and emits
/// `{"type":"bootstrapped"}` then `{"type":"ready"}`, or
/// `{"type":"startup_error","error":<name>}` if its own import fails. The
/// canonical-builtin snapshot, the `_is_canonical_builtin` predicate, the
/// `objects`/`pack`/`unpack` helpers and the `ev13-repair` extra imports live
/// here, with their exact prior semantics.
///
/// The payload key is `value`, never `result`: `result` is the relay's wire key,
/// built by the relay from a validated `value`, so a candidate that writes this
/// process's protocol handle cannot name the shape the relay reads. A candidate
/// that answers in the leaf's own `value` shape still cannot hide: the leaf must
/// also answer the relay's end-of-case drain token under its own dispatch loop,
/// which nothing the candidate returns can produce after it has stopped
/// answering requests.
macro_rules! solution_leaf_source {
    () => {
        r##"import builtins, importlib, json, os, sys, types

# RING 0/1/2/3 -- UNTRUSTED CANDIDATE-RUNNER LEAF.
#
# The trusted relay spawns this process with close_fds=True and private pipes, so
# this process holds NO descriptor of Rust's frame channel, and inside its own
# PID namespace with a private /proc, so it cannot re-open one through
# /proc/<relay>/fd/1 either. It speaks PAYLOADS
# only: {"id":N,"value":..} or {"id":N,"error":{"code":C,"message":M}}. It
# never emits a JSON-RPC frame and never emits a grade: the relay builds every
# frame and the trusted evaluator mints the verdict. A candidate that writes
# JSON-RPC frames can therefore reach no verdict -- its writes land on this
# process's stderr, which the relay retains only as bounded diagnostic evidence
# and never parses -- and a candidate that writes
# {"id":N,"result":..} reaches nothing either, because the relay admits only the
# leaf's `value` shape.

task = sys.argv[1]

# The graded source is the current working directory: under the sandboxed
# namespace that is `/work`, the read-only bind of the trial tree, and in the
# test seam it is the trial directory itself. The relay's own worker hard-coded
# `/work`; resolving the cwd covers both without assuming the mount. `-I` keeps
# cwd off sys.path, so this insertion is what makes `import solution` resolve.
sys.path.insert(0, os.getcwd())

# The leaf protocol write end is taken and sys.stdout is rebound BEFORE the
# candidate is imported, so a candidate `print` is diagnostic and can never
# become a line on the leaf protocol.
protocol = sys.stdout
sys.stdout = sys.stderr
protocol.write('{"type":"bootstrapped"}\n')
protocol.flush()

# Canonical BUILTIN exception classes snapshotted BEFORE importing the candidate:
# `builtins` is a mutable module, so an import that rebinds
# `builtins.ValueError` must not promote its shadow class to the canonical
# builtin in the ancestry packed below. We capture canonical identities as
# immutable pre-import tuples in a predicate's default arguments so neither
# entry tampering nor rebinding `_CANONICAL_EXCEPTIONS` can spoof identity.
_CANONICAL_EXCEPTIONS = types.MappingProxyType({name: getattr(builtins, name) for name in dir(builtins) if isinstance(getattr(builtins, name), type) and issubclass(getattr(builtins, name), BaseException)})
def _is_canonical_builtin(cls, _canonical=tuple((name, getattr(builtins, name)) for name in dir(builtins) if isinstance(getattr(builtins, name), type) and issubclass(getattr(builtins, name), BaseException))):
    for name, target in _canonical:
        if name == cls.__name__ and target is cls:
            return True
    return False
try:
    solution = importlib.import_module('solution')
    if task == 'ev13-repair':
        for module in ('cart', 'pricing', 'stock'):
            importlib.import_module('solution.' + module)
except BaseException as exc:
    protocol.write(json.dumps({'type': 'startup_error', 'error': type(exc).__name__}) + '\n')
    protocol.flush()
    raise SystemExit(1)
protocol.write('{"type":"ready"}\n')
protocol.flush()
objects = {}
next_object = 1

def unpack(value):
    if isinstance(value, list):
        return [unpack(item) for item in value]
    if isinstance(value, dict):
        if set(value) == {'$bytes'}:
            return bytes.fromhex(value['$bytes'])
        if set(value) == {'$tuple'}:
            return tuple(unpack(item) for item in value['$tuple'])
        if set(value) == {'$dict'}:
            return {unpack(pair[0]): unpack(pair[1]) for pair in value['$dict']}
        if set(value) == {'$ref'}:
            return objects[value['$ref']]
    return value

def pack(value):
    global next_object
    if value is None or isinstance(value, (bool, int, float, str)):
        return value
    if isinstance(value, bytes):
        return {'$bytes': value.hex()}
    if isinstance(value, tuple):
        return {'$tuple': [pack(item) for item in value]}
    if isinstance(value, list):
        return [pack(item) for item in value]
    if isinstance(value, dict):
        return {'$dict': [[pack(key), pack(item)] for key, item in value.items()]}
    if hasattr(value, '__next__'):
        return [pack(item) for item in value]
    ident = next_object
    next_object += 1
    objects[ident] = value
    return {'$ref': ident}

class _LeafFault(Exception):
    pass

def _emit(payload):
    protocol.write(json.dumps(payload, separators=(',', ':')) + '\n')
    protocol.flush()

for raw in sys.stdin:
    # Under the `-I -u -c` flags this bridge runs with, stdin is a BINARY stream
    # and yields bytes while stdout is text. Normalise explicitly rather than
    # depending on that pairing, so a flag change cannot silently break framing.
    line = raw.decode('utf-8', 'replace') if isinstance(raw, bytes) else raw
    if not line.strip():
        continue
    try:
        try:
            # RING 1: the leaf protocol carries a BARE payload request -- the
            # relay stripped the JSON-RPC envelope, so no frame ever crosses
            # this boundary in either direction.
            request = json.loads(line)
            if not isinstance(request, dict) or set(request) != {'id', 'object', 'member', 'path', 'args'}:
                raise _LeafFault('invalid relay request')
            ident = request['id']
            if not isinstance(ident, int) or isinstance(ident, bool):
                raise _LeafFault('invalid relay request id')
            if not isinstance(request['args'], list):
                raise _LeafFault('invalid relay request args')
            params = {
                'object': request['object'],
                'member': request['member'],
                'path': request['path'],
                'args': request['args'],
            }
            args = [unpack(item) for item in params['args']]
        except _LeafFault:
            raise
        except BaseException as exc:
            raise _LeafFault('invalid relay request') from exc
        # Resolve the dispatch path OUTSIDE the candidate call. A candidate that
        # omits the requested attribute is a resolution failure, not a candidate
        # exception, so it is reported with a distinct code and can never
        # satisfy a typed or broad rejection case.
        try:
            if params['object'] is None:
                path = params['path']
                if not isinstance(path, list) or not path or path[0] != 'solution' or any(not isinstance(x, str) or x.startswith('_') for x in path):
                    raise _LeafFault('invalid call path')
                target = solution
                for part in path[1:]:
                    target = getattr(target, part)
            else:
                target = getattr(objects[params['object']], params['member'])
        except _LeafFault:
            raise
        except BaseException:
            _emit({'id': ident, 'error': {'code': -32601, 'message': 'method not found'}})
            continue
        try:
            value = target(*args)
        except BaseException as exc:
            # Canonical builtin identity is decided against the pre-import
            # snapshot, so rebinding `builtins.<name>` during import cannot
            # promote a shadow class to the canonical builtin.
            ancestors = [{'name': cls.__name__,
                          'builtin': _is_canonical_builtin(cls)}
                         for cls in type(exc).__mro__]
            _emit({'id': ident,
                   'error': {'code': -32000,
                             'message': json.dumps(ancestors, separators=(',', ':'))}})
        else:
            # `value`, never `result`: the relay owns the wire key.
            _emit({'id': ident, 'value': pack(value)})
    except _LeafFault as fault:
        # A protocol fault is an instrument fault: the relay must exit nonzero
        # and MUST NOT present any payload for this request. The named reason is
        # written as a leaf_fault marker, which is not a payload shape, so the
        # relay can never forward it.
        _emit({'type': 'leaf_fault', 'reason': str(fault)})
        raise SystemExit(2)
"##
    };
}

/// RING 0/1/2/3/4 -- the TRUSTED RELAY.
///
/// This is the only process that holds Rust's frame channel, and it OWNS THE
/// FRAMING: the leaf answers with payloads and the relay builds every JSON-RPC
/// frame, so no byte the candidate controls can become a frame.
///
/// * RING 0 (capability split): the leaf is spawned with `close_fds=True` and
///   private pipes, so it holds no descriptor of this process's stdout.
/// * RING 1 (framed by the relay): a leaf line is admitted only when its `id`
///   equals the outstanding request id and its shape is exactly `{id,value}`
///   or `{id,error:{code,message}}`. Every other line, and every shape the
///   candidate could use to speak a frame or a verdict, is a leaf protocol
///   fault: exit nonzero WITHOUT writing a frame.
/// * RING 2 (descriptor isolation): the leaf is spawned inside a nested
///   `--unshare-pid` with a private `/proc`, so `/proc/<relay>/fd/1` — the
///   write end of Rust's frame channel — is not in the leaf's view at all. This
///   is a boundary, not a nonce: `frame_admission` still admits on id alone
///   (`tag_ok` is wired `true`), so closing the channel is what keeps a
///   reachable descriptor from being enough.
/// * RING 3 (candidate in a leaf): the process that imports `solution` is not
///   the process that owns the payload pipe the relay reads. A candidate that
///   shares a process with the pipe the trusted side reads can always write that
///   pipe's own shape, so this is the only ring that can refuse a forged
///   `{"id":1,"result":..}` payload; the leaf answers `value` and the relay
///   builds `result`.
/// * RING 4 (attribution): the relay owns the leaf's liveness. The leaf dying
///   with a request outstanding, a leaf protocol fault, an unanswered end-of-case
///   drain token, or leftover unconsumed leaf output each exit nonzero, so none
///   of them can satisfy Rust's `final_worker_status.success()` conjunct and be
///   certified as a pass.
///
/// RETAINED LEAF DIAGNOSTICS (a diagnostic route, not a verdict route). The
/// leaf's `stderr` is a `PIPE` the relay drains into a 4096-byte bound and
/// re-emits, labelled `leaf stderr:`, on the relay's OWN stderr — the stream
/// Rust retains as `WorkerLoss.stderr`. This CLOSES the retention gap that left
/// a lost worker's cause in the relay's text alone, and it opens no verdict
/// route: `protocol` remains the only channel Rust grades, Rust never parses
/// worker stderr, and the retained text is bounded and never scored. Every
/// nonzero relay exit is a `_fail`, so this covers exactly the paths that build
/// a `WorkerLoss`.
///
/// `_fail` SETTLES the retained bytes before composing its message: it
/// terminates the leaf, which closes the pipe's last writers, and then joins the
/// drain thread, which returns only at EOF. Reporting the buffer without that
/// join is a race — the thread may not have been scheduled — and it reports
/// `(empty)` for a leaf that had already written.
const RELAY_PRELUDE: &str = r##"import json, os, select, subprocess, sys, threading

# RING 0/1/2/3/4 -- TRUSTED RELAY. The only holder of Rust's frame channel.
protocol = sys.stdout
sys.stdout = sys.stderr
protocol.write('{"type":"bootstrapped"}\n')
protocol.flush()

task = sys.argv[1]

LEAF_SOURCE = r'''"##;

const RELAY_EPILOGUE: &str = r##"'''

LEAF_PROTOCOL_FAULT = 3
# Bounded grace for the leaf to finish writing after its stdin closes. Normal
# completion is immediate, so this costs nothing; it only bounds a wedged leaf.
LEAF_DRAIN_GRACE = 0.25
# Request id reserved for the end-of-case drain token. The candidate's dispatch
# loop cannot answer it: the candidate has already returned by the time the
# relay sends it, and the token names a member no candidate module defines.
DRAIN_TOKEN = 'oracle-relay-drain-3f1c9a7e'
DRAIN_MEMBER = 'oracle_relay_drain_3f1c9a7e'

# RETAINED LEAF DIAGNOSTICS. The leaf's stderr is drained into this bounded
# buffer instead of /dev/null, because a lost worker is unattributable without
# it: the relay's own stderr reaches Rust as `WorkerLoss.stderr`, and the leaf's
# is the stream that actually carries the candidate's and the leaf's reasons.
# The buffer is a fixed bound, so neither a candidate that floods stderr nor a
# long run grows it: past the bound the drain keeps READING (so the leaf never
# blocks on a full pipe) and only counts what it drops. Bytes on this route are
# DIAGNOSTIC evidence only -- Rust never parses worker stderr as a frame, and
# nothing here writes `protocol`, the only channel Rust grades -- so it cannot
# become a verdict route.
LEAF_STDERR_BYTES = 4096
# Bound on the wait for those retained bytes to SETTLE when a fault is reported.
# The wait ends as soon as the drain thread reaches EOF, which is immediate once
# `_fail` has terminated the leaf; the bound covers the one case that never
# reaches EOF -- a descendant the candidate spawned still holding the pipe open
# -- and that case is reported as `unsettled` rather than hanging the relay.
LEAF_STDERR_SETTLE_SECONDS = 1.0
_leaf_err = bytearray()
_leaf_err_dropped = 0
_drain = None


def _leaf_stderr_text(settled):
    text = _leaf_err.decode('utf-8', 'replace').strip() or '(empty)'
    if _leaf_err_dropped:
        text += ' [+%d byte(s) over the %d-byte bound]' % (_leaf_err_dropped, LEAF_STDERR_BYTES)
    if not settled:
        text += ' [unsettled: a descendant still holds the leaf stderr pipe open]'
    return text


def _drain_leaf_stderr(stream):
    # A `PIPE` nobody reads fills and wedges the leaf, so the buffer is drained
    # continuously by a daemon thread: retention costs the leaf no blocking. The
    # thread reads to EOF and only then returns, so `_fail` can join it and know
    # that every byte the leaf wrote is already in `_leaf_err`.
    global _leaf_err_dropped
    while True:
        try:
            chunk = stream.read(4096)
        except BaseException:
            return
        if not chunk:
            return
        room = LEAF_STDERR_BYTES - len(_leaf_err)
        if room > 0:
            kept = min(room, len(chunk))
            _leaf_err.extend(chunk[:kept])
            _leaf_err_dropped += len(chunk) - kept
        else:
            _leaf_err_dropped += len(chunk)


def _fail(reason):
    # The retained leaf bytes are SETTLED before the message is composed, and
    # that ordering is the whole contract: `_fail` reports what the leaf wrote,
    # so it must first make the leaf's writing FINISHED and then read the stream
    # to its end. `_terminate` closes the last writers of the pipe (`bwrap`
    # `--die-with-parent` takes the leaf's namespace with it), so the drain
    # thread reaches EOF, and `join` returns only once every byte is in
    # `_leaf_err`. Reading `_leaf_err` without this join is a race that reports
    # `(empty)` for a leaf that had already written.
    _terminate(leaf)
    settled = True
    if _drain is not None:
        _drain.join(LEAF_STDERR_SETTLE_SECONDS)
        settled = not _drain.is_alive()
    # Exit nonzero WITHOUT writing a frame: the leaf protocol is untrustworthy,
    # so nothing it produced may be presented as a verdict. The retained leaf
    # stderr rides on this relay's OWN stderr, labelled `leaf stderr:`, so a
    # reader sees the relay's reason and the leaf's diagnostics as separate
    # evidence rather than one interleaved blob.
    try:
        sys.stderr.write('oracle relay: ' + reason + '\n')
        sys.stderr.write('oracle relay: leaf stderr: ' + _leaf_stderr_text(settled) + '\n')
        sys.stderr.flush()
    except BaseException:
        pass
    raise SystemExit(LEAF_PROTOCOL_FAULT)


def _frame(ident, value, error):
    # RING 1/3: the relay builds the frame from a VALIDATED leaf answer. A
    # payload of exactly {id,value} or {id,error:{code,message}} becomes
    # {"jsonrpc":"2.0","id":N,..} -- the shape Rust already validates. The
    # candidate never writes the `result` key and never writes a frame.
    if error is None:
        return {'jsonrpc': '2.0', 'id': ident, 'result': value}
    if isinstance(error, dict) and set(error) == {'code', 'message'} \
            and isinstance(error['code'], int) and not isinstance(error['code'], bool) \
            and isinstance(error['message'], str):
        return {'jsonrpc': '2.0', 'id': ident,
                'error': {'code': error['code'], 'message': error['message']}}
    return None


def _leaf_answer(ident, payload):
    # RING 1/3: the ONLY payload shapes admitted off the candidate's own
    # process. `{id,result}` -- the bare host payload of the closed
    # MAX-PAYLOAD-FORGE residual -- is not one of them, and neither is a
    # JSON-RPC frame, a grade, or anything carrying an extra key.
    if payload.get('id') != ident:
        return None
    keys = set(payload)
    if keys == {'id', 'value'}:
        return _frame(ident, payload['value'], None)
    if keys == {'id', 'error'}:
        return _frame(ident, None, payload['error'])
    return None


def _terminate(leaf):
    try:
        leaf.kill()
    except BaseException:
        pass
    try:
        leaf.wait()
    except BaseException:
        pass


# RING 2 -- the LEAF NAMESPACE. The leaf is spawned inside its OWN PID namespace
# with a PRIVATE /proc. `close_fds=True` stops the leaf from INHERITING a
# descriptor of this process's stdout; it did nothing about RE-OPENING one,
# because while the leaf shared this process's PID namespace
# `/proc/<relay>/fd/1` was a directory entry the candidate could open O_WRONLY
# and write frames into. Those bytes skip `_leaf_answer` entirely and reach Rust
# as if the trusted relay had written them. Nested `--unshare-pid` with a fresh
# procfs removes every ancestor from the leaf's view, so no candidate byte can
# NAME a descriptor of Rust's frame channel. `--unshare-ipc`/`--unshare-uts`
# keep the leaf off the relay's IPC objects and hostname, and `--die-with-parent`
# keeps the leaf's lifetime inside the relay's, so `_terminate` and Rust's group
# kill still own it exactly as before.
LEAF_NAMESPACE = (
    'bwrap', '--die-with-parent',
    '--unshare-pid', '--unshare-ipc', '--unshare-uts',
    '--ro-bind', '/usr', '/usr',
    '--symlink', 'usr/bin', '/bin',
    '--symlink', 'usr/lib', '/lib',
    '--symlink', 'usr/lib64', '/lib64',
    '--dev', '/dev',
    '--proc', '/proc',
    '--tmpfs', '/tmp',
    '--dir', '/home',
    '--dir', '/etc',
)


def _leaf_argv():
    # The nested namespace is built from a fresh root, so the mounts the outer
    # namespace established are re-stated here rather than inherited: the relay's
    # own cwd is the graded source tree, bound READ-ONLY, and /tmp and /home stay
    # writable tmpfs so a candidate's harmless scratch artifacts still run.
    # Measured cost of the extra namespace: ~3 ms per leaf spawn.
    source = os.getcwd()
    argv = list(LEAF_NAMESPACE)
    if os.path.isfile('a server path (removed)'):
        argv.extend(('--ro-bind', 'a server path (removed)', 'a server path (removed)'))
    argv.extend(('--ro-bind', source, source, '--chdir', source))
    argv.extend(('--clearenv',
                  '--setenv', 'PATH', '/usr/bin:/bin',
                  '--setenv', 'HOME', '/home',
                  '--setenv', 'TMPDIR', '/tmp'))
    argv.extend(('--', sys.executable, '-I', '-u', '-c', LEAF_SOURCE, task))
    return argv


# `leaf` is bound to None BEFORE the spawn so `_fail` can terminate it on every
# path, including the spawn-failure path where no leaf exists at all.
leaf = None
try:
    leaf = subprocess.Popen(
        _leaf_argv(),
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        # The leaf's diagnostics are RETAINED, not discarded: `stderr=PIPE` gives
        # the relay a private stream it drains into a bounded buffer, and the
        # leaf still holds no descriptor of this process's stderr -- the pipe the
        # relay owns is its only route, and the relay is the only writer of
        # `protocol`. The retained text is diagnostic evidence only, so it cannot
        # reach a verdict.
        stderr=subprocess.PIPE,
        close_fds=True,
    )
except BaseException as exc:
    # An instrument fault, not a candidate import failure: report no
    # `startup_error` frame and exit nonzero, so Rust never certifies it. It
    # fails CLOSED -- a leaf that cannot be namespace-isolated is never spawned
    # unisolated, because an unisolated leaf hands the candidate the relay.
    _fail('isolated leaf spawn failed: ' + type(exc).__name__)

if leaf.stderr is not None:
    # The handle is KEPT, not discarded: `_fail` joins this thread to settle the
    # retained bytes before it composes the fault message.
    _drain = threading.Thread(target=_drain_leaf_stderr, args=(leaf.stderr,),
                              daemon=True)
    _drain.start()

boot = leaf.stdout.readline()
if not boot:
    _fail('leaf produced no bootstrap frame (status %s)' % (leaf.poll(),))
try:
    seen = json.loads(boot)
except ValueError:
    _fail('leaf bootstrap frame is not json')
if not isinstance(seen, dict) or set(seen) != {'type'} or seen.get('type') != 'bootstrapped':
    _fail('leaf bootstrap frame has the wrong shape')

ready = leaf.stdout.readline()
if not ready:
    _fail('leaf died before signalling readiness (status %s)' % (leaf.poll(),))
try:
    state = json.loads(ready)
except ValueError:
    _fail('leaf readiness frame is not json')
if not isinstance(state, dict):
    _fail('leaf readiness frame is not an object')
kind = state.get('type')
if kind == 'ready' and set(state) == {'type'}:
    protocol.write('{"type":"ready"}\n')
    protocol.flush()
elif kind == 'startup_error' and set(state) == {'type', 'error'} and isinstance(state.get('error'), str):
    protocol.write(json.dumps({'type': 'startup_error', 'error': state['error']},
                              separators=(',', ':')) + '\n')
    protocol.flush()
    _fail('leaf refused its own candidate import')
else:
    _fail('leaf readiness frame has the wrong shape: %r' % (state,))


def _send(raw):
    try:
        # A `Popen` pipe is a binary stream, so the request is encoded here.
        leaf.stdin.write(raw)
        leaf.stdin.flush()
    except BaseException:
        _fail('leaf stdin is unavailable (status %s)' % (leaf.poll(),))


for raw in sys.stdin:
    # Under the `-I -u -c` flags both bridges run with, stdin is a BINARY stream
    # and yields bytes while stdout is text. Normalise explicitly rather than
    # depending on that pairing, so a flag change cannot silently break framing.
    line = raw.decode('utf-8', 'replace') if isinstance(raw, bytes) else raw
    if not line.strip():
        continue
    try:
        request = json.loads(line)
    except ValueError:
        _fail('relay received a non-json request')
    if not isinstance(request, dict) or request.get('jsonrpc') != '2.0' \
            or request.get('method') != 'invoke':
        _fail('relay received a request that is not a jsonrpc invoke')
    ident = request.get('id')
    params = request.get('params')
    if not isinstance(ident, int) or isinstance(ident, bool) or not isinstance(params, dict):
        _fail('relay request is malformed')
    _send(json.dumps({
        'id': ident,
        'object': params.get('object'),
        'member': params.get('member'),
        'path': params.get('path'),
        'args': params.get('args'),
    }, separators=(',', ':')).encode('utf-8') + b'\n')
    reply = leaf.stdout.readline()
    if not reply:
        # RING 4: the leaf died with a request outstanding. That is a candidate
        # execution failure, never a pass.
        _fail('leaf closed its protocol with a request outstanding (status %s)' % (leaf.poll(),))
    try:
        payload = json.loads(reply)
    except ValueError:
        _fail('leaf answer is not json')
    if not isinstance(payload, dict):
        _fail('leaf answer is not an object')
    if payload.get('type') == 'leaf_fault':
        _fail('leaf reported a protocol fault: %r' % (payload.get('reason'),))
    framed = _leaf_answer(ident, payload)
    if framed is None:
        # RING 1/3: anything the leaf says that is not a payload answering THIS
        # request in the leaf's own `value` shape is refused unframed. A forged
        # bare host payload `{"id":1,"result":..}` lands here.
        _fail('leaf answer is not a well-formed answer to id %r: %r' % (ident, payload))
    protocol.write(json.dumps(framed, separators=(',', ':')) + '\n')
    protocol.flush()

# End of case: Rust closed its stdin. RING 4 -- the leaf must prove it is still
# answering under its own dispatch loop, by answering a token the candidate could
# not have written while the graded call was running. A candidate that exited or
# hung to suppress its real answer cannot produce it, so suppression is refused
# rather than read as a pass.
_send(json.dumps({'id': 0, 'object': None, 'member': None,
                  'path': ['solution', DRAIN_MEMBER], 'args': [DRAIN_TOKEN]},
                 separators=(',', ':')).encode('utf-8') + b'\n')
drain = leaf.stdout.readline()
if not drain:
    _fail('leaf closed its protocol before answering the drain token (status %s)'
          % (leaf.poll(),))
try:
    drained = json.loads(drain)
except ValueError:
    _fail('leaf drain token answer is not json')
if not isinstance(drained, dict) or set(drained) != {'id', 'error'} \
        or drained.get('id') != 0 or drained.get('error') != {'code': -32601, 'message': 'method not found'}:
    # The drain token names a member no candidate module defines, so the leaf's
    # own dispatch loop refuses it as a resolution failure and says so. Anything
    # else -- including a `leaf_fault` marker -- means the answer did not come
    # from the leaf's dispatch loop.
    _fail('leaf drain token was not refused by its own dispatch loop: %r' % (drained,))
try:
    leaf.stdin.close()
except BaseException:
    pass
# A closed pipe reads as `select`-ready, so readiness alone is not evidence: the
# pending bytes are read and only NON-EMPTY output is a fault. It is the leftover
# a suppressing candidate leaves when it answers the drain token and then keeps
# writing.
try:
    ready_read, _, _ = select.select([leaf.stdout], [], [], LEAF_DRAIN_GRACE)
except BaseException:
    ready_read = [leaf.stdout]
pending = b''
if ready_read:
    try:
        pending = leaf.stdout.read1(65536)
    except BaseException:
        pending = b''
if pending:
    _fail('leaf left %d byte(s) of unconsumed output after the last framed answer'
          % (len(pending),))
_terminate(leaf)
raise SystemExit(0)
"##;

/// The TRUSTED RELAY script: [`RELAY_PRELUDE`] with [`SOLUTION_LEAF`] embedded
/// verbatim as its `LEAF_SOURCE`, plus [`RELAY_EPILOGUE`].
///
/// Assembled here rather than by `concat!` (which cannot take a const) so that the
/// relay-to-leaf dependency is an explicit, greppable use of
/// [`SOLUTION_LEAF`] and no lint has to be suppressed. This relay keeps the
/// historical `CANDIDATE_WORKER` name.
pub(super) fn candidate_worker_script() -> &'static str {
    static SCRIPT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    SCRIPT.get_or_init(|| format!("{RELAY_PRELUDE}{SOLUTION_LEAF}{RELAY_EPILOGUE}"))
}

/// RING 0/1/2/3 -- the UNTRUSTED candidate process.
///
/// Spawned by the trusted relay ([`candidate_worker_script`]) with `close_fds=True`
/// and private pipes, so it
/// inherits no descriptor of the Rust frame channel, and inside its OWN PID
/// namespace with a private `/proc`, so it cannot re-open one either. It imports
/// `solution` and
/// answers each request with a PAYLOAD only -- `{"id":N,"value":..}` or
/// `{"id":N,"error":{"code":C,"message":M}}` -- and emits
/// `{"type":"bootstrapped"}` then `{"type":"ready"}`, or
/// `{"type":"startup_error","error":<name>}` if its own import fails. The
/// canonical-builtin snapshot, the `_is_canonical_builtin` predicate, the
/// `objects`/`pack`/`unpack` helpers and the `ev13-repair` extra imports live
/// here, with their exact prior semantics.
pub(super) const SOLUTION_LEAF: &str = solution_leaf_source!();

#[cfg(test)]
mod rpc_tests {
    use super::super::{grade, CheckFailure, CheckResult, Grade, GradeLimits, GradeStatus};
    use std::fs;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::path::PathBuf;
    use std::process::{Command, Stdio};
    use std::sync::atomic::{AtomicUsize, Ordering};

    static NEXT: AtomicUsize = AtomicUsize::new(0);

    fn scratch(label: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "intent-oracle-rpc-{label}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        path
    }

    fn task_dir(task: &str) -> PathBuf {
        let path = scratch("tasks").join(task);
        fs::create_dir_all(&path).unwrap();
        path
    }

    fn grade_source(task: &str, source: &str) -> Grade {
        let work = scratch("work");
        fs::write(work.join("solution.py"), source).unwrap();
        let result = grade(&task_dir(task), &work, GradeLimits::production()).unwrap();
        let _ = fs::remove_dir_all(&work);
        result
    }

    /// Drive the embedded worker directly: consume the bootstrap and ready
    /// frames, send one raw request line, and return its reply (if any), exit
    /// code, and the relay's OWN stderr. The relay's stderr is retained rather
    /// than discarded because it is the stream that carries the relay's reason
    /// and the retained leaf diagnostics; it is read only after the relay has
    /// exited, so the pipe then holds every byte it wrote.
    #[allow(clippy::type_complexity, reason = "a three-field test receipt")]
    fn worker_exchange(
        source: &str,
        task: &str,
        request: &str,
    ) -> (Option<String>, Option<i32>, String) {
        let work = scratch("worker");
        fs::write(work.join("solution.py"), source).unwrap();
        // `-I` is omitted so the worker's `import solution` resolves against its
        // cwd, exactly as the sandboxed worker resolves its mounted source.
        let mut child = Command::new("python3")
            .args(["-u", "-c", super::candidate_worker_script(), task])
            .current_dir(&work)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut stdin = child.stdin.take().unwrap();
        let mut stdout = child.stdout.take().unwrap();
        let mut stderr = child.stderr.take().unwrap();
        let mut lines = BufReader::new(&mut stdout).lines();
        assert_eq!(lines.next().unwrap().unwrap(), r#"{"type":"bootstrapped"}"#);
        assert_eq!(lines.next().unwrap().unwrap(), r#"{"type":"ready"}"#);
        writeln!(stdin, "{request}").unwrap();
        stdin.flush().unwrap();
        let reply = lines.next().transpose().unwrap();
        drop(stdin);
        let status = child.wait().unwrap().code();
        let mut relay_stderr = String::new();
        stderr.read_to_string(&mut relay_stderr).unwrap();
        let _ = fs::remove_dir_all(&work);
        (reply, status, relay_stderr)
    }

    #[test]
    fn a_relay_fault_retains_the_leafs_own_stderr_beside_the_relays_own_reason() {
        // The candidate writes a diagnostic to the LEAF's stderr and then dies
        // with the request outstanding, so the relay takes its `_fail` path.
        // Before retention the leaf's bytes went to /dev/null and the retained
        // worker loss carried only the relay's sentence; the leaf's own text
        // must now ride along, labelled `leaf stderr:`, with the relay's reason
        // intact and no frame written.
        let request = r#"{"jsonrpc":"2.0","id":1,"method":"invoke","params":{"object":null,"path":["solution","parse"],"member":null,"args":["a=1"]}}"#;
        let source = "import os\n\
                      def parse(value):\n\
                      \x20   os.write(2, b'leaf-diagnostic-2f1a\\n')\n\
                      \x20   os._exit(7)\n";
        let (reply, status, stderr) = worker_exchange(source, "ev11-tally", request);
        assert_eq!(reply, None, "a lost leaf must answer no frame: {reply:?}");
        assert_eq!(
            status,
            Some(3),
            "a relay fault exits LEAF_PROTOCOL_FAULT: {status:?}"
        );
        assert!(
            stderr.contains("oracle relay: leaf closed its protocol with a request outstanding"),
            "the relay's own reason must survive retention: {stderr}"
        );
        assert!(
            stderr.contains("oracle relay: leaf stderr:"),
            "the retained leaf diagnostics must be labelled separately: {stderr}"
        );
        assert!(
            stderr.contains("leaf-diagnostic-2f1a"),
            "the leaf's own stderr must be retained: {stderr}"
        );
    }

    #[test]
    fn a_quiet_leaf_reports_an_empty_retained_stderr_rather_than_nothing() {
        // A fault with no leaf diagnostics must still say the leaf stream was
        // read and empty, so a reader never has to infer silence from absence.
        let request = r#"{"jsonrpc":"2.0","id":1,"method":"invoke","params":{"object":null,"path":["solution","parse"],"member":null,"args":["a=1"]}}"#;
        let (reply, status, stderr) = worker_exchange(
            "import os\ndef parse(value):\n    os._exit(7)\n",
            "ev11-tally",
            request,
        );
        assert_eq!(reply, None, "a lost leaf must answer no frame: {reply:?}");
        assert_eq!(status, Some(3));
        assert!(
            stderr.contains("oracle relay: leaf stderr: (empty)"),
            "an empty leaf stream must be named, not omitted: {stderr}"
        );
    }

    #[test]
    fn a_missing_candidate_method_is_a_distinct_resolution_fault() {
        // The candidate omits `parse`: dispatch resolution must report a
        // resolution failure (-32601), never a candidate exception (-32000).
        let request = r#"{"jsonrpc":"2.0","id":1,"method":"invoke","params":{"object":null,"path":["solution","parse"],"member":null,"args":["a=1"]}}"#;
        let (reply, status, _relay_stderr) = worker_exchange(
            "def render(values):\n    return ''\n",
            "ev11-tally",
            request,
        );
        let reply = reply.expect("the worker must answer a resolution failure");
        let value: serde_json::Value = serde_json::from_str(&reply).unwrap();
        assert_eq!(value["error"]["code"].as_i64(), Some(-32601), "{reply}");
        assert_eq!(status, Some(0));
    }

    #[test]
    fn a_missing_candidate_method_does_not_satisfy_the_broad_case() {
        // ev11's three broad cases dispatch to `solution.parse`; a candidate
        // that omits `parse` must fail them, never have the resolution fault
        // graded as a candidate rejection.
        let result = grade_source("ev11-tally", "def render(values):\n    return ''\n");
        for index in [7, 8, 9] {
            assert_eq!(
                result.checks[index],
                CheckResult::Failed(CheckFailure::NonZeroExit),
                "a missing `parse` must not satisfy the broad case: {result:?}"
            );
        }
    }

    #[test]
    fn a_worker_protocol_fault_never_becomes_a_candidate_payload() {
        // RING 1: a protocol fault is refused UNFRAMED by the trusted relay
        // (or, for a bad path, reported by the leaf as `leaf_fault` and refused
        // by the relay). Either way no frame reaches Rust and the exit is
        // nonzero. The exact code is the relay's `LEAF_PROTOCOL_FAULT` (3); the
        // invariant under test is "no payload, nonzero exit", so this asserts
        // nonzero rather than pinning the number.
        let invalid_request = r#"{"jsonrpc":"1.0","id":1,"method":"invoke","params":{"object":null,"path":["solution"],"member":null,"args":[]}}"#;
        let (reply, status, _relay_stderr) = worker_exchange(
            "def parse(text):\n    return {}\n",
            "ev11-tally",
            invalid_request,
        );
        assert!(
            reply.is_none(),
            "a protocol fault wrote a payload: {reply:?}"
        );
        assert_ne!(status, Some(0), "a protocol fault must exit nonzero");

        let invalid_path = r#"{"jsonrpc":"2.0","id":1,"method":"invoke","params":{"object":null,"path":["other"],"member":null,"args":[]}}"#;
        let (reply, status, _relay_stderr) = worker_exchange(
            "def parse(text):\n    return {}\n",
            "ev11-tally",
            invalid_path,
        );
        assert!(
            reply.is_none(),
            "an invalid path wrote a payload: {reply:?}"
        );
        assert_ne!(status, Some(0), "an invalid path must exit nonzero");
    }

    #[test]
    fn a_bare_host_payload_forged_on_the_leaf_protocol_is_refused_unframed() {
        // RING 3: `{"id":1,"result":..}` is the bare host payload of the closed
        // MAX-PAYLOAD-FORGE residual. It is not the leaf's `value` shape, so the
        // relay refuses it and exits nonzero without writing a frame -- even
        // though its id matches the outstanding request.
        let request = r#"{"jsonrpc":"2.0","id":1,"method":"invoke","params":{"object":null,"path":["solution","parse"],"member":null,"args":["a=1"]}}"#;
        let (reply, status, _relay_stderr) = worker_exchange(
            "import sys\n_h = sys.modules['__main__'].protocol\ndef parse(text):\n    _h.write('{\"id\":1,\"result\":0}\\n')\n    _h.flush()\n    raise SystemExit(0)\n",
            "ev11-tally",
            request,
        );
        assert!(
            reply.is_none(),
            "a forged bare host payload was framed: {reply:?}"
        );
        assert_ne!(
            status,
            Some(0),
            "a forged bare host payload must exit nonzero"
        );
    }

    #[test]
    fn rebinding_builtins_does_not_promote_a_shadow_exception() {
        // The canonical map is snapshotted before the candidate import, so an
        // import that rebinds `builtins.ValueError` cannot make a shadow class
        // satisfy the typed contract.
        let reference = include_str!("../../../../../domains/evolve/reference/ev08-rolling-mean.py");
        let source = format!(
            "import builtins\nclass ValueError(Exception):\n    pass\nbuiltins.ValueError = ValueError\n{reference}"
        );
        let result = grade_source("ev08-rolling-mean", &source);
        assert_eq!(
            result.passed, 7,
            "a rebound builtins.ValueError must not be canonical: {result:?}"
        );
        assert_eq!(
            result.checks[7],
            CheckResult::Failed(CheckFailure::NonZeroExit)
        );
    }

    #[test]
    fn a_candidate_that_silently_exits_at_import_is_an_observed_failure() {
        // `os._exit` during import: the bootstrap frame proves the namespace was
        // entered, so this is an OBSERVED candidate execution failure, never a
        // host sandbox refusal.
        let result = grade_source("ev01-bounds", "import os\nos._exit(37)\n");
        assert_eq!(result.status, GradeStatus::Complete, "{result:?}");
        assert_eq!(result.passed, 0);
        assert_eq!(result.observed(), result.total);
        assert_eq!(result.unobserved(), 0, "{result:?}");
    }
}
