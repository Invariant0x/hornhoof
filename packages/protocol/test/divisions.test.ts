import { describe, expect, it } from 'vitest';
import { DIVISION_LINK_KINDS, departmentLinks, type DivisionPipeline } from '../src/divisions.js';

/* A campaign: the brief in Management, the text in Content, a video in Video production, the publication in Content again,
   and Video production sends a script it cannot use back to Content. */
const campaign: DivisionPipeline = {
  id: 'campaign',
  name: 'Campaign',
  isDefault: true,
  stages: [
    { id: 'brief', departmentId: 'management', name: 'Brief and goal' },
    { id: 'text', departmentId: 'content', name: 'Text' },
    { id: 'video', departmentId: 'video', name: 'Video' },
    { id: 'publish', departmentId: 'content', name: 'Publish' },
  ],
  links: [
    { from: 'brief', to: 'text', kind: 'next' },
    { from: 'text', to: 'video', kind: 'next' },
    { from: 'video', to: 'publish', kind: 'next' },
    { from: 'video', to: 'text', kind: 'return' },
  ],
};

describe('a division pipeline on the map (#2470)', () => {
  it('knows a link leads forward or back', () => {
    expect(DIVISION_LINK_KINDS).toEqual(['next', 'return']);
  });

  it('joins the departments its stages belong to, in the order of its links, with a return apart from a hand-off', () => {
    expect(departmentLinks(campaign)).toEqual([
      { from: 'management', to: 'content', kind: 'next' },
      { from: 'content', to: 'video', kind: 'next' },
      { from: 'video', to: 'content', kind: 'next' },
      { from: 'video', to: 'content', kind: 'return' },
    ]);
  });

  it('draws two links between the same departments of the same kind once', () => {
    const twice: DivisionPipeline = {
      ...campaign,
      stages: [...campaign.stages, { id: 'cut', departmentId: 'video', name: 'Cut' }],
      links: [...campaign.links, { from: 'text', to: 'cut', kind: 'next' }],
    };
    expect(departmentLinks(twice).filter(l => l.from === 'content' && l.to === 'video')).toEqual([{ from: 'content', to: 'video', kind: 'next' }]);
  });

  it('draws no line for a link between two stages of one department', () => {
    const inside: DivisionPipeline = {
      ...campaign,
      stages: [{ id: 'draft', departmentId: 'content', name: 'Draft' }, { id: 'edit', departmentId: 'content', name: 'Edit' }],
      links: [{ from: 'draft', to: 'edit', kind: 'next' }],
    };
    expect(departmentLinks(inside)).toEqual([]);
  });
});
