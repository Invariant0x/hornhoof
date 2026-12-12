# Review each first-launch increment

Start with one action a player or operator can repeat. Record the base commit, the intended effect, the risk, and the check that would fail without this change. Follow the repository's [TDD cycle](../../templates/skills/dev-tdd.md), [diff review](../../templates/skills/dev-review-diff.md) and [cleanup procedure](../../templates/skills/dev-cleanup.md).

| Check | Evidence to collect |
| --- | --- |
| Scope and ownership | Trace the action from the published entry point to its effect. Name the module that owns each decision. Keep only operations a current caller needs. |
| Module boundaries | OS bootstraps prepare Docker. The manager owns project lifecycle and Compose settings. The server validates requests. The data module owns the disk format, locking and writes. World packs own their art and theme tokens. Cross boundaries through a narrow input and result. |
| Services and CRUD | Add a process only for a concrete lifecycle or isolation requirement. Map create, read, update and delete operations that the feature offers to their real caller, authorization and persistence. A utility function or visual theme can remain in the same process. |
| Simplicity | Inspect new branches, dependencies, nested conditions and repeated literals with behavior attached. Give each function a single identifiable job. Extract shared behavior when callers need the same contract. Remove prototype paths, unused flags, duplicate validations at the same boundary and dead assets. |
| Types and comments | Represent units in names and validate conversions at the boundary. Use concrete types by default and keep interfaces at their consumer. Comments explain invariants, failure behavior or platform constraints. Keep code, comments and terminal messages in English. |
| Storage and ownership | Read actual Docker settings. Check CPU, RAM, disk size, volume ownership, file permissions and published address. Check default and custom limits with two projects. Fill a disposable disk and read acknowledged data after reopening it. |
| Failures and compatibility | Exercise interrupted initialization, a second writer, a damaged disk, a missing or occupied resource, an older project and a retry. A failed operation must preserve prior data. Confirm destructive actions with the full project name and scope cleanup to owned resources. |
| User experience | Use the public command and revisit the management menu. Verify cancellation, stop/start and update. Inspect the changed screen in both shipped languages, both approved worlds, mobile and desktop. Verify keyboard interaction and the existing Lighthouse budgets when the UI changes. |
| Review record | Separate observed results from pending platform checks. Report each material finding, its correction and a reproducer. Commit with the owner's personal Git identity. Remove disposable projects and compare Docker resources with the starting inventory. |

## Storage and lifecycle review, 10 December 2026

The baseline for this slice is `e2cffd7`. The runtime has one application container per project. The manager exits after applying settings. The server accesses the project disk through [projectdisk](internal/projectdisk/disk.go). One pinned filesystem library has no transitive module dependencies.

| Finding | Resolution and evidence |
| --- | --- |
| Native host disk mounts required OS-specific handlers and failed intermittently through Docker Desktop file sharing. | Removed the host mount implementations. Docker initializes one private named volume per project. The same application image initializes its sparse disk on each host. The Docker lifecycle test exercises the released manager. |
| Compose could adopt an existing volume with the expected name. | Creation refuses an occupied disk name. Updates verify Docker ownership labels. The regression test creates an unrelated volume before invoking the real manager. |
| An interrupted format or a second writer could destroy the last saved goal. | The disk has a durable initialization state, an exclusive writer lock and an atomic file replacement. A damaged ready image fails closed. Disk tests reopen a filled image, retry partial initialization and reject a second writer. |
| The command dispatcher mixed terminal prompts, profile selection and Docker operations. | Menu selection, argument parsing, configuration and Compose apply/rollback have separate entry points. Shell and PowerShell use the same manager. |
| Goal and project deletion have different lifetimes from a browser session. | The goal lives on the project disk. Confirming deletion removes only matching Docker resources. An incorrect name, blank line or EOF cancels. A recognized legacy installation retains its volumes. |
| A sparse disk can have a large apparent size and a small allocated size. | The app runs as UID 65532 with a read-only root and all capabilities dropped. Its data directory is root-owned with mode 0555. Its single writable persistent file has a Linux hard file-size limit equal to the chosen capacity. Images, bounded Docker logs and transient kernel mounts are outside that budget. |

The disk uses littlefs within the application. It supports files up to 2 GiB minus one byte and serializes operations per project. Future attachment storage or PostgreSQL needs a separate design and benchmark before adoption, including joint capacity accounting and recovery. The current disk serves the first-launch project state. CPU and RAM profiles are ceilings shared against available Docker capacity. Sparse disk capacities do not reserve physical free space across projects.

Native Windows PowerShell and Docker Desktop verification is tracked in ARSpatially task 1526. Cross-compilation verifies the binary target. It does not exercise the Windows host.

### Verification of this increment

- macOS with Docker Desktop and a fresh ARM64 Ubuntu VM with rootless Docker passed the two-project lifecycle and occupied-volume regression tests. The lifecycle covered a default 20 GiB disk, a custom 40 GiB disk, isolated goals, the enforced CPU/RAM profile, stopped-project changes, restart, update and confirmed deletion. A separate macOS run upgraded a stopped project made with the previous published manager.
- A 1 GiB QA disk occupied 12 KiB of allocated file blocks after saving a short goal. With the project's actual file-size limit, Linux refused a write past the final byte. The integration also inspected the root-owned volume directory and the non-root writable disk file.
- Twelve Playwright cases passed across Chromium, Firefox and WebKit, at 390 and 1280 CSS pixels. Checks included both languages and worlds, form submission, reloading the saved goal, selection and horizontal overflow.
- Lighthouse scored 100 in all four categories on the world picker and goal screen on mobile and desktop. The public install page kept the requested `noindex` and scored 100/100/100/60. Go tests with the race detector and Go vet passed on the build host.

The repository author check on implementation commit `4877810` passed lint and reported zero duplicate candidates. Its shared selector returned `changed_test_unmapped` for this Go/browser slice and did not compute a coverage-based complexity score. For this increment, run `go test -race ./...` and `go vet ./...` in `v2/launch`, then rerun the manager tests with `HORNHOOF_TEST_MANAGER` set on a disposable Docker engine. Keep the browser checks and native Windows result separate in the evidence. The public shell command was also exercised interactively after publication. After cleanup, this Mac's Docker container, image and volume IDs matched their starting inventory.

## Starting scenarios, 10 December 2026

Base `573fb80`. Each world owns two starter entries and its artwork. One renderer handles both worlds, and each project saves only its selected world/scenario IDs in the scene record. The server checks the pair against the embedded catalogue and requires a saved goal. A second client can open the same scene from the project address. The scenario record contains no goal text, simulated activity, or running agents.

The new HTTP test failed on the previous implementation, then passed for an absent goal, an invalid world/scenario pair, and an independent goal edit. Eighteen browser cases passed across Chromium, Firefox and WebKit at 390 and 1280 CSS pixels. They exercised both languages, both scenario sizes, restoration in a fresh browser context, and an edit by a second client. The latter test failed against the cached goal and passed after scene navigation re-read the authoritative endpoint. Goal storage ownership and migration are distinct from the scenario catalogue.

On implementation commit `cc0f0ed`, the scenario picker scored 100 in all four Lighthouse categories on both profiles. The opening scene scored 95/100/100/100 on mobile and 100/100/100/100 on desktop. Its narrower artwork cut the city download to 28 KiB on a phone. A real container restart retained both API values. After removing the QA project, the Docker container, volume and image inventories matched their baselines. The author selector found zero duplicate candidates. The Go and browser suites ran directly because the repository selector does not map them yet.

## Company creation wizard, 10 December 2026

Base `9c92dda`. The wizard ends when the named company opens in its chosen world. Its four steps are connection, world, company or city name, and company or settlement type. The first real conversation with the orchestrator is the designated place for the main company goal.

| Review point | Evidence |
| --- | --- |
| Ownership and writes | One project disk owns the company ID, name, world and starting type in one atomically replaced record. Only the last step writes it. Identical retries return the original ID, and competing submissions with different choices cannot overwrite it. Browser Back and reload keep the unfinished draft in the tab. |
| Membership | Sign-in opens the specified company server. An invitation opens its original `/invite/{token}` address. The receiving company's existing interface handles credentials and acceptance. The browser tests check the handoff destination and that no local company was created. |
| Compatibility | The wizard leaves a legacy `goal.json` intact, including a full 4000-character value. An earlier selected scene can seed the new wizard. The first-launch API no longer writes goals. A stopped project from the preceding public installer upgraded, started, created a company and retained it on restart. |
| User interface | World packs own the name and type prompts. Both themes share one centered action row and a four-segment accessible progress indicator. Thirty browser cases check Back, reload, language, empty names, handoffs, both types per world, papyrus styling and reopening the company in a fresh client. Chromium, Firefox and WebKit ran at 390 and 1280 CSS pixels. |
| Performance | Cold-cache Lighthouse navigations measured each of the four steps and the opening scene for both worlds on mobile and desktop. Across 20 reports, performance was 97 to 100 and accessibility, best practices and SEO were 100. The public install page retained its intentional noindex and scored 100/100/100/60 on both profiles. |
| Code checks | The behavior test first failed at the former API. Go race tests, vet, scoped ESLint, shell syntax and ShellCheck passed. The release manager exercised two isolated projects, resource changes, stop, start, restart, update and confirmed deletion. Both OS bootstrap templates differed from the preceding public scripts only in artifact digests. |

Use `HORNHOOF_TEST_IMAGE` with `picker.spec.cjs` on the QA engine. Each test creates and removes one isolated release container and anonymous data volume. Existing user projects are outside the test fixture.

The publisher served implementation `3cc1fd0` at the official V2 installer URLs. The macOS public shell command was run interactively for a fresh project using the default 20 GiB disk. Chromium used the URL handed to the browser opener, completed all four steps in Russian, and opened the named Egyptian city. Restarting the published container returned the same company ID and record. The Windows PowerShell script matched the tested release bytes. A native Windows execution remains unverified.

The full repository lint passed. The author selector passed lint and found zero duplicate candidates. It still reports `changed_test_unmapped` for this slice, so the Go and Playwright tests were run directly. After confirmed QA deletion, this Mac's Docker container, volume and image inventories matched the initial inventories.

## Company templates and simplification review, 10 December 2026

Base `1328294`. The company name prompt is shared. Both worlds use the ten templates from `packages/protocol/src/catalog.ts` and the existing empty option. The fourth step previews the canonical localized description and departments. An optional scene control owns the separate visual choice. Creation stores the optional template key alongside the world and scene IDs. Earlier company records and clients can omit the key. The opening screen shows the template's department list; staffing agents is outside this increment.

The red HTTP check rejected a valid video studio template before implementation. The new handler validates the key, and reopening the disk yields the selected key and original scene. The Playwright cases compare both worlds' complete lists against protocol keys, check both naming languages, and verify that template and scene survive Back, reload, submission and reopening from a fresh browser. Thirty browser cases passed in three engines at phone and desktop widths. Six Lighthouse navigations through naming, template selection and opening scored 96–100 for performance and 100 for the other categories. The primary web wizard consumes the same translated catalogue entries.

### Remaining findings from the reviewed release

- **Shell installer, high priority.** The shipped detector maps both x86 aliases to `x86_64`, while the published manager cases use `amd64`. Exercising platform selection from the published script matched Darwin/Linux ARM and missed Darwin/Linux x86. Normalize the host architecture at a single boundary and cover both published shell platforms.
- **First-disk upgrade rollback.** On a disposable Docker project, restoring the earlier diskless Compose configuration after the new volume had been created left the new volume present. The next upgrade's ownership check refused it. Track resources introduced by that attempt and release only those verified safe to remove.
- **Optional historical data.** A malformed historical `start.json` with no company record makes both the read and the creation request return 500 in an isolated store. Keep the old file intact and isolate parsing of the optional visual hint from company creation. Keep actual storage I/O failures visible.
- **Release churn.** The server revision hashes the whole worlds directory, including its README and ignore file. An in-memory change consisting of one newline in the README changed the computed revision. Each manager also embeds both server archive hashes, so rebuilding the UI changes the six manager artifacts. Hash the actual runtime inputs first. If the manager and content are later versioned independently, preserve checksum verification and offline management.
- **Possible obsolete route.** The wizard consumes the inline catalogue. Repository search found only the route and its own test referencing `/worlds.json`. Check external consumers before retiring this published endpoint.

Implementation `5eff347` was verified through the public V2 shell installer on macOS. A Russian-language Egypt project showed all eleven entries and reopened with its video studio template after a reload. The public PowerShell file matched the built artifact. Full repository lint, web type checking, Go vet, the directly run Go race tests, and the protocol, existing setup and locale tests passed. The author selector passed lint and types and found zero duplicate candidates; it still does not map the changed Go/browser tests. Disposable Docker container, volume and image inventories returned to baseline.

## Single illustrated starting choice and installer review fixes

The fourth step now contains one radio group. The template owns the new company's initial composition. The card and opening screen use its matching thumbnail and full illustration. The empty template has only the orchestrator. The Egypt build uses one pharaoh, a building per template department and a small annex per product. The world card uses a small first-day settlement. Previously stored explicit scenes, including the empty plot and household estate, retain their saved art and building lists. Choosing a template does not award construction progress or launch agents.

| Previous finding | Resolution |
| --- | --- |
| Shell x86 architecture mismatch | Normalize the host name before selecting the verified manager. The generated shell dispatch was exercised for arm64/aarch64 and x86_64 on Linux and Darwin, and each result matched the binary header and SHA-256. |
| First-disk upgrade rollback | After a successful restore of the diskless configuration, remove the newly introduced, previously absent volume by exact Compose name and labels. A disposable Docker test checks that the next upgrade can retry. Existing disks and foreign volumes retain their ownership checks. |
| Malformed optional starting hint | Ignore an unreadable JSON structure in the optional hint, preserve its bytes, and still surface real storage I/O failures. A test starts a company through the regular HTTP entry point with a damaged hint. |
| Release churn | The revision advertised by an imported image comes from its verified archive hash. Manager binaries carry no image hashes. The installer supplies the two checked release pins together, and the manager stores the pair atomically beside its binary for direct offline use. |
| Public world catalogue | Keep `/worlds.json` compatible using the same in-memory packs and drop the extra retained byte slice. |

The terminal accepts a row number or a new display name in a single prompt. Names containing spaces and non-Latin letters have a safe Docker project key. The project carries the display name to the browser as an editable suggestion and reuses it on resource changes. Numeric selections never create a project when out of range.

Release verification on macOS used the public shell command. Typing a Cyrillic company name with spaces went straight to the resource profile. Its editable browser name matched the terminal entry. Selecting the same project by its displayed row number opened its existing address. A new Egyptian startup reopened with the same company ID, five department lots and one product annex after restart. The public PowerShell file matched the checked cross-built release; native Windows execution remains unverified.

All 30 browser cases passed on Chromium, Firefox and WebKit at phone and desktop widths. Across 20 cold-cache Lighthouse runs through both worlds, performance was 97 to 100 and accessibility, best practices and SEO were 100. The full repository lint, Go race tests, vet and Docker lifecycle/rollback tests passed. A documentation-only rebuild reproduced all eight artifact hashes. A presentation-only rebuild changed the two image archives and reproduced all six managers. Cached release pins also worked without the installer's environment. The repository author selector passed lint and types, found no duplicate candidates, and reported its existing unmapped test/coverage stages; the Go and browser suites ran directly.

## Central template preview and optional personal subscription

Base `b13e2a7`. One large preview shows the selected template on its first day. Its name, description and composition sit directly beneath the image. Eleven radio cards switch the preview and keep native keyboard behavior. The active card has an explicit selected label. Egypt uses its gold chip treatment and a dark papyrus-colored outline on the selected world and template. The world catalogue's Egypt thumbnail once again shows the approved mature city.

| Check | Evidence |
| --- | --- |
| Scope | The fifth step offers the five existing personal plan providers on the current project's machine. Skip creates the company even if subscription status cannot be read. An existing company opens directly, and its Subscriptions link can return to the same control. |
| Module ownership | The shared personal-plan definitions supply the web app and the V2 build. The wizard requests sign-in on the current machine. The manager checks the running project and its per-boot identifier, then invokes the pinned Hornhoof node's existing provider adapter. |
| Privacy and cleanup | The provider signs in in a temporary, non-root Docker container with bounded memory and CPU, a read-only root, and ephemeral home, tool and cache storage. It has no project mount, machine key, or Docker socket. The manager authenticates its private transfer, seals the limited profile with AES-GCM and writes it on the project disk. The machine keeps the private key in the project's local manager configuration. Confirmed deletion removes the disk and the key. The installer downloads the optional reusable node image on demand. |
| Failure and recovery | The previous sign-in survives cancellation, failed provider verification, failed setup and disk write failure. A key lock excludes simultaneous sign-ins and deletion during login. A new boot invalidates old sign-in commands. Refresh the optional step for a new command. Retain the machine's private key with its local backup, or explicitly sign in again to replace the old profile after a move. |
| Product tests | Forty-two Playwright cases cover both shipped languages and worlds at 390 and 1280 pixels on Chromium, Firefox and WebKit. They cover one preview, template switching, Back, refresh, handoff, copyable sign-in commands, missing service, skip and the machine receipt. Go tests cover local authority, provider scope, encrypted persistence, wrong keys, rollback, restart, and isolated Docker cleanup. |
| External boundary | The five real provider adapters reported signed out in a clean, disconnected runner. The real GLM path reached its hidden plan-key prompt and was cancelled before credentials were entered. The positive sign-in, restoration, failed replacement and restart tests substituted only external account approval in the pinned runner. No personal or paid provider account was used in QA. |

The desktop/mobile Lighthouse walkthrough audits each of the five steps plus the opening scene for each world. The 24 cold-cache measurements of the final web assets scored 96 to 100 for performance and 100 in accessibility, best practices and SEO. Full repository lint and web type checking passed. The public installation page retains its requested noindex.

Implementation `d6e14bb` was verified from the official V2 shell command through the named company and a restart. The published shell and PowerShell entry points matched the tested release. A project from the preceding public release retained the same company and scene after upgrade. The author check passed lint and types and found zero duplicate candidates. Its existing selector still skips the changed Go/browser suites, which were run directly. A native Windows sign-in was not exercised.

## Template scale and model connections

Base `f7781d8`. The template scale regression renders a resident and a three-tile building through the real WebP pipeline. The original empty scene returned a 148 px sprite frame where the shared world projection requires 32 px. The revised riverbank covers 22 tiles at one scale across all templates. The full city on the world picker is a separate illustration.

The template walkthrough compares every control's document-space bounds across all eleven template selections. Caption variants share a grid cell so each locale reserves exactly the room its longest description needs. Radio state is conveyed by the native input, the themed surface and a check.

The fifth step groups subscriptions, remote APIs and local models. The isolated runner verifies an actual model reply before replacing an encrypted profile. The project exposes only receipt and progress information to the wizard. Negative and cancellation paths retain the previous profile. A real OpenRouter completion and a local llama.cpp completion were verified using disposable project storage.

## On-demand clients and project credentials

The current installer starts one application container. The release includes TLS roots and the Linux runtime libraries from a pinned distroless base. A model connection downloads its official client on demand, verifies the binary against the release manifest, and caches it on the bounded project disk. A restored cache is checked again before execution. The wizard uses the Codex app-server device protocol and the Kimi CLI's device flow. Claude and Antigravity use their native terminal clients through Docker exec. API servers, local models and GLM accept their settings directly in the wizard.

The manager keeps the private machine key outside the container. During provisioning it gives the project only a public encryption key per provider. Each verified connection atomically replaces the provider's existing encrypted record. The manager can read both the previous AES-GCM profile and the public-key sealed format. The browser keeps a temporary status capability in tab storage during device authorization. Provider credentials in native clients' temporary homes are removed after the attempt. The public progress response contains status, and only the initiating tab can read its one-time code.

A real Codex account completed device authorization and returned a model reply. The final implementation also obtained a real Kimi authorization prompt, reached Anthropic sign-in and the Antigravity account selector, and accepted real replies from OpenRouter and a local llama.cpp server through the browser. Kimi, GLM, Claude and Antigravity still require separate positive checks with their account owners. After a Docker restart, the machine restored and decrypted the Codex, remote API and local model records. Native Windows account approval was not exercised. Desktop and phone walkthroughs cover both shipped languages in Chromium, Firefox and WebKit, including stationary control geometry and a synthetic device code for screenshots.

### Retry after confirmed Claude authorization

A successful OAuth sign-in and a successful inference request have separate outcomes. The native Claude client confirms the account before Hornhoof saves a pending encrypted profile. A failed model probe retains that profile and reports a classified cause without including provider output, codes or tokens. The next check restores the existing sign-in over Docker stdin. A successful model reply atomically promotes the same record. A pending replacement cannot overwrite a working profile. Tests exercise a refused model request, a restart-readable pending state and a successful retry without repeating login.

The earlier generic error discarded Claude's authorization after the provider had reported success. That earlier attempt cannot establish the cause of the model failure. A local streaming fixture confirmed that the official Claude binary can receive a successful model response in the shipped runtime. The stored Antigravity account from the interactive check survived the public project update and returned a short model reply with the official adapter.

Implementation `682b95f` passed Go race tests and vet. Six receipt smoke tests passed across Chromium, Firefox and WebKit. The pending status and retry command were also checked in English and Russian at 390 and 1280 pixels. A previously authorized Antigravity account returned a real model reply through the released single-container console recheck. The macOS repository selector reported 44 older Node test failures across six test files. The same 44 failures reproduced on its parent commit. The changed Go and browser suites were run directly. The preceding complete wizard walkthrough passed all 48 cases. Its eight Lighthouse checks of the final layout scored 98 to 100 for performance and 100 for the other categories.

### Usage-limited accounts and language selection

The official Claude CLI can reject a model call with a structured seven-day quota event after confirming the account. The wizard records that account as connected, retains the reported usage window and reset time alongside its encrypted profile, and restores the saved sign-in for future checks. A failed login, a connectivity problem and a generic process exit remain distinct from a provider-confirmed limit. A successful reply clears the old quota record on the next check. The UI formats the provider's reset time in the browser's time zone.

The native language menu uses the protocol locale registry and the translations available to this wizard. A new browser starts in English. The chosen language survives a reload, and a new project has its own setup at its own address.

Implementation `f39938e` restored the existing Claude sign-in without another authorization. The real CLI reported a rejected seven-day window at full usage. The installed project continued to report Claude as connected with the same reset timestamp after restarting Docker. A fresh project opened at the first step with English selected. Both official installer manifests matched the tested release. Go race tests, vet, lint and all 54 browser cases passed. Lighthouse recorded 99/100/100/100 on the mobile start and 100/100/100/100 on desktop. On the quota screen, desktop scored 100 in all categories and the three mobile repeat performance scores were 95, 95 and 93, with the other categories at 100.

### Welcome screen actions

Base `861d04d`. The welcome heading and action group share one center line. The create action spans the width of the two secondary links. Both links use the world's existing neutral button frame and keep equal widths and heights when labels wrap. At widths under 360 CSS pixels, the three actions stack in reading and tab order. The existing destinations and language menu remain usable.

The old Egyptian screen rendered its Russian secondary links at 81 and 208 CSS pixels in the desktop regression. The wizard walkthrough now compares their geometry after switching worlds and returning to the first step. Visual checks cover the Egyptian and cyberpunk themes at 390 and 1040 pixels and the Egyptian layout at 320 pixels. The invitation and sign-in navigation checks exercise their separate destinations.

Implementation `59a2918` passed all 54 Chromium, Firefox and WebKit walkthrough cases, Go tests, Go vet and the repository lint check. The shared selector did not map these browser tests, so they ran directly. The start screen scored 97 to 100 in Lighthouse performance and 100 in accessibility, best practices and SEO across the four mobile and desktop theme audits. Both public installers matched the tested release. Updating the two local walkthrough projects preserved their disks, resource settings, company records and saved connections.

### World introductions, language menu and theme transitions

Base `3d72343`. Both packs supply a short guide below the template preview in each shipped language. Egypt describes its pharaoh, the residents' work and the completed goal pyramid's golden capstone. Cyberpunk describes the orchestrator, departments and handoffs. The previous guide check reproduced the missing Cyberpunk copy.

The language control reads the existing locale registry. Its themed list uses a select-only combobox with one tab stop, a selected check, arrow navigation, type-ahead, Escape and outside dismissal. The keyboard focus indicator sits inside the trigger. Selection is still restored from the browser's preferences.

Choosing a different world starts a native view transition between two snapshots. The departing pack supplies the edge geometry and paint. Reduced motion or a browser without the API applies the selection immediately. A newer selection supersedes an unfinished one. The effect uses CSS with no extra downloads or per-frame JavaScript.

Eight Lighthouse runs covered the world and template steps in both themes on mobile and desktop. Performance scored 99 to 100. Accessibility, best practices and SEO each scored 100. Six touch-triggered switches in Chromium at 390 CSS pixels and 4x CPU throttling took 496 to 536 ms. Each run had a 17 ms 95th-percentile animation-frame interval, with one 50 ms interval on the cold switch. These are emulated measurements.

All 66 walkthrough cases passed. The final WebKit fix also passed the 12 menu and transition cases on all three engines, including dismissal by Escape after a pointer open. The shipping build repeated the eight Lighthouse audits at 99 to 100 for performance and 100 for the other categories. Its throttled switches took 495 to 525 ms, with a 17 ms 95th-percentile interval in each run. The public shell and PowerShell manifests matched the build. All three local walkthrough projects retained their company records, model connections, disks and resource settings after updating.

### Entering the game and changing world materials

Base `336afd1`. The fifth step keeps the optional skip action beside its introduction. The final action follows all provider instructions and status messages. A confirmed connection reveals Start game, including when a provider reports an exhausted quota. Managing an existing company shows Open company. Both setup submissions use the same form, creation request and submission lock. The provider and company records remain the authorities for these states.

The world choice now captures the header controls, progress, heading, individual cards and navigation links as independent surfaces. The scenery crossfades over one second. Four timing offsets separate the surface changes. Each pack owns its fine-grain pattern. The previews keep their imagery as their frames change around them. The effect adds no runtime dependencies, image downloads, timers or per-frame JavaScript. The existing immediate switch for reduced motion and transition interruption still apply.

The previous screen failed the independent skip and game-entry check. The old theme switch reported two 440 ms polygon animations. Regression tests cover a new server receipt, immediate game entry after confirmation, a limited account, optional entry offline, returning to an existing company, component staggering and reduced motion. Browser screenshots cover both languages and visual themes at 390 and 1280 pixels.

Implementation `84b2819` passed all 72 browser cases in Chromium, WebKit and Firefox, along with Go tests, vet and repository lint. The shared selector does not map the wizard tests, which ran directly. Eight Lighthouse audits of the published assets on the world and connection screens scored 99 to 100 for performance and 100 for accessibility, best practices and SEO. Six mobile-emulated switches at 390 CSS pixels, device pixel ratio 2 and 4x CPU throttling took 1.06 to 1.10 seconds from the change event to cleanup. Each run's 95th-percentile requestAnimationFrame interval was 17 ms. The longest individual interval was 50 ms. Both public installer manifests matched the build, and all three local projects kept their saved records and resource settings after updating.

### Folding world surfaces

Base `92de7af`. A switch takes twelve triangular prints from the departing card to the chosen card. Matching view-transition names animate each fragment between its actual bounds. Fixed clipping, staggered hinges, perspective, light and shadow give the moving material depth. The thumbnail stays visible beneath the flight, and the caption is drawn once outside the fragments.

Only the two visible participants supply snapshots. An inert, pointer-transparent cover exists during capture and playback and is removed on completion or interruption. It reuses the card's loaded preview and theme frame. It contains no controls, duplicated IDs or copied text. The existing instant path covers reduced motion and unavailable view transitions. Browsers without fragment classes keep the simpler transition.

The previous implementation produced zero departing fragments in the regression. Browser checks cover paired departures and arrivals, staggered motion, rapid reversal, cleanup, retained radio controls and reduced motion.

Implementation `b78a258` passed all 72 walkthrough cases in Chromium, Firefox and WebKit, Go tests, Go vet and repository lint. The shared selector does not map the browser suite, which ran directly. Four Lighthouse audits of the world picker scored 99 to 100 for performance and 100 in the other three categories. On a 390 px emulated touch viewport at device pixel ratio 2 and 4x CPU throttling, six changes took 1.08 to 1.15 seconds end to end. All six had a 17 ms 95th-percentile animation-frame interval. The cold change had one 67 ms interval. The two public installer manifests matched the tested build. Updating the three existing walkthrough projects preserved their company records, model connections, resource limits and disk volumes.

### Particle transfer, immediate entry and the version overlay

Base `425ccf0`. Two visible cards supply their image and material colors to a single bounded canvas. Independently timed round grains leave the original positions, disperse and settle at sampled positions on the chosen preview. The cached sprite palette, capped pixel density and at most 1,944 grains bound the per-frame work. Only the participating cards are individually captured. The transfer layer is inert and releases its animation frame and DOM on completion or interruption. Reduced motion keeps the immediate theme switch.

Back and Start game share the last row of setup. Start works immediately and remains in place when a model is connected. Skip connection remains an independent optional action. The same company submission handles starting with or without a model. The existing company route continues to open the saved company.

The main game shell now owns its version for both maps, departments, other sections, startup and modal windows. Its existing version endpoint and package fallback supply the number. The standalone launch document also owns one mark, outside its screen outlet. The build uses the product package version with the same server override, and packages the game client's plain overlay stylesheet. Only the wizard's transition stacking lives with its animation styles. The corner ignores taps, stays at the bottom right and respects device safe areas. The main game has no per-map version components or visibility exceptions.

The complete launch walkthrough passed all 72 cases across Chromium, Firefox and WebKit, including starting before connection, after a receipt and with a weekly quota. The game version matrix passed all 60 cases, including a department and a real About modal with the same mounted label. The 139 affected game unit tests, the web production build, typecheck, Go race tests, Go vet and lint passed. The repository selector did not map the launch browser tests, which were run directly.

Eight final Lighthouse audits scored 98 to 100 for performance and 100 in the other categories. Six grain transfers at a 390 px emulated touch viewport, DPR 2 and 4x CPU throttling had a 17 ms 95th-percentile animation-frame interval in every run. The longest cold interval was 117 ms. Both V2 installers matched the tested build, and the three installed V2 projects retained their company data, connections, volumes and resource settings after the update. The separate classic client was built and checked from this branch. Its independent production images were not rolled out as part of the V2 installer publication.

## Full-screen company, shared agent window and first provider session

Base `a800546`. The acceptance path runs from Start game to the map, the orchestrator's greeting, one message in chat and another typed directly in the provider's terminal. This slice includes workspace entry and one real provider adapter. Task Tracker still owns the future company goal.

| Block | Review and verification |
| --- | --- |
| World catalogue | Cyberpunk is available for new public companies. Egypt, Starship, Matrix, Ancient Rome and Cyberpunk 3D appear as grayscale previews with localized availability text. Public creation rejects a locked world. An existing Egypt company can reopen its map. A catalogue-only addition requires artwork and metadata. |
| World lifecycle | The common loader waits for the selected runtime. A plain pack uses the shared schematic geometry. The Egypt pack mounts the existing isometric engine and frames the visible ruler beside the agent window. Slow-load, retry, a third plain world, viewport bounds, canvas identity and retained zoom have browser regressions. Switching to subscriptions, settings or another language preserves the world instance and camera. |
| Visual references | The shared shell tab order, approved glyphs, zoom control, agent window frame, window controls, chat entries and terminal viewer come from the original application. The Egypt pack supplies the artist's tile for the mark, rolled drawer artwork for horizontal navigation, plaque for zoom and separate window/menu frames. The empty conversation has one centered connection action. |
| Inbox ownership | An accepted chat input receives a stable ID on the project disk. A single dispatcher submits it to the provider session. Repeating an ID with different content is rejected. An uncertain delivery is marked interrupted after a restart. Completed messages and replies are read from the saved native session. A direct terminal message appears in the same conversation through the provider's idle event. |
| Native terminal | The project runs a hash-verified OpenCode client for API and local endpoints. The genuine agent window mirrors a private tmux pane, forwards manual keystrokes and resizes the PTY. Detaching a view keeps the pane and draft. The browser has no socket or profile grant for the Docker owner. Capability-limited subscriptions keep their original sign-in adapters. Their live CLI workspace integration is a separate provider slice. |
| Storage and isolation | Every project retains its bounded data disk and loopback HTTP binding. Model configuration stays sealed on disk. The manager restores only a provider-scoped connection through Docker stdin. OpenCode gets a project-only gateway credential. The gateway checks the configured model, protocol, address and destination before it forwards a request using the real credential. |
| Live check | In a disposable Cyberpunk project, a real OpenRouter reply appeared in chat. A typed draft was visible in the native tmux pane after reopening the terminal. Submitting it produced a second reply in the chat. The manager restarted the container and both the native terminal and the complete conversation reopened. The owner's separate Memphis preview was checked with no model connections and no test messages. |
| Performance scope | The ordinary schematic loads separately from the game engine. The server negotiates compression, preloads only a configured company's initial window imports and keeps the terminal bundle on demand. An early cold mobile audit of the full Egypt engine scored 35 for performance and 100 in the other categories. Game engine optimization is deferred at the owner's request. |

The published implementation is `11a8cf1` on `feat/first-orchestrator`. The shared-window matrix passed 126 cases across Chromium, Firefox and WebKit at 390 and 1280 CSS pixels. The exact release archive passed its 36 catalogue, loader, same-canvas, navigation and scroll checks. The server and manager passed Go's race detector and vet. Four shared component suites passed all 133 tests. The app and workspace typechecks passed. The author check passed lint, types and duplicate analysis. Its coverage selector did not map this cross-language change, so the affected tests ran directly. Dryer reported an existing similarity between DepartmentIcon and NotebookIcon; their distinct approved artwork was preserved.

Lighthouse 13.8.0 measured three cold launches per profile on the released Cyberpunk startup company. Mobile performance was 97, 97 and 96. Desktop performance was 95, 100 and 100. Accessibility, Best Practices and SEO were 100 in every run. Each translated toolbar is present before the agent window opens. Its icons and the centered connection action were also inspected on the owner's 390 and 1440 pixel Egypt views. Both had zero horizontal page overflow.

Both public installer scripts and the eight release artifacts matched their local SHA-256 digests over HTTPS. The public installer updated the local V2 projects with their existing resource settings, company and connections. Disposable projects, volumes, image tags and the local QA model process were removed. The owner's Memphis preview remains on its own 20 GiB project disk.

## Foundation audit before Task Tracker

Base `6a60a28`. Audited the V2 bootstrap and its OS templates, manager lifecycle and vault, project disk, server routes, provider clients, build inputs, world catalogue, wizard, workspace and the shared UI components they call. The baseline inventory included 73 production source files under `v2/launch`. The review followed creation, model connection, map entry, chat, direct terminal input, restart and recovery. This is a source audit on a dedicated branch.

| Finding | Change and evidence |
| --- | --- |
| The world loader awaited the first inbox response. A stalled inbox kept the map behind the loading screen. | The world owns scene readiness. The inbox hook owns reads, acknowledgements and polling. A delayed inbox test opens the actual map and agent window before the response is released. The greeting remains available. |
| Sending discarded the POST response, issued another GET and could erase text entered while the message was in flight. | The window accepts the acknowledged view, cancels superseded polls and preserves a newer draft. A browser test deliberately holds the acknowledgement while the player types. |
| Every idle poll reopened seven native archive files. A partial reply followed by a provider error appeared successful. | One archive owner projects immutable display rows on first read. A successful native checkpoint invalidates only its provider. Repeating an idle poll does zero native archive reads. Text and failure status survive together. A temporary disk failure during a terminal checkpoint recovers after reconnecting to the event stream. The retry reads the session and never resubmits the prompt. |
| Connection policy was repeated in the wizard, HTTP handlers and manager. The manager also had two ways to read and decrypt a saved profile. | The provider catalogue names its connection method and grouping. Device, console, model and restore entry points use that contract. A single vault read returns the opened archive and the digest of the exact sealed record. The machine grant and local browser checks keep their original boundaries. |
| The wizard and React shell interpreted workspace navigation independently. Two implementations of the chat composer were starting to diverge. | The wizard owns route changes and gives the active page to the shared shell. The same destination table drives navigation. One composer owns Enter, Shift+Enter, IME handling, the attachment control and send button. The existing agent keeps its draft attachments. The V2 window supplies the capabilities it has. The tracker panel is an optional dependency. |
| Several parts of startup duplicated already available data or obsolete presentation code. | The catalogue embeds the generated template text directly with JSON escaping. New company requests validate their template against the world's starts. Legacy scenarios keep their read path. Removed 14 retired translation keys in each language, obsolete scene styles, an unused native message field and redundant openness of internal session methods. Compared the actual catalogue and provider IDs with the installed baseline: six worlds, eleven templates, seven providers. |
| HTTP startup chose a renderer again to preload it, before the browser's world loader selected the same module. WebKit could keep a failed preload on retry. | The home response checks for a saved company and preloads common resources. Only the world loader requests the selected renderer. Holding the download offline, then restoring it and choosing Retry succeeds in all three browser engines. |

**Ownership for the next slice.** Task Tracker should own the main goal and its ID. Its first acceptance is saving one goal and reading the same ID after a restart. The inbox remains the delivery queue and the native session owns the conversation. The subscriptions screen can consume the existing catalogue and connection status. The manager owns resource settings and rollback. Its 110-line project replacement still covers a single transaction with one project lock.

**Tradeoffs.** The archive projection uses memory proportional to the displayed conversation. The HTTP view still returns the whole conversation. Measure response size and serialization time on long sessions before introducing pagination. The full-source duplicate scan flagged the same three-line JSON initialization idiom in the independent device and provider packages. Neither package needs a dependency on the other. Release creation still requires the generated world assets and the licensed source artwork.

**Verification at `4ca5044`.** All 138 browser cases passed in Chromium, Firefox and WebKit at widths of 390 and 1280 CSS pixels. All 191 tests in the five affected shared chat and agent-window suites passed. Go tests passed with the race detector, Go vet passed, and both the web app and workspace typechecks passed. The repository author check passed lint, types and duplicate analysis. Its selector reported `changed_test_unmapped` and had no coverage-based complexity score, so the affected suites ran directly. Lighthouse 13.8.0 measured mobile performance of 96, 95 and 95 on the isolated Cyberpunk startup company. Desktop performance was 100 on all three runs. Accessibility, Best Practices and SEO were 100 in all six runs.

The normal macOS Docker path used a disposable project, the pinned OpenCode CLI and a deterministic local model endpoint. It covered the wizard, a chat submission, direct terminal input, a new native checkpoint, manager restart and model restoration. Release build checks produced both Linux application architectures and all six manager targets. Native Windows execution was outside this audit. The production source diff adds 79 lines net, including archive recovery and polling lifecycle handling. The test diff adds 173 lines net.

## Public company access and addressed agent mail

The V1 incident was independent of the V2 browser work. A keeper could select re-entry with a recorded sync flag that its lease could no longer renew. The original leader resumed serving after the keeper checked both conditions. The regression ran alongside the entry and takeover suites (47 passing tests). No database promotion or reset was required.

| User journey | Ownership and evidence |
| --- | --- |
| Share a company | Step 3 keeps local creation as its default. The optional online section checks the name, then publishes through the same relay and pinned frpc version as V1. A dedicated guest listener accepts personal sessions. The manager derives a separate wrapping key for the relay credential. Restart restores the address. Confirmed project deletion releases it before discarding the key. The public HTTPS connection terminates on the relay and uses a WSS tunnel to the project. |
| Invite a participant | A one-use, email-bound invitation assigns a department. The project hashes passwords, invitation tokens and session tokens. Every agent read and write checks the viewer. Personal assistants are private to their creator, including among colleagues in the same department. A browser can open its authorized chat and mailbox remotely. Raw terminal access and provider configuration use the local owner connection. |
| Read an addressed letter | Both the shared V1 Inbox panel and the supported native OpenCode client use the same V2 mailbox. The CLI receives a credential for its agent. It can send, pull its own oldest outstanding letters and acknowledge them. Delivery retries preserve a receipt. Conversation history remains in the native provider archive. The chat submission journal and addressed mail have distinct purposes. |
| Inspect the implementation | Changed Go packages passed race tests and vet. The shared Inbox, window and live-update suites passed 45 tests. The normal wizard and themed-field matrix passed 36 cases in Chromium, WebKit and Firefox at 390 and 1280 CSS pixels. A real temporary public address served an invitation and blocked requests for another department's chat, model setup and terminal. Two verified OpenCode sessions exchanged a letter using a deterministic local model. This measures delivery and acknowledgement without benchmarking model latency. |
| Performance and remaining work | The active chat poll returns two mailbox counters from memory. The panel fetches letters when those counters change. A write replaces only the recipient's mailbox. Large mailbox writes still scale with that mailbox's size. Mobile and desktop Lighthouse navigation of the company name step scored 100 in all four categories. The expanded form's accessibility score was 100 on both profiles. Native Windows execution and a V1 versus V2 latency benchmark were outside this run. |

Agents can pull during a turn. Automatically starting an idle agent, recovering a partially handled letter and enforcing a work budget for repeated wakeups are the next communication increment before Task Tracker.

## Shared goal tracker

The first tracker increment goes from a company outcome to one accepted result. The project owns one versioned tracker record on its existing disk. Every theme uses the same navigation target, lazy-loaded screen, goal IDs and read model. The engine, world packs and map simulation keep their existing contracts.

| Acceptance | Implementation and checks |
| --- | --- |
| Keep the company's first goal | The owner can enter it on the tracker, or the orchestrator can create it with its scoped tracker tool. The opening chat reads the same ID and title. A legacy goal is imported once, preserving the complete original text. Restore validates parent order and IDs. A stale edit or failed disk write preserves the acknowledged tree. |
| Review a goal before splitting it | A dedicated, tool-free planning skill uses the selected connected model. It can ask a clarifying question, suggest a criterion for an indivisible goal, or propose independently verifiable outcomes. A revision-bound owner action applies the suggestion. The server validates provider responses. Manual planning also works offline. |
| Track actual work | A durable assignment queues one mailbox notice per reporting round. The assigned agent can read its work and submit evidence. The owner can accept it or send it back with feedback. Previous submissions survive revision. The count is the number of accepted leaves across the subtree. |
| Keep access scoped | The company tree is shared with signed-in members. Company edits, planning and acceptance belong to the owner. Members can report for agents they control. Submission details are limited to the owner and the assigned department. Personal agents are excluded from company assignments. Mail and tracker capabilities use distinct credentials and the same internal RPC transport. |
| Keep one interface | Tests open the Tasks tab in Cyberpunk and the existing Egypt preview, create the same tree, submit and accept a result, reload it and check the narrow layout. Agent terminals and the map stay mounted when a section opens. |
| Remaining scope | Idle agent wakeup, dependency scheduling and pipeline/board projections remain separate increments. Rewriting the subscription management screen follows this tracker slice. |

Verified implementation `1518898` with 36 browser cases in Chromium, Firefox and WebKit at 390 and 1280 pixels. The tests wait for the existing world-ready signal on a cold reload. The desktop and mobile Cyberpunk views were also inspected with a populated tree. The shared component and tracker reference suites passed 154 tests. Go race tests, vet and both TypeScript checks passed. The author selector passed lint and types, found zero duplicate candidates and reported unmapped tests and unavailable coverage. The affected suites ran directly.

Two real OpenCode sessions and a deterministic local model exercised the native tools. The orchestrator created the root, the planning skill asked a question and returned two outcomes, and the owner applied them in the browser. The assigned department agent submitted its result with its own round and credential. Human acceptance advanced the parent to one of two outcomes. A container restart preserved every goal ID, the result, assignment, version and progress. Lighthouse 13.8.0 on the populated Cyberpunk tracker returned 95/100/100/100 on mobile and 100/100/100/100 on desktop in one navigation audit per profile. The eight release artifacts, two public installers and checksum manifest were verified over HTTPS.

## Independent foundation review and low-traffic agent communication

Baseline `9d9aea5`. The independent review covered the complete launch subtree and the V1 components used by the V2 window. Implementation `aedf8a9` restored the shared chat chrome and native work-step presentation, isolated inbox failures, recovered final chat journal writes, bounded browser requests, separated viewing from processing mail and scoped tracker notification retries. Follow-up `6506582` retires obsolete notices when work has already been submitted. One recipient's delivery I/O runs outside the tracker lock. Existing client IDs and single-letter processing receipts remain valid.

The complete findings, module map, code size, provider matrix, limits of the verification and V1 comparison are in the [foundation review](../../docs/superpowers/reviews/2026-12-11-foundation-and-agent-communications.md). Tests cover the actual user flow, receipt persistence, an injected disk error and the ordinary path from eight assignments to eight accepted outcomes with zero automatic letters to the orchestrator. The game engine was outside this change.

## 12 December 2026. Project input and connection readiness

Base `af879d0`. The [delivery plan](../../docs/superpowers/plans/2026-12-10-hornhoof-rewrite.md) tracks B01, B02 and B04. The first local developer trial used isolated copies, protected tests and review of each candidate on one integration branch.

| Risk and acceptance | Reproducer and review |
| --- | --- |
| B01.2, incorrect resource allocation | Before the fix, entering `3%` granted 100% of the Docker capacity, a bare percent sign selected 50% and EOF could accept an incomplete line. `TestMenuResourceProfiles` covers these failures, CRLF, blank defaults and valid shortcuts. One Go input path serves both launchers. |
| B02, unintended navigation | The sign-in and invite browser case now checks self-links, credentials in an address, invalid paths and unsupported schemes before continuing to a fixture destination. The guest handler tests exercise actual department access, invitation reuse and logout. External DNS and a new native Windows session remain separate checks. |
| B04.1, integrity of sealed profiles | An unknown quota window became an ordinary usage limit. A short browser envelope could overwrite a valid profile. The shared prefix inspector is used when saving and listing. The machine authenticates ciphertext on restore. Tests cover minimum sizes, invalid windows, unknown versions and damaged records among healthy providers. Real disk read errors still fail the request. |
| B04.2, misleading availability | The original status conflated a saved sign-in and an active chat model. The API now reports active model IDs and malformed profile IDs without returning secrets. A shared selector covers restart, unavailable, pending and limited states. Browser fixtures verify both languages and the same mounted map. Live subscription authorization and personal CLI support remain separate. |

The source check prepared generated assets and passed Node tests, Go race tests and Go vet. The ARM64 macOS candidate `cc5e686ec7d43c48` passed all 186 Chromium, Firefox and WebKit cases at 390 and 1280 pixels and the Docker manager suite. Browser opening was suppressed for the manager exercise. Two projects used independent 20 and 40 GiB limits. The container, image, volume and network inventories matched after cleanup.

Three cold Lighthouse runs per profile on the local Cyberpunk connections page scored 95/100/100/100 on mobile and 100/100/100/100 on desktop. The built installer scored 100/100/100/60 on both profiles with the intentional noindex. This is local candidate evidence. Production publication and full repository release CI remain pending.

### B01 and B02 entry checks

Starting at `57a89f5`, three failing examples were reproduced independently in the reviewer checkout and on the local developer machine. The isolated runner completed all three on their first attempts in 81.8 seconds. The reviewer applied the original three one-line changes after checking the pinned base and the file list.

- B01.1, argument dispatch. Windows used to show help for `create help 50`. PowerShell now checks for exactly one help argument and supports `-h`. The test stops before provisioning Docker. PowerShell 7.7.1 on macOS passed. Native Windows with Docker Desktop remains pending.
- B01.2, project identity. The name validator rejects incomplete UTF-8 input before key generation. Tests preserve valid 80-code-point names and reject 81 characters.
- B02.3, invitation navigation. A literal encoded slash passed the old path check. Validate one unreserved token and preserve ordinary sign-in. The browser invitation case and the Node table passed.
- Verification isolation. Inherited candidate variables caused source tests to launch real Docker lifecycle tests. Last-project deletion could reclaim the image before the rollback test. The source stage now clears those test variables. The candidate stage retains a stopped reference during the run. A repeat with candidate variables exported passed the source checks and the isolated manager suite, including rollback. The QA image was removed after verification.

### B02 and B03 request recovery

Base `56a1621`. Four browser failures covered a stalled startup read, a lost company creation response, a stalled login and a delayed address check. Reuse the existing request deadline, keep the draft, unlock the controls on failure, never retry a write automatically and reject an obsolete result before navigation. The reviewer condensed three copies of the same stale-address guard to one decision after the asynchronous work.

The original developer batch stopped because the isolated test fixture reused the previous test's request list. Its first candidate was preserved at `dfed3aea` in the lab. Resetting only that list per case yielded both expected failures on the old code and both passes on the candidate. The independent Docker browser checks remain the acceptance criteria.

### Architecture checks before integration

`bash v2/launch/verify.sh source` includes [architecture.test.mjs](architecture.test.mjs) via the Node test suite. The Go test reads resolved package imports. The manager shares the company-name and subscription contracts. Domain packages stay independent of process, filesystem and HTTP implementations. The browser test follows the startup dependency graph and keeps the game engine, heavy terminal, Inbox and tracker screen out of shared startup. The reviewer controls these checks and applies them to the combined tree before acceptance.

In a disposable copy the checks rejected a direct dependency from the manager to the project disk, HTTP in the tracker, a cycle between the picker and subscription code, eager loading of the tracker, and an Egypt renderer import in the schematic. The unmodified dependency graph passed. These tests do not detect poor responsibility boundaries inside a package, redundant abstractions, long functions or runtime imports assembled from strings. Inspect each changed function and actual network requests. Use the author check for duplicate candidates and record any missing coverage or complexity results explicitly.

All six Node checks, the PowerShell argument test, Go race tests and Go vet passed. The combined branch passed 72 targeted Playwright cases covering the wizard and request recovery in three browsers and two widths. A positive retry after losing a real creation response reopened the original company ID.

### B04.2 Change model format and retry a stalled connection

Base `6e5fe83`. The local worker changed the two provider forms. The original local endpoint did not follow the chosen protocol, a custom address could be overwritten, and a stalled request left controls disabled. The approved behavior retains a custom endpoint, changes only the exact built-in defaults, waits longer than the server's model timeout, and releases the form before an explicit retry.

The first integrated run failed two WebKit cases even though the worker's tests passed. The reviewer reproduced the failure with a combined user cancellation and timeout signal. Keeping that signal through the shared response check and testing cancellation before returning fixed both cases. All 90 selected browser checks passed on the rebuilt image. The model and device replies were simulated. Native account login, job completion and credential restoration across restart require their own evidence.

The source gate now type-checks the launch workspace under the repository's strict base configuration. Running the repository's additional type-aware lint rules directly also identified 14 existing promise callback findings. They are tracked under B05 through B07 in the delivery plan.

### B02.4 Accept an invitation after a temporary refusal

Base `ffd38e7`. The old handler persisted a member and consumed the invitation before login could refuse a session. The regression test failed after the 429 response because the record changed. The new handler uses the same login budget and session creation as password sign-in. It persists membership, invitation consumption and the session in one write. The reviewer retained the HTTP cookie boundary and resets failed-attempt bookkeeping only after the write succeeds.

The first worker patch passed the behavior test but duplicated the budget and session code. The review fixture detected both duplicate implementations. The worker then extracted the shared decisions. The integration branch passed the Go race suite, vet, TypeScript, Node and the PowerShell argument checks. A local TLS fixture used the real public handler and project disk. At 390 and 1280 pixels, Chromium, Firefox and WebKit each received 429, then a simulated 507 write failure, then 204 on the same link. Each saw the assigned department, denied access to owner connections, signed out and signed back in as the same person. This does not exercise public DNS or the external tunnel.

### B04.1 Restore a working local model after a rejected replacement

On `ffd38e7`, a temporary manager project connected a local model through the browser. A deterministic HTTP provider accepted the first key and rejected a replacement with 401. After a real Docker restart, the manager restored the original encrypted profile and a fresh OpenCode session returned the fixture's streamed reply in the browser. The project and image were removed. No personal cloud sign-in was involved.

### B02.4 Verify external entry and expiry

The launch files in `42bbd7e` match `75fbe3f`. A disposable Docker project published a random temporary company address using the existing relay. From a separate Mac over HTTPS, an anonymous read returned 401, a one-use invitation established the correct department, owner connections returned 403, and logout revoked the session. Reusing the invitation failed. Normal password sign-in restored the same member ID. The address was released, checked for availability and the project deleted. This exercise used synthetic identities and a second-machine HTTP client. The earlier six browser checks ran on a local HTTPS fixture.

An independent Go race test advanced just the stored test invitation past expiry. The expired token was rejected without a new account or session. Only the newly issued invitation succeeded, exactly once. Failed sign-out recovery is still pending. The experimental navigation change was kept outside the branch.

### B01.1 Mac acceptance package and interrupted installation

The Mac handoff uses the ARM64 release built at `42bbd7e`, native manager digest `705f5b3f7b937a02` and Docker root filesystem digest `ad5e181908b686a5` (prefixes). The offline review launcher verifies bundled files. The public path still referenced the older `c39ffaa2a5e9a839` image at handoff. The package does not replace the published release or the installed manager.

The worker supplied the shell recovery cases. Review combined repeated setup and ran each failed operation followed by a valid retry. On macOS and in a network-disabled Linux ARM64 container, the Bash template passed five cases covering clean install and cache, unavailable daemon, interrupted download, invalid checksum and cancellation during download. Fixtures substitute Docker and network operations. Previous bytes remain intact with no temporary download. A separate native Docker Desktop exercise passed project creation, persisted data, limits, update, rollback and exact deletion. An occupied port and a stopped project's port were skipped. An isolated legacy Compose fixture retained its files and named volume after deletion.

The final package in Downloads ran through an interactive pseudo-terminal. Its browser opener was recorded and Chromium loaded Get Started at that address. The project survived stop, start, restart, open and cancelled deletion. Exact confirmation removed the test project, and the image and test volume were absent afterward. The full source gate passed. Apple silicon owner acceptance is pending. Native Windows remains required before release under task 1526.

### B02.4 Recover from a failed sign-out

Base `124a003`. The browser regression failed on the previous image because the menu gave no feedback after a 503. The access module now owns the sign-out request and deadline. The menu disables repeated clicks while waiting, reports the localized failure, preserves the map and redirects only after success. The reusable Docker fixture now serves the original picker suite and the account test.

The revised worker batch finished three tasks in 725 seconds, including the Playwright regression. Its preliminary prototype had failed type checking and remained outside the branch. The combined tree passed the source checks, navigation's five type-aware lint rules and 60 targeted browser cases. In a separate HTTPS fixture all six browser and viewport combinations kept the session and map through a timeout and 503, then invalidated the real cookie on retry. The Russian mobile case also passed. The test server injected the two outages. No live production account was used.

### B01.2 and B01.4 Repeated actions in one terminal

Base `ee7fee0`. The original menu returned after one action. It sorted modern and legacy projects separately by name. An independent fixture failed on a second stop, invalid selection recovery and a recreated container that appeared newer than its disk. The final worker patch for ordering initially collided with the name of the protected test. Running both under distinct names verified the behavior. The reviewer restored profile percentages and separated Docker date loading from presentation and pure sorting.

The manager refreshes its snapshot for each interactive selection and dispatches the displayed project. Explicit commands keep their single-operation contract. One volume inspection obtains stable timestamps for disk-backed projects. Legacy or unavailable disk dates fall back to container creation. Ties use the project name. A menu may be closed with Q or EOF. An incomplete line cannot act as confirmation.

The source gate, additional isolated menu checks and real Docker manager suite passed. In a terminal session the Mac review launcher created two independent projects, verified newest-first numbering, changed an older project's resources, stopped, started and restarted projects, cancelled a deletion and closed the terminal. Both health endpoints still returned success. Reopening the same launcher, confirming both test deletions and entering Q succeeded. The final package was tested from Downloads. No test containers, volumes, networks or candidate image remained. Owner projects were left alone. Windows host testing is still required before release.

For `e3aca01` the repository author selector also chose 15 Node disk-maintenance files and three protocol files. On macOS the Node set had 42 failures, including use of a GNU removal option unavailable on this host. Replaying the exact file lists with the locked dependencies and product Vitest configuration in Linux ARM64 as the unprivileged Node user passed 302 Node and 51 protocol checks. One root-only case was skipped. This separate verification leaves the host-specific author check and its missing coverage adapter visible. Release CI is still required.

### B03.2 and B03.3 Resume setup with the intended visibility

Base `928301b`. The browser truncated 80 non-BMP characters to 40, allowed an 80-byte password to proceed and silently lost sharing after a reload. The local developer supplied the form changes and two Playwright cases. Independent checks caught stale address replies, password edits during a request and an empty value re-enabling a disabled option. The reviewer grouped invalidation in the existing fieldset, kept validity until the next edit and strengthened the storage and reload assertions.

The name field now follows the server's 80-code-point limit. A new owner password needs 12 characters and no more than 72 UTF-8 bytes. Existing sign-in behavior is unchanged. The draft stores the public address only for an opted-in user. The access module requires a new check after reload or edits. Password and email are excluded from the wizard draft. On opt-out, the password and address choice are discarded. The company creation handler remains the sole writer.

The original Docker build failed both new browser tests. The candidate passed nine independent form checks, 114 selected Playwright cases, the launch source gate and the PowerShell dispatch test. A local simulated 503 left the same company usable after reload on desktop Chromium and phone WebKit. A separate disposable company was created once and published once through the real wizard after reload. A second Mac joined and signed back in with the same member ID. The public address was released and the test project removed. No existing company was changed.

The Mac package uses image `cd7bebf3d1ef902a` and the same `15eda87d6439cf08` manager. The terminal's suggested name, a renamed company, the Startup template, an empty initial goal and cleanup were verified. The restored name and sharing screen scored 100/100/100/100 on three mobile and three desktop Lighthouse runs. Each run used a fresh browser and cleared the HTTP cache while retaining the non-secret setup draft. Native Windows, owner acceptance and final release validation remain separate.

## Named connections and account isolation, 12 December 2026

Base `ce9255e`. B04 storage and sign-in checkpoint. Two registered profiles of one provider must survive restart without sharing credentials, activity, or chat archives. The project catalog owns labels and IDs. The host opens sealed profiles and checks the complete ID. The login adapter uses the underlying provider for the verified client. Existing default profiles keep their original format.

- Independent tests first reproduced a missing named history, a panic on a damaged catalog, a saved name containing only spaces, and a legacy archive opening under another ID. After review, the merged source passed the tagged storage and route checks with the race detector across all eight Go packages. The tests use disposable disks and local client fixtures.
- The four registration guards now share one check. The provider ID and login method use one resolver. Restart tests cover two profiles in the same room and isolation between agents. The browser module checks reproduced an extra request on closing the sheet and stale choice IDs after reordering. All three form checks passed after repair.
- The source pipeline passed TypeScript, 11 Node tests including module boundaries, PowerShell argument checks, Go race tests and vet. Live account approval, the owner-facing enrollment flow, agent assignment, browser layout and release checks remain separate B04 work. No production rollout or migration.

## Choosing a connection per agent, 12 December 2026

Base `d257546`. High-risk routing and credential isolation. A local owner can add a named connection for the selected provider in Subscriptions & API and select it in an agent card. The server keeps one choice per agent, independent of the queue and the credential archive. An unavailable choice stays selected. A fresh message, a terminal attachment and an orchestrator planning request must not switch to another account. An explicit choice can repair a damaged preference.

| Reproduced case | Evidence |
| --- | --- |
| The old form could keep the previous key during a slow catalog refresh. A stale response to an assignment could also replace newer messages. | Immediately select the server descriptor, reset the form and apply the preference to the most recent conversation. Independent checks delayed both requests. The browser regression checks duplicate names, switching and reopening. |
| Two local accounts lost their assignment on restart. Other requests could bypass a saved choice. | The protected Go checks exercised stale input, an unavailable choice, cross-agent access, tracker and terminal routing, disk failure, recovery and explicit switching. The merged tree passed all eight packages with the race detector. |
| A native sign-in helper could fail to start when the old container limit of 64 included the provider threads. | The Mac Docker run reproduced a failed control command with two OpenCode sessions and a terminal. The manager now budgets 256 PIDs per new or reapplied project. The real lifecycle test inspects that limit, CPU, memory and isolation. No running user project was reconfigured. This does not establish a maximum number of agents. |
| Slow loading of the approved heading font moved the connection cards by 33 pixels. | A matching serif fallback kept their vertical coordinate unchanged before and after the font loaded at 360, 375, 390 and 414 CSS pixels. |

The ARM64 candidate `405ff1d0a59b0d4c` passed 78 selected browser cases in Chromium, Firefox and WebKit at phone and desktop widths. The source pipeline, manager suite and the separate race checks passed. Lighthouse on the connection page scored 95/100/100/100 on mobile and 100/100/100/100 on desktop.

The end-to-end check used the real Docker manager, OpenCode, browser terminal and two local model fixtures with separate credentials. A Node client saw a failed read at the restart boundary. A fresh HTTP connection after restart confirmed the saved choices and planner. Direct terminal input appeared in chat, both agents used their selected endpoints and manager deletion succeeded. Personal provider approvals, the remaining management controls and native Windows verification are still pending.

## Confirming a disconnect, 12 December 2026

Base `556f630`. A local owner can disconnect the selected saved credential from Subscriptions & API. The name, agent preferences and history remain available for deliberate reconnection. No remote account or subscription is cancelled.

- The initial check accepted a stale confirmation after another agent chose the account. A fresh receipt now covers the full account ID, the sealed record digest and the ordered agent IDs. Only the local owner can preview and confirm. The server checks the receipt and removes one file under the same write lock as assignment changes. A failed disk operation leaves the existing runtime available.
- Preview used to construct a chat room for every agent. Reading the saved preference directly avoids this work and leaves the transcript untouched. A malformed choice prevents an incomplete preview.
- During a new sign-in a disconnect could remove the old profile before a late write restored it. Device and model checks register the active account. The native manager announces a sign-in before it reads any existing archive. Separate tests exercised refusal, cancellation, disk failure, interrupted verification and repeated concurrent assignment and removal.
- The first WebKit fixture fetched the catalog during teardown. Moving the read before navigation eliminated its connection reset. The mobile task label could override inherited visibility. One shared rule now hides the chat controls behind every sheet while keeping the scene mounted. Keyboard focus lands on Cancel and returns to the opener.

The ARM64 candidate `b5029d7e94dce041` passed the source pipeline, eight Go packages with the additional review checks under the race detector, the Docker manager tests and 84 selected browser scenarios. Six further Russian keyboard and long-label cases ran on Chromium, WebKit and Firefox at 390 and 1280 pixels. Subscription page Lighthouse results were 95/100/100/100 mobile and 100/100/100/100 desktop.

Two local HTTP fixtures with distinct credentials exercised the real app, Docker manager and OpenCode. Disconnecting during a check, after credential replacement or after reassignment returned a conflict. Cancellation retained both connections. Confirmed removal and a cold restart kept the other connection ready, preserved conversation history and rejected a silent provider switch. Personal sign-in approvals and native Windows testing remain separate.

## Screen and module audit, 12 December 2026

Base `ebe04b9`. Inspecting the code for the owner review identified two tests missing from the old gates. The module inventory and the page reference belong in the [rewrite plan](../../docs/superpowers/plans/2026-12-10-hornhoof-rewrite.md#frontend-ownership-and-review-checkpoints).

- The existing architecture checks passed the Go package graph and the initial browser imports. They did not cover a page taking over the wizard, or method-level effects inside the server package. The workspace used one global navigation, with one set of unique markup IDs. It also moved the wizard step into the workspace. This is a failed B04 page boundary even though the credential actions worked.
- The language component is shared, but the workspace header controller directly locates a wizard header and moves that control. Move placement to the caller or an explicit slot under the shell ownership check. Keep one selector and no hidden duplicate controls.
- A reproducible B04/B07 defect was a GET of the task tracker marking a pending conversation as interrupted. The tracker was asking a chat room to open its journal just to obtain the allowed provider. The protected test failed on the base. Qwen changed the tracker and terminal to read the saved selection without loading the inbox. The first draft panicked with a missing catalog. The second draft rejected unavailable providers. The race suite, Vet, stale choice, damaged catalog and unchanged-transcript checks passed.
- The full launch source duplicate scan identified two structural matches. The department lookup and goal child lookup use the same short loop over different records. The signed client manifest and the provider catalog both decode embedded JSON at startup. No shared business decision justifies coupling those packages.
- The schematic still has open visual defects recorded under B05.1. OpenCode verification does not establish native provider support. Release readiness remains subject to the milestone checks.

## Full subscriptions page, 12 December 2026

Base `46e9906`. The old B04 path moved the setup page into the company sheet. The new architecture test failed on this behavior. The setup step now owns its navigation. The subscriptions screen is a separate lazy child of the same workspace. Both hosts mount the connections module's neutral controls with different configuration. The shared language selector is placed by the caller. No subscriptions-specific header, account menu or renderer is created.

The build `db6d4fc93262b6d6` passed 114 selected Playwright cases, the Docker manager suite, source checks and typed lint. The combined tests include language switching, the five setup steps, connection controls, device recovery, retained camera, tracker and chat. Ten subscription visits kept the original map and navigation nodes. The browser recorded one catalog and one assignment request per visit. The measured document and window listener count was stable after warmup. This is a targeted lifetime check, not proof of zero memory leaks.

The reference fixture at 1512 by 706 CSS pixels placed the heading at x=32 and y=87 and the table at x=33 and y=361. The populated table uses the original SortTable, search, counted filters, provider marks and nine columns. The fixture also ran at 390 pixels and in Russian. The measured geometry includes test accounts, limits, roles, multiple machines and usage. The real owner preview stayed empty without connected accounts. The Docker check used two local model fixtures, changed the agent connection, exercised the detail card and checked disconnection and restart.

Mobile Lighthouse measured 93 for performance and 100 for the remaining three categories on the subscriptions route. Desktop measured 100 in all four categories. Mobile performance needs further work against the 95 target. The original provider controls, live telemetry, cross-machine assignments and final owner acceptance remain separate gates.
