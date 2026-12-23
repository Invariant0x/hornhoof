import type { ReactNode } from "react";
import { Download, FileText } from "lucide-react";
import { useCopy } from "#locale";
import s from "./files.module.css";

export type ShownFile = Readonly<{ id: string; name: string; type: string; size: number }>;

export function kindOf(type: string): "image" | "video" | "audio" | "file" {
  if (/^image\/(jpeg|png|webp|gif)$/.test(type)) return "image";
  if (type.startsWith("video/")) return "video";
  if (type.startsWith("audio/")) return "audio";
  return "file";
}

export const byteSize = (b: number, kb: string, mb: string) =>
  b < 1024 * 1024 ? Math.max(1, Math.round(b / 1024)) + " " + kb : (b / 1024 / 1024).toFixed(1) + " " + mb;

const copy = {
  en: { open: (name: string) => "Open " + name, kb: "KB", mb: "MB" },
  ru: { open: (name: string) => "Открыть " + name, kb: "КБ", mb: "МБ" },
  "pt-BR": { open: (name: string) => "Abrir " + name, kb: "KB", mb: "MB" },
};

/** Why a file was not taken, by the server's code. */
export const fileRefused = {
  en: (code: string) =>
    ({
      media_too_large: "The file is larger than 50 MB.",
      media_type_unsupported: "This type of file is not accepted.",
      quota_exceeded: "The project has no space left for files.",
      paused: "Work is paused: files are not uploaded.",
      media_denied: "You may not attach files here.",
      media_not_found: "This file is not available.",
    })[code] ?? "The file did not upload.",
  ru: (code: string) =>
    ({
      media_too_large: "Файл больше 50 МБ.",
      media_type_unsupported: "Такой тип файла не принимается.",
      quota_exceeded: "В проекте не осталось места для файлов.",
      paused: "Работа на паузе: файлы не загружаются.",
      media_denied: "Здесь нельзя прикреплять файлы.",
      media_not_found: "Этот файл недоступен.",
    })[code] ?? "Файл не загрузился.",
  "pt-BR": (code: string) =>
    ({
      media_too_large: "O arquivo tem mais de 50 MB.",
      media_type_unsupported: "Este tipo de arquivo não é aceito.",
      quota_exceeded: "O projeto não tem mais espaço para arquivos.",
      paused: "O trabalho está pausado: arquivos não são enviados.",
      media_denied: "Você não pode anexar arquivos aqui.",
      media_not_found: "Este arquivo não está disponível.",
    })[code] ?? "O arquivo não foi enviado.",
};

type Props = {
  files: readonly ShownFile[];
  /** The address of a file; without one it is named and cannot be taken. */
  url: (id: string) => string | undefined;
  /** Pictures, video and sound get a download row of their own under them. */
  downloadable?: boolean;
  children?: ReactNode;
};

/** Files: pictures, video and sound play in place, the rest is a download. */
export function Files({ files, url, downloadable, children }: Props) {
  const t = useCopy(copy);
  const row = (f: ShownFile, href: string | undefined) => (
    <a key={f.id} className={s.file} href={href} download={f.name} rel="noopener noreferrer" data-missing={!href || undefined}>
      <FileText aria-hidden />
      <span>{f.name}</span>
      <small>{byteSize(f.size, t.kb, t.mb)}</small>
      {/* Says that a press takes the file. */}
      {href && <Download aria-hidden />}
    </a>
  );
  return (
    <div className={s.files}>
      {files.map((f) => {
        const href = url(f.id);
        const kind = href ? kindOf(f.type) : "file";
        if (kind === "file") return row(f, href);
        const shown =
          kind === "image" ? (
            <a key={f.id} className={s.picture} href={href} target="_blank" rel="noopener noreferrer" aria-label={t.open(f.name)}>
              <img src={href} alt={f.name} loading="lazy" />
            </a>
          ) : kind === "video" ? (
            <video key={f.id} className={s.video} src={href} controls preload="metadata" aria-label={f.name} />
          ) : (
            <audio key={f.id} className={s.audio} src={href} controls preload="metadata" aria-label={f.name} />
          );
        return downloadable ? (
          <div key={f.id} className={s.kept}>
            {shown}
            {row(f, href)}
          </div>
        ) : (
          shown
        );
      })}
      {children}
    </div>
  );
}
