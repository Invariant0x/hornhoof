import { join } from 'node:path';
import { TEMPLATE_KEYS, type TemplateKey, type Texts } from '@hornhoof/protocol';
import { DIVISION_LINK_KINDS, type DivisionLinkKind } from '@hornhoof/protocol/divisions';
import { z } from 'zod';
import type { Checker } from '../../checker.js';

/* A division's template (#2470): the departments it is made of, each from a department's template with all of its roles or
   some, its project manager, and its pipelines, whose stages are its departments and whose links go forward and back. Its
   name and description are in the locale files; the names of its departments, pipelines and stages are written as the
   department templates write theirs. A division template copies nothing of a department's: it names its key. */

type Lang = Texts;

export type DivisionDepartment = { key: string; template: TemplateKey; name: string; roles: string[] | null };
export type DivisionStageTemplate = { key: string; department: string; name: string };
export type DivisionLinkTemplate = { from: string; to: string; kind: DivisionLinkKind };
export type DivisionPipelineTemplate = { key: string; name: string; isDefault: boolean; stages: DivisionStageTemplate[]; links: DivisionLinkTemplate[] };
export type DivisionTemplate = {
  key: string;
  title: Lang;
  description: Lang;
  /* The role its project manager is hired in. */
  manager: string;
  departments: DivisionDepartment[];
  pipelines: DivisionPipelineTemplate[];
  body: string;
};

/* What the division's file is checked against: the roles of each department template, and the project managers' roles. */
export type DivisionKnown = {
  roster(key: TemplateKey): readonly { id: string; kind: string }[];
  managers: ReadonlyMap<string, unknown>;
};

/* How the templates' loader reads a file and the words of a template, which this loader shares. */
export type TemplateReader = {
  list(dir: string): string[];
  read(file: string): { head: unknown; body: string };
  parsed<T>(schema: Checker<T>, file: string, head: unknown): T;
  words(id: string, file: string): { title: Lang; description: Lang };
};

const Key = z.string().regex(/^[a-z][a-z0-9_-]*$/);
const Name = z.string().trim().min(1).max(60);

const DivisionHead = z.strictObject({
  key: Key,
  manager: z.string().trim().min(1),
  default: Key,
  departments: z.array(z.strictObject({ key: Key, template: z.enum(TEMPLATE_KEYS), name: Name, roles: z.array(z.string()).min(1).optional() })).min(1),
  pipelines: z.array(z.strictObject({
    key: Key,
    name: Name,
    stages: z.array(z.strictObject({ key: Key, department: Key, name: Name })).min(1),
    links: z.array(z.strictObject({ from: Key, to: Key, kind: z.enum(DIVISION_LINK_KINDS) })).default([]),
  })).min(1),
});
type DivisionHead = z.infer<typeof DivisionHead>;

const repeated = (keys: string[]): string | undefined => keys.find((key, i) => keys.indexOf(key) !== i);

/* A department takes roles of its own template only, and its head always: a department works through its head. */
function checkDepartment(file: string, known: DivisionKnown, d: DivisionHead['departments'][number]): void {
  if (!d.roles) return;
  const roster = known.roster(d.template);
  for (const role of d.roles) if (!roster.some(r => r.id === role)) throw new Error(`${file}: ${role} is not a role of ${d.template}.`);
  const head = roster.find(r => r.kind === 'head');
  if (head && !d.roles.includes(head.id)) throw new Error(`${file}: ${d.key} leaves out ${head.id}, the head of ${d.template}.`);
}

/* A stage is one of the division's departments; a link joins two stages of its own pipeline, once for each kind. */
function checkPipeline(file: string, divisionKey: string, departments: Set<string>, p: DivisionHead['pipelines'][number]): void {
  const twice = repeated(p.stages.map(s => s.key));
  if (twice) throw new Error(`${file}: ${p.key} has the stage ${twice} twice.`);
  for (const s of p.stages) if (!departments.has(s.department)) throw new Error(`${file}: ${s.key} is in ${s.department}, which is no department of ${divisionKey}.`);
  const stages = new Set(p.stages.map(s => s.key));
  for (const l of p.links) {
    for (const end of [l.from, l.to]) if (!stages.has(end)) throw new Error(`${file}: ${p.key} links ${l.from} to ${l.to}, which is no stage of it.`);
    if (l.from === l.to) throw new Error(`${file}: ${p.key} links ${l.from} to itself.`);
  }
  const link = repeated(p.links.map(l => `${l.from} ${l.to} ${l.kind}`));
  if (link) throw new Error(`${file}: ${p.key} has the link ${link} twice.`);
}

function parseDivision(file: string, head: DivisionHead, known: DivisionKnown): void {
  if (!known.managers.has(head.manager)) throw new Error(`${file}: ${head.manager} is no project manager role.`);
  const twice = repeated(head.departments.map(d => d.key));
  if (twice) throw new Error(`${file}: the department ${twice} is there twice.`);
  for (const d of head.departments) checkDepartment(file, known, d);
  const pipelines = head.pipelines.map(p => p.key);
  if (repeated(pipelines)) throw new Error(`${file}: the pipeline ${repeated(pipelines)} is there twice.`);
  if (!pipelines.includes(head.default)) throw new Error(`${file}: the default ${head.default} is none of its pipelines.`);
  const departments = new Set(head.departments.map(d => d.key));
  for (const p of head.pipelines) checkPipeline(file, head.key, departments, p);
}

/* The divisions' templates, in divisions: one file each, named by its key. There may be none. */
export function loadDivisions(dir: string, known: DivisionKnown, reader: TemplateReader): Map<string, DivisionTemplate> {
  const divisions = new Map<string, DivisionTemplate>();
  const folder = join(dir, 'divisions');
  for (const f of reader.list(folder)) {
    const file = join(folder, f);
    const { head: raw, body } = reader.read(file);
    const head = reader.parsed(DivisionHead, file, raw);
    if (`${head.key}.md` !== f) throw new Error(`${file} must be named ${head.key}.md.`);
    parseDivision(file, head, known);
    divisions.set(head.key, {
      key: head.key,
      ...reader.words(head.key, file),
      manager: head.manager,
      departments: head.departments.map(d => ({ key: d.key, template: d.template, name: d.name, roles: d.roles ?? null })),
      pipelines: head.pipelines.map(p => ({ key: p.key, name: p.name, isDefault: p.key === head.default, stages: p.stages, links: p.links })),
      body,
    });
  }
  return divisions;
}
