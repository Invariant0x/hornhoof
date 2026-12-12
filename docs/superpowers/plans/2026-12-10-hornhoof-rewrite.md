# Hornhoof rewrite plan

## Product goal and decision test

**Hornhoof 1.0.0 helps one person or a team turn a shared ambition into a finished, verifiable outcome.** A person can solve a household task with one agent. Friends can pool the subscriptions, models, machines and computing capacity they choose to share to build a product or launch a company. An organization can coordinate a thousand registered agents. The same simple workspace makes the goal, progress, decisions and results understandable at every scale.

People choose the result and how to recognize success. The orchestrator helps clarify it, proposes useful subgoals and delegates work. Agents act independently within explicit permissions and resource limits. A person sees what changed, what remains, who needs a decision and what evidence supports completion. Changes to a shared goal require the appropriate human decision. A new user should be able to find the next useful action without studying the internal organization.

**One company, one active server.** Choose an eligible machine. A planned move copies and verifies the company's data, fences the old writer and enables exactly one destination. Verify the destination and its recovery path before removing the retired working copy and its server credentials. Retain only approved backups. No permanent live replica or automatic election. A disconnected person keeps a usable private local workspace and a clear offline indicator. Private work cannot overwrite company state.

**Resources follow work.** Registering people, agents, models or machines starts no paid turn or permanent worker for each one. An eligible job can use only its authorized subscription, machine, tools and Docker budget. Queue excess work, checkpoint durable results, release idle resources and remove owned temporary artifacts. Protect active human terminals, project files, saved history and unrelated Docker workloads. A failure cannot silently switch the payer or execution host.

**One model of progress, several ways to see it.** The tracker owns the goal, subgoals, assignments, results and evidence. Cyberpunk is the approved default operational map. Egypt and future worlds express the same real progress through characters, buildings, milestones and completed wonders. Shared screens retain their structure. Themes own presentation, meaningfully timed transitions and an optional voice. No simulated completion, duplicate tracker or theme-specific authority.

| Acceptance journey | Evidence required before 1.0.0 |
| --- | --- |
| One person, one agent | Cold install, private use, first meaningful task, correct model, verifiable output and reopening without lost work. |
| Five people sharing a project | Invitations and permissions, independently owned subscriptions and machines, explicit assignment, a failed connection, handoff, review and delivery of a real product increment. |
| A thousand registered agents | Repeatable load test with measured active and queued tasks, responsiveness, resource ceilings, cost, message volume, recovery and idle cleanup. A thousand registrations do not imply a thousand concurrent processes. |
| One server move | Verify copy integrity, a single writer before and after, zero lost acknowledged writes, measured downtime, safe recovery after interruption, removal of the old working copy and no credential leakage. |
| Same company in another world | The same authorized goal, work, result, history and actions survive navigation and presentation changes. Check mobile and desktop clarity, input latency, reduced motion and asset lifetime. |

**Before each feature and at review**, record the user outcome it advances, its sole data owner, the public contracts and existing components it reuses, what happens offline or on failure, its resource cost and cleanup, and how a user verifies it. Reject work that introduces duplicate authority, unnecessary coordination, hidden cost or an unsupported completion claim. Track time to accepted result, correctness, rework, waiting, resource use and operator interventions separately from model throughput. These journeys and metrics are targets until measured.

**Reference.** Hornhoof 0.47.1 at `e102fdc` supplies the behavior and approved Cyberpunk design. Develop the next release alongside the current beta in small, reviewable journeys. Success is measured by time to an accepted result, user control, access boundaries and recoverability.

**Release identity.** The current 0.x line is the beta. The first stable release is **Hornhoof 1.0.0** after the B15 cutover decision. Until then keep the actual build version. Existing `v2/launch` paths and `/v2/` installer URLs are compatibility identifiers. Use Hornhoof in product copy.

## Contents

This table owns the block IDs, order and scope. It follows the user's path. The team can revisit a block to close gaps. Technical notes, test records and local developer tasks refer to these IDs. An implementation checkpoint records what was verified. The owner decides product acceptance.

| ID | What I do | What I can verify | Current position |
| --- | --- | --- | --- |
| B01 | Install or reopen Hornhoof | I run one command, choose a project or type a new name, set CPU, RAM and a disk limit, then open the browser. I can start, stop, restart, update or confirm deletion. | [Acceptance](#b01-install-or-reopen-hornhoof). Native Windows evidence outstanding. |
| B02 | Get started | I choose a language, create a company, sign in or accept an invitation. Returning users open the right company. | [Acceptance](#b02-get-started). Browser and membership checks. |
| B03 | Set up my company | I select a world, name my company, optionally reserve a public address and choose one illustrated team template. I can go back without losing the draft. | [Acceptance](#b03-set-up-a-company). Cyberpunk available. Other worlds have preview or catalogue status. |
| B04 | Connect and manage AI | I choose a subscription, remote API or local model in Subscriptions & API, or skip setup. I can see readiness, limits and [local execution choices](#local-models-and-task-execution). | **Active review.** [Connection readiness](#b04-connection-readiness) |
| B05 | Open and navigate my workspace | I see a loader, a full-screen map, controls and the first agent. I can zoom, open a department and return from another section without losing my place. | Map and shell available. The optional renderer belongs to [B05.2](#b05-workspace-details). |
| B06 | Talk to an agent | I click an agent or character, open its chat and expand the same [live terminal](#b06-agent-chat-and-terminal). I can see who is working and which model is used. | OpenCode available for compatible connections. Personal CLI adapters remain. |
| B07 | Set the goal and review the plan | The orchestrator clarifies success. I can approve or edit a hierarchy of outcomes in the shared tracker, assign work and see progress. | [Initial tracker](#one-goal-record-per-workspace) |
| B08 | Organize people and agents | I invite teammates, organize departments and products, assign [execution and review roles](#local-models-and-task-execution) and control access to assistants and results. | Invitations, department access and personal assistants available. People management remains. |
| B09 | Delegate and stay informed | I assign work once. Agents [start on demand](#local-models-and-task-execution) and ask for help only when a decision or input is needed. | [Inbox and delivery](#one-inbox-delivery-path) available. Exclusive claims and idle wakeup remain. |
| B10 | Check and accept work | I see owners, dependencies, obstacles and [review evidence](#local-models-and-task-execution). I request a revision or accept a result once. List, board and graph read the same records. | Result review available. Dependencies, pipelines and additional views remain. |
| B11 | Use files, knowledge and integrations | I attach a file, consult a notebook, manage skills, connect authorized services and find the source of a result. | Planned. Protect access to files and credentials. |
| B12 | Connect machines and work offline | I select the company server, connect workers, see connection status and keep using my private workspace if it goes offline. | Local projects available. [Server selection](#one-active-server-per-company) and [disconnected work](#personal-workspace-and-team-connection) remain. |
| B13 | Manage preferences and operations | I manage language, appearance, access, notifications, usage, budgets, diagnostics, feedback and versions in the existing shell. | Partial settings and version display |
| B14 | Back up, restore or move the company | I verify a backup, select a destination, reopen the same records, test permissions and recover from an interrupted move. | Rehearsal required |
| B15 | Move an existing company to Hornhoof 1.0.0 | I compare the imported company, run a real task and verify rollback. Each company and the eventual beta retirement require owner approval. | [Migration and quality gates](#migration-and-quality-gates) |

## Module ownership and sequence

B01 to B15 identify delivery milestones in the user journey. Each feature belongs to the module that owns its behavior and records. A control may appear on another screen. Keep the interaction in that screen and the business decision in the owning module. A public operation or an explicit read model can be shared. No caller may update another module’s records or depend on its private implementation. Avoid circular dependencies. Inside a module, features may reuse the same policy, state and private helpers.

| Responsibility | Features owned together | Public boundary |
| --- | --- | --- |
| Project management | Install, open, stop, update and delete a project | The installer invokes the manager. The manager reports the ready workspace address. |
| Account access | Sign in, accept or renew an invitation, check membership and sign out | The header invokes sign-out and displays its result. The access module owns the session and knows the HTTP route. |
| Workspace | Display and navigate the map, open a section, preserve the camera | The shell consumes authorized data and invokes actions exposed by feature owners. |
| Connections | Save, verify, restore and replace a model connection | Chat consumes available model IDs. The connections module owns the encrypted profiles and runtime state. |

Deliver in order. The owner approved a Mac handoff for B01 followed by B02 while native Windows remains a required release check. Prepare later requirements and tests in parallel. If an external dependency blocks a milestone, report the gap and recommend a course of action before changing order. Keep previously completed work and record unfinished experiments separately.

### Frontend ownership and review checkpoints

The [contents](#contents) remain the only list of milestones. This review at `ebe04b9` records which parts exist and how a user action crosses boundaries. A working fragment in a later block does not change the delivery order. The product owner signs off each complete block.

| Block | Working implementation and evidence | Owner of the user interface and shared contracts | Outstanding acceptance |
| --- | --- | --- | --- |
| B01 | The Mac and Linux manager controls one project container, resource limits, disk and confirmed removal. | Native launchers prepare Docker. The manager owns project identity, addresses and lifetime. The browser consumes its local address. | Native Windows, signed release candidate and official download. |
| B02 | Start, sign-in, invitations, sessions and retry are exercised in the account scenarios. | Entry owns the unauthenticated journey. The access service owns authentication and permission checks. Language selection is one reusable control. | Verify every accepted and expired invitation against the actual public path. Decouple language placement from global header behavior. |
| B03 | Company creation, template selection, Back, restored drafts and public access are present. | The wizard owns progress and navigation. Templates own initial structure. A world supplies art. Access owns address and owner validation. | Repeat offline and public entry on the integrated release. No creation of a company goal in setup. |
| B04 | The standalone page supports named profiles, switching the orchestrator, confirmed disconnection and measured OpenCode usage. Local endpoint tests cover restart, retained chat and independent agent choices. | Connections owns identity, availability, assignment and sign-in operations. The wizard consumes optional inputs. The workspace subscriptions page owns inventory, filtering and actions. | [Management contract](#b04-management-page-contract), live provider quota and usage breakdowns, real owner and machine links, permission matrix and provider approvals. |
| B05 | One workspace host, navigation, loader and retained scene. Visual gaps remain on the schematic. | The shell is the only owner of the workspace header, brand, tabs, account menu, global version and section layout. Each world provides presentation and optional engine lifecycle. | Restore dotted background, approved zoom and round focus. Confirm a single scene across tab changes. Engine work stays with B05.2. |
| B06 | A real OpenCode terminal and chat shared a session for two local endpoints. | The agent window owns chat, terminal and inbox panels. Sessions own process lifetime and history. Connections supplies explicit model choices. | Check native provider terminals, concurrent sessions, reconnect, resize, permission loss and full visual parity. |
| B07 | A shared goal tree, planning, assignment, reporting, review and persistence exist. | The tracker owns goals. The agent window links to them. All themes consume the same tracker. Planning asks Connections for a permitted model. | Orchestrator-led first goal, dependency and failure paths, fresh evidence before acceptance. |
| B08 | Invites, department membership, personal assistants and server-side checks exist. | People owns the directory and roles. The same person, agent and department IDs feed navigation, assignments and visibility. | Full People screen, positive and negative authorization cases and revocation. |
| B09 | Persistent mail, per-agent inbox and task notifications exist. | Communications owns delivery and receipts. The inbox is a panel of the agent window. A transport may notify an agent without injecting terminal input. | Exclusive claims, one wakeup per batch, offline recovery, no routine escalation and measured overhead. |
| B10 | Manual goal result review is present. | Execution evidence belongs to a run linked to a tracker goal. Reviews use the same goal IDs and history. | Repeatable pipelines, failure, cancellation, retry and human sign-off. |
| B11 | No complete user journey accepted. | Files and tools supply authorized references to chat, runs and goals. One credential vault supplies scoped access. | Attachment, denial, retention, cleanup and recovery. |
| B12 | Current machine and local service are available. | Machines owns enrollment and host status. One selected server owns the company. Local work stays available when isolated. | Host choice, separation, offline status, rejoin and no split ownership. |
| B13 | Settings exposes language, personal assistant and access controls. | Preferences owns settings views. Shell owns navigation. Shared controls receive their context from callers. | Remaining preferences, budgets, diagnostics and version controls. |
| B14 | Project disk tests exist. No full backup drill accepted. | Operations coordinates a consistent export and restore using the module owners' contracts. | Restore to an empty isolated host, compare records, check keys and rehearse rollback. |
| B15 | Pending owner approval. | Release operations owns cutover. Earlier checkpoints remain isolated from real company data. | Native release gates, approved dry run, deliberate migration, real task, rollback and explicit cutover. |

**Feature delivery loop.** The lead owns the architecture, exact reference, acceptance examples, failure probes, integration review and release decision. Qwen owns the production implementation, its regression tests and subsequent corrections. The lead sends each finding back with a reproducer. The independent acceptance suite stays outside the worker's writable paths. An interface question is resolved in the owning module before more features rely on it.

1. Trace the user action from its entry point to the single owner of the write. Document the caller, read model, allowed files, reusable components and forbidden dependencies.
2. Capture a failing example before dispatch. Supply desktop and mobile references for a screen, including loading, empty, populated and failed states. Specify what the user can see after navigating away and returning.
3. Qwen implements one behavior in an isolated checkout. A failed prerequisite stops dependent work. Queue independent work within the same block. Do not accept missing test coverage as a pass.
4. The lead checks the diff against the dependency graph, unauthorized access, cancellation, duplicate requests, persistent state, styling and performance. Reproduce the result on the combined tree. A copied header, page reparenting, selector collisions and an extra source of truth fail the review even if the endpoint works.
5. Record the revision, checks and gaps. Hand off only a reproducible build. Keep the user's current preview intact during further work.

### B04 management page contract

**Reference and defect.** Use the owner's populated Cyberpunk screenshot and the original `apps/web/src/screens/Subscriptions.tsx`, `SortTable`, `TableTools`, marks, limits, tokens and theme rules. At `ebe04b9`, `ui/picker.js` moved the entire fifth step into `#company-sheet`. Tests exercised the form and the resulting assignment, leaving the page hierarchy and the complete reference unchecked. The earlier five-column table draft is rejected.

| Order | Deliverable for Qwen | Independent acceptance |
| --- | --- | --- |
| 1 | Separate the two page owners. The wizard keeps step five, its draft, Back, Skip and Start. Extract connection controls with a narrow public interface for configuring a host, mode, language, selected ID, completion and disposal. | The fifth step never leaves the wizard. A subscriptions visit contains no wizard heading, step form, progress, Back, Skip, Start or Open company. One active instance of each control. No stale input or duplicate listeners after ten switches. |
| 2 | Provide the local owner's read model for account IDs, display names, machine, scope, state, quota, usage and assigned agents. Use the same readiness logic as setup. | No cross-owner disclosure or invented metrics. Two accounts from one provider survive restart. Unavailable readings remain unknown. An assignment preview never creates chat rooms. |
| 3 | Render one full-width subscriptions page under the existing workspace shell. Use the approved heading and description, Connect a subscription and Connect an API. Keep local models available with the API action. | No second header, navigation, logo, account menu, version or scene. No map in the page background. The same map instance, camera and chat return on exit. No overlay or wizard card as page root. |
| 4 | Restore the original search, counted filters, result count, status sort, expandable details and all nine columns in order. Subscription, owner, status, serves, machines, five hours, seven days, tokens over 30 days and agents. | Compare at 1512 by 706 CSS pixels, desktop and phone widths, English and Russian. Validate filtering, long values, keyboard operation, reset times, offline and empty states. Test fixtures stay in isolated tests. |
| 5 | Route add, verify, replace, disconnect and agent selection through the existing connections operations. Reuse inputs with different composition in setup and management. | Confirm sign-in cancellation, failed replacement, stale disconnection, blocked quota, retry, restart and never switching billing without explicit choice. Repeat on real supported providers. |
| 6 | Finish the module review. | Integration, typed lint, race and architecture tests, visual comparison, Lighthouse, cleanup and one owner test build. Record independent review separately from the worker's self-check. |

**Shared component rule.** Share a control or a behavior through an explicit interface. The caller chooses arrangement, labels and enabled actions. A page owns its own layout, navigation and lifetime. A control cannot move a different page, create application navigation or depend on a particular game renderer. Header state and rendering have one shell owner. The standalone first-run brand is shown only before entering the workspace.

## Module acceptance

[Checks and evidence](../../../v2/launch/REVIEW.md) · [Installer details](#b01-install-or-reopen-hornhoof) · [Sign-in details](#b02-get-started)

✓ verified in the stated environment · ◐ work or verification remains · ☐ waiting for a test.

| Module | What the user can do | Technical check | Owner test |
| --- | --- | --- | --- |
| B01 | Install or reopen Hornhoof | ✓ Mac package and recovery checks, plus isolated Linux recovery cases. Native Windows and verification of the final official download remain release gates. | Ready on Mac |
| B01 | Type a company name or select a project and set resource limits | ✓ Newest-first table and refreshed project numbers after each action | Ready on Mac |
| B01 | Start, stop, restart, update or delete one of two projects | ✓ Two running projects survived terminal closure. Restart, resource changes, cancellation and deletion passed. | Ready on Mac |
| B02 | Choose a language and return to a draft or an existing company | ✓ Phone and desktop, keyboard, retry and refresh | Ready on Mac |
| B02 | Enter a company address or invitation link | ✓ Destination checks and a local HTTPS company | Ready on Mac |
| B02 | Retry an invitation, see the assigned department and sign back in | ✓ Temporary refusal, failed disk write, membership, permissions and logout | Ready on Mac |
| B02 | Use an invitation on another device | ✓ External HTTPS from a second Mac, link release, plus a separate expiry and reissue check | Ready on Mac |
| B02 | Recover when sign-out fails from the workspace header | ◐ Current access feature. Check failure and retry from the account menu. | Ready on Mac |
| B03 | Choose Cyberpunk and a starting team | ✓ Preview-only worlds stay disabled. One preview follows the selected template. | Ready on Mac |
| B03 | Edit the prefilled company name and continue a draft | ✓ Up to 80 Unicode code points. Share choice, address and template survive a reload. Credentials stay outside browser storage. | Ready on Mac |
| B03 | Start locally or publish a company link | ✓ One creation after retry. Public and local paths, failed publication and access from a second machine verified. | Ready on Mac |
| B04.3 | Switch the orchestrator from a subscription row and review consumption | ◐ Local endpoints with OpenCode, terminal input, retained history, recovery and isolation verified. [Evidence](../../../v2/launch/REVIEW.md#assignment-and-usage-review-12-december-2026). Other provider and sharing journeys remain open. | In review |
| B05.1 | Restore the approved Cyberpunk map on entry and when opening chat | ☐ Reproduced missing dots, excessive initial zoom and rectangular focus. [Acceptance cases](#b05-workspace-details) | ☐ |

A module is **ready for owner testing** when its full agreed journey passes on an identified candidate and the owner has a working entry point. At that point send a separate handoff in the project conversation with the module, revision, verified link or command, prerequisites, short steps, expected results and cleanup. Record the owner's outcome separately. Keep independent work moving while the owner tests. A worker task or individual green row never triggers a module completion notice.

## How one block is delivered

A block groups related user outcomes. **One vertical slice is the unit of acceptance.** Give it one observable action, its result, the data owner, the failure and recovery path and an independent scenario that demonstrates the result. Change only the layers the action needs. Keep contracts in their owning modules and reuse the existing UI, storage and adapters. Preserve the approved Cyberpunk layout. Additional renderers use the same contracts.

A file edit, helper, schema change or worker task is an implementation step. Several such steps can serve the same slice. A worker's green check moves a change to review. Acceptance requires reviewing responsibilities and dependencies, exercising the combined revision through the real entry point and checking the failure path. Record simulated services and missing checks. Keep the slice open if an essential part of that journey is unverified.

| Slice | What the user can prove | Boundary to check |
| --- | --- | --- |
| B02.4 Join after a failed attempt | A temporary refusal or a failed disk write leaves the invitation usable. A retry creates membership and the session together. | Guest entry, department access and the project disk. Verify one committed membership, the assigned department and logout. |
| B03.3 Recover creation | After the server saves a company but the response is lost, retry once and open the same company ID. | Wizard, company handler and project disk. Compare IDs in the Docker browser test. |
| B04.1 Keep a connection | Connect a model once, restart the project from the manager and use the same model without entering the key again. | Form, provider check, encrypted profile, machine key and active runtime. Confirm a reply after restart. |
| B04.1 Replace a connection | Enter a replacement that fails validation and use the previously working model again. | The provider check precedes replacement. Verify the old profile and runtime survive restart. |
| B04.2 Recover a stalled check | A stalled connection check releases the controls. Correct the settings and retry once. | One deadline per request, no automatic write replay, explicit success or failure on the same screen. |
| B04.3 Switch the orchestrator | Expand a ready profile and select it. Wait for the confirmed assignment, send a message and restart. | One explicit assignment request. A delayed confirmation keeps the action locked. Retry after conflict. Verify the next response, terminal and planner, retained history, the other agent's choice and both accounts' totals. |
| B04.3 Check consumption | Open Subscriptions & API twice and see the measured usage for each profile. | The native session owns the readings. Count each recorded turn once in its session. A broken archive makes that profile unavailable. Repeat across a checkpoint, a time boundary, a clock change and a restart. Check cold and warm reads without retaining message bodies. |

1. The owner describes a user outcome or corrects one product decision. The lead writes the goal, constraints, approved reference, data owner, failure cases and acceptance examples.
2. The lead turns one reviewable part of that block into a short, pinned task plan. A task such as `B04_READY` belongs to B04. Plans for a particular run are derived from this table and expire with their source revision.
3. The local developer edits only the named files in an isolated copy. A separate runner verifies the result. A reviewer checks the diff, unexpected behavior, design, data isolation and a clean restart. See the [review checklist](../../../v2/launch/REVIEW.md).
4. The lead reviews each completed batch, tests its integration against the actual shared revision and dispatches the next prepared batch in the active milestone. Technical review belongs to the lead. The owner can inspect the result at any time. Escalate a product ambiguity with a recommendation and keep independent work moving. Ask the owner before public cutover or live data migration.

### Delivery and recovery

Each handoff names a block, pinned source commit, failing test, file owner, allowed paths, dependencies, unchanged behavior, observable result and verification commands. Keep the tests and environment under reviewer control. Prepare generated inputs with the trusted build before handing a snapshot to a worker. The worker receives no customer data, production credentials or publishing rights.

- Verify a failing example on the starting revision. Keep changes in a disposable worktree. Reapply to the current integration head and rerun earlier checks that cover shared files and contracts. A clean merge alone cannot establish compatibility.
- Give a failed attempt its test output and usable partial diff. Treat no diff, tool failure, timeout and failed assertion separately. On repeated failure, keep the last passing revision and split the task along a contract. Prove the original acceptance checks on the combined result. Retain failed runs in the timing record.
- Before dispatch compare all writable paths with the union of protected files and read-only context for the batch. Resolve overlaps in the plan. Pass a shared signature to the dependent task or pin the reviewed result in the next batch. Preserve file protection. Run independent work during validation and return a failed check with the smallest reproducible case.
- For each resource record what creates it, its owner, its limit, when it is released and how to detect retention. Reject stale state after a successful write, automatic paid work on a read, caches shared between companies and unexplained growth across repeated visits. Compare cold and repeated work separately. The [checklist](../../../v2/launch/REVIEW.md) applies to the assembled revision.
- In the local pilot the runner retries individual tasks. The lead prepares a smaller handoff when the runner cannot progress. A blocked prerequisite holds dependent work. Prepare the next specification in parallel. Stop at the exact review commit before accepting a product change or publishing it.
- Report source and candidate revisions, attempts, wall time including retries, generated tokens, successful checks, missing checks, cleanup and a short user test. Keep throughput and accepted work per hour separate.

### Local development queue

The lead sends a complete outcome, the product objective, the reference, permissions, read and write owners, failure cases and protected checks. Qwen writes application code and regressions. Keep one generation stream on the 48 GiB host. Permit two background check workers in isolated Git worktrees. Attach dependencies only to real prerequisites. A disjoint ready action can start during verification. Return failures with their diagnostics, retry up to five times per task and preserve the last useful diff for a smaller follow-up. Do not turn a failed path into a successful review. Recheck a candidate after integration against a newer base. A completed batch is a review artifact. A human or lead review of the combined build precedes acceptance.

The original dispatcher serialized checks and waited at each small batch. On the revised pilot a native usage check ran at 35.2 to 47.1 seconds and generation for the next owner action began at 35.4 seconds. A second run retried a failed usage candidate after dispatching the next action. Measure generated tokens, elapsed generation, idle time and accepted outcomes independently. A finite prepared backlog, shared-file dependency or final gate can still leave the model idle; identify the reason and prepare the next independent slice in advance.

### Reproducible checks

Run from the repository root with the locked dependencies and the referenced world assets. Use an isolated Docker engine for the release checks. Keep the generated release and reports outside source control.

1. Run `bash v2/launch/verify.sh source` to prepare the catalogue and artwork, run the Node tests, test all launch packages with Go's race detector and run Go vet.
2. Build the reviewed tree once with `python3 -B v2/launch/build.py "$OUT"` into a new directory. Verify the native manager and image SHA-256 against its installer. Load the matching image on the QA engine. Use absolute paths for `HORNHOOF_TEST_RELEASE_DIR` and `HORNHOOF_TEST_MANAGER`. Set `HORNHOOF_IMAGE_PINS` from that installer and `HORNHOOF_TEST_IMAGE` to the local release tag. Keep provider credentials outside this run.
3. Run `bash v2/launch/verify.sh candidate`. It checks the installer, runs the browser suite in Chromium, Firefox and WebKit at 390 and 1280 pixels, and exercises the native manager against Docker. Inspect failed screenshots in `.metrics/launch-browser`. Record host OS, actual daemon architecture, both locales, readiness after restart and Docker inventory before and after. Count skipped platform or live account cases separately.
4. Run the [Lighthouse checks](#migration-and-quality-gates) for changed screens and inspect their layout. Run `npm run -s check:author -- --sha "$CANDIDATE" --base "$BASE"` on the actual commits. Investigate any missing test mappings. Repository release CI, native platform tests, user acceptance and migration approval are separate gates.

## B01. Install or reopen Hornhoof

**Owner and boundary.** The platform scripts prepare Docker and choose the verified native executable. The single [manager](../../../v2/launch/manager/menu.go) owns projects, resource limits and lifecycle. It prints English prompts. A successful run leaves the project running after the terminal exits.

| Slice | User action and acceptance | Negative case and proof |
| --- | --- | --- |
| B01.1 | Run the official command from a clean macOS, Linux or Windows host. Identify the OS and CPU, handle missing Docker and wait for the daemon. The user needs no Node installation. | Test an interrupted download, wrong digest, unavailable daemon, cancelled setup and safe retry. Record native evidence separately from shell target selection and cross-builds. |
| B01.2 | Type a company name directly or select an existing number. Press Enter for 50%, choose 1/2/3 or 50/75/100 with optional percent on the actual percentages. Accept the default 20 GiB disk or enter 1 to 4096 GiB. | Reject partial lines, stray percent signs, out-of-range numbers and invalid sizes before changing state. Check CRLF, non-Latin names and two projects in manager tests. |
| B01.3 | Inspect the actual container limits, per-project disk and loopback URL. Open once healthy. Keep the address usable on a headless host. | On an occupied port or volume, protect the original owner. Exercise first-disk rollback and disk recovery. Test separate 20 and 40 GiB projects under the three resource profiles. |
| B01.4 | Reopen, stop, start, restart, change limits and update. Confirm the same company and port after restart. Delete only after typing the exact project name. | Blank input, wrong name and truncated confirmation preserve data. Keep the second project running. Verify legacy volume retention and compare the Docker inventory after cleanup. |

**Interactive menu.** Launching the interactive manager keeps the menu available after an action. Refresh the list before each choice, support Q and terminal closure without stopping projects, and keep explicit commands single-use. Order the combined list by the project disk creation date, newest first. Fall back to container creation when the original disk date is unavailable. Show a compact English table. Confirm the displayed index always targets that project.

**Mac handoff, 12 December.** Run `~/Downloads/Hornhoof-B01/Hornhoof.command` on the review Mac. The review bundle uses manager `15eda87d6439cf08` and the latest verified image listed in the [review record](../../../v2/launch/REVIEW.md) with local hash checks. The public installer still serves an earlier build. Create a new disposable project, choose 75% and the 20 GiB default, verify Get Started, reopen the menu and test stop, start and restart. Cancel one deletion with Enter, then confirm with the exact project name. The owner's personal result is pending. [Platform evidence](#terminal-review) records the outstanding Windows check.

## B02. Get started

**Owner and boundary.** The [setup router](../../../v2/launch/ui/picker.js) owns local navigation. The destination company owns authentication and consumes invitations. The local entry screen handles an address only. Creating a company continues in B03. One shared interface supports all worlds.

| Slice | User action and acceptance | Negative case and proof |
| --- | --- | --- |
| B02.1 | A new project opens in English. The language menu works with touch and keyboard. Escape restores focus. Persist an explicit selection across reloads. | At phone and desktop widths verify focus, readable labels, no clipping and five-step progress only during setup. An unavailable company read offers retry without creating a duplicate. |
| B02.2 | Choose Create and return to the first screen. Preserve the draft. Opening a completed project goes to its workspace. | Open a later step without its prerequisites. Keep the user at the first missing field. After a stalled read, Retry must recover the saved name. A stalled login must unlock the form and send no automatic second credential request. A refresh or second tab must never create another company. |
| B02.3 | Sign in by company address or follow a valid invitation. Verify the destination URL and an unchanged local project. | Block unsupported schemes, embedded credentials, self-links and invalid invitation paths. Use a test destination for navigation. Test the real guest handler separately. |
| B02.4 | Accept an email-bound invitation once. See only the granted department and personal assistants. Sign out and require a fresh session. | Check wrong email, expiry, reuse, origin mismatch, another member in the same department, unauthorized agent access and session revocation. Verify a failed request leaves valid access intact. |

**Owner check.** Change the language and reload. Try Create and Back. Follow an invitation on a second device, verify the granted department, then sign out. A simulated destination cannot establish that an external route works.

The same Mac package supports B02. Use a fresh disposable project so the wizard opens from the beginning. A previously running container keeps its installed image until its owner explicitly updates it. Sign-out appears for a remote participant with a personal session. The local project owner has no remote session to close.

## B03. Set up a company

- **B03.1** Select the approved Cyberpunk world. Preview-only cards remain disabled. Returning to this step preserves the selection. Loading the picker must not start an optional game engine.
- **B03.2** Prefill the company name from the manager. Reject whitespace and invalid lengths. Public access is opt-in. Validate the address and owner credentials separately and preserve the local company if publishing fails. Keep passwords out of the draft. While a check is pending, prevent a duplicate submission. If the address or name changes, sharing is turned off or the user goes Back, discard the old response.
- **B03.3** Display one template preview, localized explanation and department counts from the same catalogue. Test every template, Back, reload, concurrent creation and optional provider setup. Create one company with no placeholder goal. When the creation response is lost, allow manual retry and reopen the existing company by ID. The first goal belongs to B07.

**Owner check.** Use the same Mac launcher and create a fresh review project. Confirm the name carried over from the terminal. Pick Cyberpunk, edit the name, enable sharing with a test address, choose Startup and reload before pressing Start. The wizard should request the owner credentials again, with the same address and team template. Turn off sharing and finish locally. The map should open once, with no public link. Remove only the disposable project by exact name.

## B04. Connection readiness

The wizard and workspace use the same provider catalogue. The profile store owns saved credentials, the runtime owns current availability, and the UI derives one status for both views.

| Case | Required result | Evidence |
| --- | --- | --- |
| Skip, Back, or switch providers | The company opens without billing or sign-in. An old response cannot change the newly selected card. | Test both surfaces at phone and desktop widths with a failed catalogue request. |
| Device setup | Starting, reading or cancelling a device login must have a bounded request lifetime. Preserve the independent provider session expiry. Allow an explicit retry. | Simulate each stalled request and a successful retry. Retain provider-specific live verification as a separate check. |
| Local model and API | Follow the default endpoint when switching protocols. Preserve a custom endpoint even when its prefix matches a default. A stalled check releases the form after the server's 90-second budget. | Test both protocol directions, an edited address, cancellation and exactly one write per submission. |
| Connection recovery | A weekly limit retains the account. Reopening an encrypted model restores chat availability. One damaged profile leaves others visible. | Exercise restart, malformed record, interrupted replacement, expired verification and instance changes. Never put credentials in a report. |
| Management | Only authorized users see their connection controls. Closing the sheet returns to the same conversation, map and camera. | Match the approved Cyberpunk reference, verify both locales and repeat after restart. |

- **B04.1** Save and verify an account. Record the actual quota window and reset time. Keep a working account during a failed replacement. Recover device sign-in after interrupted verification.
- **B04.2** Distinguish a saved login, a connection ready for chat, a pending verification, a confirmed quota and a model awaiting manager restore. One damaged record should leave other valid providers visible. Test mixed accounts and a cold restart.
- **B04.3** Apply the approved subscriptions management layout, account controls, usage and permissions. Share the same status rules with the optional setup step. B06 owns the native terminal operation behind those statuses.

### Feature inventory for subscriptions

The visual baseline is the original Subscriptions & API screen. Every displayed fact and action needs an owner, a way to retrieve or change it, and a failure case. A fixture proves rendering only. Record a live result separately. The main page has no setup navigation and no additional workspace header. User-approved refinements may adjust alignment and motion without changing the visual system.

| User decision | Source, write owner and proof required |
| --- | --- |
| Find the right connection | Connections supplies the stable ID, provider, account name and payment type. Preserve two identically typed accounts. Search names, owners, agents and hosts. Check filter counts, clear, sorting, keyboard operation, narrow rows and expanded state after refresh. |
| Know who owns and may use it | Identity supplies the authenticated owner. Permissions supplies company, department, team or listed access. Prevent an unauthorized read or change on the server. Never infer ownership from the viewer or assume that a shared credential can be exported. |
| Know the state | Separate connected, model available, connecting, expired, quota-limited, unreadable and offline. Show the action appropriate to the specific failure, keep the previous working connection and never expose credentials. |
| See and change machines | Machines supplies eligible IDs, permission and last contact. Connections owns the link to a specific account. List linked hosts with their real status, attach an authorized machine, recheck it, release it and recover after disconnect. Respect provider limits on concurrent hosts. Keep the company server choice independent. A local hostname alone is partial evidence. |
| Understand capacity | Provider adapters own the five-hour, seven-day and model-specific windows and reset timestamps. Distinguish unavailable, not offered and measured zero. Test an expired window, stale reading, partial telemetry, a failed probe and a genuine limit. Do not infer provider plan percentages from local token counts. |
| See usage | Session records supply measured usage, normalized once by the adapter. Review the rolling 30-day total, daily details, model breakdown and handling of missing data. Deduplicate native message IDs and verify date boundaries, restart, reassignment, overflow and cache accounting. No second ledger of chat content. |
| See the people and agents affected | Directory and agent choices supply the count and expandable list, with the orchestrator marked once. Preserve identity for an unavailable account, distinguish an unknown count from no agents, and recheck before removing access. Do not spawn agents on read. |
| Switch the orchestrator | The detail card invokes the same per-agent operation as the chat selector. Confirm the account belongs to the allowed scope, host and runtime. Reject an inactive target, show the pending state, prevent double writes, handle stale data, then update the table, conversation, terminal and planner. Prove restart, old history retention and no silent fallback. |
| Connect, test and manage | Offer a subscription and an API action. Local models belong with endpoint setup. Verify, reauthenticate or replace one named account. Respect admission limits, avoid a second device flow and allow recovery without repeating successful steps. Use a fresh preview before disconnect. Distinguish disconnecting a credential from deleting a saved profile or cancelling a paid plan. |
| Set a budget or fallback | Review the original budget, concurrent turn limit, fallback order, access and usage controls individually with the owner. Enforce policy server-side first. Any change in payer, machine or model requires explicit authority. Preserve work and explain unavailability when the chosen resources are exhausted. |

The reference page, the empty local state, a partially populated state, a provider outage, two accounts of one provider, multiple owners and hosts, and a dense mobile list are separate review cases. A visual match cannot close a missing business capability.

### Multiple connections and agent choice

**Owner decision.** Keep every named connection. A project can hold two Claude accounts, two local models and several API endpoints at the same time. Users pick one connection per agent. Adding a connection, replacing credentials on an existing connection and switching an agent are distinct actions.

| User journey | Acceptance |
| --- | --- |
| Add a second connection | Preserve the first one, the old profile path and any prior agent choices. Each new connection gets a stable opaque ID and its own name. A duplicate label should offer correction without replacing credentials. |
| Reopen a project | Preserve every ID, label and assignment. The catalogue owns non-secret identity, the vault owns credentials, and the runtime reports readiness. A failed write changes neither the previous file nor the visible list. |
| Pick a connection for one agent | Select a different connection for two agents, switch tabs and restart. Verify independent chat replies, session history, tracker routing and the corresponding terminal. Never silently switch a pinned agent to another account. |
| Change or remove | Target one connection by ID, including two accounts with the same provider. Confirm removal with the affected agent list. Cancel leaves everything intact. On failure retain the old connection. Removing an assignment cannot delete a sibling or its history. |
| Control access | Use the existing project owner checks. A viewer may use only authorized agents. Never return keys, sign-in files or private configuration to the browser. |

**Verified on the Mac candidate, 12 December.** The local owner can add a separate named profile from Subscriptions & API and select a ready connection in each agent card. Two local endpoints retained independent choices after restart. Chat, direct OpenCode terminal input and the planner used the chosen account. The [review record](../../../v2/launch/REVIEW.md#choosing-a-connection-per-agent-12-december-2026) distinguishes provider fixtures from live approvals. [Confirmed disconnect](../../../v2/launch/REVIEW.md#confirming-a-disconnect-12-december-2026) shows affected agents, requires a fresh review after credential or assignment changes, and retains history. The [standalone management page](../../../v2/launch/REVIEW.md#full-subscriptions-page-12-december-2026) uses the original table and a separate owner view. Real host and explicit assignment data are available. Next, verify orchestrator switching directly from the account card, token accounting, live provider readings, multi-machine ownership and permissions. Mobile performance still needs to reach the 95 target.

### Local models and task execution

**Current scope.** The setup wizard and Subscriptions & API already share the local endpoint, protocol, model ID and optional key. A disposable project preserved a working local connection when a replacement failed and used it for a streamed reply after restart. The provider in that check was a deterministic fixture. The separate Qwen4 development lab is a reference workflow. Automatic local task execution inside the product still needs the following work.

| Owner | User outcome | Acceptance and failure cases |
| --- | --- | --- |
| B04 Connections | I can test a local model, choose which enrolled machine runs it, and see whether it supports the task's tools. | Keep the same connection ID across setup, settings and assignments. Show unavailable hosts and unsupported capabilities. Keep secrets with the authorized machine. Do not silently send local work to a paid or remote model. |
| B08 People and permissions | I can name a department lead as reviewer and choose a local executor for that department or a single task. | The lead defines the outcome and acceptance checks. The executor can use only granted tools and files. A small team can work with one agent. A role on the chart does not start a process. |
| B09 Runner and Inbox | An assigned worker starts when work arrives, collects its batch, executes within the host budget and releases the task process after saving evidence. | Idle checks use no model calls. Respect memory and concurrency limits. Queue excess work. Deduplicate retries, survive a restart and resume from a durable receipt. Preserve an open human terminal and leave externally managed model servers under their owner's control. |
| B10 Tracker and review | The executor attaches the result, tests and remaining risks to the task. The reviewer accepts or returns one actionable revision. | Use deterministic checks first. In supervised mode the named lead reviews the evidence. An unchanged failure or exhausted budget produces one decision request to the responsible person. Escalate to the orchestrator only for a decision beyond that person's authority. |
| B12 Machines | I can keep using my own local model when the team server is offline. | A private task stays on its machine. A shared assignment waits for an authorized runner or explicit reassignment. Reconnection must not run it twice. |

**Acceptance example.** Give a department lead one small feature with a failing test and authorize a local worker. Force a revision, disconnect and reconnect the worker, then accept the result. The tracker must contain one assignment, one revision and one final result. The existing [inbox rules](#one-inbox-delivery-path) apply. No routine progress, receipt, completion or review message reaches the orchestrator. Repeat with many configured roles and check that unused roles make zero inference calls.

**Design rationale.** Start with one capable executor. Add parallel workers for independent outputs when measured time to acceptance warrants the extra coordination. Compare one executor, a lead with a local worker and optional parallel workers on the same tasks. Record accepted results, wall time, inference calls, memory, retries, review time and messages requiring human attention. Revisit the trade-off before implementation. See [Anthropic on agent harnesses](https://claude.dev/blog/unhobbling-agent-harnesses/) and [its multi-agent research case study](https://www.anthropic.com/research/multi-agent-research-system).

### B05-B07 handoff from the owner review

These are acceptance contracts for the next slices. Keep the ordered milestones in the contents. Qwen implements the small feature and regression tests. The lead prepares the interfaces and independent scenario, reviews a complete candidate, returns defects to Qwen and verifies the combined revision. A visual correction can refine spacing, alignment, stroke weight or legibility within the approved style. Do not fork behavior by skin.

| Feature | Single owner and reuse | Checkpoint |
| --- | --- | --- |
| B05.1a Schematic | The Cyberpunk schematic owns geometry. The original map uses a 22px dot grid under the world, drawn independently of zoom. The current solid SVG background hides it. Use the existing palette. | At 390, 1280 and 1512 pixels verify the empty, startup and large configurations. Idle dots remain visible, Fit is capped at 100%, and click and keyboard focus stay circular. The camera and world survive every section and sheet. |
| B05.1b Lower strip | The V1 map ticker shows the orchestrator's state, connection, effort and context when known and the window is closed. Active work also appears in department cards. Use the tracker read model for the current task, falling back to the last completed task with an explicit label. Keep the agent window shortcut separate from task identity. | Compare no tasks, running, completed, unavailable and unauthorized work. The title links to the correct permitted task. Show the connection state when there is no task. Never generate activity to fill an empty state. |
| B06.1a Empty conversation | The shared agent window owns the empty state. Connections supplies readiness. Until this agent has a usable connection the empty chat has one themed communication mark or portrait and one action to connect. A member without management rights gets a request-owner message. | No welcome turn, fake assistant text, goal prompt, model call or billable activity before readiness. A pending login, unavailable machine, exhausted quota or unavailable pinned account cannot start a greeting. Historical messages remain after disconnection. Verify no duplicate logo or composer over the empty state. |
| B06.1b Identity | A single portrait component receives a stable agent ID and an approved world asset descriptor. Illustration generation belongs to the asset pipeline. Store one stable variant per agent and theme. The themed connection symbol is the fallback. The chat uses the same identity as the map character, including the pharaoh. | Original Cyberpunk faces and an Egyptian portrait pack, explicit image dimensions, bounded caching and lazy requests. No identity change after tab switches, restart, localization or reconnect. A missing asset leaves the action usable. The generic window has no world-specific branches. |
| B06.2a Conversation style | Reuse the existing skill composition model after auditing its instruction order. A replaceable world skill supplies tone, terms of address and concise examples. Cyberpunk uses an original terse network-operator voice. Egypt uses a courtly register. Settings can turn flavor off, and the neutral behavior remains available. | Project task, authorization, tool access and results are invariant when the style is toggled. The selected agent and locale determine the greeting. A style has no permissions. Do not inject atmosphere text into tool output, task criteria, terminal output or stored facts. |
| B07.1 First company goal | After a usable connection and a ready world, the orchestrator asks for the goal through an actual model response once per company. A game can focus its character before opening chat. The tracker owns one canonical goal record. No second goal in the chat, wizard or browser. | The tracker mounts its regular page. When no company goal exists, a full-cover first-goal dialog offers direct creation or the same orchestrator conversation. Both paths use the same tracker write and version. Restore focus and reveal the existing tracker when the goal appears. |
| B07.2 Recovery | Persist an idempotent opening request independently of the goal, scoped to the company and orchestrator. Keep failed or interrupted attempts visible and manually retryable. The model cannot overwrite an existing goal. | Cold start, offline start, two browsers, simultaneous direct and chat submission, failed turn, reconnect and restart. At most one opening turn and one goal. Do not charge or replay on a tab change. |

The common workspace provides one navigation shell and a version mark. The connections page and tracker use that shell. A theme may supply a painter, portrait and optional style skill. It cannot bring a second task database, inbox, navigation bar or separate copy of the chat.

## B05. Workspace details

- **B05.1** Preserve the approved Cyberpunk full-screen layout, logo, menus, controls, connections and camera. Load only the selected schematic and show the opening chat once the scene is ready.
  - Compare the empty, startup and full templates with [the original map](../../../apps/web/src/screens/Map.tsx) and [its theme](../../../apps/web/src/theme.css). Restore the 22px dotted grid across the canvas, including while panning. Keep the map visible behind chat.
  - Opening and Fit must respect the original maximum scale of 1 and the available space between controls. At 1280 by 860 the empty template currently enlarges a nominal 240px hub to about 662px. Cap automatic fit, retain deliberate manual zoom, and check that the percentage label matches the rendered scale.
  - Reopen chat by clicking the visible hub and by pressing Enter or Space. A pointer click must leave no square outline. Keyboard focus must remain visible along the circle. Test at 390 and 1280 pixels in Chromium, Firefox and WebKit. Compare the visible circle with the hit target, since Firefox reported offset bounds on the outer SVG group. Exercise the actual control and verify the same conversation and camera.
- **B05.2** A selected game world can supply its 3D or isometric renderer. Reuse the existing loader, content-hash cache, camera, terrain, residents, visibility lifecycle and adaptive quality. Preserve the camera across tabs and release resources on world disposal. The baseline includes work from #1947 in the [loading and cache change](https://github.com/Invariant0x/hornhoof/commit/47a455ea55fd2ae8f995ffe8a1fffdb569c526cf), [hidden-tab lifecycle](https://github.com/Invariant0x/hornhoof/commit/8ee08af016a84e73c6fe8756207b1a53e68db42d), [terrain preparation](https://github.com/Invariant0x/hornhoof/commit/ae57707947992d7dbf8e7b68f18bf89d6e5c9fb2) and [adaptive quality](https://github.com/Invariant0x/hornhoof/commit/ec726538c24693b54ee40cc71baf55d21089f279). Check the current [adapter](../../../v2/launch/workspace/isometric.js) before porting any code. Check for further work from Tank at this point. Record the source and verify which behavior is already present. Smoke, wind, haze or birds are pack-level details to inventory when relevant.
- **B05.3** A world can visualize accepted outcomes later through the same permission-filtered data. For now Cyberpunk is the design reference. Theme tokens and assets supply visual differences for shared pages. Verify that ordinary pages never import the game engine, that a game scene loads once, and that returning to it retains the same canvas and zoom. Measure cold and warm loads separately before optimizing a renderer.

## B06. Agent chat and terminal

**One agent window for every provider and world.** A click or tap on an authorized agent in Cyberpunk or on its character in a 3D or isometric world opens that agent's chat. Terminal expands the live console of the same session. Preserve the approved window, controls, Inbox placement, keyboard and resize behavior. The world supplies an agent ID. The shared workspace opens the window, the access service checks the viewer and the session manager owns the running process. An agent's identity, conversation and permissions survive a change of presentation.

| Slice | User action | Required proof |
| --- | --- | --- |
| B06.1 Select | Open two different agents from the map or a pair of characters. Switch between them. | The correct title, history and model follow each stable ID. Unknown, decorative and unauthorized characters never open another agent. The active world retains its camera and canvas. |
| B06.2 Chat | Send an instruction, view another section and return while the reply is still arriving. | One submission, current reply, preserved draft and no background polling from a disposed view. Late acknowledgments cannot replace newer history. |
| B06.3 Terminal | Expand the console, type directly, resize, minimize, reopen and return to chat. | Compare against the attached CLI in the same session. Check colors, cursor, interactive prompts, input, scrolling and reconnect. Terminal output is a live PTY stream. Chat projects the same conversation. No second agent process, synthetic console or duplicate turn. |
| B06.4 Recover | Disconnect and reconnect the browser, then test a genuine process exit and a host restart separately. | Reattach to a still-running session. If it ended, show that state and resume only with supported session data. Restore the same authorized agent and conversation without replaying a completed instruction. |

Use the provider's native interactive client where available, including Claude Code and Codex. For local models and API endpoints without a suitable CLI, use OpenCode with the selected connection. A local model on an enrolled host must be operable from the same browser window as a subscription. Provider adapters own the differences. A model without a connected terminal shows an explicit unavailable state. Background mail stays in the inbox. Only the user's direct input is typed into the console.

**Acceptance matrix.** Run the same round trip for an authorized Claude Code session, a Codex session, an API endpoint and a local model, and record each provider separately. Test narrow and wide screens, both languages, map and game selection, switching agents, stale replies, failed sign-in, revoked permission and a reconnect. Keep the existing restrictions on remote terminal access until explicitly authorized session isolation has been verified. Current evidence covers OpenCode with a local test provider. Native CLI parity and general selection of characters beyond the ruler are still open.

### Goal interview and optional voice

B07 owns a reusable **goal interview** skill, invoked through the orchestrator. Its purpose is to discover what matters and help a person choose a meaningful outcome. The trigger is an authorized first conversation with a ready model, or an explicit request for help refining a goal. Use the existing tracker planner only after the owner agrees on an outcome. Review the old role and skill composition in `templates/skills` before adding new instructions. The optional voice skill only changes presentation. The task skill owns clarification, neither skill grants tools, spends an extra budget or changes the goal on its own.

1. Ask one short, relevant question at a time. Start with what the person wants to change, build or experience. If unsure, offer a few directions based on what they have said and an easy way to describe their own. Do not turn the first visit into a mandatory questionnaire.
2. Distinguish a single errand, a first milestone and an ambition that can support a sustained project. Suggest a larger outcome when appropriate, explain why, and let the owner keep the modest task. A home user may simply want the errand. Avoid arbitrary financial minimums or pressure.
3. Establish who benefits, the observable result, starting point, target, evidence, time horizon, available people, skills, authorized resources and constraints. Ask only for missing details that change the plan. State assumptions and unresolved risks. Do not promise results.
4. Show one concise draft with a success criterion, relevant constraints and a candidate first milestone. Invite correction or approval. Preserve the draft in the conversation. Do not create a tracker goal, spend on another agent or dispatch work before confirmation.
5. On acceptance use the same authorized and versioned root creation as the tracker. Resolve concurrent creation to the existing root. Propose subgoals with observable criteria through the planning specialist. Apply a reviewed plan once. Show progress in the common tracker and active world.

**Acceptance conversations.** For “buy bread”, ask whether this is a quick errand or part of a larger aim such as organizing household shopping. For “earn 1,000 rubles”, ask whether that is a first sale or the full objective and what the person could offer. Suggest a sustainable result only if it fits. For “I have no idea”, ask what would be different in a good month. A precise outcome should go directly to a short confirmation. Test refusal, correction, staying small, another language, style disabled, quota loss, failed generation, two tabs, restart and a goal created through the direct form mid-interview.

**Voice examples for review.** Cyberpunk can ask “What's the mission, and what will tell us it worked?” An Egyptian guide can ask “My sovereign, what should our people achieve, and how shall we recognize success?” With flavor off, ask plainly. These are examples for evaluating model behavior. Never display them as a substitute for an assistant response.

### Motion belongs to each frontend feature

Every visible slice defines resting, entering, active, interrupted, exiting and reduced-motion behavior. The component publishes one interaction lifecycle. A theme may supply timings, surfaces, particles and effects through shared presentation hooks. Keep one keyboard path, focus target, data request and visible result. No theme-specific forks of the underlying workflow.

- B03 world selection can disperse and reassemble small particles around the selected elements.
- B04 rows and detail panels expand from their selected position. Preserve scroll, filters and focus. Align labels and thin dividers during the transition.
- B05 keeps the canvas mounted behind pages, animates intentional camera moves and uses the selected world mark and a real loading bar. Avoid full-world reloads on section changes.
- B06 assembles Cyberpunk plates along existing guide lines. A papyrus skin unrolls the chat between its two edges. The portrait can respond subtly when the speaker changes. Preserve terminal size and selection.
- B07 reveals the first-goal dialog over the existing tracker, then reveals the accepted goal in place. Later goal and milestone effects follow real accepted events only.

The lead verifies phone and desktop recordings, repeated clicks, Back during an effect, keyboard input, slow assets, hidden tabs, no layout jump and reduced motion. Compare frame times, peak memory, retained DOM nodes, active listeners, timers and network requests before and after repeated entry. Dispose subscriptions and temporary surfaces on close, preserve the intended scene and session, cancel stale work and keep controls usable when animation is unavailable.

## Shared acceptance rules

- B01 through B03 cover the public entry points, including clean install, a temporary network failure, a returning project, accessibility, the language menu and a login or invitation from another device. The English terminal and the localized browser share one setup path.
- B04 through B07 share one connection catalogue, one real conversation per agent and provider, and one company goal record. Reopen the workspace, switch tabs and languages, and verify the same records and camera.
- B08 through B11 exercise a real handoff with two users in different departments. Check private access, disconnected delivery, retries, revision history and a retrievable result. Inspect owner attention and time to acceptance.
- B12 through B15 exercise a disconnected user, a lost route and a restored company. Establish the last accepted work included in the backup. Restart the retired source and confirm that only the designated server accepts new writes.
- Every block uses the [approved visual reference](../../style-book.md). Present one visible change at a time on desktop and phone. A theme changes appearance through tokens and approved assets. Keep navigation, access controls, actions and data consistent.

### Async callback review by journey

The launch TypeScript check is part of the source gate. A separate run of the repository's type-aware ESLint rules on the workspace initially found 14 promise callbacks where the caller expects no return value. Review ownership and failure handling when exercising these paths. Avoid suppressing the warnings without handling rejection and cancellation.

- **B02** Sign-out now has a synchronous menu handler and a tested access operation. The navigation file passes the type-aware lint rules. The remaining 13 sites are in B06 and B07.
- **B06** Switch, close and reopen chat during a slow read. Verify only the active conversation updates and stops polling after disposal (five sites).
- **B07** Exercise tracker forms, actions and refresh during errors and navigation. Preserve drafts and prevent duplicate submissions (eight sites).

## Release evidence

Baseline work establishes the platform matrix, active integrations, performance and restore targets. A feature block can reach review independently. A production transition requires an isolated pilot, a rehearsed restore, a rollback plan accounting for acknowledged writes, then one controlled switch per company. Keep the legacy environment available until dependencies and retention are reconciled. Use the technical references below when detailing a block.

## What already exists

| Material | Status and use |
| --- | --- |
| [Refactoring after the GPT-6.2 audits](https://github.com/Invariant0x/hornhoof/blob/871b3e55b2a375feda67ae4f81d739b9c13b12a6/docs/superpowers/specs/2026-11-18-refactor-after-audit.md), [Astra audit](https://github.com/Invariant0x/hornhoof/blob/871b3e55b2a375feda67ae4f81d739b9c13b12a6/docs/audits/2026-11-17-gpt-6.2-astra.md), [Sol audit](https://github.com/Invariant0x/hornhoof/blob/871b3e55b2a375feda67ae4f81d739b9c13b12a6/docs/audits/2026-11-17-gpt-6.2-sol.md) | The plan covers eight improvements to 0.32.0, including server and node dependencies, task vocabulary, the updater, and test latency. It is a source of failure cases and design constraints. Verify each finding against 0.47.1 before making it a new task. |
| [Release source inventory](../../architecture/module-map.md), [server import boundaries](../../architecture/server-import-boundaries.md), [0.47.1 changelog](../../../CHANGELOG.md) | The checked-in inventory is a 0.32.1 snapshot. The current inventory was regenerated from 0.47.1 against the Git tree. The current release adds divisions, project managers, and map lines for pipelines. Include current handoffs and permissions in the compatibility study. |
| [Tasks and turns](../../../guide/tasks-and-turns.md), [development echelons](2026-11-08-unified-development-echelons.md), [test harness](../../test-harness.md), [machines and plans](../../../guide/machines-and-plans.md) | Implemented behavior and prior delivery plans. Turnkey work already exists alongside staged routes. Use both for the speed comparison. The product test harness has its own execution and evidence contracts. |
| [Public link](../../../guide/public-link.md), [backups](../../../guide/backups.md), [updates](../../../guide/updates.md) | Current operational contracts. The public link, a tested restore, and recovery after a faulty release need explicit coverage in the new design. |
| [Cyberpunk theme](../../hornhoof-themes.md), [style book](../../style-book.md), [Egypt art order](../../../game-art/ORDER-egypt-v1.md), [world art contract](../../../apps/web/src/world/ARTIST_CONTRACT.md), [Egypt art catalog](../../../apps/web/src/world-packs/egypt/ART.md) | Cyberpunk has an approved visual language and a live map. Egypt has a built-in isometric renderer, layout persistence, game behavior and rewards, browser tests, and an art pipeline. The art order identifies an accepted pilot asset and further batches. Verify production art coverage and access to the licensed external assets during B05.2. |

The current product includes browser UI, an HTTP app and a front proxy, a keeper with lease, peer and replica logic, PostgreSQL, runner nodes, a shell updater, and a shared protocol. The source includes 709 tracked server files, 341 web files, 157 node files, and 39 protocol files under their respective `src/` trees at the baseline. These are file counts, including assets. Source paths for the main responsibilities are [Compose](../../../compose.yaml), [app composition](../../../apps/server/src/app.ts), [keeper](../../../apps/server/src/modules/keeper/keeper.ts), [agent runners](../../../apps/node/src/providers), [updater](../../../apps/updater), and [protocol](../../../packages/protocol).

The December 10 incident exercised two separate failure paths. The public links lost their tunnels. Hornhoof Team also had PostgreSQL statements stalled on a stopped synchronous replica stream. Recovery required the original server to reclaim the public route, then reconnect its replica. Turn that sequence into a staging test for the new system.

### Credential ownership

The original company vault owns website sign-ins and TOTP secrets. Subscription API keys in the original server live in subscription records. Both use the server's encryption module. The first-launch rewrite currently keeps one encrypted profile per connection on the project disk. Its machine key stays in the owner's project configuration. Backing up a usable connection requires both. The future company vault should reference these records by ID and apply its permissions and access log to their use. Migrating website credentials or changing who may read a secret requires a separate, tested migration.

## One active server per company

- The company owner selects the server from enrolled machines that can host it. The machine owner grants permission and the installer checks supported OS and architecture, disk, runtime, and backup destination. Any eligible machine can serve. A single machine can run several separate companies, including a server and a worker for the same company.
- The current project has one writable littlefs disk. A future shared-store migration to PostgreSQL requires a measured need and a verified import and rollback path. Keep jobs, task state, relevant event history and file metadata together. Keep file bytes in a company-owned store covered by the same backup and restore contract. The shared workspace and its runner sessions connect to the selected server. Each installation also has a personal workspace and keeps its provider sign-ins on its own device.
- Use direct HTTPS or one optional public tunnel for the company. Company storage stays private. A tunnel failure affects that access path. The local UI and authorized LAN workers continue while the server is healthy. Health reports distinguish server, database, runner, and public reachability.
- Live server replicas, write leases, election, peer database traffic and automatic promotion are outside the new topology. Runner heartbeats, reconnect receipts and verified off-machine backups each serve a continuing operational need. Backups run asynchronously with recorded age and tested retention.
- Server failure causes a service interruption until the owner restores or replaces it. For a planned move, specify a zero acknowledged-write-loss goal and a measured interruption. For emergency recovery, display the selected backup timestamp and what could be missing. Measure recovery time and acceptable backup age during the baseline review. The README's automatic failover claim changes with the new release.

For a planned move, prepare and test a destination in read-only mode first. Freeze new work, reconcile running jobs, durably retire the source's writable service and dispatch credentials, take the final consistent backup, restore and verify it at the destination, and activate the destination and its route. Restart the retired host during rehearsal and verify that writes stay fenced. After verifying the restored company, an independent backup and the new owner route, remove the retired working copy, dispatch and server credentials, mounts and temporary transfer files. Verify the retired host cannot serve the company after restart. Keep unrelated local work intact. Obtain the required owner approval before any live move or deletion. For emergency recovery, establish that the prior host is powered off, isolated from writers, or otherwise verifiably fenced before admitting writes on the replacement. Check isolation of the old writer independently of DNS and tunnel routing. Time the procedure on two disposable hosts. Keep an authorized, auditable operator record.

## Personal workspace and team connection

The B12 acceptance target is that every installation can open its own workspace and work with its agents at a local browser address. In a five-person team, the selected machine owns shared company state. Each person owns their local conversations, files, sessions and personal inboxes. The game can open on each device while the team server is unavailable.

- Show the active workspace and connection state in the map header. Use **Personal workspace**, **Team connected** or **Team unavailable** as applicable. An enrolled device keeps the last successful connection time. The team map shows a participant offline if its reported presence expires. Local agent availability is independent of team presence.
- Personal tasks and messages among that device's agents use the local workspace. Team actions require a valid team connection. During the first offline increment, show a disconnected team view and leave sending shared messages disabled until reconnect. Add a durable outbox for explicitly addressed team messages only if a later user journey needs it. Keep local messages private when the connection returns.
- Test the local workflow by blocking access to the team server while keeping model access available. Cloud-backed agents still need their provider connection. A fully offline model can be evaluated separately if that becomes a requirement.

### One goal record per workspace

The wizard creates the company. Its final submission assigns one stable company ID and persists the company name, world and optional company template key on that project’s disk. A new company derives its opening map from that one template. A company saved with a separate scene keeps its original view. Signing in to a company or following an invitation opens the existing company's server. The local wizard never handles its password or redeems its invitation.

The orchestrator’s first model-backed conversation after company creation uses the [goal interview](#goal-interview-and-optional-voice). The tracker owns the resulting root goal, its children and task references. Designate that specific goal ID for the company. The wizard and scene keep no editable copy of the goal.

The beta tracker uses PostgreSQL `goals.id`, `goals.parent_goal_id` and `tasks.goal_id`. Company writes must use the authorized tracker operations, including version checks, to preserve history and access rules. Personal goals belong to the local workspace. Team disconnection must not create a second independently writable copy of a company goal. See the [schema](../../../apps/server/src/db/schema.ts) and [tracker routes](../../../apps/server/src/modules/tracker/routes.ts).

The first experimental installer saved up to 4,000 characters in `goal.json`. The new [tracker store](../../../v2/launch/internal/tracker/tracker.go) imports that full text once, persists one root ID and uses version checks. Any later migration to a store with shorter titles must preserve the full original goal.

## One inbox delivery path

**Communication budget.** One actionable assignment or revision goes to its executor. Work evidence belongs in the tracker. Progress and routine acceptance generate zero automatic letters up the reporting chain. Agents send direct mail for a handoff, a missing input or a decision the recipient can make. A pull reads up to 16 pending letters, and one processing receipt can acknowledge a batch. The next runner increment needs a recoverable claim, an inexpensive per-recipient idle check and one wakeup per batch. Measure upward traffic, accepted outcomes, cost and latency on the same work. [Foundation review and evaluated routing example](../reviews/2026-12-11-foundation-and-agent-communications.md#a-quiet-communication-path)

**Current increment.** The rewrite now has addressed mail, native pull and acknowledgement, and the original Inbox panel beside Terminal. The public wizard creates a personal login, department invitations and private agent access. Tracker assignments use this mailbox. Bounded idle wakeup and interrupted work recovery remain the next runner increment. See the [verification record](../../../v2/launch/REVIEW.md#public-company-access-and-addressed-agent-mail).

The beta agent inbox records senders, task references and read state, and exposes it to agents. Today it can also attach letters to turns, while the terminal layer has its own input and prompt detection. Preserve the useful concepts as migration inputs. Use one inbox contract for personal and team scopes, with an independent store for each scope and one recipient queue in the relevant store. [Current inbox](../../../apps/server/src/modules/conversation/inbox.ts) · [Terminal prompt detection](../../../apps/node/src/terminal/input.ts)

1. Persist human requests sent through the app, agent messages and task wakeups as addressed inbox entries. Give each entry an ID, source, scope, recipient and optional task or session reference. The browser and agents can show the same delivery state. Manual typing in a live terminal remains a direct human action.
2. Have a local runner check for new items with a cursor when idle and when a turn finishes. Start with a timer and slower polling after empty checks or connection failures. The runner makes an ordinary data request, so an empty inbox uses zero model turns. An active agent can query the same inbox tool at a useful checkpoint. Later, test a wake signal that tells the runner to check early while the inbox still contains the message.
3. At the next safe input point, claim a batch for one active consumer and start or resume the provider session through its supported interface. Deliver automated messages through that interface. Show the actual terminal or a streamed transcript where available. Verify one provider first using its programmatic interface. Compare startup time, session continuity and watchability with the current terminal workflow before adding another adapter. [Claude Code programmatic mode](https://code.claude.com/docs/en/headless) · [Codex integration options](https://developers.openai.com/blog/codex-as-a-platform)
4. Track queued, running, handled and failed separately from read status. An interrupted delivery is reconciled with its session receipt. Retry a confirmed undelivered entry using the same ID and leave uncertain external effects for review. Two open terminals must never cause two runs for the same claim. Keep the first proof limited to two local agents exchanging one message and one reply.

## A lighter agent harness

The default path is one capable agent with a goal, relevant context, tools, constraints and acceptance criteria. The agent can choose when to break work up or ask for help. Departments, standing agents, one-shot calls, and task routing remain available when teams need independent outputs, different capabilities, or approval. Move standard workflows toward direct execution and a single completion check with actionable failures. Use deterministic checks for verifiable results and independent review when the risk, company policy or evaluation results justify it.

Use a small catalogue with ordinary workspace, Git and test tools, scoped read access and a few privileged operations with explicit contracts. Preserve credential isolation, access controls, approval where required, and durable records of consequential actions. Load optional skills on demand. Expose elapsed time and real provider or workspace limits when known. Show unavailable data as unknown. Let the relevant provider control effort where supported. Give an unattended run a direct way to report environment or tooling failures. Try the existing compact tool discovery and review policies before proposing replacements. [Current compact catalogue](../../../apps/server/src/modules/tools/compact.ts) · [Security boundaries](../../../SECURITY.md) · [Anthropic, 8 December 2026](https://claude.dev/blog/unhobbling-agent-harnesses/)

Compare the current staged and turnkey paths with the new default on the same tasks, model versions, resources and acceptance rubric. Include an independent model or a human assessor only where the evaluation benefits from one. Use small reversible work, larger parallel work, and a task with an approval boundary. Track accepted output, elapsed time, queue wait, model time, checks, agent turns, cost and rework. The article provides examples to test locally. Establish any speed target after measuring the baseline.

## Terminal review

The [shell installer](../../../v2/launch/install.sh.in) and [PowerShell installer](../../../v2/launch/install.ps1.in) prepare Docker and open the same [project manager](../../../v2/launch/manager/menu.go). The terminal accepts a new company name directly (including spaces and non-Latin letters), or a list number for an existing project. It prefills that name in the browser. A new project then asks for 50%, 75% or 100% of Docker CPU and RAM, and the project disk size in GiB (default 20). Docker manages each disk on every host. These are per-project ceilings. A later run lists local Hornhoof projects, including recognized older Compose installations. The selected project can be opened, started, stopped or restarted. Projects created by the new installer also support CPU/RAM changes, release updates and deletion after typing the project name. Updating an older first-launch project attaches its disk. Disk capacity is selected at creation or first upgrade. Their generated Compose configuration is stored under the current user’s configuration directory. A menu session refreshes the table after each operation. Q or closing the terminal ends the session without stopping running projects. Explicit commands still exit after one operation. Containers use a per-project bridge network and a loopback publish, run as an unprivileged user with a read-only root, drop all Linux capabilities, and receive no host bind mount or Docker socket. The disposable Node launcher used for the visual review is recorded in commit `20fb66c`.

| Review | Environment and evidence on 10 December 2026 |
| --- | --- |
| B01.a macOS | Checked the normal and narrow terminal, English output, local HTTP, restart, and Ctrl+C. |
| B01.b Linux | Checked English startup and local HTTP in a read-only Node container with its external network disabled. |
| B01.c Windows | The published PowerShell bootstrap and native Windows manager are assigned to the Head of Marketing for a native Docker Desktop run, in ARSpatially task 1526. The available agent session reported Linux inside WSL 2. Native verification is pending. |
| B01.d Browser launch | On macOS, the interactive command opened the printed loopback address in the default browser after the server was listening. The browser received HTTP 200 and the page showed “Local server ready”. Redirected output and headless Linux provide the address for manual use. An unavailable or failed opener leaves the local server accessible. |

The game starts in English and offers Russian in its interface settings. Save the player’s selection for future game sessions. Repository documentation and code comments use English.

The public Docker installer was exercised on a fresh Ubuntu 24.04 ARM64 VM. In a separate two-project run, all three enforced CPU and memory profiles, stopped-project resizing, stable loopback ports, restart and independent operation were checked. On macOS with Docker Desktop the interactive picker discovered both older company installations and a new isolated project. The detached app survived exit from its manager. Repeat the lifecycle integration test with `HORNHOOF_TEST_MANAGER` pointing at the release manager on a disposable engine.

For the B01 installer, review each OS separately. Interrupt a download and verify safe retry. Check the printed fallback address on headless Linux and opening the host browser from Windows.

## Migration and quality gates

For the first-launch screens, run `npx --yes --package lighthouse@13.8.0 -c "node v2/launch/check-lighthouse.mjs"` with Chrome installed and Hornhoof running. Each of three cold mobile and desktop runs must reach 95 in Performance, Accessibility, Best Practices and SEO. The public install page intentionally uses `noindex`: report its actual SEO score and require every other scored SEO check to pass. The script stores the original reports under `.metrics/lighthouse/`.

- Use stable company, person, machine, task and file IDs, a source version and integrity manifest, and an explicit importer for each supported legacy format. Map history and permissions with the records. Re-enroll provider or integration credentials when moving them would cross the owner's existing trust boundary. Keep import receipts and report every rejected or unmapped record.
- Keep one writer during transition. Use disposable restores for shadow reads and comparisons. Before letting the first new write through, record the fallback point. After new writes are accepted, use a rehearsed reverse importer for those changes or a forward recovery on the new store. The fallback must carry every acknowledged post-switch write. Verify that dispatch credentials are active on only one side.
- Build as a modular monolith plus the runner. Use explicit module interfaces and versioned wire contracts. Add queueing and persistence only with a user journey that needs them. Use transactions for state changes and their durable outbound records. Accept retried receipts idempotently and hold uncertain external effects for reconciliation.
- Start implementation slices with a failing behavior check per Hornhoof's [working rules](../../../AGENTS.md). Use small unit tests for pure decisions, PostgreSQL integration tests for committed state and access, adapter contract tests for execution, and a handful of complete browser and restore scenarios. Exercise the next release on the exact candidate. Prefer deterministic waits over sleeps and store raw evidence outside tracked source.
- Measure request to accepted result as the primary performance metric. Report p50 and p95 against the same baseline workloads, along with queue time, provider startup, time to first meaningful output, coordination time, verification time, acceptance rate and cost. Track local dashboard responsiveness, reconnect time, interrupted runs and restore time separately. Use an independent access check for cross-company reads, worker credential exposure, and device permission changes. Compare telemetry by version and workload, without recording user prompts or credentials by default.

Baseline measurements should determine peak and idle workloads, supported server hosts, backup storage and retention, migration windows, and which integrations the first company uses. Treat tooling choices and performance budgets as proposals until the baseline and restore rehearsal give them numbers.
