# World packs

Each directory owns one catalog entry, its preview sources, assets and theme. The picker discovers the directories, sorts by order, renders the same card for each entry, and stores the chosen ID and language on this device. It adds search at nine entries.

Each pack scopes its tokens and surface styles to its own root selector. Shared navigation, layout, selection and keyboard behavior live in `ui/`. A pack may name an approved source skin to inherit its tokens. The Egypt pack also imports the artist kit's image, slice, size and repeat settings from its manifest.

Run `python3 v2/launch/build.py OUTPUT` from the repository to build an installer release. The build uses Go, Node.js 22.6 or newer, FFmpeg and cwebp. `HORNHOOF_ARTWORK` selects the local licensed art collection and defaults to `~/HornhoofArtWork`. Generated `art/` directories are embedded for offline use and excluded from Git. The Cyberpunk thumbnail comes from the shipped map recording. The Egypt thumbnail uses the design team's city reference and the interface uses its Egypt Papyrus kit.

The world picker uses the approved whole-city reference for Egypt. Step four displays one large, responsive first-day preview above its description and compact template selectors. Both sizes of a template picture depict the same map, and the saved company opens on the full-viewport map after the chosen world is ready. Every template starts with an orchestrator. Its departments and product annexes come from the protocol catalogue. Earlier projects with a separately saved scene retain their original picture.

Cyberpunk images are captures of the shipped map in both languages. To refresh them, start Vite in browser-test mode on loopback port 14687 and run the repository's tsx binary on `worlds/cyberpunk/capture.ts` from this directory. The Egypt build places the licensed building sprites and the pharaoh's first idle frame on the approved Nile bank. See each pack's `assets.json` for its visual sources.


A plain world uses the schematic renderer automatically. A game pack sets `engine: true` in `world.json` and supplies `runtime.js`. Its `open` function resolves when the scene is usable and returns camera controls and a disposer. An optional `focusAgent` places the orchestrator in the visible part of the canvas. The shell owns loading, navigation, overlays and the agent window for every pack. The wizard loads previews only. Runtime art comes from the pack's build manifest.

Catalogue-only worlds set `availability: "soon"` and ship one `preview.webp`. Starship, Matrix, Ancient Rome and Cyberpunk 3D use generated illustrations. They have no runtime or start templates. Egypt sets `availability: "preview"`. Existing companies can reopen their world. Only the Docker owner can enable creation in an installed preview pack by setting `HORNHOOF_PREVIEW_WORLD` for a private test container.
