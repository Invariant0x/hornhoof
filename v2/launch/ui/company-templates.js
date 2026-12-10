const catalog = JSON.parse(document.getElementById('company-templates').textContent);
const options = document.getElementById('template-grid');
const option = document.getElementById('template-option');

function textFor(template, language) {
  return template.labels[language] || template.labels.en;
}

export function renderTemplates(language, selected) {
  const choice = catalog.some(t => t.key === selected) ? selected : '';
  if (!options.childElementCount) {
    for (const template of catalog) {
      const card = option.content.firstElementChild.cloneNode(true);
      card.querySelector('input').value = template.key;
      options.append(card);
    }
  }
  for (const [i, template] of catalog.entries()) {
    const card = options.children[i];
    card.querySelector('span').textContent = textFor(template, language).name;
    card.querySelector('input').checked = template.key === choice;
  }
  return choice;
}

function departments(element, names, label) {
  element.hidden = !names.length;
  element.textContent = names.length ? label + ': ' + names.join(', ') : '';
}

export function describeTemplate(language, selected, label) {
  const template = catalog.find(t => t.key === selected) || catalog[0];
  const text = textFor(template, language);
  document.getElementById('template-detail').textContent = text.description;
  departments(document.getElementById('template-departments'), text.departments, label);
}

export function showCompanyTemplate(language, selected, label) {
  const template = catalog.find(t => t.key === selected);
  const text = template && textFor(template, language);
  document.getElementById('scene-template').textContent = text ? text.name + ' · ' : '';
  departments(document.getElementById('company-departments'), text?.departments || [], label);
}
