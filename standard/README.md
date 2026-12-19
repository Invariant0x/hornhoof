# standard — канон проекта

Версия канона — в файле [`VERSION`](VERSION). Здесь лежит всё, что делает дерево проекта единым: карта, генератор, механические проверки. Проверки входят в `npm test` (`npm run check -- all`); глушить предупреждения нельзя.

Канон обязателен для каждого нового проекта, созданного системой: решение владельца M03, `decisions/canon-for-projects.md` в репозитории Hornhoof. Генератор, проверки и памятка берут правила из одного источника.

## Карта дерева

```
standard/                канон: VERSION, эта карта, генератор и шаблон, проверки
decisions/               FEATURES.md, PLAN.md, ROADMAP.md, planning/, slices/<имя>/ (рабочие заметки срезов)
stack/                   docker/, kit/ (установщик), vite.config.mjs, bridge/ (сборка «Bridge»), art/ (инструменты моделей)
src/app/server/          крейт app-server: main.rs, build.rs, маршруты и порты
src/app/web/             веб-клиент: index.html, main.tsx и склейка экранов
src/app/launcher/        крейт launcher: CLI установщика
src/platform/core/       крейт app_core
src/platform/resources/  крейт hornhoof-resources
src/platform/server/     крейт app-platform: документы, сессии, хранение, работа, операции владельцев, Catalog
src/platform/web/        общий клиентский слой: api.ts, contract.ts (@contract), ui/, shell.css, public/
src/slices/<имя>/        срезы
```

Корень содержит только: `Cargo.toml`, `Cargo.lock`, `package.json`, `package-lock.json`, `tsconfig.json`, `.gitignore`, `.dockerignore`, `AGENTS.md`, `ARCHITECTURE.md`, `README.md`.

<!-- canon:begin -->
Раздел сгенерирован из `standard/canon/rules.json`; правьте правила там и запустите `node standard/memo.mjs --write`.

### Карта дерева

Корень проекта вида `web-server`: `project.json`, `access.json`, `Cargo.toml`, `Cargo.lock`, `package.json`, `package-lock.json`, `tsconfig.json`, `.gitignore`, `.dockerignore`, `AGENTS.md`, `ARCHITECTURE.md`, `README.md`; папки `standard`, `decisions`, `runs`, `stack`, `src`. Продукты сборки (`.git`, `node_modules`, `target`, `dist`, `.history`) в дерево не входят.

| Папка | Допустимо внутри |
| --- | --- |
| `src` | `app`, `platform`, `slices`, `external` |
| `src/app` | `server`, `web`, `launcher` |
| `src/platform` | `core`, `resources`, `server`, `web` |

### Узлы среза

| Узел | Адрес | Роль | Обязательность |
| --- | --- | --- | --- |
| `feature.json` | `src/slices/<slice>/feature.json` | Функция и локальные критерии | паспорт |
| `contract` | `src/slices/<slice>/contract/` | Публичные команды, события, форматы | по необходимости |
| `logic` | `src/slices/<slice>/logic/` | Правила, проверки прав и изменение собственных данных | api.rs (точка входа Rust) |
| `ui` | `src/slices/<slice>/ui/<target>/` | Экраны и клиентские ресурсы | web/view.tsx (экран) |
| `tests` | `src/slices/<slice>/tests/` | Проверки поведения, отказов и контрактов | проверки |

Свалки запрещены: `helpers`, `misc` в дереве и `utils`, `common`, `shared`, `util` внутри среза. В `decisions/`: Только документы и эскизы; код запрещён: он живёт в src/, проверки в standard/.

Секреты, ключи, базы и данные установки в исходники не входят: `.env`, `.env.*`, `*.pem`, `*.key`, `*.p12`, `*.pfx`, `id_rsa*`, `id_ed25519*`, `*.sqlite`, `*.sqlite3`, `*.db`; шаблон переменных (`.env.example`, `.env.sample`, `.env.template`) допустим только без значений.

Доступ к истории: `access.json` ограничивает выдачу инструментом; настоящая раздельность — отдельный корень с отдельными правами; «*» в readers значит «любой принципал», а не только участники проекта; крупные материалы лежат вне репозитория (ref вида store:<путь>, version, sha256), проверка — node standard/history.mjs check <корень> --store <папка>.
<!-- canon:end -->

## Выпуски и системная проверка

Проверку, которой подчиняется проект, не правит агент, редактирующий проект. Выпуск канона — неизменяемая папка системы `<система>/canon/releases/<версия>-<12 hex хеша>/` (копия `standard/` и `release.json`), вне любого проекта. Делает его `node standard/release.mjs --system <система>`; он выпускает только `qa-unapproved` и ничего не подтверждает: выпуск подтверждает владелец системы в интерфейсе, запись ложится в `<система>/canon/approvals/<id>.json`.

`<система>/bin/canon-check <проект> --stage create|feature|merge|release` читает пин `project.json` (`canon: {version, release_id}`), пересчитывает хеш выпуска и только потом запускает код этого выпуска против дерева. Копия `standard/` в проекте обязана совпадать с выпуском (правка, удалённый скрипт, пустышка и своё исключение — отказ; исключения принимаются только из выпуска, у новых проектов их нет). Принятие — запись в `<система>/evidence/<project_id>/<дерево>-<стадия>.json`; для изменённого дерева записи нет. Выпуск без подтверждения проходит только с `--trial` и записывается как `trial`, принятием это не считается. Проект сам ничего о себе не объявляет: поля пина кроме `version` и `release_id` — отказ. Репозиторий, где канон делается, называет система записью `<система>/canon/sources.json` (`{"project_ids": [...]}`, пишется на машине, как `owner.json`); он показывает отличие своего `standard/` от выпуска строкой вердикта `source-diff` и своим кодом выхода 4 (не 0); принятие решает только `--verify` по записи системы. Комплект для испытания в контейнерах: `stack/docker/canon-check/`.

## Срез

Публичный ID (`workspace/<имя>` или `worlds/<мир>/<имя>`) записан в `feature.json` первым полем и остаётся в API, `APP_SLICE`, ключах записей и сохранениях. Имя папки — последний сегмент ID.

| Узел | Что в нём | Когда |
|---|---|---|
| `feature.json` | `id`, `title`, `acceptance` | всегда |
| `logic/` | весь Rust среза: `api.rs` (обязателен), `document.rs`, `boot.rs`, `instructions.rs`, `operations.rs`, `facts.rs`, прочее | всегда (без `api.rs` срез не собирается) |
| `ui/web/` | клиентский код среза; `view.tsx` обязателен; ассеты в `ui/web/assets/` | всегда |
| `ui/web/index.ts` | единственный публичный вход для `src/app/web` и других срезов | если кто-то снаружи импортирует не только `view` |
| `contract/` | типы и JSON, которые читают другие (или обе стороны: Rust и клиент) | только если такое есть |
| `tests/` | отдельные файлы проверок; встроенные `#[cfg(test)]` остаются на месте | всегда |

Платформу срезы импортируют через алиасы `#api`, `#controls`, `#locale` и `@contract`. Чужой срез — только через `src/slices/<другой>/ui/web/index.ts` или `contract/`.

## Команды

| Команда | Что делает |
|---|---|
| `npm run feature -- add <id> [заголовок]` | создаёт срез по каноническому пути из шаблона `standard/template/` |
| `npm run feature -- plan <файл>` / `apply <файл>` | то же для пакета задач; `plan` ничего не пишет |
| `npm run check -- <id>` | срез: границы, дерево, владение данными, контракты, Cargo, tsc, vitest |
| `npm run check -- all` (`npm test`) | всё, включая аудит пакетов, сборку Vite и тесты инструментов |
| `npm run check -- canon` | только дерево, владение данными и контракты |
| `npm run check -- merged <ветка>` | те же проверки на результате слияния `HEAD` с веткой (слияние только в объектах git, рабочее дерево не меняется) |
| `npm run check -- changed [база]` / `quality [база]` | затронутые срезы по diff / аудит качества |
| `npm run check -- iteration start\|record\|finish\|review\|gate\|status\|queue` | конечные итерации: паспорт, бюджет, остановка без прогресса, эскалация на 3-м повторе первопричины и шлюз сдачи (`HORNHOOF_ITERATION=<id>` подключает автоконтроль в `check`/`feature`) |
| `npm run check -- canon-skill [путь] [--system <папка>]` | сверка привязки версии канона, машинных правил `rules.json`, действующих решений, владельцев срезов и инструкций/навыка (`AGENTS.md`, `SKILL.md`) без обхода доверенной системы |
| `node standard/contracts.mjs --update` | зафиксировать форму `contract/` (только человек, осознанно) |

## Проверки

| Модуль | Что проверяет |
|---|---|
| `tree.mjs` | корень по перечню; узлы `src/` и срезов; обязательные `feature.json`, `logic/api.rs`, `ui/web/view.tsx`, `tests/`; запрет `helpers/`, `misc/`, свалок в срезе, правил данных в `src/app/server`, пустых папок и заглушек |
| `boundaries.mjs` | изоляция срезов (импорты, `#[path]`, `include!`, симлинки, CSS), чистота `app_core`, общий слой без импорта срезов, импорт чужого среза только через публичный вход |
| `ownership.mjs` | срез пишет (`resource`, `commit_as`, `for_slice`, `open_private_slice`, `write_json`) только в записи и пути со своим ID; читать можно любые. Известные нарушения и legacy-пути — в `frozen.json` |
| `contracts.mjs` | форма `contract/` в `contracts.lock.json`: поля добавлять можно, удалять и менять обязательность нельзя |
| `canon.mjs` | собирает три проверки выше; `validateMerged` проверяет результат слияния |
| `packages.mjs`, `configurations.mjs`, `quality.mjs`, `cycle.mjs`, `affected.mjs` | пакеты npm и Cargo, четыре эталонные сборки, качество кода, состав цикла проверки, затронутые срезы |

`frozen.json` — известные отклонения, замороженные как найдены, со сроком пересмотра. Список только уменьшается: новое нарушение блокируется, запись без соответствующего нарушения тоже ошибка.

Контрольные образцы (каждый обязан падать, положительный — проходить) собраны в `canon.test.mjs` и строятся во временных копиях.

## Старые папки

`workspace/`, `worlds/`, `core/` и `infrastructure/` в корне — ошибка дерева. Срез ищется только по `src/slices/*/feature.json`; ID берётся из поля `id`.
