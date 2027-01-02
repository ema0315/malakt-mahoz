(() => {
  if (!(location.protocol === "artifact:" || String(window.origin).startsWith("artifact:")) || window.__malaktTone) return;
  const ASKS = /\(\s*prefers-color-scheme\s*(?::\s*(light|dark)\s*)?\)/gi;
  const asks = (text) => /prefers-color-scheme/i.test(text);
  const both = (text) => /\blight\b/.test(text) && /\bdark\b/.test(text) && !/\bonly\b/.test(text);
  const native = window.matchMedia.bind(window);
  let tone = __TONE__;
  const fixed = (text) => !tone ? text : text.replace(ASKS, (_, want) =>
    !want || want.toLowerCase() === tone ? "(min-width: 0px)" : "(min-width: 9999999px)");
  const medias = new Map();
  const schemes = new Map();
  const elements = new Map();
  const lists = new Set();
  const held = new Set();
  const follows = new WeakMap();
  const media = (list) => {
    if (!list) return;
    const kept = medias.get(list);
    if (kept && list.mediaText === kept.now) return;
    medias.delete(list);
    if (asks(list.mediaText)) dress(medias, list, list.mediaText);
  };
  const scheme = (style) => {
    if (!style) return;
    const text = style.getPropertyValue("color-scheme");
    const kept = schemes.get(style);
    if (kept && text === kept.now) return;
    schemes.delete(style);
    if (both(text)) dress(schemes, style, text);
  };
  const element = (node, name) => {
    const text = node.getAttribute(name) || "";
    const kept = elements.get(node);
    if (kept && text === kept.now) return;
    elements.delete(node);
    if (name === "content" ? both(text) : asks(text)) dress(elements, node, text, name);
  };
  const dress = (map, item, text, name) => {
    const kept = { text, name, now: text };
    map.set(item, kept);
    put(map, item, kept);
  };
  const put = (map, item, kept) => {
    if (map === medias) {
      const next = fixed(kept.text);
      if (item.mediaText !== next) item.mediaText = next;
      kept.now = item.mediaText;
    } else if (map === schemes) {
      const next = tone || kept.text;
      if (item.getPropertyValue("color-scheme") !== next) {
        item.setProperty("color-scheme", next, item.getPropertyPriority("color-scheme"));
      }
      kept.now = item.getPropertyValue("color-scheme");
    } else {
      const next = kept.name === "content" ? tone || kept.text : fixed(kept.text);
      if (item.getAttribute(kept.name) !== next) item.setAttribute(kept.name, next);
      kept.now = next;
    }
  };
  const rules = (holder) => {
    let list;
    try { list = holder.cssRules; } catch (_) { return; }
    for (const rule of list || []) {
      if (rule.media) media(rule.media);
      if (rule.style) scheme(rule.style);
      if (rule.styleSheet) rules(rule.styleSheet);
      if (rule.cssRules && rule.cssRules.length) rules(rule);
    }
  };
  const sheet = (one) => {
    if (!one.ownerNode || one.ownerNode.localName !== "link") media(one.media);
    rules(one);
  };
  const read = () => {
    for (const one of document.styleSheets) sheet(one);
    for (const one of document.adoptedStyleSheets || []) sheet(one);
    for (const node of document.querySelectorAll("source[media],link[media],meta[media]")) element(node, "media");
    for (const node of document.querySelectorAll('meta[name="color-scheme"]')) element(node, "content");
    if (document.documentElement) scheme(document.documentElement.style);
    if (document.body) scheme(document.body.style);
  };
  const holds = (node) => node.nodeType === 1
    && (/^(style|link|source|meta|body)$/.test(node.localName) || !!node.querySelector("style,link,source,meta"));
  const touched = ({ type, target, addedNodes }) => {
    if (type === "attributes") return /^(link|source|meta|html|body|style)$/.test(target.localName);
    if (type === "characterData") return !!target.parentElement && target.parentElement.localName === "style";
    return target.localName === "style" || [...addedNodes].some(holds);
  };
  new MutationObserver((changes) => {
    if (changes.some(touched)) read();
  }).observe(document, { childList: true, subtree: true, characterData: true, attributes: true, attributeFilter: ["media", "content", "style"] });
  document.addEventListener("load", (event) => {
    if (event.target.localName === "link") read();
  }, true);
  for (const name of ["insertRule", "replaceSync"]) {
    const before = CSSStyleSheet.prototype[name];
    if (before) CSSStyleSheet.prototype[name] = function (...args) {
      const made = before.apply(this, args);
      sheet(this);
      return made;
    };
  }
  window.matchMedia = (query) => {
    const text = String(query);
    if (!asks(text)) return native(text);
    const list = new EventTarget();
    let from;
    let was;
    let handler = null;
    const heard = new Map();
    const captures = (options) => typeof options === "boolean" ? options : !!(options && options.capture);
    const tell = () => {
      if (from.matches === was) return;
      was = from.matches;
      const event = new MediaQueryListEvent("change", { media: text, matches: was });
      if (typeof handler === "function") handler.call(list, event);
      list.dispatchEvent(event);
    };
    const follow = () => {
      if (from) from.removeEventListener("change", tell);
      from = native(fixed(text));
      if (held.has(list)) from.addEventListener("change", tell);
    };
    const hook = () => {
      const wanted = heard.size > 0 || typeof handler === "function";
      if (wanted === held.has(list)) return;
      if (wanted) {
        held.add(list);
        was = from.matches;
        from.addEventListener("change", tell);
      } else {
        held.delete(list);
        from.removeEventListener("change", tell);
      }
    };
    follow();
    was = from.matches;
    const add = list.addEventListener.bind(list);
    const drop = list.removeEventListener.bind(list);
    Object.defineProperties(list, {
      matches: { get: () => from.matches },
      media: { get: () => text },
      onchange: { get: () => handler, set: (next) => { handler = next; hook(); } },
      addEventListener: {
        value: (type, one, options) => {
          add(type, one, options);
          if (type !== "change" || !one) return;
          heard.set(one, (heard.get(one) || new Set()).add(captures(options)));
          hook();
        },
      },
      removeEventListener: {
        value: (type, one, options) => {
          drop(type, one, options);
          const kept = type === "change" && heard.get(one);
          if (kept && kept.delete(captures(options)) && !kept.size) heard.delete(one);
          hook();
        },
      },
      addListener: { value: (heard) => list.addEventListener("change", heard) },
      removeListener: { value: (heard) => list.removeEventListener("change", heard) },
    });
    follows.set(list, () => { follow(); tell(); });
    lists.add(new WeakRef(list));
    return list;
  };
  const wear = (next) => {
    if (next !== tone) {
      for (const [style] of schemes) scheme(style);
      for (const [list] of medias) media(list);
      tone = next;
      for (const map of [medias, schemes, elements]) for (const [item, kept] of map) put(map, item, kept);
      read();
      for (const ref of lists) {
        const list = ref.deref();
        if (list) follows.get(list)();
        else lists.delete(ref);
      }
    }
    for (let at = 0; at < frames.length; at++) frames[at].postMessage({ malaktTone: next }, "*");
  };
  Object.defineProperty(window, "__malaktTone", { value: wear });
  window.addEventListener("message", (event) => {
    if (event.source !== window.parent || window.parent === window || !event.data || !("malaktTone" in Object(event.data))) return;
    event.stopImmediatePropagation();
    wear(event.data.malaktTone);
  });
})();
