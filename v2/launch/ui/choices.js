const option = document.getElementById('choice-option');

export function showChoices(grid, options, group, selected) {
  const needsRebuild =
    grid.childElementCount !== options.length ||
    options.some((item, i) => grid.children[i].querySelector('input').value !== item.id);
  if (needsRebuild) {
    grid.replaceChildren();
    for (const item of options) {
      const card = option.content.firstElementChild.cloneNode(true);
      const input = card.querySelector('input');
      input.name = group; input.value = item.id;
      grid.append(card);
    }
  }
  for (const [index,item] of options.entries()) {
    const card = grid.children[index], input = card.querySelector('input');
    const name = card.querySelector('.pick-name');
    name.textContent = item.name;
    if (item.detail) {
      const detail = document.createElement('small');
      detail.textContent = item.detail;
      name.append(detail);
    }
    input.checked = item.id === selected;
  }
}
