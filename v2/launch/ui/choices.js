const option = document.getElementById('choice-option');

export function showChoices(grid, options, group, selected, marker) {
  if (!grid.childElementCount) {
    for (const item of options) {
      const card = option.content.firstElementChild.cloneNode(true);
      const input = card.querySelector('input');
      input.name = group; input.value = item.id;
      grid.append(card);
    }
  }
  for (const [index,item] of options.entries()) {
    const card = grid.children[index], input = card.querySelector('input');
    card.querySelector('.pick-name').textContent = item.name;
    card.querySelector('.pick-state').textContent = '✓ ' + marker;
    input.checked = item.id === selected;
  }
}
