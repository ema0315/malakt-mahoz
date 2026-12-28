(() => {
  window.__malaktShot = null;
  const wants = [];
  const wanted = new Map();
  const cache = new Map();
  const mark = "malakt-embed-" + Math.random().toString(36).slice(2) + "-";
  const token = (url) => {
    if (!wanted.has(url)) {
      wanted.set(url, wants.length);
      wants.push(url);
    }
    return mark + wanted.get(url) + ";";
  };
  const resolve = (ref, base) => {
    try { return new URL(ref, base); } catch (_) { return null; }
  };
  const dataUrl = (blob) => new Promise((done, fail) => {
    const reader = new FileReader();
    reader.onload = () => done(reader.result);
    reader.onerror = () => fail(reader.error);
    reader.readAsDataURL(blob);
  });
  const embed = async (ref, base) => {
    if (!ref || ref.startsWith("#") || ref.startsWith("data:")) return ref;
    const url = resolve(ref, base);
    if (!url) return ref;
    if (url.protocol === location.protocol && url.host === location.host) {
      const key = url.href.split("#")[0];
      if (!cache.has(key)) {
        cache.set(key, fetch(key).then((reply) => {
          if (!reply.ok) throw new Error(key + " " + reply.status);
          return reply.blob();
        }).then(dataUrl));
      }
      return (await cache.get(key)) + url.hash;
    }
    if (url.protocol === "https:") return token(url.href);
    return ref;
  };
  const URLS = /url\(\s*(?:"((?:[^"\\]|\\.)*)"|'((?:[^'\\]|\\.)*)'|([^)"'\s]*))\s*\)/g;
  const css = async (text, base) => {
    const found = [...text.matchAll(URLS)];
    const made = await Promise.all(found.map((m) => embed(m[1] || m[2] || m[3] || "", base)));
    let out = "";
    let at = 0;
    found.forEach((m, i) => {
      out += text.slice(at, m.index) + 'url("' + made[i] + '")';
      at = m.index + m[0].length;
    });
    return out + text.slice(at);
  };
  const rules = async (sheet, base) => {
    let out = "";
    for (const rule of sheet.cssRules) {
      if (rule.styleSheet) {
        const from = resolve(rule.href, base);
        const inner = await linked(rule.styleSheet, from && from.href);
        const media = rule.media.mediaText;
        out += media ? "@media " + media + " {\n" + inner + "}\n" : inner;
      } else {
        out += (await css(rule.cssText, base)) + "\n";
      }
    }
    return out;
  };
  const linked = async (sheet, href) => {
    try {
      return await rules(sheet, href);
    } catch (e) {
      const url = resolve(href, document.baseURI);
      if (!url || url.protocol !== "https:") throw e;
      return '@import url("' + token(url.href) + '");\n';
    }
  };
  const styleOf = async (doc, node, base) => {
    const sheet = node.sheet;
    if (node.localName === "style") {
      if (node.textContent.trim()) return css(node.textContent, base);
      return sheet ? rules(sheet, base) : "";
    }
    const href = node.href;
    if (sheet) return linked(sheet, href);
    const url = resolve(href, base);
    return url && url.protocol === "https:" ? '@import url("' + token(url.href) + '");\n' : "";
  };
  const adopted = async (doc, root, into, base) => {
    for (const sheet of root.adoptedStyleSheets || []) {
      const style = doc.createElement("style");
      style.textContent = await rules(sheet, base);
      into.appendChild(style);
    }
  };
  const image = (node) => {
    const canvas = node.ownerDocument.createElement("canvas");
    canvas.width = node.naturalWidth;
    canvas.height = node.naturalHeight;
    canvas.getContext("2d").drawImage(node, 0, 0);
    return canvas.toDataURL();
  };
  const set = async (copy, name, base) => {
    const value = copy.getAttribute(name);
    if (value) copy.setAttribute(name, await embed(value, base));
  };
  const element = async (doc, from, copy, base) => {
    const tag = from.localName;
    const rel = (from.getAttribute("rel") || "").toLowerCase().split(/\s+/);
    if (tag === "script" || tag === "noscript" || tag === "base" ||
        (tag === "meta" && from.hasAttribute("http-equiv")) ||
        (tag === "link" && rel.some((r) => ["preload", "modulepreload", "prefetch", "preconnect", "dns-prefetch"].includes(r)))) {
      copy.remove();
      return;
    }
    for (const name of [...copy.getAttributeNames()]) {
      const value = copy.getAttribute(name);
      if (name.startsWith("on") || (name === "href" && /^\s*javascript:/i.test(value))) copy.removeAttribute(name);
    }
    if (from.shadowRoot) {
      const template = doc.createElement("template");
      template.setAttribute("shadowrootmode", "open");
      const holder = doc.createElement("div");
      for (const child of from.shadowRoot.childNodes) holder.appendChild(child.cloneNode(true));
      await tree(doc, from.shadowRoot, holder, base);
      await adopted(doc, from.shadowRoot, holder, base);
      template.innerHTML = holder.innerHTML;
      copy.prepend(template);
    }
    if (tag === "style" || (tag === "link" && rel.includes("stylesheet"))) {
      if ((from.sheet && from.sheet.disabled) || rel.includes("alternate")) {
        copy.remove();
        return;
      }
      const style = doc.createElement("style");
      if (from.getAttribute("media")) style.setAttribute("media", from.getAttribute("media"));
      style.textContent = await styleOf(doc, from, base);
      copy.replaceWith(style);
      return;
    }
    if (copy.hasAttribute("style")) copy.setAttribute("style", await css(copy.getAttribute("style"), base));
    if (tag === "canvas") {
      const shown = doc.createElement("img");
      for (const name of copy.getAttributeNames()) shown.setAttribute(name, copy.getAttribute(name));
      shown.setAttribute("src", from.toDataURL());
      shown.style.width = from.offsetWidth + "px";
      shown.style.height = from.offsetHeight + "px";
      copy.replaceWith(shown);
      return;
    }
    if (tag === "img") {
      const source = from.currentSrc || from.src;
      for (const name of ["srcset", "sizes", "loading"]) copy.removeAttribute(name);
      if (source) copy.setAttribute("src", source.startsWith("blob:") ? image(from) : await embed(source, base));
    } else if (tag === "source" && from.parentElement && from.parentElement.localName === "picture") {
      copy.remove();
    } else if (tag === "video" || tag === "audio" || tag === "source" || tag === "embed") {
      await set(copy, "src", base);
      await set(copy, "poster", base);
    } else if (tag === "image" || (tag === "link" && rel.includes("icon"))) {
      await set(copy, "href", base);
      await set(copy, "xlink:href", base);
    } else if (tag === "input") {
      if (from.type === "checkbox" || from.type === "radio") copy.toggleAttribute("checked", from.checked);
      else if (from.type !== "file" && from.type !== "password") copy.setAttribute("value", from.value);
      if (from.type === "image") await set(copy, "src", base);
    } else if (tag === "textarea") {
      copy.textContent = from.value;
    } else if (tag === "option") {
      copy.toggleAttribute("selected", from.selected);
    } else if (tag === "iframe") {
      const inner = from.contentDocument;
      if (inner && inner.documentElement) {
        copy.removeAttribute("src");
        copy.setAttribute("srcdoc", await page(inner));
      }
    }
  };
  const tree = async (doc, from, copy, base) => {
    const sources = [...from.querySelectorAll("*")];
    const copies = [...copy.querySelectorAll("*")];
    for (let i = 0; i < sources.length; i++) {
      await element(doc, sources[i], copies[i], base);
    }
  };
  const page = async (doc) => {
    const base = doc.baseURI.startsWith("about:") ? document.baseURI : doc.baseURI;
    const made = document.implementation.createHTMLDocument("");
    const root = made.importNode(doc.documentElement, true);
    const holder = made.createElement("div");
    holder.appendChild(root);
    const sources = [doc.documentElement, ...doc.documentElement.querySelectorAll("*")];
    const copies = [root, ...root.querySelectorAll("*")];
    for (let i = 0; i < sources.length; i++) {
      await element(made, sources[i], copies[i], base);
    }
    const head = root.querySelector("head");
    if (head) {
      await adopted(made, doc, head, base);
      if (!head.querySelector("meta[charset]")) {
        const meta = made.createElement("meta");
        meta.setAttribute("charset", "utf-8");
        head.prepend(meta);
      }
    }
    return (doc.doctype ? "<!doctype " + doc.doctype.name + ">\n" : "") + root.outerHTML + "\n";
  };
  page(document).then(
    (html) => { window.__malaktShot = { html, wants, mark }; },
    (e) => { window.__malaktShot = { error: String((e && e.message) || e) }; }
  );
})();
