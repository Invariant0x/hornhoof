import type { Copy, Language } from "#locale";
import type {
  HullEvent,
  HullManifest,
  HullPlaceSpec,
  HullPortSpec,
  IntegrityStatus,
  StarterModuleSpec,
} from "./client";

const en = {
  title: "Ship hull & registry",
  subtitle:
    "View the hull pinned to this save, its starter module, docking ports, and starting crew places. Missing hulls are never silently replaced.",
  chooseStepTitle: "Choose ship hull",
  chooseStepLead:
    "Select the starting hull for this expedition. Its identifier and version are pinned in the save.",
  selectedBadge: "Selected",
  builtInBadge: "Standard",
  extraBadge: "Added hull",
  back: "Back",
  continueBtn: "Continue",
  refresh: "Re-check registry",
  retry: "Retry",
  loading: "Checking hull registry…",
  catalogLoadErrorTitle: "Could not load ship hull catalog",
  catalogLoadErrorBody:
    "The hull registry did not respond in time or returned an error. No fallback hull was substituted automatically.",
  offlineNotice: "Hull registry checks require a connected project server.",
  pinGateTitle: "Confirm ship hull binding",
  pinGateInterruptedLead:
    "Your previous hull choice «{name}» ({id} v{version}) was not pinned yet. Finish pinning it below or explicitly choose another installed hull.",
  pinGateInterruptedMissing:
    "Your previously chosen hull «{name}» ({id} v{version}) is missing from the current catalog. Restore its manifest and re-check, or explicitly confirm another installed hull below (no automatic fallback was applied).",
  pinGateUpgradeLead:
    "This existing save was created before hull version pinning. Review the installed hull details and confirm pinning it to lock integrity checks.",
  pinGateRetrySelected: "Finish pinning «{name}» (v{version})",
  pinGateConfirmSwitch: "I confirm choosing «{target}» instead of «{previous}»",
  pinGateConfirmBtn: "Confirm & pin hull",
  pinGateRecheck: "Re-check catalog",
  pinGateResumeBtn: "Resume (Play)",
  pinGateFinalizeTitle: "Hull already pinned — finish project setup",
  pinGateFinalizeBody:
    "Hull «{name}» ({id} v{version}) is already pinned in this save. Finish saving your ship project below (no duplicate owner will be created).",
  pinGateFinalizeBtn: "Finish setup",
  pinGateFinalizing: "Finishing setup…",
  pinGateFinalizeFailed: "Could not finish saving project setup. Check the connection and try again.",
  pinGateNetworkTitle: "Could not finish pinning your hull",
  pinGateNetworkBody:
    "Your captain profile is already saved (no duplicate owner will be created). Retry pinning «{name}» (v{version}) or pick another installed hull.",
  pausedNotice: "Changes are disabled while the ship is paused.",
  readOnlyNotice: "Only the ship owner can pin or recover a ship hull.",
  hullLabel: "Starting hull",
  pinnedHullHeading: "Pinned save binding",
  catalogHeading: "Installed hull catalog",
  historyHeading: "Registry log",
  invalidHeading: "Skipped manifest files",
  starterModuleLabel: "Starter module",
  portsLabel: "Docking ports",
  placesLabel: "Starting places",
  capacityLabel: "Max modules",
  versionLabel: "Version",
  idLabel: "Hull ID",
  pinnedByLabel: "Pinned by",
  dimensionsUnit: "m",
  moduleUnit: "modules",
  noExtraChoiceHint: "Only one hull is installed — separate hull selection is skipped.",
  multipleHullsHint: "Multiple hulls are installed and available for new expeditions.",
  unpinnedTitle: "No hull pinned in this save yet",
  unpinnedBody:
    "This save does not yet record a hull ID and version. Pin an installed hull explicitly to lock integrity checks.",
  pinHullBtn: "Pin hull to save",
  pinning: "Pinning…",
  pinnedToast: "Pinned {name} (v{version}) to this save.",
  recoveredToast: "Explicitly switched save binding to {name} (v{version}).",
  missingBannerTitle: "Pinned ship hull is missing",
  missingBannerBody:
    "Saved hull «{name}» ({id} v{version}) is not installed. Another hull was not substituted automatically.",
  mismatchBannerTitle: "Pinned ship hull version mismatch",
  mismatchBannerBody:
    "Saved hull «{name}» expects v{expected}, but installed manifest is v{installed}. No automatic replacement was applied.",
  openHullsBtn: "Open hull diagnostics",
  missingTitle: "Missing hull manifest — no silent fallback",
  missingBody:
    "This save is pinned to «{name}» (ID: {id}, version: {version}), which is currently absent from the installed catalog. Hornhoof kept your original save binding untouched instead of substituting another hull.",
  mismatchTitle: "Hull version mismatch — no silent upgrade",
  mismatchBody:
    "This save expects «{name}» (ID: {id}) at version {expected}, while the installed catalog provides version {installed}. Your save binding remains unchanged until you restore the expected version or confirm recovery.",
  restoreHint:
    "Restore the matching hull manifest file and click «Re-check registry» to resume with the original hull.",
  recoveryHeading: "Explicit captain recovery",
  recoveryLead:
    "If you intentionally want to re-bind this save to an installed hull, choose the target hull and explicitly confirm replacing «{id}».",
  recoveryTargetLabel: "Installed replacement hull",
  recoveryConfirmCheck: "I confirm replacing the missing/mismatched binding «{id}» (v{version})",
  recoveryConfirmBtn: "Confirm hull recovery",
  recovering: "Applying recovery…",
  emptyHistory: "No hull binding events recorded yet.",
  eventPinned: "Pinned {name} ({id} v{version}) · {actor}",
  eventRecovered: "Explicitly recovered from {prevId} v{prevVersion} to {name} ({id} v{version}) · {actor}",
  statusLabels: {
    unpinned: "Unpinned",
    matched: "Verified",
    missing: "Missing hull",
    "version-mismatch": "Version mismatch",
  } satisfies Record<IntegrityStatus, string>,
  sides: {
    port: "Port",
    starboard: "Starboard",
    aft: "Aft",
    bow: "Bow",
    dorsal: "Dorsal",
    ventral: "Ventral",
  } as Record<string, string>,
  placeKinds: {
    workstation: "Workstation",
    rest: "Rest",
    galley: "Galley",
    medical: "Medical",
    storage: "Storage",
    cryo: "Cryo",
    utility: "Utility",
  } as Record<string, string>,
  knownModules: {
    "pilot-cabin": "Pilot Cabin",
  } as Record<string, string>,
  knownPorts: {
    "port-airlock": "Port airlock",
    "starboard-airlock": "Starboard airlock",
    "aft-airlock": "Aft corridor airlock",
  } as Record<string, string>,
  knownPlaces: {
    "shared-helm-console": "Shared helm console",
    "rest-bunks-mats": "Crew rest berths",
    "compact-galley": "Compact galley",
  } as Record<string, string>,
  knownBowNotes: {
    "open-glass-bow": "Open glass bow",
  } as Record<string, string>,
  invalidReasons: {
    invalid_json: "Invalid JSON syntax",
    invalid_id: "Invalid hull identifier",
    invalid_version: "Invalid semantic version (expected X.Y.Z)",
    wrong_world: "Manifest belongs to another world",
    invalid_name: "Invalid hull name",
    invalid_starter_module: "Invalid starter module specification",
    invalid_ports: "Invalid docking ports list",
    invalid_places: "Invalid starting places list",
    invalid_max_modules: "Invalid module limit",
    invalid_summary: "Summary exceeds allowed length",
    duplicate_id: "Duplicate hull ID (existing entry kept)",
    file_too_large: "Manifest file exceeds 64 KiB limit",
    symlink_rejected: "Symbolic links are not allowed",
    unreadable: "File could not be read",
  } as Record<string, string>,
  errors: {
    paused: "Hull changes are unavailable while the ship is paused.",
    owner_required: "Only the ship owner can change the hull binding.",
    unauthorized: "Sign in to access hull registry controls.",
    revision_conflict: "Hull state changed in another tab. Re-check and try again.",
    hull_not_found: "Selected hull is no longer present in the catalog.",
    hull_version_mismatch: "Installed hull version changed. Refresh the catalog.",
    hull_already_pinned: "This save already has a pinned hull and cannot be overwritten.",
    hull_healthy: "The pinned hull is already matched; recovery is not required.",
    hull_unpinned: "No hull is pinned yet.",
    confirmation_mismatch: "Confirmation does not match the pinned hull ID.",
    storage_quota: "Not enough storage space to save the hull binding.",
    default: "Failed to communicate with the hull registry.",
  } as Record<string, string>,
};

export const labels: Copy<typeof en> = {
  en,
  ru: {
    title: "Корпус корабля и реестр",
    subtitle:
      "Проверка корпуса, закреплённого в сохранении: стартовый модуль, стыки и стартовые места. Исчезнувший корпус никогда не подменяется другим.",
    chooseStepTitle: "Выбор корпуса корабля",
    chooseStepLead:
      "Выберите стартовый корпус для экспедиции. Его идентификатор и версия закрепляются в сохранении.",
    selectedBadge: "Выбран",
    builtInBadge: "Базовый",
    extraBadge: "Добавлен",
    back: "Назад",
    continueBtn: "Далее",
    refresh: "Проверить реестр",
    retry: "Повторить",
    loading: "Проверяем реестр корпусов…",
    catalogLoadErrorTitle: "Не удалось загрузить каталог корпусов",
    catalogLoadErrorBody:
      "Реестр корпусов не ответил или вернул ошибку. Подмена другим корпусом автоматически не выполнялась.",
    offlineNotice: "Проверка реестра корпусов доступна при подключённом сервере проекта.",
    pinGateTitle: "Подтвердите закрепление корпуса",
    pinGateInterruptedLead:
      "Прежний выбор корпуса «{name}» ({id} v{version}) ещё не закреплён в сохранении. Завершите закрепление ниже или явно выберите другой установленный корпус.",
    pinGateInterruptedMissing:
      "Ранее выбранный корпус «{name}» ({id} v{version}) исчез из каталога. Верните файл манифеста и перепроверьте каталог либо явно подтвердите другой установленный корпус ниже (автоподмена не выполнялась).",
    pinGateUpgradeLead:
      "Это сохранение создано до закрепления версии корпуса. Проверьте состав установленного корпуса и явно подтвердите закрепление для контроля целостности.",
    pinGateRetrySelected: "Завершить закрепление «{name}» (v{version})",
    pinGateConfirmSwitch: "Подтверждаю выбор «{target}» вместо «{previous}»",
    pinGateConfirmBtn: "Подтвердить и закрепить корпус",
    pinGateRecheck: "Перепроверить каталог",
    pinGateResumeBtn: "Возобновить (Play)",
    pinGateFinalizeTitle: "Корпус уже закреплён — завершите настройку проекта",
    pinGateFinalizeBody:
      "Корпус «{name}» ({id} v{version}) уже записан в сохранении. Завершите инициализацию проекта корабля ниже (второй владелец не создаётся).",
    pinGateFinalizeBtn: "Завершить настройку",
    pinGateFinalizing: "Завершаем настройку…",
    pinGateFinalizeFailed: "Не удалось завершить сохранение проекта. Проверьте соединение и повторите попытку.",
    pinGateNetworkTitle: "Не удалось завершить закрепление корпуса",
    pinGateNetworkBody:
      "Профиль капитана уже сохранён (второй владелец не создаётся). Повторите закрепление «{name}» (v{version}) или явно выберите другой установленный корпус.",
    pausedNotice: "На паузе изменение привязки корпуса недоступно.",
    readOnlyNotice: "Закреплять и восстанавливать корпус может только владелец корабля.",
    hullLabel: "Стартовый корпус",
    pinnedHullHeading: "Закрепление в сохранении",
    catalogHeading: "Установленный каталог корпусов",
    historyHeading: "Журнал реестра",
    invalidHeading: "Пропущенные файлы манифестов",
    starterModuleLabel: "Стартовый модуль",
    portsLabel: "Стыки",
    placesLabel: "Места на старте",
    capacityLabel: "Лимит отсеков",
    versionLabel: "Версия",
    idLabel: "ID корпуса",
    pinnedByLabel: "Закрепил",
    dimensionsUnit: "м",
    moduleUnit: "отсеков",
    noExtraChoiceHint: "Доступен только один корпус — отдельный шаг выбора пропущен.",
    multipleHullsHint: "Установлено несколько корпусов — выбор доступен при старте новой экспедиции.",
    unpinnedTitle: "В сохранении ещё не закреплён корпус",
    unpinnedBody:
      "В этом сохранении ещё не записаны идентификатор и версия корпуса. Закрепите установленный корпус явно для проверки целостности.",
    pinHullBtn: "Закрепить корпус",
    pinning: "Закрепляем…",
    pinnedToast: "Корпус «{name}» (v{version}) закреплён в сохранении.",
    recoveredToast: "Привязка сохранения явно переведена на «{name}» (v{version}).",
    missingBannerTitle: "Закреплённый корпус отсутствует",
    missingBannerBody:
      "Сохранённый корпус «{name}» ({id} v{version}) не найден в каталоге. Автоматическая подмена другим корпусом не выполнялась.",
    mismatchBannerTitle: "Несовпадение версии корпуса",
    mismatchBannerBody:
      "Сохранение ожидает «{name}» версии v{expected}, но установлена v{installed}. Автоматическая замена не выполнялась.",
    openHullsBtn: "Открыть диагностику корпуса",
    missingTitle: "Манифест корпуса исчез — подмена заблокирована",
    missingBody:
      "Сохранение закреплено за корпусом «{name}» (ID: {id}, версия: {version}), которого сейчас нет в каталоге. Hornhoof сохранил исходную привязку без скрытой подмены другим корпусом.",
    mismatchTitle: "Версия корпуса не совпадает — автообновление заблокировано",
    mismatchBody:
      "Сохранение ожидает «{name}» (ID: {id}) версии {expected}, но в каталоге установлена версия {installed}. Привязка не изменена до возврата нужной версии или явного подтверждения.",
    restoreHint:
      "Верните соответствующий файл манифеста и нажмите «Проверить реестр», чтобы продолжить с исходным корпусом.",
    recoveryHeading: "Явное восстановление капитаном",
    recoveryLead:
      "Если нужно намеренно перевести сохранение на доступный корпус, выберите замену и явно подтвердите перепривязку «{id}».",
    recoveryTargetLabel: "Установленный корпус для замены",
    recoveryConfirmCheck: "Подтверждаю замену отсутствующей/несовместимой привязки «{id}» (v{version})",
    recoveryConfirmBtn: "Подтвердить восстановление",
    recovering: "Применяем восстановление…",
    emptyHistory: "Событий привязки корпуса пока нет.",
    eventPinned: "Закреплён корпус «{name}» ({id} v{version}) · {actor}",
    eventRecovered:
      "Явное восстановление с {prevId} v{prevVersion} на «{name}» ({id} v{version}) · {actor}",
    statusLabels: {
      unpinned: "Не закреплён",
      matched: "Подтверждён",
      missing: "Корпус отсутствует",
      "version-mismatch": "Несовпадение версии",
    },
    sides: {
      port: "Левый борт",
      starboard: "Правый борт",
      aft: "Корма",
      bow: "Нос",
      dorsal: "Верх",
      ventral: "Низ",
    },
    placeKinds: {
      workstation: "Пульт",
      rest: "Отдых",
      galley: "Кухня",
      medical: "Медпост",
      storage: "Склад",
      cryo: "Крио",
      utility: "Хозблок",
    },
    knownModules: {
      "pilot-cabin": "Пилотная кабина",
    },
    knownPorts: {
      "port-airlock": "Шлюз левого борта",
      "starboard-airlock": "Шлюз правого борта",
      "aft-airlock": "Кормовой шлюз",
    },
    knownPlaces: {
      "shared-helm-console": "Общий пульт управления",
      "rest-bunks-mats": "Места отдыха экипажа",
      "compact-galley": "Компактная кухня",
    },
    knownBowNotes: {
      "open-glass-bow": "Свободный стеклянный нос",
    },
    invalidReasons: {
      invalid_json: "Некорректный формат JSON",
      invalid_id: "Недопустимый идентификатор корпуса",
      invalid_version: "Некорректная версия (ожидается X.Y.Z)",
      wrong_world: "Манифест относится к другому миру",
      invalid_name: "Некорректное название корпуса",
      invalid_starter_module: "Некорректное описание стартового модуля",
      invalid_ports: "Некорректный список стыков",
      invalid_places: "Некорректный список стартовых мест",
      invalid_max_modules: "Некорректный лимит отсеков",
      invalid_summary: "Описание превышает допустимую длину",
      duplicate_id: "Дубликат ID корпуса (сохранена существующая запись)",
      file_too_large: "Размер файла манифеста превышает 64 КиБ",
      symlink_rejected: "Символические ссылки запрещены",
      unreadable: "Не удалось прочитать файл",
    },
    errors: {
      paused: "На паузе изменение привязки корпуса недоступно.",
      owner_required: "Изменять привязку корпуса может только владелец корабля.",
      unauthorized: "Войдите в проект для управления корпусом.",
      revision_conflict: "Состояние корпуса обновилось в другой вкладке. Проверьте реестр и повторите.",
      hull_not_found: "Выбранный корпус больше не найден в каталоге.",
      hull_version_mismatch: "Версия установленного корпуса изменилась. Обновите каталог.",
      hull_already_pinned: "В этом сохранении корпус уже закреплён и не подменяется.",
      hull_healthy: "Закреплённый корпус уже подтверждён; восстановление не требуется.",
      hull_unpinned: "Корпус ещё не закреплён.",
      confirmation_mismatch: "Подтверждение не совпадает с закреплённым ID корпуса.",
      storage_quota: "Недостаточно места в хранилище для записи привязки корпуса.",
      default: "Не удалось связаться с реестром корпусов.",
    },
  },
  "pt-BR": {
    title: "Casco da nave e registro",
    subtitle:
      "Confira o casco fixado neste salvamento, o módulo inicial, as comportas de acoplagem e os postos iniciais. Cascos ausentes nunca são substituídos em silêncio.",
    chooseStepTitle: "Escolher casco da nave",
    chooseStepLead:
      "Selecione o casco inicial desta expedição. O identificador e a versão ficam fixados no salvamento.",
    selectedBadge: "Selecionado",
    builtInBadge: "Padrão",
    extraBadge: "Adicionado",
    back: "Voltar",
    continueBtn: "Continuar",
    refresh: "Reverificar registro",
    retry: "Tentar novamente",
    loading: "Verificando registro de cascos…",
    catalogLoadErrorTitle: "Não foi possível carregar o catálogo de cascos",
    catalogLoadErrorBody:
      "O registro de cascos não respondeu a tempo ou retornou erro. Nenhum casco substituto foi aplicado automaticamente.",
    offlineNotice: "O registro de cascos requer um servidor de projeto conectado.",
    pinGateTitle: "Confirmar vínculo do casco",
    pinGateInterruptedLead:
      "Sua escolha anterior «{name}» ({id} v{version}) ainda não foi fixada no salvamento. Conclua o vínculo abaixo ou escolha explicitamente outro casco instalado.",
    pinGateInterruptedMissing:
      "O casco escolhido anteriormente «{name}» ({id} v{version}) desapareceu do catálogo. Restaure o manifesto e reverifique, ou confirme explicitamente outro casco abaixo (sem substituição automática).",
    pinGateUpgradeLead:
      "Este salvamento foi criado antes da fixação de versão do casco. Revise o casco instalado e confirme explicitamente o vínculo para ativar a verificação de integridade.",
    pinGateRetrySelected: "Concluir vínculo de «{name}» (v{version})",
    pinGateConfirmSwitch: "Confirmo escolher «{target}» em vez de «{previous}»",
    pinGateConfirmBtn: "Confirmar e fixar casco",
    pinGateRecheck: "Reverificar catálogo",
    pinGateResumeBtn: "Retomar (Play)",
    pinGateFinalizeTitle: "Casco já fixado — concluir configuração do projeto",
    pinGateFinalizeBody:
      "O casco «{name}» ({id} v{version}) já está fixado neste salvamento. Conclua a inicialização do projeto abaixo (nenhum segundo proprietário será criado).",
    pinGateFinalizeBtn: "Concluir configuração",
    pinGateFinalizing: "Concluindo configuração…",
    pinGateFinalizeFailed: "Não foi possível concluir o salvamento do projeto. Verifique a conexão e tente novamente.",
    pinGateNetworkTitle: "Não foi possível concluir o vínculo do casco",
    pinGateNetworkBody:
      "Seu perfil de capitão já foi salvo (nenhum segundo proprietário será criado). Tente novamente fixar «{name}» (v{version}) ou escolha outro casco instalado.",
    pausedNotice: "Alterações ficam bloqueadas enquanto a nave está em pausa.",
    readOnlyNotice: "Apenas o proprietário pode fixar ou recuperar o casco da nave.",
    hullLabel: "Casco inicial",
    pinnedHullHeading: "Vínculo salvo",
    catalogHeading: "Catálogo de cascos instalados",
    historyHeading: "Registro de eventos",
    invalidHeading: "Manifestos ignorados",
    starterModuleLabel: "Módulo inicial",
    portsLabel: "Comportas",
    placesLabel: "Lugares iniciais",
    capacityLabel: "Limite de módulos",
    versionLabel: "Versão",
    idLabel: "ID do casco",
    pinnedByLabel: "Fixado por",
    dimensionsUnit: "m",
    moduleUnit: "módulos",
    noExtraChoiceHint: "Apenas um casco está instalado — a etapa separada de escolha foi pulada.",
    multipleHullsHint: "Há vários cascos instalados e disponíveis para novas expedições.",
    unpinnedTitle: "Nenhum casco fixado neste salvamento",
    unpinnedBody:
      "Este salvamento ainda não registra identificador e versão do casco. Fixe um casco instalado explicitamente para validar a integridade.",
    pinHullBtn: "Fixar casco",
    pinning: "Fixando…",
    pinnedToast: "Casco «{name}» (v{version}) fixado neste salvamento.",
    recoveredToast: "Vínculo atualizado explicitamente para «{name}» (v{version}).",
    missingBannerTitle: "Casco fixado ausente",
    missingBannerBody:
      "O casco salvo «{name}» ({id} v{version}) não está instalado. Nenhum outro casco foi usado como substituto.",
    mismatchBannerTitle: "Versão do casco incompatível",
    mismatchBannerBody:
      "O salvamento espera «{name}» na v{expected}, mas o manifesto instalado é v{installed}. Nenhuma troca automática foi feita.",
    openHullsBtn: "Abrir diagnóstico do casco",
    missingTitle: "Manifesto do casco ausente — sem substituição silenciosa",
    missingBody:
      "Este salvamento está fixado em «{name}» (ID: {id}, versão: {version}), que não está no catálogo instalado. O Hornhoof manteve o vínculo original sem trocar por outro casco.",
    mismatchTitle: "Versão incompatível — sem atualização silenciosa",
    mismatchBody:
      "Este salvamento espera «{name}» (ID: {id}) na versão {expected}, mas o catálogo tem a versão {installed}. O vínculo permanece intacto até restaurar a versão ou confirmar a recuperação.",
    restoreHint:
      "Restaure o arquivo de manifesto correspondente e clique em «Reverificar registro» para retomar com o casco original.",
    recoveryHeading: "Recuperação explícita do capitão",
    recoveryLead:
      "Se desejar migrar este salvamento intencionalmente para um casco instalado, escolha o destino e confirme a substituição de «{id}».",
    recoveryTargetLabel: "Casco instalado de destino",
    recoveryConfirmCheck: "Confirmo substituir o vínculo ausente/incompatível «{id}» (v{version})",
    recoveryConfirmBtn: "Confirmar recuperação",
    recovering: "Aplicando recuperação…",
    emptyHistory: "Nenhum evento de vínculo registrado ainda.",
    eventPinned: "Casco «{name}» ({id} v{version}) fixado · {actor}",
    eventRecovered:
      "Recuperação explícita de {prevId} v{prevVersion} para «{name}» ({id} v{version}) · {actor}",
    statusLabels: {
      unpinned: "Não fixado",
      matched: "Verificado",
      missing: "Casco ausente",
      "version-mismatch": "Versão incompatível",
    },
    sides: {
      port: "Bombordo",
      starboard: "Boreste",
      aft: "Popa",
      bow: "Proa",
      dorsal: "Dorsal",
      ventral: "Ventral",
    },
    placeKinds: {
      workstation: "Console",
      rest: "Descanso",
      galley: "Cozinha",
      medical: "Enfermaria",
      storage: "Carga",
      cryo: "Crio",
      utility: "Apoio",
    },
    knownModules: {
      "pilot-cabin": "Cabine Piloto",
    },
    knownPorts: {
      "port-airlock": "Comporta de bombordo",
      "starboard-airlock": "Comporta de boreste",
      "aft-airlock": "Comporta de popa",
    },
    knownPlaces: {
      "shared-helm-console": "Console compartilhado do leme",
      "rest-bunks-mats": "Leitos de descanso da tripulação",
      "compact-galley": "Cozinha compacta",
    },
    knownBowNotes: {
      "open-glass-bow": "Proa envidraçada livre",
    },
    invalidReasons: {
      invalid_json: "JSON inválido",
      invalid_id: "Identificador de casco inválido",
      invalid_version: "Versão semântica inválida (esperado X.Y.Z)",
      wrong_world: "Manifesto pertence a outro mundo",
      invalid_name: "Nome de casco inválido",
      invalid_starter_module: "Especificação inválida do módulo inicial",
      invalid_ports: "Lista de comportas inválida",
      invalid_places: "Lista de lugares iniciais inválida",
      invalid_max_modules: "Limite de módulos inválido",
      invalid_summary: "Resumo excede o limite permitido",
      duplicate_id: "ID de casco duplicado (entrada existente mantida)",
      file_too_large: "Arquivo de manifesto excede 64 KiB",
      symlink_rejected: "Links simbólicos não são permitidos",
      unreadable: "Não foi possível ler o arquivo",
    },
    errors: {
      paused: "Alterações no casco ficam bloqueadas durante a pausa.",
      owner_required: "Apenas o proprietário da nave pode alterar o vínculo do casco.",
      unauthorized: "Entre no projeto para gerenciar o casco.",
      revision_conflict: "O estado do casco mudou em outra aba. Reverifique e tente novamente.",
      hull_not_found: "O casco selecionado não está mais no catálogo.",
      hull_version_mismatch: "A versão instalada do casco mudou. Atualize o catálogo.",
      hull_already_pinned: "Este salvamento já possui um casco fixado e não pode ser substituído.",
      hull_healthy: "O casco fixado já está verificado; não é preciso recuperar.",
      hull_unpinned: "Nenhum casco foi fixado ainda.",
      confirmation_mismatch: "A confirmação não corresponde ao ID do casco fixado.",
      storage_quota: "Espaço insuficiente no armazenamento para salvar o vínculo do casco.",
      default: "Não foi possível consultar o registro de cascos.",
    },
  },
};

export function hullDisplayName(hull: HullManifest, language: Language): string {
  return hull.localizedNames?.[language] ?? hull.name;
}

export function hullDisplaySummary(hull: HullManifest, language: Language): string {
  return hull.localizedSummaries?.[language] ?? hull.summary;
}

export function starterModuleLabel(mod: StarterModuleSpec, t: typeof en): string {
  const name = (mod.key && t.knownModules[mod.key]) || mod.name;
  return `${mod.code} · ${name}`;
}

export function portDisplayLabel(port: HullPortSpec, t: typeof en): string {
  return (port.key && t.knownPorts[port.key]) || port.label;
}

export function placeDisplayLabel(place: HullPlaceSpec, t: typeof en): string {
  return (place.key && t.knownPlaces[place.key]) || place.label;
}

export function bowNoteLabel(bowNoteKey: string | undefined, t: typeof en): string | undefined {
  if (!bowNoteKey) return undefined;
  return t.knownBowNotes[bowNoteKey];
}

export function formatEventSummary(event: HullEvent, t: typeof en): string {
  const meta = event.meta ?? {};
  const str = (key: string) => (typeof meta[key] === "string" ? (meta[key] as string) : "");
  if (event.kind === "pinned") {
    return t.eventPinned
      .replace("{name}", str("hullName") || str("hullId"))
      .replace("{id}", str("hullId"))
      .replace("{version}", str("hullVersion"))
      .replace("{actor}", str("actor") || "—");
  }
  if (event.kind === "rebound-explicit") {
    return t.eventRecovered
      .replace("{prevId}", str("previousHullId"))
      .replace("{prevVersion}", str("previousHullVersion"))
      .replace("{name}", str("hullName") || str("hullId"))
      .replace("{id}", str("hullId"))
      .replace("{version}", str("hullVersion"))
      .replace("{actor}", str("actor") || "—");
  }
  return event.summary;
}

export function errorMessage(code: string | undefined, t: typeof en): string {
  return (code && t.errors[code]) || t.errors.default || "Hull registry error.";
}
