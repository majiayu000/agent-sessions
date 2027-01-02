# agent-sessions

`agent-sessions` is a Rust library for reading local coding-agent sessions.
It reads Claude Code and Codex JSONL, with native adapters for Gemini CLI,
Qwen Code, Kimi CLI, Pi, Copilot CLI, CodeBuddy, iFlow, OpenCode, Cline,
Roo Code, Goose, Continue, Cursor, Grok Build, Cline CLI, Hermes Agent,
WorkBuddy, Qoder, ZCode, Grok Bot, Cursor Agent CLI, Zed, Warp, Antigravity,
Crush and OpenHands CLI (Kilo Code 7.x is read through the OpenCode database adapter). The [support matrix](https://github.com/majiayu000/agent-sessions/blob/main/docs/support.md)
specifies the implemented formats, per-agent verification status, omissions and remaining gaps;
this is not a claim of compatibility with every version of every agent.
It discovers local sessions and streams messages, tool calls,
usage, metadata and native content as typed events with timestamps and source offsets. Use it
to build usage reports, searchable archives or other tools that need to trace
an event back to its original record.

### Dependency profiles

Full native database imports are enabled by default. For Claude/Codex JSONL
project discovery, bounded metadata reads, and other JSON/JSONL exports, opt
out of the optional native database backend. These examples refer to a source
checkout containing this feature split; published 0.5.0 does not have the
`native-database` switch:

```toml
agent-sessions = { path = "../agent-sessions", default-features = false }
```

This removes the SQLite, Protobuf and zstd backend dependencies (including the
Cursor CLI base64 adapter). `Roots`, discovery, streaming readers, transcript
projection and JSON/JSONL snapshot import retain their normal behavior. Native
database imports for OpenCode, Cursor, Goose, Hermes, ZCode, Cursor CLI, Zed,
Warp and Crush require the default `native-database` feature. Without it,
the database import/list functions and database-only agent readers return
an explicit invalid-options error, not an empty successful import. The
`DatabaseSession` descriptor remains available; `ReadError::Database` and its
concrete rusqlite error are available when the feature is enabled.
`NATIVE_DATABASE_ENABLED` reports this build-time capability.

**Compatibility:** earlier builds had no optional features, so
`default-features = false` still included the native database stack. To keep
the previous native database behavior when opting out of defaults, explicitly
restore the feature (or remove `default-features = false`):

```toml
agent-sessions = { path = "../agent-sessions", default-features = false, features = ["native-database"] }
```

This feature split affects previously default-disabled callers that use native
database imports or match `ReadError::Database`. Ordinary/default consumers
retain the full API and dependencies. Cargo features are additive: another
dependency enabling the backend will include it in the unified build.

[crates.io](https://crates.io/crates/agent-sessions) ·
[API docs](https://docs.rs/agent-sessions) ·
[Claude Code & Codex JSONL format reference](https://github.com/majiayu000/agent-sessions/blob/main/docs/formats.md) ·
[GitHub releases](https://github.com/majiayu000/agent-sessions/releases)

Version [v0.4.0](https://github.com/majiayu000/agent-sessions/releases/tag/v0.4.0)
adds content preservation, snapshot replay and native storage improvements.
See the [upgrade and verification notes](https://github.com/majiayu000/agent-sessions/blob/main/docs/release-0.4.md) before upgrading;
0.4 requires Rust 1.89 and changes default content/snapshot output.
[v0.4.1](https://github.com/majiayu000/agent-sessions/releases/tag/v0.4.1)
adds Crush and OpenHands CLI sources and fixes record classification found in
real local histories; see the [changelog](https://github.com/majiayu000/agent-sessions/blob/main/CHANGELOG.md).

In 0.5, public parsed timestamps use `agent_sessions::Timestamp`
(`jiff::Timestamp`). See the [migration notes](https://github.com/majiayu000/agent-sessions/blob/main/CHANGELOG.md#050) for the
Rust API and serialized timestamp changes.

JSON/patch-based sessions use `import_session`; native OpenCode, Goose, Hermes,
Cursor, Cursor Agent CLI, ZCode, Zed, Warp and Crush SQLite sessions use read-only
`import_database`. OpenHands conversations are directories passed to `import_session`. Antigravity uses a full trajectory export from its native
language service; [the exporter](https://github.com/majiayu000/agent-sessions/blob/main/examples/export_antigravity.py) reads the running
macOS app without making a model request. Imported events retain
JSON pointers, physical record locations, contributing file paths or database row keys. Check
`summary.is_supported()` and the documented omissions before treating an import
as complete. [Aggregate-only examples](https://github.com/majiayu000/agent-sessions/blob/main/docs/support.md#使用方式与完整性) cover each API.

The reader bounds file and line sizes, reports malformed records, and keeps
source provenance. Callers decide their own accounting, filtering and archive
commit policies.

`Event::Content` preserves native thinking, signatures, images, audio, video,
attachments and context controls as JSON payloads. `EventKinds::CONTENT` selects
this projection; `Message.text` remains the text projection. External media
references remain references. Snapshot imports fold Kimi undo/clear/compaction,
Pi's current branch and context edits, and CodeBuddy fork/clear records while
retaining the physical usage ledger. OpenCode's older session/message/part JSON
tree is read through its session file with provenance for each contributing file.

For Claude compaction summaries, opt in to explicit message provenance using
`read_with_message_provenance`, `read_from_with_message_provenance`,
`import_session_with_message_provenance` or
`import_session_from_with_message_provenance`. Raw-Value transcript consumers can
use `project_transcript_with_message_provenance`. These return the original event
or projection paired with `MessageProvenance`, not a modified message shape.
The only classified source is a Claude user message's top-level boolean
`isCompactSummary`; neither false nor absent is proof of human authorship.
Roles, meta/sidechain flags, ordering, and event masks are unchanged. Nothing
is removed from an archive. For example, a caller may choose to skip explicitly
marked summaries in its own user-role view:

```rust
use agent_sessions::{Agent, Event, ReadOptions, Role, read_from_with_message_provenance};
use std::io::Cursor;

let raw = concat!(
    r#"{"type":"user","message":{"content":"summary"},"isCompactSummary":true}"#, "\n",
    r#"{"type":"user","message":{"content":"prompt"}}"#, "\n",
);
let mut reader = read_from_with_message_provenance(
    Agent::ClaudeCode, Cursor::new(raw.as_bytes()), &ReadOptions::default(),
)?;
let mut text = Vec::new();
for entry in reader.by_ref() {
    let entry = entry?;
    if !entry.is_compact_summary()
        && let Event::Message(message) = entry.item.value
        && message.role == Role::User
    {
        text.push(message.text);
    }
}
assert_eq!(text, ["prompt"]);
assert!(reader.finish().is_supported());
# Ok::<(), Box<dyn std::error::Error>>(())
```

Real-client tests verify file side effects and newly persisted native sessions.
See [verification](#verification) for current results and repeatable commands.

Used by [ccstats](https://github.com/majiayu000/ccstats/pull/190),
[Keepline](https://github.com/majiayu000/keepline/pull/116),
[refine's local session library](https://github.com/majiayu000/refine/pull/229),
[ccp](https://github.com/majiayu000/ccp/pull/11), and
[chat-archive-rs](https://github.com/majiayu000/chat-archive-rs/pull/29).
[QuotaBar](https://github.com/majiayu000/quotabar/pull/188) uses it through ccstats.
These links point to merged integrations.
[Remem](https://github.com/majiayu000/remem/pull/1091) also uses the shared reader
for transcript ingestion.

### Why share a parser?

Client names alone do not identify a Codex session's source. The parser retains
native evidence and applies the same classification across consumers:

| Codex metadata | Result | Evidence that takes precedence |
|---|---|---|
| `source: {"subagent": {…}}`, `originator: "Codex Desktop"` | Subagent | Structured source |
| `source: "exec"`, `originator: "Codex Desktop"` | Exec | Explicit source |
| `source: "vscode"`, `originator: "codex-tui"` | Ide | Explicit source |
| `source: "cli"`, `thread_source: "subagent"` | Subagent | Thread source |
| Only `originator: "Codex Desktop"` | Ide | Client fallback |

These cases are covered by [format-contract tests](https://github.com/majiayu000/agent-sessions/blob/main/tests/format_contract.rs).
Execution provenance does not establish whether a human initiated a session.
The [format reference](https://github.com/majiayu000/agent-sessions/blob/main/docs/formats.md) also covers the two Codex usage ledgers,
Claude cache counters, history timestamps, and incomplete JSONL tails.

### Quick start

```toml
[dependencies]
agent-sessions = "0.5.0"
```

```rust
use agent_sessions::{Agent, Event, ReadOptions, read_from};
use std::io::Cursor;

let input = r#"{"type":"user","message":{"content":"hello"}}"#;
let mut reader = read_from(Agent::ClaudeCode, Cursor::new(input), &ReadOptions::default())?;
for event in reader.by_ref() {
    let event = event?;
    if let Event::Message(message) = event.value {
        assert_eq!(message.text, "hello");
    }
}
let summary = reader.finish();
assert!(summary.is_complete());
# Ok::<(), Box<dyn std::error::Error>>(())
```

### Run a complete example

Clone this repository and run a report with the bundled synthetic Codex session:

```sh
git clone https://github.com/majiayu000/agent-sessions.git
cd agent-sessions
cargo run --locked --example summarize_codex
```

```json
{
  "input_tokens": 150,
  "messages": 2,
  "output_tokens": 30,
  "status": "Complete",
  "usage_events": 2
}
```

The [example](https://github.com/majiayu000/agent-sessions/blob/main/examples/summarize_codex.rs) reads messages and usage events,
checks the final read status, and sums usage deltas. The fixture includes a
repeated cumulative counter; it is not counted twice. No account or API key is
required, and the default command does not read your local sessions.

To read one of your own Codex JSONL files, pass its path:

```sh
cargo run --locked --example summarize_codex -- /path/to/session.jsonl
```

Only aggregate counts are printed. This example selects the default Codex
`token_count` ledger; response-only logs have no selected usage and produce
`null` totals. Missing counters also stay `null`. Native input includes cache
tokens and native output includes reasoning tokens; do not add those subsets
again. Malformed or unknown records fail without printing a successful report.
This is a single-file example, without cross-file deduplication or dollar pricing.
For those application policies, see [ccstats](https://github.com/majiayu000/ccstats).

## Discovery and events

`Roots::from_env()` honors `CLAUDE_CONFIG_DIR` and `CODEX_HOME`, falling back to
the platform home directory. `Roots::from_home()` or explicit `Roots` isolate
tests and custom installations. Empty environment overrides return an error.

`discover()` scans Claude `projects` and Codex `sessions` / `archived_sessions`;
returns files and individual discovery errors; skips symlinks. Missing roots are
normal. Subagent path classification is only path evidence: Codex metadata may
identify subagents in ordinary session paths. Inspect Meta events when applying
subagent filtering. `SessionFile::inspect()` supports a hook-supplied host/path.

Events: `Meta`, `Message`, `ToolCall`, `ToolResult`, `Usage`, `Content`. Each is wrapped in
`Located` with timestamp, session/message ID when present, physical ordinal,
byte range and event index. Text preserves whitespace and repeated occurrences;
multiple text blocks are joined with a newline. Native thinking/media payloads
are preserved as `Content`; external media remain references. Tool arguments
remain JSON values or raw strings; no implicit repair.
These projections do not reproduce every original transcript byte.

## Usage accounting

Counters are `Option<u64>`: absent differs from zero. Negative, fractional or
malformed counters are errors. `Usage.semantics` tells you how counts overlap:

| Host | input | output | cache_write_1h |
|---|---|---|---|
| Claude | excludes cache categories | native output | subset of cache_write |
| Codex | includes cache read/write | includes reasoning | normally absent |

`TokenCounts::exclusive()` produces disjoint input/output only when the required
components are known; it returns None for inconsistent subtraction. It never
assumes absent components are zero. Cost, model aliases, synthetic-message policy,
and cross-file deduplication belong to consumers.

Codex usage is selected explicitly with `ReadOptions.codex_usage`:

* `TokenCount` (default): skip identical cumulative vectors, prefer last sample,
  otherwise derive deltas; preserve totals and derivation basis.
* `Response`: emit `token_usage_record` usage, with response ID when available.

Never sum both modes. There is no auto-switch halfway through a stream. A
single-pass reader cannot retract older emitted events when a newer ledger
appears later. Claude message and Codex response IDs are provided as dedup keys,
but repeated source records remain observable. Caller dedup scope must include
the intended host/session/source identity. Legacy Codex usage without IDs carries
cumulative evidence and physical provenance, not a fabricated global ID.

## Reading and failure contracts

Default limits are 200 MiB per file and 8 MiB per physical line (including newline).
Limits are checked during reading, including generic streams; oversized lines
are drained without buffering their full contents. `stop_at_byte` requires an
exact captured prefix; an input shorter than that prefix fails. Length alone
does not detect concurrent rewrites: immutable snapshot verification is a caller
responsibility. Readers start at record zero; arbitrary mid-file cumulative
usage needs a separate baseline protocol and is not supported.
When `stop_at_byte` is set, `max_file_bytes` bounds that prefix for both file and
stream readers; a larger unread suffix does not cause a size-limit error.

Recoverable line errors are yielded as `StreamError::Line`. Continue or abort
according to your application's policy. Fatal IO/limit/snapshot errors are
yielded once and stop the iterator. A malformed record invalidates cumulative
continuity; the next cumulative-only usage restores its baseline with an error.
Meta messages are retained, including those with `isMeta`; consumers choose filters.

Strict tail parsing is default. `TailMode::AllowIncomplete` tolerates only a final
unterminated JSON value whose parser error is EOF. Invalid UTF-8, malformed final
JSON, or an incomplete JSON record ending with a newline remain errors.

Always call `finish()` after iteration. It does not drain unread data:

| Status | Meaning |
|---|---|
| Complete | clean end, all selected events delivered |
| CompleteWithErrors | end reached after line errors |
| IncompleteTail | append tail was tolerated |
| StoppedEarly | caller did not consume to the end |
| Failed | fatal stream error |

Only Complete authorizes a whole-snapshot commit. Unknown record types are
counted separately and may require an additional application completeness gate.
`last_complete_byte` marks only the contiguous error-free, fully delivered prefix;
it is not a license to advance an application cursor after failure.

`EventKinds` selects projections while retaining deterministic event indexes.
Excluded payloads are not projected or semantically validated: malformed usage cannot
block a message-only consumer, and a usage-only reader does not require content.
Relevant metadata continuity and top-level diagnostics remain active; content
diagnostics cover inspected projections. Event slots are 0=Meta, 1=Message,
2=Usage, 3+content-block-index=tools (Codex standalone tools use 3).
Known irrelevant records are
counted separately from unknown types. Summaries never contain message text.

## Development

Version 0.4 requires Rust 1.89+; version 0.3.0 retains Rust
1.88. Synchronous IO; no runtime network dependency. Native database readers use
bundled SQLite in read-only transactions. Version 0.4 uses rusqlite 0.41.1 to
share the active ccstats consumer's native SQLite dependency graph; see the
[dependency contract](https://github.com/majiayu000/agent-sessions/blob/main/docs/release-0.4.md#candidate-dependency-and-minimum-rust-contract).

Run the repository checks from the checkout:

```sh
cargo +1.95.0 fmt --check &&
  cargo +1.95.0 clippy --all-targets -- -D warnings &&
  cargo +1.89.0 test --locked --all-targets &&
  cargo +1.95.0 test --doc
```

### Optional: validate against your own sessions

The commands below open local session files. Their output is aggregate-only,
but their input is your history. Run an individual command only if you intend
to read that source. To try a report on bundled synthetic data instead, use
the [complete example](#run-a-complete-example).

| Source to check | Command |
|---|---|
| Claude | `cargo +1.95.0 run --release --example scan -- claude legacy` |
| Codex, response ledger, up to 100 files | `cargo +1.95.0 run --release --example scan -- codex response 100` |
| Codex, legacy ledger, up to 100,000 files, 16 MiB line limit | `cargo +1.95.0 run --release --example scan -- codex legacy 100000 16` |
| Compare Claude and Codex histories with the pinned remem text projection | `cargo +1.95.0 run --release --example compare_messages` |

Checked-in fixtures are synthetic; no private transcripts are copied into the repository.
The fourth scan argument explicitly raises the line limit in MiB. One observed
local record was 10.9 MB, above the default 8 MiB limit. Do not silently discard
limit errors. `compare_messages` checks the pinned remem text projection only,
not database replay, identity-ledger behavior or the complete remem application.
See [product contract](https://github.com/majiayu000/agent-sessions/blob/main/docs/specs/v0.1/PRODUCT.md),
[technical contract](https://github.com/majiayu000/agent-sessions/blob/main/docs/specs/v0.1/TECH.md) and
[format notes](https://github.com/majiayu000/agent-sessions/blob/main/docs/formats.md). Existing PLAN.md is historical planning, not
evidence of completed migrations or publication.

## Verification

Historical results recorded on 2026-10-08 (before the 0.4 MSRV/dependency change):

| Check | Result |
|---|---|
| Local Rust 1.88 regression tests | 147 passed; 10 ignored (one isolation helper and nine opt-in live tests) |
| Local quality checks | Rustdoc, clippy, formatting and a 60-second fuzz run passed |
| [GitHub CI for PR #9](https://github.com/majiayu000/agent-sessions/actions/runs/37750637334) | Linux (Rust 1.88 and stable), macOS, Windows, lint and fuzz passed |
| Automated real-client E2E | Codex, Grok Build and OpenCode passed; Claude Code, Kimi Code, Cline CLI, Hermes, Cursor Agent CLI and WorkBuddy failed with recorded authentication, hook or timeout errors |
| Native GUI E2E | A real Zed Agent task passed after fixing missing tool arguments; this run is separate from the Rust tests |

Each live task generates a unique input file and expectation before the model
runs. The client must read the file through a tool, copy it to `result.txt` and
reply with its contents. The library then imports the new native session and
checks messages, tool arguments/results and call IDs, event order, source
provenance and available usage. The same verifier must reject a wrong answer.
This task does not establish coverage of all tools, multimodal inputs or branch
recovery. Live E2E has not yet passed for all 26 clients.

Run the nine CLI entry points explicitly with installed clients and existing
authentication. This makes real model requests and may incur charges:

```sh
cargo +1.89.0 test --locked --test native_e2e -- --ignored --nocapture --test-threads=1
```

Ordinary `cargo test` does not run these live tests. Missing clients, failed
authentication, timeouts and mismatched output fail acceptance. See
[the per-client results and evidence](https://github.com/majiayu000/agent-sessions/blob/main/docs/support.md#端到端扩展与本次实际结果)
for the exact scope and remaining gaps.

## Ecosystem APIs (0.2)

`read_raw_file` / `read_raw_from` preserve exact record bytes, delimiters and
absolute offsets. They do not parse JSON, discard unknown records or validate
UTF-8. Raw completion describes IO only; archive consumers retain their own
commit/hash/partial-record policy. `RawReadOptions.start_offset` permits resuming
from an established byte boundary. Generic sources must already be positioned.

`read_history` / `read_history_from` read Claude and Codex history with explicit
millisecond/second timestamp units. Entries are not unique sessions. Missing text
and IDs remain None. Strict field checking is default; a consumer preserving old
record-counting behavior may explicitly select `strict_fields: false`, which
reports malformed optional fields in `HistoryEntry.invalid_fields`.

`load_session_titles` reads only native title indices for requested IDs. It never
uses message bodies as fallback titles. `Message::first_text()` preserves the
first original text block; `text_segments` are UTF-8 byte ranges in joined text.
A title-preview consumer may stop iteration early or use a bounded prefix source;
that does not mean a complete snapshot was read.

Title reads default to a 200 MiB per-index limit and an 8 MiB Codex JSONL line
limit, and capture each file's length before reading. Claude's JSON index is
bounded by the file limit regardless of physical line layout. Customize these
budgets with `load_session_titles_with_options` and `TitleReadOptions`.
The original API and default options remain strict: any malformed row or IO/limit
error fails the request. Explicit `TitleErrorMode::Collect` returns valid `titles`
alongside `errors` with source paths and Codex line numbers. A nonempty error list
means incomplete results, even if requested titles were found. Bad Claude entries
can be isolated; malformed document syntax invalidates that index, while other
project indices remain eligible. Neither mode reports title contents in errors.

## Statistical normalization and provenance

The default AccountingPolicy::Strict rejects negative counters and malformed TTL
breakdowns. UsageStatistics is an explicit policy for existing statistics clients:
negative Claude counters are clamped, cache-TTL subsets capped, empty usage objects
remain observable, and cumulative decreases use saturating deltas. Every affected
Usage carries adjustments. Missing native fields still remain None; callers own
whether their aggregation treats them as zero. Codex invalid cache buckets are
not clamped. This policy also accepts legacy Claude usage-only envelopes.

Located.timestamp_text retains native timestamp spelling, independently of parsed
UTC time. record_id (Claude UUID) and message_id (provider message ID) are distinct.
ToolCallKind distinguishes client functions, custom calls and server tools.
Roots::from_env_for resolves only one host, avoiding unrelated override failures.

For Codex statistical projections, the reader borrows envelope fields and skips
unrequested message/tool bodies before materializing values. Selected records use
the same semantic contract; unsupported fast-path shapes and field errors are
resolved by the canonical decoder, preserving error kinds and recovery behavior.
Valid model observations update context even when duplicate usage is suppressed.
Framing reuses its input buffer and uses vectorized
newline search; raw consumers still own the exact bytes of each returned record.

## Archival and transcript projections

`discover_directory` shares the recursive walker for explicit archive roots and
reports missing roots. It excludes descendant `subagents` directories when requested;
explicit roots stay eligible even under a directory with that name.

`project_conversation` and `tolerant_timestamp_epoch` retain archival consumers'
lenient field policy, including empty messages and first-present timestamp priority.
`project_codex_function` borrows native arguments/output without coercing JSON types.
`project_transcript` supports legacy Codex envelopes, role-specific text blocks,
source metadata and meta-message tags. These helpers operate on existing JSON values;
callers still validate JSON syntax, incomplete tails and commit boundaries. Typed
stream readers retain strict validation by default.

History entries also expose `timestamp` in native units even outside the datetime
range. `HistoryReader::next_line_no()` identifies a failed physical I/O line,
including preceding blank lines. Valid UTF-8 whitespace-only records are skipped.

Statistical readers count nonzero Codex last-usage records lacking cumulative
totals under `ReadSummary::ignored_types[CODEX_MISSING_TOTAL_USAGE]`. This is an
observable accounting gap; no guessed usage is emitted and stream error semantics
remain unchanged. Consumers requiring complete cost attribution should reject it.
