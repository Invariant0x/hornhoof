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

В Hornhoof команда, задачи и переписка доступны без корабля. Мостик использует данные общего приложения через его публичные контракты.

## Работа со срезами

```sh
npm run feature -- list
npm run check -- shared/crew
npm run check -- directions/ship/flight
npm run check -- canon
```

Передавайте массив задач через stdin в `npm run feature -- plan -`. Для реализации передайте тот же массив в `npm run feature -- apply -`.

```json
[
  {"id":"shared/reports","title":"Отчёты","acceptance":["Участник открывает отчёт своей команды."]},
  {"id":"directions/ship/briefing","title":"Сводка","screen":false,"after":["shared/reports"],"acceptance":["Сервер возвращает сводку по доступным отчётам."]}
]
```

Каждый элемент задаёт полный ID, заголовок и критерии. В `after` укажите только необходимые зависимости внутри этой партии. Поле `screen: false` оставляет серверную точку входа и её проверку. Для одного такого среза доступна команда `npm run feature -- add shared/reports --no-screen`.

Подробнее о проверках и расположении кода см. в [стандарте проекта](standard/README.md) и [памятке исполнителя](AGENTS.md).
