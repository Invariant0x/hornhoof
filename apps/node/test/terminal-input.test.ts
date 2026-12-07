import { readFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';
import { atEmptyPrompt, inputOf } from '../src/terminal/input.js';
import { real, withoutFooter } from './real-screens.js';

const screen = (name: string) => readFileSync(new URL(`./fixtures/${name}-screen.txt`, import.meta.url), 'utf8');

describe('the input shown by a terminal program', () => {
  it('reads the last Claude input above the status lines', () => {
    expect(inputOf('claude', screen('claude-busy'))).toBe('');
    expect(inputOf('claude', screen('claude-busy').replace('❯ \n', '❯ abc\n'))).toBe('abc');
  });

  it('treats the dim Claude suggestion as an empty input', () => {
    expect(inputOf('claude', screen('claude-idle'))).toBe('');
  });

  it('treats the dim Codex placeholder as empty while the turn runs', () => {
    expect(inputOf('codex', screen('codex-busy'))).toBe('');
  });

  it('keeps typed text even when it matches the Codex placeholder', () => {
    expect(inputOf('codex', screen('codex-typed'))).toBe('Ask Codex to do anything');
  });

  it('ignores a dim Codex history marker when its current input is missing', () => {
    expect(inputOf('codex', 'OpenAI Codex\n\x1b[1;2m›\x1b[0m Earlier user message\nWorking.')).toBeNull();
  });

  it('reads an empty Kimi box as empty, with its footer under it', () => {
    expect(inputOf('kimi', screen('kimi-empty'))).toBe('');
  });

  it('reads typed text only from inside the Kimi box', () => {
    expect(inputOf('kimi', screen('kimi-typed'))).toBe('abc');
    expect(inputOf('kimi', screen('kimi-typed').replace(/^( *│) > abc.*$/m, '$1 > abc\n$1\n$1   second line'))).toBe('abc\n\nsecond line');
  });

  it('finds the Kimi box even when its rules are dim', () => {
    expect(inputOf('kimi', screen('kimi-empty').replace(/^( *[╭╰].*)$/gm, '\x1b[2m$1\x1b[0m'))).toBe('');
  });

  it('reads the latest Kimi box and requires a closing rule', () => {
    expect(inputOf('kimi', screen('kimi-typed') + screen('kimi-empty'))).toBe('');
    expect(inputOf('kimi', '╭─────╮\n│ > abc\n')).toBeNull();
  });

  it('keeps the rest of a multiline prompt when its first line is empty', () => {
    expect(inputOf('codex', 'OpenAI Codex\n› \nUse the new schema.\n')).toBe('Use the new schema.');
  });

  it('requires a closing rule for a Claude box at the top of the screen', () => {
    const draft = '──\n❯ First line.\nSecond line.';
    expect(inputOf('claude', draft)).toBeNull();
    expect(atEmptyPrompt('claude', draft)).toBe(false);
  });

  it('preserves line breaks inside a closed Claude input box', () => {
    expect(inputOf('claude', '──\n❯ First line.\nSecond line.\n──\nStatus')).toBe('First line.\nSecond line.');
  });

  it('reads an unframed Claude prompt without waiting for a closing rule', () => {
    expect(inputOf('claude', 'Claude Code\n❯ First line.\nSecond line.')).toBe('First line.\nSecond line.');
  });

  it('reads a Codex prompt below a rule without waiting for a closing rule', () => {
    expect(inputOf('codex', '──\n› First line.\nSecond line.')).toBe('First line.\nSecond line.');
  });

  it('returns null for a missing input or another program\'s marker', () => {
    expect(inputOf('codex', 'Program is loading.')).toBeNull();
    expect(inputOf('kimi', '❯ \n')).toBeNull();
    expect(inputOf('claude', '› \n')).toBeNull();
    expect(inputOf('antigravity', '❯ \n')).toBeNull();
  });

  it('strips escapes without confusing color values with dim text', () => {
    expect(inputOf('codex', '\x1b[1m›\x1b[0m \x1b[38;2;0;2;0mabc\x1b[0m\n')).toBe('abc');
    expect(inputOf('codex', '› \x1b[2;38;2;0;2;0mSuggestion\x1b[22mabc\x1b[0m\n')).toBe('abc');
  });
});

describe('the input on the real screens of the programs', () => {
  it.each(['codex-0.166.0-first', 'codex-0.166.0-idle', 'codex-0.166.0-busy', 'codex-0.166.0-retrying'])('reads %s as empty, whatever footer is under its input', name => {
    expect(inputOf('codex', real(name))).toBe('');
    expect(atEmptyPrompt('codex', real(name))).toBe(true);
  });

  it('reads what a person typed into real Codex and not its footer', () => {
    expect(inputOf('codex', real('codex-0.166.0-draft'))).toBe('abc draft');
    expect(inputOf('codex', real('codex-0.166.0-multi-line'))).toBe('first line\n  second line');
  });

  it.each([
    ['the real draft under two empty rows', withoutFooter(real('codex-0.166.0-empty-rows-draft'))],
    ['words under one empty row', 'OpenAI Codex\n› \n\nA draft under one empty row\n'],
    ['words under two empty rows', 'OpenAI Codex\n› \n\n\nA draft under two empty rows\n'],
    ['styled words under an empty row', '› \n\n\x1b[36m[Pasted Content 1200 chars]\x1b[39m\n'],
  ])('does not call a Codex input empty with no footer under %s: they may be the rest of a draft', (_name, shown) => {
    expect(inputOf('codex', shown)).toBeNull();
    expect(atEmptyPrompt('codex', shown)).toBe(false);
  });

  it('does not take what stands under real Codex for a footer once its prompt shows no placeholder', () => {
    const noPlaceholder = real('codex-0.166.0-idle').replace('\x1b[2mAsk Codex to do anything', '');
    expect(inputOf('codex', noPlaceholder)).toBeNull();
    expect(atEmptyPrompt('codex', noPlaceholder)).toBe(false);
  });

  it('goes by the placeholder Codex shows only while nothing is typed, with or without a footer under it', () => {
    expect(inputOf('codex', withoutFooter(real('codex-0.166.0-idle')))).toBe('');
    expect(atEmptyPrompt('codex', real('codex-0.166.0-long-session'))).toBe(true);
  });

  it('does not call a bare Codex prompt empty: its rows may not be drawn yet, or may not fit', () => {
    for (const shown of ['OpenAI Codex\n› \n  \n\n', 'OpenAI Codex\n› \n', '› ']) {
      expect(inputOf('codex', shown)).toBeNull();
      expect(atEmptyPrompt('codex', shown)).toBe(false);
    }
  });

  it.each(['kimi-2.2.0-first', 'kimi-2.3.3-first', 'kimi-2.4.1-first', 'kimi-2.5.1-first', 'kimi-2.5.1-after'])('reads %s as empty, in the box Kimi Code draws', name => {
    expect(inputOf('kimi', real(name))).toBe('');
    expect(atEmptyPrompt('kimi', real(name))).toBe(true);
  });

  it('reads what a person typed into real Kimi Code and nothing around it', () => {
    expect(inputOf('kimi', real('kimi-2.5.1-draft'))).toBe('abc draft');
    expect(inputOf('kimi', real('kimi-2.5.1-multi-line'))).toBe('first line\nsecond line');
  });

  it('does not take the welcome box of real Kimi Code for its input', () => {
    const welcome = real('kimi-2.5.1-first').split(/\n(?=.*╭)/).slice(0, 2).join('\n');
    expect(welcome).toContain('Welcome to Kimi Code');
    expect(inputOf('kimi', welcome)).toBeNull();
  });
});

describe('a terminal program at its prompt with nothing typed', () => {
  it('shows so in Claude Code, Codex and Kimi Code with an empty input, and not with words in it', () => {
    expect(atEmptyPrompt('claude', screen('claude-idle'))).toBe(true);
    expect(atEmptyPrompt('claude', screen('claude-busy').replace('❯ \n', '❯ abc\n'))).toBe(false);
    expect(atEmptyPrompt('codex', screen('codex-busy'))).toBe(true);
    expect(atEmptyPrompt('codex', screen('codex-typed'))).toBe(false);
    expect(atEmptyPrompt('kimi', screen('kimi-empty'))).toBe(true);
    expect(atEmptyPrompt('kimi', screen('kimi-typed'))).toBe(false);
  });

  it.each(['idle.ansi', 'busy.ansi', 'queued.txt', 'interrupted.txt'])('reads the Antigravity input between its rules in %s', name => {
    const captured = readFileSync(new URL(`./fixtures/agy-tui/screen-${name}`, import.meta.url), 'utf8');
    expect(inputOf('antigravity', captured)).toBe('');
    expect(atEmptyPrompt('antigravity', captured)).toBe(true);
    const typed = captured.replace(/>(\x1b\[[0-9;]*m)?\n(?=(?:\x1b\[[0-9;]*m)?─)/, '> abc\nsecond line\n');
    expect(inputOf('antigravity', typed)).toBe('abc\nsecond line');
    expect(atEmptyPrompt('antigravity', typed)).toBe(false);
  });

  it('requires both Antigravity input rules and ignores its trust question', () => {
    const trust = readFileSync(new URL('./fixtures/agy-tui/screen-trust.ansi', import.meta.url), 'utf8');
    expect(inputOf('antigravity', trust)).toBeNull();
    expect(atEmptyPrompt('antigravity', trust)).toBe(false);
    expect(inputOf('antigravity', '───\n> incomplete')).toBeNull();
  });

  it('recognizes Antigravity 1.5.19 mode hints as empty input across sessions and turns, while blocking on startup banners and keeping real drafts', () => {
    const idle1412 = readFileSync(new URL('./fixtures/agy-tui/screen-idle.ansi', import.meta.url), 'utf8');
    const done1412 = readFileSync(new URL('./fixtures/agy-tui/screen-done.ansi', import.meta.url), 'utf8');
    const modeText = 'Auto mode: edits & safe commands auto-approved (shift+tab to cycle)';
    const withPrompt = (base: string, line: string) => base.replace(/\x1b\[94m>\x1b\[39m\n/, `\x1b[94m>\x1b[39m${line ? ` ${line}` : ''}\n`);
    const withBanner = (base: string, card: string) => base.replace(/\n(?=\x1b\[90m─{20,}\n\x1b\[94m>)/, `\n${card}\n`);

    const idle1519 = withPrompt(idle1412.replace('1.4.12', '1.5.19'), `\x1b[90m${modeText}\x1b[39m`);
    const clean1519 = idle1412.replace('1.4.12', '1.5.19');
    const cleanBanner = withBanner(clean1519, '  \x1b[90m│\x1b[39m Introducing Gemini 4 Neon\n  \x1b[90m│\x1b[39m \x1b[90mesc to dismiss\x1b[39m');
    expect(atEmptyPrompt('antigravity', cleanBanner)).toBe(false);
    const banner1 = withBanner(idle1519, '  \x1b[90m│\x1b[39m \x1b[1mIntroducing Gemini 4 Neon\x1b[0m\n  \x1b[90m│\x1b[39m Try our newest coding model in Antigravity CLI.\n  \x1b[90m│\x1b[39m \x1b[90mesc to dismiss\x1b[39m');
    const banner2 = withBanner(idle1519, '  \x1b[90m╭────────────────────────────────────────────────────╮\x1b[39m\n  \x1b[90m│\x1b[39m \x1b[1mAuto is now the default agent mode\x1b[0m                 \x1b[90m│\x1b[39m\n  \x1b[90m│\x1b[39m \x1b[90mesc to dismiss\x1b[39m                                     \x1b[90m│\x1b[39m\n  \x1b[90m╰────────────────────────────────────────────────────╯\x1b[39m');
    expect(inputOf('antigravity', banner1)).toBe('');
    expect(atEmptyPrompt('antigravity', banner1)).toBe(false);
    expect(inputOf('antigravity', banner2)).toBe('');
    expect(atEmptyPrompt('antigravity', banner2)).toBe(false);

    /* Fresh session after banners close, after MCP panel closes, and after a completed turn (including wrapped narrow panes). */
    expect(inputOf('antigravity', idle1519)).toBe('');
    expect(atEmptyPrompt('antigravity', idle1519)).toBe(true);
    const done1519 = withPrompt(done1412.replace('1.4.12', '1.5.19'), `\x1b[90m${modeText}\x1b[39m`);
    expect(inputOf('antigravity', done1519)).toBe('');
    expect(atEmptyPrompt('antigravity', done1519)).toBe(true);
    const wrapped1519 = withPrompt(clean1519, '\x1b[90mBest-of-N mode: parallel arms, /model to pick models\x1b[39m\n  \x1b[90m(shift+tab to cycle)\x1b[39m');
    expect(inputOf('antigravity', wrapped1519)).toBe('');
    expect(atEmptyPrompt('antigravity', wrapped1519)).toBe(true);

    /* Named 256-color, bright-black index 8, and tinted truecolor themes render Muted foreground without SGR 2. */
    const darkTheme = withPrompt(idle1412, '\x1b[38;2;110;118;129mPlan mode: research & plan only (shift+tab to cycle)\x1b[39m');
    const paletteTheme = withPrompt(idle1412, '\x1b[38;5;245mAccept-edits mode: file edits auto-approved (shift+tab to cycle)\x1b[39m');
    const ansi8Theme = withPrompt(idle1412, '\x1b[38;5;8mAuto mode: edits & safe commands auto-approved (shift+tab to cycle)\x1b[39m');
    const tintedMuted = '\x1b[38;2;98;114;164m';
    const tintedTheme = withPrompt(clean1519.replaceAll('\x1b[90m', tintedMuted), `${tintedMuted}${modeText}\x1b[39m`);
    expect(atEmptyPrompt('antigravity', darkTheme)).toBe(true);
    expect(atEmptyPrompt('antigravity', paletteTheme)).toBe(true);
    expect(atEmptyPrompt('antigravity', ansi8Theme)).toBe(true);
    expect(atEmptyPrompt('antigravity', tintedTheme)).toBe(true);

    /* Clean empty input, conversation prose and markdown tables mentioning esc to dismiss stay ready. */
    expect(atEmptyPrompt('antigravity', clean1519)).toBe(true);
    const quotedHistory = done1519.replace('  BANANA', '  Press esc to dismiss the notice.');
    const tableHistory = done1519.replace('  BANANA', '  ┌─────┬────────────────┐\n  │ Key │ esc to dismiss │\n  └─────┴────────────────┘');
    expect(atEmptyPrompt('antigravity', quotedHistory)).toBe(true);
    expect(atEmptyPrompt('antigravity', tableHistory)).toBe(true);

    /* Muted argument hints after a slash command leave the typed command intact. */
    expect(inputOf('antigravity', withPrompt(clean1519, '/mcp\x1b[90m (add, remove, list)\x1b[39m'))).toBe('/mcp');

    /* Real user-typed drafts stay non-empty and keep every word, even if they match the mode hint text. */
    const draft = withPrompt(clean1519, 'Check the checkout.\nSecond line.');
    expect(inputOf('antigravity', draft)).toBe('Check the checkout.\nSecond line.');
    expect(atEmptyPrompt('antigravity', draft)).toBe(false);
    const literalDraft = withPrompt(clean1519, modeText);
    expect(inputOf('antigravity', literalDraft)).toBe(modeText);
    expect(atEmptyPrompt('antigravity', literalDraft)).toBe(false);

    /* Dim placeholders and plain first-launch banners are recognized, while selected, highlighted or bold tokens stay. */
    expect(inputOf('antigravity', withPrompt(clean1519, '\x1b[2mAsk anything\x1b[22m'))).toBe('');
    expect(inputOf('antigravity', clean1519.replace(/\x1b\[94m>\x1b\[39m\n/, `\x1b[94m>\x1b[90m ${modeText}\x1b[39m\n`))).toBe('');
    expect(inputOf('antigravity', clean1519.replace(/\x1b\[94m>\x1b\[39m\n/, `\x1b[90m> ${modeText}\x1b[39m\n`))).toBe('');
    expect(inputOf('antigravity', clean1519.replace(/\x1b\[94m>\x1b\[39m\n/, '\x1b[94m>\x1b[2mAsk anything\x1b[22m\n'))).toBe('');
    expect(inputOf('antigravity', withPrompt(clean1519, `\x1b[38:5:245m${modeText}\x1b[39m`))).toBe('');
    expect(inputOf('antigravity', withPrompt(clean1519, `\x1b[38:2::110:118:129m${modeText}\x1b[39m`))).toBe('');
    expect(inputOf('antigravity', withPrompt(clean1519, '\x1b[90;7mselected\x1b[27;m \x1b[90;48;5;236mpasted\x1b[49;39m \x1b[1;32m@a.ts\x1b[22;39m'))).toBe('selected pasted @a.ts');
    expect(atEmptyPrompt('antigravity', withBanner(clean1519, '  Introducing Gemini 4 Neon · esc to dismiss'))).toBe(false);

    /* Carried tmux SGR across wrapped tinted hints, explicit theme drafts, slash dropdowns, and blockquote/scrolled prose. */
    const carriedTinted = clean1519
      .replaceAll('\x1b[90m', '')
      .replace('? for shortcuts\x1b[39m', '? for shortcuts')
      .replace(/\x1b\[94m>\x1b\[39m\n/, `\x1b[94m>${tintedMuted} Auto mode: edits & safe commands\n  (shift+tab to cycle)\n`);
    expect(atEmptyPrompt('antigravity', carriedTinted)).toBe(true);

    const solarizedBase = clean1519.replaceAll('\x1b[90m', '\x1b[38;2;88;110;117m');
    expect(inputOf('antigravity', withPrompt(solarizedBase, '\x1b[38;2;131;148;150mSolarized draft\x1b[39m'))).toBe('Solarized draft');
    expect(inputOf('antigravity', withPrompt(solarizedBase, '\x1b[38;2;101;123;131mLight draft\x1b[39m'))).toBe('Light draft');

    const slashDropdown = (base: string, line: string) =>
      withPrompt(base, line).replace('? for shortcuts\x1b[39m', '\x1b[38;2;248;248;242m/mcp\x1b[39m  Manage MCP servers');
    expect(inputOf('antigravity', slashDropdown(clean1519, '\x1b[38;2;248;248;242m/deploy\x1b[39m'))).toBe('/deploy');
    expect(inputOf('antigravity', slashDropdown(clean1519.replaceAll('\x1b[90m', tintedMuted), `/mcp${tintedMuted} (add, remove, list)\x1b[39m`))).toBe('/mcp');

    const blockquoteProse = done1519.replace('  BANANA', '  │ Note: press esc to dismiss');
    const tinyBoxProse = done1519.replace('  BANANA', '  ╭────────────────╮\n  │ esc to dismiss │\n  ╰────────────────╯');
    const scrolledProse = done1519.slice(done1519.indexOf('  BANANA')).replace('  BANANA', '  In 1.5.19 the startup card shows esc to dismiss');
    expect(atEmptyPrompt('antigravity', blockquoteProse)).toBe(true);
    expect(atEmptyPrompt('antigravity', tinyBoxProse)).toBe(true);
    expect(atEmptyPrompt('antigravity', scrolledProse)).toBe(true);
  });

  it('is not so on a screen with no prompt yet', () => {
    expect(atEmptyPrompt('claude', 'Loading...')).toBe(false);
    expect(atEmptyPrompt('kimi', 'Loading...')).toBe(false);
  });
});
