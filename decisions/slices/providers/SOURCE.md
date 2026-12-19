# Hornhoof provider connections

The integrated wizard imports `ProviderLink` and the chat helpers from this slice. The host selects a local endpoint or the explicit machine route. It persists the opaque profile ID in the assignment. The profile registry never stores a login URL, confirmation code, API key or model reply.

## Provenance

- The reference for profile selection, sign-in cancellation and late updates is Hornhoof V2, `workspace/subscriptions/b04-signin`. The provider-specific CLI boundary follows `infrastructure/b04-client/claude_adapter.go`, `console.go` and `claude_reply.go`. The legacy tab layout retains the Hornhoof V2 license in `src/platform/web/public/licenses/hornhoof-v2-LICENSE.txt`.
- The launch image supplies the pinned Codex client and Claude Code 2.1.341. The Claude command options were checked against that release's help and the [official CLI reference](https://code.claude.com/docs/en/cli-reference). The [sign-in flow](https://code.claude.com/docs/en/authentication) uses the official provider's page and an optional one-time confirmation entered into the running client.

## Runtime boundary

The local owner starts authentication explicitly. A pending operation belongs to one profile and one attempt. Its private staging directory becomes the profile home only after the CLI confirms subscription authentication. A cancelled or expired attempt discards its staging directory. Claude profiles use `HORNHOOF_PRIVATE_DIR/provider/claude` when configured. A development server without a separate private volume uses the provider storage directory. The development executable override is `HORNHOOF_CLAUDE_BIN` and must be an absolute path.

Claude receives prompts through stdin, with built-in tools, external MCP tools, hooks, slash commands and browser integration disabled. Each invocation gets an empty work directory. Only the successful model result is returned, and the CLI receives at most twelve earlier messages. Local weekly accounting counts attempts and does not measure monetary cost. A successful login confirms authentication. Model availability and remaining usage depend on the account. The wizard does not send a billable test message.

The wizard holds a new subscription in memory until the CLI confirms it. Only the initiating form sees that candidate in the response to its creation request. The directory excludes unverified profiles. Existing profile IDs and counters survive migration, including the standalone Codex home named `main`.

The [Claude CLI stream](https://code.claude.com/docs/en/headless#stream-responses) supplies the answer and may include a [rate limit event](https://code.claude.com/docs/en/agent-sdk/python#ratelimitinfo). Only overall five-hour and seven-day windows with an explicit usage fraction and future reset are eligible. The server keeps these figures in memory by profile for up to 15 minutes or until reset. `GET /rates` requires one `X-Hornhoof-Profile` header. Missing or expired figures are unavailable. Viewing usage never starts a Claude turn.

Requests accept an instruction up to 24,000 Unicode characters and a total JSON payload of 65,536 bytes. The browser drops the oldest history first and reports oversized instructions before sending.

The bundled checks use temporary fixture CLIs. They cover repeated cancellation, login, migration, status, model options, an unsuccessful renewal, deliberate profile deletion and bounded machine routing without sending any prompts to a live service.

## V2 clients and sessions

The integrated form also follows Hornhoof V2 revision `1b5eb2d`, including `b04-connect/model-setup.js`, `b04-signin/device-login.js` and the official sign-in boundaries from `infrastructure/b04-client`. A device flow can resume in the same tab. Only its attempt reference is retained. The verification URL and one-time code remain inside the form.

Kimi runs the mandatory official Kimi 2.10 Node.js CLI directly from Rust with a text-only agent and an empty skills folder—with no bridge to any older product, no JS business logic, and no custom IPC. Per `target/reference/pinned-help.txt`, Kimi 2.10 prompt mode only accepts `-p, --prompt <prompt>` and provides no built-in stdin or prompt-file option; a 4-line constant ESM entrypoint reads stdin into in-process `process.argv` before importing the official Kimi CLI so plaintext prompts never appear in OS argv, runtime env, or disk logs. Antigravity uses Google sign-in with manual code entry and CLI status verification. The model turn runs in plan mode in a sandbox with slash commands disabled.

OpenCode handles GLM, private endpoints, local models and existing OpenAI API profiles directly inside the native Rust runtime (`runtime/`). Endpoint normalization is runtime-aware: inside a Linux container (`/.dockerenv`), `localhost`, `127.0.0.1`, and `[::1]` for `local_model` rewrite to `host.docker.internal`; on native hosts (such as macOS), literal `localhost`, `127.0.0.1`, and `[::1]` are preserved exclusively for owner-selected `local_model`, with `localhost` pinned directly to exact loopback (`127.0.0.1` / `::1`). All other hostnames use one-shot DNS resolution filtered by strict local-vs-public IP policy (denying link-local/metadata and other loopbacks such as `127.0.0.11`), with redirects and proxies disabled. The runtime seals credentials and session checkpoints with HKDF-SHA256 + AES-256-GCM in owner-only private storage, relays provider traffic through a per-session loopback gateway so upstream keys never enter `opencode serve`, and gates launches on `app_core::pause`, `app_core::activity`, and storage headroom. Dropped or cancelled calls abort upstream turns and never overwrite sealed profiles or checkpoints. Only the user's explicit Test and connect action initiates a short ephemeral OpenCode probe. Its cost depends on the provider. The wizard never sends paid verification turns for subscriptions.

The terminal observes an existing agent and profile. OpenCode attaches via a private read-only `tmux` control-mode session (`default-shell /bin/false`, redacted output, no input channel). Other clients expose a read-only buffer of actual visible dialogue from the same invocation, discarding non-message events. The local conversation history is bounded in memory and disappears when the server restarts. Neither terminal reads nor attachment initiate another model request.
