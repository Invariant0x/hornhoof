# `workspace/inbox` (F72 Mailbox)

Bounded, durable per-agent mailbox slice implemented fully in native Rust (`mailbox.rs`, `api.rs`) with Hornhoof V2 mailbox parity (byte-compatible JSON delivery state, idempotency, paging, max-16 pull batches, and separate human read vs agent receipt).

## Architecture & Boundaries

- **Native Rust Mailbox (`mailbox.rs`)**: Pure Rust implementation of the V2 `Mailbox` (`send`, `pull` max 16, `page`, `mark_checked`/`mark`) using `serde`, `serde_json`, and `rand_core`. Zero external binaries, zero Go dependencies, zero IPC.
- **Rust HTTP API (`api.rs`)**: Mounted at `/api/workspace/inbox`. Enforces `app_core::access::Access` for signed-in local owner only (`!external && user.owner`). Persists one JSON document per recipient under `inbox/<recipient>.json` via `app_platform::storage::Store::configured()`. Serializes operations per recipient with an async per-agent lock, validates agent/sender IDs and public text, commits response text + agent receipt atomically, and guards retention by limiting cached recent response bodies and compacting only old completed responses (never touching pending, claimed, or blocked receipts, while preserving idempotency and performing storage-aware cleanup under quota pressure).
- **TypeScript delivery & routing (`delivery.ts`, `routing.ts`)**: Uses `#api` and `@contract` types. Validates recipient/sender IDs and public-only conversation history (`user`/`assistant`), never switches individual agent subscription/profile/machine bindings, never silently retries ambiguous failures, and isolates independent conversation scopes. `routing.ts` is advisory only (optional `Member.managerId` with cycle validation; any direct routing allowed; no hardcoded usernames, roles, or language rules).
- **Compact React view (`view.tsx`, `view.module.css`, `locale.ts`)**: Uses `#controls`, `#api`, `#locale`, `@contract`, and CSS Modules. No demo messages, no embedded chat host.

## Integration API

### Delivery & Routing (`delivery.ts`, also re-exported from `view.tsx`)

```ts
import {
  createInbox,
  resolveRecipient,
  validateHierarchy,
  type InboxController,
  type DeliverRequest,
  type RouteResult,
} from "./src/slices/inbox/ui/web/delivery";

const inbox: InboxController = createInbox({
  directory: () => currentDirectory,
  ask: (id, entry, history, signal) => callAgent(id, entry, history, signal),
});

// Direct delivery to any explicit recipientId (captain or crew member):
const reply = await inbox.deliver({
  id: uniqueDeliveryId,
  recipientId: targetId,
  entry: messageText,
  history,
  senderId,
  scope: conversationScope,
  deliveryKind: "plain", // or "plan" | "schedule" | "action" | "command"
  hasOverride: false,    // true for ephemeral instruction overrides
  signal,
});

// Advisory recipient resolution (optional Member.managerId, cycle-checked, or directId):
const target: RouteResult = resolveRecipient(currentDirectory, senderId, directId);

// Explicit UI-approved retry (plain letters only) or no-retry dismissal after ambiguous failure:
await inbox.resume(recipientId);
await inbox.abandon(recipientId);

// Restore bounded public direct conversation turns after reload:
const { conversation } = await inbox.page(recipientId, { limit: 20 });

// Teardown:
inbox.dispose();
```

### React View (`view.tsx`)

```ts
export type InboxProps = Partial<Feature> & {
  directory?: Directory;
  recipientId?: string;
  inbox?: InboxController;
};
```

Default export `InboxView` accepts `InboxProps`, displays paged letters (`GET /{recipient}/page`), mailbox status (`open` / `busy` / `blocked`), separate personal read (`POST /{recipient}/read`) vs agent receipt indicators, and owner-only recovery actions when blocked: **Resume processing** (`POST /{recipient}/resume`, hidden for specialized commands with lost overrides) and **Dismiss without retry** (`POST /{recipient}/abandon` with `{ approved: true }`).

## HTTP Endpoints (`/api/workspace/inbox`, local owner only)

- `GET /` — readiness probe (`{ ready: true }`).
- `GET /{recipient}/page?before=&limit=20&scope=` — paged letters, counts (`abandonedCount`), mailbox status, blocked info (`canResume`), public lease summary (no `claimId`), and bounded `conversation` list of past public direct turns.
- `GET /{recipient}/letter/{letterId}` — per-letter delivery state, `deliveryKind`, `hasOverride`, stored response text, `abandonedAtMs`, and `responseCompacted` flag.
- `POST /{recipient}/send` — idempotent enqueue via `Mailbox::send` + durable source, scope, `deliveryKind`, `hasOverride`, and profile/machine binding.
- `POST /{recipient}/claim` — acquire unique lease for contiguous FIFO compatible plain batch (max 16 via `Mailbox::pull`; plan/action/schedule/command directives are never combined), validating open state, pause gate, and binding.
- `POST /{recipient}/complete` — atomically store `responseText` + `Mailbox::mark_checked(..., agent_receipt=true)`, apply retention compaction, and release lease (refuses if paused or pause epoch changed).
- `POST /{recipient}/fail` — release lease into `blocked` on ambiguous failure (`ambiguous: true`, default, with `canResume`) or back to `pending` if not started (`ambiguous: false`).
- `POST /{recipient}/resume` — explicit unblock (`{ approved: true }`) returning uncompleted plain letters to `pending` (refuses specialized/override batches with `409 cannot_resume_specialized` and refuses while paused).
- `POST /{recipient}/abandon` — explicit owner-only no-retry recovery (`{ approved: true, reason? }`), marking blocked letters as `abandoned` (`agentReceipt: false`, `responseText: null`), preserving exact history and idempotency keys, leaving other pending letters intact, and allowed while paused.
- `POST /{recipient}/read` — personal human read (`Mailbox::mark_checked(..., agent_receipt=false)`), never settles agent receipt.

## Verification

- `npm run check -- workspace/inbox` — Rust `app-server` tests for the slice (native `mailbox.rs` V2 parity tests + `api.rs` HTTP/lifecycle/retention tests), TypeScript slice type-check, and Vitest suite (`view.test.tsx`).
- `APP_SLICE=workspace/inbox cargo test --locked -p app-server` — targeted Rust tests for `workspace/inbox`.
- `APP_SLICE=workspace/inbox cargo clippy --locked -p app-server --all-targets -- -D warnings` — Rust lint.
- `npx oxlint --deny-warnings src/slices/inbox` — TS/TSX lint.

## Limitations

- Per-agent exclusion assumes a single Rust server process (same storage concurrency boundary as `ARCHITECTURE.md`).
- Cross-tab coordination relies on server leases + bounded polling (`pollMs`, default 400 ms); no WebSocket push channel is added.
- Releasing a stale lease without explicit `fail` waits until lease expiry (default 290 s via `app_core::deadlines::LETTER_MS`, max 300 s via `LEASE_MS`) before transitioning to `blocked`.
- Compacted old completed responses retain idempotency and completion status, while their cached `responseText` body is cleared (`responseCompacted: true`, `responseText: null`).
- Process-wide pause state is read via `app_core::pause`; pause publication lives outside this slice.
