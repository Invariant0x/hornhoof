# Hornhoof

```text
decisions/             Plans, design decisions and acceptance criteria
standard/              Architecture rules, templates and checks
stack/                 Build tools, packaging and deployment
src/                   Application source code
├── app/<target>/      Entry points, routing and dependency wiring
├── platform/          Shared services, libraries and UI components
└── slices/
    ├── shared/<name>/                 Application features
    └── directions/<direction>/<name>/ Direction-specific features
```

The path below `src/slices/` is the full `id` from `feature.json`. Each slice owns its logic, optional public contracts, screens and tests. Shared slices stay independent of every direction. A direction can use declared public interfaces in shared slices and its own direction.

In Hornhoof the team, tasks and chat work without a ship. The bridge uses the common app data through its public contracts.

## Installation

Needs Docker (the Windows installer adds it). Download your system's file from the [release](https://github.com/Invariant0x/hornhoof/releases/latest) and run it with the version:

- macOS: `sh ~/Downloads/hornhoof-<version>-macos-arm64.sh` (Intel: `macos-amd64`)
- Linux: `sh ~/Downloads/hornhoof-<version>-linux-amd64.sh` (ARM: `linux-arm64`)
- Windows: `powershell -ExecutionPolicy Bypass -File $HOME\Downloads\hornhoof-<version>-windows-amd64.ps1` (ARM: `windows-arm64`)

On Debian 13 and fresh Ubuntu, from 2.0.0 run the installer again: an in-app update keeps container settings.

## Working with slices

```sh
npm run feature -- list
npm run check -- shared/crew
npm run check -- directions/ship/flight
npm run check -- canon
```

Pass a task array through stdin to `npm run feature -- plan -`, and to implement it, to `npm run feature -- apply -`.

```json
[
  {"id":"shared/reports","title":"Reports","acceptance":["A member opens their team's report."]},
  {"id":"directions/ship/briefing","title":"Briefing","screen":false,"after":["shared/reports"],"acceptance":["The server returns a summary of available reports."]}
]
```

Each item sets a full ID, title and criteria. List in `after` only needed dependencies within this batch. `screen: false` keeps a server entry point and its check. For one such slice use `npm run feature -- add shared/reports --no-screen`.

More on checks and code layout: the [project standard](standard/README.md) and [contributor notes](AGENTS.md).

## License

Hornhoof is under the MIT license. The core, AICore, is not: `src/platform/server/aicore/aicore.wasm` and the `aicore-*` files of a release are compiled and may be used only as part of Hornhoof, under the [license beside the file](src/platform/server/aicore/LICENSE).
