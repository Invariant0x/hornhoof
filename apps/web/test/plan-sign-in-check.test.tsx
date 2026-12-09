import { render, screen, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { LanguageProvider } from '../src/i18n';
import { en } from '../src/i18n/en';
import { ru } from '../src/i18n/ru';
import { orchestratorStatus } from '../src/screens/Map';
import { Subscriptions } from '../src/screens/Subscriptions';
import type { SubView } from '../src/types';
import { ME, MACHINE, mockApi, SUBS } from './api-mock';
import { waitFor, rowOf, openCards, planTab, fact } from './subscriptions-helpers';

/* #2436: a plan whose node finds no sign-in says on its card what that node's check said, on which machine and when, where
   to sign in and that a sign-in in a browser or an app does not count, and how many turns wait for it; its row in the list
   and the line of the work that waits say how many too. A node that has said nothing since Hornhoof started is not
   checked yet: the card says so, never an old time. */

const CHECKED = '2026-12-09T08:30:00.000Z';
const claude = (checkedAt: string | null, signInWaits = 37): SubView => ({
  ...SUBS[0]!, status: 'needs_login', online: true, signInWaits,
  machines: [{ ...MACHINE, hostname: 'dev-mac', status: 'needs_login', online: true, checkedAt, hostOnline: true }],
});
const at = (language: string) => new Intl.DateTimeFormat(language, { dateStyle: 'medium', timeStyle: 'short' }).format(new Date(CHECKED));
const fixBlock = (card: HTMLElement) => card.querySelector('.cb-lead');

async function opened(language: string, sub: SubView) {
  localStorage.setItem('hh-lang', language);
  mockApi({ 'GET /api/nodes/commands': [200, { commands: [] }], 'GET /api/machines': [200, { machines: [] }], 'GET /api/subscriptions': [200, { subscriptions: [sub] }] });
  render(<LanguageProvider><Subscriptions me={ME} /></LanguageProvider>);
  const row = await waitFor(() => screen.getByRole('row', { name: /^Claude\b/ }));
  const listed = row.textContent;
  openCards();
  return { listed, card: rowOf('Claude') };
}

describe("a plan's sign-in as its node checked it (#2436)", () => {
  it.each([
    ['en', "The plan's node on dev-mac checked the sign-in at", 'and found none.', 'Sign in to Claude on dev-mac with the Sign in button of this card. A sign-in in a browser or in the desktop app does not count.', '37 turns wait for this sign-in.', '37 turns wait', 'Machines', 'Sign-in checked'],
    ['ru', 'Нода плана на dev-mac проверила вход', ': входа нет.', 'Войдите в Claude на dev-mac кнопкой «Войти» этой карточки. Вход в браузере или в настольном приложении не считается.', 'Этого входа ждут: 37 ходов в очереди.', 'в очереди 37 ходов', 'Машины', 'Вход проверен'],
  ])('says in %s which node found no sign-in and when, where to sign in, and how many turns wait', async (language, checked, found, where, waits, listedWaits, tab, label) => {
    const { listed, card } = await opened(language, claude(CHECKED));
    const fix = fixBlock(card)!.textContent!;
    expect(fix).toContain(`${checked} ${at(language)}`);
    expect(fix).toContain(found);
    expect(fix).toContain(where);
    expect(fix).toContain(waits);
    expect(listed).toContain(listedWaits);
    expect(fact(within(planTab(card, tab)).getByRole('region', { name: 'dev-mac' }), label)).toBe(at(language));
  });

  it.each([
    ['en', "The plan's node on dev-mac has not checked the sign-in since Hornhoof started.", 'Machines', 'Sign-in checked', 'Not yet since Hornhoof started'],
    ['ru', 'Нода плана на dev-mac еще не проверяла вход с запуска Hornhoof.', 'Машины', 'Вход проверен', 'Еще нет с запуска Hornhoof'],
  ])('says in %s that a node silent since Hornhoof started has not checked the sign-in yet, with no time', async (language, unchecked, tab, label, notYet) => {
    const { card } = await opened(language, claude(null, 0));
    const fix = fixBlock(card)!.textContent!;
    expect(fix).toContain(unchecked);
    expect(fix).not.toMatch(/checked the sign-in at|проверила вход/);
    expect(fix).not.toMatch(/turns? waits?|ждут/);
    expect(fact(within(planTab(card, tab)).getByRole('region', { name: 'dev-mac' }), label)).toBe(notYet);
  });

  it('says on the line of the work that waits on which machine and how many turns wait for the login', () => {
    expect(orchestratorStatus(en, claude(CHECKED))).toBe('Waiting for the Claude login on dev-mac: 37 turns wait');
    expect(orchestratorStatus(en, claude(CHECKED, 1))).toBe('Waiting for the Claude login on dev-mac: 1 turn waits');
    expect(orchestratorStatus(ru, claude(CHECKED, 2))).toBe('Ждет входа в Claude на dev-mac: в очереди 2 хода');
    expect(orchestratorStatus(en, claude(CHECKED, 0))).toBe('Waiting for the Claude login on dev-mac');
  });
});
