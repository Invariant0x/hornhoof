# Выбор подключения в «Экипаже»

Исходный проект Hornhoof V2, репозиторий `hornhoof-v1-architecture`, коммит `1b5eb2d41a6f365bdf58a0fe4924bae8bd47c909`. Автор Ivan Korol, 2026. Лицензия MIT сохранена целиком в [Hornhoof-LICENSE.txt](../../../src/slices/crew/ui/web/Hornhoof-LICENSE.txt).

## Перенесённые компоненты

| Исходники Hornhoof V2 | Что использует этот срез |
| --- | --- |
| `apps/web/src/ui/PlanPicker.tsx`, `apps/web/src/theme.css` | `PlanPicker.tsx` и `connect.module.css` сохраняют режим одиночного выбора, доступные поля radio, знак, название и подсказку каждой карточки. При входе ничего не выбрано. Кнопка подключения становится доступна после выбора. |
| `apps/web/src/personal-plans.ts` и `apps/web/src/providers.ts` | В `personal-plans.ts` перенесены порядок и публичные названия пяти личных подписок. `catalog.ts` добавляет API и Local model. |
| `apps/web/src/ui/icons.tsx`, `apps/web/src/ui/shell-glyphs.tsx`, `apps/web/src/skins/registry.ts` | В `ProviderMark.tsx` перенесены пять знаков программ, а также KeyIcon и MachineIcon для собственных моделей. Цвета тёмной темы применены в CSS Modules. |
| `v2/launch/prepare-worlds.mjs` | Порядок и имена семи вариантов сверены с генерируемым файлом `v2/launch/infrastructure/plan/providers.json`. Файл исключён из Git в исходном проекте. |
| `v2/launch/workspace/subscriptions/Screen.tsx`, `b04-connect/plans.js`, `b04-connect/model-setup.js`, `b04-cards/AccountTable.tsx`, `v2/launch/workspace/shared/choices.js` | Один выбор для обеих групп, единое место для знака в списке подписок. Хост получает выбранный вариант только по подтверждению. |

Первый вход и «Экипаж» используют один компонент. Внутри формы выбирают подписку, задают имя и при необходимости указывают подтверждённую машину. Вход провайдера и параметры OpenCode обслуживает хост после вызова `onLive`. Срез не принимает ключи и не обращается к провайдеру. Старые идентификаторы ChatGPT и OpenAI API читаются как Codex и API с сохранением привязок.

## Проверки

В `connectionFlow.test.tsx` адаптированы сценарии из `v2/launch/workspace/subscriptions/b04-connect/connections.spec.cjs`, `editor_named.spec.cjs` и `b04-cards/connection_marks.spec.cjs`. Проверяются одиночный выбор, одинаковые варианты и знаки в двух формах, именование, отсутствие преждевременного подключения и передача выбранного профиля хосту. Проверка имени опирается на `v2/launch/infrastructure/plan/catalog.go` и `catalog_test.go`.

Локальная проверка запускается командой `npm run check -- workspace/crew`. Реальная авторизация в проверки среза не входит.
