const setupPrefs = (() => {
  const key = 'hornhoof.v2.setup';
  const packs = JSON.parse(document.getElementById('catalog').textContent);
  let stored;
  try { stored = JSON.parse(localStorage.getItem(key)); } catch {}
  const available = packs.filter(pack=>!pack.availability);
  const world = available.find(pack => pack.id === stored?.world)?.id || available[0].id;
  const language = stored?.language;
  document.documentElement.dataset.world = world;
  return {key, packs, available, world, language};
})();
