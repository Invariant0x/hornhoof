const catalog = JSON.parse(document.getElementById('company-templates').textContent);
const grid = document.getElementById('template-grid');
const option = document.getElementById('template-option');

function art(pack, start, lang, size = '') {
  return '/worlds/' + pack.id + '/art/' + size + (start.art[lang] || start.art.en);
}

export function renderTemplates(pack, lang, selected, labels) {
  const guide = document.getElementById('template-guide');
  guide.hidden = !pack.templateGuide;
  guide.textContent = pack.templateGuide?.[lang] || pack.templateGuide?.en || '';
  const choice = catalog.some(t => t.key === selected) ? selected : '';
  if (!grid.childElementCount) {
    for (const template of catalog) {
      const card = option.content.firstElementChild.cloneNode(true);
      card.querySelector('input').value = template.key;
      grid.append(card);
    }
  }
  for (const [i,template] of catalog.entries()) {
    const text = template.labels[lang] || template.labels.en;
    const card = grid.children[i], input = card.querySelector('input');
    const detail = card.querySelector('.detail');
    detail.id = 'template-detail-' + i;
    detail.textContent = template.key ? text.description : labels.emptyStart;
    const counts = card.querySelector('.counts');
    counts.hidden = !template.key;
    counts.textContent = template.key ? labels.composition(text.departments.length,template.products) : '';
    card.querySelector('.name').textContent = text.name;
    card.querySelector('img').src = art(pack,pack.starts[template.key],lang,'small-');
    input.setAttribute('aria-label',text.name);
    input.setAttribute('aria-describedby',detail.id);
    input.checked = template.key === choice;
  }
  return choice;
}

export function renderCompany(pack, company, lang, labels) {
  const template = catalog.find(t => t.key === (company.template || ''));
  const text = template && (template.labels[lang] || template.labels.en);
  const previous = pack.scenarios.find(s => s.id === company.scenario);
  const start = previous || pack.starts[template.key];
  const image = document.getElementById('scene-art');
  image.previousElementSibling.srcset = art(pack,start,lang,'small-');
  image.src = art(pack,start,lang);
  image.alt = previous ? previous.detail[lang] || previous.detail.en : (template.key ? text.description : labels.emptyStart);
  const sceneName = previous && (previous.name[lang] || previous.name.en);
  document.getElementById('scene-type').textContent = [company.template || !previous ? text?.name : '',sceneName].filter(Boolean).join(' · ');
  const departments = document.getElementById('company-departments');
  departments.hidden = !text?.departments.length;
  departments.textContent = departments.hidden ? '' : labels.departments + ': ' + text.departments.join(', ');
}
