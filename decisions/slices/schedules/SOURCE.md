# Универсальные таймеры сотрудников Hornhoof (F74, `workspace/schedules`)

Вертикальный срез на нативном Rust + React без Go, адаптеров, FFI/IPC и межсрезовых импортов. Основан на правилах Hornhoof V1 (`timers.ts`, `TimerSettings.tsx`) и расширен поддержкой нескольких пользовательских таймеров на сотрудника, ежедневного расписания `HH:MM` в часовом поясе IANA и типизированного автопланирования.

## Архитектура среза

- `model.rs` — чистые правила расписаний, валидация интервалов (от 1 до 43200 минут) и времени дня `HH:MM` + `chrono-tz` IANA (включая DST spring-forward и fall-back), автосоздание дежурного осмотра `ops-task-watch` (10 минут, если не переопределено), проверка области прав для типизированного намерения, дедупликация `requestId`, ограниченный журнал (`<= 100` записей) с очисткой секретов, восстановление `in_progress` после перезапуска.
- `runner.rs` — детерминированный планировщик: проверка паузы `app_core::pause::{is_paused, epoch, paused_since}`, отчётность `app_core::activity::report(Source::Agent, id, State)`, write-ahead фиксация `in_progress`, запрет перекрытия запусков одного сотрудника, проверка привязки профиля (`binding`) до и после `await`, разграничение временного офлайна/блокировки и неизвестного исхода (блокировка автоповтора платного запуска).
- `api.rs` — маршрутизатор Axum (`/api/workspace/schedules`), проверка `Extension<app_core::access::Access>`, заголовки `Cache-Control: no-store` и `X-Content-Type-Options: nosniff`, хранилище `Store::configured()` (`state/schedules.json`).
- `boot.rs` — опциональный модуль запуска (`pub(super) fn start(worker: app_platform::work::Dispatch)`), подключающий реальный `app_platform::work::Dispatch` и запускающий единый фоновый цикл один раз при старте сервера (в модульных тестах цикл не запускается).
- `client.ts`, `view.tsx`, `schedules.module.css`, `view.test.tsx` — типизированный клиент (`#api`), компактный профиль-виджет (`#controls`, `#locale` для `en`/`ru`/`pt-BR`, CSS Modules) с экспортом по умолчанию, совместимым с `Partial<Feature>`.

## HTTP-интерфейс (`/api/workspace/schedules`)

- `GET /?memberId=...` — снимок расписаний, статуса паузы, доступных агентов (`staff`) и последних записей журнала (только локальный авторизованный пользователь; сырые `binding` наружу не отдаются).
- `POST /` — создать пользовательский таймер (только локальный владелец). Поля: `agentId`, `order`, `requestId?`, `minutes?` **или** `at` + `timeZone`. Повтор с тем же `requestId` и теми же параметрами возвращает `200 OK` (`deduplicated: true`), с другими параметрами — `409 Conflict`.
- `POST /intent` — проверить и применить типизированное намерение модели после инструкции пользователя (`requestId`, `actorId`, `targetAgentId?`, `userInstruction`, `order`, `minutes?` или `at` + `timeZone`). Сотрудник планирует только для себя; капитан/уполномоченная роль может планировать для явно выбранного `targetAgentId`.
- `PATCH /{id}` — изменить расписание (`enabled`, `order`, `minutes`/`at`+`timeZone`, `rebind`, `clearHold`). Редактирование или удаление `ops_watch` фиксирует переопределение, чтобы автосоздание не возвращало его.
- `DELETE /{id}` — удалить расписание (`204 No Content`).

## Экспорты клиента и UI

- `client.ts`: `scheduleTask({ agentId, order, requestId, minutes?, at?, timeZone? })`, `proposeScheduleIntent`, `getSchedules`, `updateSchedule`, `deleteSchedule`, `parseSnapshot`, `parsePlan`.
- `view.tsx`: default `View({ memberId?, paused?, onTalk?, ...Partial<Feature> })`.

## Ключевые инварианты и ограничения

- Планы жёстко привязаны к исходному `binding` профиля. Смена профиля, пауза, занятость или офлайн никогда не переносят запуск на другую подписку.
- Пропуски во время паузы или простоя не догоняются (`no catchup`).
- Неоднозначный исход (`408`/`504`/`502`/`500` или перезапуск во время `in_progress`) переводит платный таймер `task` в удержание `ambiguous_failure` без автоповтора до явного подтверждения владельцем; временный офлайн (`503`) сохраняет план активным до следующего слота.
- Автоматический `ops_watch` использует `worker.inspect` вместо `worker.ask` и останавливается при отключении или снятии навыка `ops-task-watch`.
- Срез не управляет устройствами, не подбирает роли/описания по умолчанию и не импортирует соседние срезы; реальное выполнение требует подключённого `app_platform::work::Dispatch` и вызова `boot::start` инфраструктурой сервера.
