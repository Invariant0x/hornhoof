import tracks from "../../contract/tracks.json";

// Import URLs only. The browser requests the selected song on play.
const urls = import.meta.glob<string>("./assets/space/syncwave/radio-*.mp3", {
  query: "?url&no-inline", import: "default", eager: true,
});

const KEY = "hornhoof.ship.syncwave.v1";

export const adjacent = (index: number, step: 1 | -1) => (index + step + tracks.length) % tracks.length;

export function source(index: number, protocol: string) {
  const path = `space/syncwave/radio-${String(index + 1).padStart(2, "0")}.mp3`;
  const url = urls[`./assets/${path}`];
  if (!url) throw new Error("Missing radio track");
  return protocol === "file:" ? `./${path}` : url;
}

export function settings(data?: unknown) {
  const value = (name: string, max: number, fallback = 0) => {
    const n = (data as Record<string, unknown> | null)?.[name];
    return typeof n === "number" && n >= 0 && n <= max ? n : fallback;
  };
  return {
    index: Math.floor(value("index", tracks.length - 1)),
    position: value("position", 3600),
    music: value("music", 100, 44),
    engines: value("engines", 100, 18),
  };
}

export function readSettings() {
  try {
    return settings(JSON.parse(localStorage.getItem(KEY) ?? "null"));
  } catch {
    return settings();
  }
}

// Keep the MP3 on the media element so a local file also plays without CORS.
// A separate, quiet two-second loop supplies engine harmonics and cabin air.
function cabin() {
  const context = new AudioContext();
  const volume = context.createGain();
  volume.gain.value = 0;
  volume.connect(context.destination);
  const rate = context.sampleRate;
  const buffer = context.createBuffer(1, rate * 2, rate);
  const samples = buffer.getChannelData(0);
  let air = 0;
  for (let i = 0; i < samples.length; i++) {
    air = air * 0.94 + (Math.random() - 0.5) * 0.02;
    const t = (2 * Math.PI * i) / rate;
    const edge = Math.min(1, i / 400, (samples.length - i) / 400);
    samples[i] = Math.sin(48 * t) * 0.075 + Math.sin(96.5 * t) * 0.04 + air * edge;
  }
  const loop = context.createBufferSource();
  loop.buffer = buffer;
  loop.loop = true;
  loop.connect(volume);
  loop.start();
  let silenceTimer = 0;
  return {
    level(gain: number) {
      clearTimeout(silenceTimer);
      if (gain && context.state === "suspended") void context.resume().catch(() => {});
      volume.gain.setTargetAtTime(gain, context.currentTime, 0.07);
      if (!gain) {
        silenceTimer = window.setTimeout(() => {
          void context.suspend().catch(() => {});
        }, 450);
      }
    },
    close() {
      clearTimeout(silenceTimer);
      void context.close();
    },
  };
}

export function station(
  audio: HTMLAudioElement,
  initial: ReturnType<typeof settings>,
  notify: (state: ReturnType<typeof settings> & { playing: boolean; failed: boolean }) => void,
) {
  const prefs = { ...initial };
  let active = false;
  let paused = false;
  let disposed = false;
  let generation = 0;
  let fadeTimer = 0;
  let tone: ReturnType<typeof cabin> | undefined;

  function refresh(failed = false) {
    notify({ ...prefs, playing: active, failed });
  }

  function save() {
    if (audio.readyState >= 1 && !audio.seeking) prefs.position = audio.currentTime;
    try {
      localStorage.setItem(KEY, JSON.stringify(prefs));
    } catch {
      // Storage may be disabled in the offline preview.
    }
  }

  // Page visibility is deliberately ignored: only the user's own radio toggle
  // and a confirmed world pause can silence the music.
  function mix() {
    window.clearInterval(fadeTimer);
    const audible = active && !paused;
    const start = performance.now();
    const from = audio.volume;
    const to = audible ? prefs.music / 100 : 0;
    tone?.level(audible ? prefs.engines / 100 : 0);
    fadeTimer = window.setInterval(() => {
      const t = Math.min(1, (performance.now() - start) / 350);
      audio.volume = Math.min(1, Math.max(0, from + (to - from) * t));
      if (t === 1) {
        window.clearInterval(fadeTimer);
        if (!audible) audio.pause();
      }
    }, 30);
  }

  function play() {
    if (paused || disposed) return;
    const current = ++generation;
    if (!audio.src || audio.error) {
      audio.volume = 0;
      audio.src = source(prefs.index, location.protocol);
    }
    if (!tone && typeof AudioContext !== "undefined") {
      try {
        tone = cabin();
      } catch {
        /* The MP3 can still play. */
      }
    }
    active = true;
    refresh();
    mix();
    void audio.play().catch(() => {
      if (current === generation) fail();
    });
  }

  function fail() {
    if (disposed || !active) return;
    active = false;
    mix();
    refresh(true);
  }

  function select(step: 1 | -1) {
    generation++;
    audio.pause();
    prefs.index = adjacent(prefs.index, step);
    prefs.position = 0;
    audio.removeAttribute("src");
    audio.load();
    save();
    if (active) play();
    else refresh();
  }

  const next = () => select(1);
  const restore = () => {
    if (prefs.position > 0 && prefs.position < audio.duration) {
      audio.currentTime = prefs.position;
    }
  };
  const checkpoint = () => {
    if (Math.abs(audio.currentTime - prefs.position) >= 5) save();
  };
  audio.addEventListener("loadedmetadata", restore);
  audio.addEventListener("error", fail);
  audio.addEventListener("ended", next);
  audio.addEventListener("timeupdate", checkpoint);
  window.addEventListener("pagehide", save);

  return {
    toggle() {
      if (!active) return play();
      ++generation;
      active = false;
      save();
      audio.pause();
      audio.volume = 0;
      mix();
      refresh();
    },
    select,
    volume(key: "music" | "engines", level: number) {
      prefs[key] = level;
      refresh();
      save();
      if (active) mix();
    },
    pauseWorld(value: boolean) {
      if (value === paused) return;
      paused = value;
      if (value) {
        ++generation;
        window.clearInterval(fadeTimer);
        if (audio.src) save();
        audio.pause();
        audio.volume = 0;
        tone?.level(0);
      } else if (active) play();
    },
    dispose() {
      disposed = true;
      window.clearInterval(fadeTimer);
      window.removeEventListener("pagehide", save);
      audio.removeEventListener("loadedmetadata", restore);
      audio.removeEventListener("error", fail);
      audio.removeEventListener("ended", next);
      audio.removeEventListener("timeupdate", checkpoint);
      if (audio.src) save();
      audio.pause();
      tone?.close();
    },
  };
}
