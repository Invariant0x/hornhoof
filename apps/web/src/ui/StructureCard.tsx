import { DEPARTMENT_TEMPLATES } from '@hornhoof/protocol/catalog';
import { useState } from 'react';
import { deptLabel, errorText, useT, type Messages } from '../i18n';
import type { ChangeItem, DecidedBy, DivisionItem, MaterialStampView, MoveItem, NewItem, Org, SplitItem, StructureItem, TemplateKey } from '../types';
import { Decides, frozenBy, WaitsForNote } from './DecidedBy';
import { ProposalMaterialsSection, useProposalCardPost, useProposalMaterials } from './RequestMaterials';

type Props = {
  proposal?: MaterialStampView & { id: string; brief: string; items: StructureItem[] };
  /* Building by hand: the templates the company does not have yet, with the default ticks. */
  manual?: { existing: TemplateKey[] };
  departments: Org['departments'];
  /* The company's divisions, for the names of a move (#2470). */
  divisions?: Org['divisions'];
  onCorrect(): void;
  /* Called once its departments are created. */
  onDone?(): void;
  /* Only the hand-made card can be put away; his proposal stays until it is applied or replaced. */
  onHide?(): void;
  /* Someone who may not take the card reads it, with who takes it, and changes nothing. */
  locked?: DecidedBy;
  /* Whom the card waits for, on a list of what waits for more people than one. */
  waitsFor?: string;
};

const isNew = (item: StructureItem): item is NewItem => 'template' in item;
const isChange = (item: StructureItem): item is ChangeItem => 'department' in item;
const isDivision = (item: StructureItem): item is DivisionItem => 'division' in item && typeof item.division === 'object';
const isSplit = (item: StructureItem): item is SplitItem => 'split' in item;
const isMove = (item: StructureItem): item is MoveItem => 'move' in item;
/* Operations is always there: a new one cannot be left out. */
const fixed = (item: StructureItem) => isNew(item) && item.template === 'operations';

/* The departments and divisions of the company, whose names a row gives by id. */
type Places = { departments: Org['departments']; divisions?: Org['divisions'] };

/* A department's name in the person's language, or a division's, by its id. */
function placeName(t: Messages, places: Places, id: string): string {
  const dept = places.departments.find(d => d.id === id);
  return dept ? deptLabel(t, dept) : ((places.divisions ?? []).find(v => v.id === id)?.name ?? '');
}

/* A division template the page has no words for yet is named by its key. */
const divisionTemplate = (t: Messages, key: string) => t.divisionTemplates[key] ?? { name: key, description: '' };

/* What a row names: a new department or division, the department split or changed, or what moves where. */
function nameOf(t: Messages, item: StructureItem, places: Places): string {
  if (isNew(item)) return item.name ?? t.templates[item.template].name;
  if (isDivision(item)) return item.division.name ?? divisionTemplate(t, item.division.template).name;
  if (isMove(item)) return t.card.moveInto(placeName(t, places, item.move), placeName(t, places, item.into));
  return placeName(t, places, isSplit(item) ? item.split : item.department);
}

/* What a row is, beside its name, when its name alone does not say: a new division, a split, a removal. */
function tagOf(t: Messages, item: StructureItem): string | null {
  if (isDivision(item)) return t.card.newDivision;
  if (isSplit(item)) return t.card.split;
  return isChange(item) && item.remove ? t.card.remove : null;
}

/* The list under a row: the parts of a split, the department itself first under its new name, or the products. */
function listOf(t: Messages, item: StructureItem, places: Places): { label: string; names: string[] } | null {
  if (isSplit(item)) return { label: t.card.parts, names: [item.name ?? placeName(t, places, item.split), ...item.into.map(part => part.name)] };
  const products = isNew(item) || isChange(item) ? (item.products ?? []) : [];
  return products.length > 0 ? { label: t.card.products, names: products } : null;
}

/* A card that makes or changes divisions names its new departments by the word for a department inside a division. */
const touchesDivisions = (items: StructureItem[]) => items.some(i => isDivision(i) || isSplit(i) || isMove(i) || (isNew(i) && Boolean(i.division)));
const withPeopleText = (t: Messages, items: StructureItem[]) => (touchesDivisions(items) ? t.card.withPeopleInDivision : t.card.withPeople);

function defaultStructureItems(existing: TemplateKey[] | undefined): StructureItem[] {
  const taken = existing ?? [];
  return DEPARTMENT_TEMPLATES.filter(x => !taken.includes(x.key)).map(x => ({ template: x.key, checked: x.ticked, note: '' }));
}

function initialStructureItems(proposal: Props['proposal'], manual: Props['manual']): StructureItem[] {
  return proposal ? proposal.items : defaultStructureItems(manual?.existing);
}

function itemDescription(t: Messages, item: StructureItem): string {
  if (item.note) return item.note;
  if (isNew(item)) return t.templates[item.template].description;
  return isDivision(item) ? divisionTemplate(t, item.division.template).description : '';
}

function StructureRowText({ item, places, t }: { item: StructureItem; places: Places; t: Messages }) {
  const note = itemDescription(t, item);
  const tag = tagOf(t, item);
  const list = listOf(t, item, places);
  return (
    <span>
      <b>{nameOf(t, item, places)}</b>
      {tag && <em className="t-card-tag">{tag}</em>}
      {note && <small>{note}</small>}
      {list && (
        <small>
          {list.label}: <span>{list.names.join(', ')}</span>
        </small>
      )}
    </span>
  );
}

function StructureRow({
  item,
  checked,
  disabled,
  places,
  t,
  onToggle,
}: {
  item: StructureItem;
  checked: boolean;
  disabled: boolean;
  places: Places;
  t: Messages;
  onToggle: (checked: boolean) => void;
}) {
  const lockedRow = fixed(item);
  return (
    <label className={lockedRow ? 'lock' : ''}>
      <input
        type="checkbox"
        data-template={isNew(item) ? item.template : undefined}
        checked={checked}
        disabled={disabled || lockedRow}
        onChange={e => onToggle(e.target.checked)}
      />
      <StructureRowText item={item} places={places} t={t} />
    </label>
  );
}

/* A new department comes with the people of its template when the card's tick says so, unless the item itself says. */
function buildStructureBody(proposal: Props['proposal'], stamp: Record<string, unknown>, chosen: StructureItem[], withPeople: boolean) {
  // eslint-disable-next-line @typescript-eslint/no-unused-vars -- strip UI-only checked flag from payload items
  const picked = chosen.map(({ checked: _checked, ...rest }) => ('template' in rest ? { ...rest, staff: rest.staff ?? withPeople } : rest));
  return proposal ? { proposalId: proposal.id, ...stamp, items: picked } : { items: picked };
}

function StructureFooter({
  locked,
  sent,
  canCreate,
  label,
  t,
  onCreate,
  onCorrect,
  onHide,
}: {
  locked?: DecidedBy;
  sent: boolean;
  canCreate: boolean;
  label: string;
  t: Messages;
  onCreate: () => void;
  onCorrect: () => void;
  onHide?: () => void;
}) {
  return (
    <div className="f">
      <Decides locked={locked}>
        <button className="btn" type="button" disabled={!canCreate} onClick={onCreate}>
          {label}
        </button>
        {!sent && (
          <button className="btn ghost" type="button" onClick={onCorrect}>
            {t.card.correct}
          </button>
        )}
      </Decides>
      {!sent && onHide && (
        <button className="btn ghost" type="button" onClick={onHide}>
          {t.card.hide}
        </button>
      )}
      {sent && <span className="t-card-state">{t.card.applied}</span>}
    </div>
  );
}

function canSubmitStructure(sent: boolean, busy: boolean, chosenCount: number): boolean {
  if (sent || busy) return false;
  return chosenCount > 0;
}

function patchTickAt(ticks: boolean[], index: number, nextChecked: boolean): boolean[] {
  return ticks.map((v, j) => (j === index ? nextChecked : v));
}

/* The orchestrator's proposal, or the hand-made one: ticks, and one click that creates them. */
export function StructureCard({ proposal, manual, departments, divisions, onCorrect, onDone, onHide, locked, waitsFor }: Props) {
  const t = useT();
  const places = { departments, divisions };
  const [items] = useState<StructureItem[]>(() => initialStructureItems(proposal, manual));
  const [ticks, setTicks] = useState(() => items.map(i => i.checked || fixed(i)));
  const { busy, sent, failure, postProposal } = useProposalCardPost(onDone);
  const proposalMaterials = useProposalMaterials(proposal);
  const chosen = items.filter((_, i) => ticks[i]);
  const label = t.card.apply(chosen.length);

  const toggleRow = (index: number, nextChecked: boolean) => setTicks(prev => patchTickAt(prev, index, nextChecked));
  const rowDisabled = frozenBy(sent, locked);
  const canCreate = canSubmitStructure(sent, busy, chosen.length);
  const [withPeople, setWithPeople] = useState(true);
  const create = () => void postProposal('/api/departments/build', buildStructureBody(proposal, proposalMaterials.stamp, chosen, withPeople));

  return (
    <div className={sent ? 't-card done' : 't-card'}>
      <h4>{t.card.title}</h4>
      <WaitsForNote text={waitsFor} />
      <ProposalMaterialsSection state={proposalMaterials} />
      {items.map((item, i) => (
        <StructureRow key={i} item={item} checked={ticks[i]!} disabled={rowDisabled} places={places} t={t} onToggle={next => toggleRow(i, next)} />
      ))}
      {chosen.some(isNew) && (
        <label>
          <input type="checkbox" checked={withPeople} disabled={rowDisabled} onChange={e => setWithPeople(e.target.checked)} />
          <span>{withPeopleText(t, items)}</span>
        </label>
      )}
      {failure !== null && (
        <p className="alert" role="alert">
          {errorText(t, failure)}
        </p>
      )}
      <StructureFooter locked={locked} sent={sent} canCreate={canCreate} label={label} t={t} onCreate={create} onCorrect={onCorrect} onHide={onHide} />
    </div>
  );
}
