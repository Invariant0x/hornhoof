import { Component, useEffect, useState, type ReactNode } from "react";
import { Button, Notice } from "#controls";
import { useCopy, useLocale, type Copy } from "#locale";
import { placePath, readPlace } from "./address";
import ui from "./access.module.css";

type BoundaryCopy = {
  chunkTitle: string;
  chunkBody: string;
  errorTitle: string;
  retry: string;
  reload: string;
};

const copy: Copy<BoundaryCopy> = {
  en: {
    chunkTitle: "Could not load the application",
    chunkBody: "Some files failed to load or were updated.",
    errorTitle: "Something went wrong",
    retry: "Try again",
    reload: "Reload page",
  },
  ru: {
    chunkTitle: "Не удалось загрузить приложение",
    chunkBody: "Часть файлов не загрузилась или обновилась.",
    errorTitle: "Произошла ошибка",
    retry: "Повторить",
    reload: "Обновить страницу",
  },
  "pt-BR": {
    chunkTitle: "Não foi possível carregar o aplicativo",
    chunkBody: "Alguns arquivos falharam ou foram atualizados.",
    errorTitle: "Algo deu errado",
    retry: "Tentar de novo",
    reload: "Recarregar página",
  },
};

const CHUNK_ERROR_RE =
  /ChunkLoadError|Loading (?:CSS )?chunk|Failed to fetch dynamically imported module|Importing a module script failed|error loading dynamically imported module|Unable to preload CSS|Load failed/i;

export const MAX_IN_PLACE_RETRIES = 1;

export function isChunkLoadError(error: unknown): boolean {
  if (!error) return false;
  if (error instanceof Error) {
    return (
      error.name === "ChunkLoadError" ||
      CHUNK_ERROR_RE.test(error.message) ||
      (error instanceof TypeError && /fetch|module|import/i.test(error.message))
    );
  }
  if (typeof error === "string") return CHUNK_ERROR_RE.test(error);
  return false;
}

// Normalize older links before the first paint. Login and invite fragments stay with Access.
export function cleanReloadParam(href: string): string | null {
  try {
    const url = new URL(href);
    const old = url.protocol !== "file:" && readPlace(url.hash);
    if (old) return placePath(old);
    if (!url.searchParams.has("reloadBuild") && !url.searchParams.has("v")) return null;
    url.searchParams.delete("v");
    url.searchParams.delete("reloadBuild");
    return url.pathname + url.search + url.hash;
  } catch {
    return null;
  }
}

export function markShellBooted() {
  if (typeof document === "undefined") return;
  document.documentElement.dataset.hhBoot = "ready";
  if (typeof window !== "undefined") {
    window.dispatchEvent(new Event("hh:boot"));
  }
}

type InnerProps = {
  children: ReactNode;
  preloadFailed: boolean;
  text: BoundaryCopy;
  language: string;
  onReload: () => void;
};

type InnerState = {
  error?: unknown;
  retries: number;
  reloading: boolean;
};

class ErrorBoundaryInner extends Component<InnerProps, InnerState> {
  state: InnerState = { retries: 0, reloading: false };

  static getDerivedStateFromError(error: unknown): Partial<InnerState> {
    return { error };
  }

  private retryInPlace = () => {
    this.setState((prev) => ({
      error: undefined,
      retries: prev.retries + 1,
    }));
  };

  private reload = () => {
    if (this.state.reloading) return;
    this.setState({ reloading: true });
    this.props.onReload();
  };

  render() {
    const { error, retries, reloading } = this.state;
    const { preloadFailed, text, language, children } = this.props;
    if (!error && !preloadFailed) return children;
    const chunkFailure = preloadFailed || isChunkLoadError(error);
    const canRetryInPlace = !chunkFailure && retries < MAX_IN_PLACE_RETRIES;
    return (
      <main className={ui.wait} lang={language}>
        <div className={ui.card}>
          <h1 className={ui.title}>{chunkFailure ? text.chunkTitle : text.errorTitle}</h1>
          {chunkFailure && <Notice error>{text.chunkBody}</Notice>}
          <div className={ui.actions}>
            {canRetryInPlace ? (
              <Button variant="primary" onClick={this.retryInPlace}>
                {text.retry}
              </Button>
            ) : (
              <Button variant="primary" disabled={reloading} onClick={this.reload}>
                {text.reload}
              </Button>
            )}
          </div>
        </div>
      </main>
    );
  }
}

export function ShellBoundary({
  children,
  onReload = () => location.reload(),
}: {
  children: ReactNode;
  onReload?: () => void;
}) {
  const text = useCopy(copy);
  const { language } = useLocale();
  const [preloadFailed, setPreloadFailed] = useState(false);

  useEffect(() => {
    const onPreloadError = (event: Event) => {
      event.preventDefault();
      setPreloadFailed(true);
    };
    window.addEventListener("vite:preloadError", onPreloadError);
    return () => window.removeEventListener("vite:preloadError", onPreloadError);
  }, []);

  return (
    <ErrorBoundaryInner
      preloadFailed={preloadFailed}
      text={text}
      language={language}
      onReload={onReload}
    >
      {children}
    </ErrorBoundaryInner>
  );
}
