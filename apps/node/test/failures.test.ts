import { describe, expect, it } from 'vitest';
import { SIGNED_OUT } from '../src/providers/antigravity.js';
import type { Limits } from '@hornhoof/protocol';
import { FAILURE, failure, providerReset, tryAgainAt } from '../src/terminal/failures.js';
import { jobDone } from '../src/runner.js';
import rows from './fixtures/failure-kinds.json' with { type: 'json' };

describe('program failure kinds from captured and documented signals', () => {
  it.each(rows)('$program $kind: $raw', ({ program, raw, kind, retryable }) => {
    const result = FAILURE[program as keyof typeof FAILURE](raw);
    expect(result.kind).toBe(kind);
    expect(result.text.length).toBeGreaterThan(0);
    expect(result.retryable).toBe(retryable ?? ['overloaded', 'rate_limited', 'network', 'cut', 'crash'].includes(kind));
  });
  it.each([
    ['claude', { error: 'server_error', last_assistant_message: 'API Error: 500 Internal Server Error' }],
    ['claude', { error: 'server_error', last_assistant_message: 'API Error: 502 Bad Gateway' }],
    ['codex', { codex_error_info: 'internal_server_error', message: 'Internal Server Error' }],
    ['codex', { codex_error_info: { http_connection_failed: { http_status_code: 502 } }, message: 'Bad Gateway' }],
    ['codex', { codex_error_info: { other: { http_status_code: 599 } }, message: 'Server error' }],
    ['kimi', { code: 'provider.other', name: 'APIStatusError', details: { statusCode: 500 }, message: 'Internal Server Error' }],
    ['kimi', { error_type: 'APIStatusError', error_message: '502 Bad Gateway' }],
  ] as const)('retries %s provider server error %j', (program, raw) => {
    expect(FAILURE[program](raw)).toMatchObject({ kind: 'unknown', retryable: true });
  });
  it('uses the program retryable flag when supplied', () => {
    expect(FAILURE.kimi({ code: 'provider.overloaded', message: 'Busy', retryable: false }).retryable).toBe(false);
    expect(FAILURE.antigravity({ short_error: 'Quota exhausted', retryable: true }).retryable).toBe(true);
  });
  it('uses the Antigravity sign-in signal when its provider is loaded first', () => {
    const short_error = 'Please sign in';
    expect(SIGNED_OUT.test(short_error)).toBe(true);
    expect(FAILURE.antigravity({ short_error })).toMatchObject({ kind: 'auth', retryable: false });
  });
  it('bounds the reason and carries a redacted failure on job.done', () => {
    expect(failure('unknown', 'x'.repeat(3000)).text).toHaveLength(2000);
    const res = { ok: false, sessionId: 'session', result: '', output: '', error: 'agent_failed' as const, limits: null, failure: failure('crash', 'private-token process exited') };
    expect(jobDone('job', res, ['private-token']).failure).toEqual({ kind: 'crash', text: '[hidden] process exited', retryable: true });
    expect(jobDone('job', { ...res, failure: undefined, error: 'cancelled' }, []).failure).toBeUndefined();
  });
});

it('recognizes the captured Kimi StopFailure auth class with its 401 message', async () => {
  const { default: hooks } = await import('./fixtures/turn-hooks.json');
  const hook = hooks.find(h => h.program === 'kimi' && h.event === 'StopFailure' && h.input.error_type === 'APIStatusError')!;
  expect(FAILURE.kimi(hook.input)).toMatchObject({ kind: 'auth', retryable: false });
});

describe('model access denial', () => {
  it('classifies the current Codex access diagnostic explicitly, not as unknown or overload', () => {
    expect(FAILURE.codex({ codex_error_info: { model_access_denied: { http_status_code: 403 } }, message: 'Unable to verify model access' })).toMatchObject({ kind: 'model_access_denied', retryable: false });
  });

  it('keeps server overload separate from access denial and unknown failures', () => {
    expect(FAILURE.codex({ codex_error_info: { server_overloaded: { http_status_code: 503 } }, message: 'Selected model is at capacity' })).toMatchObject({ kind: 'overloaded', retryable: true });
    expect(FAILURE.codex({ codex_error_info: { unauthorized: { http_status_code: 403 } }, message: 'Unauthorized' })).toMatchObject({ kind: 'auth', retryable: false });
    expect(FAILURE.codex({ codex_error_info: { other: { http_status_code: 500 } }, message: 'Internal Server Error' })).toMatchObject({ kind: 'unknown', retryable: true });
  });
});

/* #2149: Codex writes when its usage limit starts over in this machine's own time, and the reading of its limits just
   before it refuses says which window is full. The node gives the refusal both, as the server cannot read the machine's
   time. Made-up times, in the time of the machine the test runs on. */
describe("Codex's reset of its usage limit (#2149)", () => {
  const HOUR = 3_600_000;
  const NOW = new Date(2099, 11, 9, 10, 0).getTime();
  const local = (...at: [number, number, number, number, number, number?]) => new Date(...at).toISOString();

  it("reads the time its words give in this machine's time, today or on the date they name", () => {
    expect(tryAgainAt("You've hit your usage limit. Try again at 3:45 PM.", NOW)).toBe(local(2099, 11, 9, 15, 45));
    expect(tryAgainAt('You\u2019ve hit your usage limit. Visit https://chatgpt.com/settings/usage to purchase more credits or try again at Dec 12th, 2099 12:05 AM.', NOW)).toBe(local(2099, 11, 12, 0, 5));
    expect(tryAgainAt("You've hit your usage limit. Try again at Jan 1st, 2100 12:30 PM.", NOW)).toBe(local(2100, 0, 1, 12, 30));
    expect(tryAgainAt("You've hit your usage limit. Try again later.", NOW)).toBeNull();
    expect(tryAgainAt('Try again at Foo 3rd, 2099 1:00 PM.', NOW)).toBeNull();
  });

  it('gives a refusal the window its last reading says is full, and the reset its words or that reading give', () => {
    const week = { name: 'seven_day', utilization: 1, resetsAt: new Date(NOW + 50 * HOUR).toISOString() };
    const limits: Limits = { status: 'rejected', windows: [{ name: 'five_hour', utilization: 0.4, resetsAt: new Date(NOW + HOUR).toISOString() }, week] };
    const later = failure('usage_limit', "usage_limit_exceeded: You've hit your usage limit. Try again later.");
    expect(providerReset(later, limits, NOW)).toEqual({ ...later, window: 'seven_day', resetsAt: week.resetsAt });
    /* Its words name another time than the full window's: the time is the provider's, the window is not known. */
    const at = failure('usage_limit', "usage_limit_exceeded: You've hit your usage limit. Try again at 3:45 PM.");
    expect(providerReset(at, limits, NOW)).toEqual({ ...at, resetsAt: local(2099, 11, 9, 15, 45) });
    /* The same time to the minute Codex writes it: that window, until then. */
    const exact = { ...week, resetsAt: local(2099, 11, 9, 15, 45, 30) };
    expect(providerReset(at, { status: 'rejected', windows: [exact] }, NOW)).toEqual({ ...at, window: 'seven_day', resetsAt: local(2099, 11, 9, 15, 45) });
    /* Nothing said: neither, and the server waits for a probe. A full window whose reset has passed says nothing. */
    expect(providerReset(later, null, NOW)).toEqual(later);
    expect(providerReset(later, { status: 'rejected', windows: [{ ...week, resetsAt: new Date(NOW - 1000).toISOString() }] }, NOW)).toEqual(later);
    /* Any other failure stays as it is. */
    const busy = failure('overloaded', 'Selected model is at capacity');
    expect(providerReset(busy, limits, NOW)).toBe(busy);
  });
});
