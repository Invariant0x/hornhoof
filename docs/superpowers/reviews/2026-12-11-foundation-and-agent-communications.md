# Hornhoof V2 foundation and agent communication review

An independent reviewer audited revision `9d9aea5` across the installer, manager, project disk, provider clients, access, chat, terminal, mail, tracker, themes and build. The reviewer reproduced the queue findings with isolated Go race tests. The follow-up review examined `aedf8a9`. The stale assignment found during that review is covered by a regression in `6506582`. The acceptance checklist is in [REVIEW.md](../../../v2/launch/REVIEW.md).

## Module map and size

The arrows show which component calls another. Each company has one writer for its project disk. The diagram separates program boundaries from modules compiled into one program.

```mermaid
flowchart TD
  Install["Shell / PowerShell"] --> Manager["Host project manager"]
  Manager --> Docker["Docker project and bounded disk"]
  Manager --> Vault["Host credential vault and restore"]
  Browser["Browser: shared shell and theme"] --> HTTP["Local or authenticated guest HTTP"]
  Link["Public tunnel"] --> HTTP
  HTTP --> Team["Company, membership and department access"]
  Team --> Rooms["Agent rooms"]
  Team --> Tracker["Goal store and planning"]
  Rooms --> Mail["Recipient mailbox"]
  Rooms --> Native["OpenCode session and checkpoint"]
  Native --> Model["Scoped model gateway"]
  Terminal["Local terminal mirror"] --> Native
  Native --> RPC["Scoped mail and tracker tools"]
  RPC --> Mail
  RPC --> Tracker
  Tracker --> Mail
  Vault --> Model
  Mail --> Docker
  Tracker --> Docker
  Native --> Docker
```

Measured physical lines in tracked product files under `v2/launch` at `6506582`. Shared V1 components and generated bundles are counted outside this boundary. Every product file is assigned once.

| Module | Files | Lines | Responsibility |
| --- | ---: | ---: | --- |
| Install page and OS bootstrap | 4 | 218 | Verify and run the native manager |
| Manager and Docker lifecycle | 8 | 1,299 | Project ownership, configuration, upgrades, rollback and deletion |
| Per-project disk | 2 | 230 | Bounded littlefs disk and volume checks |
| HTTP and world catalogue | 3 | 344 | Bootstrap, resources and service wiring |
| Wizard, locale and shared styling | 13 | 1,486 | Company creation, templates, language, visual choices |
| Workspace navigation | 3 | 271 | Scene lifecycle, navigation and overlays |
| Map adapters and theme CSS | 6 | 310 | Map/engine mounting and theme materials |
| Public link | 1 | 317 | Name reservation, guest tunnel and release |
| Accounts and access | 4 | 910 | Identity, invites, private assistants, department and endpoint authorization |
| Provider connection flows | 11 | 1,485 | Device, console and model connections, legacy compatibility |
| Vault and credential contracts | 4 | 364 | Scoped keys, encrypted profiles and restore |
| Model endpoints | 5 | 545 | Verification, active model configuration and gateway |
| Agent window and conversation | 4 | 895 | Chat projection, journal, input and display |
| Native runtime and terminal | 3 | 574 | Start, restore, prompt, attach and checkpoint |
| Addressed mail | 2 | 269 | Recipient storage, pull, visible read state and processing receipts |
| Shared transport | 2 | 85 | Internal tool protocol and bounded browser requests |
| Tracker store, planner, HTTP and tools | 6 | 709 | Goal ownership, proposals, review, assignment and results |
| Shared tracker UI | 4 | 757 | One goal screen for every theme |
| **Product** | **85** | **11,068** | **10,667 nonblank lines** |

The reviewed baseline had 10,936 product lines in 84 files. The net change is 132 product lines. Release tooling is 549 lines. Tests and audit drivers are 3,073 lines. Room and provider behavior are better simplification targets than reducing line count through formatting. The first-release reference components and OS provisioning routines remain shared.

## Findings and decisions

| Priority | Finding and evidence | Current disposition |
| --- | --- | --- |
| P1 | The account catalogue supports Claude, Codex, Kimi and Antigravity. [The session factory](../../../v2/launch/agent_session.go) and [terminal attach](../../../v2/launch/terminal.go) start OpenCode. The manager restores active model configurations for the model login method. | Native workspace sessions for the four personal CLIs are missing. Add a capability registry and a provider-owned session adapter. Keep the window, PTY transport, mail and tracker independent of the concrete program. |
| P1 | A temporary final journal write failure left `running` visible after the worker exited. | Fixed. Retain the known final outcome and retry its disk commit when the room is read again. The model receives its input once. [Recovery test](../../../v2/launch/delivery_recovery_test.go) |
| P1 | A person's mark-all hid unprocessed work from the agent. | Fixed. Each new letter has independent handling state. UI read receipts survive restart and preserve pending work. Agent processing also updates the visible receipt. Legacy unread records stay pending and old read records retain the original consumption semantics. Old data cannot identify which party read it. |
| P1 before unattended work | Two consumers of one agent mailbox can see the same outstanding letter before either acknowledges it. | Open. Retrieval has at-least-once semantics. Before automatic wakeup, implement one active consumer per recipient or a durable claim with expiry and a fenced receipt. Use stable work IDs for external effects. |
| P1 | Device OAuth for Codex/Kimi runs the model check before saving the new profile. A limit or lost connection after authorization can discard the successful login. [Device flow](../../../v2/launch/internal/device/login.go) | Open. Reuse the confirmed/pending/limited model already used by Claude. Keep a working prior account through a failed replacement. |
| P2 | A corrupt Inbox counter caused the whole chat GET to return 500. One stalled browser fetch also prevented future polls. | Fixed for the Inbox boundary. The counter is optional and the panel reports its own failure. Chat and tracker GETs now have a 15-second deadline; bounded reads resume after failure. Planner calls have a separate deadline. A corrupted native archive can still affect the combined conversation. |
| P2 | A poll for agent A retried agent B's delayed notice while holding the tracker lock across mailbox I/O. A delayed notice could outlive a completed goal. | Fixed for queued notices. Delivery targets the named recipient, performs mailbox I/O outside the tracker lock and commits only the matching goal and round. Submitting a result retires its pending notice. An already in-flight notice is a hint; the worker consults actionable assignments and the current round. |
| P2 | A raw Docker restart restores the project and saved profiles while the active model list starts empty. A normal manager start restores it. Reproduced both operations on the same project. | Open. Expose saved, limited and ready-to-run as distinct states, then design automatic restoration consistent with host ownership of the private key. |
| P2 | Each mailbox mutation rewrites its recipient's JSON. Adding mail stops at 16 MiB. Live sessions also accumulate per agent/provider without idle eviction. | Open. Receipts can now commit at the mailbox size boundary when space is available. Measure long mailbox writes and retained sessions under the actual container budget. Archive/compact or page a recipient's stream before increasing the cap. Evict an idle process only after a durable checkpoint. |
| P2 | Public URL status reports a reserved address before route readiness. Project deletion checks sharing capability and can require a healthy container even for an unshared project. [Link](../../../v2/launch/public_link.go) · [Deletion](../../../v2/launch/manager/delete.go) | Open. Test route readiness separately and support recovery of a confirmed stopped or damaged project without losing a bound name's only credential. |

### Native terminal matrix

| Client | Isolated Linux CLI control | Hornhoof V2 workspace |
| --- | --- | --- |
| Claude Code 2.1.341 | Verified binary, version, PTY welcome and theme selection with network available. The isolated offline run displayed a connectivity failure. | The real installed preview with a saved quota-limited Claude account returned WS close 4404, `no_terminal`. No Claude room adapter is present. |
| Codex CLI 0.175.0 | Verified binary, version and PTY sign-in screen | 4404 in the disposable project. Account device authorization is a separate path. |
| Kimi 2.10.0 | Verified Node and JS client, version and PTY trust screen | 4404 in the disposable project. |
| Antigravity 1.5.28 | Verified binary, version and PTY welcome/login selection | 4404 in the disposable project. |
| OpenCode with a local API | Real native process, tmux and browser terminal in Docker | Typed a draft, saw it in the painted TUI, detached, verified the same draft on reattachment, submitted it and read the model reply in chat. The final controlled run measured 1.23 seconds from Enter to the matching chat receipt. |

No customer credentials were copied to the test clients. Raw socket readiness precedes first application paint. Probes that typed on socket readiness alone had inconsistent outcomes, including a timeout. The functional terminal test waits for the application to display the draft on each side of detachment. The deterministic loopback model exercises the transport, storage and tool path; live paid inference for the four personal plans remains unverified here.

### Chat fidelity

The source of the visual mismatch was reproducible. The generated pack emitted its own color-role names but omitted CSS aliases required by V1. The toolbar wrapper consumed an extra flexible column, a V2 override removed the composer's margin, and the V2 transcript lacked the original lower bar and work-step rendering. V2 now uses the shared role-to-token mapping, button, Markdown, step group, state and footer components. Only real tool names and native reply times are projected. A missing model keeps the connection action. Terminal input, attachments, notebook, task-panel wiring and the complete V1 event timeline have separate capabilities.

A browser comparison of equivalent controlled conversations measured 14 properties, with all 14 matching the classic client: 640 px window width, 2 px cyan upper edge, close/minimize/fullscreen colors, input margin and border, footer padding, size and color, bubble padding, chat font, toolbar button width and vertical offset. This compares window chrome and common message content, including keyboard hints. The two user screenshots show different connection and work states.

### V1 comparison and verification

V1 offers real provider-specific terminal adapters, a database-backed mailbox and read/history/done operations. V2 runs a bounded single project container, separates host keys and model access, uses recipient-scoped mail and tracker capabilities, and lets all themes share the same tracker. The native archive owns the conversation; the tracker owns results. Individual API capabilities and history retention have different levels of maturity. There is no matched V1/V2 latency or token-cost benchmark in this review.

On the reviewed release, 12 concurrent clients sent 160 unique local letters and 160 identical retries. Results were 160 creates, 160 deduplicated responses, p50 9.3 ms, p95 27.4 ms and maximum 33.2 ms. A conflicting retry returned 409. Pagination returned 160 distinct IDs. Eight readers marked 80 read, and another 160 retries preserved counts of 160 total and 80 unread after restart. This was a local, single-recipient sample with bounded requests. It cannot establish a universal absence of hangs.

The browser matrix covered the classic chat, timeout recovery, the shared tracker and navigation in Chromium, Firefox and WebKit at phone and desktop widths. Go race tests and vet, both TypeScript checks and the affected shared UI and node terminal suites were exercised. The author check ran lint, types and duplicate detection. Its test selector did not map this release slice and supplied no coverage-based complexity score. Native Windows and host-specific Linux desktop behavior were outside this run.

## A quiet communication path

Give one owner a clear outcome, authority and an observable completion criterion. Let that owner choose the method and involve another specialist when independent context or expertise pays for the handoff. Review completed outputs against the criterion. Store the result once where the company can read it. Anthropic recommends testing the value of delegation and process scaffolding; its research system also describes keeping substantial artifacts outside the lead agent's conversation. [Unhobbling agent harnesses](https://claude.dev/blog/unhobbling-agent-harnesses/) · [How we built our multi-agent research system](https://www.anthropic.com/research/multi-agent-research-system)

| Event | Current Hornhoof behavior |
| --- | --- |
| Assignment or requested revision | One durable notice to the executor for that goal and round. Retry reuses its delivery ID. The mailbox can survive the agent being offline. |
| Picking up work | The agent can fetch up to 16 outstanding letters per pull and acknowledge multiple processed IDs in one operation. Separate reads of company status create no notifications. |
| Progress, verification, final output | The executor writes the result to the tracker. The owner reads it there. The standard path creates zero upward status letters. |
| Blocked decision, missing input or independent handoff | Address the specific person or agent that can act. A request reaches the orchestrator when it genuinely needs that authority. The general mail tool remains available; an explicitly sent low-value message is still possible. |
| Routine acceptance | The tracker records it without producing a confirmation letter. |

In a real OpenCode tool session with a deterministic model, eight assigned outcomes produced eight worker notices. The agent received the batch even after a person marked it read. It acknowledged the batch in one call and recorded eight results. The owner accepted all eight. The orchestrator mailbox received zero letters. This is a test of automatic routing, not a prediction of unconstrained model behavior.

**Next communication increment.** Add recipient-scoped claims and interrupted-work recovery first. Then use a cheap local idle check with backoff and jitter; coalesce pending work into one wakeup with a bounded budget. Empty checks should invoke zero models. Keep final approval where the project requires it. Compare equal tasks and models by accepted outcomes, unnecessary upward messages, time to acceptance, token cost and duplicated work after a simulated disconnect. Inspect escalations that actually required the recipient. Implement throttling or thread coalescing only where those measurements show a repeated problem.


**Release evidence.** The initial changed build passed 30 browser cases. The final release repeated all 24 chat, timeout and tracker cases across the three browser engines at 390 and 1280 px. The combined reference terminal and chat suites passed 230 tests. On the final populated Cyberpunk chat, one Lighthouse 13.8.0 navigation per profile scored 95/100/100/100 on mobile and 100/100/100/100 on desktop. The duplicate scan found zero candidates. All eight immutable files, both public installers and the release checksum manifest were verified over HTTPS. The official command updated the local test project with its existing company identity.
