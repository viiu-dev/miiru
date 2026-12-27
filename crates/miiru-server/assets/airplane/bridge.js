const base = '/plugins/airplane-player/';
let stylesheet;

function loadStyles(revision) {
  const href = base + 'airplane-player.css' + revision;
  if (stylesheet?.href === href) return stylesheet.ready;

  const previous = stylesheet;
  const link = document.createElement('link');
  link.rel = 'stylesheet';
  link.href = href;
  const ready = new Promise((resolve, reject) => {
    link.onload = () => {
      previous?.link.remove();
      resolve();
    };
    link.onerror = () => {
      if (stylesheet?.link === link) stylesheet = previous;
      link.remove();
      reject(new Error('The Airplane stylesheet is unavailable.'));
    };
    document.head.append(link);
  });
  stylesheet = { href, link, ready };
  return ready;
}

export async function connect(host, video, signal) {
  const send = (action, detail = {}) => host.dispatchEvent(new CustomEvent('change', {
    bubbles: true, detail: { ...detail, action },
  }));
  host.addEventListener('airplane:episoderequest', ({ detail }) => send('episode', detail), { signal });
  host.addEventListener('airplane:subtitlechange', ({ detail }) => send('subtitle', detail), { signal });
  host.addEventListener('airplane:mine', ({ detail }) => send('mine', detail), { signal });
  host.addEventListener('airplane:cuehover', ({ detail }) => send('cuehover', detail), { signal });
  host.addEventListener('airplane:focuschange', ({ detail }) => send('focus', detail), { signal });

  const response = await fetch('/api/plugins', { signal });
  const plugins = response.ok ? await response.json() : [];
  const plugin = plugins.find(({ id, configured }) => id === 'airplane-player' && configured);
  if (!plugin) throw new Error('Configure Airplane Player in Settings → Plugins.');
  const revision = '?version=' + encodeURIComponent(plugin.version);
  const [{ mountAirplanePlayer }] = await Promise.all([
    import(base + 'airplane-player.js' + revision),
    loadStyles(revision),
  ]);
  signal.throwIfAborted();

  const player = await mountAirplanePlayer(host, {
    signal, video, modelUrl: base + 'cockpit.glb',
    onExit: () => send('exit'),
    onBrowseSubtitles: () => send('browse'),
    onOpenMiiruControls: () => send('controls'),
    onPlaybackRateChange: (rate) => send('rate', { rate }),
    onPlaybackHold: (active) => send('hold', { active }),
    onToggleSecondarySubtitles: () => send('secondary'),
    entryTip: 'Click the CRT to focus. Hold Esc from the pilot seat to leave.',
  });
  if (signal.aborted) return;

  let lastFeedback = host.airplaneState?.feedback?.seq;
  const update = {
    episodes() {
      const data = host.airplaneState.episodes;
      player.setEpisodes(data.items, data.active);
    },
    tracks() {
      const data = host.airplaneState.tracks;
      player.setSubtitleTracks(data.primary ? [data.primary] : [], data.enabled ? data.primary?.id : '');
      player.setSecondarySubtitleTrack(data.secondary, data.secondaryOffset);
    },
    preferences() {
      const { blur, step } = host.airplaneState.preferences;
      player.setSubtitleBlur?.(blur);
      player.setSeekStep?.(step);
    },
    suspended() { player.setSuspended?.(host.airplaneState.suspended); },
    streamStats() { player.setStreamStats(host.airplaneState.streamStats); },
    offsets() { player.setSubtitleOffset(host.airplaneState.offsets, false); },
    feedback() {
      const feedback = host.airplaneState.feedback;
      if (!feedback || feedback.seq === lastFeedback) return;
      lastFeedback = feedback.seq;
      if (feedback.updated) player.notifyAnkiSuccess(`update-${feedback.seq}`);
      if (feedback.message) player.reportStatus(feedback.message);
    },
  };
  // Older plugin bundles keep their current shortcuts and never open the desk.
  if (typeof player.setSuspended === 'function') send('controls-ready');
  host.airplaneUpdate = (field) => update[field]?.();
  for (const field of Object.keys(host.airplaneState ?? {})) host.airplaneUpdate(field);
}
