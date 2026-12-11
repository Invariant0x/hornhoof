// Compile the shipped game chrome from its source stylesheet, keeping the original cascade and media rules.
import postcss from 'postcss';
import { readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';

export function prepareChrome(root, repo) {
  const css = postcss.parse(readFileSync(join(repo, 'apps/web/src/theme.css'), 'utf8'));
  const components =
    /\.(?:inbox(?:-[a-z-]+)?|entry(?:-main|-actions)?|nav-count|orch|t-bar|t-log|t-in|t-wait|t-add|t-term|t-xterm|t-load|t-menu|t-copy|t-drop|chat-(?:in|msg|who|body|send|add|empty|state|steps(?:-list)?|text|note)|agent-(?:window-title|conversation|workspace|strips|strip|panels|panel|task-toggle)|side-panels|side-panel|acard|ac-body|t-line|t-st|t-link|md|chat-picture|picture-add|window-controls|window-(?:close|minimize|full)|bar-word|panel-count|account-menu|am-(?:head|sep)|mi|tabs|tb-brand|avatar|zoom|zbtn|zv|mk-(?:dome|base|dot)|topbar|glass|btn|sr)(?=[\s\W]|$)/;
  css.walkComments((c) => c.remove());
  css.walkRules((rule) => {
    const selected = rule.selectors.filter((s) => components.test(s));
    if (selected.length) rule.selectors = selected;
    else rule.remove();
  });
  css.walkAtRules((rule) => {
    if ((rule.name !== 'media' && rule.name !== 'supports') || !rule.nodes?.length) rule.remove();
  });
  writeFileSync(join(root, 'ui/runtime/chrome.css'), css.toString());
}
