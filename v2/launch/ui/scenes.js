const options = document.getElementById('scenario-grid');
const template = document.getElementById('scenario-card');

function artwork(pack, scenario, language, prefix = '') {
  return '/worlds/' + pack.id + '/art/' + prefix + (scenario.art[language] || scenario.art.en);
}

export function renderScenarios(pack, language, choice) {
  const cards = pack.scenarios.map(scenario => {
    const card = template.content.firstElementChild.cloneNode(true);
    const input = card.querySelector('input');
    const name = scenario.name[language] || scenario.name.en;
    input.value = scenario.id;
    input.checked = scenario.id === choice;
    input.setAttribute('aria-label', name);
    const detail = card.querySelector('.detail');
    detail.id = 'description-' + scenario.id;
    detail.textContent = scenario.detail[language] || scenario.detail.en;
    input.setAttribute('aria-describedby', detail.id);
    card.querySelector('.name').textContent = name;
    card.querySelector('img').src = artwork(pack, scenario, language, 'small-');
    return card;
  });
  options.replaceChildren(...cards);
}

export function renderScene(pack, scenario, language, goal) {
  const image = document.getElementById('scene-art');
  const full = artwork(pack, scenario, language);
  image.previousElementSibling.srcset = artwork(pack, scenario, language, 'small-');
  image.src = full;
  image.alt = scenario.detail[language] || scenario.detail.en;
  document.getElementById('scene-goal').textContent = goal;
  return scenario.name[language] || scenario.name.en;
}
