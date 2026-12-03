# Acan

**Replace the chat window with a software factory for coding agents.**

Acan is a spatial control plane for directing coding agents without scrolling through chat threads. Instead of prompting one terminal at a time, you wire up a factory floor of agent machines and deterministic gates, dispatch structured **orders** (intent, approved scope, and checks), resolve approvals and conflicts on anchored cards, and review sealed **receipts** before anything merges.

> **Interactive UI Prototype:** [acan-ui-prototype.vercel.app](https://acan-ui-prototype.vercel.app) — drag machines on the floor, wire belts between ports, switch camera angles (`88°` / `76°` / `50°`) and finishes (`Pure White` / `High-Contrast`), drop orders, trace Digital Threads, and toggle the Repo Map lens (`M`).

---

## Core Principles

- **No chat box.** You write an order with explicit intent, an approved file/path scope, and deterministic checks. Approvals and conflict decisions surface on compact, anchored cards — never buried in a transcript.
- **Your factory, your workflow.** Machines on the canvas represent the agents and deterministic gates that build your software. Wire parallel lanes, A/B races, rework loops, and review benches to match how you actually ship.
- **Nothing outside an approved scope can land.** Acan enforces scope in two layers: a fail-closed write hook (`acan-hook`) provides fast feedback while an agent is working, and the engine's landing gate (`acan-git`) is the authority that verifies scope, check hashes, and isolation before any commit lands. **Hooks are fast feedback, not the authority.**
- **Zero model keys required.** Acan makes no model calls of its own. Coding agents run through **Droid** on your own Droid login over JSON-RPC (`acan-droid`).

---

## The Factory Floor

Acan models a software delivery line out of seven canonical machines plus a coupled Repo Map lens:

| # | Machine | Role |
| --- | --- | --- |
| **06** | **Authority Console** | Human owner turn-key approvals and order intake. Nothing lands without owner authority. |
| **01** | **Dispatch Loom** | Stateful read-only agent that slices intent into scoped orders and briefs. |
| **02** | **Fabrication Cell** | Coding agent working inside an isolated git worktree bounded by an approved scope. |
| **07** | **Workpiece Fixture** | Coupled Repo Map lens (`M`) for scope picking, planned vs. actual paths, and clash interlocks. |
| **05** | **Calibration Rig** | Zero-LLM deterministic test, lint, and CI verification. |
| **03** | **Proving Bench** | Read-only adversarial review (second-model pass for hard changes). |
| **04** | **Land Press** | Sole git-write exit. Verifies scope and checks, lands the commit, and emits a sealed receipt. |

---

## Free for Individual Developers, Paid for Teams

- **Acan Solo — Free & Open Source (MIT):** Free for individual developers running local software factories on their own machines. The solo release stays MIT-licensed.
- **Acan Team — Paid (Planned after V1.0):** Built for engineering teams sharing repositories and agent throughput — shared factory floors, cross-developer scope interlocks, and team audit trails.

---

## Architecture

Acan is a single local Rust daemon paired with a native and browser interface:

- **Daemon (`acan-server`):** Owns all state — HTTP/WebSocket API, single-writer SQLite event log, tree-sitter repository scanner, git worktree manager, hook gate server, and MCP server.
- **Interface (`acan-app`, in progress):** One Rust `egui` application using the OpenGL (`glow`) backend, built for both desktop and the browser.

### Workspace Crates (`v1`)

| Crate | Role |
| --- | --- |
| `acan-core` | Pure event-sourced world model: orders, claims, clashes, cards, and gates. |
| `acan-intent` | Scope contracts, path-scope rules, checks, rulings, and receipts. |
| `acan-droid` | Headless Droid JSON-RPC client using the developer's own Droid login. |
| `acan-hook` | Small, fail-closed hook binary enforcing path scope and interlocks during agent writes. |
| `acan-git` | Isolated per-task git worktrees and queue-ordered landing gate onto the protected branch. |
| `acan-scan` | Tree-sitter repository scanner for the coupled Repo Map lens. |
| `acan-layout` | Zero-dependency 2D placement, orthogonal belt routing, and labeling. |
| `acan-witness` | Deterministic check runner and verification harness. |
| `acan-server` | Local `acan` daemon: single-writer SQLite event log, hook gate, landing gate, and API. |

### Formal Verification

The `tla/` directory contains TLA+ specifications of Acan's lane and interlock rules checked with TLC. See `tla/README.md` for properties and results.

---

## Status & Roadmap

Official V1 is actively being built on the [`v1`](https://github.com/NDilanka/acan/tree/v1) branch:

- **Engine (landing on `v1`):** Event-sourced core, Droid JSON-RPC runner, fail-closed `acan-hook` gate + plugin verifier, detached `acan-git` landing gate with check-hash freeze and secret masking, tree-sitter scan, and zero-dependency 2D layout.
- **App (next):** Native and web `egui` (`glow`) factory canvas implementing the Pure White 3D machine catalog and interactive floor.
- **Solo V1.0:** Local release for individual developers (MIT).
- **Team V1.1:** Paid team mode with shared floors and multi-developer interlocks.

---

## Building from Source (`v1`)

### Prerequisites

- Rust toolchain pinned in `rust-toolchain.toml`
- Git
- [Droid](https://factory.ai) (only needed when running live agent orders)

### Build & Test

```bash
git clone https://github.com/NDilanka/acan.git
cd acan
git checkout v1
cargo test --workspace
```

Unit tests run against recorded traffic and require no API keys or model credits.

---

## License

Acan Solo is licensed under the **MIT License** — see [`LICENSE`](LICENSE).
