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
