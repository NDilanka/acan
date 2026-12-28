# Factory: one real local Rust order

Use a clean, **trusted disposable Git checkout**. Approval starts a billed Droid turn. If the checks pass, Acan installs a commit on the local protected branch. It does not push. The worktree and hooks are not a sandbox: Cargo build scripts, procedural macros and tests execute locally.

## Start

You need Git, Rust, a signed-in Droid CLI **1.38.0** with access to `claude-haiku-4-5-20251001`, and the checkout's Cargo dependencies cached. The Factory job uses structured Edit calls, low autonomy and a process-local hooks file. It does not install anything in your Droid settings. Keep hooks enabled.

From this workspace, with `repo` set to the absolute path of your scratch checkout:

```sh
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/target}"
cargo build --locked -j 2 -p acan-server -p acan-hook
"$CARGO_TARGET_DIR/debug/acan" serve --repo "$repo" --web "$PWD/web" --no-update-check
```

Open the loopback address printed by `acan serve`. Use the owner token in the checkout's `.acan/tokens.json` locally. Do not paste it into an order. The UI keeps it in memory until reload.

1. In **Repo Map**, pick one or more crate directories. The map uses the protected commit, not uncommitted files. It lists tracked regular Rust files under `src/` beside a `Cargo.toml`, not new files, dependency edges or Cargo package metadata.
2. Enter a one-line intent and uncheck anything the order should not edit. Select **Review scope**. Verify the exact paths, branch, revision and check. The prompt, including paths, is limited to 2,000 characters.
3. **Approve & dispatch** runs one order per project. Watch **Factory** and respond to a pending Card if needed. The server checks the candidate against the approved files and runs `cargo test --workspace --offline -j 2` on a clean candidate snapshot with a 120-second budget. That check can fail if dependencies or required external services are missing.
4. **Open receipt** shows the actual changed files, output, check digest, session and installed commit, if any. **Orders** lists the latest 50. A failed check does not install. A startup or staging failure has an error instead of a receipt. After interruption inspect the branch before retrying: the pre-install audit alone is not proof of installation.

## Boundaries and verification

The same-origin `/api/factory` routes require the project owner. The server stores file approvals and results in `factory_orders` in `.acan/world.db`; `v1_landing_events` holds pre-install authorizations. These orders use the project job loop, Git locks, Droid runner, hook gate and V1 landing gate. They do not go through the older behavior-witness contract, its MCP receipt or its origin event sequence.

To check the live hook on Unix, give `acan serve` its own short, private `TMPDIR` (mode 0700) and use a scratch repo with no other Acan worktrees. Before clicking **Approve & dispatch**, run:

```sh
python3 scripts/test-factory-hook.py "$repo" "$TMPDIR" "$CARGO_TARGET_DIR/debug/acan-hook" crates/other/src/lib.rs
```

Replace the last argument with an **existing, unchecked** file. This test makes an allowed and a denied `PreToolUse` request to the running job, checks the denied file remains untouched, then checks the resulting audit and Git ref. It does not start another model turn or edit either file.

The web files reuse the Acan Factory v2 palette and its Pure White 88° ceramic miniatures, exported from `art/machines.mjs` in the prototype. There is no offline execution mode.
