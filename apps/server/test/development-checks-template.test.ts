import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import { renderInstructions } from '../src/modules/agents/instructions.js';
import { loadTemplates } from '../src/modules/templates/load.js';

const templates = loadTemplates(fileURLToPath(new URL('../../../templates', import.meta.url)));
const body = (id: string) => templates.skills.get(id)!.body;
const filesFor = (id: string) => {
  const role = templates.roles.get(id)!;
  return renderInstructions(templates, {
    id: 'a', companyId: 'c', kind: 'worker', name: 'Alex', roleKey: id,
    skills: role.skills.filter(skill => skill.on).map(skill => skill.id), overrides: {}, templateHashes: {},
  } as Parameters<typeof renderInstructions>[1], { company: 'Acme', department: 'Development', product: null }).skills;
};

describe('development check ownership', () => {
  it.each(['DEV-ENG', 'DEV-BE', 'DEV-FE'])('delivers %s its selected implementation method separately from identity', id => {
    const implement = filesFor(id).find(file => file.name === 'dev-implement')!.body;
    expect(implement).toMatch(/failing test/i);
    expect(implement).toMatch(/Run affected checks in your own workspace/);
    expect(implement).toMatch(/submit its exact SHA[\s\S]*observed results and concerns/);
  });

  it.each(['DEV-TEST', 'DEV-QA'])('delivers %s broader checks only for an assigned full validation', id => {
    const policy = filesFor(id).find(file => file.name === 'dev-testing-policy')!.body;
    expect(policy).toMatch(/If assigned full candidate validation/);
    for (const check of ['whole suite', 'browser engines', 'mutation', 'coverage', 'quality measurements', 'live']) expect(policy, check).toContain(check);
    expect(policy).toMatch(/after a fix rerun failed and affected checks/);
  });

  it('makes author verification the same for ordinary and small tasks', () => {
    const implement = body('dev-implement');
    expect(implement).toMatch(/Run affected checks in your own workspace/);
    expect(implement).toMatch(/submit its exact SHA, requirements-to-tests, observed results/);
    expect(implement).not.toMatch(/Finish[^\n]*(formatter|linter|type checker|crapper|dryer)/);
    const selection = body('dev-testing-policy').split('\n').find(line => line.startsWith('- **T2:'))!;
    expect(selection).toMatch(/configured integration branch or an eligible release candidate branch/i);
    expect(selection).not.toMatch(/lint|crapper|dryer/);
    const ordinary = body('dev-testing-policy').split('\n').find(line => line.startsWith('- **T3:'))!;
    expect(ordinary).toContain('affected tests');
    expect(ordinary).toMatch(/ordinary implementation uses its affected tests/);
  });

  it('assigns broader checks through the task and keeps each verification ability self-contained', () => {
    expect(body('dev-gates')).toMatch(/When broader validation is assigned/);
    expect(body('dev-testing-policy')).toMatch(/If assigned full candidate validation/);
    expect(body('dev-work-pipeline')).toMatch(/When a full candidate validation is assigned/);
    expect(body('dev-language-rules')).toContain('run_tests');
    expect(body('dev-review-diff')).not.toMatch(/developer runs them before submitting|one reviewer[^.]*runs mutator/);
    expect(templates.roles.get('DEV-REV')!.body).not.toMatch(/runs mutator/);
  });
});

describe('where change checks run and what proves them', () => {
  it('selects workspace checks and expands to the affected package when needed', () => {
    for (const id of ['hh-run-checks', 'dev-implement']) {
      expect(body(id), id).toMatch(/affected checks|affected tests/i);
      expect(body(id), id).toMatch(/expand(?:ing)? to the affected package/i);
      expect(body(id), id).toMatch(/unproved scope/i);
    }
  });

  it('reads the author\'s description of the local checks they ran and reruns what the reviewer doubts', () => {
    for (const id of ['dev-review-verdict', 'dev-review-diff']) expect(body(id), id).toMatch(/author's description of the local checks they ran[^.]*rerun what you doubt in your own workspace/);
  });
});

describe('who repairs a finding', () => {
  it('repairs work through the assigned owner and preserves independent evidence', () => {
    expect(body('hh-fix-loop')).toMatch(/assigned repair owner[\s\S]*preserve the checked version for independent review/i);
    expect(body('hh-check-work')).toMatch(/independent verdict[\s\S]*preserve the candidate[\s\S]*findings to the repair owner/i);
  });

  it('keeps acceptance findings with the head, never sending the candidate back to its author', () => {
    const acceptance = body('dev-qa-acceptance');
    expect(acceptance).not.toMatch(/as tasks|fast path|verification\.defect|back to its author/);
    expect(acceptance).toMatch(/blocking finding[^.]*"blocked"/);
  });

  it('keeps every finding with the stage that found it, on the turn branch, and sends none back to a developer', () => {
    for (const id of ['dev-task-flow', 'dev-gates']) {
      expect(body(id), id).toMatch(/Tests fixes[^.]*(?:source|tests)[^.]*on the turn branch/);
      expect(body(id), id).not.toMatch(/source defect to Development|return a source defect/i);
    }
    expect(body('dev-gates')).toMatch(/nothing returns to the developer who wrote the code/);
    expect(body('dev-task-flow')).toMatch(/fix what they find on the turn branch themselves, with no return to you/);
    /* Both skills a developer reads tell the two cases apart the same way: a route that lists checks, skipped ones too,
       is handed in with submit, and its developer pushes nothing to a turn branch. */
    expect(body('dev-gates')).toMatch(/Where task\.echelons lists no Review, Security or Tests stage for the task, a coding task's own route is Development only/);
    expect(body('dev-gates')).toMatch(/Where it lists one, even a skipped one, the task has checks of its own: the developer hands it in with submit and pushes nothing to a turn branch/);
  });

  it('has the checker of a task with checks of its own work on the task branch and leave the turn branch to the head', () => {
    const [flow] = body('dev-task-flow').split('\n').filter(line => /stage of a task with checks of its own/.test(line));
    expect(flow, "dev-task-flow's paragraph for the checker of a task with checks of its own").toBeDefined();
    expect(flow).toMatch(/you work on that task's branch at the pinned candidate, not on the turn branch/);
    expect(flow).toMatch(/hand it on with submit, verdict or report, as the stage asks/);
    expect(flow).toMatch(/Review and Security fix what they find on that branch; Tests repairs only tests there and reports a defect in the source with done false[^.]*verification\.delta/);
    expect(flow).toMatch(/Push nothing to a turn branch: only the head fast-forwards it, after the last stage, to the checked commit/);
    expect(flow).toMatch(/Where the turn branch went on after the hand-in, Tests merges it into the task branch, checks the merge and submits it[^.]*review\.baseCommit/);
    const gates = body('dev-gates');
    expect(gates).toMatch(/Its Review, Security and Tests check that task's own branch at the pinned candidate and push nothing to a turn branch either/);
    expect(gates).toMatch(/where the turn branch went on after the hand-in, Tests merges it into the task branch, checks the merge and submits it/);
    expect(gates).toMatch(/on the turn branch for a batch and on the task's branch for a task with checks of its own/);
    expect(gates).toMatch(/for a task with checks of its own it repairs only tests, on the task's branch, and reports a defect in the source with done false, naming the repair in verification\.delta/);
  });

  it('keeps every rule of checking the whole turn branch to a batch, whose tasks have no checks of their own', () => {
    expect(body('dev-task-flow')).toMatch(/A task whose task\.echelons lists none of them is checked in a batch\. When you hold a batch stage \(Review, Security or Tests\) you work on the whole turn branch, never on a task's branch/);
    expect(body('dev-task-flow')).toMatch(/In a batch, Tests fixes the defects it finds, in source or in tests, on the turn branch itself/);
    expect(body('dev-gates')).toMatch(/In a batch, Tests fixes what it finds, in source or in tests, on the turn branch/);
    for (const id of ['dev-task-flow', 'dev-gates']) {
      /* The CEO's rule stays whole: the one read of the turn branch before main covers a task whose own Security stage is skipped. */
      expect(body(id), id).toMatch(/For a task with checks of its own, its own Security stage reads its branch before the head takes it into the turn; the read of the whole turn branch still covers every task whose own Security stage is skipped/);
      expect(body(id), id).not.toMatch(/takes the place of that read/);
      expect(body(id), id).not.toMatch(/check the whole turn once/);
    }
  });

  it('lets Tests take the main line or the turn of its own department into a candidate whose own change passed and check it again there', () => {
    for (const id of ['dev-task-flow', 'dev-gates']) {
      expect(body(id), id).toMatch(/own change passed[^.]*main line or the open turn branch of its own department[^.]*merges the current head of that line/);
      expect(body(id), id).not.toMatch(/"submit"/);
    }
  });
});

describe('the base a review compares with', () => {
  it.each(['dev-review-diff', 'dev-security-review'])('%s compares the candidate with its own base, not the main line', id => {
    expect(body(id)).not.toMatch(/<main line>/);
    expect(body(id)).toMatch(/task\.review[^.]*`source\.baseCommit`[^.]*`commit`/);
  });
});

describe('turnkey work', () => {
  it('uses the assigned route and keeps its echelons out of the task text', () => {
    expect(body('orch-company')).toMatch(/actual route[\s\S]*other teams use their department's selected route/i);
    expect(body('hh-brief-members')).toMatch(/never write the echelons[^.]*into a task's text/i);
  });

  it('uses a route with an eligible checker when independent proof is required', () => {
    for (const id of ['hh-lead-tasks', 'orch-plan-turn', 'orch-company']) {
      expect(body(id), id).toMatch(/turnkey[\s\S]*independent check|turnkey[\s\S]*independent work/i);
      expect(body(id), id).toMatch(/eligible checker|required independent checker/i);
    }
  });

  /* A stage's "pieces" and "whole batch each" are modes of a stage, not of a turn. */
  it('names no mode of a turn and no tool to plan one', () => {
    for (const id of ['orch-plan-turn', 'orch-company', 'hh-head', 'hh-lead-tasks', 'dev-lead']) expect(body(id), id).not.toMatch(/plan_turn|\bturn mode\b|\bmode of (?:a|the) turn\b/i);
  });

  it('tells a developer that a coding task without checks of its own has Development only, and to hand the branch on and go to the next task', () => {
    const flow = body('dev-task-flow');
    expect(flow).toMatch(/Where task\.echelons lists no Review, Security or Tests stage for the task, a coding task's own route is Development only/);
    expect(flow).toMatch(/own route is Development only[\s\S]*Review, Security and Tests[\s\S]*once, on the whole turn branch/);
    expect(flow).toMatch(/with no return to you/);
    expect(flow).toMatch(/Go straight on to your next task/);
    expect(flow).not.toMatch(/turnkey|report done true/i);
    /* submit belongs to a task with checks of its own alone. */
    for (const line of flow.split('\n').filter(line => /\bsubmit\b/i.test(line))) expect(line).toMatch(/(?:has|of a task with) checks of its own/);
  });
});
