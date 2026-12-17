<h1 align="center">Refine</h1>

<p align="center">
  <a href="https://github.com/majiayu000/refine/actions/workflows/ci.yml"><img src="https://github.com/majiayu000/refine/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-MIT-blue.svg" alt="License: MIT"></a>
  <a href="https://www.rust-lang.org"><img src="https://img.shields.io/badge/rust-1.89%2B-orange.svg" alt="Rust"></a>
</p>

<p align="center"><strong>Find the decisions. Reuse the lessons.</strong></p>

<p align="center">Refine is a local-first Rust toolkit for searching knowledge from AI conversations and analyzing coding sessions. SQLite stores the knowledge base and source references; Mirror provides experimental session reflection.</p>

<p align="center"><a href="./README.zh-CN.md">中文文档</a></p>

## What It Does

1. **Knowledge Sync** — Capture conversations from ChatGPT, Claude, Gemini, Grok, Claude Code, Codex into one searchable knowledge base
2. **Session Analysis** — Extract 12 cognitive dimensions from AI coding sessions (decisions, bugs, patterns, friction, knowledge gained, etc.)
3. **Commit discussion prototype** — Open the Knowledge Console commit/PR entry to inspect linked original discussions, decision evidence and projection history; missing sources remain unknown ([contract and limitations](docs/commit-discussions.md))
4. **Experimental Reflection (Mirror)** — 3-layer signal lights, personal baseline, local deterministic advice, trend tracking

## Quick Start

The macOS local stack requires Git and Rust 1.89+. Bun is optional for the UI
dev service. Session ingestion also requires a compatible
[Remem](https://github.com/majiayu000/remem) binary. LLM-backed extraction and
reports require configured API credentials; review [Local Setup](docs/LOCAL_SETUP.md).

```bash
git clone https://github.com/majiayu000/refine.git
cd refine
# Install the local stack: CLI tools, server, launchd jobs, and optional UI dev service

> **Stack note:** Currently in low-maintenance mode. For persistent cross-session memory, start with [remem](https://github.com/majiayu000/remem); for token/cost analytics, start with [ccstats](https://github.com/majiayu000/ccstats); for parallel session management, see [fibo](https://github.com/majiayu000/fibo).
scripts/install-local.sh

# Configure unattended LLM credentials (review first; no values are printed)
bash scripts/configure-llm-env.sh --check
bash scripts/configure-llm-env.sh --migrate

# If supported variables are already exported in this shell, use:
# bash scripts/configure-llm-env.sh --from-env

# Set up Claude Code skills (one-time symlink)
ln -s "$(pwd)/skills/cognitive-portrait" ~/.claude/skills/cognitive-portrait
# If ~/.claude/skills/cognitive-portrait already exists as a directory (old copy),
# delete it first: rm -rf ~/.claude/skills/cognitive-portrait

# Import sessions from the remem raw archive
refine ingest-sessions

# See your cognitive snapshot
mirror score
```

For local install, doctor, and upgrade details, see [Local Setup](docs/LOCAL_SETUP.md)
and [Local Release Flow](docs/LOCAL_RELEASE.md).

## Find a decision in your AI conversations

After [local setup](docs/LOCAL_SETUP.md), preview which Remem sessions would be
processed before starting LLM-backed extraction:

```bash
refine ingest-sessions --dry-run
refine ingest-sessions --latest 20
refine search "deployment decision"
refine doc-search "deployment decision"
```

The dry run does not call the LLM or write ingestion results. The second command
processes up to 20 eligible pending sessions and may call your configured LLM.
`search` looks for extracted knowledge; `doc-search` looks for document matches.
Use `refine show <id>` or `refine doc-show <id>` to inspect a returned item's
details and source references. No result can also mean the relevant session was
not imported or was skipped; it does not establish that the decision never
occurred. Missing/incompatible Remem is an error, without a local transcript
fallback. See the [ingestion contract](#refine-cli-commands) for filtering rules.

## Release Status

The published [v0.1.3 release](https://github.com/majiayu000/refine/releases/tag/v0.1.3)
points to `2c1dcab` (2026-08-10). The current integration changes are newer than
that tag and are available as a source install from a checked-out commit using
`scripts/install-local.sh`; they are not included in v0.1.3. Release notes are
tracked in [CHANGELOG.md](CHANGELOG.md).

Support path: open a GitHub Issue with your OS, install method, command output,
and the relevant `~/.refine` log snippet if available.

### Current Limitations

- Local-first only: the server and extension are intended for a local trusted
  runtime unless you explicitly configure authentication and network exposure.
- LLM-backed extraction, deep insights, and profiles require a working
  OpenAI-compatible or Anthropic-compatible API key.
- Browser extension support is still a developer preview and should be tested
  against the local API before relying on it for unattended capture.
- Mirror personal trend arrows need enough history; before enough recent daily
  scores exist, only fixed-threshold signal lights are shown.
- No hosted multi-user service or migration SLA is claimed by this repository.

## Mirror — Experimental Session Reflection

Mirror summarizes extracted session signals to support reflection. Its fixed directions and thresholds express configured working preferences, not validated measures of cognitive growth, productivity, or collaboration quality. High delegation can be appropriate for the task; bug/decision counts also depend on extraction and what was recorded. Use the source discussions and project outcomes to interpret a change before acting on advice.

### Daily Usage

```bash
mirror score                        # 3-layer signal lights + local advice
mirror motd                         # One-line briefing (add to .zshrc)
mirror dashboard                    # Full ASCII dashboard
mirror score --since 2026-03-20      # View a custom window without updating history
mirror dashboard --all              # View all session observations without updating history
```

### Periodic Analysis

```bash
mirror weekly                       # local metrics-delta report + deterministic action cards
mirror profile                      # Cognitive portrait narrative (requires LLM)
/cognitive-portrait                  # Deep 5-framework analysis (~1000 lines, Claude Code skill)
```

Weekly report generation uses existing observations and makes no LLM call. Upstream session extraction can still require an LLM. `mirror score` also renders advice locally, including with `--require-advice`; no remote policy acknowledgement is requested. Unknown portfolio inputs suppress action recommendations. Reason explicitness is a case-insensitive rationale-marker rate over distinct full decision titles, not a decision-quality assessment.

Default `score` and `dashboard` use the rolling 90-day session-start window and refresh matching local advice and statusline output together. Each command reads observations and source metadata from one SQLite snapshot, with the same supported-session and interactive-session filters as Insights. Weekly comparisons and the 7-day advice window reuse that snapshot. A session is assigned by its source document's start time; newly extracted messages from an older session do not become new events merely because extraction ran today.

Metric history is separated by canonical database path, window, scoring method, and target configuration. It keeps the latest snapshot for each UTC date, up to 365 dates per scope. Personal baselines require seven distinct dates with observed values in the last 28 days, from the same scope. Older or unscoped score files still count as activity but do not enter the new metric baseline. `--since` and `--all` are views: they leave canonical history, advice, and statusline caches unchanged, and cannot be combined with `--require-advice`. See [Mirror evidence and history contract](docs/SPEC-mirror-history.md) for the exact rules.

### What Mirror Tracks

**3 Layers × 8 Indicators:**

| Layer | Indicators | What It Measures |
|-------|-----------|-----------------|
| **Depth** | Dreyfus level, Reason explicitness | Extracted cognitive labels and recorded rationale markers |
| **Breadth** | Exploration rate, Mature project share, One-off project share | Recorded collaboration modes and distribution of session counts across projects |
| **Collaboration** | Delegation rate, Mode diversity, Bug/decision extraction ratio | Extracted collaboration modes and bugfix/decision counts |

**Signal Lights:** 🟢 Green (meets configured target) / 🟡 Yellow / 🔴 Red (outside configured target) / ⚪ Unknown (insufficient evidence). Missing values serialize as `null`; coverage shows observed versus eligible evidence. A measured zero remains a valid measurement.

**Personal Baseline:** After enough recent history, arrows show change versus your 4-week average along the configured preference (↑ preferred, ↓ opposite). They do not establish personal improvement or decline. Signal colors still use fixed targets. MOTD arrows compare consecutive signal colors instead of the metric baseline.

### Terminal Integration

```bash
# Add to .zshrc — shows signal lights every time you open terminal
[ -x "$(command -v mirror)" ] && { mkdir -p ~/.refine && mirror motd 2>> ~/.refine/hooks-error.log; }
```

`mirror motd` prints a cached copy (`~/.mirror/motd-*.cache`), so shell start does not wait for a render; no extra caching or backgrounding is needed in `.zshrc`. The cache is re-rendered in the foreground as soon as a file in `~/.mirror` (scores, advice, config, weekly report) changes, and in the background once it is 30 minutes old; shells opened together start one background render.

**StatusLine** (Claude Code bottom bar):
```
本周243 深度🟢 广度🔴 协作🔴 每周开1次新方向探索
```

**SessionStart hook** injects cognitive dashboard + local advice into every Claude Code conversation.

### Automation (launchd)

The local installer writes and reloads these jobs:

```bash
scripts/install-local.sh
scripts/doctor-local.sh
```

| Schedule | Task | What It Does |
|----------|------|-------------|
| Daily 8:00 AM | `scripts/daily-refresh.sh` | `refine ingest-sessions` → `mirror score` → `refine check-search-index` → writes `~/.refine/last-refresh-ok` |
| Weekly Sunday 09:00 | `scripts/weekly-insights.sh` | `refine insights --prescription` (10-way LLM) |

### LLM credential loading

Unattended jobs use `~/.refine/llm.env` (mode `0600`, owned by the current
user) and never source `~/.zshrc`. Loading order is: non-empty credentials
already in the process, the secure user file, then an explicit repository
`.env` fallback used by the daily and weekly scripts for development. Lower
priority sources never replace an already-set credential.

The migration helper accepts only literal `export BASE_URL=...`,
`export BASE_API_KEY=...`, and `export BASE_MODEL=...` definitions. It creates
a private backup under `~/.refine/backups`, removes only those definitions,
and adds one managed source block for interactive shells. `--check` is a
read-only dry run; `--migrate` is the explicit write operation. The installer
does not copy or migrate secrets. Run `scripts/doctor-local.sh` after
configuration to verify the same clean-environment preflight used by launchd.

For a manual development-only fallback, a repository `.env` may contain
supported variables such as `REFINE_OPENAI_API_KEY`,
`REFINE_OPENAI_BASE_URL`, and `REFINE_OPENAI_MODEL`; scheduled scripts pass
that path explicitly to the loader rather than sourcing it automatically.

### Configuration

```toml
# ~/.mirror/config.toml (optional, all have defaults)
[targets]
fragmentation_green = 0.20  # one-off project share < 20% = green
exploration_green = 0.15     # exploration > 15% = green
```

### Data Flow

```
remem raw sessions/messages         ← Claude Code + Codex + Cursor raw archive
    │
    ▼ refine ingest-sessions        (Remem only)
    │
SQLite (observations, documents)    ← Shared data store
    │
    ├─ mirror score/dashboard       (local clustering → signal lights)
    ├─ mirror motd                  (reads cached scores + local advice)
    ├─ mirror weekly                (local metrics delta + deterministic action cards)
    ├─ mirror profile               (cognitive portrait via LLM)
    └─ /cognitive-portrait          (5-framework deep analysis, Claude Code skill)
```

## Refine CLI Commands

`refine ingest-sessions` reads session summaries and messages exclusively from
a compatible `remem` binary on `PATH`, or from the binary selected by
`REFINE_REMEM_BIN`. Missing executables, subprocess failures, malformed JSON,
contract drift, and pagination errors fail the command visibly. There is no
local transcript fallback or `--provider` switch. Remem-backed replacement
facets and deletion of matching legacy local path-keyed Documents/items commit
in one transaction, and ambiguous legacy identity fails closed.

### Session Analysis

```bash
refine ingest-sessions                  # Import sessions from Remem
refine ingest-sessions --latest 20      # Up to 20 newest eligible pending sessions
refine ingest-sessions --dry-run        # Preview without LLM calls or writes
refine ingest-sessions --retry-quarantined
                                        # Retry deterministic provider rejections
refine insights --prescription          # L1-L4 cognitive report
mirror dashboard                        # Experimental session reflection dashboard
```

`--latest N` is a Refine processing bound, not a Remem summary window. Refine
reads the complete summary set for identity checks, orders it newest-first, and
selects up to N sessions after unchanged, low-signal, explicit Looper job, and
quarantine skips. Once N sessions are selected, older message bodies are not
loaded. Omit `--latest` for a manual full-history pass.

### Knowledge Management

```bash
refine search "query"              # Search knowledge base
refine list --type observation     # List cognitive observations
refine show <id>                   # View item details
refine docs                        # List session documents
```

## Extension Preview

![Refine Browser Extension Dashboard](docs/images/extension-dashboard.png)

## Browser Extension (Plasmo)

```bash
cargo run --package refine-server  # Start API server
cd apps/extension && bun install && bun run dev
```

## Architecture

```
refine/
├── packages/core/          # Shared: SQLite, LLM client, session analysis, knowledge
├── apps/
│   ├── cli/                # refine command (ingest, insights, search, growth)
│   ├── mirror/             # mirror command (score, motd, dashboard, weekly, profile)
│   │   └── src/score/      # Signal light engine (8 indicators, personal trends)
│   ├── server/             # API server (Axum)
│   ├── desktop/            # Desktop app (Tauri)
│   └── extension/          # Browser extension (Plasmo)
└── scripts/
    ├── daily-refresh.sh    # Daily: ingest + mirror score
    └── weekly-insights.sh  # Weekly: full LLM analysis
```

### Local session library APIs

`refine_core::session` retains public `parse_session_file`,
`parse_session_content`, `discover_sessions`, and `discover_sessions_in` APIs.
They use `agent-sessions` for JSONL framing, Claude/Codex projections, and
file discovery. The CLI's retained internal Auto/Local ingestion branches
are not exposed by its command arguments or dispatch; `refine ingest-sessions`
always selects Remem.

`discover_sessions` honors `CLAUDE_CONFIG_DIR` and `CODEX_HOME`;
`discover_sessions_in` uses its explicit home argument. Both preserve the Codex
`sessions/` scope and exclude `archived_sessions/`. Local parsing
excludes Claude `isMeta` messages and prioritizes Codex source metadata over
originator: subagent provenance wins, explicit `exec` stays unattended even
for Codex Desktop, and IDE sessions are interactive. Malformed middle records
return an error; an incomplete append tail is marked with `truncated_tail`.

## Tech Stack

| Layer | Technology |
|-------|-----------|
| Core | Rust |
| Database | SQLite + FTS5 |
| LLM | OpenAI-compatible API |
| Terminal | unicode-width, ANSI (isatty-aware) |
| Desktop | Tauri 2.0 |
| Extension | Plasmo |

## License

MIT
