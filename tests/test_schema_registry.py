"""Resolve the canonical schema files offline using their existing wire identities."""

import copy
import json
from pathlib import Path
import unittest

from jsonschema import Draft202012Validator, FormatChecker, ValidationError
from referencing import Registry, Resource
from referencing.exceptions import NoSuchResource, Unresolvable


ROOT = Path(__file__).resolve().parents[1]
SCHEMAS = {
    "proposal": "telos-policy/schemas/action-proposal.schema.json",
    "receipt": "telos-receipt/schemas/decision-receipt.schema.json",
    "event": "telos-receipt/schemas/economic-event.schema.json",
    "pattern": "margin/packages/domain-packs/schema/pattern.schema.json",
}
IDENTIFIER = "00000000-0000-4000-8000-000000000001"


def offline_only(uri):
    # A schema identifier is not permission to retrieve a network resource.
    raise NoSuchResource(ref=uri)


class SchemaRegistryTests(unittest.TestCase):
    def setUp(self):
        self.schemas = {name: json.loads((ROOT / path).read_text()) for name, path in SCHEMAS.items()}
        self.registry = Registry(retrieve=offline_only).with_resources(
            (schema["$id"], Resource.from_contents(schema)) for schema in self.schemas.values()
        )

    def validator(self, name):
        return Draft202012Validator(
            {"$ref": self.schemas[name]["$id"]},
            registry=self.registry,
            format_checker=FormatChecker(),
        )

    def test_proposal_identity_resolves_and_preserves_decimal_money_contract(self):
        proposal = {
            "action_id": IDENTIFIER,
            "hypothesis_id": IDENTIFIER,
            "objective": "Increase collected contribution profit",
            "capabilities": ["ops.collect_receivable"],
            "estimated_cost": {"base": "1.00", "worst_case": "2.00", "currency": "USDC"},
            "expected_incremental_profit": {"mean": "3.00", "lower_bound": "1.00"},
            "maximum_loss": "2.00",
            "time_to_evidence_hours": 1,
            "attribution_method": "direct_reconciliation",
            "stop_conditions": ["no independent verification"],
            "rollback_plan": "stop the action",
        }
        validator = self.validator("proposal")
        validator.validate(proposal)
        invalid = copy.deepcopy(proposal)
        invalid["estimated_cost"]["base"] = 1.0
        with self.assertRaises(ValidationError):
            validator.validate(invalid)

    def test_receipt_identity_preserves_policy_fields_and_hash_shape(self):
        receipt = {
            "receipt_id": IDENTIFIER, "action_id": IDENTIFIER, "tenant_id": IDENTIFIER,
            "cycle_id": "constructed-cycle", "emitted_at": "2026-11-30T00:00:00Z",
            "state_observed": {}, "alternatives_considered": [],
            "forecast": {"mean": "1.00", "lower_bound": "0.50", "upper_bound": "2.00"},
            "rule_versions": {"cedar_policy_version": "constructed", "jdm_ruleset_version": "constructed", "constraint_engine_version": "constructed"},
            "cedar_decision": {"decision": "ALLOW", "request_digest": "constructed"},
            "wallet_contract_checks": [], "tools_invoked": [], "outputs": {},
            "external_verification": [], "accounting_entries": [], "next_action": "hold",
            "canonical_hash": "0x" + "0" * 64,
        }
        validator = self.validator("receipt")
        validator.validate(receipt)
        for field, value in [("cedar_decision", None), ("canonical_hash", "0" * 64)]:
            with self.subTest(field=field), self.assertRaises(ValidationError):
                validator.validate({**receipt, field: value})

    def test_event_identity_preserves_amount_and_idempotency_contracts(self):
        event = {
            "event_id": IDENTIFIER, "tenant_id": IDENTIFIER,
            "occurred_at": "2026-11-30T00:00:00Z", "recorded_at": "2026-11-30T00:00:00Z",
            "event_type": "capital.injected", "amount": "10.00", "currency": "USDC",
            "accounting_class": "capital", "source": {"system": "manual", "reference": "constructed"},
            "confidence": 1, "idempotency_key": "constructed-event",
        }
        validator = self.validator("event")
        validator.validate(event)
        for field, value in [("amount", 10.0), ("idempotency_key", "")]:
            with self.subTest(field=field), self.assertRaises(ValidationError):
                validator.validate({**event, field: value})

    def test_domain_pattern_resolves_internal_decimal_reference_offline(self):
        pattern = {
            "pattern_id": "constructed.collect", "domain": "constructed", "name": "Collect",
            "purpose": "settlement", "trigger": {"kind": "receivable_overdue"},
            "play": {"action_class": "collect", "capability": "ops.collect_receivable"},
            "economics": {"estimated_cost_nominal": "1.00", "cost_overrun_factor": "1.00", "expected_revenue_low": "2.00", "provenance": {"basis": "assumption"}},
            "attribution": {"method": "direct_reconciliation", "attribution_window_days": 1},
            "controls": {"stop_conditions": ["unverified"], "kill_threshold": "0.00", "scale_threshold": "1.00"},
        }
        validator = self.validator("pattern")
        validator.validate(pattern)
        invalid = copy.deepcopy(pattern)
        invalid["economics"]["estimated_cost_nominal"] = 1.0
        with self.assertRaises(ValidationError):
            validator.validate(invalid)

    def test_unregistered_identifier_fails_without_a_network_fallback(self):
        validator = Draft202012Validator({"$ref": "urn:telos:unregistered-schema"}, registry=self.registry)
        with self.assertRaises(Unresolvable):
            validator.validate({})


if __name__ == "__main__":
    unittest.main()
