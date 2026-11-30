import { cleanup, render, screen, within } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { LanguageProvider } from '../src/i18n';
import type { MachineAwayCard, MergeStuckCard } from '../src/types';
import { MachineAway, MergesStuck } from '../src/ui/MachineAway';

const AWAY: MachineAwayCard = {
  id: 'm1',
  hostname: 'studio-laptop',
  owner: { id: 'p1', name: 'Lisa' },
  since: '2026-11-06T08:32:00.000Z',
  back: null,
  agents: 11,
  important: [{ name: 'Olaf', kind: 'orchestrator' }, { name: 'Hana', kind: 'head' }],
};

const shown = (machines: MachineAwayCard[]) => render(<LanguageProvider><MachineAway machines={machines} /></LanguageProvider>);

afterEach(() => {
  cleanup();
  localStorage.clear();
});

describe('a machine that has gone away, as its people read it', () => {
  it('says which and whose, how many agents, who matters and what to do', () => {
    shown([AWAY]);
    const card = screen.getByRole('region', { name: 'Machine studio-laptop (Lisa) is offline' });
    expect(within(card).getByText(/^Offline since .+\. Agents on it: 11\.$/)).toBeInTheDocument();
    expect(within(card).getByText('Among them: orchestrator Olaf, head Hana.')).toBeInTheDocument();
    expect(within(card).getByText('What to do: switch it on and plug it in, sign in to the account, check that Docker has started.')).toBeInTheDocument();
  });

  it('says the same in Russian', () => {
    localStorage.setItem('hh-lang', 'ru');
    shown([AWAY]);
    const card = screen.getByRole('region', { name: 'Машина studio-laptop (Lisa) не на связи' });
    expect(within(card).getByText(/^Не на связи с .+\. Агентов на ней: 11\.$/)).toBeInTheDocument();
    expect(within(card).getByText('Среди них: оркестратор Olaf, руководитель Hana.')).toBeInTheDocument();
    expect(within(card).getByText('Что сделать: включите ее и поставьте на зарядку, войдите в учетную запись, проверьте, что Docker запустился.')).toBeInTheDocument();
  });

  it('names no owner when it has none, and leaves out who matters when nobody on it does', () => {
    shown([{ ...AWAY, owner: null, important: [] }]);
    const card = screen.getByRole('region', { name: 'Machine studio-laptop is offline' });
    expect(within(card).queryByText(/^Among them/)).not.toBeInTheDocument();
  });

  it('shrinks to one line once the machine is back', () => {
    shown([{ ...AWAY, back: '2026-11-06T10:16:00.000Z' }]);
    expect(screen.queryByRole('region')).not.toBeInTheDocument();
    expect(screen.getByText(/^Machine studio-laptop is back: .+\.$/)).toBeInTheDocument();
    expect(screen.queryByText(/What to do/)).not.toBeInTheDocument();
  });

  it('says the line in Russian', () => {
    localStorage.setItem('hh-lang', 'ru');
    shown([{ ...AWAY, back: '2026-11-06T10:16:00.000Z' }]);
    expect(screen.getByText(/^Машина studio-laptop вернулась: .+\.$/)).toBeInTheDocument();
  });
});

const STUCK: MergeStuckCard = {
  id: 'g1',
  label: "dev-mac's copy, uploaded on 25 Nov",
  since: '2026-11-25T07:43:00.000Z',
  tries: 98,
  error: 'The merge stopped: Connection terminated unexpectedly',
};

const stuck = (cards: MergeStuckCard[]) => render(<LanguageProvider><MergesStuck cards={cards} /></LanguageProvider>);

describe('a merge that keeps the history of the database from being cleaned, as the CEO reads it', () => {
  it('says which, since when, how often it was tried, what its last try said, and that nothing is dropped', () => {
    stuck([STUCK]);
    const card = screen.getByRole('region', { name: "Bringing back dev-mac's copy, uploaded on 25 Nov does not go through, and the database's history is not cleaned meanwhile" });
    expect(within(card).getByText(/^Waiting since .+, tried 98 times\. Until it goes through, the history of changes in the database is kept whole and keeps growing\.$/)).toBeInTheDocument();
    expect(within(card).getByText('The last try said: The merge stopped: Connection terminated unexpectedly')).toBeInTheDocument();
    expect(within(card).getByText('Operations is notified to find out why. Nothing it brings back is dropped: only you can decide to give it up.')).toBeInTheDocument();
  });

  it('counts one try as one, and says no last try where it has none', () => {
    stuck([{ ...STUCK, tries: 1, error: null }]);
    expect(screen.getByText(/, tried 1 time\./)).toBeInTheDocument();
    expect(screen.queryByText(/^The last try said/)).not.toBeInTheDocument();
  });

  it('says the same in Russian', () => {
    localStorage.setItem('hh-lang', 'ru');
    stuck([STUCK]);
    const card = screen.getByRole('region', { name: "Не удается вернуть данные (dev-mac's copy, uploaded on 25 Nov), и пока история базы не очищается" });
    expect(within(card).getByText(/^Ждет с .+, 98 попыток\. Пока слияние не пройдет, история изменений в базе хранится целиком и растет\.$/)).toBeInTheDocument();
    expect(within(card).getByText('Последняя попытка: The merge stopped: Connection terminated unexpectedly')).toBeInTheDocument();
    expect(within(card).getByText('Отдел операций получил сигнал и выясняет причину. Ничего из возвращаемого не удаляется: отказаться от этих данных можете только вы.')).toBeInTheDocument();
  });
});
