# World packs

Each directory owns one catalog entry, its preview sources, assets and theme. The picker discovers the directories, sorts by order, renders the same card for each entry, and stores the chosen ID and language on this device. It adds search at nine entries.

Each pack scopes its tokens and surface styles to its own root selector. Shared navigation, layout, selection and keyboard behavior live in `ui/`. A pack may name an approved source skin to inherit its tokens. The Egypt pack also imports the artist kit's image, slice, size and repeat settings from its manifest.

Run `python3 v2/launch/build.py OUTPUT` from the repository to build an installer release. The build uses Go, Node.js 22.6 or newer, FFmpeg and cwebp. `HORNHOOF_ARTWORK` selects the local licensed art collection and defaults to `~/HornhoofArtWork`. Generated `art/` directories are embedded for offline use and excluded from Git. The Cyberpunk thumbnail comes from the shipped map recording. The Egypt thumbnail uses the design team's city reference and the interface uses its Egypt Papyrus kit.

Each world lists its starting scenarios in `world.json`. A scenario has a stable ID within its world, localized names and descriptions, and artwork filenames. The same artwork appears in the card and the opening scene. Only the selected world's scenario images load. The Cyberpunk scenes are captures of the existing map component with two or four empty departments in English and Russian. The Egypt pack derives two views from the approved city reference. Each pack supplies the localized naming and type prompts. The company record stores its stable ID, name and selected world/scenario pair. The first orchestrator conversation owns the goal prompt.
