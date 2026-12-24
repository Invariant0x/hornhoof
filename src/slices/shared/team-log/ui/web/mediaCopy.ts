import { byteSize, clock as mmss, fileRefused } from "#controls";
import type { Copy } from "#locale";

type Words = {
  attach: string;
  remove: (name: string) => string;
  uploading: string;
  record: string;
  cancelRecording: string;
  hold: string;
  slide: string;
  send: string;
  retry: string;
  recording: (seconds: number) => string;
  fromDevice: string;
  fromProject: string;
  /** A chip of a pasted address before its name is known. */
  projectFile: string;
  loading: string;
  noFiles: string;
  listFailed: string;
  date: (ms: number) => string;
  size: (bytes: number) => string;
  /** Why a file or a letter with files was refused, by the server's code. */
  refused: (code: string) => string;
  voice: (code: string) => string;
  sendRefused: (code: string) => string;
  /** What the agent's CLI made of a sent file: `cli` as the server names it, outcome from a closed set. */
  delivered: (cli: string, outcome: string, name: string) => string;
};

const CLI: Readonly<Record<string, string>> = {
  claude: "Claude",
  kimi: "Kimi",
  antigravity: "Antigravity",
  codex: "Codex",
  opencode: "OpenCode",
};
const cliName = (cli: string) => CLI[cli] ?? cli;

// The platform's "m:ss", under the name the recorder calls it by.
export { mmss };

export const mediaCopy: Copy<Words> = {
  en: {
    attach: "Attach a photo, video or file",
    remove: (name) => "Remove " + name,
    uploading: "Uploading…",
    record: "Record a voice message",
    cancelRecording: "Cancel the recording",
    hold: "Hold to record",
    slide: "Cancel",
    send: "Send",
    retry: "Try again",
    recording: (s) => "Recording " + mmss(s),
    fromDevice: "From this device",
    fromProject: "From the project",
    projectFile: "File from the project",
    loading: "Loading…",
    noFiles: "No files have been sent in this project yet.",
    listFailed: "The list did not load.",
    date: (ms) => new Date(ms).toLocaleDateString("en"),
    size: (b) => byteSize(b, "KB", "MB"),
    refused: fileRefused.en,
    voice: (code) =>
      ({
        denied: "No microphone access",
        no_microphone: "No microphone found. Connect one, then press Try again.",
        unsupported: "This browser cannot record sound. Open the chat in another browser.",
      })[code] ?? "The recording failed.",
    sendRefused: (code) =>
      ({
        too_many_attachments: "At most four files in one message.",
        already_attached: "A file was already sent with another message: remove it.",
        attachments_not_allowed: "Files cannot be sent in this conversation.",
      })[code] ?? "A file was not accepted: remove it and attach it again.",
    delivered: (cli, outcome, name) =>
      cliName(cli) +
      ": " +
      ({
        received: name + " received",
        voice_file: "voice " + name + " sent as a file, no speech recognition",
      }[outcome] ?? name + " not delivered: this file type is not accepted"),
  },
  ru: {
    attach: "Прикрепить фото, видео или файл",
    remove: (name) => "Убрать " + name,
    uploading: "Загружаю…",
    record: "Записать голосовое",
    cancelRecording: "Отменить запись",
    hold: "Удерживайте, чтобы записать",
    slide: "Отмена",
    send: "Отправить",
    retry: "Повторить",
    recording: (s) => "Запись " + mmss(s),
    fromDevice: "С устройства",
    fromProject: "Из проекта",
    projectFile: "Файл из проекта",
    loading: "Загружаю…",
    noFiles: "В проекте пока нет отправленных файлов.",
    listFailed: "Список не загрузился.",
    date: (ms) => new Date(ms).toLocaleDateString("ru"),
    size: (b) => byteSize(b, "КБ", "МБ"),
    refused: fileRefused.ru,
    voice: (code) =>
      ({
        denied: "Нет доступа к микрофону",
        no_microphone: "Микрофон не найден. Подключите микрофон и нажмите «Повторить».",
        unsupported: "Этот браузер не умеет записывать звук. Откройте чат в другом браузере.",
      })[code] ?? "Запись не удалась.",
    sendRefused: (code) =>
      ({
        too_many_attachments: "Не больше четырёх файлов в одном сообщении.",
        already_attached: "Файл уже отправлен с другим сообщением: уберите его.",
        attachments_not_allowed: "В этом разговоре файлы не отправляются.",
      })[code] ?? "Файл не принят: уберите его и прикрепите снова.",
    delivered: (cli, outcome, name) =>
      cliName(cli) +
      ": " +
      ({
        received: name + " получен",
        voice_file: "голос " + name + " передан файлом, распознавания нет",
      }[outcome] ?? name + " не передан: такие файлы не принимаются"),
  },
  "pt-BR": {
    attach: "Anexar foto, vídeo ou arquivo",
    remove: (name) => "Remover " + name,
    uploading: "Enviando…",
    record: "Gravar mensagem de voz",
    cancelRecording: "Cancelar a gravação",
    hold: "Segure para gravar",
    slide: "Cancelar",
    send: "Enviar",
    retry: "Tentar de novo",
    recording: (s) => "Gravando " + mmss(s),
    fromDevice: "Deste dispositivo",
    fromProject: "Do projeto",
    projectFile: "Arquivo do projeto",
    loading: "Carregando…",
    noFiles: "Ainda não há arquivos enviados neste projeto.",
    listFailed: "A lista não carregou.",
    date: (ms) => new Date(ms).toLocaleDateString("pt-BR"),
    size: (b) => byteSize(b, "KB", "MB"),
    refused: fileRefused["pt-BR"],
    voice: (code) =>
      ({
        denied: "Sem acesso ao microfone",
        no_microphone: "Nenhum microfone encontrado. Conecte um e toque em Tentar de novo.",
        unsupported: "Este navegador não grava som. Abra o chat em outro navegador.",
      })[code] ?? "A gravação falhou.",
    sendRefused: (code) =>
      ({
        too_many_attachments: "No máximo quatro arquivos por mensagem.",
        already_attached: "Um arquivo já foi enviado com outra mensagem: remova-o.",
        attachments_not_allowed: "Arquivos não podem ser enviados nesta conversa.",
      })[code] ?? "Um arquivo não foi aceito: remova-o e anexe de novo.",
    delivered: (cli, outcome, name) =>
      cliName(cli) +
      ": " +
      ({
        received: name + " recebido",
        voice_file: "voz " + name + " enviada como arquivo, sem reconhecimento de fala",
      }[outcome] ?? name + " não entregue: tipo de arquivo não aceito"),
  },
};
