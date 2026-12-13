#!/usr/bin/env python3
"""Validate `rubicon emit --to ir` output against docs/ir-schema.json.

    rubicon emit spec.md --to ir | python3 scripts/validate-ir.py
"""
import json
import pathlib
import sys

import jsonschema  # pip install jsonschema

schema = json.loads((pathlib.Path(__file__).parent.parent / "docs" / "ir-schema.json").read_text())
validator = jsonschema.validators.validator_for(schema)(schema)
errors = sorted(validator.iter_errors(json.load(sys.stdin)), key=lambda e: list(e.absolute_path))
for e in errors:
    print("/".join(map(str, e.absolute_path)) or "(root)", e.message, file=sys.stderr)
sys.exit(1 if errors else 0)
