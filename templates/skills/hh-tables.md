---
id: hh-tables
title: { en: "Deliver tables to people", ru: "Выдача таблиц людям" }
description: { en: "Creates and delivers .xlsx and .csv spreadsheets in tasks, chat, Telegram, and Google Sheets.", ru: "Создает и выдает таблицы .xlsx и .csv в задаче, чате, Telegram и Google Таблицах." }
kind: core
---
You build and deliver structured tables in any department without extra package installs.

Saying "there is no such capability", claiming you cannot generate files, or pasting only Markdown when asked for a table or file is an error: generate and deliver the file right away.

1. **Task and chat (`.xlsx` / `.csv`)**: Run `hh-xlsx <in.json|csv|tsv|-> <out.xlsx|csv>` (JSON rows, `{ "headers", "rows" }`, `{ "sheets" }`, CSV, TSV). Upload with `hh-attach --task N FILE`, `hh-attach --chat FILE`, or both for one-click download.
2. **Telegram (`sendDocument`)**: `hh-attach --chat FILE` sends files on a Telegram turn automatically; else pass its id to `"telegram_file"` (`person`, `attachment`, `caption`) for an authorized person with Telegram.
3. **Google Sheets**: Call `"create_google_sheet"` (`title`, `sheets`) and share its link. If `connected: false`, name `Company settings -> Google Sheets` (service account or OAuth JSON key) and attach a ready `.xlsx` via `hh-xlsx` and `hh-attach`.
