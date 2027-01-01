import { dirname, posix } from "node:path";

// The tool tests describe their temporary repositories in a short form (`shared/features/alpha/view.tsx`,
// `core/src/lib.rs`). This module places each file where the canonical tree keeps it and rewrites the relative
// paths inside the files to match, so the checks are exercised on the real layout.

function inSlice(rest) {
  if (rest === "feature.json" || rest === "contract" || rest.startsWith("contract/")) return rest;
  if (rest.startsWith("tests/") || /\.(?:test|spec)\.[^/]+$/.test(rest)) return rest.startsWith("tests/") ? rest : `tests/${rest}`;
  if (rest.startsWith("ui/") || rest.startsWith("logic/")) return rest;
  return rest.endsWith(".rs") ? `logic/${rest}` : `ui/web/${rest}`;
}

/** `{ path, id }`: the canonical place of a short-form path (`id` set for the files of a slice). */
export function place(path) {
  let m = path.match(/^shared\/features\/([^/]+)\/(.*)$/);
  if (m) return { path: `src/slices/shared/${m[1]}/${inSlice(m[2])}`, id: `shared/${m[1]}`, slice: m[1] };
  m = path.match(/^directions\/([^/]+)\/features\/([^/]+)\/(.*)$/);
  if (m) return { path: `src/slices/directions/${m[1]}/${m[2]}/${inSlice(m[3])}`, id: `directions/${m[1]}/${m[2]}`, slice: m[2] };
  m = path.match(/^shared\/features\/([^/]+)$/);
  if (m) return { path: `src/slices/shared/${m[1]}` };
  m = path.match(/^directions\/([^/]+)\/features\/([^/]+)$/);
  if (m) return { path: `src/slices/directions/${m[1]}/${m[2]}` };
  if (/^(?:shared|directions\/[^/]+)\/features$/.test(path)) return { path: "src/slices" };
  if (path === "shared/main.tsx") return { path: "src/app/web/main.tsx" };
  if (path.startsWith("shared/")) return { path: `src/platform/web/${path.slice("shared/".length)}` };
  if (path.startsWith("core/") || path === "core") return { path: `src/platform/${path}` };
  if (path.startsWith("infrastructure/server")) return { path: path.replace("infrastructure/server", "src/app/server") };
  if (path.startsWith("infrastructure/preview")) return { path: path.replace("infrastructure/preview", "src/app/web") };
  return { path };
}

/** The canonical path of a short-form path. */
export const canonical = (path) => place(path).path;

function rewrite(oldPath, newPath, text) {
  return text.replace(/(["'`(])(\.{1,2}\/[^"'`)\s]*)/g, (whole, quote, spec) => {
    const target = posix.normalize(posix.join(dirname(oldPath), spec));
    const moved = canonical(target);
    if (moved === target && !spec.startsWith("./")) return whole;
    let rel = posix.relative(dirname(newPath), moved);
    if (!rel.startsWith(".")) rel = `./${rel}`;
    return quote + rel;
  });
}

/** A map of short-form paths to contents, as the canonical tree holds them. */
export function translate(files) {
  const out = {};
  for (const [path, content] of Object.entries(files)) {
    const placed = place(path);
    let text = content;
    if (typeof text === "string") {
      if (placed.id && placed.path.endsWith("/feature.json")) {
        try {
          text = JSON.stringify({ id: placed.id, ...JSON.parse(text) }, null, 2) + "\n";
        } catch { /* keep as written */ }
      }
      if (/(?:package|tsconfig)\.json$/.test(path)) text = text.replace(/"\.\/((?:shared|core|infrastructure)\/[^"]*)"/g, (_, rel) => `"./${canonical(rel)}"`);
      if (/\.(?:[cm]?[tj]sx?|css|rs)$/.test(path)) text = rewrite(path, placed.path, text);
    }
    out[placed.path] = text;
  }
  return out;
}
