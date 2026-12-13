import workspaceRoutes from './workspace-routes.json' with { type: 'json' };

const el = (id) => document.getElementById(id);
const section = el('scene-step');
let active;

export function leaveWorkspace() {
  if (!active) return;
  active.controller.abort();
  active.map?.destroy();
  active = null;
}

function focusAgent(visit) {
  if (visit.options.page !== workspaceRoutes.map) return;
  if (!el('agent-window')) return;
  const host = el('map-host');
  const cover = el('agent-window').getBoundingClientRect(),
    view = host.getBoundingClientRect();
  const middle =
    cover.width > view.width * 0.75
      ? { x: view.width / 2, y: cover.top / 2 }
      : { x: cover.left / 2, y: view.height / 2 };
  visit.map?.focusAgent?.(middle);
}

export function enterWorkspace(options) {
  const { company, pack, language, labels } = options;
  if (active?.company === company) {
    if (active.options.language !== language || active.options.page !== options.page) {
      const changedLanguage = active.options.language !== language;
      active.options = options;
      if (changedLanguage) active.map?.translate?.(options);
      active.conversation?.update(options);
      el('world-status').textContent = el('world-retry').hidden ? labels.loadingWorld : labels.worldFailed;
    }
    return;
  }
  leaveWorkspace();
  const controller = new AbortController(),
    { signal } = controller;
  const visit = { controller, company, options };
  active = visit;
  const status = el('world-status'),
    workspace = el('workspace'),
    loading = el('world-loading');
  workspace.inert = true;
  section.dataset.state = 'loading';
  loading.hidden = false;
  status.textContent = labels.loadingWorld;
  const bar = el('world-progress');
  bar.value = 0;
  bar.hidden = false;
  status.classList.add('visually-hidden');
  el('world-retry').hidden = true;
  const host = document.createElement('div');
  host.className = 'world-viewport';
  el('map-host').replaceChildren(host);
  async function mount() {
    const artRoot = '/worlds/' + pack.id + '/art/';
    const [runtime, { mountWindow }] = await Promise.all([
      import(pack.engine ? artRoot + 'runtime/world.js' : '/ui/runtime/schematic.js'),
      import('./runtime/window.js'),
      workspaceStyles(),
    ]);
    signal.throwIfAborted();
    const openAgent = () => {
      visit.conversation?.show();
      focusAgent(visit);
    };
    const progress = (value) => {
      if (!signal.aborted) bar.value = Math.max(bar.value, value);
    };
    let scale = 1;
    const onZoom = (value) => {
      scale = value;
      if (!signal.aborted) visit.conversation?.zoom(value);
    };
    progress(0.15);
    const map = await runtime.open({ ...visit.options, artRoot, host, openAgent, signal, progress, onZoom });
    if (signal.aborted) {
      map.destroy();
      return;
    }
    visit.map = map;
    map.translate?.(visit.options);
    el('open-agent').addEventListener('click', openAgent, { signal });
    signal.throwIfAborted();
    const openingOptions = visit.options;
    visit.conversation = await mountWindow(openingOptions, signal, map, scale);
    if (openingOptions !== visit.options && !signal.aborted) await visit.conversation.update(visit.options);
    signal.throwIfAborted();
    progress(1);
    section.dataset.state = 'ready';
    loading.hidden = true;
    workspace.inert = false;
    focusAgent(visit);
  }
  mount().catch(() => {
    if (signal.aborted) return;
    status.textContent = labels.worldFailed;
    bar.hidden = true;
    status.classList.remove('visually-hidden');
    el('world-retry').hidden = false;
    el('world-retry').onclick = () => location.reload();
  });
}

let stylesLoaded;
function workspaceStyles() {
  if (!stylesLoaded)
    stylesLoaded = new Promise((resolve, reject) => {
      const link = document.createElement('link');
      link.rel = 'stylesheet';
      link.href = '/ui/runtime/chrome.css';
      link.onload = resolve;
      link.onerror = reject;
      document.head.append(link);
    });
  return stylesLoaded;
}
