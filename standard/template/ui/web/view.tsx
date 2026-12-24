import { useEffect, useState } from "react";
import type { Feature } from "@contract";

export function describe(data: unknown): string {
  if (data && typeof data === "object" && "ready" in data && data.ready === true) {
    return "API подключён";
  }
  throw new Error("Некорректный ответ API");
}

export default function View({ endpoint }: Feature) {
  const [message, setMessage] = useState("Подключение…");
  useEffect(() => {
    const controller = new AbortController();
    fetch(endpoint, { signal: controller.signal })
      .then((response) => {
        if (!response.ok) throw new Error("API недоступен");
        return response.json();
      })
      .then(describe)
      .then(setMessage)
      .catch((error) => {
        if (!controller.signal.aborted) setMessage(error.message);
      });
    return () => controller.abort();
  }, [endpoint]);
  return <p role="status">{message}</p>;
}
