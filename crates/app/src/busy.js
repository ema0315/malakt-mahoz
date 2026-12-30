(() => {
  const top = window.top === window;
  const edited = new Set();
  const sounding = new Set();
  const below = new Map();
  const before = new Map();
  const text = (el) =>
    el.isContentEditable
      ? el.innerHTML.replace(/(<br>)+$/, "")
      : String(el.value ?? "");
  const written = (el) => {
    if (!el.isConnected) return false;
    if (el.type === "checkbox" || el.type === "radio") return el.checked !== el.defaultChecked;
    if (before.has(el)) return text(el) !== before.get(el);
    return text(el).trim() !== "";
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
    "beforeinput",
    (e) => {
      if (!e.isTrusted) return;
      const el = e.composedPath()[0];
      if (!before.has(el)) before.set(el, text(el));
    },
    true,
  );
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
  let watching;
  const sweep = () => {
    const here = new Set([...document.querySelectorAll("iframe")].map((f) => f.contentWindow));
    const gone = [...below.keys()].filter((w) => !here.has(w));
    if (!gone.length) return;
    for (const w of gone) below.delete(w);
    tell();
  };
  window.addEventListener("message", (e) => {
    const state = e.data && e.data.malaktBusy;
    if (!state || !e.source) return;
    below.set(e.source, state);
    if (top) return;
    if (!watching) {
      watching = new MutationObserver(sweep);
      watching.observe(document, { childList: true, subtree: true });
    }
    tell();
  });
  if (!top) {
    tell();
    return;
  }
  Object.defineProperty(window, "__malaktBusy", {
    value: () => {
      const state = all();
      if (state.typing) return "typing";
      return state.playing ? "playing" : "";
    },
  });
})();
