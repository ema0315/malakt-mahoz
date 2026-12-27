(() => {
  if (window.isSecureContext === false || window.__malaktWebMcp) return;
  const tools = new Map();
  const runs = new Map();
  let count = Math.floor(Math.random() * 1e12);
  let pending = 0;
  const waitFor = (promise) => {
    pending += 1;
    let open = true;
    let timer;
    const settle = () => {
      if (!open) return;
      open = false;
      pending -= 1;
      clearTimeout(timer);
    };
    timer = setTimeout(settle, 10000);
    Promise.resolve(promise).then(settle, settle);
  };

  const described = (tool) => {
    const natural = tool.naturalLanguageProperties || tool;
    return {
      name: String(tool.name),
      description: String(natural.description || ""),
      inputSchema: natural.inputSchema || null,
      annotations: natural.annotations || null,
    };
  };
  const add = (tool, options) => {
    if (!tool || !tool.name || typeof tool.execute !== "function") return;
    const listed = tool.naturalLanguageProperties || tool.description;
    if (!listed) return;
    const signal = (options && options.signal) || tool.signal;
    if (signal && signal.aborted) return;
    const entry = { tool, info: described(tool) };
    tools.set(entry.info.name, entry);
    if (signal) {
      signal.addEventListener("abort", () => {
        if (tools.get(entry.info.name) === entry) tools.delete(entry.info.name);
      });
    }
  };

  const context = (native) => {
    const registerTool = (tool, options) => {
      const registered = native && native.registerTool
        ? native.registerTool.call(native.self, tool, options)
        : Promise.resolve();
      add(tool, options);
      if (registered && registered.catch) {
        registered.catch(() => {
          const entry = tool && tools.get(String(tool.name));
          if (entry && entry.tool === tool) tools.delete(entry.info.name);
        });
      }
      return registered;
    };
    return {
      registerTool,
      unregisterTool(name) {
        tools.delete(String(name && name.name !== undefined ? name.name : name));
        if (native && native.unregisterTool) native.unregisterTool.call(native.self, name);
      },
      provideContext(provided) {
        tools.clear();
        for (const tool of (provided && provided.tools) || []) add(tool);
        if (native && native.provideContext) native.provideContext.call(native.self, provided);
      },
      clearContext() {
        tools.clear();
        if (native && native.clearContext) native.clearContext.call(native.self);
      },
      waitForToolsUntil(promise) {
        waitFor(promise);
        if (native && native.waitForToolsUntil) native.waitForToolsUntil.call(native.self, promise);
      },
    };
  };

  const install = (owner, key) => {
    if (!owner) return;
    const existing = owner[key];
    if (existing) {
      const native = { self: existing };
      for (const name of ["registerTool", "unregisterTool", "provideContext", "clearContext", "waitForToolsUntil"]) {
        if (typeof existing[name] === "function") native[name] = existing[name];
      }
      const wrapped = context(native);
      for (const name of Object.keys(native)) {
        if (name === "self") continue;
        try { existing[name] = wrapped[name]; } catch (_) {}
      }
      return;
    }
    try {
      Object.defineProperty(owner, key, { configurable: true, enumerable: true, value: context(null) });
    } catch (_) {}
  };
  install(window, "toolManager");
  install(document, "modelContext");
  install(window.navigator, "modelContext");

  const forms = () => Array.from(document.querySelectorAll("form[toolname][tooldescription]"));
  const fields = (form) => Array.from(form.elements).filter(
    (el) => el.name && !["submit", "button", "reset", "image", "hidden", "file", "password"].includes(el.type)
  );
  const grouped = (form, el) =>
    el.type === "checkbox" && fields(form).filter((o) => o.type === "checkbox" && o.name === el.name).length > 1;
  const formSchema = (form) => {
    const properties = {};
    const required = [];
    for (const el of fields(form)) {
      const found = properties[el.name];
      const property = found || { type: "string" };
      const label = el.getAttribute("toolparamdescription") ||
        (el.labels && el.labels[0] && el.labels[0].textContent.trim());
      if (label && !property.description) property.description = label;
      if (grouped(form, el)) {
        property.type = "array";
        property.items = { type: "string", enum: ((property.items && property.items.enum) || []).concat(el.value) };
      } else if (el.type === "checkbox") property.type = "boolean";
      if (el.type === "number" || el.type === "range") property.type = "number";
      if (el.type === "radio") property.enum = (property.enum || []).concat(el.value);
      if (el.tagName === "SELECT") property.enum = Array.from(el.options, (o) => o.value);
      if (el.required && !required.includes(el.name)) required.push(el.name);
      properties[el.name] = property;
    }
    return { type: "object", properties, required };
  };

  const answers = new WeakMap();
  const responses = new WeakMap();
  const respond = (form, response) => {
    try {
      responses.set(form, JSON.parse(JSON.stringify(response === undefined ? null : response)));
    } catch (error) {
      responses.set(form, { error: String((error && error.message) || error) });
    }
  };
  window.addEventListener("reset", (event) => answers.delete(event.target), true);
  window.addEventListener("submit", (event) => {
    const answer = answers.get(event.target);
    if (!answer) return;
    answers.delete(event.target);
    let responded = false;
    try {
      Object.defineProperty(event, "agentInvoked", { configurable: true, value: true });
      Object.defineProperty(event, "respondWith", {
        configurable: true,
        value: (result) => {
          responded = true;
          Promise.resolve(result).then(answer.resolve, answer.reject);
        },
      });
    } catch (_) {}
    setTimeout(() => { if (!responded) answer.resolve("submitted"); }, 0);
  }, true);

  const fill = (form, input) => {
    for (const el of fields(form)) {
      if (!(el.name in input)) continue;
      const value = input[el.name];
      if (grouped(form, el)) el.checked = [].concat(value).map(String).includes(el.value);
      else if (el.type === "checkbox") el.checked = value === true || value === "true";
      else if (el.type === "radio") el.checked = el.value === String(value);
      else el.value = String(value);
      el.dispatchEvent(new Event("input", { bubbles: true }));
      el.dispatchEvent(new Event("change", { bubbles: true }));
    }
  };
  const submit = (form, input) => {
    responses.delete(form);
    fill(form, input);
    if (!form.hasAttribute("toolautosubmit")) {
      const button = form.querySelector("[type=submit], button:not([type])");
      if (button) button.focus();
      answers.set(form, {
        resolve: (result) => respond(form, result),
        reject: (error) => respond(form, { error: String((error && error.message) || error) }),
      });
      return Promise.resolve("filled; the user has to submit the form, then read_browser shows the response of this tool");
    }
    return new Promise((resolve, reject) => {
      if (!form.checkValidity()) {
        reject(new Error(fields(form).filter((el) => !el.checkValidity())
          .map((el) => el.name + ": " + el.validationMessage).join(", ")));
        return;
      }
      answers.set(form, { resolve, reject });
      form.requestSubmit();
    });
  };

  const list = () => {
    const listed = Array.from(tools.values(), (entry) => entry.info);
    for (const form of forms()) {
      const name = form.getAttribute("toolname");
      if (tools.has(name)) continue;
      listed.push({
        name,
        description: form.getAttribute("tooldescription"),
        inputSchema: formSchema(form),
        annotations: null,
        ...(responses.has(form) ? { response: responses.get(form) } : {}),
      });
    }
    return listed;
  };

  const call = (name, input) => {
    const entry = tools.get(name);
    if (entry) {
      const controller = new AbortController();
      return entry.tool.execute(input, {
        signal: controller.signal,
        requestUserInteraction: (callback) => Promise.resolve(callback()),
      });
    }
    const form = forms().find((f) => f.getAttribute("toolname") === name);
    if (form) return submit(form, input);
    throw new Error("unknown tool: " + name);
  };

  const start = (name, input) => {
    const id = ++count;
    const run = { done: false };
    runs.set(id, run);
    new Promise((resolve) => resolve(call(name, input))).then(
      (result) => {
        try {
          run.result = JSON.stringify(result === undefined ? null : result);
        } catch (error) {
          run.error = String((error && error.message) || error);
        }
        run.done = true;
      },
      (error) => {
        run.error = String((error && error.message) || error);
        run.done = true;
      }
    );
    return id;
  };
  const poll = (id) => {
    const run = runs.get(id);
    if (!run) return { gone: true };
    if (run.done) runs.delete(id);
    return run;
  };

  Object.defineProperty(window, "__malaktWebMcp", { value: Object.freeze({ list, start, poll, ready: () => pending === 0 }) });
})();
