import type { Copy, Language } from "#locale";
import type {
  HullManifest,
  IntegrityStatus,
} from "./client";

const en = {
  title: "Ship hull & registry",
  chooseStepTitle: "Choose ship hull",
  chooseStepLead:
    "You can choose only once.",
  back: "Back",
  continueBtn: "Continue",
  refresh: "Re-check registry",
  retry: "Retry",
  loading: "Checking hull registry…",
  catalogLoadErrorTitle: "Could not load ship hull catalog",
  offlineNotice: "A connected project server is required.",
  pinGateInterruptedMissing:
    "Hull «{name}» ({id} v{version}) is gone from the catalog. Restore its file or choose another below.",
  pinGateConfirmSwitch: "I confirm choosing «{target}» instead of «{previous}»",
  pinGateRecheck: "Re-check catalog",
  pinGateResumeBtn: "Resume (Play)",
  pinGateFinalizeBtn: "Finish setup",
  pinGateFinalizing: "Finishing setup…",
  pinGateFinalizeFailed: "Could not save the project. Check the connection and try again.",
  pinGateRefused: "The server did not accept the project data: {reason}",
  shipNameLabel: "Ship name",
  shipNameInvalid: "2–32 characters: letters, digits, spaces, hyphens. At least one letter or digit.",
  pausedNotice: "Changes are disabled while the ship is paused.",
  readOnlyNotice: "Only the ship owner can do this.",
  invalidHeading: "Skipped manifest files",
  recoveredToast: "The hull is now «{name}» (v{version}).",
  missingBannerTitle: "Pinned ship hull is missing",
  missingBannerBody:
    "«{name}» ({id} v{version}) is not in the catalog.",
  mismatchBannerTitle: "Pinned ship hull version mismatch",
  mismatchBannerBody:
    "«{name}»: v{expected} needed, v{installed} installed.",
  openHullsBtn: "Open hull diagnostics",
  missingTitle: "Hull file is gone",
  missingBody:
    "Hull «{name}» (ID: {id}, version {version}) is needed and is not in the catalog.",
  mismatchTitle: "Hull version mismatch",
  mismatchBody:
    "«{name}» (ID: {id}) version {expected} is needed; the catalog has {installed}.",
  restoreHint:
    "Restore the hull file and press «Re-check registry».",
  recoveryHeading: "Replace the hull",
  recoveryLead:
    "Or choose another hull instead of «{id}» and confirm.",
  recoveryTargetLabel: "Installed replacement hull",
  recoveryConfirmCheck: "I confirm replacing «{id}» (v{version})",
  recoveryConfirmBtn: "Confirm hull recovery",
  recovering: "Replacing…",
  statusLabels: {
    unpinned: "Unpinned",
    matched: "Verified",
    missing: "Missing hull",
    "version-mismatch": "Version mismatch",
  } satisfies Record<IntegrityStatus, string>,
  invalidReasons: {
    invalid_json: "Invalid JSON syntax",
    invalid_id: "Invalid hull identifier",
    invalid_version: "Invalid semantic version (expected X.Y.Z)",
    wrong_world: "Manifest belongs to another world",
    invalid_name: "Invalid hull name",
    duplicate_id: "Duplicate hull ID (existing entry kept)",
    file_too_large: "Manifest file exceeds 64 KiB limit",
    symlink_rejected: "Symbolic links are not allowed",
    unreadable: "File could not be read",
  } as Record<string, string>,
  errors: {
    paused: "Hull changes are unavailable while the ship is paused.",
    owner_required: "Only the ship owner can change the hull binding.",
    unauthorized: "Sign in to access hull registry controls.",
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
    chooseStepTitle: "Выбор корпуса корабля",
    chooseStepLead:
      "Выбрать можно только один раз.",
    back: "Назад",
    continueBtn: "Далее",
    refresh: "Проверить реестр",
    retry: "Повторить",
    loading: "Проверяем реестр корпусов…",
    catalogLoadErrorTitle: "Не удалось загрузить каталог корпусов",
    offlineNotice: "Нужен подключённый сервер проекта.",
    pinGateInterruptedMissing:
      "Корпус «{name}» ({id} v{version}) пропал из каталога. Верните его файл или выберите другой ниже.",
    pinGateConfirmSwitch: "Подтверждаю выбор «{target}» вместо «{previous}»",
    pinGateRecheck: "Перепроверить каталог",
    pinGateResumeBtn: "Возобновить (Play)",
    pinGateFinalizeBtn: "Завершить настройку",
    pinGateFinalizing: "Завершаем настройку…",
    pinGateFinalizeFailed: "Не удалось сохранить проект. Проверьте соединение и повторите.",
    pinGateRefused: "Сервер не принял данные проекта: {reason}",
    shipNameLabel: "Название корабля",
    shipNameInvalid: "2–32 символа: буквы, цифры, пробел, дефис. Хотя бы одна буква или цифра.",
    pausedNotice: "На паузе корпус менять нельзя.",
    readOnlyNotice: "Это может только владелец корабля.",
    invalidHeading: "Пропущенные файлы манифестов",
    recoveredToast: "Теперь корпус «{name}» (v{version}).",
    missingBannerTitle: "Закреплённый корпус отсутствует",
    missingBannerBody:
      "«{name}» ({id} v{version}) не найден в каталоге.",
    mismatchBannerTitle: "Несовпадение версии корпуса",
    mismatchBannerBody:
      "«{name}»: нужна v{expected}, установлена v{installed}.",
    openHullsBtn: "Открыть диагностику корпуса",
    missingTitle: "Файл корпуса исчез",
    missingBody:
      "Нужен корпус «{name}» (ID: {id}, версия {version}), в каталоге его нет.",
    mismatchTitle: "Версия корпуса не совпадает",
    mismatchBody:
      "Нужен «{name}» (ID: {id}) версии {expected}, в каталоге версия {installed}.",
    restoreHint:
      "Верните файл корпуса и нажмите «Проверить реестр».",
    recoveryHeading: "Замена корпуса",
    recoveryLead:
      "Или выберите другой корпус вместо «{id}» и подтвердите.",
    recoveryTargetLabel: "Установленный корпус для замены",
    recoveryConfirmCheck: "Подтверждаю замену «{id}» (v{version})",
    recoveryConfirmBtn: "Подтвердить восстановление",
    recovering: "Заменяем…",
    statusLabels: {
      unpinned: "Не закреплён",
      matched: "Подтверждён",
      missing: "Корпус отсутствует",
      "version-mismatch": "Несовпадение версии",
    },
    invalidReasons: {
      invalid_json: "Некорректный формат JSON",
      invalid_id: "Недопустимый идентификатор корпуса",
      invalid_version: "Некорректная версия (ожидается X.Y.Z)",
      wrong_world: "Манифест относится к другому миру",
      invalid_name: "Некорректное название корпуса",
      duplicate_id: "Дубликат ID корпуса (сохранена существующая запись)",
      file_too_large: "Размер файла манифеста превышает 64 КиБ",
      symlink_rejected: "Символические ссылки запрещены",
      unreadable: "Не удалось прочитать файл",
    },
    errors: {
      paused: "На паузе корпус менять нельзя.",
      owner_required: "Менять корпус может только владелец корабля.",
      unauthorized: "Войдите в проект.",
      hull_not_found: "Выбранный корпус больше не найден в каталоге.",
      hull_version_mismatch: "Версия установленного корпуса изменилась. Обновите каталог.",
      hull_already_pinned: "Корпус уже закреплён.",
      hull_healthy: "Корпус в порядке.",
      hull_unpinned: "Корпус ещё не закреплён.",
      confirmation_mismatch: "Подтверждение не совпадает с ID корпуса.",
      storage_quota: "Не хватает места в хранилище.",
      default: "Не удалось связаться с реестром корпусов.",
    },
  },
  "pt-BR": {
    title: "Casco da nave e registro",
    chooseStepTitle: "Escolher casco da nave",
    chooseStepLead:
      "Só dá para escolher uma vez.",
    back: "Voltar",
    continueBtn: "Continuar",
    refresh: "Reverificar registro",
    retry: "Tentar novamente",
    loading: "Verificando registro de cascos…",
    catalogLoadErrorTitle: "Não foi possível carregar o catálogo de cascos",
    offlineNotice: "É preciso um servidor de projeto conectado.",
    pinGateInterruptedMissing:
      "O casco «{name}» ({id} v{version}) sumiu do catálogo. Restaure o arquivo ou escolha outro abaixo.",
    pinGateConfirmSwitch: "Confirmo escolher «{target}» em vez de «{previous}»",
    pinGateRecheck: "Reverificar catálogo",
    pinGateResumeBtn: "Retomar (Play)",
    pinGateFinalizeBtn: "Concluir configuração",
    pinGateFinalizing: "Concluindo configuração…",
    pinGateFinalizeFailed: "Não foi possível salvar o projeto. Confira a conexão e tente de novo.",
    pinGateRefused: "O servidor não aceitou os dados do projeto: {reason}",
    shipNameLabel: "Nome da nave",
    shipNameInvalid: "2 a 32 caracteres: letras, números, espaços, hífens. Pelo menos uma letra ou número.",
    pausedNotice: "Alterações ficam bloqueadas enquanto a nave está em pausa.",
    readOnlyNotice: "Só o proprietário da nave pode fazer isso.",
    invalidHeading: "Manifestos ignorados",
    recoveredToast: "O casco agora é «{name}» (v{version}).",
    missingBannerTitle: "Casco fixado ausente",
    missingBannerBody:
      "«{name}» ({id} v{version}) não está no catálogo.",
    mismatchBannerTitle: "Versão do casco incompatível",
    mismatchBannerBody:
      "«{name}»: precisa da v{expected}, instalada a v{installed}.",
    openHullsBtn: "Abrir diagnóstico do casco",
    missingTitle: "O arquivo do casco sumiu",
    missingBody:
      "Falta o casco «{name}» (ID: {id}, versão {version}) no catálogo.",
    mismatchTitle: "A versão do casco não confere",
    mismatchBody:
      "Precisa de «{name}» (ID: {id}) versão {expected}; o catálogo tem {installed}.",
    restoreHint:
      "Restaure o arquivo do casco e pressione «Reverificar registro».",
    recoveryHeading: "Trocar o casco",
    recoveryLead:
      "Ou escolha outro casco no lugar de «{id}» e confirme.",
    recoveryTargetLabel: "Casco instalado de destino",
    recoveryConfirmCheck: "Confirmo a troca de «{id}» (v{version})",
    recoveryConfirmBtn: "Confirmar recuperação",
    recovering: "Trocando…",
    statusLabels: {
      unpinned: "Não fixado",
      matched: "Verificado",
      missing: "Casco ausente",
      "version-mismatch": "Versão incompatível",
    },
    invalidReasons: {
      invalid_json: "JSON inválido",
      invalid_id: "Identificador de casco inválido",
      invalid_version: "Versão semântica inválida (esperado X.Y.Z)",
      wrong_world: "Manifesto pertence a outro mundo",
      invalid_name: "Nome de casco inválido",
      duplicate_id: "ID de casco duplicado (entrada existente mantida)",
      file_too_large: "Arquivo de manifesto excede 64 KiB",
      symlink_rejected: "Links simbólicos não são permitidos",
      unreadable: "Não foi possível ler o arquivo",
    },
    errors: {
      paused: "Alterações no casco ficam bloqueadas durante a pausa.",
      owner_required: "Apenas o proprietário da nave pode alterar o vínculo do casco.",
      unauthorized: "Entre no projeto para gerenciar o casco.",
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

export function errorMessage(code: string | undefined, t: typeof en): string {
  return (code && t.errors[code]) || t.errors.default || "Hull registry error.";
}
