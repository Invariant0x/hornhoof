// Compile the shipped game chrome from its source stylesheet, keeping the original cascade and media rules.
import postcss from 'postcss';
import { readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';

export function prepareChrome(root, repo) {
  const css = postcss.parse(readFileSync(join(repo, 'apps/web/src/theme.css'), 'utf8'));
  const components =
    /\.(?:inbox(?:-[a-z-]+)?|entry(?:-main|-actions)?|nav-count|orch|t-bar|t-log|t-in|t-wait|t-add|t-term|t-xterm|t-load|t-menu|t-copy|t-drop|chat-(?:in|msg|who|body|send|add|empty|state|steps(?:-list)?|text|note)|agent-(?:window-title|conversation|workspace|strips|strip|panels|panel|task-toggle)|side-panels|side-panel|acard|ac-body|t-line|t-st|t-link|md|chat-picture|picture-add|window-controls|window-(?:close|minimize|full)|bar-word|panel-count|account-menu|am-(?:head|sep)|mi|tabs|tb-brand|avatar|zoom|zbtn|zv|mk-(?:dome|base|dot)|topbar|glass|btn|sr)(?=[\s\W]|$)/;
  const subList =
    /\.(?:emp(?:-[a-z0-9-]+)?|people|people-head|head-actions|subs|edge|edge-in|tbl|tbl-frame|dt|sorth|sortbar|sortb|sa-w|sa|rowbtn|result|nothing|tools|tools-r1|tools-r2|linkbtn|search|ic|chipf|fgroup|status|pm|nm|nmg|nm-l|name-end|pay-sign|dot|where-machine|where-list|cell-lim|cell-na|limit-held|num|bar|muted|lbl|wcard|machine(?!-)|cv-head|cv-ident|cv-title|card-panel|card-tabs|card-tablist|tab-face|tab-count|tab-name|tab-mark|cb-(?:rows|bar|head|blocks|block|body|frame|title|note|meter|acts|row|halves)|tk-(?:sum|split|model)|plans|plan(?!-)|panel|form-card|form-head|form-grid|form-title|form-foot|busy-swap|kind-switch|kind-card|key-form|api-form)(?=[\s\W]|$)/;
  css.walkComments((c) => c.remove());
  css.walkRules((rule) => {
    const selected = rule.selectors.filter((s) => components.test(s));
    const subSelected = rule.selectors
      .filter((s) => !components.test(s) && subList.test(s))
      .map((s) => `:where(.subscriptions-page) ${s}`);
    const all = [...selected, ...subSelected];
    if (all.length) rule.selectors = all;
    else rule.remove();
  });
  css.walkAtRules((rule) => {
    if ((rule.name !== 'media' && rule.name !== 'supports' && rule.name !== 'container') || !rule.nodes?.length) rule.remove();
  });
  writeFileSync(join(root, 'ui/runtime/chrome.css'), css.toString());
}
