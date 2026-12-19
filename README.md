# Hornhoof

```text
decisions/             Plans, design decisions and acceptance criteria
standard/              Architecture rules, templates and checks
stack/                 Build tools, packaging and deployment
src/                   Application source code
├── app/<target>/      Entry points, routing and dependency wiring
├── platform/          Shared services, libraries and UI components
└── slices/<feature>/  One folder per feature
    ├── contract/      Public types, commands and events
    ├── logic/         Business rules, permissions and state changes
    ├── ui/<target>/   Screens, styles and assets
    └── tests/         Behavior, error cases and contract tests
```
