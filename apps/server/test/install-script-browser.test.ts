import { describe, expect, it } from 'vitest';
import { install } from './install-script-helpers.js';

describe('install.sh', () => {

  it('takes a new Mac from the server install command to the local setup page', () => {
    const link = 'http://localhost:8080/setup?code=first-run';
    const r = install({ args: ['server'], tty: '\n', omit: ['brew', 'docker'], env: {
      STUB_OS: 'Darwin', STUB_ARCH: 'arm64', STUB_DOCKER: 'after_start', STUB_SETUP_LINK: link,
    } });
    expect(r.code).toBe(0);
    expect(r.out).toMatch(/^HORNHOOF\nChecking Docker\./);
    expect(r.out).toContain(link);
    const opened = r.calls.filter(call => call.startsWith('open http'));
    expect(opened).toEqual([`open ${link}`]);
    const issued = r.calls.findIndex(call => call.includes('cli.js setup-link'));
    expect(issued).toBeGreaterThanOrEqual(0);
    expect(r.calls.indexOf(`open ${link}`)).toBeGreaterThan(issued);
  });

  it('prints a setup link on another host for manual use', () => {
    const link = 'https://company.example.test/setup?code=first-run';
    const r = install({ args: ['server'], tty: '\n', env: { STUB_OS: 'Darwin', STUB_SETUP_LINK: link } });
    expect(r.code).toBe(0);
    expect(r.out).toContain(link);
    expect(r.calls).not.toContain(`open ${link}`);
  });

  it('opens the sign-in link in the browser', () => {
    const r = install({ env: { STUB_OS: 'Darwin', STUB_ARCH: 'arm64', STUB_STATUS: 'after_login', STUB_LOGIN_URL: 'https://claude.ai/oauth/authorize?code=1', STUB_LOGIN_UNTIL_LOOKS: '2' } });
    expect(r.code).toBe(0);
    expect(r.calls).toContain('open https://claude.ai/oauth/authorize?code=1');
  });

  it('opens only https sign-in links', () => {
    for (const link of ['file:///etc/passwd', '-a Terminal']) {
      const r = install({ env: { STUB_OS: 'Darwin', STUB_ARCH: 'arm64', STUB_STATUS: 'after_login', STUB_LOGIN_URL: link, STUB_LOGIN_UNTIL_LOOKS: '2' } });
      expect(r.code).toBe(0);
      expect(r.calls.filter(c => c.startsWith('open '))).toEqual([]);
    }
  });
});
