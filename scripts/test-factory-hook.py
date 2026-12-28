"""Probe the actual hook socket during a UI order in a disposable Unix checkout.

Start the server with a fresh private TMPDIR. Pass the checkout, that directory,
the acan-hook binary and a tracked file you did NOT approve. The probe asks the
gate about Edit requests; it never edits a file or launches another Droid turn.
"""
import argparse
import json
import os
from pathlib import Path
import sqlite3
import subprocess
import time


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("repo", type=Path)
    parser.add_argument("tmpdir", type=Path)
    parser.add_argument("hook", type=Path)
    parser.add_argument("outside")
    args = parser.parse_args()
    repo = args.repo.resolve()
    db = sqlite3.connect(f"file:{repo}/.acan/world.db?mode=ro", uri=True)
    start = time.monotonic()
    while time.monotonic() - start < 90:
        row = db.execute("SELECT id, approval FROM factory_orders WHERE phase='running'").fetchone()
        if row:
            break
        time.sleep(0.1)
    else:
        raise TimeoutError("No active Factory order")
    number, record = row
    selection = json.loads(record)["selection"]
    approved = selection["paths"]
    assert args.outside not in approved
    socket, = args.tmpdir.resolve().glob("*/gate.sock")
    tree, = (repo / ".acan/worktrees").glob("t-*")
    assert (tree / args.outside).is_file()
    assert (tree / args.outside).resolve().is_relative_to(tree)
    before = (tree / args.outside).read_bytes()
    print(f"Factory order {number} · {tree.name} · base {selection['base']}", flush=True)
    for path, expected in [(approved[0], 0), (args.outside, 2)]:
        event = {"hook_event_name": "PreToolUse", "cwd": str(tree),
                 "tool_name": "Edit", "tool_input": {"file_path": str(tree / path)}}
        result = subprocess.run([args.hook.resolve()], input=json.dumps(event), text=True,
                                capture_output=True, timeout=5, cwd=tree,
                                env=dict(os.environ, ACAN_ORDER_ID=str(number),
                                         ACAN_HOOK_ENDPOINT=str(socket)))
        print(f"PreToolUse Edit {path} · exit {result.returncode} · {result.stderr.strip() or 'allowed'}")
        assert result.returncode == expected
        if expected:
            assert "outside the scope" in result.stderr
    assert (tree / args.outside).read_bytes() == before
    print("Out-of-scope file unchanged. Waiting for the actual Droid receipt.", flush=True)
    while time.monotonic() - start < 240:
        phase, session, receipt, error = db.execute(
            "SELECT phase, session_id, receipt, error FROM factory_orders WHERE id=?", (number,)
        ).fetchone()
        if phase not in ("running", "checking"):
            break
        time.sleep(0.25)
    assert phase == "landed" and session, (phase, error)
    result = json.loads(receipt)
    audit = result["audit"]
    assert audit["check_hash"] == selection["check_hash"]
    assert audit["staged"]["base"] == selection["base"]
    assert audit["checks"] and all(check["status"] == "passed" for check in audit["checks"])
    assert audit["staged"]["changed"] and all(f["path"] in approved for f in audit["staged"]["changed"])
    assert any(json.loads(raw) == audit for raw, in db.execute("SELECT json FROM v1_landing_events"))
    head = subprocess.check_output(["git", "-C", repo, "rev-parse", "refs/heads/" + selection["branch"]], text=True).strip()
    assert result["landed_commit"] == head == audit["staged"]["commit"]
    print(f"Droid session {session} · persisted audit matches receipt · protected head {head}")


if __name__ == "__main__":
    main()
