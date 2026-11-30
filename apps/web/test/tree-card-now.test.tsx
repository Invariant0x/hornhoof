import type { EchelonsSnapshot, EchelonStep } from '@hornhoof/protocol/echelons';
import { cleanup, render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it } from 'vitest';
import { LanguageProvider } from '../src/i18n';
import { en } from '../src/i18n/en';
import { ru } from '../src/i18n/ru';
import { AgentWindowContext } from '../src/screens/AgentWindowContext';
import { TreeView } from '../src/screens/TreeView';
import { WorkflowStages } from '../src/ui/TaskWorkflow';
import { DEV_TREE, TREE_ORG } from './api-mock';
import { RULES } from './css';

const step = (stage: EchelonStep['stage'], reason: string): EchelonStep =>
  ({ stage, status: 'skipped', reason, ownerAgentId: null, inputCandidateId: null, candidateId: null });
const workflow = (stages: EchelonStep[]): EchelonsSnapshot => ({
  kind: 'development_echelons', version: 1, resultKind: 'code', revision: 3, stage: 'development', phase: 'active', ownerAgentId: null, stages, abilities: {},
  candidateId: null, assignment: null, security: { required: false, reason: null, addedBy: null },
});
/* Every reason the server skips a stage for (apps/server/src/modules/tasks: echelons-store, echelons-assign, route-records). */
const SKIPS = ['small_task', 'same_executor', 'no_declared_risk', 'no_department_checker', 'author_check_passed'];

afterEach(() => {
  cleanup();
  localStorage.removeItem('hh-lang');
});

describe('employee card on the department map', () => {
  const agent = DEV_TREE.lines[0]!.agent.id;

  it('wraps the Now line inside the label and value grid, with no ticker, no tooltip and no select-all', async () => {
    const user = userEvent.setup();
    render(<AgentWindowContext.Provider value={() => {}}><LanguageProvider>
      <TreeView tree={DEV_TREE} department={TREE_ORG.departments.find(d => d.id === 'd2')!} onOpenTask={() => {}} />
    </LanguageProvider></AgentWindowContext.Provider>);
    await user.click(document.querySelector(`.dept-chip[data-row="${agent}"] .schip`)!);
    const card = screen.getByRole('dialog');
    const grid = card.querySelector('dl.facts')!;
    expect([...grid.querySelectorAll('dt')].map(dt => dt.textContent)).toEqual([en.dept.tree.cRole, en.dept.tree.cTask, en.dept.tree.cNow]);
    expect(grid.querySelector('dd:nth-of-type(1)')).toHaveTextContent('Backend engineer');
    const now = grid.querySelector('dd:nth-of-type(3)')!;
    expect(now.textContent).not.toBe('');
    expect(now.querySelector('.ticker, .ast, [title]')).toBeNull();
    const line = now.querySelector<HTMLElement>('.now-line')!;
    expect(line.style.userSelect).toBe('');
    const decls = RULES.filter(rule => rule.selectors.some(s => s.includes('.now-line') || s.startsWith('.tview .tv-card'))).map(rule => rule.decls);
    expect(decls.length).toBeGreaterThan(0);
    for (const d of decls) {
      expect(d['user-select'] ?? '').not.toBe('all');
      expect(d['-webkit-user-select'] ?? '').not.toBe('all');
      expect(d['white-space'] ?? '').not.toBe('nowrap');
      expect(d.animation ?? 'none').toBe('none');
    }
    for (const rule of RULES.filter(rule => rule.selectors.some(s => s.includes('.now-line')))) expect(rule.decls.border ?? '').toBe('');
    expect(RULES.find(rule => rule.selectors.includes('.tview .tv-card .now-line'))?.decls['white-space']).toBe('normal');
  });

  it('names every stage-skip reason in English words and never shows a raw code', () => {
    render(<LanguageProvider><WorkflowStages resolveOwner={id => id} workflow={workflow([...SKIPS.map((reason, i) => step((['architecture', 'review', 'security', 'tests', 'cleanup'] as const)[i]!, reason)), step('development', 'brand_new_reason')])} /></LanguageProvider>);
    const list = screen.getByRole('list', { name: en.tasks.echelons.heading });
    for (const raw of [...SKIPS, 'brand_new_reason']) expect(list.textContent).not.toContain(raw);
    expect(within(list).getByText('Same executor')).toBeTruthy();
    expect(within(list).getByText('No checker in the department')).toBeTruthy();
    expect(within(list).getByText(en.tasks.echelons.otherReason)).toBeTruthy();
  });

  it('names every stage-skip reason in Russian words and never shows a raw code', () => {
    localStorage.setItem('hh-lang', 'ru');
    render(<LanguageProvider><WorkflowStages resolveOwner={id => id} workflow={workflow([...SKIPS.map((reason, i) => step((['architecture', 'review', 'security', 'tests', 'cleanup'] as const)[i]!, reason)), step('development', 'brand_new_reason')])} /></LanguageProvider>);
    const list = screen.getByRole('list', { name: ru.tasks.echelons.heading });
    for (const raw of [...SKIPS, 'brand_new_reason']) expect(list.textContent).not.toContain(raw);
    for (const reason of SKIPS) expect(within(list).getByText(ru.tasks.echelons.reasons[reason as keyof typeof ru.tasks.echelons.reasons])).toBeTruthy();
    expect(within(list).getByText(ru.tasks.echelons.otherReason)).toBeTruthy();
  });
});
