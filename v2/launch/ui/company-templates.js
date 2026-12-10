import {showChoices} from './choices.js';
const catalog = JSON.parse(document.getElementById('company-templates').textContent);
const grid = document.getElementById('template-grid');

function art(pack, start, lang, size = '') {
  return '/worlds/' + pack.id + '/art/' + size + (start.art[lang] || start.art.en);
}

export function renderTemplates(pack, lang, selected, labels) {
  const choice = catalog.find(t => t.key === selected) || catalog[0];
  showChoices(grid,catalog.map(t => ({id:t.key,name:(t.labels[lang] || t.labels.en).name})), 'company-template',choice.key);
  const start = pack.starts[choice.key];
  const image = document.getElementById('preview-art');
  image.srcset = art(pack,start,lang,'small-') + ' 432w, ' + art(pack,start,lang) + ' 880w';
  image.sizes = '(max-width:600px) 90vw, (max-width:900px) 84vw, 800px';
  image.src = art(pack,start,lang);
  const details = document.getElementById('template-details');
  if (details.lang !== lang) {
    details.lang = lang;
    details.replaceChildren(...catalog.map(t => {
      const text = t.labels[lang] || t.labels.en;
      const pane = document.createElement('div'), title = document.createElement('h2');
      const description = document.createElement('p');
      title.textContent = text.name;
      description.textContent = t.key ? text.description : labels.emptyStart;
      pane.append(title,description);
      if (t.key) {
        const counts = document.createElement('small');
        counts.textContent = labels.composition(text.departments.length,t.products);
        pane.append(counts);
      }
      return pane;
    }));
  }
  for (const [i,t] of catalog.entries()) details.children[i].inert = t !== choice;
  const guide = document.getElementById('preview-guide');
  guide.hidden = !pack.templateGuide;
  guide.textContent = pack.templateGuide?.[lang] || pack.templateGuide?.en || '';
  return choice.key;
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
