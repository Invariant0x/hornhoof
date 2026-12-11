# Hornhoof rewrite plan

Proposal for 10 December 2026. Baseline: Hornhoof 0.47.1, commit `e102fdc115a59289f8c47913ceccf3d7503e9e89`. Build a new implementation beside the current release, ship complete user journeys in small increments, and move one company at a time. Optimize for time from a request to an accepted result. Treat quality, permissions, and recoverability as release criteria.

## User walkthrough

Review one complete experience at a time. Each review starts with something a person can do and ends with something they can see.

| Block | What I do | What I see when it works |
| --- | --- | --- |
| **1. Install and open Hornhoof** | On a clean supported computer, visit the install page, copy the command for my OS, paste it into the terminal, and approve any requested OS installation prompt. | The installer describes progress in English. Once the local server is ready, its first setup page opens in my browser. The terminal also gives me the address. If a download is interrupted, the same command lets me try again. |
| **2. Pick my world** | Choose to create a company, then select Cyberpunk or Egypt. | I see the chosen world in its approved design. |
| **3. Name and open my company** | Name my company and choose one illustrated template. Its preview shows the company on day one. | After connecting or skipping a plan, the named company opens in its selected world. Opening the project again resumes it. |
| **4. Work with my first agent** | Write to a local agent and open its reply. | I can see the conversation and its result, including when my computer is disconnected from the company server and the model is available. |
| **5. Work with my team** | Join the company through its shared address, send a team message, then disconnect. | Team connection status is visible and I can continue personal work on this device. |

The [V2 install page](https://hornhoof.org/v2/) serves the first V2 slice. Its installer provisions Docker, discovers projects and opens the selected project in the browser once its detached container is ready. Each new project has its own loopback port, network, CPU and RAM ceilings, and a private sparse data disk. The terminal suggests 20 GiB and accepts a different capacity per project. The [main site](https://hornhoof.org/) serves the existing release. A candidate review must identify its own installer and build. For Block 1, test with both Node.js and Docker absent, including an interrupted download. A developer launcher test or a simulated dependency install provides partial evidence. Mark the block ready for owner review once the candidate completes the website-to-browser path on a clean supported system.

## Contents

[User walkthrough](#user-walkthrough)

| Phase | Reviews |
| --- | --- |
| [0. Baseline and product decisions](#phase-0-baseline-and-product-decisions) | Journeys, permissions, baseline speed |
| [1. First launch](#phase-1-first-launch) | Terminal by OS, clean install, connection, world, name, type |
| [2. One useful task](#phase-2-one-useful-task) | Personal inbox, offline mode, team inbox, result |
| [3. Agent speed and collaboration](#phase-3-agent-speed-and-collaboration) | One agent, optional help, measured comparison |
| [4. Product parity](#phase-4-product-parity) | People, work history, integrations |
| [5. Recovery and migration rehearsal](#phase-5-recovery-and-migration-rehearsal) | Export and import, server move, restore |
| [6. Pilot and production cutover](#phase-6-pilot-and-production-cutover) | Pilot, first company, second company |
| [7. Legacy retirement](#phase-7-legacy-retirement) | Archive, dependency removal, operations |

[Current step and platform checks](#terminal-review) · [Existing plans](#what-already-exists) · [Server assignment](#one-active-server-per-company) · [Personal and team workspaces](#personal-workspace-and-team-connection) · [Inbox](#one-inbox-delivery-path) · [Agent harness](#a-lighter-agent-harness) · [Game design](#two-playable-views-in-the-first-user-journey) · [Migration gates](#migration-and-quality-gates)

## What already exists

| Material | Status and use |
| --- | --- |
| [Refactoring after the GPT-6.2 audits](https://github.com/Invariant0x/hornhoof/blob/871b3e55b2a375feda67ae4f81d739b9c13b12a6/docs/superpowers/specs/2026-11-18-refactor-after-audit.md), [Astra audit](https://github.com/Invariant0x/hornhoof/blob/871b3e55b2a375feda67ae4f81d739b9c13b12a6/docs/audits/2026-11-17-gpt-6.2-astra.md), [Sol audit](https://github.com/Invariant0x/hornhoof/blob/871b3e55b2a375feda67ae4f81d739b9c13b12a6/docs/audits/2026-11-17-gpt-6.2-sol.md) | The plan covers eight improvements to 0.32.0, including server and node dependencies, task vocabulary, the updater, and test latency. It is a source of failure cases and design constraints. Verify each finding against 0.47.1 before making it a new task. |
| [Release source inventory](../../architecture/module-map.md), [server import boundaries](../../architecture/server-import-boundaries.md), [0.47.1 changelog](../../../CHANGELOG.md) | The checked-in inventory is a 0.32.1 snapshot. The current inventory was regenerated from 0.47.1 against the Git tree. The current release adds divisions, project managers, and map lines for pipelines. Include current handoffs and permissions in the compatibility study. |
| [Tasks and turns](../../../guide/tasks-and-turns.md), [development echelons](2026-11-08-unified-development-echelons.md), [test harness](../../test-harness.md), [machines and plans](../../../guide/machines-and-plans.md) | Implemented behavior and prior delivery plans. Turnkey work already exists alongside staged routes. Use both for the speed comparison. The product test harness has its own execution and evidence contracts. |
| [Public link](../../../guide/public-link.md), [backups](../../../guide/backups.md), [updates](../../../guide/updates.md) | Current operational contracts. The public link, a tested restore, and recovery after a faulty release need explicit coverage in the new design. |
| [Cyberpunk theme](../../hornhoof-themes.md), [style book](../../style-book.md), [Egypt art order](../../../game-art/ORDER-egypt-v1.md), [world art contract](../../../apps/web/src/world/ARTIST_CONTRACT.md), [Egypt art catalog](../../../apps/web/src/world-packs/egypt/ART.md) | Cyberpunk has an approved visual language and a live map. Egypt has a built-in isometric renderer, layout persistence, game behavior and rewards, browser tests, and an art pipeline. The art order identifies an accepted pilot asset and further batches. Verify production art coverage and access to the licensed external assets during Phase 0. |

The current product includes browser UI, an HTTP app and a front proxy, a keeper with lease, peer and replica logic, PostgreSQL, runner nodes, a shell updater, and a shared protocol. The source includes 709 tracked server files, 341 web files, 157 node files, and 39 protocol files under their respective `src/` trees at the baseline. These are file counts, including assets. Source paths for the main responsibilities are [Compose](../../../compose.yaml), [app composition](../../../apps/server/src/app.ts), [keeper](../../../apps/server/src/modules/keeper/keeper.ts), [agent runners](../../../apps/node/src/providers), [updater](../../../apps/updater), and [protocol](../../../packages/protocol).

The December 10 incident exercised two separate failure paths. The public links lost their tunnels. Hornhoof Team also had PostgreSQL statements stalled on a stopped synchronous replica stream. Recovery required the original server to reclaim the public route, then reconnect its replica. Turn that sequence into a staging test for the new system.

### Credential ownership

The original company vault owns website sign-ins and TOTP secrets. Subscription API keys in the original server live in subscription records. Both use the server's encryption module. The first-launch rewrite currently keeps one encrypted profile per connection on the project disk. Its machine key stays in the owner's project configuration. Backing up a usable connection requires both. The future company vault should reference these records by ID and apply its permissions and access log to their use. Migrating website credentials or changing who may read a secret requires a separate, tested migration.

## One active server per company

- The company owner selects the server from enrolled machines that can host it. The machine owner grants permission and the installer checks supported OS and architecture, disk, runtime, and backup destination. Any eligible machine can serve. A single machine can run several separate companies, including a server and a worker for the same company.
- Install one application and one writable PostgreSQL database per company. Keep jobs, task state, relevant event history and file metadata together. Keep file bytes in a company-owned store covered by the same backup and restore contract. The shared workspace and its runner sessions connect to the selected server. Each installation also has a personal workspace and keeps its provider sign-ins on its own device.
- Use direct HTTPS or one optional public tunnel for the company. PostgreSQL stays private. A tunnel failure affects that access path. The local UI and authorized LAN workers continue while the server is healthy. Health reports distinguish server, database, runner, and public reachability.
- Live server replicas, write leases, election, peer database traffic and automatic promotion are outside the new topology. Runner heartbeats, reconnect receipts and verified off-machine backups each serve a continuing operational need. Backups run asynchronously with recorded age and tested retention.
- Server failure causes a service interruption until the owner restores or replaces it. For a planned move, specify a zero acknowledged-write-loss goal and a measured interruption. For emergency recovery, display the selected backup timestamp and what could be missing. Measure recovery time and acceptable backup age in Phase 0. The README's automatic failover claim changes with the new release.

For a planned move, prepare and test a destination in read-only mode first. Freeze new work, reconcile running jobs, durably retire the source's writable service and dispatch credentials, take the final consistent backup, restore and verify it at the destination, and activate the destination and its route. Restart the retired host during rehearsal and verify that writes stay fenced. For emergency recovery, establish that the prior host is powered off, isolated from writers, or otherwise verifiably fenced before admitting writes on the replacement. Check isolation of the old writer independently of DNS and tunnel routing. Time the procedure on two disposable hosts. Keep an authorized, auditable operator record.

## Personal workspace and team connection

Every installation can open the same game and work with its own agents at a local browser address. In a five-person team, the selected machine owns shared company state. Each person owns their local conversations, files, sessions and personal inboxes. The game can open on each device while the team server is unavailable.

- Show the active workspace and connection state in the map header. Use **Personal workspace**, **Team connected** or **Team unavailable** as applicable. An enrolled device keeps the last successful connection time. The team map shows a participant offline if its reported presence expires. Local agent availability is independent of team presence.
- Personal tasks and messages among that device's agents use the local workspace. Team actions require a valid team connection. During the first offline increment, show a disconnected team view and leave sending shared messages disabled until reconnect. Add a durable outbox for explicitly addressed team messages only if a later user journey needs it. Keep local messages private when the connection returns.
- Test the local workflow by blocking access to the team server while keeping model access available. Cloud-backed agents still need their provider connection. A fully offline model can be evaluated separately if that becomes a requirement.

### One goal record per workspace

The wizard creates the company. Its final submission assigns one stable company ID and persists the company name, world and optional company template key on that project’s disk. A new company derives its opening map from that one template. A company saved with a separate scene keeps its original view. Signing in to a company or following an invitation opens the existing company's server. The local wizard never handles its password or redeems its invitation.

The orchestrator’s first conversation after company creation asks for the main company goal. The tracker owns the resulting root goal, its children and task references. Designate that specific goal ID for the company. The wizard and scene keep no editable copy of the goal.

The existing tracker uses PostgreSQL `goals.id`, `goals.parent_goal_id` and `tasks.goal_id`. Company writes must use the authorized tracker operations, including version checks, to preserve history and access rules. Personal goals belong to the local workspace. Team disconnection must not create a second independently writable copy of a company goal. See the [schema](../../../apps/server/src/db/schema.ts) and [tracker routes](../../../apps/server/src/modules/tracker/routes.ts).

The first V2 installer saved up to 4000 characters in `goal.json`. The current tracker accepts a title of 120 characters and a rationale of 300. The migration must preserve the complete text, be safe to retry, and switch all readers to the same goal ID. A title that exceeds the target's limit requires an explicit, lossless handling path before retiring the old record.

## One inbox delivery path

**Communication budget.** One actionable assignment or revision goes to its executor. Work evidence belongs in the tracker. Progress and routine acceptance generate zero automatic letters up the reporting chain. Agents send direct mail for a handoff, a missing input or a decision the recipient can make. A pull reads up to 16 pending letters, and one processing receipt can acknowledge a batch. The next runner increment needs a recoverable claim, an inexpensive per-recipient idle check and one wakeup per batch. Measure upward traffic, accepted outcomes, cost and latency on the same work. [Foundation review and evaluated routing example](../reviews/2026-12-11-foundation-and-agent-communications.md#a-quiet-communication-path)


**Current increment.** V2 now has addressed mail, native pull and acknowledgement, and the original Inbox panel beside Terminal. The public wizard creates a personal login, department invitations and private agent access. Tracker assignments use this mailbox. Bounded idle wakeup and interrupted work recovery remain the next runner increment. See the [verification record](../../../v2/launch/REVIEW.md#public-company-access-and-addressed-agent-mail).


The shipped agent inbox already records senders, task references and read state, and exposes it to agents. Today it can also attach letters to turns, while the terminal layer has its own input and prompt detection. Preserve the useful concepts as migration inputs. Use one inbox contract for personal and team scopes, with an independent store for each scope and one recipient queue in the relevant store. [Current inbox](../../../apps/server/src/modules/conversation/inbox.ts) · [Terminal prompt detection](../../../apps/node/src/terminal/input.ts)

1. Persist human requests sent through the app, agent messages and task wakeups as addressed inbox entries. Give each entry an ID, source, scope, recipient and optional task or session reference. The browser and agents can show the same delivery state. Manual typing in a live terminal remains a direct human action.
2. Have a local runner check for new items with a cursor when idle and when a turn finishes. Start with a timer and slower polling after empty checks or connection failures. The runner makes an ordinary data request, so an empty inbox uses zero model turns. An active agent can query the same inbox tool at a useful checkpoint. Later, test a wake signal that tells the runner to check early while the inbox still contains the message.
3. At the next safe input point, claim a batch for one active consumer and start or resume the provider session through its supported interface. Deliver automated messages through that interface. Show the actual terminal or a streamed transcript where available. Verify one provider first using its programmatic interface. Compare startup time, session continuity and watchability with the current terminal workflow before adding another adapter. [Claude Code programmatic mode](https://code.claude.com/docs/en/headless) · [Codex integration options](https://developers.openai.com/blog/codex-as-a-platform)
4. Track queued, running, handled and failed separately from read status. An interrupted delivery is reconciled with its session receipt. Retry a confirmed undelivered entry using the same ID and leave uncertain external effects for review. Two open terminals must never cause two runs for the same claim. Keep the first proof limited to two local agents exchanging one message and one reply.

## A lighter agent harness

The default path is one capable agent with a goal, relevant context, tools, constraints and acceptance criteria. The agent can choose when to break work up or ask for help. Departments, standing agents, one-shot calls, and task routing remain available when teams need independent outputs, different capabilities, or approval. Move standard workflows toward direct execution and a single completion check with actionable failures. Use deterministic checks for verifiable results and independent review when the risk, company policy or evaluation results justify it.

Use a small catalogue with ordinary workspace, Git and test tools, scoped read access and a few privileged operations with explicit contracts. Preserve credential isolation, access controls, approval where required, and durable records of consequential actions. Load optional skills on demand. Expose elapsed time and real provider or workspace limits when known. Show unavailable data as unknown. Let the relevant provider control effort where supported. Give an unattended run a direct way to report environment or tooling failures. Try the existing compact tool discovery and review policies before proposing replacements. [Current compact catalogue](../../../apps/server/src/modules/tools/compact.ts) · [Security boundaries](../../../SECURITY.md) · [Anthropic, 8 December 2026](https://claude.dev/blog/unhobbling-agent-harnesses/)

Compare the current staged and turnkey paths with the new default on the same tasks, model versions, resources and acceptance rubric. Include an independent model or a human assessor only where the evaluation benefits from one. Use small reversible work, larger parallel work, and a task with an approval boundary. Track accepted output, elapsed time, queue wait, model time, checks, agent turns, cost and rework. The article provides examples to test locally. Establish any speed target after measuring the baseline.

## Two playable views in the first user journey

First setup opens in the browser when the local service is ready. The five steps are **connect → choose a world → name the company → preview a template → optionally connect a personal subscription**. Show the current step and total above the heading, center the actions, and preserve the draft on Back and reload. Choosing a template updates one central image and description. On the final step, connecting a plan uses the selected machine; skipping opens the company immediately. The company scene offers the same subscription entry point later. A returning browser opens the same company. Sign-in and invitation links open the owning server outside the creation flow.

Both views render a shared, permission-filtered projection of departments, people, machines, work, and explicit relations. The initial game interaction is to open a task through the map and see its location visibly change when a real result is accepted. Give each accepted result a single progress award across retries and reconnects. Start with one milestone effect in each view and reuse the same task detail and navigation. Give task status an explicit label or accessible state. World rules are local to their game module, and a switch of view can rebuild visual progress from the same accepted work.

| World | Initial scene and behaviors |
| --- | --- |
| Cyberpunk | Use the existing approved CSS and map as the visual reference, including every arrow, line style, connection and layout. Check the rewrite against reference screenshots and the current map and road tests. |
| Egypt | Use the Egypt design and art supplied by the existing design team, including its 2:1 isometric scene. Open a task through its building or resident, and show one construction milestone on acceptance. Start with a single district and the licensed workshop wherever its use is authorized. Lazy-load scene assets, use a simple 2D list on unsupported hardware, and follow the existing passport, anchor and layering rules. |

Verify both against the same fixture on desktop and mobile. Include large and small companies, direct links, permissions, keyboard navigation, text contrast, actual shipped language extremes, and reduced motion. Measure the map time to first usable interaction and input responsiveness. Egypt's assets must stay out of the Cyberpunk loading path. See the [current world loader](../../../apps/web/src/screens/WorldMapScreen.tsx), [map routing](../../../apps/web/src/map-roads.ts), [division layout](../../../apps/web/src/map-divisions.ts), and [world reward calculation](../../../apps/server/src/modules/world/rewards-compute.ts).

## Current foundation modules

Cyberpunk is the baseline. Every theme opens the same tracker screen, backed by the same project goal IDs, acceptance criteria, assignments and accepted results. The theme owns paint, type and frames. A future game can consume the read model and its stable IDs. The current work does not require any changes to the game engine.

| Order | Module | Next visible outcome |
| --- | --- | --- |
| 1 | Shared Task Tracker | Set the company goal in the tracker or with the orchestrator. Review a planning skill's questions and proposed milestones. Assign a leaf through the inbox, submit actual evidence, request a revision or accept it, then see the same progress after reopening the project. |
| 2 | Subscriptions and model connections | Bring the approved management screen to the shared shell. Reuse the existing verification and vault paths for personal plans, remote APIs and local models. |
| 3 | Agent runner and inbox | Wake an idle assigned agent once, checkpoint its work, recover after interruption and enforce the work budget. Extend native terminal parity provider by provider. |
| 4 | People, machines and settings | Replace the remaining navigation placeholders with scoped people, agents, invitations, machine inventory and server selection. |
| 5 | Work coordination | Add dependencies, responsible people, deadlines and pipelines when the corresponding workflow exists. Keep list, board or graph projections on the same underlying records. |
| 6 | Offline work and recovery | Reopen personal work while disconnected, show the connection state, and rehearse backup, restore and migration before cutover. |

## Delivery phases

Use the [first-launch review checklist](../../../v2/launch/REVIEW.md) for every increment in Phase 1. Each increment has one demonstrated user or operator outcome and checks sized to its risks. Commit each working increment on the rewrite branch using the owner’s personal Git identity (Invariant0x) for both author and committer. Keep the phase order where data and compatibility depend on it. Work on the two world prototypes can progress alongside runner and deployment work after agreeing on the shared projection.

### Phase 0. Baseline and product decisions

- **0.1** Inventory current user journeys and identify the first pilot.
- **0.2** Record permissions, stored data and recovery requirements.
- **0.3** Measure time to an accepted result on representative tasks.

**Acceptance.** A versioned behavior matrix with source links, a reproducible benchmark, an access and data inventory, an owner for each open product decision, and an initial record of approved pilot scope.

### Phase 1. First launch

- **1.1** Review the terminal on each operating system.
- **1.2** Review a clean installation and recovery from interrupted downloads.
- **1.3** Choose to create a company and select the approved world, or use the existing company sign-in or invitation.
- **1.4** Name the company in the selected world.
- **1.5** Choose one illustrated protocol company template or start with a single orchestrator. See its starting view in the large preview.
- **1.6** Optionally connect a personal AI subscription on this project's machine, or skip to open the company. Keep sign-in with the provider and all credential material out of browser storage.

**Acceptance.** The owner can repeat first launch from a clean slate on each supported platform. The browser opens after readiness and each successive screen has an accepted visual reference.

#### Terminal review

The [shell installer](../../../v2/launch/install.sh.in) and [PowerShell installer](../../../v2/launch/install.ps1.in) prepare Docker and open the same [project manager](../../../v2/launch/manager/menu.go). The terminal accepts a new company name directly (including spaces and non-Latin letters), or a list number for an existing project. It prefills that name in the browser. A new project then asks for 50%, 75% or 100% of Docker CPU and RAM, and the project disk size in GiB (default 20). Docker manages each disk on every host. These are per-project ceilings. A later run lists local Hornhoof projects, including recognized older Compose installations. The selected project can be opened, started, stopped or restarted. Projects created by the new installer also support CPU/RAM changes, release updates and deletion after typing the project name. Updating an older first-launch project attaches its disk. Disk capacity is selected at creation or first upgrade. Their generated Compose configuration is stored under the current user’s configuration directory. The manager exits after each operation. Containers use a per-project bridge network and a loopback publish, run as an unprivileged user with a read-only root, drop all Linux capabilities, and receive no host bind mount or Docker socket. The disposable Node launcher used for the visual review is recorded in commit `20fb66c`.

| Review | Environment and evidence on 10 December 2026 |
| --- | --- |
| 1.1a macOS | Checked the normal and narrow terminal, English output, local HTTP, restart, and Ctrl+C. |
| 1.1b Linux | Checked English startup and local HTTP in a read-only Node container with its external network disabled. |
| 1.1c Windows | The published PowerShell bootstrap and native Windows manager are assigned to the Head of Marketing for a native Docker Desktop run, in ARSpatially task 1526. The available agent session reported Linux inside WSL 2. Native verification is pending. |
| 1.1d Browser launch | On macOS, the interactive command opened the printed loopback address in the default browser after the server was listening. The browser received HTTP 200 and the page showed “Local server ready”. Redirected output and headless Linux provide the address for manual use. An unavailable or failed opener leaves the local server accessible. |

The game starts in English and offers Russian in its interface settings. Save the player’s selection for future game sessions. Repository documentation and code comments use English.

The public Docker installer was exercised on a fresh Ubuntu 24.04 ARM64 VM. In a separate two-project run, all three enforced CPU and memory profiles, stopped-project resizing, stable loopback ports, restart and independent operation were checked. On macOS with Docker Desktop the interactive picker discovered both older company installations and a new isolated project. The detached app survived exit from its manager. Repeat the lifecycle integration test with `HORNHOOF_TEST_MANAGER` pointing at the release manager on a disposable engine.

For the real installer in 1.2, review each OS separately. Interrupt a download and verify safe retry. Check the printed fallback address on headless Linux and opening the host browser from Windows.

### Phase 2. One useful task

- **2.1a** Load the selected world behind a themed logo and progress bar. Show the full-screen canvas, the shared navigation and the orchestrator's opening chat. A game can frame its ruler in the space beside the window. Plain themes use the schematic directly. Mirror the actual agent terminal in the same window and reopen one real conversation after a restart. API and local endpoints without a CLI use OpenCode. Personal plans use their own verified CLI as their workspace adapters become available.
- **2.1b** Have the orchestrator ask for the company's main goal, save the answer once in the owning tracker and reopen that same goal by ID.
- **2.2** Disconnect the team server and verify personal work and the visible connection state.
- **2.3** Join the designated company server and send one team-scoped message.
- **2.4** Run and check one task end to end, including reconnect and duplicate delivery. In Egypt show one visible construction milestone for the first accepted result. The catalogue shows day one: the empty plot has only the pharaoh, a startup has a small district, and the future city grows through verified work.

**Acceptance.** Both worlds open the same accepted result. Reconnect and restart preserve it. Duplicate or stale receipts, a worker disappearing, and an ambiguous external action leave a visible and recoverable state.

### Phase 3. Agent speed and collaboration

- **3.1** Measure a single agent using on-demand skills and real resource limits.
- **3.2** Add optional parallel execution and one checked handoff.
- **3.3** Compare accepted results, time, cost and rework with the baseline.

**Acceptance.** Repeatable task-level speed, cost and quality measurements. Access and approval tests pass. Keep extra orchestration where the data or policy supports it.

### Phase 4. Product parity

- **4.1** Transfer identities, access, departments and divisions.
- **4.2** Transfer tasks, files and history.
- **4.3** Restore the terminals, providers, checks and integrations required by the pilot.

**Acceptance.** Each pilot dependency has a checked normal path and an explicit compatibility decision. Business data uses stable identifiers. Features outside the pilot remain reachable in the legacy environment until disposition is agreed.

### Phase 5. Recovery and migration rehearsal

- **5.1** Export a consistent backup and repeat the import.
- **5.2** Rehearse changing the designated server and losing the public link.
- **5.3** Verify restore, permissions, rollback and acknowledged writes.

**Acceptance.** A second import leaves entity counts and IDs stable. Counts and representative record and file hashes reconcile. A stale server rejects writes while the designated server accepts them. A lost relay leaves local work healthy. Recovery duration and backup age meet the recorded pilot thresholds.

### Phase 6. Pilot and production cutover

- **6.1** Run a pilot in a separate company.
- **6.2** Freeze and reconcile the first production company, then switch and observe it.
- **6.3** Repeat for the second company after reviewing pilot evidence.

**Acceptance.** Evidence for the exact release, public and local health, a successful task, backup and restore evidence, and a tested rollback that accounts for post-switch writes. Observe the first migration before scheduling the second.

### Phase 7. Legacy retirement

- **7.1** Verify that each live dependency has moved.
- **7.2** Retain the agreed archive and rehearse a restore.
- **7.3** Retire the old services and update operating instructions.

**Acceptance.** Current production operates on the new model, restore drills meet objectives, and the owner has approved any irreversible retention changes.

## Migration and quality gates

For the first-launch screens, run `npx --yes --package lighthouse@13.8.0 -c "node v2/launch/check-lighthouse.mjs"` with Chrome installed and Hornhoof running. Each of three cold mobile and desktop runs must reach 95 in Performance, Accessibility, Best Practices and SEO. The public install page intentionally uses `noindex`: report its actual SEO score and require every other scored SEO check to pass. The script stores the original reports under `.metrics/lighthouse/`.

- Use stable company, person, machine, task and file IDs, a source version and integrity manifest, and an explicit importer for each supported legacy format. Map history and permissions with the records. Re-enroll provider or integration credentials when moving them would cross the owner's existing trust boundary. Keep import receipts and report every rejected or unmapped record.
- Keep one writer during transition. Use disposable restores for shadow reads and comparisons. Before letting the first new write through, record the fallback point. After new writes are accepted, use a rehearsed reverse importer for those changes or a forward recovery on the new store. The fallback must carry every acknowledged post-switch write. Verify that dispatch credentials are active on only one side.
- Build as a modular monolith plus the runner. Use explicit module interfaces and versioned wire contracts. Add queueing and persistence only with a user journey that needs them. Use transactions for state changes and their durable outbound records. Accept retried receipts idempotently and hold uncertain external effects for reconciliation.
- Start implementation slices with a failing behavior check per Hornhoof's [working rules](../../../AGENTS.md). Use small unit tests for pure decisions, PostgreSQL integration tests for committed state and access, adapter contract tests for execution, and a handful of complete browser and restore scenarios. Exercise the next release on the exact candidate. Prefer deterministic waits over sleeps and store raw evidence outside tracked source.
- Measure request to accepted result as the primary performance metric. Report p50 and p95 against the same baseline workloads, along with queue time, provider startup, time to first meaningful output, coordination time, verification time, acceptance rate and cost. Track local dashboard responsiveness, reconnect time, interrupted runs and restore time separately. Use an independent access check for cross-company reads, worker credential exposure, and device permission changes. Compare telemetry by version and workload, without recording user prompts or credentials by default.

Phase 0 should determine peak and idle workloads, supported server hosts, backup storage and retention, migration windows, and which integrations the first company uses. Treat tooling choices and performance budgets as proposals until the baseline and restore rehearsal give them numbers.
