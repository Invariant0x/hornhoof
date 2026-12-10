import { fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { LANGUAGES, LanguageProvider } from '../src/i18n';
import type { Department, OrgDivision, StructureItem } from '../src/types';
import { StructureCard } from '../src/ui/StructureCard';
import { mockApi } from './api-mock';

const ITEMS: StructureItem[] = [
  { template: 'operations', checked: true, note: 'Tools and accounts' },
  { template: 'development', checked: true, note: 'Builds both products', products: ['Mascot', 'Characters'] },
  { template: 'design', checked: true, note: 'Characters need a look' },
  { template: 'marketing', checked: true, note: 'Schools need to hear of it' },
  { template: 'sales', checked: true, note: 'Sells to schools' },
  { template: 'business_development', checked: false, note: 'Later' },
  { template: 'support', checked: false, note: 'No customers yet' },
  { template: 'finance', checked: false, note: 'The CEO does it for now' },
];

const PROPOSAL = { id: 'pr1', brief: 'Acme makes characters for schools.', items: ITEMS };
const noop = () => {};

describe('StructureCard', () => {
  it('counts the ticked departments and creates exactly those', async () => {
    const calls = mockApi({ 'POST /api/departments/build': [201, { created: ['a', 'b', 'c', 'd'], removed: [] }] });
    render(<StructureCard proposal={PROPOSAL} departments={[]} onCorrect={noop} />);
    expect(screen.getByText('Company structure')).toBeInTheDocument();
    expect(screen.getByText('Mascot, Characters')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('checkbox', { name: /Design/ }));
    fireEvent.click(screen.getByRole('button', { name: 'Apply (4)' }));
    await vi.waitFor(() => expect(calls).toHaveLength(1));
    expect(calls[0]!.body).toEqual({
      proposalId: 'pr1',
      items: [
        { template: 'operations', note: 'Tools and accounts', staff: true },
        { template: 'development', note: 'Builds both products', products: ['Mascot', 'Characters'], staff: true },
        { template: 'marketing', note: 'Schools need to hear of it', staff: true },
        { template: 'sales', note: 'Sells to schools', staff: true },
      ],
    });
  });

  it('creates new departments with the people of their templates unless that is unticked', async () => {
    const calls = mockApi({ 'POST /api/departments/build': [201, { created: ['a'], removed: [], hired: [] }] });
    render(<StructureCard manual={{ existing: ['operations', 'sales', 'marketing', 'business_development'] }} departments={[]} onCorrect={noop} />);
    const withPeople = screen.getByRole('checkbox', { name: /Hire the people of each template/ }) as HTMLInputElement;
    expect(withPeople.checked).toBe(true);
    fireEvent.click(withPeople);
    fireEvent.click(screen.getByRole('button', { name: 'Apply (1)' }));
    await vi.waitFor(() => expect(calls).toHaveLength(1));
    expect(calls[0]!.body).toEqual({ items: [{ template: 'development', note: '', staff: false }] });
  });

  it('starts at five and keeps Operations ticked', () => {
    render(<StructureCard proposal={PROPOSAL} departments={[]} onCorrect={noop} />);
    expect(screen.getByRole('button', { name: 'Apply (5)' })).toBeInTheDocument();
    const ops = screen.getByRole('checkbox', { name: /Operations/ });
    expect(ops).toBeChecked();
    expect(ops).toBeDisabled();
  });

  it('offers the missing templates with the default ticks when building by hand', async () => {
    const calls = mockApi({ 'POST /api/departments/build': [201, { created: [], removed: [] }] });
    render(<StructureCard manual={{ existing: ['operations', 'sales'] }} departments={[]} onCorrect={noop} />);
    expect(screen.getAllByRole('checkbox').filter(b => b.hasAttribute('data-template'))).toHaveLength(9);
    const ticked = screen.getAllByRole('checkbox').filter(b => b.hasAttribute('data-template') && (b as HTMLInputElement).checked).map(b => b.getAttribute('data-template'));
    expect(ticked).toEqual(['development', 'marketing', 'business_development']);
    fireEvent.click(screen.getByRole('button', { name: 'Apply (3)' }));
    await vi.waitFor(() => expect(calls).toHaveLength(1));
    expect(calls[0]!.body).toEqual({ items: [{ template: 'development', note: '', staff: true }, { template: 'marketing', note: '', staff: true }, { template: 'business_development', note: '', staff: true }] });
  });

  it('shows a change to an existing department by its name', () => {
    const departments = [{ id: 'd9', name: null, templateKey: 'finance' as const, roleCode: 'FIN', about: '', agents: { total: 0, working: 0 }, products: [], teams: [], people: [], employees: [], roles: [] }];
    render(<StructureCard proposal={{ id: 'pr2', brief: 'b', items: [{ department: 'd9', checked: true, note: 'Not yet', remove: true }] }} departments={departments} onCorrect={noop} />);
    expect(screen.getByText('Finance')).toBeInTheDocument();
    expect(screen.getByText('Remove')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Apply (1)' })).toBeInTheDocument();
  });

  it.each(LANGUAGES)('offers Video production by hand in $name and creates it with its people', async ({ id }) => {
    const labels = {
      en: { department: 'Video production', create: 'Apply (1)' },
      ru: { department: 'Производство видео', create: 'Применить (1)' },
    }[id];
    localStorage.setItem('hh-lang', id);
    try {
      const calls = mockApi({ 'POST /api/departments/build': [201, { created: ['video'], removed: [] }] });
      render(<LanguageProvider><StructureCard manual={{ existing: ['operations', 'development', 'marketing', 'sales', 'business_development'] }} departments={[]} onCorrect={noop} /></LanguageProvider>);
      const video = screen.getByRole('checkbox', { name: new RegExp(labels.department) });
      expect(video).not.toBeChecked();
      fireEvent.click(video);
      fireEvent.click(screen.getByRole('button', { name: labels.create }));
      await vi.waitFor(() => expect(calls[0]?.body).toEqual({ items: [{ template: 'video_production', staff: true, note: '' }] }));
    } finally {
      localStorage.removeItem('hh-lang');
    }
  });

  it('locks itself once applied and tells the window', async () => {
    mockApi({ 'POST /api/departments/build': [201, { created: ['a'], removed: [] }] });
    const onDone = vi.fn();
    render(<StructureCard proposal={PROPOSAL} departments={[]} onCorrect={noop} onDone={onDone} />);
    fireEvent.click(screen.getByRole('button', { name: 'Apply (5)' }));
    expect(await screen.findByText('Applied')).toBeInTheDocument();
    expect(onDone).toHaveBeenCalled();
    expect(screen.getByRole('button', { name: 'Apply (5)' })).toBeDisabled();
    for (const box of screen.getAllByRole('checkbox')) expect(box).toBeDisabled();
    expect(screen.queryByRole('button', { name: 'Correct in words' })).not.toBeInTheDocument();
  });

  it('can be hidden only when the window offers it', () => {
    const onHide = vi.fn();
    const { unmount } = render(<StructureCard proposal={PROPOSAL} departments={[]} onCorrect={noop} />);
    expect(screen.queryByRole('button', { name: 'Hide' })).not.toBeInTheDocument();
    unmount();
    render(<StructureCard manual={{ existing: [] }} departments={[]} onCorrect={noop} onHide={onHide} />);
    fireEvent.click(screen.getByRole('button', { name: 'Hide' }));
    expect(onHide).toHaveBeenCalled();
  });

  it('says why the click did not work', async () => {
    mockApi({ 'POST /api/departments/build': [409, { error: { code: 'conflict', message: 'Already applied.', reason: 'proposal_closed' } }] });
    render(<StructureCard proposal={PROPOSAL} departments={[]} onCorrect={noop} />);
    fireEvent.click(screen.getByRole('button', { name: 'Apply (5)' }));
    expect(await screen.findByRole('alert')).toHaveTextContent('This card was already applied or replaced by a newer one.');
  });

  it('hands correcting in words to the window', () => {
    const onCorrect = vi.fn();
    render(<StructureCard proposal={PROPOSAL} departments={[]} onCorrect={onCorrect} />);
    fireEvent.click(screen.getByRole('button', { name: 'Correct in words' }));
    expect(onCorrect).toHaveBeenCalled();
  });

  it('speaks Russian', () => {
    localStorage.setItem('hh-lang', 'ru');
    try {
      render(
        <LanguageProvider>
          <StructureCard proposal={PROPOSAL} departments={[]} onCorrect={noop} />
        </LanguageProvider>,
      );
      expect(screen.getByText('Структура компании')).toBeInTheDocument();
      expect(screen.getByText('Разработка')).toBeInTheDocument();
      expect(screen.getByRole('button', { name: 'Применить (5)' })).toBeInTheDocument();
      expect(screen.getByRole('button', { name: 'Поправить словами' })).toBeInTheDocument();
      /* A department on its own is an отдел in Russian. */
      expect(screen.getByRole('checkbox', { name: /^Сразу нанять в каждый отдел / })).toBeChecked();
    } finally {
      localStorage.removeItem('hh-lang');
    }
  });

  it('previews the sealed native structure proposal in MaterialViewer without calling build or mutating the original text when departments are unticked', async () => {
    const proposalDocId = '22222222-2222-4222-8222-222222222222';
    const contentUrl = `/api/proposals/pr1/materials/${proposalDocId}/content`;
    const sealedText = 'Original structure snapshot:\n- Operations\n- Development (Mascot, Characters)\n- Design';
    const calls: { method: string; path: string; body: unknown }[] = [];
    vi.stubGlobal('fetch', vi.fn(async (path: string, init: RequestInit = {}) => {
      const method = init.method ?? 'GET';
      const body = typeof init.body === 'string' ? JSON.parse(init.body) : undefined;
      calls.push({ method, path, body });
      if (method === 'GET' && path === '/api/proposals/pr1/materials') {
        return new Response(JSON.stringify({
          materialRevision: 1,
          materialDigest: 'c'.repeat(64),
          common: [{
            id: proposalDocId,
            name: 'Company structure proposal.txt',
            kind: 'document',
            format: 'text',
            state: 'available',
            contentUrl,
            downloadUrl: null,
            size: sealedText.length,
            sha256: 'd'.repeat(64),
            mediaType: 'text/plain',
          }],
          options: [],
        }), { status: 200, headers: { 'content-type': 'application/json' } });
      }
      if (method === 'GET' && path === contentUrl) {
        return new Response(sealedText, { status: 200, headers: { 'content-type': 'text/plain; charset=utf-8' } });
      }
      return new Response(JSON.stringify({ created: ['a'], removed: [] }), { status: 201, headers: { 'content-type': 'application/json' } });
    }));

    const proposalWithMaterials = { ...PROPOSAL, materialRevision: 1 } as unknown as typeof PROPOSAL;
    render(<StructureCard proposal={proposalWithMaterials} departments={[]} onCorrect={noop} />);

    const openBtn = await screen.findByRole('button', { name: /Open material: Company structure proposal\.txt/ });
    fireEvent.click(screen.getByRole('checkbox', { name: /Design/ }));
    expect(screen.getByRole('button', { name: 'Apply (4)' })).toBeInTheDocument();

    fireEvent.click(openBtn);
    const dialog = await screen.findByRole('dialog', { name: 'Company structure proposal.txt' });
    expect(await screen.findByText(/Original structure snapshot:/)).toBeInTheDocument();
    expect(screen.getByText('Original proposal. Your changes are not part of it.')).toBeInTheDocument();
    expect(dialog).toBeInTheDocument();
    expect(calls.filter(c => c.method === 'POST')).toEqual([]);

    fireEvent.keyDown(window, { key: 'Escape' });
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Apply (4)' })).toBeInTheDocument();
    expect(calls.filter(c => c.method === 'POST')).toEqual([]);

    fireEvent.click(screen.getByRole('button', { name: 'Apply (4)' }));
    await vi.waitFor(() =>
      expect(calls.find(c => c.method === 'POST')?.body).toMatchObject({
        proposalId: 'pr1',
        materialRevision: 1,
        materialDigest: 'c'.repeat(64),
      }),
    );
  });

  it('shows the localized alert without fake materials when GET /api/proposals/:id/materials returns 503 source_producer_unavailable', async () => {
    mockApi({
      'GET /api/proposals/pr1/materials': [503, { error: { code: 'unavailable', reason: 'source_producer_unavailable' } }],
    });
    const proposalWithMaterials = { ...PROPOSAL, materialRevision: 1 } as unknown as typeof PROPOSAL;
    const { container } = render(<StructureCard proposal={proposalWithMaterials} departments={[]} onCorrect={noop} />);

    expect(await screen.findByRole('alert')).toHaveTextContent('The original proposal document is not available right now. Try again later.');
    expect(container.querySelectorAll('.mat')).toHaveLength(0);
    expect(screen.getByRole('button', { name: 'Apply (5)' })).toBeEnabled();
  });

  describe('a division made, a department split and a move (#2470)', () => {
    const department = (id: string, templateKey: 'finance' | 'design'): Department => ({ id, name: null, templateKey, roleCode: 'X', about: '', agents: { total: 0, working: 0 }, products: [], teams: [], people: [], employees: [], roles: [] });
    const DEPARTMENTS = [department('d9', 'finance'), department('d8', 'design')];
    const GROWTH: OrgDivision = { id: 'v1', name: 'Growth', about: '', templateKey: null, ownerPersonId: null, managerAgentId: null, manager: null, departmentIds: [], pipelines: [] };
    const SHAPES: StructureItem[] = [
      { division: { template: 'marketing' }, checked: true, note: '' },
      { split: 'd9', name: 'Accounting', into: [{ name: 'Payroll', template: 'finance', agents: [] }], checked: true, note: 'By function' },
      { move: 'd8', into: 'v1', checked: true, note: '' },
      { division: { template: 'retail' }, checked: false, note: 'Shops later' },
    ];
    const card = (items = SHAPES) => <StructureCard proposal={{ id: 'pr3', brief: 'b', items }} departments={DEPARTMENTS} divisions={[GROWTH]} onCorrect={noop} />;

    it('names each row by what it does: the division template, the department split with its parts, what moves where', () => {
      render(card());
      expect(screen.getByRole('checkbox', { name: /^Marketing\s*New division/ })).toBeChecked();
      expect(screen.getByText(/one project manager who hands each campaign/)).toBeInTheDocument();
      expect(screen.getByRole('checkbox', { name: /^Finance\s*Split\s*By function/ })).toBeChecked();
      expect(screen.getByText('Accounting, Payroll')).toBeInTheDocument();
      expect(screen.getByRole('checkbox', { name: /^Design into Growth/ })).toBeChecked();
      /* A division template the page has no words for yet is named by its key. */
      expect(screen.getByRole('checkbox', { name: /^retail\s*New division\s*Shops later/ })).not.toBeChecked();
    });

    it('names a division by the name it is given, and a move into a department, or of a division', () => {
      render(card([
        { division: { template: 'marketing', name: 'Marketing Europe' }, checked: true, note: '' },
        { move: 'd8', into: 'd9', checked: true, note: '' },
        { move: 'v1', into: 'd9', checked: true, note: '' },
      ]));
      expect(screen.getByRole('checkbox', { name: /^Marketing Europe/ })).toBeInTheDocument();
      expect(screen.getByRole('checkbox', { name: /^Design into Finance/ })).toBeInTheDocument();
      expect(screen.getByRole('checkbox', { name: /^Growth into Finance/ })).toBeInTheDocument();
    });

    it('applies the ticked rows as they came', async () => {
      const calls = mockApi({ 'POST /api/departments/build': [201, { created: [], removed: [], divisions: ['v2'] }] });
      render(card());
      fireEvent.click(screen.getByRole('button', { name: 'Apply (3)' }));
      await vi.waitFor(() => expect(calls).toHaveLength(1));
      expect(calls[0]!.body).toEqual({
        proposalId: 'pr3',
        items: [
          { division: { template: 'marketing' }, note: '' },
          { split: 'd9', name: 'Accounting', into: [{ name: 'Payroll', template: 'finance', agents: [] }], note: 'By function' },
          { move: 'd8', into: 'v1', note: '' },
        ],
      });
    });

    it('speaks Russian', () => {
      localStorage.setItem('hh-lang', 'ru');
      try {
        render(<LanguageProvider>{card()}</LanguageProvider>);
        expect(screen.getByRole('checkbox', { name: /^Маркетинг\s*Новый отдел/ })).toBeInTheDocument();
        expect(screen.getByText(/с одним менеджером проекта/)).toBeInTheDocument();
        expect(screen.getByRole('checkbox', { name: /^Финансы\s*Разделить/ })).toBeInTheDocument();
        expect(screen.getByText(/^Части/)).toBeInTheDocument();
        expect(screen.getByRole('checkbox', { name: /^Дизайн в Growth/ })).toBeInTheDocument();
      } finally {
        localStorage.removeItem('hh-lang');
      }
    });

    it('calls a new department a департамент in a card that makes a division, in Russian, and hires its people', async () => {
      const calls = mockApi({ 'POST /api/departments/build': [201, { created: ['d10'], removed: [] }] });
      localStorage.setItem('hh-lang', 'ru');
      try {
        render(<LanguageProvider>{card([{ template: 'sales', division: 'v1', checked: true, note: '' }])}</LanguageProvider>);
        expect(screen.getByRole('checkbox', { name: /^Сразу нанять в каждый департамент / })).toBeChecked();
        fireEvent.click(screen.getByRole('button', { name: 'Применить (1)' }));
        await vi.waitFor(() => expect(calls[0]?.body).toEqual({ proposalId: 'pr3', items: [{ template: 'sales', division: 'v1', note: '', staff: true }] }));
      } finally {
        localStorage.removeItem('hh-lang');
      }
    });
  });
});
