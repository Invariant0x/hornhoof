// The pack supplies the art and rules. The workspace supplies the saved company.
import { generateWorldTerrain } from '../../../apps/web/src/world/terrain-engine';
import { syncLiveSnapshotToCity } from '../../../apps/web/src/world/live-sync';
import { createResidentSimulation } from '../../../apps/web/src/world/residents';
import { IsometricWorldEngine } from '../../../apps/web/src/world/renderer';
import { openingCity } from './opening-city.ts';

export async function openCity(
  manifest,
  { host, company, departments, labels, signal, openAgent, artRoot, progress, onZoom },
) {
  const pack = { ...manifest, art: { ...manifest.art, baseUrl: artRoot + 'runtime/' } };
  const snapshot = openingCity(company, departments, labels.orchestrator);
  const ruler = snapshot.orchestrator.id;
  const terrain = generateWorldTerrain(pack, { seed: company.id, mapSize: pack.mapSize });
  const state = syncLiveSnapshotToCity(pack, terrain, snapshot);
  const simulation = createResidentSimulation(pack, state.city, snapshot, { rulerOnEmptyLot: true });
  const engine = await IsometricWorldEngine.create({
    host,
    pack,
    terrainMap: terrain,
    quality: 'auto',
    initialCenterTile: state.city.center,
    onStats: (stats) => onZoom(stats.zoom),
    onSelectResident: (resident) => {
      if (resident?.agentId === ruler) openAgent();
    },
  });
  try {
    signal.throwIfAborted();
    if (state.worldMode !== 'empty_lot') engine.setCityRenderState(state);
    engine.setResidentSimulation(simulation);
    const resident = simulation.residents.find((person) => person.agentId === ruler);
    if (!(await engine.prepareResident(ruler))) throw Error('Missing resident artwork');
    const focusAgent = (point) => {
      engine.setSelectedResidentId(resident.id);
      engine.centerOnResident(ruler);
      const current = engine.getResidentScreenPoint(ruler);
      if (point && current) engine.panByScreen(point.x - current.x, point.y - current.y);
    };
    focusAgent();
    while (true) {
      signal.throwIfAborted();
      const { done, total } = engine.bakeVisibleStep(7);
      progress(0.45 + (0.55 * done) / Math.max(total, 1));
      if (done >= total) break;
      await new Promise(requestAnimationFrame);
    }
    engine.flushVisibleBakes();
    return {
      destroy: () => engine.destroy(),
      zoom: (factor) => engine.setZoom(engine.getStats().zoom * factor),
      fit: () => engine.fitToCity(),
      focusAgent,
    };
  } catch (err) {
    engine.destroy();
    throw err;
  }
}
