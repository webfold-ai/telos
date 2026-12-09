use serde_json::Value;

use crate::decide;
use crate::options::Options;

/// `intent_decide` — ask the local decision service which of the caller's own
/// labels holds for each input.
///
/// **Two renderings of one outcome.** The `structuredContent` is
/// [`decide::Outcome::to_json`] and the text is [`decide::Outcome::render`], so a
/// harness reading either sees the same rows, the same `refused` and the same
/// threshold in force. The service is reached over the address `--decide-server`
/// named, else `$INTENT_DECIDE_SERVER`, else `127.0.0.1:8765`.
///
/// **A below-threshold result is `Ok`, not `Err`.** The service answers 200 with
/// `refused: true` and `best: null`, so this returns `isError: false` and a text
/// line naming the threshold that refused. Only a failure to *ask* — no address,
/// no connect inside the timeout, a non-200, a body that is not the documented
/// shape — is an `Err`, and it names which of the seven causes it was.
///
/// Cost: one blocking HTTP round trip, O(request bytes + response bytes); the
/// per-call figures and the response ceiling are [`decide::call`]'s.
pub(crate) fn intent_decide(
    options: &Options,
    arguments: &Value,
) -> Result<(Value, String), String> {
    let request =
        decide::Request::from_arguments(arguments).map_err(|refusal| refusal.message())?;
    let outcome = decide::call(&options.decide_server, &request, decide::DEFAULT_TIMEOUT)
        .map_err(|refusal| refusal.message())?;
    Ok((
        outcome.to_json(&options.decide_server, &request),
        outcome.render(),
    ))
}
