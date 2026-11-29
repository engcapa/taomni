const { useCallback, useEffect, useRef } = globalThis.__taomniHost.React;
const events = ["loadstart", "durationchange", "loadedmetadata", "loadeddata", "canplay", "seeking", "seeked", "play", "pause", "ended"];

function ranges(value) {
  return Array.from({ length: value?.length ?? 0 }, (_, index) => [value.start(index), value.end(index)]);
}

export function mediaSnapshot(player) {
  if (!player) return {};
  const readyState = player.readyState;
  const metadataReady = readyState >= 1;
  const duration = metadataReady ? player.duration : null;
  // WebKitGTK's maxTimeSeekable recalculates an unknown duration from the
  // current position. Querying ranges before preroll can cache a zero length.
  const timelineSampled = readyState >= 2 && Number.isFinite(duration) && duration > 0;
  return {
    currentTime: metadataReady ? player.currentTime : null,
    duration: Number.isFinite(duration) ? duration : null,
    readyState,
    networkState: player.networkState,
    paused: player.paused,
    seeking: player.seeking,
    timelineSampled,
    seekable: timelineSampled ? ranges(player.seekable) : null,
    buffered: timelineSampled ? ranges(player.buffered) : null,
    width: metadataReady ? player.videoWidth ?? 0 : 0,
    height: metadataReady ? player.videoHeight ?? 0 : 0,
    error: player.error ? { code: player.error.code, message: player.error.message } : null,
  };
}

/** Bounded observations survive source replacement; no source paths or bytes are retained. */
export function useMediaDiagnostics(attempt, mime, resource, media) {
  const section = useRef(null);
  const history = useRef([]);
  const record = useCallback((event, player = media.current, detail = {}) => {
    const entry = {
      event, attempt, mime: resource?.file?.type ?? mime,
      scheme: resource?.url?.split(":", 1)[0] ?? null,
      ...mediaSnapshot(player), ...detail,
    };
    history.current = [...history.current.slice(-47), entry];
    if (section.current) section.current.dataset.mediaDiagnostics = JSON.stringify(history.current);
  }, [attempt, mime, resource, media]);

  useEffect(() => {
    const player = media.current;
    record(resource ? "source-opened" : "source-opening", player, {
      canPlayMp4: player?.canPlayType('video/mp4; codecs="avc1.42001e,mp4a.40.2"') ?? null,
      canPlayWebm: player?.canPlayType('video/webm; codecs="vp8,opus"') ?? null,
    });
    if (!player) return;
    const observe = (event) => record(event.type, player);
    for (const event of events) player.addEventListener(event, observe);
    return () => {
      record("source-closed", player);
      for (const event of events) player.removeEventListener(event, observe);
    };
  }, [record, resource, media]);
  return { section, record };
}
