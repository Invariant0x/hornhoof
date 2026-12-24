import { useState } from "react";
import { fetchVersionSource } from "./client";

/** The code of one version, shown on demand and loaded once; a failed load stays "". */
export function useVersionSource(toolId: string, version: number) {
  const [open, setOpen] = useState(false);
  const [source, setSource] = useState<string>();
  const [loading, setLoading] = useState(false);

  async function toggle() {
    setOpen(!open);
    if (open || source !== undefined) return;
    setLoading(true);
    try {
      setSource((await fetchVersionSource(toolId, version)).source);
    } catch {
      setSource("");
    } finally {
      setLoading(false);
    }
  }

  return { open, loading, source, toggle };
}
