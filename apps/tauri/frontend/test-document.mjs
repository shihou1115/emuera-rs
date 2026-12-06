class TestElement {
  constructor(tag, doc) {
    this.tagName = tag.toUpperCase();
    this.doc = doc;
    this.children = [];
    this.listeners = new Map();
    this.dataset = {};
    this.style = { setProperty() {} };
    this.value = "";
    this.className = "";
    this.ownText = "";
    this.classList = {
      contains: (name) => this.className.split(" ").includes(name),
      toggle: (name, force = !this.classList.contains(name)) => {
        const names = this.className.split(" ").filter((n) => n && n !== name);
        if (force) names.push(name);
        this.className = names.join(" ");
      },
      add: (...names) => names.forEach((name) => this.classList.toggle(name, true)),
      remove: (...names) => names.forEach((name) => this.classList.toggle(name, false)),
    };
  }
  get textContent() { return this.ownText + this.children.map((child) => child.textContent).join(""); }
  set textContent(text) { this.replaceChildren(); this.ownText = String(text ?? ""); }
  get lastChild() { return this.children.at(-1); }
  appendChild(child) { this.append(child); return child; }
  append(...children) { for (const child of children) { child.parentNode = this; this.children.push(child); } }
  prepend(child) { child.parentNode = this; this.children.unshift(child); }
  removeChild(child) { this.children.splice(this.children.indexOf(child), 1); child.parentNode = null; }
  remove() { this.parentNode?.removeChild(this); }
  replaceChildren(...children) { while (this.lastChild) this.lastChild.remove(); this.ownText = ""; this.append(...children); }
  setAttribute(key, value) {
    if (key === "data-ai-tab") this.dataset.aiTab = value;
    this[key] = ["disabled", "hidden"].includes(key) ? true : value;
  }
  removeAttribute(key) { delete this[key]; }
  addEventListener(name, listener) {
    const listeners = this.listeners.get(name) ?? [];
    listeners.push(listener);
    this.listeners.set(name, listeners);
  }
  dispatch(name, event = {}) {
    return Promise.all((this.listeners.get(name) ?? []).map((fn) =>
      fn({ target: this, preventDefault() {}, stopPropagation() {}, ...event })));
  }
  click() { if (!this.disabled) return this.dispatch("click"); }
  dispatchEvent(event) { this.dispatch(event.type); return true; }
  focus() { this.doc.activeElement = this; }
  select() {}
  scrollIntoView(options) { this.scrolled = options; }
  getBoundingClientRect() { return { width: 760, height: 480 }; }
  findAll(predicate) {
    return this.children.flatMap((child) => [...(predicate(child) ? [child] : []), ...child.findAll(predicate)]);
  }
  querySelectorAll(selector) {
    if (selector === "img[data-sprite]") return this.findAll((node) => node.tagName === "IMG" && node.dataset.sprite);
    if (selector === "[data-ai-tab]") return this.findAll((node) => node.dataset.aiTab);
    if (selector.startsWith(".")) return this.findAll((node) => node.classList.contains(selector.slice(1)));
    return [];
  }
  querySelector(selector) { return this.querySelectorAll(selector)[0]; }
}

export function testDocument() {
  const doc = {};
  doc.createElement = (tag) => new TestElement(tag, doc);
  doc.createTextNode = (text) => Object.assign(doc.createElement("#text"), { textContent: text });
  doc.documentElement = doc.createElement("html");
  doc.body = doc.createElement("body");
  doc.documentElement.append(doc.body);
  doc.getElementById = (id) => doc.body.findAll((node) => node.id === id)[0];
  doc.querySelector = (selector) => doc.body.querySelector(selector);
  doc.addEventListener = () => {};
  return doc;
}
