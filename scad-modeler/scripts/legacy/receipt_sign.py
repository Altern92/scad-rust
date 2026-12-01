#!/usr/bin/env python3
"""HMAC receipts (P28, 2026-11-29): validate_scad.sh signs build/.validation_state.json with a
per-machine key; the stop gate trusts only a receipt whose signature checks out.

Why: the gate already blocks a receipt written with Edit/Write or a shell redirect, but a receipt
made by a script (python -c "json.dump(...)") passed. Now such a receipt is unsigned and blocks.
shortcut: the key is a 0600 file of the same user, so an agent that reads it can still forge;
the gate blocks sessions that touch the key or run this signer, not a script that imports it.

Key: $SCAD_RECEIPT_KEY, else ~/.config/scad-modeler/receipt.key (made on first sign).
Usage: receipt_sign.py sign <state.json>   |   receipt_sign.py verify <state.json> (exit 0/1)
"""
import hashlib, hmac, json, os, secrets, sys


def key_path():
    return os.path.expanduser(os.environ.get("SCAD_RECEIPT_KEY") or "~/.config/scad-modeler/receipt.key")


def _key(create=False):
    p = key_path()
    if create and not os.path.exists(p):
        os.makedirs(os.path.dirname(p) or ".", exist_ok=True)
        try:
            fd = os.open(p, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
            with os.fdopen(fd, "w") as fh:
                fh.write(secrets.token_hex(32))
        except FileExistsError:  # another run made it first
            pass
    with open(p, "rb") as fh:
        return fh.read().strip()


def _mac(rec, key):
    body = json.dumps({k: v for k, v in rec.items() if k != "hmac"}, sort_keys=True, separators=(",", ":"))
    return hmac.new(key, body.encode(), hashlib.sha256).hexdigest()


def sign(path):
    with open(path, encoding="utf-8") as fh:
        rec = json.load(fh)
    rec["hmac"] = _mac(rec, _key(create=True))
    tmp = path + ".tmp"
    with open(tmp, "w", encoding="utf-8") as fh:
        json.dump(rec, fh, separators=(",", ":"))
    os.replace(tmp, path)


def verify(rec):
    """True only for a dict whose "hmac" matches this machine's key (no key -> False)."""
    if not isinstance(rec, dict):
        return False
    try:
        key = _key()
    except OSError:
        return False
    return hmac.compare_digest(str(rec.get("hmac", "")), _mac(rec, key))


if __name__ == "__main__":
    if len(sys.argv) != 3 or sys.argv[1] not in ("sign", "verify"):
        sys.exit(__doc__)
    if sys.argv[1] == "sign":
        sign(sys.argv[2])
    else:
        with open(sys.argv[2], encoding="utf-8") as fh:
            sys.exit(0 if verify(json.load(fh)) else 1)
