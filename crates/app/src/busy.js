(() => {
  const top = window.top === window;
  const edited = new Set();
  const sounding = new Set();
  const below = new Map();
  const written = (el) => {
    if (!el.isConnected) return false;
    if (el.type === "checkbox" || el.type === "radio") return el.checked !== el.defaultChecked;
    return String(el.isContentEditable ? el.textContent : el.value ?? "").trim() !== "";
  };
  const own = () => ({
    typing: [...edited].some(written),
    playing:
      [...sounding, ...document.querySelectorAll("video,audio")].some((m) => !m.paused && !m.ended) ||
      navigator.mediaSession?.playbackState === "playing",
  });
  const all = () => {
    const frames = [...document.querySelectorAll("iframe")].map((f) => below.get(f.contentWindow));
    const states = [own(), ...frames.filter(Boolean)];
    return {
      typing: states.some((s) => s.typing),
      playing: states.some((s) => s.playing),
    };
  };
  const tell = () => {
    try {
      window.parent.postMessage({ malaktBusy: all() }, "*");
    } catch (_) {}
  };
  window.addEventListener(
    "input",
    (e) => {
      if (!e.isTrusted) return;
      edited.add(e.composedPath()[0]);
      if (!top) tell();
    },
    true,
  );
  for (const name of ["play", "pause", "ended"]) {
    window.addEventListener(
      name,
      (e) => {
        sounding.add(e.composedPath()[0]);
        if (!top) tell();
      },
      true,
    );
  }
  window.addEventListener("message", (e) => {
    const state = e.data && e.data.malaktBusy;
    if (!state || !e.source) return;
    below.set(e.source, state);
    if (!top) tell();
  });
  if (!top) return;
  Object.defineProperty(window, "__malaktBusy", {
    value: () => {
      const state = all();
      if (state.typing) return "typing";
      return state.playing ? "playing" : "";
    },
  });
})();
