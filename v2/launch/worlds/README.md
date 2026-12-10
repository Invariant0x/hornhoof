# World packs

Each directory owns one catalog entry, its preview sources, assets and theme. The picker discovers the directories, sorts by order, renders the same card for each entry, and stores the chosen ID and language on this device. It adds search at nine entries.

Each pack scopes its tokens and surface styles to its own root selector. Shared navigation, layout, selection and keyboard behavior live in `ui/`. A pack may name an approved source skin to inherit its tokens. The Egypt pack also imports the artist kit's image, slice, size and repeat settings from its manifest.

Run `python3 v2/launch/build.py OUTPUT` from the repository to build an installer release. The build uses Go, Node.js 22.6 or newer, FFmpeg and cwebp. `HORNHOOF_ARTWORK` selects the local licensed art collection and defaults to `~/HornhoofArtWork`. Generated `art/` directories are embedded for offline use and excluded from Git. The Cyberpunk thumbnail comes from the shipped map recording. The Egypt thumbnail uses the design team's city reference and the interface uses its Egypt Papyrus kit.
